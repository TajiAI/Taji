//! The stock pane kinds `taji.table`, `taji.card`, `taji.profile`,
//! `taji.levels` and `taji.view`, `[[ui.panes]]` rows of
//! the kernel plugin `taji` (`sessions.toml`) whose window half is compiled
//! in (`plugins/stock/ui`), and the core kind `calendar`'s props. A pane
//! holds its props whole: [`check`] is the
//! one validator `add_pane`, `set_props` and boot share, a [`PropsWrite`] is
//! what `set_props` writes, [`unseen`] where it would write over a value the
//! agent never knew, the schema
//! `GET /read/plugins` lists is [`schema`]'s, the title the kernel words
//! for a pane (View8) is [`title`]'s, what a docked one keeps current
//! is [`kept`]'s, what a desk keeps current is [`named`]'s, and the product
//! a table or card reads, which judges its state and `origin`, is [`product`]'s.
//! A `taji.view` is a tree of parts as data, no expression in it: each figure
//! names a product's column, and [`view_readiness`] judges each node.

use std::collections::BTreeMap;
use std::num::NonZeroU32;
use std::path::Path;

use json_patch::jsonptr::{Pointer, PointerBuf};
use json_patch::{PatchErrorKind, PatchOperation, TestOperation};
use schemars::{JsonSchema, Schema};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use taji_brokerage::Subject;
use taji_pane_layout::{ColumnRef, Desk, KindPane, PaneKindRecord, PaneLayout};
use taji_plugin::Manifest;

use crate::badge::Signal;
use crate::calc::Calc;
use crate::plugin::readiness::{self, NeedPlan, World};
use crate::study::runs::Kept;
use crate::study::shelf::Shelf;
use crate::wire::sums::CALC;

/// The table's kind.
pub const TABLE: &str = "taji.table";
/// The card's kind.
pub const CARD: &str = "taji.card";
/// The profile's kind.
pub const PROFILE: &str = "taji.profile";
/// The levels list's kind.
pub const LEVELS: &str = "taji.levels";
/// The view's kind.
pub const VIEW: &str = "taji.view";
/// The version of [`ViewProps`] this Taji reads.
const VIEW_V: u64 = 1;
/// The core calendar's kind.
pub const CALENDAR: &str = "calendar";

/// A `taji.table` pane's props.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TableProps {
    pub source: TableSource,
    /// Drawn in order; empty, every served column in its order.
    #[serde(default)]
    pub columns: Vec<TableColumn>,
    /// The order rows are drawn in; `null`, as served.
    #[serde(default)]
    pub sort: Option<Sort>,
    /// A running line above the rows: a summed column of a product folded per minute from the session's open.
    #[serde(default)]
    pub line: Option<ProductColumn>,
    /// The head's words; the source's title when unset.
    #[serde(default)]
    pub title: Option<String>,
}

/// One column of a product's rows.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "ColumnRead")]
pub struct ProductColumn {
    /// Its word, `bars` or `<plugin>.<name>`.
    pub product: String,
    /// Its query words, `symbols` among them, each as the query string carries it.
    #[serde(default)]
    pub words: BTreeMap<String, String>,
    /// The served column's name.
    pub column: String,
}

/// Where a table's rows come from.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum TableSource {
    /// A product's rows.
    Product(ProductRead),
    /// A stored table's rows.
    Table(StoredTable),
}

/// A product read: `GET /get/<product>` with these words.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ProductRead {
    /// Its word, `bars` or `<plugin>.<name>`.
    pub product: String,
    /// Its query words, `symbols` among them, each as the query string carries it.
    #[serde(default)]
    pub words: BTreeMap<String, String>,
}

/// A stored table, `GET /read/desk/<id>/tables/<table>`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct StoredTable {
    /// Its id.
    pub table: String,
}

/// One drawn column.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "DrawnColumn")]
pub struct TableColumn {
    /// The served column's name.
    pub column: String,
    /// Its head; the column's name when unset.
    #[serde(default)]
    pub label: Option<String>,
    /// How its cells print; by the column's unit when unset.
    #[serde(default)]
    pub format: Option<Format>,
}

/// How a cell prints.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Format {
    Price,
    /// A value already in percent: `7.14` is `7.14%`.
    Percent,
    /// A part of one as a percent: `0.0714` is `7.14%`, as `implied_move` is served.
    Fraction,
    Ratio,
    Int,
    Date,
    Text,
    /// HH:MM:SS in the display zone.
    Time,
    /// Signed and compact: `+$1.84B`.
    Dollars,
}

/// A sort on one column.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Sort {
    /// The served column's name.
    pub column: String,
    pub dir: Dir,
}

/// A sort's direction.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(rename = "SortDir")]
pub enum Dir {
    Asc,
    Desc,
}

/// A `taji.card` pane's props.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum CardProps {
    /// A stored study's card, and the table it was run over.
    Study(StudyCard),
    /// A product's latest row, these columns of it.
    Product(ProductCard),
    /// An indicator's stored source.
    Indicator(IndicatorCard),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct StudyCard {
    /// `GET /read/desk/<id>/studies/<study>`.
    pub study: String,
    /// The table it was run over, `GET /read/desk/<id>/tables/<table>`, drawn
    /// above the whole card.
    #[serde(default)]
    pub table: Option<String>,
    /// One part of the card alone; the whole card when unset.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub part: Option<CardPart>,
}

/// A part of a study's card shown alone.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum CardPart {
    /// The lead, its hits beside the base, the verdict and the first split's sides.
    Head,
    /// The first row's moves in price-unit bins beside the base.
    Distribution,
    /// The counted days most like today.
    Near,
    /// Today's line beside the nearest days'.
    Today,
    /// Each split's sides against the whole.
    Splits,
}

impl CardPart {
    /// The words a pane showing this part prefixes its study's title with;
    /// none for the head, which reads as the card.
    fn label(self) -> Option<&'static str> {
        match self {
            Self::Head => None,
            Self::Distribution => Some("Distribution"),
            Self::Near => Some("Most similar days"),
            Self::Today => Some("Like today"),
            Self::Splits => Some("What moves the odds"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ProductCard {
    /// Its word, `bars` or `<plugin>.<name>`.
    pub product: String,
    /// Its query words, `symbols` among them, each as the query string carries it.
    #[serde(default)]
    pub words: BTreeMap<String, String>,
    /// The served columns drawn, by name, in order.
    pub columns: Vec<String>,
}

/// A `taji.profile` pane's props: a product's latest row drawn as bars by price.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ProfileProps {
    /// A product whose latest row holds a `price` list, ascending, beside list columns.
    pub source: ProductRead,
    /// One or two list columns: the first drawn left of the price axis, the second right.
    #[schemars(length(min = 1, max = 2))]
    pub columns: Vec<String>,
    /// Prices marked on the axis, and a foot, from a second product's latest row.
    #[serde(default)]
    pub marks: Option<Marks>,
    /// A line over the bars on the price scale, from a profile product's latest row.
    #[serde(default)]
    pub line: Option<ProfileLine>,
    /// The head's words; the source product's when unset.
    #[serde(default)]
    pub title: Option<String>,
}

/// A profile product's list column drawn as a line against its `price` list.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ProfileLine {
    /// Its word, `<plugin>.<name>`; the latest row holds a `price` list, ascending, beside `column`.
    pub product: String,
    /// Its query words, `symbols` among them.
    #[serde(default)]
    pub words: BTreeMap<String, String>,
    /// The list column drawn.
    pub column: String,
}

/// A product's latest row as marks on a profile's price axis.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Marks {
    /// Its word, `<plugin>.<name>`.
    pub product: String,
    /// Its query words, `symbols` among them.
    #[serde(default)]
    pub words: BTreeMap<String, String>,
    /// Price columns of its latest row, a mark each, labelled by `label`, else by the price.
    pub columns: Vec<TableColumn>,
    /// One column of that row, printed in the foot.
    #[serde(default)]
    pub foot: Option<TableColumn>,
    /// A second figure of that row, right-aligned in the foot after `foot`'s.
    #[serde(default)]
    pub aside: Option<TableColumn>,
}

/// A `taji.levels` pane's props: a chart's named levels and their distance from its last close.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LevelsProps {
    /// A chart pane of the same layout, whose symbol and last close the levels are read against.
    pub chart: u32,
    /// One to twelve levels.
    #[schemars(length(min = 1, max = 12))]
    pub levels: Vec<Level>,
    /// The head's words; `Levels` when unset.
    #[serde(default)]
    pub title: Option<String>,
}

/// One level: a product's column, or a chart binding's output.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
#[schemars(rename = "PaneLevel")]
pub enum Level {
    /// A column of a product's latest row for the chart's symbol.
    Column(ColumnLevel),
    /// An output's last value of a binding on the chart.
    Indicator(IndicatorLevel),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ColumnLevel {
    /// The level's name.
    pub label: String,
    pub tone: Tone,
    /// Its word, `<plugin>.<name>`.
    pub product: String,
    /// Its query words but `symbols`, which are the chart's.
    #[serde(default)]
    pub words: BTreeMap<String, String>,
    /// The price column.
    pub column: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct IndicatorLevel {
    /// The level's name.
    pub label: String,
    pub tone: Tone,
    /// A binding's definition name on the chart, as `vwap`.
    pub indicator: String,
    /// The binding's output.
    pub output: String,
}

/// A level's swatch colour.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(rename = "LevelTone")]
pub enum Tone {
    Up,
    Down,
    Accent,
    Blue,
    Muted,
}

/// A `calendar` pane's props.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CalendarProps {
    /// What it draws; the week when unset.
    #[serde(default)]
    pub view: CalendarView,
    /// The symbols whose earnings the today view lists.
    #[serde(default)]
    pub symbols: Vec<String>,
    /// The today view's regime box, from the sign of this column's latest value.
    #[serde(default)]
    pub regime: Option<ProductColumn>,
    /// The head's words; the kind's label when unset.
    #[serde(default)]
    pub title: Option<String>,
}

/// A calendar's view.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum CalendarView {
    /// The week's economic and earnings rows.
    #[default]
    Week,
    /// A countdown to the day's next economic row, and the day's released rows.
    Today,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct IndicatorCard {
    /// `GET /read/desk/<id>/catalog/indicator/<indicator>`: a Desk custom's `name@N`.
    pub indicator: String,
    /// The head's words; the indicator when unset.
    #[serde(default)]
    pub title: Option<String>,
}

/// A `taji.view` pane's props: a tree of parts over kernel reads.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ViewProps {
    /// The version of this shape; 1 when unset.
    #[serde(default)]
    pub v: Option<NonZeroU32>,
    /// The head's words; the kind's label when unset.
    #[serde(default)]
    pub title: Option<String>,
    /// Each named value a control sets, by name: a lowercase letter or `_`, then those and digits.
    #[serde(default)]
    pub params: BTreeMap<String, ViewParam>,
    pub root: ViewNode,
}

/// A named value: a word of a read, or a `text`, spells it `$<name>`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum ViewParam {
    /// A `slider`'s, which needs both bounds, or a `number_input`'s.
    Number {
        /// Its value now.
        default: f64,
        /// The least it takes.
        #[serde(default)]
        min: Option<f64>,
        /// The most it takes.
        #[serde(default)]
        max: Option<f64>,
        /// Above zero.
        #[serde(default)]
        step: Option<f64>,
    },
    /// A `segmented`'s.
    Select {
        /// Its value now, one of the options'.
        default: String,
        #[schemars(length(min = 1))]
        options: Vec<ViewOption>,
    },
    /// A `switch`'s: `true` or `false` in a word.
    Toggle {
        /// Its value now.
        default: bool,
    },
    /// A `symbol_input`'s: any one item.
    Symbol {
        /// Its value now, an item as `equity:SPY`.
        default: String,
    },
}

/// One choice of a `select` param.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ViewOption {
    /// What the param becomes.
    pub value: String,
    /// What the control shows; the value when unset.
    #[serde(default)]
    pub label: Option<String>,
}

/// One part of a view.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum ViewNode {
    /// Its children in a line.
    Stack {
        #[serde(default)]
        dir: StackDir,
        children: Vec<ViewNode>,
    },
    /// Its children in columns.
    Grid {
        /// As many as fit when unset.
        #[serde(default)]
        #[schemars(range(min = 1, max = 12))]
        columns: Option<u8>,
        children: Vec<ViewNode>,
    },
    /// Its children on a card.
    Card {
        /// Its heading; none when unset.
        #[serde(default)]
        title: Option<String>,
        children: Vec<ViewNode>,
        /// What a press does.
        #[serde(default)]
        action: Option<ViewAction>,
    },
    /// Its children under a heading.
    Section {
        /// The heading.
        title: String,
        children: Vec<ViewNode>,
    },
    /// Sets a `number` param that has both bounds.
    Slider {
        /// The param's name.
        param: String,
        /// The control's words; the param's name when unset.
        #[serde(default)]
        label: Option<String>,
    },
    /// Sets a `number` param.
    NumberInput {
        /// The param's name.
        param: String,
        /// The control's words; the param's name when unset.
        #[serde(default)]
        label: Option<String>,
    },
    /// Sets a `select` param.
    Segmented {
        /// The param's name.
        param: String,
        /// The control's words; the param's name when unset.
        #[serde(default)]
        label: Option<String>,
    },
    /// Sets a `toggle` param.
    Switch {
        /// The param's name.
        param: String,
        /// The control's words; the param's name when unset.
        #[serde(default)]
        label: Option<String>,
    },
    /// Sets a `symbol` param from Taji's symbol search.
    SymbolInput {
        /// The param's name.
        param: String,
        /// The control's words; the param's name when unset.
        #[serde(default)]
        label: Option<String>,
    },
    /// A paragraph with live figures in it.
    Text {
        /// At most 500 characters: `{<name>}` prints that figure, `$<param>` that param as its control shows it.
        #[schemars(length(min = 1, max = 500))]
        text: String,
        /// At most 8, each by the name the text's braces hold.
        #[serde(default)]
        #[schemars(extend("maxProperties" = 8))]
        figures: BTreeMap<String, ViewFigure>,
    },
    /// A labelled figure.
    Stat {
        /// What the figure is.
        label: String,
        value: ViewBinding,
        /// How it prints; as served when unset.
        #[serde(default)]
        format: Option<Format>,
        /// A signed figure beside it.
        #[serde(default)]
        delta: Option<ViewBinding>,
        #[serde(default)]
        delta_format: Option<Format>,
        /// What a press does.
        #[serde(default)]
        action: Option<ViewAction>,
    },
    /// A bare figure that flashes as it moves.
    Tick {
        value: ViewBinding,
        /// How it prints; as served when unset.
        #[serde(default)]
        format: Option<Format>,
        /// What a press does.
        #[serde(default)]
        action: Option<ViewAction>,
    },
    /// A product's rows.
    Table {
        source: ProductRead,
        /// Drawn in order; empty, every served column in its order.
        #[serde(default)]
        columns: Vec<TableColumn>,
        /// The order rows are drawn in; `null`, as served.
        #[serde(default)]
        sort: Option<Sort>,
    },
    /// A spread's profit and loss by price.
    Payoff {
        /// `options/payoff`, `GET /read/options/payoff` with these words.
        source: ProductRead,
    },
    /// Implied volatility by strike, a line an expiry.
    Smile {
        /// `options/surface`, `GET /read/options/surface` with these words.
        source: ProductRead,
    },
    /// Implied volatility by strike and expiry.
    Surface {
        /// `options/surface`, `GET /read/options/surface` with these words.
        source: ProductRead,
    },
    /// Columns drawn as lines over one symbol's rows of a product, as served.
    Paths {
        source: ProductRead,
        #[schemars(length(min = 1))]
        columns: Vec<TableColumn>,
    },
    /// One column's values over a product's rows, counted in bins.
    Histogram {
        source: ProductRead,
        /// The served column's name.
        column: String,
    },
    /// A product's latest row as bars by price, as a `taji.profile` pane draws it.
    Profile {
        /// A product whose latest row holds a `price` list, ascending, beside list columns.
        source: ProductRead,
        /// One or two list columns: the first drawn left of the price axis, the second right.
        #[schemars(length(min = 1, max = 2))]
        columns: Vec<String>,
        #[serde(default)]
        marks: Option<Marks>,
        #[serde(default)]
        line: Option<ProfileLine>,
    },
    /// Named prices and their distance from `price`.
    Levels {
        price: ViewBinding,
        #[schemars(length(min = 1, max = 12))]
        levels: Vec<ViewLevel>,
    },
    /// One symbol's bars as candles.
    Candles {
        /// `bars` of one symbol, `GET /get/bars` with these words.
        source: ProductRead,
        /// Prices drawn as lines across them, at most 4.
        #[serde(default)]
        #[schemars(length(max = 4))]
        levels: Vec<ViewLevel>,
    },
    /// `template` once a row of a product.
    Repeat {
        source: ProductRead,
        /// Its bindings that name no product read the row.
        template: Box<ViewNode>,
    },
}

/// Which way a `stack` runs.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum StackDir {
    #[default]
    Column,
    Row,
}

/// One figure: a column of a product's latest row, or of the row the enclosing `repeat` is at.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ViewBinding {
    /// Its word, `bars` or `<plugin>.<name>`; the `repeat`'s row when unset.
    #[serde(default)]
    pub product: Option<String>,
    /// Its query words, `symbols` among them; `$<param>` in one is that param's value.
    #[serde(default)]
    pub words: BTreeMap<String, String>,
    /// The served column's name.
    pub column: String,
}

/// One figure of a `text`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ViewFigure {
    pub value: ViewBinding,
    /// How it prints; as served when unset.
    #[serde(default)]
    pub format: Option<Format>,
}

/// One named price of a view's `levels` or `candles`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ViewLevel {
    /// The price's name.
    pub label: String,
    pub tone: Tone,
    pub value: ViewBinding,
}

