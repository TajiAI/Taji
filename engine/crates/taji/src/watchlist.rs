//! The Desk's watchlists: the active list's rows (symbols, each its own key,
//! and `###<name>` section rows), the
//! other lists by name, the columns and symbol display every list shows, and
//! the Desk's flag per symbol across every list.
//! Prices ride the watches' quote hold ([`crate::watches::ask`]); the change
//! and the extended-hours change are against the kernel's quote day
//! ([`taji_trading::quotes::day`]), the volume the quote's own where its
//! provider states one, else the session's so far
//! ([`taji_trading::quotes::session_volume`]).

use crate::wire::Code;
use std::collections::BTreeMap;
use std::path::Path;

use chrono::{DateTime, NaiveDate, Utc};
use rust_decimal::Decimal;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use taji_brokerage::{InstrumentClass, Subject};
use taji_pane_layout::{
    Flag, Listed, SECTION, ShelvedList, SymbolDisplay, WatchColumn, Watchlists,
};
use taji_trading::hub::HistoryPlane;
use taji_trading::quotes::{Backoff, Day};
use taji_types::OHLCV;

use crate::wire::Reply;
use crate::wire::answers::{Nothing, ask};
use crate::wire::data::Days;

/// What the feed knows about one listed symbol.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Quote {
    pub last: Option<Decimal>,
    /// When `last` traded, UTC seconds; `None` where no trade dates it.
    pub last_at: Option<i64>,
    pub prev_close: Option<Decimal>,
    /// The day's volume so far as the newest quote states it
    /// ([`taji_brokerage::QuoteTick::volume`]).
    pub stated_volume: Option<Decimal>,
    /// The session's volume so far off Taji's bars.
    pub volume: Option<Decimal>,
    /// Today's regular close once the session has ended, which an
    /// extended-hours change is against.
    pub session_close: Option<Decimal>,
    /// When that close is, UTC seconds, where the symbol trades past it
    /// ([`taji_trading::quotes::extended_from`]).
    pub extended_from: Option<i64>,
    /// The provider word streaming it, `None` while none does.
    pub source: Option<String>,
    /// Why no provider streams it; `None` while one does.
    pub refused: Option<String>,
}

/// A list or section name: trimmed, 1 to 128 characters.
fn named(value: &str, field: &str) -> Result<String, Reply> {
    Some(value.trim())
        .filter(|name| !name.is_empty() && name.chars().count() <= 128)
        .map(str::to_string)
        .ok_or_else(|| {
            Reply::refusal(
                Code::BadAsk,
                format!("{field} is 1 to 128 characters, not blank"),
            )
        })
}

/// One item (`equity:AAPL`), or a `###` section keeping its name as written.
pub(crate) fn listed(raw: &str) -> Result<Listed, Reply> {
    let raw = Some(raw.trim())
        .filter(|symbol| !symbol.is_empty())
        .ok_or_else(|| Reply::refusal(Code::BadAsk, "symbol is an item, not blank"))?;
    if let Some(name) = raw.strip_prefix(SECTION) {
        return Ok(Listed::Section(named(name, "symbol")?));
    }
    taji_brokerage::parse_item(raw)
        .map(Listed::Item)
        .map_err(|why| Reply::refusal(Code::BadAsk, format!("symbol {why}")))
}

/// `{symbol}` of an untyped body, as [`listed`] reads it.
pub(crate) fn symbol(body: &Value) -> Result<Listed, Reply> {
    listed(body["symbol"].as_str().unwrap_or_default())
}

/// The most rows (sections too) a list holds: each listed item takes a quote
/// feed and a blocking daily read.
const MAX_ROWS: usize = 1_000;

/// One `watchlist/<verb>` on a Desk.
#[derive(Clone, Debug, PartialEq)]
pub enum Edit {
    /// A row at `at` (the list's end where `None`), on the list named `list`
    /// (the active one where `None`).
    Add {
        row: Listed,
        at: Option<usize>,
        list: Option<String>,
    },
    Remove(Listed),
    /// The fields named; the rest stay.
    Set {
        columns: Option<Vec<WatchColumn>>,
        /// Folded into `columns` by [`labelled`].
        add: Option<Vec<WatchColumn>>,
        logo: Option<bool>,
        show: Option<SymbolDisplay>,
    },
    /// A new empty list, made active.
    Create(String),
    /// The list named `list` (the active one where `None`) renamed `name`.
    Rename {
        name: String,
        list: Option<String>,
    },
    Pick(String),
    /// A symbol's flag set, or cleared where `None`.
    Flag {
        symbol: Subject,
        flag: Option<Flag>,
    },
    UnflagAll,
    /// The active list copied under `name`, made active; a list named `list`
    /// copied beside it, the active one staying.
    Copy {
        name: String,
        list: Option<String>,
    },
    /// The active list's rows emptied.
    Clear,
    /// A shelved list dropped.
    Delete(String),
}

/// A row to list.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NewListing {
    /// The item, `kind:key` (`equity:AAPL`; bare text is 400, naming `equity:<it>`), or `###<name>` a section row kept as written.
    symbol: String,
    /// The row index it goes at; absent, the list's end.
    #[serde(default)]
    at: Option<usize>,
    /// The list of that name (404 one there is not); absent, the active list.
    #[serde(default)]
    list: Option<String>,
}

/// A row to unlist, from the active list.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Listing {
    /// The item, `kind:key`, or `###<name>` a section row.
    symbol: String,
}

/// How every list shows; at least one member.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ListDisplay {
    /// The figures each row shows after its symbol, kept in the standard order.
    #[serde(default)]
    columns: Option<Vec<WatchColumn>>,
    /// Columns appended to `columns` where sent, else to the list's current columns; the answer is that of posting them all as `columns` (dedup, order, 400 `too_many`).
    #[serde(default)]
    add: Option<Vec<WatchColumn>>,
    /// Whether the symbol's logo disc is shown.
    #[serde(default)]
    logo: Option<bool>,
    /// What the symbol cell reads, `symbol` or `name`.
    #[serde(default)]
    show: Option<SymbolDisplay>,
}

/// A list by name: `create` makes it active, `pick` makes another list active, `delete` drops one not active (409 with a sentence the active one).
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ListName {
    /// The list's name, 1 to 128 characters.
    name: String,
}

/// A list's new name: `rename` renames it, `copy` copies it under the name.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ListRename {
    /// The name the list takes, 1 to 128 characters; `copy` makes the active list's copy active.
    name: String,
    /// The list of that name (404 one there is not); absent, the active list. A copy of another list leaves the active list active.
    #[serde(default)]
    list: Option<String>,
}

/// A symbol's flag.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ListingFlag {
    /// A symbol listed in any list (404 one not listed); a section row is 400.
    symbol: String,
    /// A colour, or `null` to unflag.
    #[serde(deserialize_with = "nullable")]
    #[schemars(required, schema_with = "nullable_flag")]
    flag: Option<Flag>,
}

/// `required` alone drops `null` from an `Option`'s schema.
fn nullable_flag(generator: &mut schemars::SchemaGenerator) -> schemars::Schema {
    generator.subschema_for::<Option<Flag>>()
}

/// A member that is required and may be `null`: serde reads an absent `Option` as `None`.
fn nullable<'de, D: serde::Deserializer<'de>, T: serde::Deserialize<'de>>(
    deserializer: D,
) -> Result<Option<T>, D::Error> {
    Option::deserialize(deserializer)
}

/// The edit `watchlist/<verb>` asks for.
///
/// # Errors
/// 400 naming the member that is missing or malformed, `set` with none of its
/// members, a section carrying a flag.
pub fn editing(verb: &str, body: &[u8]) -> Result<Edit, Reply> {
    let list = |list: Option<String>| list.map(|list| named(&list, "list")).transpose();
    Ok(match verb {
        "add" => {
            let NewListing {
                symbol,
                at,
                list: on,
            } = ask(body)?;
            Edit::Add {
                row: listed(&symbol)?,
                at,
                list: list(on)?,
            }
        }
        "remove" => Edit::Remove(listed(&ask::<Listing>(body)?.symbol)?),
        "set" => {
            let ListDisplay {
                columns,
                add,
                logo,
                show,
            } = ask(body)?;
            if columns.is_none() && add.is_none() && logo.is_none() && show.is_none() {
                return Err(Reply::refusal(
                    Code::BadAsk,
                    "set takes columns, add, logo or show",
                ));
            }
            let columns = columns.map(ordered).transpose()?;
            Edit::Set {
                columns,
                add,
                logo,
                show,
            }
        }
        "create" => Edit::Create(named(&ask::<ListName>(body)?.name, "name")?),
        "rename" => {
            let ListRename { name, list: on } = ask(body)?;
            Edit::Rename {
                name: named(&name, "name")?,
                list: list(on)?,
            }
        }
        "flag" => {
            let ListingFlag { symbol, flag } = ask(body)?;
            let Listed::Item(symbol) = listed(&symbol)? else {
                return Err(Reply::refusal(
                    Code::BadAsk,
                    "symbol is a section, which carries no flag",
                ));
            };
            Edit::Flag { symbol, flag }
        }
        "unflag_all" => {
            ask::<Nothing>(body)?;
            Edit::UnflagAll
        }
        "copy" => {
            let ListRename { name, list: on } = ask(body)?;
            Edit::Copy {
                name: named(&name, "name")?,
                list: list(on)?,
            }
        }
        "clear" => {
            ask::<Nothing>(body)?;
            Edit::Clear
        }
        "delete" => Edit::Delete(named(&ask::<ListName>(body)?.name, "name")?),
        _ => Edit::Pick(named(&ask::<ListName>(body)?.name, "name")?),
    })
}

