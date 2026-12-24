//! The stock pane kinds `taji.table`, `taji.card`, `taji.profile` and
//! `taji.levels`, `[[ui.panes]]` rows of
//! the kernel plugin `taji` (`sessions.toml`) whose window half is compiled
//! in (`plugins/stock/ui`), and the core kind `calendar`'s props. A pane
//! holds its props whole: [`check`] is the
//! one validator `add_pane`, `set_props` and boot share, the schema
//! `GET /read/plugins` lists is [`schema`]'s, the title the kernel words
//! for a pane (View8) is [`title`]'s, what a docked one keeps current
//! is [`kept`]'s, what a desk keeps current is [`named`]'s, and the product
//! a table or card reads, which judges its state and `origin`, is [`product`]'s.

use std::collections::BTreeMap;
use std::path::Path;

use schemars::{JsonSchema, Schema};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use taji_pane_layout::{ColumnRef, Desk, KindPane, PaneKindRecord, PaneLayout};
use taji_plugin::Manifest;
use taji_types::DeskId;

use crate::badge::Signal;
use crate::desks_dir::{STUDIES, TABLES};
use crate::study::runs::Kept;

/// The table's kind.
pub const TABLE: &str = "taji.table";
/// The card's kind.
pub const CARD: &str = "taji.card";
/// The profile's kind.
pub const PROFILE: &str = "taji.profile";
/// The levels list's kind.
pub const LEVELS: &str = "taji.levels";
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
    pub table: String,
}

/// One drawn column.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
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
    Percent,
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
    pub column: String,
    pub dir: Dir,
}

/// A sort's direction.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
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
    pub product: String,
    #[serde(default)]
    pub words: BTreeMap<String, String>,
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
pub enum Level {
    /// A column of a product's latest row for the chart's symbol.
    Column(ColumnLevel),
    /// An output's last value of a binding on the chart.
    Indicator(IndicatorLevel),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ColumnLevel {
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
        _ => Err(Refused::NoProps),
    }
}

/// A stored pane's props as boot loads them: as stored when `kind` takes
/// them, else `null`, a pane not yet configured, with a warning.
#[must_use]
pub fn stored(desk: DeskId, pane: u32, kind: &PaneKindRecord, props: &Value) -> Value {
    let word = word(kind);
    match check(&word, props) {
        Ok(()) => props.clone(),
        Err(why) => {
            log::warn!(
                "persist boot: desk {desk} pane {pane} ({word}): props its kind refuses ({why:?}), loaded empty"
            );
            Value::Null
        }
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

/// `kind`'s props schema; `None` for a kind that holds none.
#[must_use]
pub fn schema(kind: &str) -> Option<Schema> {
    match kind {
        TABLE => Some(schemars::schema_for!(TableProps)),
        CARD => Some(schemars::schema_for!(CardProps)),
        PROFILE => Some(schemars::schema_for!(ProfileProps)),
        LEVELS => Some(schemars::schema_for!(LevelsProps)),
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
/// stored table that `dir` holds, with its columns' signals where it reads,
/// an indicator card's indicator as `indicator` resolves it, a table or card
/// over a product `written` says a written plugin serves, on whichever column
/// a study of its rows tested;
/// `None` for any other pane.
pub fn badged(
    kind: &PaneKindRecord,
    props: &Value,
    dir: Option<&Path>,
    indicator: impl FnOnce(&str) -> Option<Signal>,
    written: impl FnOnce(&str) -> bool,
) -> Option<Signal> {
    let word = word(kind);
    match (word.as_str(), kept(kind, props)) {
        (TABLE, Some(Kept::Table(id))) => {
            let dir = dir?;
            let held = (uuid::Uuid::parse_str(&id).ok())
                .and_then(|uuid| crate::study::runs::stored(dir, uuid));
            match held {
                Some(table) => Some(table.signal()),
                None => (dir.join(TABLES).join(format!("{id}.json")).is_file()).then_some(
                    Signal::Table {
                        id,
                        columns: Vec::new(),
                    },
                ),
            }
        }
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

/// The words [`title`] takes on a desk whose directory is `dir`: a plugin
/// product's description, else a core product's summary; a stored study's
/// title, else, where its spec no longer reads, its symbols said so; a stored
/// table's title. A study still running and run from no playbook, or an id
/// that names no file of the desk's, has none.
#[must_use]
pub fn words(named: Named<'_>, dir: Option<&Path>, manifests: &[Manifest]) -> Option<String> {
    #[derive(Deserialize)]
    struct Study {
        #[serde(default)]
        question: Option<String>,
        #[serde(default)]
        spec: crate::study::runs::StoredSpec,
        card: Option<Card>,
    }
    #[derive(Deserialize)]
    struct Card {
        symbols: Vec<String>,
        bar: String,
        rows: Vec<Row>,
    }
    #[derive(Deserialize)]
    struct Row {
        horizon: crate::study::Horizon,
    }
    #[derive(Deserialize)]
    struct Titled {
        title: String,
    }
    match named {
        Named::Product(product) => (manifests.iter())
            .flat_map(|m| m.products.iter().map(move |p| (m, p)))
            .find(|(m, p)| product == format!("{}.{}", m.id, p.name))
            .map(|(_, p)| p.description.clone())
            .or_else(|| crate::wire::routes::product_summary(product)),
        Named::Study(id) => {
            let study = file::<Study>(dir, STUDIES, id)?;
            if let Some(question) = study.question {
                return Some(question);
            }
            let Ok(spec) = study.spec.0 else {
                let symbols = study.card.map(|card| card.symbols).unwrap_or_default();
                return Some(crate::study::card::unread_title(&symbols));
            };
            let card = study.card?;
            let horizons: Vec<_> = card.rows.iter().map(|row| row.horizon).collect();
            Some(crate::study::card::title(
                &spec,
                &card.symbols,
                &card.bar,
                &horizons,
            ))
        }
        Named::Table(id) => file::<Titled>(dir, TABLES, id).map(|t| t.title),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn bad(kind: &str, props: Value) -> String {
        match check(kind, &props) {
            Err(Refused::Bad(why)) => why,
            other => panic!("{props}: {other:?}"),
        }
    }

    /// A stock kind's schema, and no other kind has one, takes no field it
    /// does not name; stored props it does not take load as null.
    #[test]
    fn a_stored_panes_props_load_as_stored_only_where_its_kinds_schema_takes_them() {
        for kind in [TABLE, CARD, PROFILE, LEVELS, CALENDAR] {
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

        let kind = PaneKindRecord::Plugin(CARD.into());
        let fits = json!({"study": "s1"});
        let desk = DeskId::new();
        assert_eq!(stored(desk, 1, &kind, &fits), fits);
        assert_eq!(stored(desk, 2, &kind, &json!({"nope": 1})), Value::Null);
        let calendar = PaneKindRecord::Calendar;
        let today = json!({"view": "today"});
        assert_eq!(stored(desk, 3, &calendar, &today), today);
        assert_eq!(
            stored(desk, 4, &calendar, &json!({"view": "month"})),
            Value::Null
        );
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
        for (word, props, want) in cases {
            assert_eq!(
                badged(&kind(word), &props, Some(dir.path()), custom, written),
                want,
                "{word} {props}"
            );
        }
        assert_eq!(
            badged(
                &kind(CARD),
                &json!({"indicator": "gone@1"}),
                None,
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
            let signal = badged(&kind, &props, Some(dir.path()), |_| None, |_| written)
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
        let words = |named| words(named, Some(dir.path()), &manifests);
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