/// What a press does. None sends a message or an order: `ask_draft` and
/// `stage_draft` leave a draft for the person to send.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum ViewAction {
    /// Sets a param.
    SetParam {
        /// The param's name.
        param: String,
        /// One the param takes.
        value: ParamValue,
    },
    /// Moves the chart to a symbol.
    SetSymbol { symbol: ViewSymbol },
    /// Fills the agent's composer.
    AskDraft {
        /// What it says.
        text: String,
    },
    /// Fills the ticket.
    StageDraft {
        symbol: ViewSymbol,
        side: ViewSide,
        /// A decimal above zero, or `$<param>` of a `number` param.
        #[serde(default)]
        qty: Option<String>,
        /// The entry price, a decimal above zero, or `$<param>` of a `number` param.
        #[serde(default)]
        price: Option<String>,
    },
}

/// A param's value.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum ParamValue {
    Toggle(bool),
    Number(f64),
    Word(String),
}

/// The symbol an action names.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum ViewSymbol {
    /// An item, `equity:SPY`, or `$<param>` of a `symbol` or `select` param.
    Item(String),
    /// The item in a column of the enclosing `repeat`'s row.
    Row(RowColumn),
}

/// A column of the enclosing `repeat`'s row.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RowColumn {
    /// The served column's name.
    pub column: String,
}

/// A staged draft's side.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ViewSide {
    Buy,
    Sell,
}

/// The `/read/` roots no view binds: `DENIED_ROOTS` of
/// `packages/plugin/frame/floor.ts`, which a test holds this to.
const DENIED_ROOTS: [&str; 17] = [
    "agent",
    "approvals",
    "strategies",
    "busy",
    "channels",
    "desk",
    "desks",
    "events",
    "flows",
    "link",
    "plugins",
    "recorder",
    "remote",
    "reports",
    "trading",
    "ui",
    "voice",
];
/// The `/read/` route a `payoff` draws.
const PAYOFF_READ: &str = "options/payoff";
/// The `/read/` route a `smile` and a `surface` draw.
const SURFACE_READ: &str = "options/surface";
/// The product `candles` draw.
const CANDLES_READ: &str = "bars";

/// One read a view's node makes: a product, its words and the columns drawn.
struct ViewRead<'a> {
    product: &'a str,
    words: &'a BTreeMap<String, String>,
    columns: Vec<&'a str>,
}

/// A node with where it sits and the read of the `repeat` it is in.
struct Placed<'a> {
    /// `root`, `root.children[1]`, `root.children[1].template`.
    id: String,
    node: &'a ViewNode,
    row: Option<&'a ProductRead>,
}

impl ViewProps {
    /// Every node, each before its children.
    fn nodes(&self) -> Vec<Placed<'_>> {
        fn walk<'a>(
            id: String,
            node: &'a ViewNode,
            row: Option<&'a ProductRead>,
            out: &mut Vec<Placed<'a>>,
        ) {
            out.push(Placed {
                id: id.clone(),
                node,
                row,
            });
            match node {
                ViewNode::Stack { children, .. }
                | ViewNode::Grid { children, .. }
                | ViewNode::Card { children, .. }
                | ViewNode::Section { children, .. } => {
                    for (i, child) in children.iter().enumerate() {
                        walk(format!("{id}.children[{i}]"), child, row, out);
                    }
                }
                ViewNode::Repeat { source, template } => {
                    walk(format!("{id}.template"), template, Some(source), out);
                }
                _ => {}
            }
        }
        let mut out = Vec::new();
        walk("root".to_owned(), &self.root, None, &mut out);
        out
    }

    /// Why these props, which fit the schema, are no view: the first fault, at its place.
    fn sound(&self) -> Result<(), String> {
        for (name, param) in &self.params {
            param
                .sound(name, &self.params)
                .map_err(|why| format!("params.{name}: {why}"))?;
        }
        if let Some(title) = &self.title {
            plain(title, &self.params).map_err(|why| format!("title: {why}"))?;
        }
        for placed in self.nodes() {
            self.node(&placed)
                .map_err(|why| format!("{}: {why}", placed.id))?;
        }
        Ok(())
    }

    fn node(&self, placed: &Placed<'_>) -> Result<(), String> {
        let node = placed.node;
        for text in node.texts() {
            plain(text, &self.params)?;
        }
        for read in placed.reads()? {
            let drawn = match node {
                ViewNode::Payoff { .. } => Some(PAYOFF_READ),
                ViewNode::Smile { .. } | ViewNode::Surface { .. } => Some(SURFACE_READ),
                _ => None,
            };
            admitted(read.product, drawn)?;
            if let Some(why) = drawn.and_then(|drawn| {
                let words = read.words.keys().map(String::as_str);
                crate::wire::options::refused(&format!("/read/{drawn}"), words)
            }) {
                return Err(why);
            }
            for (word, value) in read.words {
                self.substituted(value)
                    .map_err(|why| format!("words.{word}: {why}"))?;
            }
        }
        let capped = |what: &str, n: usize, most: usize| match n {
            n if n > most => Err(format!("{what} takes at most {most}")),
            _ => Ok(()),
        };
        let count = |what: &str, n: usize, most: usize| match n {
            0 => Err(format!("{what} names none")),
            n => capped(what, n, most),
        };
        match node {
            ViewNode::Grid {
                columns: Some(columns),
                ..
            } => count("columns", usize::from(*columns), 12)?,
            ViewNode::Paths { columns, .. } => count("columns", columns.len(), usize::MAX)?,
            ViewNode::Profile { columns, .. } => count("columns", columns.len(), 2)?,
            ViewNode::Levels { levels, .. } => count("levels", levels.len(), 12)?,
            ViewNode::Slider { param, .. } => match self.param(param)? {
                ViewParam::Number {
                    min: Some(_),
                    max: Some(_),
                    ..
                } => {}
                _ => {
                    return Err(format!(
                        "a slider sets a number with min and max, not {param}"
                    ));
                }
            },
            ViewNode::NumberInput { param, .. } => self.number(param)?,
            ViewNode::Segmented { param, .. } => match self.param(param)? {
                ViewParam::Select { .. } => {}
                _ => return Err(format!("{param} is no select param")),
            },
            ViewNode::Switch { param, .. } => match self.param(param)? {
                ViewParam::Toggle { .. } => {}
                _ => return Err(format!("{param} is no toggle param")),
            },
            ViewNode::SymbolInput { param, .. } => match self.param(param)? {
                ViewParam::Symbol { .. } => {}
                _ => return Err(format!("{param} is no symbol param")),
            },
            ViewNode::Text { text, figures } => {
                if text.trim().is_empty() {
                    return Err("text has no words".into());
                }
                capped("text", text.chars().count(), 500)
                    .map_err(|why| format!("{why} characters"))?;
                capped("figures", figures.len(), 8)?;
                self.sentence(text, figures)?;
            }
            ViewNode::Candles { source, levels } => {
                if source.product != CANDLES_READ {
                    return Err(format!("it draws {CANDLES_READ}, not {}", source.product));
                }
                capped("levels", levels.len(), 4)?;
            }
            _ => {}
        }
        match node.action() {
            Some(action) => {
                (self.action(action, placed.row.is_some())).map_err(|why| format!("action: {why}"))
            }
            None => Ok(()),
        }
    }

    /// A `text`'s words: each brace holds the name of one of `figures`, each
    /// `$<name>` is a param, and there is no markup.
    fn sentence(&self, text: &str, figures: &BTreeMap<String, ViewFigure>) -> Result<(), String> {
        let stray = || "a brace holds a figure's name alone, as {last}".to_owned();
        let word = |name: &str| {
            !name.is_empty() && (name.bytes()).all(|b| b.is_ascii_alphanumeric() || b == b'_')
        };
        let mut rest = text;
        while let Some(at) = rest.find(['{', '}']) {
            let (name, after) = (rest[at..].strip_prefix('{'))
                .and_then(|held| held.split_once('}'))
                .filter(|(name, _)| !name.contains('{'))
                .ok_or_else(stray)?;
            match figures.contains_key(name) {
                true if rest[..at].ends_with('$') => {
                    return Err(format!("write {{{name}}}: its format prints it"));
                }
                true => rest = after,
                false if !word(name) => return Err(stray()),
                false if self.params.contains_key(name) => {
                    return Err(format!("no figure {name}: write ${name} for the param"));
                }
                false if figures.is_empty() => {
                    return Err(format!("no figure {name}: it has none"));
                }
                false => {
                    let has: Vec<&str> = figures.keys().map(String::as_str).collect();
                    return Err(format!("no figure {name}: it has {}", has.join(", ")));
                }
            }
        }
        no_markup(text)?;
        self.substituted(text).map(|_| ())
    }

    fn param(&self, name: &str) -> Result<&ViewParam, String> {
        (self.params.get(name)).ok_or_else(|| format!("no param {name}"))
    }

    fn number(&self, name: &str) -> Result<(), String> {
        match self.param(name)? {
            ViewParam::Number { .. } => Ok(()),
            _ => Err(format!("{name} is no number param")),
        }
    }

    fn action(&self, action: &ViewAction, repeated: bool) -> Result<(), String> {
        let symbol = |symbol: &ViewSymbol| match symbol {
            ViewSymbol::Row(_) if repeated => Ok(()),
            ViewSymbol::Row(_) => Err("symbol: a column is a repeat's row's".to_owned()),
            ViewSymbol::Item(item) => match item.strip_prefix('$') {
                Some(name) => match self.param(name)? {
                    ViewParam::Symbol { .. } => Ok(()),
                    ViewParam::Select { options, .. } => {
                        (options.iter()).try_for_each(|option| item_of(&option.value))
                    }
                    _ => Err(format!("{name} is no symbol or select param")),
                },
                None => item_of(item),
            },
        };
        let amount = |what: &str, said: &Option<String>| match said.as_deref() {
            None => Ok(()),
            Some(said) => match said.strip_prefix('$') {
                Some(name) => self.number(name),
                None => match said.parse::<rust_decimal::Decimal>() {
                    Ok(n) if n > rust_decimal::Decimal::ZERO => Ok(()),
                    _ => Err(format!("{what} is a decimal above zero or a $param")),
                },
            },
        };
        match action {
            ViewAction::SetParam { param, value } => self.param(param)?.takes(value),
            ViewAction::SetSymbol { symbol: of } => symbol(of),
            ViewAction::AskDraft { text } if text.trim().is_empty() => {
                Err("ask_draft has no text".to_owned())
            }
            ViewAction::AskDraft { text } => plain(text, &self.params),
            ViewAction::StageDraft {
                symbol: of,
                qty,
                price,
                ..
            } => {
                symbol(of)?;
                amount("qty", qty)?;
                amount("price", price)
            }
        }
    }

    /// `word` as sent before any control moves: each `$<param>` its default.
    ///
    /// # Errors
    /// A `$<name>` no param declares, or an expression.
    fn substituted(&self, word: &str) -> Result<String, String> {
        no_expression(word)?;
        let mut out = String::new();
        let mut rest = word;
        while let Some((before, name, after)) = reference(rest) {
            // `C00$strike000` is `strike`, then the word's own digits.
            let (param, digits) = (self.params.keys())
                .filter_map(|param| Some((param, name.strip_prefix(param.as_str())?)))
                .filter(|(_, digits)| digits.bytes().all(|b| b.is_ascii_digit()))
                .max_by_key(|(param, _)| param.len())
                .ok_or_else(|| format!("no param {name}"))?;
            out.push_str(before);
            out.push_str(&self.param(param)?.word());
            out.push_str(digits);
            rest = after;
        }
        out.push_str(rest);
        Ok(out)
    }

    /// Each part's node and why it can never be answered
    /// ([`crate::wire::data::never`]), its params at their defaults; of a sum
    /// that takes one, the text they make, which its place counts in.
    fn never(&self) -> Vec<(String, String)> {
        let mut out = Vec::new();
        for placed in self.nodes() {
            let drawn = match placed.node {
                ViewNode::Candles { source, .. } => Some(("candles", source)),
                ViewNode::Paths { source, .. } => Some(("paths", source)),
                _ => None,
            };
            if let Some((part, source)) = drawn
                && let Some(Ok(symbols)) =
                    (source.words.get("symbols")).map(|symbols| self.substituted(symbols))
                // A spread's legs are one item.
                && symbols.contains(',')
                && item_of(&symbols).is_err()
            {
                let why = format!(
                    "{part} draw one symbol, not {symbols}: put one a symbol in a `grid`, or all of them in a `table`"
                );
                out.push((placed.id.clone(), why));
            }
            for read in placed.reads().unwrap_or_default() {
                let words = (read.words.iter())
                    .map(|(word, value)| Ok((word.clone(), self.substituted(value)?)))
                    .collect::<Result<BTreeMap<_, _>, String>>();
                if let Ok(words) = words
                    && let Some(mut why) =
                        crate::wire::data::never(read.product, &words, &read.columns)
                {
                    if let Some(sums) = words.get(CALC)
                        && read.words.get(CALC) != Some(sums)
                        && why.starts_with("calc: ")
                    {
                        why = format!("{why}, in `{sums}`");
                    }
                    out.push((placed.id.clone(), why));
                }
            }
        }
        out
    }

    /// The symbol `words` read, its params at their defaults; a list's first.
    fn symbol(&self, words: &BTreeMap<String, String>) -> Option<Subject> {
        let symbols = self.substituted(words.get("symbols")?).ok()?;
        (symbols.parse().ok()).or_else(|| symbols.split(',').next()?.parse().ok())
    }
}

impl ViewParam {
    /// `params`: the view's, itself among them.
    fn sound(&self, name: &str, params: &BTreeMap<String, Self>) -> Result<(), String> {
        if !matches!(reference(&format!("${name}")), Some(("", whole, "")) if whole == name) {
            return Err("a name is lowercase letters, digits and _, no digit first".into());
        }
        match self {
            Self::Number {
                default,
                min,
                max,
                step,
            } => {
                if matches!((min, max), (Some(min), Some(max)) if min >= max) {
                    return Err("min is below max".into());
                }
                if step.is_some_and(|step| step <= 0.0) {
                    return Err("step is above zero".into());
                }
                self.takes(&ParamValue::Number(*default))
            }
            Self::Select { default, options } => {
                for (i, option) in options.iter().enumerate() {
                    no_expression(&option.value)?;
                    if let Some(label) = &option.label {
                        plain(label, params)?;
                    }
                    if options[..i].iter().any(|other| other.value == option.value) {
                        return Err(format!("{} is an option twice", option.value));
                    }
                }
                self.takes(&ParamValue::Word(default.clone()))
            }
            Self::Toggle { .. } => Ok(()),
            Self::Symbol { default } => item_of(default),
        }
    }

    fn takes(&self, value: &ParamValue) -> Result<(), String> {
        match (self, value) {
            (Self::Toggle { .. }, ParamValue::Toggle(_)) => Ok(()),
            (Self::Number { min, max, .. }, ParamValue::Number(n)) => {
                if min.is_some_and(|min| *n < min) || max.is_some_and(|max| *n > max) {
                    Err(format!("{n} is outside min and max"))
                } else {
                    Ok(())
                }
            }
            (Self::Select { options, .. }, ParamValue::Word(value)) => {
                if options.iter().any(|option| option.value == *value) {
                    Ok(())
                } else {
                    Err(format!("{value} is none of the options"))
                }
            }
            (Self::Symbol { .. }, ParamValue::Word(value)) => item_of(value),
            _ => Err("the value is not of the param's type".into()),
        }
    }

    /// Its default as a word of a read.
    fn word(&self) -> String {
        match self {
            Self::Number { default, .. } => default.to_string(),
            Self::Select { default, .. } | Self::Symbol { default } => default.clone(),
            Self::Toggle { default } => default.to_string(),
        }
    }
}

impl ViewNode {
    fn action(&self) -> Option<&ViewAction> {
        match self {
            Self::Card { action, .. } | Self::Stat { action, .. } | Self::Tick { action, .. } => {
                action.as_ref()
            }
            _ => None,
        }
    }

    /// The words it prints.
    fn texts(&self) -> Vec<&str> {
        fn labels(columns: &[TableColumn]) -> impl Iterator<Item = &str> {
            columns.iter().filter_map(|column| column.label.as_deref())
        }
        match self {
            Self::Card { title, .. } => title.as_deref().into_iter().collect(),
            Self::Section { title, .. } => vec![title],
            Self::Slider { label, .. }
            | Self::NumberInput { label, .. }
            | Self::Segmented { label, .. }
            | Self::Switch { label, .. }
            | Self::SymbolInput { label, .. } => label.as_deref().into_iter().collect(),
            Self::Stat { label, .. } => vec![label],
            Self::Table { columns, .. } | Self::Paths { columns, .. } => labels(columns).collect(),
            Self::Profile {
                marks: Some(marks), ..
            } => labels(&marks.columns)
                .chain(marks.foot.iter().filter_map(|foot| foot.label.as_deref()))
                .chain(
                    marks
                        .aside
                        .iter()
                        .filter_map(|aside| aside.label.as_deref()),
                )
                .collect(),
            Self::Levels { levels, .. } | Self::Candles { levels, .. } => {
                levels.iter().map(|level| level.label.as_str()).collect()
            }
            _ => Vec::new(),
        }
    }
}