/// `edit`'s `add` folded into its `columns` (the list's `current` ones where
/// none are sent), the columns checked ([`checked`]); a table is read off the
/// Desk's directory `dir`.
///
/// # Errors
/// As [`checked`]'s.
pub fn labelled(edit: &mut Edit, current: &[WatchColumn], dir: Option<&Path>) -> Result<(), Reply> {
    let Edit::Set { columns, add, .. } = edit else {
        return Ok(());
    };
    if let Some(add) = add.take() {
        let mut all = columns.take().unwrap_or_else(|| current.to_vec());
        all.extend(add);
        *columns = Some(ordered(all)?);
    }
    let Some(columns) = columns else {
        return Ok(());
    };
    checked(columns, &|id| crate::reach::stored(dir?, id))
}

/// Added columns checked, given the kernel's label and a product's words
/// made canonical ([`crate::indicators::checked_column`]), then
/// deduplicated again (a word written equal to its default is the column
/// without it); a `{tool}` column's table is `table`'s, by its id.
///
/// # Errors
/// 400 `bad_column`, in a sentence, for a product, a table or a column that is
/// not there, a snapshot product, a word the product does not take, a column
/// that is neither a number nor a bool, `rank` on a table that is not ranked;
/// 400 `too_many` past [`WatchColumn::ordered`]'s cap.
pub fn checked(
    columns: &mut Vec<WatchColumn>,
    table: &dyn Fn(&str) -> Option<crate::table::Table>,
) -> Result<(), Reply> {
    let products: Vec<(&str, &str)> = (columns.iter())
        .filter_map(|column| match column {
            WatchColumn::Product { product } => {
                Some((product.name.as_str(), product.column.as_str()))
            }
            _ => None,
        })
        .collect();
    let shared: Vec<bool> = (columns.iter())
        .map(|column| match column {
            WatchColumn::Product { product } => (products.iter())
                .any(|(name, word)| *word == product.column && *name != product.name),
            _ => false,
        })
        .collect();
    for (column, shared) in columns.iter_mut().zip(shared) {
        match column {
            WatchColumn::Figure(_) => {}
            WatchColumn::Product { product } => {
                crate::indicators::checked_column(product, shared).map_err(bad_column)?;
            }
            WatchColumn::Tool { tool } => {
                let held = table(&tool.table);
                tool.label = Some(crate::reach::label(tool, held.as_ref()).map_err(bad_column)?);
            }
        }
    }
    *columns = ordered(std::mem::take(columns))?;
    Ok(())
}

fn ordered(columns: Vec<WatchColumn>) -> Result<Vec<WatchColumn>, Reply> {
    WatchColumn::ordered(columns).map_err(|why| Reply::refusal(Code::TooMany, why))
}

fn bad_column(why: String) -> Reply {
    Reply::refusal(Code::BadColumn, why)
}

/// The active list's name.
#[must_use]
pub fn name(lists: &Watchlists) -> &str {
    lists.name.as_deref().unwrap_or("Watchlist")
}

/// `edit` on the active list's `rows` and the Desk's `lists`; the row a
/// `remove` unlisted, else `None`.
///
/// # Errors
/// 409 `duplicate` adding a listed row, or a list name taken, 409 `list_full`
/// adding to a list of [`MAX_ROWS`]; 404 `symbol`
/// removing or flagging what is not listed, 404 `list` picking or deleting a
/// list there is not; 409 `list_shown` deleting the active list; 400 `bad_ask`
/// for an `at` past the list's end.
pub fn apply(
    rows: &mut Vec<Listed>,
    lists: &mut Watchlists,
    edit: Edit,
) -> Result<Option<Listed>, Reply> {
    let removed = edited(rows, lists, edit)?;
    // A flag lasts while its symbol is listed somewhere.
    let listed: std::collections::HashSet<&Subject> = rows
        .iter()
        .chain(lists.shelved.iter().flat_map(|list| &list.rows))
        .filter_map(|row| match row {
            Listed::Item(item) => Some(item),
            Listed::Section(_) => None,
        })
        .collect();
    lists.flags.retain(|item, _| listed.contains(item));
    Ok(removed)
}

/// Where the list named `list` is shelved; `None` for the active list.
fn shelved(lists: &Watchlists, list: Option<String>) -> Result<Option<usize>, Reply> {
    match list {
        Some(wanted) if wanted != name(lists) => lists
            .shelved
            .iter()
            .position(|list| list.name == wanted)
            .map(Some)
            .ok_or_else(|| Reply::refusal(Code::List, format!("no list {wanted}"))),
        _ => Ok(None),
    }
}

fn edited(
    rows: &mut Vec<Listed>,
    lists: &mut Watchlists,
    edit: Edit,
) -> Result<Option<Listed>, Reply> {
    let taken = |lists: &Watchlists, wanted: &str| {
        name(lists) == wanted || lists.shelved.iter().any(|list| list.name == wanted)
    };
    match edit {
        Edit::Add { row, at, list } => {
            let rows = match shelved(lists, list)? {
                Some(at) => &mut lists.shelved[at].rows,
                None => rows,
            };
            if at.is_some_and(|at| at > rows.len()) {
                return Err(Reply::refusal(Code::BadAsk, "at is past the list's end"));
            }
            if rows.contains(&row) {
                return Err(Reply::refusal(
                    Code::Duplicate,
                    "a row or a list name already held",
                ));
            }
            if rows.len() >= MAX_ROWS {
                return Err(Reply::refusal(
                    Code::ListFull,
                    format!("a list holds {MAX_ROWS} rows"),
                ));
            }
            rows.insert(at.unwrap_or(rows.len()), row);
        }
        Edit::Remove(symbol) => {
            let before = rows.len();
            rows.retain(|held| *held != symbol);
            if rows.len() == before {
                return Err(Reply::refusal(
                    Code::Symbol,
                    format!("{symbol} is not listed"),
                ));
            }
            return Ok(Some(symbol));
        }
        Edit::Set {
            columns,
            logo,
            show,
            ..
        } => {
            lists.columns = columns.unwrap_or_else(|| lists.columns.clone());
            lists.logo = logo.unwrap_or(lists.logo);
            lists.show = show.unwrap_or(lists.show);
        }
        Edit::Create(wanted) => {
            if taken(lists, &wanted) {
                return Err(Reply::refusal(
                    Code::Duplicate,
                    "a row or a list name already held",
                ));
            }
            let held = ShelvedList {
                name: name(lists).to_string(),
                rows: std::mem::take(rows),
            };
            lists.shelved.push(held);
            lists.name = Some(wanted);
        }
        Edit::Rename { name: wanted, list } => {
            let at = shelved(lists, list)?;
            let was = at.map_or(name(lists), |at| &lists.shelved[at].name);
            if wanted != was && taken(lists, &wanted) {
                return Err(Reply::refusal(
                    Code::Duplicate,
                    "a row or a list name already held",
                ));
            }
            match at {
                Some(at) => lists.shelved[at].name = wanted,
                None => lists.name = Some(wanted),
            }
        }
        Edit::Pick(wanted) => {
            let at = lists
                .shelved
                .iter()
                .position(|list| list.name == wanted)
                .ok_or_else(|| Reply::refusal(Code::List, format!("no list {wanted}")))?;
            let picked = lists.shelved.remove(at);
            let held = ShelvedList {
                name: name(lists).to_string(),
                rows: std::mem::replace(rows, picked.rows),
            };
            lists.shelved.push(held);
            lists.name = Some(picked.name);
        }
        Edit::Flag { symbol, flag } => {
            let listed = rows
                .iter()
                .chain(lists.shelved.iter().flat_map(|list| &list.rows))
                .any(|row| matches!(row, Listed::Item(item) if *item == symbol));
            if !listed {
                return Err(Reply::refusal(
                    Code::Symbol,
                    format!("{symbol} is not listed"),
                ));
            }
            match flag {
                Some(flag) => lists.flags.insert(symbol, flag),
                None => lists.flags.remove(&symbol),
            };
        }
        Edit::UnflagAll => lists.flags.clear(),
        Edit::Copy { name: wanted, list } => {
            let at = shelved(lists, list)?;
            if taken(lists, &wanted) {
                return Err(Reply::refusal(
                    Code::Duplicate,
                    "a row or a list name already held",
                ));
            }
            match at {
                Some(at) => {
                    let rows = lists.shelved[at].rows.clone();
                    lists.shelved.push(ShelvedList { name: wanted, rows });
                }
                None => {
                    lists.shelved.push(ShelvedList {
                        name: name(lists).to_string(),
                        rows: rows.clone(),
                    });
                    lists.name = Some(wanted);
                }
            }
        }
        Edit::Clear => rows.clear(),
        Edit::Delete(wanted) => {
            if wanted == name(lists) {
                return Err(Reply::refusal(
                    Code::ListShown,
                    format!("{wanted} is the list shown; pick another list before deleting it"),
                ));
            }
            let at = lists
                .shelved
                .iter()
                .position(|list| list.name == wanted)
                .ok_or_else(|| Reply::refusal(Code::List, format!("no list {wanted}")))?;
            lists.shelved.remove(at);
        }
    }
    Ok(None)
}

/// A Desk's watchlist: the active list's rows, every list, and how rows show.
#[derive(Serialize, JsonSchema)]
pub struct Watchlist {
    /// The active list's name, `Watchlist` until renamed.
    pub name: String,
    /// Every list, the active first.
    pub lists: Vec<ListSummary>,
    /// The Desk's flag per item across every list (`{"equity:NFLX": "green"}`), a flag dropped with its symbol's last row.
    #[schemars(with = "BTreeMap<String, Flag>")]
    pub flags: BTreeMap<Subject, Flag>,
    /// The figures every list shows after the symbol, in the standard order; default `last`, `change`, `change_pct`.
    pub columns: Vec<WatchColumn>,
    /// Whether the symbol's logo disc is shown, default `true`.
    pub logo: bool,
    /// What the symbol cell reads, `symbol` or `name`.
    pub show: SymbolDisplay,
    /// The active list in its order.
    pub rows: Vec<WatchlistRow>,
}

/// What `watchlist/remove` answers: the row it unlisted.
#[derive(Serialize, JsonSchema)]
pub struct Unlisted {
    /// The row as listed: the item, or `###<name>` for a section.
    pub removed: String,
    /// The `/ws/live` number of the frame the verb sent: a frame at or past it covers the change.
    pub seq: u64,
}

/// One list's name and how many symbols it holds.
#[derive(Serialize, JsonSchema)]
pub struct ListSummary {
    /// The list's name.
    pub name: String,
    /// Its symbol rows, sections not counted.
    pub symbols: usize,
}

/// One row of the active list.
#[derive(Serialize, JsonSchema)]
#[serde(untagged)]
pub enum WatchlistRow {
    Section(WatchlistSection),
    Symbol(Box<WatchlistSymbol>),
}

/// A section row.
#[derive(Serialize, JsonSchema)]
pub struct WatchlistSection {
    /// `###<name>`.
    pub symbol: String,
    /// The section's name.
    pub section: String,
}

/// A symbol row.
#[derive(Serialize, JsonSchema)]
pub struct WatchlistSymbol {
    /// The item, `kind:key`.
    pub symbol: String,
    /// The symbol's class word, `null` for an item with none.
    pub class: Option<String>,
    /// What the chart node's `view` carries as `instrument`.
    pub instrument: crate::tree::InstrumentSpec,
    #[serde(flatten)]
    pub figures: Figures,
    /// One per added column, in `columns`' order: a product column's newest
    /// row knowable now, read each minute; a tool column's cell in its stored
    /// table. `null` for no row, a null cell or a refused read, never zero.
    pub added: Vec<Option<crate::table::TableCell>>,
    /// One per added column, in `columns`' order: why a product column's read
    /// was refused, in the hub's words, where its cell holds no row; `null`
    /// otherwise.
    pub added_refused: Vec<Option<String>>,
}

/// The `desk/<id>/watchlist` node: the active list's name, every list's
/// name and symbol count, how rows show, the flags, and `rows`.
#[must_use]
pub fn node(lists: &Watchlists, active: &[Listed], rows: Vec<WatchlistRow>) -> Value {
    let count = |rows: &[Listed]| {
        rows.iter()
            .filter(|row| matches!(row, Listed::Item(_)))
            .count()
    };
    let mut every = vec![ListSummary {
        name: name(lists).to_string(),
        symbols: count(active),
    }];
    every.extend(lists.shelved.iter().map(|list| ListSummary {
        name: list.name.clone(),
        symbols: count(&list.rows),
    }));
    crate::wire::to_wire(Watchlist {
        name: name(lists).to_string(),
        lists: every,
        flags: lists.flags.clone(),
        columns: lists.columns.clone(),
        logo: lists.logo,
        show: lists.show,
        rows,
    })
}

/// A symbol row's figures, each `null` when a side is missing.
#[derive(Serialize, JsonSchema)]
pub struct Figures {
    /// The newest price off the hub's quote upstream on the symbol (the watches' one).
    pub last: Option<Decimal>,
    /// The quote day's previous close, Taji's: the trading day before's daily bar.
    pub prev_close: Option<Decimal>,
    /// `session_close` (else `last`) less `prev_close`.
    pub change: Option<Decimal>,
    /// `change` in percent.
    pub change_pct: Option<Decimal>,
    /// The day's so far as the quote states it, else the session's minutes', else the latest daily bar's through `get/bars`, none bought.
    pub volume: Option<Decimal>,
    /// The session's regular close once it ended, an equity's, option's or index's alone.
    pub session_close: Option<Decimal>,
    /// `last - session_close` where the symbol trades past that close (an equity or option: an index has one session).
    pub ext_change: Option<Decimal>,
    /// `ext_change` in percent.
    pub ext_change_pct: Option<Decimal>,
    /// The provider word streaming the symbol, `null` while none does.
    pub source: Option<String>,
    /// Why no provider streams it, `null` while one does.
    pub refused: Option<String>,
    /// The figures above Taji worked out, by name: every one but `last` and a `volume` the quote states.
    pub computed: Vec<&'static str>,
}

/// A symbol row's figures off `quote`, each `null` when a side is missing, as
/// the quote day's ([`taji_trading::quotes::figures`]): once the session has
/// closed, the change is its close's and the extended-hours change `last`'s
/// against that close, where `last` traded after it.
#[must_use]
pub fn figures(quote: &Quote) -> Figures {
    let against = |price: Option<Decimal>, base: Option<Decimal>| {
        let change = price.zip(base).map(|(l, p)| l - p);
        let pct = price
            .zip(base)
            .filter(|(_, base)| !base.is_zero())
            .and_then(|(l, base)| ((l - base) / base).checked_mul(Decimal::ONE_HUNDRED))
            .map(|pct| pct.normalize());
        (change, pct)
    };
    let price = quote
        .session_close
        .filter(|_| quote.last.is_some())
        .or(quote.last);
    let (change, change_pct) = against(price, quote.prev_close);
    let past = quote
        .last_at
        .zip(quote.extended_from)
        .is_some_and(|(at, close)| at > close);
    let (ext_change, ext_change_pct) = against(quote.last, quote.session_close.filter(|_| past));
    let bars_volume = quote.volume.filter(|_| quote.stated_volume.is_none());
    let computed = [
        ("prev_close", quote.prev_close),
        ("change", change),
        ("change_pct", change_pct),
        ("volume", bars_volume),
        ("session_close", quote.session_close),
        ("ext_change", ext_change),
        ("ext_change_pct", ext_change_pct),
    ]
    .into_iter()
    .filter_map(|(name, figure)| figure.map(|_| name))
    .collect();
    Figures {
        last: quote.last,
        prev_close: quote.prev_close,
        change,
        change_pct,
        volume: quote.stated_volume.or(quote.volume),
        session_close: quote.session_close,
        ext_change,
        ext_change_pct,
        source: quote.source.clone(),
        refused: quote.refused.clone(),
        computed,
    }
}

/// The day a daily bar dated before it is the previous close: New York's for
/// every class but crypto, which closes its day at UTC midnight, as does a
/// series, which has no class and no session.
#[must_use]
pub fn today(class: Option<InstrumentClass>, now: DateTime<Utc>) -> NaiveDate {
    match class {
        Some(InstrumentClass::Crypto) | None => now.date_naive(),
        _ => jiff::Timestamp::from_second(now.timestamp())
            .ok()
            .and_then(|ts| ts.in_tz("America/New_York").ok())
            .and_then(|z| {
                let d = z.date();
                NaiveDate::from_ymd_opt(
                    i32::from(d.year()),
                    u32::from(d.month().unsigned_abs()),
                    u32::from(d.day().unsigned_abs()),
                )
            })
            .unwrap_or_else(|| now.date_naive()),
    }
}

/// What the kernel's quote day and the session's minutes say of a symbol.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Daily {
    pub prev_close: Option<Decimal>,
    /// The session's minutes', else the latest daily bar's `v`.
    pub volume: Option<Decimal>,
    /// The session's regular close once it ended, an equity's, option's or
    /// index's alone, as [`taji_trading::quotes::figures`] takes it.
    pub session_close: Option<Decimal>,
    /// As [`Quote::extended_from`].
    pub extended_from: Option<i64>,
}

impl From<&Day> for Daily {
    fn from(day: &Day) -> Self {
        Self {
            prev_close: day.prev_close,
            volume: None,
            session_close: day
                .regular_close
                .filter(|_| day.class != InstrumentClass::Future && day.cal.is_some()),
            extended_from: taji_trading::quotes::extended_from(day).map(jiff::Timestamp::as_second),
        }
    }
}