impl<'a> Placed<'a> {
    /// Its own reads, a `repeat`'s without its template's.
    ///
    /// # Errors
    /// A binding that names no product outside a `repeat`, or gives the row words.
    fn reads(&self) -> Result<Vec<ViewRead<'a>>, String> {
        fn of<'a>(source: &'a ProductRead, columns: Vec<&'a str>) -> ViewRead<'a> {
            ViewRead {
                product: &source.product,
                words: &source.words,
                columns,
            }
        }
        fn names(columns: &[TableColumn]) -> impl Iterator<Item = &str> {
            columns.iter().map(|column| column.column.as_str())
        }
        let bound = |binding: &'a ViewBinding| match (&binding.product, self.row) {
            (Some(product), _) => Ok(ViewRead {
                product,
                words: &binding.words,
                columns: vec![&binding.column],
            }),
            (None, Some(row)) if binding.words.is_empty() => Ok(of(row, vec![&binding.column])),
            (None, Some(_)) => Err(format!("{}: a repeat's row takes no words", binding.column)),
            (None, None) => Err(format!(
                "{} names no product and is in no repeat",
                binding.column
            )),
        };
        let mut reads = match self.node {
            ViewNode::Stack { .. }
            | ViewNode::Grid { .. }
            | ViewNode::Card { .. }
            | ViewNode::Section { .. }
            | ViewNode::Slider { .. }
            | ViewNode::NumberInput { .. }
            | ViewNode::Segmented { .. }
            | ViewNode::Switch { .. }
            | ViewNode::SymbolInput { .. } => Vec::new(),
            ViewNode::Text { figures, .. } => (figures.values())
                .map(|figure| bound(&figure.value))
                .collect::<Result<_, _>>()?,
            ViewNode::Stat { value, delta, .. } => (std::iter::once(value).chain(delta))
                .map(bound)
                .collect::<Result<_, _>>()?,
            ViewNode::Tick { value, .. } => vec![bound(value)?],
            ViewNode::Table {
                source,
                columns,
                sort,
            } => vec![of(
                source,
                names(columns)
                    .chain(sort.iter().map(|sort| sort.column.as_str()))
                    .collect(),
            )],
            ViewNode::Payoff { source }
            | ViewNode::Smile { source }
            | ViewNode::Surface { source }
            | ViewNode::Repeat { source, .. } => vec![of(source, Vec::new())],
            ViewNode::Paths { source, columns } => vec![of(source, names(columns).collect())],
            ViewNode::Histogram { source, column } => vec![of(source, vec![column])],
            ViewNode::Profile {
                source,
                columns,
                marks,
                line,
            } => {
                let mut reads = vec![of(source, columns.iter().map(String::as_str).collect())];
                reads.extend(marks.iter().map(|marks| {
                    ViewRead {
                        product: &marks.product,
                        words: &marks.words,
                        columns: names(&marks.columns)
                            .chain(marks.foot.iter().map(|foot| foot.column.as_str()))
                            .chain(marks.aside.iter().map(|aside| aside.column.as_str()))
                            .collect(),
                    }
                }));
                reads.extend(line.iter().map(|line| ViewRead {
                    product: &line.product,
                    words: &line.words,
                    columns: vec![&line.column],
                }));
                reads
            }
            ViewNode::Levels { price, levels } => std::iter::once(price)
                .chain(levels.iter().map(|level| &level.value))
                .map(bound)
                .collect::<Result<_, _>>()?,
            ViewNode::Candles { source, levels } => std::iter::once(Ok(of(source, Vec::new())))
                .chain(levels.iter().map(|level| bound(&level.value)))
                .collect::<Result<_, _>>()?,
        };
        if let Some(
            ViewAction::SetSymbol {
                symbol: ViewSymbol::Row(of_row),
            }
            | ViewAction::StageDraft {
                symbol: ViewSymbol::Row(of_row),
                ..
            },
        ) = self.node.action()
            && let Some(row) = self.row
        {
            reads.push(of(row, vec![&of_row.column]));
        }
        Ok(reads)
    }
}

/// `product` as a view may bind it: no [`DENIED_ROOTS`] root, then `drawn`,
/// the `/read/` route its node draws, else a `GET /get/<product>` word.
fn admitted(product: &str, drawn: Option<&str>) -> Result<(), String> {
    let root = product.split('/').next().unwrap_or_default();
    if DENIED_ROOTS.contains(&root) {
        return Err(format!("a view may not read {root}"));
    }
    if let Some(route) = drawn {
        return if product == route {
            Ok(())
        } else {
            Err(format!("it draws {route}, not {product}"))
        };
    }
    let word = |part: &str| {
        !part.is_empty()
            && (part.bytes()).all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
    };
    if product.split('.').all(word) {
        Ok(())
    } else {
        Err(format!(
            "{product} is no product: a core word or <plugin>.<name>"
        ))
    }
}

/// The first `$<name>` in `text`, with what is before and after it; a `$`
/// before no lowercase word (`index:$SPX`) is literal.
fn reference(text: &str) -> Option<(&str, &str, &str)> {
    text.match_indices('$').find_map(|(at, _)| {
        let after = &text[at + 1..];
        let end = after
            .bytes()
            .take_while(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || *b == b'_')
            .count();
        let (name, rest) = after.split_at(end);
        (name.starts_with(|c: char| !c.is_ascii_digit())).then_some((&text[..at], name, rest))
    })
}

/// A template's braces are refused: a word takes `$<param>` and nothing is computed.
fn no_expression(text: &str) -> Result<(), String> {
    if text.contains("${") || text.contains("{{") {
        return Err(format!("{text}: a view holds no expression"));
    }
    Ok(())
}

/// Printed text: no markup, no expression and none of `params`, whose value it
/// would not show; any other `$` is literal (`Revenue $bn`).
fn plain(text: &str, params: &BTreeMap<String, ViewParam>) -> Result<(), String> {
    no_expression(text)?;
    no_markup(text)?;
    let mut rest = text;
    while let Some((_, name, after)) = reference(rest) {
        if params.contains_key(name) {
            return Err(format!("{text}: text takes no ${name}"));
        }
        rest = after;
    }
    Ok(())
}

fn no_markup(text: &str) -> Result<(), String> {
    let tag = |at: usize| {
        text[at + 1..]
            .starts_with(|c: char| c.is_ascii_alphabetic() || matches!(c, '/' | '!' | '?'))
    };
    if text.match_indices('<').any(|(at, _)| tag(at)) {
        return Err(format!("{text}: text holds no markup"));
    }
    Ok(())
}

/// Whether `item` is one, as `equity:SPY`.
fn item_of(item: &str) -> Result<(), String> {
    (item.parse::<Subject>().map(|_| ())).map_err(|_| format!("{item} is no item, as equity:SPY"))
}

/// How far one node of a view can be drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum NodeStatus {
    Ready,
    /// A need no linked, on provider serves.
    MissingData,
    /// A product or column nobody holds.
    NotBuilt,
}

/// One node of a view as [`view_readiness`] judges it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct NodeReadiness {
    /// `root`, `root.children[1]`, `root.children[1].template`.
    pub node_id: String,
    pub status: NodeStatus,
    /// `Ready: bars from Yahoo`, `Needs order book on equities: link Schwab`,
    /// `Not built: no product acme.flow`.
    pub detail: String,
    /// The products it reads, each once; none, a layout part or a control.
    pub products: Vec<String>,
    /// Each need they come to.
    pub needs: Vec<NeedPlan>,
}

/// Each node of `props`, props [`check`] takes, judged on what it reads of
/// `world` with every param at its default, on the class of its `symbols`.
#[must_use]
pub fn view_readiness(props: &ViewProps, world: &World) -> Vec<NodeReadiness> {
    (props.nodes().into_iter())
        .map(|placed| {
            let (mut products, mut needs) = (Vec::new(), Vec::new());
            let (mut gone, mut short) = (Vec::new(), Vec::new());
            // `under`: the sum a read is under, as its sentence opens; none for a part's own.
            let mut judge = |read: &ViewRead<'_>, under: &str| {
                if read.product != CALC && !products.iter().any(|one| one == read.product) {
                    products.push(read.product.to_owned());
                }
                let push = |to: &mut Vec<String>, why: String| {
                    let why = format!("{under}{why}");
                    if !to.contains(&why) {
                        to.push(why);
                    }
                };
                match read.plans(props, world) {
                    Ok(plans) => {
                        if plans.iter().any(|plan| plan.asks.is_empty()) {
                            push(&mut short, world.sentence(&plans));
                        }
                        for plan in plans {
                            if !needs.contains(&plan) {
                                needs.push(plan);
                            }
                        }
                    }
                    Err(why) => push(&mut gone, why),
                }
            };
            for read in placed.reads().unwrap_or_default() {
                judge(&read, "");
                for (sum, product, words) in read.under(props) {
                    let under = ViewRead {
                        product: &product,
                        words: &words,
                        columns: Vec::new(),
                    };
                    judge(&under, &format!("{sum}: "));
                }
            }
            let (status, detail) = if !gone.is_empty() {
                (NodeStatus::NotBuilt, gone.join("; "))
            } else if !short.is_empty() {
                (NodeStatus::MissingData, short.join("; "))
            } else {
                (NodeStatus::Ready, world.sentence(&needs))
            };
            NodeReadiness {
                node_id: placed.id,
                status,
                detail,
                products,
                needs,
            }
        })
        .collect()
}

/// A part of a view with no data, as the verb that wrote the view answers it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct ShortPart {
    /// Its place in the view: `root`, `root.children[1]`, `root.children[1].template`.
    pub node_id: String,
    /// `missing_data` or `not_built`, never `ready`.
    pub status: NodeStatus,
    /// `Needs order book on equities: link Schwab`, `Not built: no product acme.flow`.
    pub detail: String,
}

/// The nodes of `props` [`view_readiness`] does not judge ready.
#[must_use]
pub fn short(props: &ViewProps, world: &World) -> Vec<ShortPart> {
    (view_readiness(props, world).into_iter())
        .filter(|node| node.status != NodeStatus::Ready)
        .map(|node| ShortPart {
            node_id: node.node_id,
            status: node.status,
            detail: node.detail,
        })
        .collect()
}

impl ViewRead<'_> {
    /// Each read its sums make, its params at their defaults, beside the sum
    /// that first names it.
    fn under(&self, props: &ViewProps) -> Vec<(String, String, BTreeMap<String, String>)> {
        let words = (self.words.iter())
            .map(|(word, value)| Ok((word.clone(), props.substituted(value)?)))
            .collect::<Result<BTreeMap<_, _>, String>>();
        words.map_or_else(
            |_| Vec::new(),
            |words| crate::wire::sums::under(self.product, &words),
        )
    }

    /// Each need it comes to in `world`, its sums' reads aside.
    ///
    /// # Errors
    /// The sentence naming the product or column nobody holds.
    fn plans(&self, props: &ViewProps, world: &World) -> Result<Vec<NeedPlan>, String> {
        let class = props.symbol(self.words).and_then(|symbol| symbol.class());
        let product = self.product;
        if product == CALC {
            return Ok(Vec::new());
        }
        if [PAYOFF_READ, SURFACE_READ].contains(&product) {
            // Both routes price off the chain.
            return Ok(world.plans(None, &[world.need("chains")], class));
        }
        let gone = || readiness::words::not_built("product", product);
        let Some((id, name)) = product.split_once('.') else {
            return match crate::wire::routes::core_product(product) {
                Some(_) => Ok(world.plans(None, &[world.need(product)], class)),
                None => Err(gone()),
            };
        };
        let (m, decl) = (world.plugin(id))
            .and_then(|m| Some((m, m.products.iter().find(|p| p.name == name)?)))
            .ok_or_else(gone)?;
        let sums = (self.words.get(CALC))
            .and_then(|text| Calc::parse(&props.substituted(text).ok()?).ok());
        let held = |column: &&str| {
            taji_plugin::KERNELS.contains(column)
                || decl.columns.iter().any(|one| one.name == **column)
                || (sums.iter().flat_map(Calc::names)).any(|name| name == *column)
        };
        match self.columns.iter().find(|column| !held(column)) {
            Some(column) => Err(readiness::words::not_built(
                "column",
                &format!("{column} of {product}"),
            )),
            None => Ok(world.plans(Some(m), &decl.needs, class)),
        }
    }
}

/// Why props were refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refused {
    /// The kind holds no props (`no_props`).
    NoProps,
    /// They do not fit the kind's schema (`bad_props`): serde's sentence.
    Bad(String),
}

/// `props` held to `kind`'s schema. `null` passes for every kind: on a stock
/// kind it is a pane not yet configured, which the window draws as an empty
/// state (the Gallery, the dock, the composer and `set_kind` make one, and
/// `set_kind` clears props); on any other kind it is the props it holds.
pub fn check(kind: &str, props: &Value) -> Result<(), Refused> {
    fn fits<T: serde::de::DeserializeOwned>(props: &Value) -> Result<(), Refused> {
        T::deserialize(props)
            .map(|_| ())
            .map_err(|why| Refused::Bad(why.to_string()))
    }
    fn counted<T: serde::de::DeserializeOwned>(
        props: &Value,
        sound: impl Fn(T) -> Result<(), &'static str>,
    ) -> Result<(), Refused> {
        let props = T::deserialize(props).map_err(|why| Refused::Bad(why.to_string()))?;
        sound(props).map_err(|why| Refused::Bad(why.to_owned()))
    }
    match (kind, props) {
        (_, Value::Null) => Ok(()),
        (TABLE, _) => fits::<TableProps>(props),
        (CARD, _) => fits::<CardProps>(props),
        (CALENDAR, _) => fits::<CalendarProps>(props),
        (PROFILE, _) => counted(props, |p: ProfileProps| match p.columns.len() {
            1 | 2 => Ok(()),
            _ => Err("a profile draws one or two columns"),
        }),
        (LEVELS, _) => counted(props, |p: LevelsProps| {
            let symbols = |level: &Level| matches!(level, Level::Column(level) if level.words.contains_key("symbols"));
            if !(1..=12).contains(&p.levels.len()) {
                Err("a levels pane lists one to twelve levels")
            } else if p.levels.iter().any(symbols) {
                Err("a level's words carry no `symbols`: they are the chart's")
            } else {
                Ok(())
            }
        }),
        (VIEW, _) => view_of(props)
            .and_then(|view| view.sound())
            .map_err(Refused::Bad),
        _ => Err(Refused::NoProps),
    }
}

/// `props` as a view, a later version's refused before what it adds is.
///
/// # Errors
/// The sentence naming the version, or the innermost node that does not fit and why.
fn view_of(props: &Value) -> Result<ViewProps, String> {
    match props.get("v").and_then(Value::as_u64) {
        Some(v) if v > VIEW_V => Err(format!(
            "this view is written for a later Taji (version {v}; this one reads {VIEW_V})"
        )),
        _ => ViewProps::deserialize(props).map_err(|why| {
            let node = props.get("root").and_then(|root| misfit("root", root));
            node.unwrap_or_else(|| why.to_string())
        }),
    }
}

/// The innermost node of `node`, at `id`, that fits no [`ViewNode`], and why.
fn misfit(id: &str, node: &Value) -> Option<String> {
    let why = ViewNode::deserialize(node).err()?;
    (node["children"]
        .as_array()
        .into_iter()
        .flatten()
        .enumerate())
    .map(|(i, child)| (format!("{id}.children[{i}]"), child))
    .chain(
        node.get("template")
            .map(|one| (format!("{id}.template"), one)),
    )
    .find_map(|(id, child)| misfit(&id, child))
    .or_else(|| Some(format!("{id}: {why}")))
}

/// Refuses a view's `props`, which [`check`] takes, for a part that can never
/// be answered; one `held` has already, as an older build took it, is not this
/// write's. Boot, a recipe and a view still being written ask [`check`] alone.
///
/// # Errors
/// [`Refused::Bad`]: the part's node and why.
pub fn answerable(kind: &str, props: &Value, held: &Value) -> Result<(), Refused> {
    let never = |props| view_of(props).map_or_else(|_| Vec::new(), |view| view.never());
    if kind != VIEW {
        return Ok(());
    }
    let parts = never(props);
    let had = if parts.is_empty() {
        Vec::new()
    } else {
        never(held)
    };
    match (parts.iter()).find(|(_, why)| !had.iter().any(|(_, was)| was == why)) {
        Some((node, why)) => Err(Refused::Bad(format!("{node}: {why}"))),
        None => Ok(()),
    }
}

/// What `layout/set_props` writes.
#[derive(Debug, Clone, PartialEq)]
pub enum PropsWrite {
    /// The props, whole.
    Whole(Value),
    /// Edits of the props held (RFC 6902), every one or none.
    Edits(Vec<PatchOperation>),
}

/// Why a [`PropsWrite`] was not made.
#[derive(Debug, PartialEq, Eq)]
pub enum Unwritten {
    /// A `test` failed at this path (`changed`).
    Changed(PointerBuf),
    /// As [`check`] refuses, a path that is not there included.
    Refused(Refused),
}

impl PropsWrite {
    /// The places of `held` it stands on: the whole, or each path its edits
    /// name but a `test`'s, which says for itself what it stands on. An insert
    /// or a remove in a list moves the items after it, so it stands on the list.
    #[must_use]
    pub fn places(&self, held: &Value) -> Vec<PointerBuf> {
        let Self::Edits(edits) = self else {
            return vec![PointerBuf::root()];
        };
        let seat = |path: &Pointer| match path.parent() {
            Some(list) if held.pointer(list.as_str()).is_some_and(Value::is_array) => list.to_buf(),
            _ => path.to_buf(),
        };
        (edits.iter())
            .flat_map(|edit| match edit {
                PatchOperation::Add(op) => vec![seat(&op.path)],
                PatchOperation::Remove(op) => vec![seat(&op.path)],
                PatchOperation::Replace(op) => vec![op.path.clone()],
                PatchOperation::Move(op) => vec![seat(&op.from), seat(&op.path)],
                PatchOperation::Copy(op) => vec![op.from.clone(), seat(&op.path)],
                PatchOperation::Test(_) => Vec::new(),
            })
            .collect()
    }

    /// The props it makes of `held`, held to `kind`'s schema.
    ///
    /// # Errors
    /// [`Unwritten`]; nothing is made.
    pub fn over(self, kind: &str, held: &Value) -> Result<Value, Unwritten> {
        if schema(kind).is_none() {
            return Err(Unwritten::Refused(Refused::NoProps));
        }
        let props = match self {
            Self::Whole(props) => props,
            Self::Edits(edits) => {
                let bytes = |value: &Value| value.to_string().len();
                let mut props = held.clone();
                let mut most = bytes(held);
                for edit in &edits {
                    // Before it is made: each copy can double the props.
                    most += match edit {
                        PatchOperation::Add(op) => bytes(&op.value),
                        PatchOperation::Replace(op) => bytes(&op.value),
                        PatchOperation::Copy(op) => {
                            props.pointer(op.from.as_str()).map_or(0, bytes)
                        }
                        _ => 0,
                    };
                    if most > crate::wire::MAX_BODY {
                        let why =
                            "the edits would make the props larger than 16 MiB: write or copy less";
                        return Err(Unwritten::Refused(Refused::Bad(why.into())));
                    }
                    json_patch::patch(&mut props, std::slice::from_ref(edit)).map_err(
                        |failed| {
                            let path = match (&failed.kind, edit) {
                                (PatchErrorKind::InvalidFromPointer, PatchOperation::Move(op)) => {
                                    &op.from
                                }
                                (PatchErrorKind::InvalidFromPointer, PatchOperation::Copy(op)) => {
                                    &op.from
                                }
                                _ => &failed.path,
                            };
                            let why = match &failed.kind {
                                PatchErrorKind::TestFailed => {
                                    return Unwritten::Changed(path.clone());
                                }
                                PatchErrorKind::InvalidPointer
                                | PatchErrorKind::InvalidFromPointer => missing(&props, path),
                                kind => format!("{path}: {kind}"),
                            };
                            Unwritten::Refused(Refused::Bad(why))
                        },
                    )?;
                }
                props
            }
        };
        check(kind, &props).map_err(Unwritten::Refused)?;
        Ok(props)
    }
}

/// The first part of `path` that `props` lacks, and the names beside it.
fn missing(props: &Value, path: &Pointer) -> String {
    let mut at = PointerBuf::root();
    let mut here = props;
    for token in path.tokens() {
        let within = if at.is_root() {
            "the props".to_owned()
        } else {
            at.to_string()
        };
        at.push_back(&token);
        if let Some(next) = props.pointer(at.as_str()) {
            here = next;
            continue;
        }
        let name = token.decoded();
        return match here {
            Value::Object(members) if members.is_empty() => format!("no {name} in {within}: empty"),
            Value::Object(members) => {
                let names: Vec<&str> = members.keys().map(String::as_str).collect();
                format!("no {name} in {within}: it has {}", names.join(", "))
            }
            Value::Array(items) => format!(
                "no {name} in {within}: a list of {}, counted from 0",
                items.len()
            ),
            _ => format!("no {name} in {within}: it is one value"),
        };
    }
    "the props are replaced, not removed".to_owned()
}

/// Each of `places` where `held` is not what `known`, the props as the agent
/// last knew them, has there, with what `held` has: `known` is told it, so a
/// second ask finds none. A place in a list whose part there is another
/// answers the list: neighbours can hold the same value.
pub fn unseen(known: &mut Value, held: &Value, places: &[PointerBuf]) -> Map<String, Value> {
    let mut now = Map::new();
    for place in places {
        let level = |known: &Value, at: &Pointer, equal: fn(&Value, &Value) -> bool| match (
            known.pointer(at.as_str()),
            held.pointer(at.as_str()),
        ) {
            (Some(known), Some(held)) => equal(known, held),
            (None, None) => true,
            _ => false,
        };
        let list = in_list(held, place).filter(|(_, part)| !level(known, part, same_part));
        if let Some((list, _)) = list {
            now.extend([tell(known, held, &list)]);
        } else if !level(known, place, same) {
            now.extend([tell(known, held, place)]);
        }
    }
    now
}

/// The outermost list of `held` that `place` is in, and the part of it that is.
fn in_list(held: &Value, place: &Pointer) -> Option<(PointerBuf, PointerBuf)> {
    let mut list = PointerBuf::root();
    for token in place.tokens() {
        let mut part = list.clone();
        part.push_back(&token);
        if held.pointer(list.as_str())?.is_array() {
            return Some((list, part));
        }
        list = part;
    }
    None
}

/// Whether two parts of a list are one, moved by no more than a hand moves
/// there: a table's sort.
fn same_part(one: &Value, other: &Value) -> bool {
    fn unsorted(part: &Value) -> Value {
        match part {
            Value::Object(members) => (members.iter())
                .filter(|(name, _)| *name != "sort" || part["type"] != "table")
                .map(|(name, value)| (name.clone(), unsorted(value)))
                .collect(),
            Value::Array(parts) => parts.iter().map(unsorted).collect(),
            value => value.clone(),
        }
    }
    same(&unsorted(one), &unsorted(other))
}

/// Equal as a `test` judges it: the window posts back `60` where `60.0` was written.
fn same(one: &Value, other: &Value) -> bool {
    let test = PatchOperation::Test(TestOperation {
        path: PointerBuf::root(),
        value: one.clone(),
    });
    json_patch::patch(&mut other.clone(), &[test]).is_ok()
}

/// View props `props` with each control a hand has moved since `left` where
/// `now` has it.
fn steered(props: &Value, left: &Value, now: &Value) -> Value {
    let mut props = props.clone();
    let params = props.get_mut("params").and_then(Value::as_object_mut);
    for (name, param) in params.into_iter().flatten() {
        let set = |of: &Value| of["params"][name].get("default").cloned();
        if let (Some(was), Some(is)) = (set(left), set(now))
            && !same(&was, &is)
        {
            param["default"] = is;
        }
    }
    props
}

/// Whether `kind`'s props `now` are `left` but for what a hand sets in a view:
/// its controls, and its tables' sorts.
#[must_use]
pub fn as_left(kind: &PaneKindRecord, now: &Value, left: &Value) -> bool {
    now == left || word(kind) == VIEW && same_part(&steered(left, left, now), now)
}

/// `kind`'s props `now` with what a write made of `from` in `to` made there
/// too. In a view that is the parts it changed alone: another's elsewhere
/// stand, and a control a hand has moved since stays where it is; one this Taji
/// cannot read goes back whole. `None` where another change is in the way, or
/// leaves props `kind` refuses.
#[must_use]
pub fn made(kind: &PaneKindRecord, now: &Value, from: &Value, to: &Value) -> Option<Value> {
    if now == from || unread(kind, to).is_some() && as_left(kind, now, from) {
        return Some(to.clone());
    }
    if word(kind) != VIEW {
        return None;
    }
    let (mut known, to) = (steered(from, from, now), steered(to, from, now));
    let edits = PropsWrite::Edits(json_patch::diff(&known, &to).0);
    let clear = unseen(&mut known, now, &edits.places(now)).is_empty();
    clear.then(|| edits.over(VIEW, now).ok()).flatten()
}

/// `known` given what `held` has at `place`, and that place and value, `null`
/// for none; where `known` lacks what `place` is in, at the nearest place
/// above it that both have.
pub fn tell(known: &mut Value, held: &Value, place: &Pointer) -> (String, Value) {
    let mut at = place.to_buf();
    loop {
        let now = held.pointer(at.as_str());
        if let (Some(was), Some(now)) = (known.pointer_mut(at.as_str()), now) {
            *was = now.clone();
            return (at.to_string(), now.clone());
        }
        if let Some((parent, name)) = at.split_back()
            && let Some(Value::Object(was)) = known.pointer_mut(parent.as_str())
            && held.pointer(parent.as_str()).is_some_and(Value::is_object)
        {
            match now {
                Some(now) => was.insert(name.decoded().into_owned(), now.clone()),
                None => was.remove(&*name.decoded()),
            };
            return (at.to_string(), now.cloned().unwrap_or_default());
        }
        at.pop_back();
    }
}

/// Why this Taji cannot read `props`, stored on a `kind` pane, and who may have
/// written a part it has no name for; `None` where it can ([`check`]).
#[must_use]
pub fn unread(kind: &PaneKindRecord, props: &Value) -> Option<String> {
    let word = word(kind);
    match check(&word, props).err()? {
        Refused::NoProps => Some(format!("{word} panes hold no props")),
        Refused::Bad(why) if why.contains("unknown field") || why.contains("unknown variant") => {
            Some(format!("{why}; a newer Taji may have made it"))
        }
        Refused::Bad(why) => Some(why),
    }
}

/// `kind`'s word, as [`check`], [`schema`] and [`title`] take it.
#[must_use]
pub fn word(kind: &PaneKindRecord) -> String {
    match serde_json::to_value(kind) {
        Ok(Value::String(word)) => word,
        _ => unreachable!("a pane kind serializes to its word"),
    }
}

/// The view a `kind` pane holding `props` draws; `None` for another kind, or one not yet configured.
#[must_use]
pub fn view(kind: &PaneKindRecord, props: &Value) -> Option<ViewProps> {
    (word(kind) == VIEW).then(|| view_of(props).ok())?
}

/// `kind`'s props schema; `None` for a kind that holds none.
#[must_use]
pub fn schema(kind: &str) -> Option<Schema> {
    match kind {
        TABLE => Some(schemars::schema_for!(TableProps)),
        CARD => Some(schemars::schema_for!(CardProps)),
        PROFILE => Some(schemars::schema_for!(ProfileProps)),
        LEVELS => Some(schemars::schema_for!(LevelsProps)),
        VIEW => Some(schemars::schema_for!(ViewProps)),
        CALENDAR => Some(schemars::schema_for!(CalendarProps)),
        _ => None,
    }
}

/// What a docked `kind` pane holding `props` keeps current: a card's
/// study, a table pane's stored table. An id that is not a uuid names none.
#[must_use]
pub fn kept(kind: &PaneKindRecord, props: &Value) -> Option<Kept> {
    let id = |id: &str| uuid::Uuid::parse_str(id).ok().map(|id| id.to_string());
    match word(kind).as_str() {
        CARD => match CardProps::deserialize(props).ok()? {
            CardProps::Study(card) => id(&card.study).map(Kept::Study),
            CardProps::Product(_) | CardProps::Indicator(_) => None,
        },
        TABLE => match TableProps::deserialize(props).ok()?.source {
            TableSource::Table(stored) => id(&stored.table).map(Kept::Table),
            TableSource::Product(_) => None,
        },
        _ => None,
    }
}

/// What `desk` keeps current, each once: what each pane of every layout,
/// active or shelved, keeps ([`kept`]), then each stored table a column the
/// desk names reads ([`Desk::columns`]). An id that is not a uuid names none.
#[must_use]
pub fn named(desk: &Desk) -> Vec<Kept> {
    let active = (desk.layout.as_grid().into_iter())
        .flat_map(PaneLayout::panes_iter)
        .filter_map(|(_, pane)| pane.as_any().downcast_ref::<KindPane>())
        .filter_map(|pane| kept(&pane.kind, &pane.props));
    let shelved = (desk.layouts.iter())
        .filter_map(|slot| slot.shelved.as_ref())
        .flat_map(|shelf| &shelf.panes)
        .filter_map(|pane| kept(&pane.kind, &pane.props));
    let tables = (desk.columns())
        .filter_map(|named| match named.column {
            ColumnRef::Tool(tool) => uuid::Uuid::parse_str(&tool.table).ok(),
            ColumnRef::Product(_) => None,
        })
        .map(|id| Kept::Table(id.to_string()));
    let mut out: Vec<Kept> = Vec::new();
    for view in active.chain(shelved).chain(tables) {
        if !out.contains(&view) {
            out.push(view);
        }
    }
    out
}

/// What a `kind` pane holding `props` is badged on: a `taji.table` pane's
/// stored table that `shelf` holds, with its columns' signals where it reads,
/// an indicator card's indicator as `indicator` resolves it, a table or card
/// over a product `written` says a written plugin serves, on whichever column
/// a study of its rows tested;
/// `None` for any other pane.
pub fn badged(
    kind: &PaneKindRecord,
    props: &Value,
    shelf: &Shelf,
    indicator: impl FnOnce(&str) -> Option<Signal>,
    written: impl FnOnce(&str) -> bool,
) -> Option<Signal> {
    let word = word(kind);
    match (word.as_str(), kept(kind, props)) {
        (TABLE, Some(Kept::Table(id))) => Some(match &shelf.table(&id)?.table {
            Some(table) => table.signal(),
            None => Signal::Table {
                id,
                columns: Vec::new(),
            },
        }),
        (CARD, _) if let Ok(CardProps::Indicator(card)) = CardProps::deserialize(props) => {
            indicator(&card.indicator)
        }
        _ => (product(&word, props).filter(|product| written(product)))
            .map(|product| Signal::Written(product.to_owned())),
    }
}

/// The product a `kind` pane holding `props` reads: a `taji.table`'s source
/// or a `taji.card`'s, `<id>.<name>` or a core word; `None` for any other
/// source or kind. Its state and `origin` are judged by it.
#[must_use]
pub fn product<'a>(kind: &str, props: &'a Value) -> Option<&'a str> {
    read(kind, props)?.get("product")?.as_str()
}

/// The words a `kind` pane holding `props` reads [`product`] with; none
/// where it reads none.
#[must_use]
pub fn asked_words(kind: &str, props: &Value) -> BTreeMap<String, String> {
    (read(kind, props)
        .and_then(|read| read.get("words")?.as_object())
        .into_iter())
    .flatten()
    .filter_map(|(word, value)| Some((word.clone(), value.as_str()?.to_owned())))
    .collect()
}

/// A table's source, a card's props: where its product and words are.
fn read<'a>(kind: &str, props: &'a Value) -> Option<&'a Value> {
    match kind {
        TABLE => props.get("source"),
        CARD => Some(props),
        _ => None,
    }
}

/// Whether the window asks a provider pinned to a `kind` pane for what it
/// draws: a chart, a kind whose window half declares its `source`
/// (`Pane.source`), or a stock pane where some read of its `props` names no
/// provider and is of a core product, a plugin's own being its plugin's alone
/// to serve and `calc` of no provider.
#[must_use]
pub fn takes_pin(kind: &PaneKindRecord, props: &Value) -> bool {
    fn unnamed(props: &Value) -> bool {
        match props {
            Value::Object(held) => {
                let core = (held.get("product").and_then(Value::as_str))
                    .is_some_and(|product| product != "calc" && !product.contains('.'));
                let named =
                    (held.get("words")).is_some_and(|words| words.get("provider").is_some());
                (core && !named) || held.values().any(unnamed)
            }
            Value::Array(held) => held.iter().any(unnamed),
            _ => false,
        }
    }
    match kind {
        PaneKindRecord::Chart
        | PaneKindRecord::Ladder
        | PaneKindRecord::Chain
        | PaneKindRecord::News
        | PaneKindRecord::Financials
        | PaneKindRecord::Filings
        | PaneKindRecord::Calendar
        | PaneKindRecord::Screener => true,
        PaneKindRecord::Plugin(kind) => {
            [TABLE, CARD, PROFILE, LEVELS, VIEW].contains(&kind.as_str()) && unnamed(props)
        }
        _ => false,
    }
}