/// The latest daily bar's volume dated `today` at most, each bar stamped at
/// its date's UTC midnight.
#[must_use]
pub fn volume(
    bars: &[OHLCV],
    class: Option<InstrumentClass>,
    now: DateTime<Utc>,
) -> Option<Decimal> {
    let today = today(class, now);
    bars.iter()
        .filter_map(|bar| {
            Some((
                DateTime::from_timestamp(bar.time, 0)?.date_naive(),
                bar.volume,
            ))
        })
        .filter(|(day, _)| *day <= today)
        .max_by_key(|(day, _)| *day)
        .map(|(_, volume)| volume)
}

/// How long an open session's volume stands: the minutes' grain.
const VOLUME_REREAD_S: i64 = 60;

/// The listed rows' [`Daily`], read through one [`Days`]: a row's day is read
/// once its session turns (or its previous close lacks), its volume every
/// [`VOLUME_REREAD_S`] while the session is open, once more at each turn, and
/// when a failed daily read is due again.
#[derive(Default)]
pub struct DailyReader {
    days: Days,
    rows: BTreeMap<Subject, Held>,
}

struct Held {
    /// The streaming provider the row was last read under.
    source: Option<String>,
    volume: Option<Decimal>,
    /// The session's date, whether it was open, and the second the volume
    /// was read at; `None` until a read succeeded.
    read: Option<(jiff::civil::Date, bool, i64)>,
    backoff: Backoff,
}

impl DailyReader {
    /// `item`'s [`Daily`] at `now`, `None` for a `now` out of range. A
    /// change of `source` (a provider linked or lost) reads the day again at
    /// once. Blocking: vendor round trips.
    #[must_use]
    pub fn read(
        &mut self,
        item: &Subject,
        source: Option<String>,
        hub: &dyn HistoryPlane,
        now: DateTime<Utc>,
    ) -> Option<Daily> {
        let at = now.timestamp();
        let instant = jiff::Timestamp::from_second(at).ok()?;
        let held = self.rows.entry(item.clone()).or_insert_with(|| Held {
            source: source.clone(),
            volume: None,
            read: None,
            backoff: Backoff::default(),
        });
        if held.source != source {
            held.source = source;
            held.read = None;
            held.backoff = Backoff::default();
            self.days.forget(item);
        }
        let day = crate::block_on(self.days.held_day(item, hub, instant));
        let open = taji_trading::quotes::figures(day, None, instant).session == Some("regular");
        let (date, mut daily) = (day.session_date, Daily::from(day));
        let due = held.read.is_none_or(|(d, was, read)| {
            d != date || was != open || (open && at - read >= VOLUME_REREAD_S)
        }) || held.backoff.due(at);
        if due {
            let volume = crate::block_on(taji_trading::quotes::session_volume(
                hub,
                item,
                instant,
                &mut held.backoff,
            ));
            held.read = volume.is_ok().then_some((date, open, at));
            held.volume = volume
                .ok()
                .flatten()
                .or_else(|| bars_volume(item, hub, now));
        }
        daily.volume = held.volume;
        Some(daily)
    }
}