/// What a stock pane's title is worded from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Named<'a> {
    /// A product's `description`.
    Product(&'a str),
    /// A stored study's title: the question of the playbook it ran from,
    /// else [`crate::study::card::title`].
    Study(&'a str),
    /// A stored table's title.
    Table(&'a str),
}

/// The title the kernel words for a `kind` pane holding `props`, by
/// `words`, the desk's and the registry's lookup; `None` for a kind that is
/// not stock, props not configured or refused, or a source `words` does not
/// know, where the window shows the kind's label.
pub fn title(
    kind: &str,
    props: &Value,
    words: impl Fn(Named<'_>) -> Option<String>,
) -> Option<String> {
    match kind {
        TABLE => {
            let props = TableProps::deserialize(props).ok()?;
            props.title.or_else(|| match props.source {
                TableSource::Product(read) => words(Named::Product(&read.product)),
                TableSource::Table(stored) => words(Named::Table(&stored.table)),
            })
        }
        VIEW => view_of(props).ok()?.title,
        CALENDAR => CalendarProps::deserialize(props).ok()?.title,
        CARD => match CardProps::deserialize(props).ok()? {
            CardProps::Study(card) => {
                let title = words(Named::Study(&card.study))?;
                Some(match card.part.and_then(CardPart::label) {
                    Some(label) => format!("{label} · {title}"),
                    None => title,
                })
            }
            CardProps::Product(card) => words(Named::Product(&card.product)),
            CardProps::Indicator(card) => Some(card.title.unwrap_or(card.indicator)),
        },
        PROFILE => {
            let props = ProfileProps::deserialize(props).ok()?;
            props
                .title
                .or_else(|| words(Named::Product(&props.source.product)))
        }
        LEVELS => Some(
            LevelsProps::deserialize(props)
                .ok()?
                .title
                .unwrap_or_else(|| "Levels".to_owned()),
        ),
        _ => None,
    }
}

/// The study or table `id` stored under `dir`'s `sub` as `T`; `None` for one
/// that does not read.
pub(crate) fn file<T: serde::de::DeserializeOwned>(
    dir: Option<&Path>,
    sub: &str,
    id: &str,
) -> Option<T> {
    // An id from props names a file under the desk's directory, never a path.
    let plain = |c: char| c.is_ascii_alphanumeric() || c == '-' || c == '_';
    if id.is_empty() || !id.chars().all(plain) {
        return None;
    }
    let body = std::fs::read(dir?.join(sub).join(format!("{id}.json"))).ok()?;
    serde_json::from_slice(&body).ok()
}

/// The words [`title`] takes on a desk whose studies and tables are `shelf`'s:
/// a plugin product's description, else a core product's summary; a stored
/// study's title ([`crate::study::shelf::Study::title`]) or table's. A study
/// still running and run from no playbook, or an id the desk does not store,
/// has none.
#[must_use]
pub fn words(named: Named<'_>, shelf: &Shelf, manifests: &[Manifest]) -> Option<String> {
    match named {
        Named::Product(product) => (manifests.iter())
            .flat_map(|m| m.products.iter().map(move |p| (m, p)))
            .find(|(m, p)| product == format!("{}.{}", m.id, p.name))
            .map(|(_, p)| p.description.clone())
            .or_else(|| crate::wire::routes::product_summary(product)),
        Named::Study(id) => shelf.study(id)?.title.clone(),
        Named::Table(id) => shelf.table(id)?.title.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::desks_dir::{STUDIES, TABLES};
    use serde_json::json;

    /// `text`, an object written with bare keys, as JSON.
    fn quoted(text: &str) -> Value {
        let mut json = String::new();
        let mut inside = false;
        let mut chars = text.chars().peekable();
        while let Some(c) = chars.next() {
            if inside || !c.is_ascii_alphabetic() {
                inside ^= c == '"';
                json.push(c);
                continue;
            }
            let mut word = c.to_string();
            while let Some(next) = chars.next_if(|c| c.is_ascii_alphanumeric() || *c == '_') {
                word.push(next);
            }
            if chars.peek() == Some(&':') {
                word = format!("\"{word}\"");
            }
            json.push_str(&word);
        }
        serde_json::from_str(&json).unwrap_or_else(|why| panic!("{why}: {json}"))
    }

    /// Every chat opens with this guide, so a wrong word in it is refused in every first view.
    #[test]
    fn the_guide_a_chat_opens_with_shows_a_view_that_is_taken_and_names_every_node() {
        let path = concat!(
            env!("TAJI_CHECKOUT"),
            "/agent/skills/taji/references/view.md"
        );
        let guide = std::fs::read_to_string(path).unwrap();
        let shown = guide.split("```").nth(1).unwrap().trim();
        let shown = quoted(shown.strip_prefix("call ").unwrap());
        let body = &shown["body"];
        assert_eq!(body["kind"], VIEW);
        assert!(check(VIEW, &body["props"]).is_ok(), "{body}");
        assert_eq!(answerable(VIEW, &body["props"], &Value::Null), Ok(()));
        let schema = serde_json::to_value(schemars::schema_for!(ViewProps)).unwrap();
        let named = |def: &str| -> Vec<String> {
            (schema["$defs"][def]["oneOf"].as_array().unwrap().iter())
                .map(|one| {
                    one["properties"]["type"]["const"]
                        .as_str()
                        .unwrap()
                        .to_owned()
                })
                .collect()
        };
        for name in named("ViewNode") {
            assert!(
                guide.contains(&format!("`{name}")),
                "{name} is not in {path}"
            );
        }
        // A node that draws one route alone is refused any other, so the guide says which, and the word other reads spell `expiry`.
        for name in (named("ViewAction").into_iter())
            .chain(["options/payoff", "options/surface", "`expiries`"].map(str::to_owned))
        {
            assert!(guide.contains(&name), "{name} is not in {path}");
        }
        let edit = guide.split("```").nth(3).unwrap().trim();
        let edit = quoted(edit.strip_prefix("call ").unwrap());
        let made = edits(edit["body"]["edits"].clone())
            .over(VIEW, &body["props"])
            .expect("an edit of the view shown above it");
        assert_ne!(made, body["props"], "{edit}");
        assert_eq!(answerable(VIEW, &made, &Value::Null), Ok(()));
    }

    fn edits(edits: Value) -> PropsWrite {
        PropsWrite::Edits(serde_json::from_value(edits).expect("a JSON Patch"))
    }

    /// The first part missing is the one named, as the edits before it left the
    /// props; each copy of the whole into itself doubles it.
    #[test]
    fn set_props_refuses_a_path_that_is_not_there_and_props_larger_than_a_whole_write_sends() {
        let held = view(json!({"type": "stack", "children": []}));
        for (edit, words) in [
            (
                json!({"op": "replace", "path": "/roots/dir/x", "value": 1}),
                "no roots in the props: it has params, root",
            ),
            (
                json!({"op": "add", "path": "/root/children/2", "value": 1}),
                "no 2 in /root/children: a list of 0, counted from 0",
            ),
            (
                json!({"op": "remove", "path": "/root/type/x"}),
                "no x in /root/type: it is one value",
            ),
            (
                json!({"op": "remove", "path": "/params/a~1b"}),
                "no a/b in /params: it has free, on, pick, sym",
            ),
            (
                json!({"op": "copy", "from": "/params/n", "path": "/params/m"}),
                "no n in /params: it has free, on, pick, sym",
            ),
        ] {
            let first = json!({"op": "remove", "path": "/params/n"});
            assert_eq!(
                edits(json!([first, edit])).over(VIEW, &held),
                Err(Unwritten::Refused(Refused::Bad(words.into()))),
                "{edit}"
            );
        }
        let whole = PropsWrite::Whole(json!({}));
        assert_eq!(
            whole.over("chart", &Value::Null),
            Err(Unwritten::Refused(Refused::NoProps))
        );

        let long = json!({"type": "section", "title": "x".repeat(1 << 16), "children": []});
        let held = view(json!({"type": "stack", "children": [long]}));
        let copy = json!({"op": "copy", "from": "/root", "path": "/root/children/-"});
        let copies = |n: usize| edits(vec![copy.clone(); n].into());
        assert!(copies(3).over(VIEW, &held).is_ok());
        let words = "the edits would make the props larger than 16 MiB: write or copy less";
        assert_eq!(
            copies(9).over(VIEW, &held),
            Err(Unwritten::Refused(Refused::Bad(words.into())))
        );
    }

    /// Told once, whatever became of the place: gone, new, or in a part the
    /// agent never saw, which it is told whole. Neighbours share values, so a
    /// place in a list is the part there, told with its list where it is
    /// another. A table's sort, all a hand sets in a part, makes it no other.
    #[test]
    fn set_props_tells_each_place_once_and_one_in_a_list_by_the_part_that_was_there() {
        let held = json!({"a": 60, "new": {"x": {"y": 1}}, "list": [1, 2]});
        let known = json!({"a": 60.0, "gone": 1, "list": [1]});
        for (path, now) in [
            ("/a", json!({})),
            ("/none", json!({})),
            ("/gone", json!({"/gone": null})),
            ("/list", json!({"/list": [1, 2]})),
            ("/list/1", json!({"/list": [1, 2]})),
            ("/new/x/y", json!({"/new": {"x": {"y": 1}}})),
            ("", json!({"": held})),
        ] {
            let places = [PointerBuf::parse(path).expect("a path")];
            let mut known = known.clone();
            assert_eq!(Value::Object(unseen(&mut known, &held, &places)), now);
            assert!(unseen(&mut known, &held, &places).is_empty(), "{path}");
        }

        let quoted =
            json!({"product": "quotes", "words": {"symbols": "equity:SPY"}, "column": "last"});
        let stat = |label: &str| json!({"type": "stat", "label": label, "value": quoted});
        let table = |sort: Value| {
            json!({"type": "card", "children": [stat("Close"),
                {"type": "table", "source": {"product": "bars", "words": {"limit": "20"}}, "sort": sort}]})
        };
        let up = json!({"column": "close", "dir": "asc"});
        let sorted = json!([stat("IV"), stat("Last"), table(up.clone())]);
        let moved = json!([stat("Last"), stat("High"), table(Value::Null)]);
        let longer = json!([stat("IV"), stat("Last"), table(up.clone()), stat("Low")]);
        let known = json!({"root": {"children": [stat("IV"), stat("Last"), table(Value::Null)]}});
        for (parts, path, now) in [
            (
                &moved,
                "0/value/words/symbols",
                json!({"/root/children": moved}),
            ),
            (&moved, "1", json!({"/root/children": moved})),
            (&moved, "2/children/0/label", json!({})),
            (&sorted, "1/value/words/symbols", json!({})),
            (&sorted, "2/children/1/source/words/limit", json!({})),
            (
                &sorted,
                "2/children/1/sort",
                json!({"/root/children/2/children/1/sort": up}),
            ),
            (&longer, "2/children/1/source/words/limit", json!({})),
        ] {
            let held = json!({"root": {"children": parts}});
            let write = edits(
                json!([{"op": "replace", "path": format!("/root/children/{path}"), "value": 1}]),
            );
            let mut known = known.clone();
            let places = write.places(&held);
            assert_eq!(
                Value::Object(unseen(&mut known, &held, &places)),
                now,
                "{path} of {parts}"
            );
            assert!(unseen(&mut known, &held, &places).is_empty(), "{path}");
        }
    }

    fn bad(kind: &str, props: Value) -> String {
        match check(kind, &props) {
            Err(Refused::Bad(why)) => why,
            other => panic!("{props}: {other:?}"),
        }
    }

    /// A stock kind's schema, and no other kind has one, takes no field it
    /// does not name. Props no reader is served say why, a kind that holds
    /// none among them.
    #[test]
    fn stored_props_read_where_their_kinds_schema_takes_them_or_say_why() {
        for kind in [TABLE, CARD, PROFILE, LEVELS, VIEW, CALENDAR] {
            let schema = schema(kind).expect("a schema").to_value();
            assert!(
                schema
                    .to_string()
                    .contains("\"additionalProperties\":false"),
                "{kind}: {schema}"
            );
        }
        assert!(schema("chart").is_none());
        assert!(schema("taji-sectors.map").is_none());

        let card = PaneKindRecord::Plugin(CARD.into());
        let newer = PaneKindRecord::Plugin("taji.gauge".into());
        // An older build took a view of no such product: boot still loads it.
        let unanswered = stat(&json!({"product": "quote", "column": "last"}));
        assert!(answerable(VIEW, &unanswered, &Value::Null).is_err());
        for (kind, props) in [
            (&card, json!({"study": "s1"})),
            (&PaneKindRecord::Calendar, json!({"view": "today"})),
            (&newer, Value::Null),
            (&PaneKindRecord::Plugin(VIEW.into()), unanswered),
        ] {
            assert_eq!(unread(kind, &props), None, "{props}");
        }
        let month = unread(&PaneKindRecord::Calendar, &json!({"view": "month"}));
        assert!(month.expect("why").contains("unknown variant `month`"));
        let why = unread(&newer, &json!({"most": 1}));
        assert_eq!(why.as_deref(), Some("taji.gauge panes hold no props"));
        assert!(unread(&card, &json!({"nope": 1})).is_some());
    }

    #[test]
    fn a_view_with_an_unknown_field_says_a_newer_taji_may_have_made_it() {
        let kind = PaneKindRecord::Plugin(VIEW.into());
        for part in [
            json!({"type": "stack", "children": [], "gap": 4}),
            json!({"type": "gauge"}),
        ] {
            let props = json!({"root": {"type": "stack", "children": [part]}});
            let why = unread(&kind, &props).expect("unread");
            assert!(why.starts_with("root.children[0]: unknown "), "{why}");
            assert!(why.ends_with("; a newer Taji may have made it"), "{why}");
            // A write is refused in the schema's words alone.
            assert!(!bad(VIEW, props).contains("newer Taji"));
        }
        let old = json!({"root": {"type": "grid", "columns": 0, "children": []}});
        assert_eq!(
            unread(&kind, &old).as_deref(),
            Some("root: columns names none")
        );
    }

    fn made_view(dir: &Path) -> Value {
        let text = std::fs::read_to_string(dir.join("view.json")).unwrap();
        serde_json::from_str(&text).unwrap()
    }

    #[test]
    fn every_releases_view_opens() {
        let kind = PaneKindRecord::Plugin(VIEW.into());
        for (release, dir) in crate::made::releases() {
            let view = made_view(&dir);
            assert_eq!(unread(&kind, &view), None, "made/{release}/view.json");
            assert_eq!(
                answerable(VIEW, &view, &Value::Null),
                Ok(()),
                "made/{release}/view.json"
            );
        }
    }

    /// A part `next/` leaves out is one no later release is held to.
    #[test]
    fn the_next_view_uses_every_part() {
        let (_, dir) = (crate::made::releases().into_iter())
            .find(|(release, _)| release == "next")
            .unwrap();
        let view = serde_json::to_value(view_of(&made_view(&dir)).unwrap()).unwrap();
        let schema = schemars::schema_for!(ViewProps).to_value();
        assert_eq!(
            crate::made::unused(&schema, &view),
            Vec::<String>::new(),
            "add each to made/next/view.json"
        );
    }

    /// Its parts, which this Taji has no name for, are not what is said of it.
    #[test]
    fn a_view_of_a_later_version_is_unread_and_says_which() {
        let kind = PaneKindRecord::Plugin(VIEW.into());
        let of =
            |v: Value| json!({"v": v, "title": "Mine", "root": {"type": "stack", "children": []}});
        let later = "this view is written for a later Taji (version 2; this one reads 1)";
        let mut parts = of(json!(2));
        parts["root"] = json!({"type": "gauge"});
        parts["lang"] = json!("en");
        for props in [of(json!(2)), parts] {
            assert_eq!(unread(&kind, &props).as_deref(), Some(later), "{props}");
            assert_eq!(super::view(&kind, &props), None, "{props}");
        }
        for v in [json!(1), Value::Null] {
            assert_eq!(unread(&kind, &of(v)), None);
        }
        assert!(bad(VIEW, of(json!(0))).contains("expected a nonzero u32"));
    }

    /// A table or card over a product names it, titled or not; a stored
    /// table, a study's or an indicator's card and any other kind none. What
    /// a dock keeps is a card's study or a table pane's stored table.
    #[test]
    fn a_table_or_card_names_the_product_it_reads_or_the_file_a_dock_keeps() {
        let read =
            json!({"source": {"product": "mine.levels", "words": {"symbols": "equity:SPY"}}});
        let titled = json!({"source": {"product": "mine.levels"}, "title": "My levels"});
        let card = json!({"product": "mine.levels", "columns": ["v"]});
        for (kind, props, named) in [
            (TABLE, &read, Some("mine.levels")),
            (TABLE, &titled, Some("mine.levels")),
            (CARD, &card, Some("mine.levels")),
            (TABLE, &json!({"source": {"table": "t1"}}), None),
            (CARD, &json!({"study": "s1"}), None),
            (CARD, &json!({"indicator": "rsi"}), None),
            (
                PROFILE,
                &json!({"source": {"product": "mine.levels"}, "columns": ["v"]}),
                None,
            ),
            (TABLE, &Value::Null, None),
        ] {
            assert_eq!(product(kind, props), named, "{kind} {props}");
        }

        let (study, table) = (
            taji_types::ids::mint("study").to_string(),
            taji_types::ids::mint("table").to_string(),
        );
        let kind = |word: &str| PaneKindRecord::Plugin(word.to_owned());
        let cases = [
            (
                CARD,
                json!({"study": study, "table": table}),
                Some(Kept::Study(study.clone())),
            ),
            (
                TABLE,
                json!({"source": {"table": table}}),
                Some(Kept::Table(table.clone())),
            ),
            (TABLE, json!({"source": {"product": "taji.sessions"}}), None),
            (
                CARD,
                json!({"product": "taji.sessions", "columns": []}),
                None,
            ),
            (CARD, json!({"study": "../studies/s1"}), None),
            (CARD, Value::Null, None),
        ];
        for (word, props, want) in cases {
            assert_eq!(kept(&kind(word), &props), want, "{word} {props}");
        }
    }

    /// Props of the kind's schema, or null: a stock pane not yet configured,
    /// and what a kind that holds none holds.
    #[test]
    fn a_pane_takes_props_of_its_kinds_schema_or_null() {
        let strikes = json!({"product": "taji-gex.strikes", "words": {"symbols": "future:NQZ26"}});
        let marks = json!({"product": "taji-gex.levels", "words": {"symbols": "future:NQZ26"},
            "columns": [{"column": "call_wall"}, {"column": "flip", "label": "flip"}, {"column": "put_wall"}],
            "foot": {"column": "net", "label": "Net GEX", "format": "dollars"}});
        let column = json!({"label": "Call wall", "tone": "up", "product": "taji-gex.levels", "column": "call_wall"});
        let indicator =
            json!({"label": "VWAP", "tone": "blue", "indicator": "vwap", "output": "vwap"});
        let sessions = json!({"label": "Prior day high", "tone": "muted", "product": "taji.sessions", "words": {"bar": "5m"}, "column": "prior_high"});
        let kinds = [
            (
                TABLE,
                vec![
                    json!({"source": {"product": "taji.sessions", "words": {"symbols": "equity:AAPL", "bar": "5m"}}}),
                    json!({"source": {"product": "bars"}, "columns": [], "sort": null}),
                    json!({"source": {"table": "t1"},
                           "columns": [{"column": "last", "label": "Last", "format": "price"}, {"column": "symbol"}],
                           "sort": {"column": "last", "dir": "desc"}}),
                    json!({"source": {"product": "taji-orderflow.prints", "words": {"symbols": "future:NQZ26", "min_size": "350"}},
                           "columns": [{"column": "ts_utc", "format": "time"}],
                           "line": {"product": "taji-orderflow.delta", "words": {"symbols": "future:NQZ26"}, "column": "delta"},
                           "title": "Order flow · cumulative delta"}),
                    Value::Null,
                ],
            ),
            (
                CARD,
                vec![
                    json!({"study": "s1"}),
                    json!({"study": "s1", "table": "t1"}),
                    json!({"study": "s1", "part": "head"}),
                    json!({"study": "s1", "part": "distribution"}),
                    json!({"study": "s1", "part": "near"}),
                    json!({"study": "s1", "table": "t1", "part": "today"}),
                    json!({"study": "s1", "part": "splits"}),
                    json!({"product": "taji.sessions", "words": {"symbols": "equity:AAPL"}, "columns": ["gap_pct", "outside"]}),
                    json!({"product": "statistics", "columns": []}),
                    json!({"indicator": "session_zones@1"}),
                    json!({"indicator": "session_zones@1", "title": "Call wall · session zones"}),
                    Value::Null,
                ],
            ),
            (
                CALENDAR,
                vec![
                    json!({}),
                    json!({"view": "week"}),
                    json!({"view": "today", "symbols": ["equity:NVDA"],
                           "regime": {"product": "taji-gex.levels", "words": {"symbols": "future:NQZ26"}, "column": "net"},
                           "title": "Today's tape"}),
                    Value::Null,
                ],
            ),
            (
                PROFILE,
                vec![
                    json!({"source": strikes, "columns": ["puts", "calls"], "marks": marks, "title": "Strikes · gamma"}),
                    json!({"source": strikes, "columns": ["net"]}),
                    json!({"source": strikes, "columns": ["net"], "line": {"product": "taji-gex.curve", "words": {"symbols": "future:NQZ26"}, "column": "gex"}}),
                    json!({"source": strikes, "columns": ["net"], "marks": {"product": "taji-gex.levels", "columns": [], "foot": {"column": "net"}, "aside": {"column": "same_day", "label": "0DTE", "format": "dollars"}}}),
                    json!({"source": strikes, "columns": ["net"], "marks": {"product": "taji-gex.levels", "columns": []}}),
                    Value::Null,
                ],
            ),
            (
                LEVELS,
                vec![
                    json!({"chart": 1, "levels": [column, indicator, sessions], "title": "Levels · distance"}),
                    json!({"chart": 1, "levels": [indicator]}),
                    Value::Null,
                ],
            ),
            (VIEW, vec![Value::Null]),
            ("chart", vec![Value::Null]),
            ("table", vec![Value::Null]),
            ("taji-sectors.map", vec![Value::Null]),
        ];
        for (kind, valid) in kinds {
            for props in valid {
                assert_eq!(check(kind, &props), Ok(()), "{kind} {props}");
            }
        }
        assert_eq!(
            CalendarProps::deserialize(json!({})).map(|p| p.view).ok(),
            Some(CalendarView::Week),
            "a calendar's view when unset"
        );
        assert!(matches!(Level::deserialize(&column), Ok(Level::Column(_))));
        assert!(matches!(
            Level::deserialize(&indicator),
            Ok(Level::Indicator(_))
        ));
        assert!(Level::deserialize(&sessions).is_ok(), "{sessions}");
    }

    /// A field missing, unknown or of another type is refused with serde's
    /// sentence; a kind that holds no props refuses any.
    #[test]
    fn props_a_kinds_schema_does_not_take_are_refused() {
        let strikes = json!({"product": "taji-gex.strikes", "words": {"symbols": "future:NQZ26"}});
        let column = json!({"label": "Call wall", "tone": "up", "product": "taji-gex.levels", "column": "call_wall"});
        let indicator =
            json!({"label": "VWAP", "tone": "blue", "indicator": "vwap", "output": "vwap"});
        let thirteen: Vec<_> = std::iter::repeat_n(indicator, 13).collect();
        let kinds = [
            (
                TABLE,
                vec![
                    json!({}),
                    json!({"columns": []}),
                    json!({"source": {}}),
                    json!({"source": {"product": "bars", "words": {"limit": 5}}}),
                    json!({"source": {"table": "t1"}, "columns": [{"column": "last", "format": "money"}]}),
                    json!({"source": {"table": "t1"}, "sort": {"column": "last", "dir": "up"}}),
                    json!({"source": {"table": "t1"}, "sort": {"column": "last"}}),
                    json!({"source": {"table": "t1"}, "line": {"product": "taji-orderflow.delta"}}),
                    json!({"source": {"table": "t1"}, "line": {"product": "p", "column": "c", "every": "1m"}}),
                    json!({"source": {"table": "t1"}, "title": 3}),
                    json!([]),
                    json!("taji.sessions"),
                    json!({"source": {"table": "t1", "product": "bars"}}),
                    json!({"source": {"product": "bars", "at": 1}}),
                    json!({"source": {"table": "t1"}, "columns": [{"column": "a", "width": 3}]}),
                    json!({"source": {"table": "t1"}, "sort": {"column": "a", "dir": "asc", "nulls": "last"}}),
                ],
            ),
            (
                CARD,
                vec![
                    json!({}),
                    json!({"table": "t1"}),
                    json!({"study": 7}),
                    json!({"study": "s1", "part": "paths"}),
                    json!({"product": "statistics"}),
                    json!({"product": "statistics", "columns": "iv_rank"}),
                    json!({"indicator": 1}),
                    json!({"indicator": "x@1", "study": "s1"}),
                    json!({"indicator": "x@1", "part": "head"}),
                    json!({"study": "s1", "lease": {}}),
                    json!({"study": "s1", "product": "bars", "columns": []}),
                    json!({"product": "bars", "columns": [], "sort": null}),
                ],
            ),
            (
                CALENDAR,
                vec![
                    json!({"view": "month"}),
                    json!({"symbols": "equity:NVDA"}),
                    json!({"regime": {"product": "taji-gex.levels"}}),
                    json!({"view": "today", "filter": "us"}),
                ],
            ),
            (
                PROFILE,
                vec![
                    json!({"source": strikes}),
                    json!({"source": strikes, "columns": []}),
                    json!({"source": strikes, "columns": ["a", "b", "c"]}),
                    json!({"source": strikes, "columns": ["net"], "marks": {"product": "taji-gex.levels"}}),
                    json!({"source": strikes, "columns": ["net"], "marks": {"product": "p", "columns": [], "foot": {"column": "net", "format": "money"}}}),
                    json!({"source": {"table": "t1"}, "columns": ["net"]}),
                    json!({"source": strikes, "columns": ["net"], "line": {"product": "taji-gex.curve"}}),
                    json!({"source": strikes, "columns": ["net"], "marks": {"product": "p", "columns": [], "aside": {"column": "a", "format": "money"}}}),
                    json!({"source": {"product": "p"}, "columns": ["a"], "sort": null}),
                    json!({"source": {"product": "p"}, "columns": ["a"], "marks": {"product": "p", "columns": [], "at": 1}}),
                ],
            ),
            (
                LEVELS,
                vec![
                    json!({"chart": 1, "levels": []}),
                    json!({"chart": 1, "levels": thirteen}),
                    json!({"levels": [column]}),
                    json!({"chart": 1, "levels": [{"label": "x", "tone": "red", "indicator": "vwap", "output": "vwap"}]}),
                    json!({"chart": 1, "levels": [{"label": "x", "tone": "up", "indicator": "vwap"}]}),
                    json!({"chart": 1, "levels": [{"label": "x", "tone": "up", "product": "p", "column": "c", "output": "o"}]}),
                    json!({"chart": 1, "levels": [{"label": "x", "tone": "up", "product": "p", "words": {"symbols": "equity:SPY"}, "column": "c"}]}),
                    json!({"chart": 1, "levels": [column], "symbol": "x"}),
                ],
            ),
        ];
        for (kind, invalid) in kinds {
            for props in invalid {
                bad(kind, props);
            }
        }
        let named = bad(TABLE, json!({"source": {"table": "t1"}, "filter": "x"}));
        assert!(named.contains("filter"), "{named}");
        for kind in [
            "chart",
            "table",
            "watchlist",
            "taji-sectors.map",
            "taji.other",
        ] {
            assert_eq!(
                check(kind, &json!({"study": "s1"})),
                Err(Refused::NoProps),
                "{kind}"
            );
        }
    }

    #[test]
    fn a_pane_is_badged_on_its_table_its_indicator_or_its_written_product() {
        let dir = tempfile::tempdir().expect("a dir");
        let held = taji_types::ids::mint("table").to_string();
        let gone = taji_types::ids::mint("table").to_string();
        std::fs::create_dir_all(dir.path().join(TABLES)).expect("made");
        std::fs::write(dir.path().join(TABLES).join(format!("{held}.json")), "{}")
            .expect("written");
        let kind = |word: &str| PaneKindRecord::Plugin(word.to_owned());
        let custom = |name: &str| Some(Signal::Custom(name.to_owned()));
        let written_product = Some(Signal::Written("mine.picks".into()));
        let cases = [
            (
                TABLE,
                json!({"source": {"table": held}}),
                Some(Signal::Table {
                    id: held.clone(),
                    columns: Vec::new(),
                }),
            ),
            (TABLE, json!({"source": {"table": gone}}), None),
            (TABLE, json!({"source": {"product": "bars"}}), None),
            (
                TABLE,
                json!({"source": {"product": "mine.picks"}}),
                written_product.clone(),
            ),
            (
                CARD,
                json!({"product": "mine.picks"}),
                written_product.clone(),
            ),
            (CARD, json!({"indicator": "x@1"}), custom("x@1")),
            (CARD, json!({"study": "s1"}), None),
            ("chart", Value::Null, None),
        ];
        let written = |product: &str| product == "mine.picks";
        let shelf = Shelf::load(dir.path());
        for (word, props, want) in cases {
            assert_eq!(
                badged(&kind(word), &props, &shelf, custom, written),
                want,
                "{word} {props}"
            );
        }
        assert_eq!(
            badged(
                &kind(CARD),
                &json!({"indicator": "gone@1"}),
                &Shelf::default(),
                |_| None,
                |_| true
            ),
            None
        );
    }

    /// Untested until a study of the column stands: a ranking's own column, or
    /// the one a stored table folds (the exit walk's `dayrank`: no rank step,
    /// one fold over a written product).
    #[test]
    fn a_pane_over_a_written_column_wears_the_study_that_tested_it() {
        let id = taji_types::ids::mint("table").to_string();
        let fold = json!({"product": "mine.score", "column": "score", "fold": "last",
                          "last": 1, "as": "score"});
        let table = json!({
            "id": id, "rank": null, "title": "1 symbol: Score", "computed_utc": 100,
            "spec": {"universe": {"list": ["equity:SIMA"]}, "columns": [fold]},
            "columns": [{"name": "score", "label": "Score", "unit": null, "how": "",
                         "origin": crate::badge::Sourced::written("mine@1".into(), None)}],
            "rows": [], "gaps": [], "assumed": [],
        });
        for (case, source, stored, written, events, text) in [
            (
                "a written ranking",
                json!({"product": "mine.ranks"}),
                None,
                true,
                json!({"product": "mine.ranks", "where": {"rank": {"below": 4}},
                       "symbols": ["equity:SIMA"]}),
                "tested on equity:SIMA, mine.ranks rows where rank below 4:",
            ),
            (
                "a stored table's fold",
                json!({"table": id}),
                Some(table),
                false,
                json!({"product": "mine.score", "where": {"score": {"above": 90}},
                       "symbols": ["equity:SIMA"]}),
                "tested on equity:SIMA, mine.score rows where score above 90:",
            ),
        ] {
            let dir = tempfile::tempdir().expect("a dir");
            if let Some(table) = stored {
                let tables = dir.path().join(TABLES);
                std::fs::create_dir_all(&tables).expect("made");
                std::fs::write(tables.join(format!("{id}.json")), table.to_string())
                    .expect("written");
                let id = id.parse().expect("a uuid");
                let reads = crate::study::runs::stored(dir.path(), id).is_some();
                assert!(reads, "{case}: the table reads");
            }
            let kind = PaneKindRecord::Plugin(TABLE.to_owned());
            let props = json!({ "source": source });
            let signal = badged(
                &kind,
                &props,
                &Shelf::load(dir.path()),
                |_| None,
                |_| written,
            )
            .unwrap_or_else(|| panic!("{case}: badged"));
            let read = || crate::badge::badge(&crate::study::runs::studies(dir.path()), &signal);
            assert_eq!(read().text, crate::badge::UNTESTED, "{case}");
            crate::badge::tests::stored(dir.path(), "s1", 100, "done", events, &["2 of 3"]);
            let badge = read();
            assert_eq!(badge.study.as_deref(), Some("s1"), "{case}: {}", badge.text);
            assert!(badge.text.starts_with(text), "{case}: {}", badge.text);
            assert_eq!(badge.short.as_deref(), Some("2 of 3"), "{case}");
        }
    }

    /// UC1: a gamma desk's levels and live figures.
    fn gamma() -> Value {
        let spx = json!({"symbols": "index:$SPX"});
        let gex =
            |column: &str| json!({"product": "taji-gex.levels", "words": spx, "column": column});
        json!({"title": "SPX gamma", "root": {"type": "card", "title": "Gamma", "children": [
            {"type": "stat", "label": "Net GEX", "value": gex("net"), "format": "dollars",
             "action": {"type": "set_symbol", "symbol": "index:$SPX"}},
            {"type": "tick", "value": {"product": "quotes", "words": spx, "column": "last"}, "format": "price"},
            {"type": "levels", "price": {"product": "quotes", "words": spx, "column": "last"}, "levels": [
                {"label": "Call wall", "tone": "up", "value": gex("call_wall")},
                {"label": "Put wall", "tone": "down", "value": gex("put_wall")}]},
            {"type": "profile", "source": {"product": "taji-gex.strikes", "words": spx}, "columns": ["puts", "calls"]}]}})
    }

    /// UC5: two names' earnings side by side.
    fn earnings() -> Value {
        let side = |symbol: &str| {
            json!({"type": "card", "title": symbol, "children": [
                {"type": "stat", "label": "Implied move", "format": "fraction",
                 "value": {"product": "statistics", "words": {"symbols": symbol, "from": "2026-11-10", "after": "2026-11-18"}, "column": "price"}},
                {"type": "histogram", "source": {"product": "taji.sessions", "words": {"symbols": symbol}}, "column": "gap_pct"},
                {"type": "smile", "source": {"product": "options/surface", "words": {"symbols": symbol}}}]})
        };
        json!({"root": {"type": "grid", "columns": 2, "children": [side("equity:NVDA"), side("equity:AMD")]}})
    }

    /// UC6: sliders over a written valuation's words.
    fn valuation() -> Value {
        let number = |default: f64| json!({"type": "number", "default": default, "min": 0, "max": 40, "step": 0.5});
        let words = json!({"symbols": "equity:RKLB", "growth": "$growth", "margin": "$margin", "discount": "$discount"});
        json!({"params": {"growth": number(12.0), "margin": number(20.0), "discount": number(9.5)},
            "root": {"type": "section", "title": "What it is worth", "children": [
                {"type": "slider", "param": "growth", "label": "Growth %"},
                {"type": "slider", "param": "margin"},
                {"type": "number_input", "param": "discount"},
                {"type": "stat", "label": "Fair value", "value": {"product": "mine.dcf", "words": words, "column": "fair"},
                 "delta": {"product": "mine.dcf", "words": words, "column": "upside"}, "delta_format": "percent"},
                {"type": "paths", "source": {"product": "mine.dcf", "words": words}, "columns": [{"column": "fair", "label": "Fair"}]}]}})
    }

    /// UC9: a condor's payoff under a time and an IV shift.
    fn condor() -> Value {
        json!({"params": {
                "days": {"type": "number", "default": 7, "min": 0, "max": 30, "step": 1},
                "iv": {"type": "number", "default": -8, "min": -40, "max": 40},
                "root": {"type": "select", "default": "equity:SPY", "options": [{"value": "equity:SPY", "label": "SPY"}, {"value": "equity:QQQ"}]},
                "wide": {"type": "toggle", "default": false}},
            "root": {"type": "stack", "dir": "row", "children": [
                {"type": "slider", "param": "days"},
                {"type": "slider", "param": "iv"},
                {"type": "segmented", "param": "root"},
                {"type": "switch", "param": "wide"},
                {"type": "payoff", "source": {"product": "options/payoff", "words": {
                    "symbols": "spread:buy:1:SPY261218P00560000,sell:1:SPY261218P00570000", "what_if": "$days:$iv"}}},
                {"type": "surface", "source": {"product": "options/surface", "words": {"symbols": "$root"}}},
                {"type": "card", "title": "Reset", "children": [], "action": {"type": "set_param", "param": "iv", "value": 0}}]}})
    }

    /// UC11: a screenshot's regions, a row a card.
    fn like_this() -> Value {
        json!({"params": {"qty": {"type": "number", "default": 100, "min": 1}},
            "root": {"type": "stack", "children": [
                {"type": "table", "source": {"product": "taji.sessions", "words": {"symbols": "equity:SPY"}},
                 "columns": [{"column": "gap_pct", "format": "percent"}], "sort": {"column": "gap_pct", "dir": "desc"}},
                {"type": "repeat", "source": {"product": "acme.movers"}, "template": {"type": "card", "children": [
                    {"type": "stat", "label": "Last", "value": {"column": "last"},
                     "action": {"type": "set_symbol", "symbol": {"column": "symbol"}}},
                    {"type": "tick", "value": {"column": "last"},
                     "action": {"type": "stage_draft", "symbol": {"column": "symbol"}, "side": "buy", "qty": "$qty"}}],
                    "action": {"type": "ask_draft", "text": "Why is this moving?"}}},
                {"type": "stat", "label": "Flow", "value": {"product": "acme.flow", "column": "net"}}]}})
    }

    /// `root` alone, over one param of each type.
    fn view(root: Value) -> Value {
        json!({"params": {
                "n": {"type": "number", "default": 5, "min": 0, "max": 10},
                "free": {"type": "number", "default": 5},
                "pick": {"type": "select", "default": "a", "options": [{"value": "a"}, {"value": "b"}]},
                "on": {"type": "toggle", "default": true},
                "sym": {"type": "symbol", "default": "equity:NVDA"}},
            "root": root})
    }

    fn stat(value: &Value) -> Value {
        view(json!({"type": "stat", "label": "x", "value": value}))
    }

    /// Every root the frame floor denies a written pane, a view is denied, in
    /// any node, bare or with a path; so is a path of the floor's own spelling.
    #[test]
    fn a_view_reads_no_denied_root() {
        let floor = include_str!("../../../../packages/plugin/frame/floor.ts");
        let listed = (floor
            .split_once("DENIED_ROOTS: readonly string[] = [")
            .expect("the list")
            .1)
            .split_once("];")
            .expect("its end")
            .0;
        let floors: Vec<&str> = (listed.split(',').map(|root| root.trim().trim_matches('"')))
            .filter(|root| !root.is_empty())
            .collect();
        assert_eq!(floors, DENIED_ROOTS);
        for root in floors {
            for product in [root.to_owned(), format!("{root}/x")] {
                let source = json!({"product": product});
                for node in [
                    json!({"type": "stat", "label": "x", "value": {"product": product, "column": "c"}}),
                    json!({"type": "tick", "value": {"product": product, "column": "c"}}),
                    json!({"type": "table", "source": source}),
                    json!({"type": "payoff", "source": source}),
                    json!({"type": "smile", "source": source}),
                    json!({"type": "surface", "source": source}),
                    json!({"type": "paths", "source": source, "columns": [{"column": "c"}]}),
                    json!({"type": "histogram", "source": source, "column": "c"}),
                    json!({"type": "profile", "source": source, "columns": ["c"]}),
                    json!({"type": "profile", "source": {"product": "p.q"}, "columns": ["c"],
                           "marks": {"product": product, "columns": []}}),
                    json!({"type": "profile", "source": {"product": "p.q"}, "columns": ["c"],
                           "line": {"product": product, "column": "c"}}),
                    json!({"type": "levels", "price": {"product": "quotes", "column": "last"},
                           "levels": [{"label": "x", "tone": "up", "value": {"product": product, "column": "c"}}]}),
                    json!({"type": "repeat", "source": source, "template": {"type": "stack", "children": []}}),
                    json!({"type": "text", "text": "x", "figures": {"a": {"value": {"product": product, "column": "c"}}}}),
                    json!({"type": "candles", "source": source}),
                    json!({"type": "candles", "source": {"product": "bars"},
                           "levels": [{"label": "x", "tone": "up", "value": {"product": product, "column": "c"}}]}),
                ] {
                    let why = bad(VIEW, view(json!({"type": "stack", "children": [node]})));
                    assert_eq!(why, format!("root.children[0]: a view may not read {root}"));
                }
            }
        }
        for product in [
            "",
            "/trading/x",
            "options/../trading",
            "bars?symbols=x",
            "bars#x",
            "https://x.test",
            "%74rading",
            "options/finder",
            "a..b",
        ] {
            bad(VIEW, stat(&json!({"product": product, "column": "c"})));
        }
        bad(
            VIEW,
            view(json!({"type": "payoff", "source": {"product": "bars"}})),
        );
    }

    /// `Revenue $bn` is money; `$n` is the view's own param, which only a word
    /// and its control read, a strike's inside an option's symbol.
    #[test]
    fn a_view_names_only_params_it_declares_in_a_word_or_by_its_control_and_never_in_text() {
        let words = |word: &str| {
            stat(&json!({"product": "bars", "words": {"symbols": word}, "column": "c"}))
        };
        for word in ["$n", "$n:$free", "C00$n000", "index:$SPX", "a$", "$5"] {
            assert_eq!(check(VIEW, &words(word)), Ok(()), "{word}");
        }
        for word in [
            "$gone",
            "$n:$gone",
            "equity:$gone",
            "$n_",
            "$n0x",
            "${n}",
            "{{n}}",
        ] {
            bad(VIEW, words(word));
        }
        assert_eq!(
            bad(VIEW, words("$gone")),
            "root: words.symbols: no param gone"
        );
        let control = |kind: &str, param: &str| view(json!({"type": kind, "param": param}));
        for (kind, takes) in [
            ("slider", vec!["n"]),
            ("number_input", vec!["n", "free"]),
            ("segmented", vec!["pick"]),
            ("switch", vec!["on"]),
            ("symbol_input", vec!["sym"]),
        ] {
            for param in ["n", "free", "pick", "on", "sym", "gone"] {
                assert_eq!(
                    check(VIEW, &control(kind, param)).is_ok(),
                    takes.contains(&param),
                    "{kind} {param}"
                );
            }
        }
        let param = |name: &str, param: Value| json!({"params": {name: param}, "root": {"type": "stack", "children": []}});
        assert_eq!(
            check(VIEW, &param("a_1", json!({"type": "number", "default": 1}))),
            Ok(())
        );
        for (name, one) in [
            ("A", json!({"type": "number", "default": 1})),
            ("1a", json!({"type": "number", "default": 1})),
            ("", json!({"type": "number", "default": 1})),
            ("a", json!({"type": "number", "default": 11, "max": 10})),
            (
                "a",
                json!({"type": "number", "default": 1, "min": 1, "max": 1}),
            ),
            ("a", json!({"type": "number", "default": 1, "step": 0})),
            ("a", json!({"type": "number", "default": "1 + 1"})),
            ("a", json!({"type": "number"})),
            (
                "a",
                json!({"type": "select", "default": "x", "options": []}),
            ),
            (
                "a",
                json!({"type": "select", "default": "x", "options": [{"value": "x"}, {"value": "x"}]}),
            ),
            ("a", json!({"type": "toggle", "default": "true"})),
            ("a", json!({"type": "expr", "default": 1})),
        ] {
            bad(VIEW, param(name, one));
        }
        for item in ["NVDA", "equity:SPY,equity:QQQ"] {
            assert_eq!(
                bad(
                    VIEW,
                    param("sym", json!({"type": "symbol", "default": item}))
                ),
                format!("params.sym: {item} is no item, as equity:SPY")
            );
        }

        let number = |n: u32| json!({"type": "number", "default": n});
        let props: ViewProps = serde_json::from_value(json!({
            "params": {"lp": number(345), "l": number(1), "lp1": number(360)},
            "root": {"type": "stack", "children": []},
        }))
        .unwrap();
        let word = "TSLA270115P00$lp000,TSLA270115P00$lp1000,index:$SPX";
        assert_eq!(
            props.substituted(word).unwrap(),
            "TSLA270115P00345000,TSLA270115P00360000,index:$SPX"
        );

        let quote = json!({"product": "quotes", "column": "last"});
        let source = json!({"product": "bars"});
        let printed = |text: &str| {
            let option = json!({"value": "x", "label": text});
            let mut titled = view(json!({"type": "stack", "children": []}));
            titled["title"] = json!(text);
            let mut picked = view(json!({"type": "stack", "children": []}));
            picked["params"]["other"] =
                json!({"type": "select", "default": "x", "options": [option]});
            [
                titled,
                picked,
                view(json!({"type": "section", "title": text, "children": []})),
                view(json!({"type": "slider", "param": "n", "label": text})),
                view(json!({"type": "stat", "label": text, "value": quote})),
                view(json!({"type": "table", "source": source,
                    "columns": [{"column": "c", "label": text}]})),
                view(json!({"type": "levels", "price": quote,
                    "levels": [{"label": text, "tone": "up", "value": quote}]})),
                view(json!({"type": "card", "children": [],
                    "action": {"type": "ask_draft", "text": text}})),
            ]
        };
        for text in ["Revenue $bn", "$m and $bn", "$none"] {
            for props in printed(text) {
                assert_eq!(check(VIEW, &props), Ok(()), "{props}");
            }
        }
        for text in ["At $n", "$bn at $n"] {
            for props in printed(text) {
                let why = bad(VIEW, props);
                assert!(why.ends_with(&format!("{text}: text takes no $n")), "{why}");
            }
        }
        let last = json!({"value": quote, "format": "price"});
        for text in [
            "$sym is at {last}, $n days, $pick, $on",
            "{last} is still {last}",
            "No figure at all",
            "$SPX under $50 or $5bn, P/E < 7",
            &"é".repeat(500),
        ] {
            let node = json!({"type": "text", "text": text, "figures": {"last": last}});
            assert_eq!(check(VIEW, &view(node)), Ok(()), "{text}");
        }
    }

    #[test]
    fn a_view_takes_the_reference_specs_and_its_four_actions_and_nothing_off_its_schema() {
        for props in [gamma(), earnings(), valuation(), condor(), like_this()] {
            assert_eq!(check(VIEW, &props), Ok(()), "{props}");
            assert_eq!(answerable(VIEW, &props, &Value::Null), Ok(()), "{props}");
            let view = ViewProps::deserialize(&props).expect("a view");
            let again = serde_json::to_value(&view).expect("renders");
            assert_eq!(ViewProps::deserialize(&again).ok(), Some(view), "{props}");
        }

        let act = |action: Value| view(json!({"type": "card", "children": [], "action": action}));
        for action in [
            json!({"type": "set_param", "param": "n", "value": 3}),
            json!({"type": "set_param", "param": "pick", "value": "b"}),
            json!({"type": "set_param", "param": "on", "value": false}),
            json!({"type": "set_param", "param": "sym", "value": "index:$SPX"}),
            json!({"type": "set_symbol", "symbol": "equity:SPY"}),
            json!({"type": "set_symbol", "symbol": "$sym"}),
            json!({"type": "ask_draft", "text": "Why under $5?"}),
            json!({"type": "stage_draft", "symbol": "equity:SPY", "side": "sell", "qty": "$n", "price": "12.50"}),
            json!({"type": "stage_draft", "symbol": "$sym", "side": "buy"}),
        ] {
            assert_eq!(check(VIEW, &act(action.clone())), Ok(()), "{action}");
        }
        for action in [
            json!({"type": "place_order", "symbol": "equity:SPY", "side": "buy"}),
            json!({"type": "open_url", "url": "https://x.test"}),
            json!({"type": "ask", "text": "x"}),
            json!({"type": "set_param", "param": "gone", "value": 3}),
            json!({"type": "set_param", "param": "n", "value": 11}),
            json!({"type": "set_param", "param": "n", "value": "$n + 1"}),
            json!({"type": "set_param", "param": "pick", "value": "c"}),
            json!({"type": "set_param", "param": "sym", "value": "AMD"}),
            json!({"type": "set_symbol", "symbol": "SPY"}),
            json!({"type": "set_symbol", "symbol": "$pick"}),
            json!({"type": "set_symbol", "symbol": "$n"}),
            json!({"type": "set_symbol", "symbol": {"column": "symbol"}}),
            json!({"type": "ask_draft", "text": " "}),
            json!({"type": "ask_draft", "text": "x", "send": true}),
            json!({"type": "stage_draft", "symbol": "equity:SPY", "side": "buy", "live": true}),
            json!({"type": "stage_draft", "symbol": "equity:SPY", "side": "buy", "qty": "-1"}),
            json!({"type": "stage_draft", "symbol": "equity:SPY", "side": "buy", "qty": "$pick"}),
        ] {
            bad(VIEW, act(action));
        }

        let quote = json!({"product": "quotes", "column": "last"});
        for root in [
            json!({"type": "html", "html": "<b>x</b>"}),
            json!({"type": "stack"}),
            json!({"children": []}),
            json!({"type": "stack", "children": [], "style": "x"}),
            json!({"type": "stack", "children": [{"type": "script"}]}),
            json!({"type": "grid", "columns": 0, "children": []}),
            json!({"type": "grid", "columns": 13, "children": []}),
            json!({"type": "card", "title": "<img src=x onerror=y>", "children": []}),
            json!({"type": "section", "title": "</p>", "children": []}),
            json!({"type": "section", "title": "${n}", "children": []}),
            json!({"type": "section", "title": "At $n", "children": []}),
            json!({"type": "stat", "label": "x", "value": 42}),
            json!({"type": "stat", "label": "x", "value": "a + b"}),
            json!({"type": "stat", "label": "x", "value": {"expr": "a + b"}}),
            json!({"type": "stat", "label": "x", "value": {"column": "last"}}),
            json!({"type": "table", "source": {"table": "t1"}}),
            json!({"type": "paths", "source": {"product": "bars"}, "columns": []}),
            json!({"type": "profile", "source": {"product": "p.q"}, "columns": ["a", "b", "c"]}),
            json!({"type": "levels", "price": quote, "levels": []}),
            json!({"type": "repeat", "source": {"product": "movers"},
                   "template": {"type": "tick", "value": {"words": {"symbols": "x"}, "column": "last"}}}),
        ] {
            bad(VIEW, view(root));
        }
        let root = json!({"type": "section", "title": "DTE < 7", "children": []});
        assert_eq!(check(VIEW, &view(root.clone())), Ok(()));
        bad(VIEW, json!({"root": root, "script": "x"}));
        bad(VIEW, json!({"root": root, "title": "<script>"}));
        bad(VIEW, json!({}));
    }

    /// Props off the schema, or a part no view holds, are refused at the
    /// innermost node that is, however deep, and an options part a word its read
    /// refuses.
    #[test]
    fn a_refusal_names_the_node_and_what_it_misfits() {
        let deep = |part: Value| {
            view(json!({"type": "stack", "children": [
                {"type": "section", "title": "x", "children": []},
                {"type": "repeat", "source": {"product": "movers"},
                 "template": {"type": "card", "children": [part]}}]}))
        };
        let bars = |limit: Value| json!({"type": "table", "source": {"product": "bars", "words": {"limit": limit}}});
        // Its figures read the repeat's row.
        let text = |text: &str| {
            json!({"type": "text", "text": text, "figures": {
                "chg": {"value": {"column": "change_pct"}, "format": "percent"},
                "last": {"value": {"column": "last"}}}})
        };
        let nine: Map<String, Value> = (0..9)
            .map(|i| (format!("f{i}"), json!({"value": {"column": "last"}})))
            .collect();
        let candles = |product: &str, levels: usize| {
            let level = json!({"label": "x", "tone": "up", "value": {"column": "last"}});
            json!({"type": "candles", "source": {"product": product, "words": {"symbols": "$sym"}},
                "levels": vec![level; levels]})
        };
        for (part, why) in [
            (
                bars(json!(20)),
                "invalid type: integer `20`, expected a string",
            ),
            (
                bars(json!(true)),
                "invalid type: boolean `true`, expected a string",
            ),
            (
                json!({"type": "section", "children": []}),
                "missing field `title`",
            ),
            (text("At {hi}"), "no figure hi: it has chg, last"),
            (
                json!({"type": "text", "text": "At {hi}"}),
                "no figure hi: it has none",
            ),
            (
                text("{sym} rose"),
                "no figure sym: write $sym for the param",
            ),
            (
                text("${sym} rose"),
                "no figure sym: write $sym for the param",
            ),
            (text("At ${last}"), "write {last}: its format prints it"),
            (
                text("At {last:.2f}"),
                "a brace holds a figure's name alone, as {last}",
            ),
            (
                text("At {{last}}"),
                "a brace holds a figure's name alone, as {last}",
            ),
            (
                text("At {last"),
                "a brace holds a figure's name alone, as {last}",
            ),
            (
                text("At last}"),
                "a brace holds a figure's name alone, as {last}",
            ),
            (
                text("At {}"),
                "a brace holds a figure's name alone, as {last}",
            ),
            (
                text("At ${last * 2}"),
                "a brace holds a figure's name alone, as {last}",
            ),
            (text("$foo rose"), "no param foo"),
            (
                text("At <b>{last}</b>"),
                "At <b>{last}</b>: text holds no markup",
            ),
            (text(" "), "text has no words"),
            (text(&"é".repeat(501)), "text takes at most 500 characters"),
            (
                json!({"type": "text", "text": "x", "figures": nine}),
                "figures takes at most 8",
            ),
            (
                json!({"type": "symbol_input", "param": "pick"}),
                "pick is no symbol param",
            ),
            (candles("quotes", 0), "it draws bars, not quotes"),
            (candles("bars", 5), "levels takes at most 4"),
        ] {
            let at = "root.children[1].template.children[0]";
            assert_eq!(bad(VIEW, deep(part)), format!("{at}: {why}"));
        }
        for levels in [0, 4] {
            assert_eq!(check(VIEW, &deep(candles("bars", levels))), Ok(()));
        }
        assert_eq!(bad(VIEW, json!({"title": "x"})), "missing field `root`");

        let source = |words: Value| json!({"product": "options/surface", "words": words});
        let one = |words| view(json!({"type": "smile", "source": source(words)}));
        assert_eq!(
            bad(
                VIEW,
                one(json!({"symbols": "equity:SPY", "expiry": "2027-01-15"}))
            ),
            "root: read/options/surface takes symbols, provider, expiries, dte_to, strikes; not expiry"
        );
        check(
            VIEW,
            &one(json!({"symbols": "equity:SPY", "expiries": "2027-01-15"})),
        )
        .unwrap();
    }

    /// An Undo of a request's edits beside a table the trader sorted since: in
    /// the same section it keeps the sort; where the request changed what the
    /// list holds, nothing says which part was sorted, and it stays.
    #[test]
    fn a_view_goes_back_beside_a_table_sorted_since_where_its_place_is_sure() {
        let kind = PaneKindRecord::Plugin(VIEW.into());
        let table = json!({"type": "table", "source": {"product": "acme.movers"}});
        let figure = |label: &str| json!({"type": "stat", "label": label, "value": {"product": "acme.flow", "column": "net"}});
        let section = |parts: &[&Value]| {
            view(json!({"type": "stack", "children": [
                {"type": "section", "title": "x", "children": parts}]}))
        };
        let mut sorted = table.clone();
        sorted["sort"] = json!({"column": "last", "dir": "desc"});
        let (net, flow) = (figure("Net"), figure("Flow"));
        let (from, to) = (section(&[&table, &net]), section(&[&table, &flow]));
        assert_eq!(
            made(&kind, &section(&[&sorted, &net]), &from, &to),
            Some(section(&[&sorted, &flow]))
        );
        assert!(as_left(&kind, &section(&[&sorted, &net]), &from));
        assert!(!as_left(&kind, &to, &from));
        let to = section(&[&net]);
        assert_eq!(made(&kind, &section(&[&sorted, &net]), &from, &to), None);
        assert_eq!(made(&kind, &from, &from, &to), Some(to));
    }

    /// UC11: each node by its place: what a linked provider serves, what none
    /// linked does, and what nobody built.
    #[test]
    fn a_views_nodes_say_what_each_lacks() {
        use taji_brokerage::{
            DataProduct,
            InstrumentClass::{Equity, Option as Opt},
        };
        use taji_plugin::{Plugin as _, vendor::Span};
        let server = |id, reads, on| readiness::Server {
            id,
            name: id.to_uppercase(),
            reads,
            fills: &[],
            unclassed: &[],
            metered: false,
            linked: on,
            on,
        };
        let world = World {
            servers: vec![
                server("on", &[(Equity, DataProduct::Quotes, Span::Now)], true),
                server("far", &[(Opt, DataProduct::Chains, Span::Now)], false),
            ],
            plugins: vec![crate::sessions::Sessions.manifest()],
            ..World::default()
        };
        let props = json!({"params": {"who": {"type": "select", "default": "equity:SPY", "options": [{"value": "equity:SPY"}]}},
            "root": {"type": "stack", "children": [
                {"type": "segmented", "param": "who"},
                {"type": "stat", "label": "Last", "value": {"product": "quotes", "words": {"symbols": "$who"}, "column": "last"}},
                {"type": "smile", "source": {"product": "options/surface", "words": {"symbols": "$who"}}},
                {"type": "stat", "label": "Flow", "value": {"product": "acme.flow", "column": "net"}},
                {"type": "repeat", "source": {"product": "taji.sessions", "words": {"symbols": "$who"}},
                 "template": {"type": "tick", "value": {"column": "nope"}}},
                {"type": "table", "source": {"product": "barz"}},
                {"type": "stat", "label": "As of", "value": {"product": "taji.sessions", "column": "knowable_utc"}}]}});
        assert_eq!(check(VIEW, &props), Ok(()));
        let nodes = view_readiness(&ViewProps::deserialize(&props).expect("a view"), &world);
        let said: Vec<_> = (nodes.iter())
            .map(|node| (node.node_id.as_str(), node.status, node.detail.as_str()))
            .collect();
        use NodeStatus::{MissingData, NotBuilt, Ready};
        assert_eq!(said[0], ("root", Ready, "Ready"));
        assert_eq!(said[1], ("root.children[0]", Ready, "Ready"));
        assert_eq!(
            said[2],
            ("root.children[1]", Ready, "Ready: quotes from ON")
        );
        assert_eq!((said[3].0, said[3].1), ("root.children[2]", MissingData));
        assert!(said[3].2.contains("link FAR"), "{}", said[3].2);
        assert_eq!(nodes[3].needs[0].class, Some("option"));
        assert_eq!(
            said[4],
            (
                "root.children[3]",
                NotBuilt,
                "Not built: no product acme.flow"
            )
        );
        assert_eq!((said[5].0, said[5].1), ("root.children[4]", MissingData));
        assert_eq!(
            said[6],
            (
                "root.children[4].template",
                NotBuilt,
                "Not built: no column nope of taji.sessions"
            )
        );
        assert_eq!(
            said[7],
            ("root.children[5]", NotBuilt, "Not built: no product barz")
        );
        // The kernel's own column, in no product's declaration.
        assert_eq!((said[8].0, said[8].1), ("root.children[6]", MissingData));
        assert_eq!(said.len(), 9);

        // A read under a sum is the node's too, its lack told by the sum; one of numbers alone reads nothing.
        let sum = |product: &str, calc: &str| {
            json!({"type": "tick", "value": {"product": product,
                "words": {"symbols": "$who", "calc": calc}, "column": "x"}})
        };
        let quote =
            json!({"value": {"product": "quotes", "words": {"symbols": "$sym"}, "column": "last"}});
        let props = json!({"params": {
                "who": {"type": "select", "default": "equity:SPY", "options": [{"value": "equity:SPY"}]},
                "risk": {"type": "number", "default": 1},
                "sym": {"type": "symbol", "default": "equity:SPY"}},
            "root": {"type": "stack", "children": [
                sum("quotes", "x = last; near = chains.strike"),
                sum("quotes", "x = quotes[symbols=$who&calc=y = last * $risk].y"),
                {"type": "tick", "value": {"product": "calc", "words": {"calc": "x = usd(1000) * $risk%"}, "column": "x"}},
                {"type": "tick", "value": {"product": "calc", "words": {"calc": "x = acme.flow[symbols=$who].net"}, "column": "x"}},
                sum("taji.sessions", "x = gap_pct * 2"),
                {"type": "text", "text": "$sym is at {last}", "figures": {"last": quote}},
                {"type": "text", "text": "$sym is at {last}, high {high}", "figures": {"last": quote,
                    "high": {"value": {"product": "details", "words": {"symbols": "$sym"}, "column": "high_52w"}}}},
                {"type": "candles", "source": {"product": "bars", "words": {"symbols": "$sym"}},
                 "levels": [{"label": "Last", "tone": "accent", "value": quote["value"]}]}]}});
        assert_eq!(check(VIEW, &props), Ok(()));
        let view = ViewProps::deserialize(&props).expect("a view");
        let nodes = view_readiness(&view, &world);
        let said = |i: usize| (nodes[i].status, nodes[i].detail.as_str());
        let products = |i: usize| nodes[i].products.join(" ");
        assert_eq!((said(1).0, &*products(1)), (MissingData, "quotes chains"));
        assert!(said(1).1.starts_with("near: Needs "), "{}", said(1).1);
        assert_eq!(said(2), (Ready, "Ready: quotes from ON"));
        assert_eq!((said(3), &*products(3)), ((Ready, "Ready"), ""));
        assert_eq!(said(4), (NotBuilt, "x: Not built: no product acme.flow"));
        assert_eq!(
            said(5).0,
            MissingData,
            "x is its sum's column: {}",
            said(5).1
        );
        assert_eq!(said(6), (Ready, "Ready: quotes from ON"));
        assert_eq!((said(7).0, &*products(7)), (MissingData, "details quotes"));
        assert_eq!((said(8).0, &*products(8)), (MissingData, "bars quotes"));
        assert_eq!(nodes[8].needs[0].class, Some("equity"));
        assert_eq!(short(&view, &world).len(), 5);
    }

    /// A view takes a provider's pin for a read a provider answers, never for
    /// sums alone.
    #[test]
    fn a_view_of_sums_alone_takes_no_pin() {
        let view = PaneKindRecord::Plugin(VIEW.into());
        let part =
            |product: &str, words: Value| json!({ "rows": { "product": product, "words": words } });
        let sums = part("calc", json!({ "calc": "a = 1" }));
        let quotes = part("quotes", json!({ "symbols": "equity:SPY" }));
        assert!(!takes_pin(&view, &json!({ "view": { "body": [&sums] } })));
        assert!(takes_pin(
            &view,
            &json!({ "view": { "body": [&sums, &quotes] } })
        ));
    }

    /// A sum no read ever answers is refused where its view is written, told
    /// with its place, in the text its params make where it takes one; a sum
    /// with params that do hold is taken, and its columns are its names.
    #[test]
    fn a_sum_that_never_holds_is_refused_where_its_view_is_written() {
        let sum = |product: &str, calc: &str, column: &str| {
            stat(
                &json!({"product": product, "words": {"symbols": "equity:NVDA", "calc": calc}, "column": column}),
            )
        };
        let figure =
            |calc: &str| stat(&json!({"product": "calc", "words": {"calc": calc}, "column": "x"}));
        let taken = |props: Value| {
            assert_eq!(check(VIEW, &props), Ok(()), "{props}");
            answerable(VIEW, &props, &Value::Null)
        };
        let why = |props: Value| match taken(props.clone()) {
            Err(Refused::Bad(why)) => why,
            other => panic!("{props}: {other:?}"),
        };
        let off_high = "off_high = quotes.last / high_52w - 1";
        assert_eq!(taken(sum("details", off_high, "off_high")), Ok(()));
        assert_eq!(taken(sum("details", off_high, "high_52w")), Ok(()));
        assert!(
            why(sum("details", &off_high.replace("52w", "52"), "off_high")).starts_with(
                "root: calc: off_high: high_52 is no column of details at 26: it has "
            )
        );
        assert!(why(sum("details", off_high, "nope")).contains("get/details has no column nope"));
        let unit = why(figure("x = price(450) + 3%"));
        assert!(
            unit.starts_with("root: calc: x: ") && !unit.contains("in `"),
            "{unit}"
        );
        assert_eq!(
            taken(figure(
                "risk = usd(100000) * $n%; x = floor(risk / price($free))"
            )),
            Ok(())
        );
        let unit = why(figure("x = price($free) + $n%"));
        assert!(unit.starts_with("root: calc: x: "), "{unit}");
        assert!(unit.ends_with(", in `x = price(5) + 5%`"), "{unit}");
        let under = why(figure("x = quotes[symbols=$pick].last"));
        assert!(under.starts_with("root: calc: x: "), "{under}");
        assert_eq!(
            taken(figure("x = acme.flow[symbols=equity:SPY].net")),
            Ok(())
        );
        for item in [
            "equity:BRK.B",
            "index:$SPX",
            "crypto:BTC/USD",
            "spread:buy:1:SPY270115C00560000,sell:1:SPY270115C00570000",
        ] {
            let mut props = figure("x = quotes[symbols=$sym].last");
            props["params"]["sym"]["default"] = json!(item);
            assert_eq!(taken(props), Ok(()), "{item}");
        }
        let sentence = |calc: &str| {
            view(json!({"type": "text", "text": "{x}", "figures": {
                "x": {"value": {"product": "calc", "words": {"calc": calc}, "column": "x"}}}}))
        };
        assert!(why(sentence("x = price(450) + 3%")).starts_with("root: calc: x: "));
    }

    /// A `select` the trader moves can make a list too: the part says so, and the pick stands.
    #[test]
    fn candles_and_paths_over_a_list_are_refused_the_agent_alone() {
        let part = |kind: &str, symbols: &str| {
            let mut part = json!({"type": kind, "source": {"product": "bars",
                "words": {"symbols": symbols, "timeframe": "D", "limit": "20"}}});
            if kind == "paths" {
                part["columns"] = json!([{"column": "close"}]);
            }
            part
        };
        let of = |picked: &str, root: Value| {
            json!({"params": {
                    "pick": {"type": "select", "default": picked, "options": [
                        {"value": "equity:SPY"}, {"value": "equity:SPY,equity:QQQ"}]},
                    "strike": {"type": "number", "default": 560}},
                "root": root})
        };
        let list = "equity:SPY,equity:QQQ";
        for kind in ["candles", "paths"] {
            let drawn = |symbols: &str, picked: &str| of(picked, part(kind, symbols));
            let held = drawn("$pick", list);
            for (props, not) in [
                (drawn(list, "equity:SPY"), list),
                (drawn("$pick,equity:QQQ", "equity:SPY"), list),
                (
                    drawn("$pick,equity:SPY", "equity:SPY"),
                    "equity:SPY,equity:SPY",
                ),
                (held.clone(), list),
            ] {
                assert_eq!(check(VIEW, &props), Ok(()), "{props}");
                assert_eq!(
                    answerable(VIEW, &props, &Value::Null),
                    Err(Refused::Bad(format!(
                        "root: {kind} draw one symbol, not {not}: put one a symbol in a `grid`, or all of them in a `table`"
                    )))
                );
            }
            let spread = "spread:buy:1:SPY270115C00$strike000,sell:1:SPY270115C00570000";
            for symbols in ["$pick", spread] {
                let props = drawn(symbols, "equity:SPY");
                let held = answerable(VIEW, &props, &Value::Null);
                assert_eq!(held, Ok(()), "{kind} of {symbols}");
            }
            assert_eq!(answerable(VIEW, &held, &held), Ok(()), "{kind}");

            // What the refusal says to write.
            let each = ["equity:SPY", "equity:QQQ"].map(|one| part(kind, one));
            let mut table = part("table", list);
            table["columns"] = json!([{"column": "symbol"}, {"column": "close"}]);
            for root in [json!({"type": "grid", "children": each}), table] {
                let props = of(list, root);
                assert_eq!(check(VIEW, &props), Ok(()), "{props}");
                let held = answerable(VIEW, &props, &Value::Null);
                assert_eq!(held, Ok(()), "{props}");
            }
        }
    }

    #[test]
    fn a_title_is_the_products_description_the_studys_title_or_the_tables_title() {
        let words = |named: Named<'_>| match named {
            Named::Product("taji.sessions") => Some("One row per regular session.".to_owned()),
            Named::Study("s1") => Some("SPY · Path over the session".to_owned()),
            Named::Table("t1") => Some("Value screen".to_owned()),
            _ => None,
        };
        let cases = [
            (
                TABLE,
                json!({"source": {"product": "taji.sessions"}}),
                Some("One row per regular session."),
            ),
            (
                TABLE,
                json!({"source": {"table": "t1"}}),
                Some("Value screen"),
            ),
            (
                CARD,
                json!({"study": "s1", "table": "t1"}),
                Some("SPY · Path over the session"),
            ),
            (
                CARD,
                json!({"study": "s1", "part": "distribution"}),
                Some("Distribution · SPY · Path over the session"),
            ),
            (
                CARD,
                json!({"study": "s1", "part": "head"}),
                Some("SPY · Path over the session"),
            ),
            (CARD, json!({"study": "s9", "part": "near"}), None),
            (
                CARD,
                json!({"product": "taji.sessions", "columns": ["gap_pct"]}),
                Some("One row per regular session."),
            ),
            (TABLE, json!({"source": {"table": "t9"}}), None),
            (
                TABLE,
                json!({"source": {"table": "t1"}, "title": "Large prints"}),
                Some("Large prints"),
            ),
            (CALENDAR, json!({"view": "today"}), None),
            (
                CALENDAR,
                json!({"view": "today", "title": "Today's tape"}),
                Some("Today's tape"),
            ),
            (CARD, Value::Null, None),
            (CARD, json!({"indicator": "x@1"}), Some("x@1")),
            (
                CARD,
                json!({"indicator": "x@1", "title": "Call wall · session zones"}),
                Some("Call wall · session zones"),
            ),
            (TABLE, json!({"source": {}}), None),
            (
                PROFILE,
                json!({"source": {"product": "taji.sessions"}, "columns": ["a"]}),
                Some("One row per regular session."),
            ),
            (
                PROFILE,
                json!({"source": {"product": "taji.sessions"}, "columns": ["a"], "title": "Strikes · gamma"}),
                Some("Strikes · gamma"),
            ),
            (
                PROFILE,
                json!({"source": {"product": "taji.nope"}, "columns": ["a"]}),
                None,
            ),
            (LEVELS, json!({"chart": 1, "levels": []}), Some("Levels")),
            (
                LEVELS,
                json!({"chart": 1, "levels": [], "title": "Levels · distance"}),
                Some("Levels · distance"),
            ),
            (
                VIEW,
                json!({"title": "Gamma", "root": {"type": "stack", "children": []}}),
                Some("Gamma"),
            ),
            (
                VIEW,
                json!({"root": {"type": "stack", "children": []}}),
                None,
            ),
            ("chart", json!({"study": "s1"}), None),
        ];
        for (kind, props, want) in cases {
            assert_eq!(
                title(kind, &props, words).as_deref(),
                want,
                "{kind} {props}"
            );
        }
    }

    #[test]
    fn the_words_are_the_manifests_the_core_rows_and_the_desks_files() {
        use taji_plugin::Plugin as _;
        let dir = tempfile::tempdir().expect("a dir");
        let spec = json!({
            "events": {"list": [{"symbol": "equity:SPY", "at_utc": 0}]},
            "measure": {"path": {"span": [0, 388]}},
            "horizons": "session",
        });
        let card = json!({"symbols": ["equity:SPY"], "bar": "minute", "rows": [{"horizon": "session", "lead": "up 20 of 29 times"}]});
        for (sub, id, body) in [
            (STUDIES, "s1", json!({"spec": spec, "card": card})),
            (STUDIES, "s2", json!({"spec": spec, "card": null})),
            (
                STUDIES,
                "s3",
                json!({"question": "It gapped this morning. What do days like this usually do?", "spec": spec, "card": null}),
            ),
            (
                STUDIES,
                "s4",
                json!({"spec": {"split": {"column": "iv", "above": 0}}, "card": card}),
            ),
            (
                STUDIES,
                "s5",
                json!({"question": "Is it different on high-IV days?", "spec": {"split": {"column": "iv", "above": 0}}, "card": null}),
            ),
            (TABLES, "t1", json!({"title": "Value screen"})),
        ] {
            std::fs::create_dir_all(dir.path().join(sub)).expect("made");
            std::fs::write(
                dir.path().join(sub).join(format!("{id}.json")),
                body.to_string(),
            )
            .expect("written");
        }
        let manifests = [crate::sessions::Sessions.manifest()];
        let shelf = Shelf::load(dir.path());
        let words = |named| words(named, &shelf, &manifests);
        assert!(
            words(Named::Product("taji.sessions"))
                .is_some_and(|d| d.starts_with("Each regular session's opening gap"))
        );
        assert!(words(Named::Product("bars")).is_some());
        assert_eq!(words(Named::Product("taji.nope")), None);
        assert_eq!(
            words(Named::Study("s1")).as_deref(),
            Some("SPY · Path over the session"),
            "never the lead"
        );
        assert_eq!(
            words(Named::Study("s3")).as_deref(),
            Some("It gapped this morning. What do days like this usually do?")
        );
        assert_eq!(
            words(Named::Study("s4")).as_deref(),
            Some("SPY · stored by an older Taji"),
            "a spec that no longer reads names the study"
        );
        assert_eq!(
            words(Named::Study("s5")).as_deref(),
            Some("Is it different on high-IV days?")
        );
        assert_eq!(words(Named::Table("t1")).as_deref(), Some("Value screen"));
        for none in [
            Named::Study("s2"),
            Named::Study("s9"),
            Named::Study("../studies/s1"),
            Named::Table(""),
        ] {
            assert_eq!(words(none), None, "{none:?}");
        }
    }
}