/// The latest daily bar's volume through `get/bars` (never `fetch`, so nothing
/// is bought), for a session with no volume served.
fn bars_volume(item: &Subject, hub: &dyn HistoryPlane, now: DateTime<Utc>) -> Option<Decimal> {
    let at = now.timestamp();
    // Ten days span two sessions across any weekend and holiday.
    let g = taji_brokerage::Get {
        from: Some(at - 10 * 86_400),
        timeframe: Some(taji_types::Timeframe::Daily),
        limit: Some(taji_trading::hub::DEFAULT_LIMIT),
        ..taji_brokerage::Get::new(
            taji_brokerage::DataProduct::Bars,
            vec![item.clone()],
            taji_brokerage::read::open_end(at),
        )
    };
    let bars = crate::wire::data::answer(&g, &taji_brokerage::Policy::default(), hub, at)
        .ok()
        .and_then(|answer| {
            Some(taji_brokerage::read::ohlcv(
                answer.parts.first()?.rows.batch()?,
            ))
        })
        .unwrap_or_default();
    volume(&bars, item.class(), now)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use serde_json::json;

    fn d(v: f64) -> rust_decimal::Decimal {
        taji_types::px::from_f64(v).unwrap()
    }

    fn status(result: Result<impl std::fmt::Debug, Reply>) -> u16 {
        result.expect_err("a refusal").status
    }

    fn add(body: &str) -> Result<Edit, Reply> {
        editing("add", body.as_bytes())
    }

    /// A held row as `desk.json` spells it.
    fn listed(row: &str) -> Listed {
        serde_json::from_value(json!({ "symbol": row })).expect(row)
    }

    fn rows(rows: &[&str]) -> Vec<Listed> {
        rows.iter().map(|row| listed(row)).collect()
    }

    #[test]
    fn a_row_is_one_item_or_a_section() {
        let row = |body: &str| match add(body).unwrap() {
            Edit::Add { row, .. } => row,
            edit => panic!("{edit:?}"),
        };
        assert_eq!(row(r#"{"symbol":" equity:aapl "}"#), listed("equity:AAPL"));
        assert_eq!(
            editing("remove", br#"{"symbol":"crypto:btc/usd"}"#).unwrap(),
            Edit::Remove(listed("crypto:BTC/USD"))
        );
        assert_eq!(
            row(r#"{"symbol":"continuous:ES.c.0"}"#).to_string(),
            "continuous:ES.c.0",
            "a roll keeps its spelling"
        );
        assert_eq!(
            row("{\"symbol\":\"### Indices \"}"),
            Listed::Section("Indices".into()),
            "a section keeps its case"
        );
        let refused = add(r#"{"symbol":"AAPL"}"#).expect_err("an untyped symbol");
        assert_eq!(refused.status, 400);
        let answer = serde_json::from_slice::<Value>(&refused.body).unwrap();
        assert!(
            answer["reason"].as_str().unwrap().contains("equity:AAPL"),
            "{answer}"
        );
    }

    #[test]
    fn a_bad_body_is_400_bad_ask_saying_what_is_wrong() {
        for (verb, body, field) in [
            ("add", "{}", "symbol"),
            ("add", r#"{"symbol":"  "}"#, "symbol"),
            ("add", r#"{"symbol":3}"#, "expected a string"),
            ("add", "{\"symbol\":\"###\"}", "symbol"),
            (
                "add",
                r#"{"symbol":"equity:qqq","at":-1}"#,
                "expected usize",
            ),
            ("set", "{}", "columns, add, logo or show"),
            (
                "set",
                r#"{"columns":["last","bid"]}"#,
                "unknown variant `bid`",
            ),
            ("set", r#"{"columns":"last"}"#, "expected a sequence"),
            ("set", r#"{"logo":"yes"}"#, "expected a boolean"),
            ("set", r#"{"show":"logo"}"#, "unknown variant `logo`"),
            ("create", "{}", "name"),
            ("rename", r#"{"name":" "}"#, "name"),
            ("pick", r#"{"name":4}"#, "expected a string"),
            ("flag", r#"{"flag":"red"}"#, "symbol"),
            ("flag", r#"{"symbol":"equity:AAPL"}"#, "flag"),
            (
                "flag",
                r#"{"symbol":"equity:AAPL","flag":"gold"}"#,
                "unknown variant `gold`",
            ),
            (
                "flag",
                "{\"symbol\":\"###Indices\",\"flag\":\"red\"}",
                "symbol",
            ),
            ("copy", "{}", "name"),
            (
                "add",
                r#"{"symbol":"equity:AAPL","list":3}"#,
                "expected a string",
            ),
            ("rename", r#"{"name":"Core","list":" "}"#, "list"),
            ("copy", r#"{"name":"Core","list":[]}"#, "expected a string"),
            ("delete", r#"{"name":""}"#, "name"),
        ] {
            let refused = editing(verb, body.as_bytes()).expect_err(body);
            assert_eq!(refused.status, 400, "{verb} {body}");
            let answer = serde_json::from_slice::<Value>(&refused.body).unwrap();
            assert_eq!(answer["error"], "bad_ask", "{verb} {body}");
            assert!(
                answer["reason"].as_str().unwrap().contains(field),
                "{verb} {body}: {answer}"
            );
        }
        assert_eq!(status(editing("add", b"no")), 400);
    }

    #[test]
    fn a_list_holds_no_more_than_its_cap() {
        let mut lists = Watchlists::default();
        let mut held: Vec<Listed> = (0..MAX_ROWS)
            .map(|n| listed(&format!("equity:S{n}")))
            .collect();
        let over = |list| Edit::Add {
            row: listed("equity:OVER"),
            at: None,
            list,
        };
        let refused = apply(&mut held, &mut lists, over(None)).expect_err("past the cap");
        assert_eq!(refused.status, 409);
        let answer = serde_json::from_slice::<Value>(&refused.body).unwrap();
        assert_eq!(answer["error"], "list_full");
        assert!(answer["reason"].as_str().unwrap().contains("1000"));
        assert_eq!(held.len(), MAX_ROWS);
        lists.shelved.push(ShelvedList {
            name: "Full".into(),
            rows: held.clone(),
        });
        let refused = apply(&mut Vec::new(), &mut lists, over(Some("Full".into())));
        assert_eq!(status(refused), 409);
        held.pop();
        apply(&mut held, &mut lists, over(None)).unwrap();
        assert_eq!(held.len(), MAX_ROWS);
    }

    #[test]
    fn rows_and_sections_are_listed_once_where_asked() {
        let (mut rows, mut lists) = (Vec::new(), Watchlists::default());
        let mut apply =
            |verb: &str, body: &str| apply(&mut rows, &mut lists, editing(verb, body.as_bytes())?);
        apply("add", r#"{"symbol":"equity:AAPL"}"#).unwrap();
        apply("add", r#"{"symbol":"continuous:ES.c.0"}"#).unwrap();
        apply("add", "{\"symbol\":\"###Futures\",\"at\":1}").unwrap();
        apply("add", "{\"symbol\":\"###Stocks\",\"at\":0}").unwrap();
        assert_eq!(status(apply("add", r#"{"symbol":"equity:AAPL"}"#)), 409);
        assert_eq!(status(apply("add", "{\"symbol\":\"###Stocks\"}")), 409);
        assert_eq!(
            status(apply("add", r#"{"symbol":"equity:QQQ","at":9}"#)),
            400
        );
        assert_eq!(
            apply("remove", "{\"symbol\":\"###Futures\"}").unwrap(),
            Some(Listed::Section("Futures".into()))
        );
        assert_eq!(status(apply("remove", "{\"symbol\":\"###Futures\"}")), 404);
        assert_eq!(
            rows,
            super::tests::rows(&["###Stocks", "equity:AAPL", "continuous:ES.c.0"])
        );
    }

    fn set_of(columns: &Value) -> Edit {
        let body = json!({ "columns": columns }).to_string();
        editing("set", body.as_bytes()).expect("a set")
    }

    pub(crate) fn labelled_as(
        columns: &Value,
        dir: Option<&Path>,
    ) -> Result<Vec<WatchColumn>, Reply> {
        let mut edit = set_of(columns);
        labelled(&mut edit, &[], dir)?;
        let Edit::Set { columns, .. } = edit else {
            unreachable!()
        };
        Ok(columns.expect("columns"))
    }

    /// `add` on a list holding `current`, as `labelled` answers it.
    fn added_to(current: &[WatchColumn], add: &Value) -> Result<Vec<WatchColumn>, Reply> {
        let body = json!({ "add": add }).to_string();
        let mut edit = editing("set", body.as_bytes()).expect("a set");
        labelled(&mut edit, current, None)?;
        let Edit::Set { columns, .. } = edit else {
            unreachable!()
        };
        Ok(columns.expect("columns"))
    }

    fn refused(columns: &Value, dir: Option<&Path>) -> String {
        let reply = labelled_as(columns, dir).expect_err("a refusal");
        let body: Value = serde_json::from_slice(&reply.body).unwrap();
        assert_eq!(
            (reply.status, body["error"].as_str()),
            (400, Some("bad_column"))
        );
        body["reason"].as_str().unwrap_or_default().to_string()
    }

    #[test]
    fn more_than_six_added_columns_is_400_too_many() {
        let added: Vec<Value> = (0..7)
            .map(|i| json!({"tool": {"table": format!("{i}"), "column": "rank"}}))
            .collect();
        let body = json!({ "columns": added }).to_string();
        let reply = editing("set", body.as_bytes()).expect_err("a refusal");
        let body: Value = serde_json::from_slice(&reply.body).unwrap();
        assert_eq!(
            (reply.status, body["error"].as_str()),
            (400, Some("too_many"))
        );
    }

    #[test]
    fn a_product_column_reads_as_the_kernels_words_and_a_sent_label_is_replaced() {
        let got = labelled_as(
            &json!(["last", {"product": {"name": "quotes", "column": "bid", "label": "mine"}}]),
            None,
        )
        .unwrap();
        let WatchColumn::Product { product } = &got[1] else {
            panic!("{got:?}");
        };
        assert_eq!(product.label.as_deref(), Some("Bid"));
    }

    /// `toy-k6.levels`, registered once: a float word `rate_pct`, default 4, 0 to 20.
    fn register_toy() {
        static ONCE: std::sync::Once = std::sync::Once::new();
        ONCE.call_once(|| {
            use arrow::datatypes::{DataType, Field, Schema};
            crate::plugin::declare_product_words(
                "toy-k6.levels",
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
            taji_brokerage::DataProduct::register(
                "toy-k6.levels",
                "Toy levels.",
                &[("rate_pct".into(), "4".into())],
                std::sync::Arc::new(Schema::new(vec![
                    Field::new("ts_utc", DataType::Int64, false),
                    Field::new("call_wall", DataType::Float64, false),
                ])),
            )
            .expect("registers");
        });
    }

    /// Two products' columns of one word are told apart by product.
    #[test]
    fn columns_of_one_word_on_two_products_name_their_product() {
        register_toy();
        crate::indicators::tests::toy_walls();
        let got = labelled_as(
            &json!([
                {"product": {"name": "toy-k6.levels", "column": "call_wall"}},
                {"product": {"name": "toy-k2.walls", "column": "call_wall"}},
            ]),
            None,
        )
        .unwrap();
        let labels: Vec<_> = (got.iter())
            .map(|column| match column {
                WatchColumn::Product { product } => product.label.clone().unwrap_or_default(),
                _ => String::new(),
            })
            .collect();
        assert_eq!(
            labels,
            ["toy-k6.levels · Call wall", "toy-k2.walls · Call wall"]
        );
    }

    #[test]
    fn add_answers_as_posting_the_current_columns_and_the_added_as_columns() {
        register_toy();
        crate::indicators::tests::toy_walls();
        let held = json!({"product": {"name": "toy-k6.levels", "column": "call_wall"}});
        let new = json!({"product": {"name": "toy-k2.walls", "column": "call_wall"}});
        let current = labelled_as(&json!(["volume", held]), None).unwrap();
        let by_columns = labelled_as(&json!(["volume", held, new]), None).unwrap();
        assert_eq!(added_to(&current, &json!([new])).unwrap(), by_columns);
        assert_eq!(
            added_to(&current, &json!([new, "last"])).unwrap(),
            labelled_as(&json!(["volume", held, new, "last"]), None).unwrap(),
            "a figure takes its standard place"
        );
        let shared = by_columns.iter().filter_map(|column| match column {
            WatchColumn::Product { product } => product.label.clone(),
            _ => None,
        });
        assert_eq!(
            shared.collect::<Vec<_>>(),
            ["toy-k6.levels · Call wall", "toy-k2.walls · Call wall"],
            "the held column is relabelled beside its namesake"
        );
    }

    #[test]
    fn add_of_a_held_column_changes_nothing() {
        let current = labelled_as(
            &json!(["last", {"product": {"name": "quotes", "column": "bid"}}]),
            None,
        )
        .unwrap();
        let again = json!([{"product": {"name": "quotes", "column": "bid"}}, "last"]);
        assert_eq!(added_to(&current, &again).unwrap(), current);
    }

    #[test]
    fn add_past_six_added_columns_is_400_too_many() {
        let tool = |i: usize| json!({"tool": {"table": format!("{i}"), "column": "rank"}});
        let held: Vec<WatchColumn> =
            serde_json::from_value(Value::Array((0..6).map(tool).collect())).unwrap();
        let reply = added_to(&held, &json!([tool(6)])).expect_err("a refusal");
        let body: Value = serde_json::from_slice(&reply.body).unwrap();
        assert_eq!(
            (reply.status, body["error"].as_str()),
            (400, Some("too_many"))
        );
    }

    #[test]
    fn a_word_equal_to_its_default_and_none_are_one_column() {
        let toy = |words: Value| json!({"product": {"name": "toy-k6.levels", "column": "call_wall", "words": words}});
        register_toy();
        let got = labelled_as(&json!([toy(json!({"rate_pct": 4})), toy(json!({}))]), None).unwrap();
        assert_eq!(got.len(), 1, "{got:?}");
        let WatchColumn::Product { product } = &got[0] else {
            panic!("{got:?}");
        };
        assert_eq!(product.words["rate_pct"], json!(4), "stored canonical");
    }

    #[test]
    fn a_product_column_is_refused_unless_a_values_product_serves_it_as_a_number_or_bool() {
        let one = |product: Value| json!([{ "product": product }]);
        for (product, why) in [
            (json!({"name": "nope", "column": "x"}), "no product nope"),
            (
                json!({"name": "quotes", "column": "nope"}),
                "no number or bool column",
            ),
            (
                json!({"name": "quotes", "column": "provider"}),
                "no number or bool column",
            ),
            (
                json!({"name": "quotes", "column": "bid", "words": {"symbols": "equity:AAPL"}}),
                "takes no word symbols",
            ),
            (
                json!({"name": "quotes", "column": "bid", "words": {"nope": 1}}),
                "takes no word nope",
            ),
            (json!({"name": "chains", "column": "strike"}), "snapshot"),
        ] {
            let said = refused(&one(product.clone()), None);
            assert!(said.contains(why), "{product}: {said}");
        }
    }

    #[test]
    fn a_registered_products_float_word_passes() {
        register_toy();
        let got = labelled_as(
            &json!([{"product": {"name": "toy-k6.levels", "column": "call_wall", "words": {"rate_pct": 5.5}}}]),
            None,
        )
        .unwrap();
        let WatchColumn::Product { product } = &got[0] else {
            panic!("{got:?}");
        };
        assert_eq!(product.label.as_deref(), Some("Call wall (rate_pct 5.5)"));
        let said = refused(
            &json!([{"product": {"name": "toy-k6.levels", "column": "call_wall", "words": {"rate_pct": 30}}}]),
            None,
        );
        assert!(said.contains("above its max"), "{said}");
    }

    #[test]
    fn a_tool_column_reads_as_its_tables_title_and_column() {
        let dir = tempfile::tempdir().unwrap();
        let (ranked, plain) = (
            taji_types::ids::mint("table"),
            taji_types::ids::mint("table"),
        );
        for (id, rank) in [(ranked, true), (plain, false)] {
            let table = json!({
                "id": id.to_string(),
                "spec": {"universe": {"list": []}, "columns": []},
                "rank": rank.then(|| json!({"of": "t", "weights": {"a": 1}})),
                "title": "Hotlist",
                "computed_utc": 0,
                "columns": [{"name": "a", "label": "A", "unit": null, "how": ""}],
                "rows": [],
                "gaps": [],
                "assumed": [],
            });
            let path = dir.path().join(crate::desks_dir::TABLES);
            std::fs::create_dir_all(&path).unwrap();
            std::fs::write(path.join(format!("{id}.json")), table.to_string()).unwrap();
        }
        let tool = |table: uuid::Uuid, column: &str| json!([{ "tool": {"table": table.to_string(), "column": column, "label": "mine"} }]);
        let label = |columns: &Value| match &labelled_as(columns, Some(dir.path())).unwrap()[0] {
            WatchColumn::Tool { tool } => tool.label.clone().unwrap(),
            other => panic!("{other:?}"),
        };
        assert_eq!(label(&tool(plain, "a")), "Hotlist · A");
        assert_eq!(label(&tool(ranked, "rank")), "Hotlist · Rank");
        for (columns, why) in [
            (tool(plain, "rank"), "is not ranked"),
            (tool(plain, "nope"), "has no column nope"),
            (tool(taji_types::ids::mint("table"), "a"), "no stored table"),
            (
                json!([{"tool": {"table": "../x", "column": "a"}}]),
                "no stored table",
            ),
        ] {
            let said = refused(&columns, Some(dir.path()));
            assert!(said.contains(why), "{columns}: {said}");
        }
        assert!(refused(&tool(plain, "a"), None).contains("no stored table"));
    }

    #[test]
    fn set_changes_only_the_fields_it_names() {
        let (mut rows, mut lists) = (Vec::new(), Watchlists::default());
        let edit = editing("set", br#"{"columns":["volume","last","last"]}"#).unwrap();
        apply(&mut rows, &mut lists, edit).unwrap();
        let edit = editing("set", br#"{"logo":false,"show":"name"}"#).unwrap();
        apply(&mut rows, &mut lists, edit).unwrap();
        assert_eq!(
            lists.columns,
            [
                taji_pane_layout::WatchFigure::Last,
                taji_pane_layout::WatchFigure::Volume
            ]
            .map(WatchColumn::Figure),
            "the standard order, once"
        );
        assert!(!lists.logo);
        assert_eq!(lists.show, SymbolDisplay::Name);
    }

    #[test]
    fn lists_are_created_renamed_and_picked_by_name() {
        let (mut rows, mut lists) = (rows(&["equity:AAPL"]), Watchlists::default());
        let mut apply =
            |verb: &str, body: &str| apply(&mut rows, &mut lists, editing(verb, body.as_bytes())?);
        assert_eq!(status(apply("create", r#"{"name":"Watchlist"}"#)), 409);
        apply("create", r#"{"name":"Ready"}"#).unwrap();
        apply("add", r#"{"symbol":"continuous:NQ.c.0"}"#).unwrap();
        assert_eq!(status(apply("rename", r#"{"name":"Watchlist"}"#)), 409);
        apply("rename", r#"{"name":"Ready"}"#).unwrap();
        apply("rename", r#"{"name":"Futures"}"#).unwrap();
        assert_eq!(status(apply("pick", r#"{"name":"Ready"}"#)), 404);
        apply("pick", r#"{"name":"Watchlist"}"#).unwrap();
        assert_eq!(rows, super::tests::rows(&["equity:AAPL"]));
        assert_eq!(name(&lists), "Watchlist");
        let node = node(&lists, &rows, Vec::new());
        assert_eq!(
            node["lists"],
            json!([{"name": "Watchlist", "symbols": 1}, {"name": "Futures", "symbols": 1}])
        );
        assert_eq!(
            lists.shelved[0].rows,
            super::tests::rows(&["continuous:NQ.c.0"])
        );
    }

    #[test]
    fn a_flag_is_the_desk_s_across_every_list() {
        let (mut rows, mut lists) = (rows(&["equity:AAPL"]), Watchlists::default());
        let mut apply =
            |verb: &str, body: &str| apply(&mut rows, &mut lists, editing(verb, body.as_bytes())?);
        apply("flag", r#"{"symbol":"equity:aapl","flag":"red"}"#).unwrap();
        apply("create", r#"{"name":"Ready"}"#).unwrap();
        apply("add", r#"{"symbol":"equity:NFLX"}"#).unwrap();
        apply("flag", r#"{"symbol":"equity:NFLX","flag":"green"}"#).unwrap();
        apply("flag", r#"{"symbol":"equity:AAPL","flag":"blue"}"#).unwrap();
        assert_eq!(
            status(apply("flag", r#"{"symbol":"equity:QQQ","flag":"red"}"#)),
            404
        );
        apply("flag", r#"{"symbol":"equity:NFLX","flag":null}"#).unwrap();
        apply("add", r#"{"symbol":"equity:HOOD"}"#).unwrap();
        apply("flag", r#"{"symbol":"equity:HOOD","flag":"pink"}"#).unwrap();
        assert_eq!(
            node(&lists, &rows, Vec::new())["flags"],
            json!({"equity:AAPL": "blue", "equity:HOOD": "pink"})
        );
        let mut apply = |verb: &str, body: &str| {
            super::apply(&mut rows, &mut lists, editing(verb, body.as_bytes())?)
        };
        apply("remove", r#"{"symbol":"equity:HOOD"}"#).unwrap();
        assert_eq!(
            lists
                .flags
                .keys()
                .map(ToString::to_string)
                .collect::<Vec<_>>(),
            ["equity:AAPL"],
            "a flag goes with the symbol's last row"
        );
        super::apply(&mut rows, &mut lists, Edit::UnflagAll).unwrap();
        assert!(lists.flags.is_empty());
    }

    #[test]
    fn a_list_is_copied_cleared_and_deleted() {
        let (mut rows, mut lists) = (
            rows(&["equity:AAPL", "###Futures", "continuous:ES.c.0"]),
            Watchlists::default(),
        );
        let mut apply =
            |verb: &str, body: &str| apply(&mut rows, &mut lists, editing(verb, body.as_bytes())?);
        assert_eq!(status(apply("copy", r#"{"name":"Watchlist"}"#)), 409);
        apply("copy", r#"{"name":"Ready"}"#).unwrap();
        apply("clear", "{}").unwrap();
        apply("create", r#"{"name":"Rates"}"#).unwrap();
        let refused = apply("delete", r#"{"name":"Rates"}"#).expect_err("the active list");
        assert_eq!(refused.status, 409);
        assert!(
            serde_json::from_slice::<Value>(&refused.body).unwrap()["reason"]
                .as_str()
                .is_some_and(|why| why.contains("Rates")),
            "a sentence naming it"
        );
        assert_eq!(status(apply("delete", r#"{"name":"Nope"}"#)), 404);
        apply("delete", r#"{"name":"Ready"}"#).unwrap();
        let node = node(&lists, &rows, Vec::new());
        assert_eq!(
            node["lists"],
            json!([
                {"name": "Rates", "symbols": 0},
                {"name": "Watchlist", "symbols": 2},
            ]),
            "the count is symbols, not sections"
        );
        assert_eq!(lists.shelved[0].rows.len(), 3);
    }

    #[test]
    fn add_rename_and_copy_take_a_named_list_and_leave_the_active_one() {
        let (mut rows, mut lists) = (rows(&["equity:AAPL"]), Watchlists::default());
        let mut apply =
            |verb: &str, body: &str| apply(&mut rows, &mut lists, editing(verb, body.as_bytes())?);
        apply("create", r#"{"name":"Ready"}"#).unwrap();
        apply("add", r#"{"symbol":"equity:NFLX","list":"Watchlist"}"#).unwrap();
        assert_eq!(
            status(apply(
                "add",
                r#"{"symbol":"equity:AAPL","list":"Watchlist"}"#
            )),
            409
        );
        assert_eq!(
            status(apply("add", r#"{"symbol":"equity:AAPL","list":"Nope"}"#)),
            404
        );
        apply("add", r#"{"symbol":"equity:QQQ","list":"Ready"}"#).unwrap();
        assert_eq!(
            status(apply("rename", r#"{"name":"Ready","list":"Watchlist"}"#)),
            409
        );
        apply("rename", r#"{"name":"Core","list":"Watchlist"}"#).unwrap();
        assert_eq!(
            status(apply("rename", r#"{"name":"X","list":"Watchlist"}"#)),
            404
        );
        assert_eq!(
            status(apply("copy", r#"{"name":"Ready","list":"Core"}"#)),
            409
        );
        apply("copy", r#"{"name":"Core copy","list":"Core"}"#).unwrap();
        assert_eq!(name(&lists), "Ready", "the active list stays");
        assert_eq!(rows, super::tests::rows(&["equity:QQQ"]));
        assert_eq!(
            node(&lists, &rows, Vec::new())["lists"],
            json!([
                {"name": "Ready", "symbols": 1},
                {"name": "Core", "symbols": 2},
                {"name": "Core copy", "symbols": 2},
            ])
        );
        assert_eq!(
            lists.shelved[1].rows,
            super::tests::rows(&["equity:AAPL", "equity:NFLX"])
        );
    }

    #[test]
    fn a_flag_goes_when_clear_or_delete_drops_its_last_row() {
        let (mut rows, mut lists) = (rows(&["equity:AAPL"]), Watchlists::default());
        let mut apply =
            |verb: &str, body: &str| apply(&mut rows, &mut lists, editing(verb, body.as_bytes())?);
        apply("flag", r#"{"symbol":"equity:AAPL","flag":"red"}"#).unwrap();
        apply("clear", "{}").unwrap();
        apply("add", r#"{"symbol":"equity:NFLX"}"#).unwrap();
        apply("create", r#"{"name":"Ready"}"#).unwrap();
        apply("add", r#"{"symbol":"equity:NFLX"}"#).unwrap();
        apply("flag", r#"{"symbol":"equity:NFLX","flag":"green"}"#).unwrap();
        apply("clear", "{}").unwrap();
        assert_eq!(
            node(&lists, &rows, Vec::new())["flags"],
            json!({"equity:NFLX": "green"}),
            "AAPL's went with its last row; NFLX is still listed in Watchlist"
        );
        let edit = editing("delete", br#"{"name":"Watchlist"}"#).unwrap();
        super::apply(&mut rows, &mut lists, edit).unwrap();
        assert!(lists.flags.is_empty(), "NFLX's went with Watchlist");
    }

    /// Once the session closed, the change is its close's and the
    /// extended-hours change the move since, where the last traded after the
    /// close; a last from at or before it is none.
    #[test]
    fn a_row_s_ext_change_is_against_the_session_close() {
        let quote = Quote {
            last: Some(d(101.0)),
            last_at: Some(1_001),
            prev_close: Some(d(100.0)),
            session_close: Some(d(100.5)),
            extended_from: Some(1_000),
            ..Quote::default()
        };
        let row = json!(figures(&quote));
        assert_eq!(row["change"], json!("0.5"));
        assert_eq!(row["change_pct"], json!("0.5"));
        assert_eq!(row["ext_change"], json!("0.5"));
        for last_at in [Some(1_000), None] {
            let still = json!(figures(&Quote {
                last_at,
                ..quote.clone()
            }));
            assert_eq!(
                (
                    &still["change"],
                    &still["ext_change"],
                    &still["ext_change_pct"]
                ),
                (&json!("0.5"), &Value::Null, &Value::Null)
            );
        }
        let third = json!(figures(&Quote {
            last: Some(d(101.0)),
            prev_close: Some(d(303.0)),
            ..Quote::default()
        }));
        assert_eq!(
            third["change_pct"],
            json!("-66.66666666666666666666666667"),
            "a Decimal quotient, no float tail"
        );
        let row = json!(figures(&Quote {
            session_close: None,
            ..quote
        }));
        assert_eq!(
            (&row["change"], &row["ext_change_pct"]),
            (&json!("1"), &Value::Null),
            "in session there is none"
        );
    }

    /// A volume the quote states is the row's over Taji's bars', a zero
    /// included, and unnamed; unstated, the bars' is served and named.
    #[test]
    fn a_stated_volume_wins_and_tajis_is_named() {
        let bars = Quote {
            last: Some(d(101.0)),
            prev_close: Some(d(100.0)),
            volume: Some(d(900.0)),
            ..Quote::default()
        };
        let row = figures(&bars);
        assert_eq!(row.volume, Some(d(900.0)));
        assert_eq!(
            row.computed,
            ["prev_close", "change", "change_pct", "volume"]
        );
        for stated in [d(1_000.0), d(0.0)] {
            let row = figures(&Quote {
                stated_volume: Some(stated),
                ..bars.clone()
            });
            assert_eq!(row.volume, Some(stated));
            assert_eq!(row.computed, ["prev_close", "change", "change_pct"]);
        }
        assert!(figures(&Quote::default()).computed.is_empty());
    }

    fn bar(time: i64, close: f64, volume: f64) -> OHLCV {
        OHLCV {
            time,
            open: d(close),
            high: d(close),
            low: d(close),
            close: d(close),
            volume: d(volume),
            vwap: None,
            ..OHLCV::default()
        }
    }

    #[test]
    fn the_volume_is_the_latest_daily_bars_up_to_today() {
        let midnight = |d: &str| {
            NaiveDate::parse_from_str(d, "%Y-%m-%d")
                .unwrap()
                .and_hms_opt(0, 0, 0)
                .unwrap()
                .and_utc()
                .timestamp()
        };
        let body = [
            bar(midnight("2026-10-02"), 102.5, 9.0e6),
            bar(midnight("2026-10-05"), 104.0, 2.5e6),
        ];
        // 2026-10-05 15:00 New York, and 2026-10-02's.
        let (monday, friday) = (
            DateTime::from_timestamp(1_791_226_800, 0).unwrap(),
            DateTime::from_timestamp(1_790_967_600, 0).unwrap(),
        );
        assert_eq!(
            volume(&body, Some(InstrumentClass::Equity), monday),
            Some(d(2.5e6))
        );
        assert_eq!(
            volume(&body, Some(InstrumentClass::Equity), friday),
            Some(d(9.0e6))
        );
        assert_eq!(volume(&[], Some(InstrumentClass::Equity), monday), None);
    }

    #[test]
    fn crypto_closes_its_day_in_utc() {
        // 01:00 UTC is the previous evening in New York.
        let now = DateTime::from_timestamp(1_791_334_800, 0).unwrap();
        assert_eq!(today(Some(InstrumentClass::Crypto), now), now.date_naive());
        assert_eq!(
            today(Some(InstrumentClass::Equity), now),
            now.date_naive().pred_opt().unwrap()
        );
    }

    /// Daily bars by date and close, any other read unserved.
    struct Dailies(Vec<(&'static str, f64)>);

    #[async_trait::async_trait]
    impl HistoryPlane for Dailies {
        async fn fetch(
            &self,
            ask: &taji_brokerage::Get,
            _: &taji_brokerage::Policy,
            _: &taji_trading::hub::store::Paid,
        ) -> Result<taji_brokerage::Answer, taji_brokerage::ReadError> {
            if ask.product != taji_brokerage::DataProduct::Bars
                || ask.timeframe != Some(taji_types::Timeframe::Daily)
            {
                return Err(taji_brokerage::ReadError::NotServed {
                    tried: Vec::new(),
                    product: ask.product,
                    class: None,
                    skipped: Vec::new(),
                    reason: "daily bars alone".into(),
                });
            }
            let bars: Vec<OHLCV> = (self.0.iter())
                .map(|(date, close)| {
                    let day = NaiveDate::parse_from_str(date, "%Y-%m-%d").unwrap();
                    bar(
                        day.and_hms_opt(0, 0, 0).unwrap().and_utc().timestamp(),
                        *close,
                        1.0,
                    )
                })
                .filter(|bar| ask.from.is_none_or(|from| bar.time >= from) && bar.time < ask.to)
                .collect();
            Ok(taji_trading::hub::bars_answer(ask, None, &bars))
        }

        async fn get(
            &self,
            ask: &taji_brokerage::Get,
            policy: &taji_brokerage::Policy,
            _: i64,
        ) -> Result<Result<taji_brokerage::Answer, taji_brokerage::Miss>, taji_brokerage::ReadError>
        {
            let paid = taji_trading::hub::store::Paid::default();
            Ok(Ok(self.fetch(ask, policy, &paid).await?))
        }
    }

    /// `item`'s row at `now` with `last`, its closes off `plane`.
    fn row_at(plane: &Dailies, item: &str, now: &str, last: f64) -> Value {
        let now: DateTime<Utc> = now.parse().unwrap();
        let daily = DailyReader::default()
            .read(&crate::it(item), None, plane, now)
            .expect("a day");
        json!(figures(&Quote {
            last: Some(d(last)),
            last_at: Some(now.timestamp()),
            prev_close: daily.prev_close,
            session_close: daily.session_close,
            extended_from: daily.extended_from,
            ..Quote::default()
        }))
    }

    /// ES (2026-10-19 a Monday): its change is against the quote day's
    /// previous close, Friday's until the 18:00 ET Globex open, Monday's from
    /// it; a future has no extended-hours change.
    #[test]
    fn a_futures_change_is_off_its_quote_days_prev_close_rolling_at_18_00() {
        let plane = Dailies(vec![("2026-10-16", 6700.0), ("2026-10-19", 6750.0)]);
        let halt = row_at(&plane, "future:ESZ26", "2026-10-19T21:30:00Z", 6760.0);
        assert_eq!(
            (&halt["prev_close"], &halt["change"]),
            (&json!("6700"), &json!("60"))
        );
        let evening = row_at(&plane, "future:ESZ26", "2026-10-19T22:30:00Z", 6760.0);
        assert_eq!(
            (&evening["prev_close"], &evening["change"]),
            (&json!("6750"), &json!("10"))
        );
        assert_eq!(evening["ext_change"], Value::Null);
    }

    /// SPX after Monday's 16:10 close: the change is the session's, and an
    /// index has no extended-hours change, having one session.
    #[test]
    fn an_index_has_no_extended_hours_change() {
        let plane = Dailies(vec![("2026-10-16", 6600.0), ("2026-10-19", 6650.0)]);
        let evening = row_at(&plane, "index:SPX", "2026-10-19T21:30:00Z", 6651.0);
        assert_eq!(
            (
                &evening["change"],
                &evening["ext_change"],
                &evening["ext_change_pct"]
            ),
            (&json!("50"), &Value::Null, &Value::Null)
        );
    }

    /// AAPL after midnight before Tuesday's open: the change is Monday's
    /// session's (its close against Friday's), the extended-hours change the
    /// move since Monday's close; from the open, against Monday's close.
    #[test]
    fn an_equitys_change_before_the_open_is_its_last_sessions() {
        let plane = Dailies(vec![("2026-10-16", 99.0), ("2026-10-19", 102.0)]);
        let night = row_at(&plane, "equity:AAPL", "2026-10-20T06:00:00Z", 103.0);
        assert_eq!(
            (&night["prev_close"], &night["change"], &night["ext_change"]),
            (&json!("99"), &json!("3"), &json!("1"))
        );
        let open = row_at(&plane, "equity:AAPL", "2026-10-20T14:00:00Z", 103.0);
        assert_eq!(
            (&open["prev_close"], &open["change"], &open["ext_change"]),
            (&json!("102"), &json!("1"), &Value::Null)
        );
    }

    /// A plane serving daily closes and a bar a minute, each read logged by
    /// its timeframe.
    struct Vendor(std::sync::Mutex<Vec<taji_types::Timeframe>>, Dailies);

    impl Vendor {
        fn new() -> Self {
            Self(
                std::sync::Mutex::default(),
                Dailies(vec![("2026-10-16", 99.0), ("2026-10-19", 102.0)]),
            )
        }

        fn reads(&self, timeframe: taji_types::Timeframe) -> usize {
            let log = self.0.lock().expect("the log");
            log.iter().filter(|tf| **tf == timeframe).count()
        }
    }

    #[async_trait::async_trait]
    impl HistoryPlane for Vendor {
        async fn fetch(
            &self,
            ask: &taji_brokerage::Get,
            policy: &taji_brokerage::Policy,
            paid: &taji_trading::hub::store::Paid,
        ) -> Result<taji_brokerage::Answer, taji_brokerage::ReadError> {
            let timeframe = ask.timeframe.expect("a bars read");
            self.0.lock().expect("the log").push(timeframe);
            if timeframe != taji_types::Timeframe::OneMinute {
                return self.1.fetch(ask, policy, paid).await;
            }
            let from = ask.from.unwrap_or(ask.to - 3_600).max(ask.to - 24_000);
            let minutes: Vec<OHLCV> = (from.div_euclid(60)..ask.to.div_euclid(60))
                .map(|m| bar(m * 60, 100.0, 1.0))
                .collect();
            Ok(taji_trading::hub::bars_answer(ask, None, &minutes))
        }
    }

    const ROWS: [&str; 3] = ["equity:AAPL", "equity:MSFT", "equity:NVDA"];

    /// Every row of [`ROWS`] read at `at` (UTC) and `polls - 1` polls `every`
    /// seconds on.
    fn polled(reader: &mut DailyReader, plane: &Vendor, at: &str, (every, polls): (i64, i64)) {
        let start: DateTime<Utc> = at.parse().unwrap();
        for poll in 0..polls {
            let now = start + chrono::Duration::seconds(poll * every);
            for row in ROWS {
                let daily = reader.read(&crate::it(row), Some("alpaca".into()), plane, now);
                assert!(daily.is_some_and(|daily| daily.prev_close.is_some()));
            }
        }
    }

    /// A pair's day is read like any row's: Tuesday 2026-10-20's previous close
    /// is Monday's.
    #[test]
    fn a_forex_row_has_its_previous_close() {
        let (plane, mut reader) = (Vendor::new(), DailyReader::default());
        let now = "2026-10-20T15:00:00Z".parse().unwrap();
        let daily = reader.read(&crate::it("forex:EUR/USD"), None, &plane, now);
        assert_eq!(daily.and_then(|daily| daily.prev_close), Some(d(102.0)));
    }

    /// Tuesday 2026-10-20 11:00 EDT, the regular session open: each row's day
    /// is one daily read and its volume, no daily bar of the day served, one more
    /// and one minutes read a minute, however often the host polls.
    #[test]
    fn an_open_sessions_rows_read_their_day_once_and_their_volume_a_minute() {
        let (plane, mut reader) = (Vendor::new(), DailyReader::default());
        // Seven polls 20 s apart: at 0, 60 and 120 s the volume is due.
        polled(&mut reader, &plane, "2026-10-20T15:00:00Z", (20, 7));
        assert_eq!(plane.reads(taji_types::Timeframe::Daily), 3 + 3 * 3);
        assert_eq!(plane.reads(taji_types::Timeframe::OneMinute), 3 * 3);
    }

    /// [`Vendor`], the running day's daily bar refused and each ask of it counted.
    struct Refusing(std::sync::atomic::AtomicUsize, Vendor);

    #[async_trait::async_trait]
    impl HistoryPlane for Refusing {
        async fn fetch(
            &self,
            ask: &taji_brokerage::Get,
            policy: &taji_brokerage::Policy,
            paid: &taji_trading::hub::store::Paid,
        ) -> Result<taji_brokerage::Answer, taji_brokerage::ReadError> {
            if ask.timeframe == Some(taji_types::Timeframe::Daily) && ask.at.is_none() {
                self.0.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                return Err(taji_brokerage::ReadError::Vendor {
                    provider: taji_alpaca::provider(),
                    reason: "HTTP 500".into(),
                    tried: Vec::new(),
                });
            }
            self.1.fetch(ask, policy, paid).await
        }
    }

    /// Ten polls a minute apart on a daily bar the vendor fails to serve, the
    /// session open or closed: it is asked at 0, 1, 3 and 7 minutes, and the
    /// volume is the minutes'.
    #[test]
    fn a_failed_daily_read_is_not_asked_again_on_every_poll() {
        for at in ["2026-10-20T15:00:00Z", "2026-10-20T21:00:00Z"] {
            let (plane, mut reader) = (
                Refusing(Default::default(), Vendor::new()),
                DailyReader::default(),
            );
            let start: DateTime<Utc> = at.parse().unwrap();
            for poll in 0..10 {
                let now = start + chrono::Duration::minutes(poll);
                let daily = reader.read(&crate::it("equity:AAPL"), None, &plane, now);
                let volume = daily.and_then(|daily| daily.volume);
                assert!(
                    volume.is_some_and(|v| v >= d(90.0)),
                    "{at} {poll}: {volume:?}"
                );
            }
            let asked = plane.0.load(std::sync::atomic::Ordering::Relaxed);
            assert_eq!(asked, 4, "{at}");
        }
    }

    /// The same Tuesday from 17:00 EDT, the session closed: a row's close and
    /// volume are read at the first poll and not again.
    #[test]
    fn a_closed_sessions_rows_stop_reading() {
        let (plane, mut reader) = (Vendor::new(), DailyReader::default());
        polled(&mut reader, &plane, "2026-10-20T21:00:00Z", (60, 1));
        let first = (
            plane.reads(taji_types::Timeframe::Daily),
            plane.reads(taji_types::Timeframe::OneMinute),
        );
        assert_eq!(first.0, 3 + 3);
        polled(&mut reader, &plane, "2026-10-20T21:01:00Z", (60, 10));
        let then = (
            plane.reads(taji_types::Timeframe::Daily),
            plane.reads(taji_types::Timeframe::OneMinute),
        );
        assert_eq!(then, first, "ten minutes shut read nothing");
    }
}
