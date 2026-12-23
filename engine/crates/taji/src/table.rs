//! Tables: one row per symbol of a universe, each column one figure as it
//! stood at one instant, and a `where` keeping the rows it passes (a scan).
//! [`compute`] reads one symbol at a time on the study's thread and lane,
//! every read carrying `at` (C4) and every row knowable after it dropped; a
//! cell that cannot be sourced is null and its symbol a gap naming the
//! providers tried. [`ranked`] scores the rows by the weighted mean of their
//! columns' percentiles. A table is stored at `<desk>/tables/<id>.json`, by
//! [`crate::study::runs::Runs`] alone, as a study is, so a kept table
//! recomputes and a rank study replays its spec as of past instants.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::Path;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use taji_brokerage::read::Tried;
use taji_brokerage::reference::{FundamentalKind, Line, Period, Stat, TAJI};
use taji_brokerage::{DataProduct, Get, InstrumentClass, ProviderId, Subject};
use taji_chart_objects::DeskId;
use taji_indicators::stream::Bar;
use taji_indicators_host::{Found, IndicatorHost};
use taji_pane_layout::{ProductColumn, Trigger};
use taji_plugin::Need;
use taji_script::Lane;
use taji_trading::hub::details::sources_of;
use taji_trading::hub::{HistoryPlane, MAX_LIMIT, newest_end, tail_start};
use taji_types::{Row, Timeframe};

use crate::badge::{self, Signal, Sourced};
use crate::data::SubscriptionKey;
use crate::desks_dir::TABLES;
use crate::plugin::readiness::World;
use crate::study::card::{self, Gap};
use crate::study::events::{self, Cell, Compare, Served};
use crate::study::runs::Due;
use crate::study::stat::{self, Assumed, AssumedValue, Finding};
use crate::study::{self, run};
use crate::watches::Unread;

/// How far back bars are read for `last`, a plot and a trigger: this many bar
/// lengths of wall clock before the table's instant, one page of the hub's.
const BACK_BARS: i64 = 1_000;

/// A table's reads: a product's rows, and a symbol's bars as [`classified`]
/// makes them of its rows.
pub trait Reads {
    /// `g`'s rows.
    ///
    /// # Errors
    /// The read refused.
    fn rows(&self, g: &Get) -> Result<Vec<Served>, Unread>;

    /// `g`'s bars on `key`, a part per part served.
    ///
    /// # Errors
    /// As [`Reads::rows`]'.
    fn bars(&self, g: &Get, key: &SubscriptionKey) -> Result<Vec<Classified>, Unread> {
        Ok((self.rows(g)?.iter())
            .map(|part| classified(part, key))
            .collect())
    }
}

impl<F: Fn(&Get) -> Result<Vec<Served>, Unread> + ?Sized> Reads for F {
    fn rows(&self, g: &Get) -> Result<Vec<Served>, Unread> {
        self(g)
    }
}

/// One part of a bars read: who served it, its bars classified on their
/// series, a row each, and when each closes.
pub struct Classified {
    pub provider: Option<ProviderId>,
    pub bars: Vec<Bar>,
    pub ends: Vec<i64>,
}

/// `part`'s bars on `key`, classified.
#[must_use]
pub fn classified(part: &Served, key: &SubscriptionKey) -> Classified {
    let ohlcv = taji_brokerage::read::ohlcv(&part.batch);
    let (bars, ends) = crate::indicators::classified_on(key, &ohlcv);
    Classified {
        provider: part.provider,
        bars,
        ends,
    }
}

/// How far back a statistic's latest row is looked for: a month.
const STATISTIC_BACK_S: i64 = 31 * 86_400;

/// The one provider whose `fundamentals` rows are point-in-time, each a
/// filing's, knowable when filed: a stated limit, not a mechanism
/// (technical.md §4, owner 2026-12-06).
const POINT_IN_TIME: &str = "edgar";

/// A `table` step's body.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[schemars(rename = "TableSpec")]
#[serde(deny_unknown_fields)]
pub struct Spec {
    /// The name a later `rank` takes it by.
    #[serde(default, rename = "as")]
    pub name: Option<String>,
    pub universe: Universe,
    /// In order, each named by its `as`, else by its own word.
    pub columns: Vec<Column>,
    /// The rows kept; every row when unset.
    #[serde(default, rename = "where")]
    pub filter: Option<Where>,
    /// The bars' interval word; `D` when unset.
    #[serde(default)]
    pub timeframe: Option<String>,
}

/// The symbols a table has a row for.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[schemars(rename = "TableUniverse")]
#[serde(untagged, deny_unknown_fields)]
pub enum Universe {
    /// These items, `kind:key`, in this order.
    List {
        #[schemars(with = "Vec<String>")]
        list: Vec<Subject>,
    },
    /// A hotlist's equities as ranked at the table's instant (`screener?list=`).
    Hotlist { hotlist: String },
    /// An index's or a fund's members, today's alone: `assumed` says so.
    Constituents {
        #[schemars(with = "String")]
        constituents: Subject,
    },
    /// The desk's watchlist of this name; the active one when null.
    Watchlist { watchlist: Option<String> },
    /// A `read` step's rows: each row's `item`.
    Rows(Vec<Map<String, Value>>),
}

/// One column.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[schemars(rename = "TableColumnSpec")]
#[serde(untagged)]
pub enum Column {
    Last(LastWord),
    Statistic(StatisticColumn),
    Line(LineColumn),
    Plot(PlotColumn),
    Fold(FoldColumn),
    Study(StudyColumn),
}

/// `"last"`: the close of the last bar closed by the table's instant.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum LastWord {
    Last,
}

/// The latest `statistics` row of one stat knowable by the table's instant:
/// its `price`, else its `quantity`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct StatisticColumn {
    /// The stat's word: `iv_rank`, `hv`.
    pub statistic: String,
    /// `implied_move`: the report each row's move is priced across.
    #[serde(default)]
    pub after: Option<After>,
    /// Its column's name; its own word when unset.
    #[serde(default, rename = "as")]
    pub name: Option<String>,
}

/// The day a row's `implied_move` is priced after: the straddle on the first
/// expiry past it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(rename = "TableAfter")]
#[serde(rename_all = "snake_case")]
pub enum After {
    /// The row's coming report, `details`' `next_earnings` knowable by the
    /// table's instant, on or after its New York day.
    NextEarnings,
}

/// The latest `fundamentals` row of one line knowable by the table's
/// instant, of any period; a P/E or P/B with none, the one `details` states.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LineColumn {
    /// The line's word: `return_on_equity`, `pe`.
    pub line: String,
    /// Its column's name; its own word when unset.
    #[serde(default, rename = "as")]
    pub name: Option<String>,
}

/// An indicator's output at the last bar closed by the table's instant, as
/// a chart binding computes it over the same bars.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PlotColumn {
    /// The indicator: `sma`, `relative_volume@1`, a custom's `name@N`.
    pub plot: String,
    /// Its parameters; its defaults where unset.
    #[serde(default)]
    pub params: Map<String, Value>,
    /// The output read; its first when unset.
    #[serde(default)]
    pub output: Option<String>,
    /// Its column's name; its own word when unset.
    #[serde(default, rename = "as")]
    pub name: Option<String>,
}

/// One figure over a product's last `last` rows knowable by the table's
/// instant: those of `line` alone where it is set, then those `where` passes.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct FoldColumn {
    /// How the rows that pass are folded into one figure.
    pub fold: Fold,
    /// The product whose rows are folded: `earnings`, `fundamentals`.
    pub product: String,
    /// The numeric column folded; `count` reads none.
    #[serde(default)]
    pub column: Option<String>,
    /// `fundamentals`, which needs it: its rows of this line alone, before
    /// `last` is taken.
    #[serde(default)]
    pub line: Option<String>,
    /// `fundamentals`: its rows of this period alone (`annual`, `quarterly`,
    /// `ttm`), before `last` is taken; a line is filed for several.
    #[serde(default)]
    pub period: Option<String>,
    /// Each column's test on the last rows; a null cell holds none.
    #[serde(default, rename = "where", skip_serializing_if = "BTreeMap::is_empty")]
    pub filter: BTreeMap<String, Compare>,
    /// How many of the latest rows are folded.
    pub last: usize,
    /// Its column's name; its own word when unset.
    #[serde(default, rename = "as")]
    pub name: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(rename = "TableFold")]
#[serde(rename_all = "snake_case")]
pub enum Fold {
    /// The rows that pass.
    Count,
    /// The latest of them.
    Last,
    Mean,
    Min,
    Max,
    Sum,
}

/// A summary field of a study of each symbol alone, as of the table's
/// instant: the study's first horizon.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct StudyColumn {
    /// A study's spec whose events name no symbols and which sets no
    /// `to_utc`: the row's symbol and the table's instant are taken.
    pub study: Value,
    pub field: Field,
    /// Its column's name; its own word when unset.
    #[serde(default, rename = "as")]
    pub name: Option<String>,
}

/// What a `{study, field}` column may read off its study's card. Every field
/// but the counts is null under the floor of 30 cases.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(rename = "StudyField")]
#[serde(rename_all = "snake_case")]
pub enum Field {
    /// Events with an outcome.
    Events,
    /// Separate periods.
    N,
    /// Periods that hit.
    Hits,
    /// Hits over n.
    Rate,
    /// The base rate on the same denominator.
    Base,
    /// The periods' mean return.
    Mean,
    /// Their median return.
    Median,
    /// The median of their returns' sizes.
    MedianAbs,
}

/// The rows a table keeps.
#[derive(Debug, Clone, PartialEq, Serialize, JsonSchema)]
#[schemars(rename = "TableWhere")]
#[serde(untagged, deny_unknown_fields)]
pub enum Where {
    /// Those where `trigger` holds at the last bar closed by the table's
    /// instant, replayed on the row's symbol as a study replays it.
    Trigger { trigger: Box<Trigger> },
    /// Those where each column's test holds; a null cell holds none. No
    /// `like_latest` or `eq_latest`: they compare a symbol's rows over time.
    Columns(BTreeMap<String, Compare>),
}

/// A `trigger` alone, else the columns' tests.
impl<'de> Deserialize<'de> for Where {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Row::read(deserializer, |mut row| {
            if !row.has("trigger") {
                return row.rest().map(Self::Columns);
            }
            let trigger = row.take("trigger")?;
            row.end(&["trigger"])?;
            Ok(Self::Trigger { trigger })
        })
    }
}

/// A `rank` step's body.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[schemars(rename = "RankSpec")]
#[serde(deny_unknown_fields)]
pub struct Rank {
    /// The score column's name; `score` when unset.
    #[serde(default, rename = "as")]
    pub name: Option<String>,
    /// The table step ranked, by its `as`.
    pub of: String,
    /// Each column's weight; a negative one ranks low values as good. Each
    /// percentile is among the rows the table kept, those its `where` passed.
    pub weights: BTreeMap<String, f64>,
}

/// A computed table, as stored and read.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Table {
    /// Its id, which its read takes.
    pub id: String,
    /// As posted; every default is in `assumed`.
    pub spec: Spec,
    /// The rank its last column scores; `null` unranked.
    pub rank: Option<Rank>,
    /// The kernel's words for it.
    pub title: String,
    /// The instant every read is as of, UTC seconds.
    pub computed_utc: i64,
    /// One per cell of each row, in order.
    pub columns: Vec<TableColumn>,
    /// Those `where` kept, in the universe's order; ranked, by score, nulls last.
    pub rows: Vec<TableRow>,
    /// How many symbols had every figure `where` tests and did not pass it:
    /// read and left out, not missing.
    #[serde(default)]
    pub filtered: usize,
    /// Each symbol a cell or the universe could not be sourced for, and why.
    pub gaps: Vec<Gap>,
    /// Every parameter Taji defaulted.
    pub assumed: Vec<Assumed>,
    /// When it runs again while kept, as its last `layout/keep` said.
    #[serde(default)]
    pub due: Due,
    /// How far its run has read, `rows` and `gaps` those of the symbols read
    /// so far; `null` once stored.
    #[serde(default)]
    pub reading: Option<Reading>,
}

/// How far a running table has read.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Reading {
    /// Symbols read so far.
    pub done: usize,
    /// Symbols in its universe.
    pub of: usize,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct TableColumn {
    /// Its `as`, else its own word.
    pub name: String,
    /// Its heading.
    pub label: String,
    /// `price`, `fraction`, `count`, or a `fundamentals` line's unit; `null`
    /// where none is known.
    pub unit: Option<String>,
    /// How each cell is computed, and what is not point-in-time.
    pub how: String,
    /// A plot column over a Desk custom: the custom's `name@N`; a fold over a
    /// written plugin's product: the version seated when it computed,
    /// `<id>@N`, and the hosts it reached. Its badge filled at read, a fold's
    /// that of the product column it folds; `null` for any other column.
    #[serde(default)]
    pub origin: Option<Sourced>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct TableRow {
    /// The item, `kind:key`.
    pub symbol: String,
    /// One per column, in order; `null` where it could not be sourced.
    pub cells: Vec<Option<TableCell>>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct TableCell {
    /// The figure.
    pub value: f64,
    /// Who served the figure; `null` for one the kernel computed from several.
    pub provider: Option<String>,
    /// When it was knowable, UTC seconds.
    pub at_utc: i64,
}

/// What a table reads with and stores under.
pub struct Context<'a> {
    pub desk: DeskId,
    /// The desk's directory.
    pub dir: &'a Path,
    pub host: &'a IndicatorHost,
    /// The study's own script lane (`Lane::start()`), never the shared one.
    pub lane: &'a Lane,
    pub hub: &'a dyn HistoryPlane,
    /// The desk's watchlists by name, the active first.
    pub lists: &'a [(String, Vec<Subject>)],
    /// What a gap's `would` is judged against.
    pub world: &'a World,
    pub now: i64,
    /// Told the table so far once the universe is read and after each
    /// symbol; `false` leaves the rest unread, each a gap.
    pub progress: &'a Progress<'a>,
}

/// Told a table as far as it is read.
pub type Progress<'a> = dyn Fn(&Table, Reading) -> bool + 'a;

impl Table {
    pub(crate) fn store(&self, dir: &Path) -> Result<(), String> {
        let body = serde_json::to_vec_pretty(self).map_err(|e| e.to_string())?;
        let path = dir.join(TABLES).join(format!("{}.json", self.id));
        taji_persist::write_atomic(&path, &body).map_err(|e| format!("{}: {e}", path.display()))
    }

    /// Column `name`'s origin where a Desk custom computed it: a plot over one.
    #[must_use]
    pub fn custom(&self, name: &str) -> Option<&Sourced> {
        match self.origin(name)? {
            (Column::Plot(_), origin) => Some(origin),
            _ => None,
        }
    }

    /// Column `name`'s origin where a written plugin's version computed it: a
    /// fold over its product.
    #[must_use]
    pub fn written(&self, name: &str) -> Option<&Sourced> {
        match self.origin(name)? {
            (Column::Fold(_), origin) => Some(origin),
            _ => None,
        }
    }

    /// What an answer serving column `name` marks for the agent's next order:
    /// a Desk custom's `name@N` on `desk`, a written plugin's `<id>@N` and the
    /// hosts it reached as it computed; `None` for any other column.
    #[must_use]
    pub fn served(&self, name: &str, desk: DeskId) -> Option<crate::wire::Served> {
        Some(match self.origin(name)? {
            (Column::Plot(_), origin) => crate::wire::Served::Desk(desk, origin.name.clone()),
            (Column::Fold(_), origin) => crate::wire::Served::Written {
                name: origin.name.clone(),
                reach: origin.reach.clone(),
            },
            _ => return None,
        })
    }

    /// What column `name`'s written origin wears the badge of, on the table
    /// row and on an alert's note alike: the product column its fold folds;
    /// `None` for a count, which folds none, and for any other column.
    #[must_use]
    pub fn folds(&self, name: &str) -> Option<Signal> {
        match self.origin(name)? {
            (Column::Fold(c), _) => folded(c),
            _ => None,
        }
    }

    fn origin(&self, name: &str) -> Option<(&Column, &Sourced)> {
        let (spec, column) = (self.spec.columns.iter().zip(&self.columns))
            .find(|(_, column)| column.name == name)?;
        Some((spec, column.origin.as_ref()?))
    }
}

/// `spec` checked: its timeframe, each column's name and how it reads, and
/// what was defaulted.
struct Checked {
    timeframe: Timeframe,
    /// Its word.
    interval: String,
    columns: Vec<TableColumn>,
    assumed: Vec<Assumed>,
}

fn check(spec: &Spec, at: i64) -> Result<Checked, String> {
    let mut assumed = Vec::new();
    let word = spec.timeframe.as_deref().unwrap_or_else(|| {
        assumed.push(Assumed {
            param: "timeframe".into(),
            value: AssumedValue::Word("D".into()),
        });
        "D"
    });
    let timeframe = Timeframe::from_word(word)
        .ok_or_else(|| format!("timeframe {word}: {}", taji_types::INTERVAL_WORDS))?;
    let bar = format!("{word} bar closed by computed_utc");
    let mut columns: Vec<TableColumn> = Vec::new();
    for column in &spec.columns {
        let (name, unit, how) = match column {
            Column::Last(_) => (
                "last".to_owned(),
                Some("price".to_owned()),
                format!("The close of the last {bar}."),
            ),
            Column::Statistic(c) => {
                let stat = Stat::of_word(&c.statistic)
                    .ok_or_else(|| format!("no statistic {}", c.statistic))?;
                let after = match c.after {
                    None => String::new(),
                    Some(_) if stat != Stat::ImpliedMove => {
                        return Err(format!(
                            "{}: after prices implied_move alone",
                            c.statistic
                        ));
                    }
                    Some(After::NextEarnings) => " on the first expiry after the row's next_earnings in details knowable by computed_utc".to_owned(),
                };
                (
                    c.name.clone().unwrap_or_else(|| c.statistic.clone()),
                    None,
                    format!(
                        "statistics' {}{after}: its latest row knowable by computed_utc, its price else its quantity.",
                        c.statistic
                    ),
                )
            }
            Column::Line(c) => {
                let line = Line::of_word(&c.line).ok_or_else(|| format!("no line {}", c.line))?;
                (
                    c.name.clone().unwrap_or_else(|| c.line.clone()),
                    Some(line.unit().word().to_owned()),
                    format!(
                        "fundamentals' {}: its latest row knowable by computed_utc, of any period{}.",
                        c.line,
                        if in_details(line) {
                            "; with none, details' own"
                        } else {
                            ""
                        }
                    ),
                )
            }
            Column::Plot(c) => (
                c.name.clone().unwrap_or_else(|| {
                    let base = c.plot.split('@').next().unwrap_or(&c.plot);
                    c.output.clone().unwrap_or_else(|| base.to_owned())
                }),
                None,
                format!(
                    "{}'s {} at the last {bar}, as a chart binding computes it.",
                    c.plot,
                    c.output.as_deref().unwrap_or("first output")
                ),
            ),
            Column::Fold(c) => fold_column(c)?,
            Column::Study(c) => {
                let spec = study_spec(&c.study, None, at)?;
                let plan = run::plan(&spec, at)?;
                let name = c.name.clone().unwrap_or_else(|| word_of(&c.field));
                assumed.extend(plan.assumed.iter().map(|a| Assumed {
                    param: format!("{name}.{}", a.param),
                    value: a.value.clone(),
                }));
                let unit = match c.field {
                    Field::Events | Field::N | Field::Hits => "count",
                    _ => "fraction",
                };
                (
                    name,
                    Some(unit.to_owned()),
                    format!(
                        "The {} of a study of each symbol alone over its bars to computed_utc, at its first horizon; null under the floor of {}.",
                        word_of(&c.field),
                        stat::FLOOR
                    ),
                )
            }
        };
        if columns.iter().any(|c| c.name == name) {
            return Err(format!("two columns are named {name}: name one with as"));
        }
        columns.push(TableColumn {
            label: label(&name),
            name,
            unit,
            how,
            origin: None,
        });
    }
    match &spec.filter {
        Some(Where::Trigger { trigger }) => match &**trigger {
            Trigger::Level { and, .. } => crate::watches::beside(and)?,
            Trigger::Instant { .. } => {
                return Err(
                    "a table's where judges a level trigger at the last closed bar, not an instant"
                        .into(),
                );
            }
        },
        Some(Where::Columns(tests)) => {
            for (column, test) in tests {
                if !columns.iter().any(|c| c.name == *column) {
                    return Err(format!("where {column}: no column of that name"));
                }
                if test.like_latest.is_some() {
                    return Err(format!(
                        "where {column}: like_latest compares a symbol's rows over time, not a table's symbols"
                    ));
                }
                // A table's `where` judges one row at a time, its own latest.
                if test.eq_latest {
                    return Err(format!(
                        "where {column}: eq_latest compares a symbol's rows over time, not a table's symbols"
                    ));
                }
            }
        }
        _ => {}
    }
    Ok(Checked {
        timeframe,
        interval: word.to_owned(),
        columns,
        assumed,
    })
}

fn fold_column(c: &FoldColumn) -> Result<(String, Option<String>, String), String> {
    product(&c.product)?;
    if c.last == 0 {
        return Err(format!("fold over {}: last is one row or more", c.product));
    }
    match &c.line {
        Some(line) => drop(Line::of_word(line).ok_or_else(|| format!("no line {line}"))?),
        None if c.product == DataProduct::Fundamentals.wire() => {
            return Err("a fold over fundamentals names the line it reads".into());
        }
        None => {}
    }
    if let Some(period) = &c.period {
        Period::of_word(period)
            .ok_or_else(|| format!("no period {period}: {}", Period::WORDS.join(", ")))?;
    }
    let fold = word_of(&c.fold);
    let (column, unit) = match (c.fold, &c.column) {
        (Fold::Count, _) => (None, Some("count".to_owned())),
        (_, Some(column)) => (Some(column.as_str()), None),
        (_, None) => return Err(format!("fold {fold} names the column it folds")),
    };
    let mut rows = match &c.line {
        Some(line) => format!("{} rows of {line}", c.product),
        None => format!("{} rows", c.product),
    };
    if let Some(period) = &c.period {
        rows = format!("{period} {rows}");
    }
    let passing = if c.filter.is_empty() {
        String::new()
    } else {
        let tested: Vec<&str> = c.filter.keys().map(String::as_str).collect();
        format!(" passing where on {}", tested.join(", "))
    };
    let how = match column {
        None => format!(
            "How many of the last {} {rows} knowable by computed_utc{passing}.",
            c.last
        ),
        Some(column) => format!(
            "The {fold} of {column} over the last {} {rows} knowable by computed_utc{passing}.",
            c.last
        ),
    };
    let name = c.name.clone().unwrap_or_else(|| match column {
        None => format!("{fold}_{}", c.product),
        Some(column) => format!("{fold}_{column}"),
    });
    Ok((name, unit, how))
}

/// The words of a `fundamentals` read of `kind`.
fn kind_words(kind: FundamentalKind) -> BTreeMap<String, String> {
    BTreeMap::from([("kind".to_owned(), kind.word().to_owned())])
}

/// A serde word's text: `median_abs`.
fn word_of<T: Serialize>(word: &T) -> String {
    serde_json::to_value(word)
        .ok()
        .and_then(|v| v.as_str().map(str::to_owned))
        .unwrap_or_default()
}

/// `rel_volume` as a heading: `Rel volume`.
pub(crate) fn label(name: &str) -> String {
    let spaced = name.replace('_', " ");
    let mut chars = spaced.chars();
    chars.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(chars).collect()
    })
}

/// The product `word` names.
fn product(word: &str) -> Result<DataProduct, String> {
    DataProduct::of_wire(word).ok_or_else(|| format!("no product {word}"))
}

/// `study` with `symbol` as its events' symbols (none to check it) and `at`
/// as its end.
fn study_spec(study: &Value, symbol: Option<&Subject>, at: i64) -> Result<study::Spec, String> {
    let mut body = study.clone();
    let Some(members) = body.as_object_mut() else {
        return Err("a study column's study is a study's spec".into());
    };
    if members.contains_key("to_utc") {
        return Err("C4: a study column is as of the table's instant: it sets no to_utc".into());
    }
    members.insert("to_utc".into(), at.into());
    let events = (members.get_mut("events").and_then(Value::as_object_mut))
        .ok_or("a study column's study names its events")?;
    if events.contains_key("list") {
        return Err(
            "a study column studies each row's symbol: listed events name their own".into(),
        );
    }
    if events.contains_key("symbols") {
        return Err("a study column studies each row's symbol: its events name none".into());
    }
    let symbols: Vec<String> = symbol.iter().map(ToString::to_string).collect();
    events.insert("symbols".into(), Value::from(symbols));
    serde_json::from_value(body).map_err(|e| format!("a study column's study: {e}"))
}

/// Computes `spec` as of `at`, one symbol at a time; [`Runs`](crate::study::runs::Runs)
/// stores it.
///
/// # Errors
/// A spec that cannot run, in words, or a watchlist the desk lacks.
pub fn compute(spec: Spec, at: i64, cx: &Context) -> Result<Table, String> {
    computed(taji_types::ids::mint("table").to_string(), spec, at, cx)
}

/// [`compute`] under `id`.
fn computed(id: String, spec: Spec, at: i64, cx: &Context) -> Result<Table, String> {
    let served = events::hub_served(cx.hub, cx.now);
    let bars = run::hub_bars(cx.hub, cx.now);
    // A study column's study, and a trigger's operands, read as of `at`.
    let study = run::Context {
        desk: cx.desk,
        dir: cx.dir,
        host: cx.host,
        lane: cx.lane,
        bars: &bars,
        hold: &run::alone,
        progress: &|_: &str, _: usize, _: usize| true,
        rows: &served,
        assumed: &[],
        world: cx.world,
        store: None,
        implied: None,
        now: at,
    };
    let (table, _) = table(id, spec, at, &served, cx.lists, &study, cx.progress)?;
    Ok(table)
}

/// [`compute`]'s table `id`, stored nowhere: read through `served`, the
/// desk's watchlists `lists`, its study columns and trigger under `study`,
/// its progress told `progress` as [`Context::progress`] is; beside it, each
/// provider of its fundamentals rows that are not point-in-time, once.
///
/// # Errors
/// As [`compute`]'s, but the store's.
pub fn table(
    id: String,
    spec: Spec,
    at: i64,
    served: &dyn Reads,
    lists: &[(String, Vec<Subject>)],
    study: &run::Context,
    progress: &Progress,
) -> Result<(Table, Vec<String>), String> {
    let Checked {
        timeframe,
        interval,
        mut columns,
        mut assumed,
    } = check(&spec, at)?;
    for (column, checked) in spec.columns.iter().zip(&mut columns) {
        checked.origin = match column {
            Column::Plot(c) => match study.host.resolve(Some(study.desk), &c.plot) {
                Ok(Found::Script(Some(_), version)) => Some(Sourced::yours(version.definition())),
                _ => None,
            },
            Column::Fold(c) => (study.world.written.iter())
                .find(|w| w.product == c.product)
                .map(|w| Sourced::written(w.name.clone(), w.reach.clone())),
            _ => None,
        };
    }
    let (symbols, gaps) = universe(&spec.universe, at, served, lists, study.world, &mut assumed)?;
    let mut table = Table {
        id,
        title: title(&spec.universe, &columns),
        spec,
        rank: None,
        computed_utc: at,
        columns,
        rows: Vec::new(),
        filtered: 0,
        gaps,
        assumed,
        due: Due::Close,
        reading: None,
    };
    let of = symbols.len();
    let mut going = progress(&table, Reading { done: 0, of });
    let mut not_pit: Vec<Vec<String>> = vec![Vec::new(); table.columns.len()];
    for (done, symbol) in symbols.iter().enumerate() {
        if !going {
            let unread = Unread::from(run::CANCELLED.to_owned());
            table.gaps.push(gap(
                need(DataProduct::Bars, Some(symbol)),
                Some(symbol),
                unread,
                study.world,
            ));
            continue;
        }
        let mut one = One {
            symbol,
            at,
            timeframe,
            interval: &interval,
            served,
            study,
            bars: None,
            statistics: None,
            fundamentals: BTreeMap::new(),
            gaps: Vec::new(),
        };
        let cells: Vec<Option<TableCell>> = (table.spec.columns.iter().zip(&mut not_pit))
            .map(|(column, not_pit)| one.cell(column, not_pit))
            .collect();
        let (keep, judged) = match &table.spec.filter {
            None => (true, true),
            Some(Where::Trigger { trigger }) => {
                let fired = one.fired(trigger);
                let unread = |gap: &Gap| gap.need.product == DataProduct::Bars.wire();
                (fired, !one.gaps.iter().any(unread))
            }
            Some(Where::Columns(tests)) => {
                let named = |name: &str| {
                    let at = table.columns.iter().position(|c| c.name == name)?;
                    cells[at].as_ref().map(|cell| Cell::Num(cell.value))
                };
                let judged = tests.keys().all(|name| named(name).is_some());
                let passed = events::passing(vec![()], tests, |_: &(), name: &str| named(name));
                (!passed.is_empty(), judged)
            }
        };
        table.gaps.extend(one.gaps);
        table.filtered += usize::from(judged && !keep);
        if keep {
            table.rows.push(TableRow {
                symbol: symbol.to_string(),
                cells,
            });
        }
        let done = done + 1;
        going = progress(&table, Reading { done, of });
    }
    let mut providers_not_pit: Vec<String> = Vec::new();
    for (column, providers) in table.columns.iter_mut().zip(not_pit) {
        for provider in &providers {
            if !providers_not_pit.contains(provider) {
                providers_not_pit.push(provider.clone());
            }
        }
        let inputs: Vec<String> = (providers.iter())
            .map(|p| format!("fundamentals rows from {p}"))
            .collect();
        let inputs: Vec<&str> = inputs.iter().map(String::as_str).collect();
        if let Some(line) = stat::not_point_in_time(&inputs) {
            column.how = format!("{} {line}", column.how);
        }
    }
    Ok((table, providers_not_pit))
}

/// Each `yours` column of `tables` with its badge, off one scan of the
/// studies under `dir`, made only when a column is one: a Desk custom's its
/// own, a written plugin's that of the product column it folds. What a reply
/// of them serves, each Desk custom on `desk` ([`Table::served`]).
#[must_use]
pub fn badged(tables: &mut [Table], dir: &Path, desk: DeskId) -> Vec<crate::wire::Served> {
    if !(tables.iter().flat_map(|t| &t.columns)).any(|c| c.origin.is_some()) {
        return Vec::new();
    }
    let studies = study::runs::studies(dir);
    for table in tables.iter_mut() {
        for (spec, column) in table.spec.columns.iter().zip(&mut table.columns) {
            let Some(origin) = column.origin.as_mut() else {
                continue;
            };
            match spec {
                Column::Fold(c) => {
                    if let Some(folded) = folded(c) {
                        origin.tested(badge::badge(&studies, &folded));
                    }
                }
                _ => origin.read(&studies),
            }
        }
    }
    (tables.iter())
        .flat_map(|table| {
            (table.columns.iter()).filter_map(move |column| table.served(&column.name, desk))
        })
        .collect()
}

impl Table {
    /// What its pane's head is badged on: a rank study on it, or a study of a
    /// signal one of its `origin` columns' badges is of, as [`badged`] reads them.
    #[must_use]
    pub fn signal(&self) -> Signal {
        let columns = (self.spec.columns.iter().zip(&self.columns))
            .filter_map(|(spec, column)| {
                let origin = column.origin.as_ref()?;
                match spec {
                    Column::Fold(c) => folded(c),
                    _ => Some(Signal::Custom(origin.name.clone())),
                }
            })
            .collect();
        Signal::Table {
            id: self.id.clone(),
            columns,
        }
    }
}

/// The product column `c` folds, whose badge its written origin wears;
/// `None` for a count, which folds none.
fn folded(c: &FoldColumn) -> Option<Signal> {
    let column = match c.fold {
        Fold::Count => None,
        _ => c.column.clone(),
    }?;
    Some(Signal::Product(ProductColumn {
        name: c.product.clone(),
        column,
        words: BTreeMap::new(),
        label: None,
    }))
}

/// `id` stored under `dir`, a compute not yet begun ([`planned`]), so an
/// alert or a column names its columns before it computes, a rank study
/// replays it, and [`crate::study::runs::Runs::due`] finds it due at once.
///
/// # Errors
/// As [`planned`]'s, or the store's refusal.
pub fn plant(dir: &Path, id: &str, spec: Spec, rank: Option<Rank>, now: i64) -> Result<(), String> {
    planned(id, spec, rank, now)?.store(dir)
}

/// `id` as a compute not yet begun: `computed_utc` 0 and no rows, its columns
/// as `spec` checks at `now` and ranked by `rank`.
///
/// # Errors
/// A spec that cannot run, or a rank [`ranked`] refuses.
pub(crate) fn planned(id: &str, spec: Spec, rank: Option<Rank>, now: i64) -> Result<Table, String> {
    let Checked {
        columns, assumed, ..
    } = check(&spec, now)?;
    let mut table = Table {
        id: id.to_owned(),
        title: title(&spec.universe, &columns),
        spec,
        rank: None,
        computed_utc: 0,
        columns,
        rows: Vec::new(),
        filtered: 0,
        gaps: Vec::new(),
        assumed,
        due: Due::Close,
        reading: None,
    };
    if let Some(rank) = rank {
        ranked(&mut table, rank)?;
    }
    Ok(table)
}

/// A table's title: its universe, then its columns' labels.
fn title(universe: &Universe, columns: &[TableColumn]) -> String {
    let labels: Vec<&str> = columns.iter().map(|c| c.label.as_str()).collect();
    match labels.as_slice() {
        [] => universe_words(universe),
        labels => format!("{}: {}", universe_words(universe), labels.join(", ")),
    }
}

fn universe_words(universe: &Universe) -> String {
    match universe {
        Universe::List { list } => format!("{} symbols", list.len()),
        Universe::Hotlist { hotlist } => format!("Hotlist {hotlist}"),
        Universe::Constituents { constituents } => format!("Members of {constituents}"),
        Universe::Watchlist { watchlist } => {
            watchlist.clone().unwrap_or_else(|| "Watchlist".into())
        }
        Universe::Rows(rows) => format!("{} symbols read", rows.len()),
    }
}

/// What a read of `product` on `class` needs, `fields` of it where they are named.
fn need_on(product: DataProduct, class: Option<InstrumentClass>, fields: &[&str]) -> Need {
    Need {
        product: product.wire().to_owned(),
        span: "history".to_owned(),
        class: class.map(|c| c.wire().to_owned()),
        fields: fields.iter().map(|&f| f.to_owned()).collect(),
        back: None,
        fresh: None,
        optional: false,
    }
}

/// What a read of `product` on `symbol`'s class needs, for a gap.
fn need(product: DataProduct, symbol: Option<&Subject>) -> Need {
    need_on(product, symbol.and_then(Subject::class), &[])
}

/// The class a universe's equity rows are of: the one a hotlist's screener
/// is read on and an index's or a fund's members are.
const LISTED: InstrumentClass = InstrumentClass::Equity;

/// What `spec` reads, derived from it so the list cannot disagree with what
/// [`compute`] reads (held by a test): the universe's own read, then each
/// column's and a trigger `where`'s on the class each row is of. A watchlist's
/// rows are of no class known before it is read, so theirs name none.
#[must_use]
pub fn needs(spec: &Spec) -> Vec<Need> {
    let (read, classes): (Option<Need>, Vec<Option<InstrumentClass>>) = match &spec.universe {
        Universe::List { list } => (None, list.iter().map(Subject::class).collect()),
        Universe::Rows(rows) => (
            None,
            items(rows)
                .unwrap_or_default()
                .iter()
                .map(Subject::class)
                .collect(),
        ),
        Universe::Hotlist { .. } => (
            Some(need_on(DataProduct::Screener, Some(LISTED), &[])),
            vec![Some(LISTED)],
        ),
        Universe::Constituents { constituents } => (
            Some(need_on(
                DataProduct::Constituents,
                constituents.class(),
                &[],
            )),
            vec![Some(LISTED)],
        ),
        Universe::Watchlist { .. } => (None, vec![None]),
    };
    let mut out: Vec<Need> = read.into_iter().collect();
    let bars = matches!(spec.filter, Some(Where::Trigger { .. }));
    for class in classes {
        let wanted = (spec.columns.iter())
            .flat_map(|column| column_needs(column, class))
            .chain(bars.then(|| need_on(DataProduct::Bars, class, &[])));
        for need in wanted {
            if !out.contains(&need) {
                out.push(need);
            }
        }
    }
    out
}

/// What `column` reads on a row of `class`, in the order it reads.
fn column_needs(column: &Column, class: Option<InstrumentClass>) -> Vec<Need> {
    let on = |product, fields: &[&str]| need_on(product, class, fields);
    match column {
        Column::Last(_) | Column::Plot(_) => vec![on(DataProduct::Bars, &[])],
        Column::Statistic(c) => match c.after {
            None => vec![on(DataProduct::Statistics, &[])],
            Some(After::NextEarnings) => vec![
                on(DataProduct::Details, &[]),
                on(DataProduct::Statistics, &[Stat::ImpliedMove.word()]),
            ],
        },
        Column::Line(_) => vec![on(DataProduct::Fundamentals, &[])],
        Column::Fold(c) => product(&c.product)
            .map(|p| on(p, &[]))
            .into_iter()
            .collect(),
        // Its study names no symbol, so each read is on the row's class.
        Column::Study(c) => (study_spec(&c.study, None, 0).ok().into_iter())
            .flat_map(|spec| study::needs(&spec))
            .map(|mut need| {
                need.class = need.class.or_else(|| class.map(|c| c.wire().to_owned()));
                need
            })
            .collect(),
    }
}

/// A read's rows' items, as a universe names its symbols.
fn items(rows: &[Map<String, Value>]) -> Result<Vec<Subject>, String> {
    (rows.iter().enumerate())
        .map(|(i, row)| {
            (row.get("item").and_then(Value::as_str))
                .and_then(|item| taji_brokerage::parse_item(item).ok())
                .ok_or_else(|| format!("a read's row {i} names no item"))
        })
        .collect()
}

fn gap(
    need: Need,
    symbol: Option<&Subject>,
    Unread { why, tried, .. }: Unread,
    world: &World,
) -> Gap {
    Gap {
        symbol: symbol.map(ToString::to_string),
        why,
        tried,
        would: world
            .plan(&need, None)
            .would
            .into_iter()
            .map(str::to_owned)
            .collect(),
        need,
    }
}

/// The universe's symbols, deduplicated in order, and a gap where its read
/// failed.
fn universe(
    universe: &Universe,
    at: i64,
    served: &dyn Reads,
    lists: &[(String, Vec<Subject>)],
    world: &World,
    assumed: &mut Vec<Assumed>,
) -> Result<(Vec<Subject>, Vec<Gap>), String> {
    let mut gaps = Vec::new();
    // `column` of the rows knowable by `by`, else a gap; none read is one too.
    let mut read = |product: DataProduct, g: Get, symbol: Option<&Subject>, column: &str, by| {
        let read = served
            .rows(&g)
            .and_then(|parts| records(&parts, product, &[column], by).map_err(Unread::from))
            .map(|rows| -> Vec<String> {
                (rows.iter())
                    .filter_map(|row| row.text(column).map(str::to_owned))
                    .collect()
            })
            .and_then(|read| match read.is_empty() {
                true => Err(format!(
                    "{} served no {column} as of {}",
                    product.wire(),
                    card::date(at)
                )
                .into()),
                false => Ok(read),
            });
        read.unwrap_or_else(|unread| {
            let class = g.class.or_else(|| symbol.and_then(Subject::class));
            gaps.push(gap(need_on(product, class, &[]), symbol, unread, world));
            Vec::new()
        })
    };
    let named: Vec<Subject> = match universe {
        Universe::List { list } => list.clone(),
        Universe::Watchlist { watchlist } => {
            let found = match watchlist {
                None => lists.first(),
                Some(name) => lists.iter().find(|(n, _)| n == name),
            };
            let (_, symbols) = found.ok_or_else(|| match watchlist {
                Some(name) => format!("no watchlist {name} on this desk"),
                None => "this desk has no watchlist".to_owned(),
            })?;
            symbols.clone()
        }
        Universe::Rows(rows) => items(rows)?,
        Universe::Hotlist { hotlist } => {
            let g = Get {
                class: Some(LISTED),
                words: BTreeMap::from([("list".to_owned(), hotlist.clone())]),
                at: Some(at),
                limit: Some(MAX_LIMIT),
                ..Get::new(DataProduct::Screener, Vec::new(), at)
            };
            (read(DataProduct::Screener, g, None, "item", at).iter())
                .filter_map(|item| taji_brokerage::parse_item(item).ok())
                .collect()
        }
        Universe::Constituents { constituents } => {
            // Today's members alone: the product takes no `at` (red-team amendment 6).
            assumed.push(Assumed {
                param: "universe".into(),
                value: AssumedValue::Word("members as of today".into()),
            });
            let g = Get::new(DataProduct::Constituents, vec![constituents.clone()], at);
            let members = read(
                DataProduct::Constituents,
                g,
                Some(constituents),
                "symbol",
                i64::MAX,
            );
            (members.iter())
                .filter_map(|member| taji_brokerage::parse_item(&format!("equity:{member}")).ok())
                .collect()
        }
    };
    let mut symbols: Vec<Subject> = Vec::new();
    for symbol in named {
        if !symbols.contains(&symbol) {
            symbols.push(symbol);
        }
    }
    Ok((symbols, gaps))
}

/// One product row knowable by the table's instant.
struct Rec {
    at: i64,
    provider: Option<String>,
    /// A `details` row's columns, each by who stated it.
    sources: BTreeMap<String, String>,
    cells: HashMap<String, Option<Cell>>,
}

impl Rec {
    /// Who stated `column`.
    fn stated_by(&self, column: &str) -> Option<String> {
        (self.sources.get(column))
            .or(self.provider.as_ref())
            .cloned()
    }

    fn num(&self, column: &str) -> Option<f64> {
        match self.cells.get(column) {
            Some(Some(Cell::Num(x))) if x.is_finite() => Some(*x),
            _ => None,
        }
    }

    fn text(&self, column: &str) -> Option<&str> {
        match self.cells.get(column) {
            Some(Some(Cell::Text(t))) => Some(t),
            _ => None,
        }
    }
}

/// The multiples `details` states as the line does: its `dividend_yield` is a
/// percent, the line's a ratio.
const fn in_details(line: Line) -> bool {
    matches!(line, Line::Pe | Line::Pb)
}

/// The latest of `rows` of `stat` with a figure, its `price` else its `quantity`.
fn latest(rows: &[Rec], stat: &str) -> Option<TableCell> {
    (rows.iter().rev())
        .filter(|rec| rec.text("stat") == Some(stat))
        .find_map(|rec| Some((rec.num("price").or_else(|| rec.num("quantity"))?, rec)))
        .map(|(value, rec)| TableCell {
            value,
            provider: rec.provider.clone(),
            at_utc: rec.at,
        })
}

/// `parts`' rows knowable by `at` with their `names` columns, oldest first:
/// a row knowable later fills nothing (C4). Each is the provider its
/// `provider` column names, else its part's.
fn records(
    parts: &[Served],
    product: DataProduct,
    names: &[&str],
    at: i64,
) -> Result<Vec<Rec>, String> {
    let mut out = Vec::new();
    for part in parts {
        let batch = &part.batch;
        let knowable = events::knowable(batch, product)?;
        let named: Vec<(&str, Vec<Option<Cell>>)> = (names.iter())
            .map(|&name| Ok((name, events::cells(batch, name, product)?)))
            .collect::<Result<_, String>>()?;
        let stated = match batch.column_by_name("provider") {
            Some(_) => Some(events::cells(batch, "provider", product)?),
            None => None,
        };
        for (i, knowable) in knowable.into_iter().enumerate() {
            let Some(knowable) = knowable.filter(|&k| k <= at) else {
                continue;
            };
            let provider = match stated.as_ref().map(|stated| &stated[i]) {
                Some(Some(Cell::Text(word))) => Some(word.clone()),
                _ => part.provider.map(|p| p.wire().to_owned()),
            };
            out.push(Rec {
                at: knowable,
                provider,
                sources: match product {
                    DataProduct::Details => sources_of(&batch.slice(i, 1)).into_iter().collect(),
                    _ => BTreeMap::new(),
                },
                cells: (named.iter())
                    .map(|(name, cells)| ((*name).to_owned(), cells[i].clone()))
                    .collect(),
            });
        }
    }
    out.sort_by_key(|rec| rec.at);
    Ok(out)
}

/// One symbol's bars closed by the table's instant, and who served them.
struct Closed {
    key: SubscriptionKey,
    bars: Vec<Bar>,
    ends: Vec<i64>,
    provider: Option<String>,
}

/// One symbol's reads, each made once, and the gaps they left.
struct One<'a> {
    symbol: &'a Subject,
    at: i64,
    timeframe: Timeframe,
    interval: &'a str,
    served: &'a dyn Reads,
    study: &'a run::Context<'a>,
    bars: Option<Option<Closed>>,
    statistics: Option<Option<Vec<Rec>>>,
    /// Each kind read, its rows; `None` where refused.
    fundamentals: BTreeMap<&'static str, Option<Vec<Rec>>>,
    gaps: Vec<Gap>,
}

impl One<'_> {
    /// A gap on this symbol for `product`, one per product.
    fn gap(&mut self, product: DataProduct, unread: Unread) {
        let need = need(product, Some(self.symbol));
        if !self.gaps.iter().any(|g| g.need.product == need.product) {
            self.gaps
                .push(gap(need, Some(self.symbol), unread, self.study.world));
        }
    }

    fn bars(&mut self) -> Option<&Closed> {
        if self.bars.is_none() {
            let read = self.read_bars();
            let closed = read
                .map_err(|unread| self.gap(DataProduct::Bars, unread))
                .ok();
            self.bars = Some(closed);
        }
        self.bars.as_ref().and_then(Option::as_ref)
    }

    fn read_bars(&self) -> Result<Closed, Unread> {
        let key = SubscriptionKey::new(self.symbol.clone(), self.timeframe);
        let g = Get {
            timeframe: Some(self.timeframe),
            session: Some(key.session),
            from: Some(self.at - BACK_BARS * self.timeframe.seconds()),
            at: Some(self.at),
            limit: Some(MAX_LIMIT),
            ..Get::new(DataProduct::Bars, vec![self.symbol.clone()], self.at)
        };
        let parts = self.served.bars(&g, &key)?;
        let provider = (parts.iter().find_map(|part| part.provider)).map(|p| p.wire().to_owned());
        let (mut bars, mut ends): (Vec<Bar>, Vec<i64>) = (parts.iter())
            .flat_map(|part| part.bars.iter().copied().zip(part.ends.iter().copied()))
            .unzip();
        // A bar still forming at the instant has not closed.
        let closed = ends.partition_point(|&end| end <= self.at);
        bars.truncate(closed);
        ends.truncate(closed);
        let Some(newest) = bars.last().map(|bar| bar.time) else {
            return Err(
                format!("no {} bar closed by {}", self.interval, card::date(self.at)).into(),
            );
        };
        if let Some(last) = self.last_closed(&key).filter(|&last| newest < last) {
            let why = format!(
                "the newest {} bar is {}'s, older than {}'s, the last closed by {}",
                self.interval,
                card::date(newest),
                card::date(last),
                card::date(self.at),
            );
            let tried = (parts.iter().filter_map(|part| part.provider))
                .map(|provider| Tried {
                    provider,
                    why: format!("answered through {}", card::date(newest)),
                })
                .collect();
            return Err(Unread {
                why,
                tried,
                unserved: false,
            });
        }
        Ok(Closed {
            key,
            bars,
            ends,
            provider,
        })
    }

    /// The start of the last bar of `key` the calendar closes by the
    /// instant; `None` for a symbol of no class.
    fn last_closed(&self, key: &SubscriptionKey) -> Option<i64> {
        let (symbol, class) = (self.symbol.key(), self.symbol.class()?);
        let (tf, session) = (key.timeframe, key.session);
        let end = newest_end(&symbol, class, tf, session, self.at, true);
        Some(tail_start(&symbol, class, tf, session, 1, end))
    }

    /// `product`'s rows on this symbol knowable by the instant, `names` read.
    fn read(&self, product: DataProduct, g: &Get, names: &[&str]) -> Result<Vec<Rec>, Unread> {
        let parts = self.served.rows(g)?;
        records(&parts, product, names, self.at).map_err(Unread::from)
    }

    /// [`Self::read`], a refusal a gap.
    fn rows(&mut self, product: DataProduct, g: Get, names: &[&str]) -> Option<Vec<Rec>> {
        let read = self.read(product, &g, names);
        read.map_err(|unread| self.gap(product, unread)).ok()
    }

    fn statistics(&mut self) -> Option<&[Rec]> {
        if self.statistics.is_none() {
            let g = Get {
                from: Some(self.at - STATISTIC_BACK_S),
                at: Some(self.at),
                limit: Some(MAX_LIMIT),
                ..Get::new(DataProduct::Statistics, vec![self.symbol.clone()], self.at)
            };
            let rows = self.rows(DataProduct::Statistics, g, &["stat", "price", "quantity"]);
            self.statistics = Some(rows);
        }
        self.statistics.as_ref().and_then(|rows| rows.as_deref())
    }

    fn fundamentals(&mut self, kind: FundamentalKind) -> Option<&[Rec]> {
        if !self.fundamentals.contains_key(kind.word()) {
            let g = Get {
                at: Some(self.at),
                words: kind_words(kind),
                ..Get::new(
                    DataProduct::Fundamentals,
                    vec![self.symbol.clone()],
                    self.at,
                )
            };
            let rows = self.rows(DataProduct::Fundamentals, g, &["line", "value"]);
            self.fundamentals.insert(kind.word(), rows);
        }
        self.fundamentals.get(kind.word())?.as_deref()
    }

    /// The day of this symbol's coming report, `YYYY-MM-DD`: the latest
    /// `details` row knowable by the instant states it; else a gap.
    fn next_earnings(&mut self) -> Option<String> {
        let g = Get {
            at: Some(self.at),
            ..Get::new(DataProduct::Details, vec![self.symbol.clone()], self.at)
        };
        let rows = self.rows(DataProduct::Details, g, &["next_earnings"])?;
        let stated =
            (rows.iter().rev()).find_map(|rec| rec.text("next_earnings").map(str::to_owned));
        let today = (jiff::Timestamp::from_second(self.at).ok())
            .and_then(|at| at.in_tz("America/New_York").ok())
            .map(|at| at.date().to_string())?;
        // `YYYY-MM-DD` orders as its text does.
        match stated {
            Some(day) if day >= today => Some(day),
            stated => {
                let why = match stated {
                    Some(day) => format!("details state a past next_earnings, {day}"),
                    None => format!(
                        "no details row with next_earnings knowable by {}",
                        card::date(self.at)
                    ),
                };
                self.gap(DataProduct::Details, why.into());
                None
            }
        }
    }

    /// `line` as the latest `details` row knowable by the instant states it;
    /// where no source serves one, the line's own gap says what is missing.
    fn detail(&mut self, line: &str) -> Option<TableCell> {
        if !Line::of_word(line).is_some_and(in_details) {
            return None;
        }
        let g = Get {
            at: Some(self.at),
            ..Get::new(DataProduct::Details, vec![self.symbol.clone()], self.at)
        };
        let rows = match self.read(DataProduct::Details, &g, &[line]) {
            Err(unread) if unread.unserved => return None,
            read => read.map_err(|unread| self.gap(DataProduct::Details, unread)),
        };
        (rows.ok()?.iter().rev()).find_map(|rec| {
            Some(TableCell {
                value: rec.num(line)?,
                provider: rec.stated_by(line),
                at_utc: rec.at,
            })
        })
    }

    /// The `statistics` rows knowable by the instant with `implied_move`
    /// priced on the first expiry after `day`.
    fn priced_after(&mut self, day: &str) -> Option<Vec<Rec>> {
        let g = Get {
            from: Some(self.at - STATISTIC_BACK_S),
            at: Some(self.at),
            limit: Some(MAX_LIMIT),
            words: BTreeMap::from([("after".to_owned(), day.to_owned())]),
            ..Get::new(DataProduct::Statistics, vec![self.symbol.clone()], self.at)
        };
        self.rows(DataProduct::Statistics, g, &["stat", "price", "quantity"])
    }

    /// `column`'s cell; a fundamentals row's provider other than EDGAR added to `not_pit`.
    fn cell(&mut self, column: &Column, not_pit: &mut Vec<String>) -> Option<TableCell> {
        let (symbol, at) = (self.symbol, self.at);
        match column {
            Column::Last(_) => {
                let closed = self.bars()?;
                Some(TableCell {
                    value: closed.bars.last()?.close,
                    provider: closed.provider.clone(),
                    at_utc: *closed.ends.last()?,
                })
            }
            Column::Statistic(c) => {
                let found = match c.after {
                    None => latest(self.statistics()?, &c.statistic),
                    Some(After::NextEarnings) => {
                        let day = self.next_earnings()?;
                        latest(&self.priced_after(&day)?, &c.statistic)
                    }
                };
                self.missing(found, DataProduct::Statistics, &c.statistic)
            }
            Column::Line(c) => {
                let kind = Line::of_word(&c.line)?.kind();
                let found = (self.fundamentals(kind)?.iter().rev())
                    .filter(|rec| rec.text("line") == Some(c.line.as_str()))
                    .find_map(|rec| Some((rec.num("value")?, rec)))
                    .map(|(value, rec)| TableCell {
                        value,
                        provider: rec.provider.clone(),
                        at_utc: rec.at,
                    });
                if let Some(cell) = &found {
                    let read = sources(self.fundamentals(kind).unwrap_or_default());
                    note_not_pit(not_pit, [&cell.provider], &read);
                }
                let found = found.or_else(|| self.detail(&c.line));
                self.missing(found, DataProduct::Fundamentals, &c.line)
            }
            Column::Plot(c) => {
                let study = self.study;
                let closed = self.bars()?;
                let plotted = crate::indicators::series(
                    study.host,
                    Some(study.desk),
                    &c.plot,
                    &Value::Object(c.params.clone()),
                    &closed.key,
                    &closed.bars,
                    &closed.ends,
                    study.lane,
                )
                .and_then(|outputs| {
                    let (name, rows) = match &c.output {
                        None => outputs.into_iter().next(),
                        Some(output) => outputs.into_iter().find(|(name, _)| name == output),
                    }
                    .ok_or_else(|| {
                        format!(
                            "{} has no output {}",
                            c.plot,
                            c.output.as_deref().unwrap_or("")
                        )
                    })?;
                    (rows.last().copied())
                        .filter(|x| x.is_finite())
                        .ok_or_else(|| {
                            format!("{}'s {name} has no value at the last closed bar", c.plot)
                        })
                });
                let cell = (closed.provider.clone(), *closed.ends.last()?);
                match plotted {
                    Ok(value) => Some(TableCell {
                        value,
                        provider: cell.0,
                        at_utc: cell.1,
                    }),
                    Err(why) => {
                        self.gap(DataProduct::Bars, why.into());
                        None
                    }
                }
            }
            Column::Fold(c) => self.fold(c, not_pit),
            Column::Study(c) => {
                let read = study_cell(c, symbol, at, self.study);
                match read {
                    Ok(cell) => Some(cell),
                    Err((word, unread)) => {
                        self.gap(events::product(word).unwrap_or(DataProduct::Bars), unread);
                        None
                    }
                }
            }
        }
    }

    /// `found`, else a gap saying no row of `what` was knowable.
    fn missing(
        &mut self,
        found: Option<TableCell>,
        product: DataProduct,
        what: &str,
    ) -> Option<TableCell> {
        if found.is_none() {
            let why = format!(
                "no {} {what} row with a value knowable by {}",
                product.wire(),
                card::date(self.at)
            );
            self.gap(product, why.into());
        }
        found
    }

    fn fold(&mut self, c: &FoldColumn, not_pit: &mut Vec<String>) -> Option<TableCell> {
        let product = product(&c.product).ok()?;
        let takes = product.takes();
        let g = Get {
            from: takes.contains(&"from").then_some(0),
            limit: takes.contains(&"limit").then_some(MAX_LIMIT),
            at: Some(self.at),
            words: (c.line.as_deref().and_then(Line::of_word))
                .map(|line| kind_words(line.kind()))
                .unwrap_or_default(),
            ..Get::new(product, vec![self.symbol.clone()], self.at)
        };
        let mut names: Vec<&str> = c.filter.keys().map(String::as_str).collect();
        names.extend(c.column.as_deref());
        names.extend(c.line.as_ref().map(|_| "line"));
        names.extend(c.period.as_ref().map(|_| "period"));
        names.sort_unstable();
        names.dedup();
        let mut rows = self.rows(product, g, &names)?;
        let read = sources(&rows);
        if let Some(line) = &c.line {
            rows.retain(|rec| rec.text("line") == Some(line.as_str()));
        }
        if let Some(period) = &c.period {
            rows.retain(|rec| rec.text("period") == Some(period.as_str()));
        }
        let figure = c.column.as_deref().unwrap_or_default();
        let Some(latest) = rows.last().map(|rec| (rec.at, rec.stated_by(figure))) else {
            return self.missing(None, product, c.line.as_deref().unwrap_or("any"));
        };
        let last = rows.split_off(rows.len().saturating_sub(c.last));
        if product == DataProduct::Fundamentals {
            note_not_pit(not_pit, last.iter().map(|rec| &rec.provider), &read);
        }
        let passing = events::passing(last, &c.filter, |rec, name| {
            rec.cells.get(name).cloned().flatten()
        });
        let values: Vec<f64> = (passing.iter()).filter_map(|rec| rec.num(figure)).collect();
        let value = match c.fold {
            Fold::Count => Some(passing.len() as f64),
            Fold::Last => values.last().copied(),
            Fold::Sum => Some(values.iter().sum()),
            Fold::Mean => {
                (!values.is_empty()).then(|| values.iter().sum::<f64>() / values.len() as f64)
            }
            Fold::Min => values.iter().copied().reduce(f64::min),
            Fold::Max => values.iter().copied().reduce(f64::max),
        };
        value.map(|value| TableCell {
            value,
            provider: latest.1,
            at_utc: latest.0,
        })
    }

    /// Whether `trigger`, on this symbol, holds at the last closed bar.
    fn fired(&mut self, trigger: &Trigger) -> bool {
        let mut trigger = trigger.clone();
        if let Trigger::Level { symbol, .. } = &mut trigger {
            symbol.clone_from(self.symbol);
        }
        let study = self.study;
        let Some(closed) = self.bars() else {
            return false;
        };
        let last = closed.bars.len() - 1;
        let fired = run::fires(
            &trigger,
            &closed.key,
            &closed.bars,
            &closed.ends,
            &study.reads(),
        );
        match fired {
            Ok((fired, _)) => fired.last() == Some(&last),
            Err(why) => {
                self.gap(DataProduct::Bars, why.into());
                false
            }
        }
    }
}

/// Every provider named on `rows`.
fn sources(rows: &[Rec]) -> BTreeSet<String> {
    rows.iter().filter_map(|rec| rec.provider.clone()).collect()
}

/// Each provider of the figures `used` other than EDGAR, added once to
/// `not_pit`: for one Taji worked out, every provider of the rows it `read`.
fn note_not_pit<'a>(
    not_pit: &mut Vec<String>,
    used: impl IntoIterator<Item = &'a Option<String>>,
    read: &BTreeSet<String>,
) {
    let mut add = |provider: &String| {
        if provider != POINT_IN_TIME && provider != TAJI && !not_pit.contains(provider) {
            not_pit.push(provider.clone());
        }
    };
    for provider in used.into_iter().flatten() {
        if provider == TAJI {
            read.iter().for_each(&mut add);
        } else {
            add(provider);
        }
    }
}

/// `c`'s figure on `symbol`: its study run alone over the bars to `at`, the
/// field read off its first horizon. Else the product whose read failed, or
/// the floor's sentence.
fn study_cell(
    c: &StudyColumn,
    symbol: &Subject,
    at: i64,
    cx: &run::Context,
) -> Result<TableCell, (&'static str, Unread)> {
    let bars = "bars";
    let spec = study_spec(&c.study, Some(symbol), at).map_err(|why| (bars, why.into()))?;
    let plan = run::plan(&spec, at).map_err(|why| (bars, why.into()))?;
    let bench = (run::bench(&plan, cx).transpose()).map_err(|unread| (bars, unread))?;
    let shared = events::shared(&spec, &plan, cx, &|| true);
    let measured = run::measured(
        &spec,
        &plan,
        symbol,
        shared.as_ref(),
        bench.as_ref().map(|b| &b.closes),
        cx,
    )?;
    let card = card::card(&plan, &[measured], Vec::new(), 1, 0, None);
    let scored = &card.rows[0].scored;
    let ratio = |k: usize, n: usize| k as f64 / n as f64;
    let value = match (c.field, &scored.finding) {
        (Field::Events, _) => Some(scored.events as f64),
        (Field::N, _) => Some(scored.all.n as f64),
        (Field::Hits, _) => Some(scored.all.hits as f64),
        (_, Finding::Insufficient { .. } | Finding::EachEvent { .. }) => None,
        (Field::Rate, _) => Some(ratio(scored.all.hits, scored.all.n)),
        (Field::Base, Finding::Rate { base, .. }) => Some(*base),
        (Field::Mean, Finding::Rate { mean, .. }) => Some(*mean),
        (Field::Median, Finding::Rate { quantiles, .. }) => Some(quantiles[2]),
        (Field::MedianAbs, Finding::Rate { median_abs, .. }) => Some(*median_abs),
    };
    value
        .map(|value| TableCell {
            value,
            provider: None,
            at_utc: card.to_utc.unwrap_or(at),
        })
        .ok_or_else(|| (bars, scored.verdict.clone().into()))
}

/// A kept table: docked, it is computed again at each close of its bars.
pub mod kept {
    use super::{Context, Table, computed, ranked};

    /// `was` computed again as of `at` under its id and ranked again by its
    /// rank, in one pass, so no reader sees it unranked.
    ///
    /// # Errors
    /// As [`super::compute`]'s, or [`ranked`]'s.
    pub fn again(was: &Table, at: i64, cx: &Context) -> Result<Table, String> {
        let mut table = computed(was.id.clone(), was.spec.clone(), at, cx)?;
        if let Some(by) = was.rank.clone() {
            ranked(&mut table, by)?;
        }
        Ok(table)
    }

    #[cfg(test)]
    mod tests {
        use std::path::Path;
        use std::sync::Arc;

        use serde_json::json;
        use taji_brokerage::{Answer, Get, Miss, Policy, ReadError};
        use taji_chart_objects::DeskId;
        use taji_indicators_host::IndicatorHost;
        use taji_script::Lane;
        use taji_trading::hub::HistoryPlane;

        use crate::data::SubscriptionKey;
        use crate::plugin::readiness::World;
        use crate::study::runs::{self, Kept, Reads, Runs, Setup};

        /// 2024-12-16, a Monday, 22:00 UTC: an hour after its close.
        const EVENING: i64 = 1_734_386_400;

        /// A plane whose every read is refused: each cell null, each symbol a gap.
        struct Down;

        #[async_trait::async_trait]
        impl HistoryPlane for Down {
            async fn get(
                &self,
                _: &Get,
                _: &Policy,
                _: i64,
            ) -> Result<Result<Answer, Miss>, ReadError> {
                Err(ReadError::Vendor {
                    tried: Vec::new(),
                    provider: taji_alpaca::provider(),
                    reason: "vendor down".into(),
                })
            }
        }

        fn setup(desk: DeskId, dir: &Path, now: i64) -> Setup {
            Setup {
                desk,
                dir: dir.to_owned(),
                host: IndicatorHost::of(taji_indicators::defs::DEFS),
                reads: Reads {
                    bars: Box::new(|_: &SubscriptionKey, _, _| Ok(Vec::new().into())),
                    rows: Box::new(|_: &Get| Ok(Vec::new())),
                },
                hub: Arc::new(Down),
                lists: Vec::new(),
                world: World::default(),
                store: taji_trading::hub::store::Store::own_memory(),
                now,
            }
        }

        /// `id` as stored once it was computed at `now`.
        fn computed_at(dir: &Path, id: &str, now: i64) {
            taji_types::testing::until(&format!("computed at {now}"), || {
                runs::stored(dir, id.parse().unwrap()).is_some_and(|t| t.computed_utc == now)
            });
        }

        #[test]
        fn a_kept_table_computes_again_under_its_id_at_each_close_of_its_bars() {
            let (desk, dir) = (DeskId::new(), tempfile::tempdir().unwrap());
            let at = |timeframe: &str, now: i64| {
                let spec = serde_json::from_value(json!({
                    "universe": {"list": ["equity:SIMA"]},
                    "columns": ["last"],
                    "timeframe": timeframe,
                }))
                .expect("a table spec");
                let ran = Runs::default().table(
                    &setup(desk, dir.path(), now),
                    &Lane::start(),
                    spec,
                    &|_| {},
                );
                Kept::Table(ran.expect("computed").id)
            };
            let (daily, hourly) = (at("D", EVENING), at("1h", EVENING + 1_800));
            let runs = Runs::default();
            assert!(
                !runs.due(dir.path(), &daily, EVENING + 3_600),
                "no close since"
            );
            assert!(
                runs.due(dir.path(), &daily, EVENING + 86_400),
                "the next day's close"
            );
            assert!(!runs.due(dir.path(), &hourly, EVENING + 3_599));
            assert!(
                runs.due(dir.path(), &hourly, EVENING + 3_600),
                "the next hour's close"
            );

            let Kept::Table(id) = &daily else {
                unreachable!()
            };
            let next = EVENING + 86_400;
            runs.refresh(setup(desk, dir.path(), next), daily.clone());
            computed_at(dir.path(), id, next);
            let table = runs::stored(dir.path(), id.parse().unwrap()).expect("stored under its id");
            assert_eq!(table.rows.len(), 1);
            assert!(table.rows[0].cells[0].is_none(), "unsourced, never zero");
            assert!(!table.gaps.is_empty());
            // A restart reads when it was computed off disk.
            let runs = Runs::default();
            assert!(!runs.due(dir.path(), &daily, next + 3_600));
            assert!(runs.due(dir.path(), &daily, next + 86_400));
        }
    }
}

/// Ranks `table` by `rank`, appending its score column. A row's percentile in a column is the share of the column's non-null
/// values at or below its own, at or above it under a negative weight; its
/// score their mean weighted by each weight's size; null where any weighted
/// cell is, sorted last. The values are the rows the table kept, not its
/// universe's: a score places a row among the rows its `where` passed, the
/// rows the table shows, so its top row reads 1.
///
/// # Errors
/// No weight, a weight of 0 or one naming no column, a score name taken: the
/// table unchanged.
pub fn ranked(table: &mut Table, rank: Rank) -> Result<(), String> {
    let name = rank.name.clone().unwrap_or_else(|| "score".to_owned());
    if rank.weights.is_empty() {
        return Err("rank weighs one column or more".into());
    }
    if table.columns.iter().any(|c| c.name == name) {
        return Err(format!(
            "{name} names a column already: name the score with as"
        ));
    }
    let mut weighed: Vec<(usize, f64, Vec<f64>)> = Vec::new();
    for (column, &weight) in &rank.weights {
        let at = (table.columns.iter().position(|c| c.name == *column))
            .ok_or_else(|| format!("weights {column}: no column of that name"))?;
        if weight == 0.0 || !weight.is_finite() {
            return Err(format!(
                "weights {column}: a weight is a figure other than 0"
            ));
        }
        let sign = weight.signum();
        let values = (table.rows.iter())
            .filter_map(|row| row.cells[at].as_ref().map(|cell| sign * cell.value))
            .collect();
        weighed.push((at, weight, values));
    }
    let total: f64 = weighed.iter().map(|(_, w, _)| w.abs()).sum();
    for row in &mut table.rows {
        let score = (weighed.iter())
            .map(|(at, weight, values)| {
                let cell = row.cells[*at].as_ref()?;
                Some(weight.abs() * stat::percentile(weight.signum() * cell.value, values))
            })
            .sum::<Option<f64>>()
            .map(|sum| sum / total);
        row.cells.push(score.map(|value| TableCell {
            value,
            provider: None,
            at_utc: table.computed_utc,
        }));
    }
    let score = |row: &TableRow| row.cells.last().and_then(Option::as_ref).map(|c| c.value);
    table.rows.sort_by(|a, b| match (score(a), score(b)) {
        (Some(a), Some(b)) => b.total_cmp(&a),
        (Some(_), None) => std::cmp::Ordering::Less,
        (None, Some(_)) => std::cmp::Ordering::Greater,
        (None, None) => std::cmp::Ordering::Equal,
    });
    let each: Vec<String> = (rank.weights.iter())
        .map(|(column, weight)| match *weight < 0.0 {
            true => format!("{column} ×{}, low ranks high", weight.abs()),
            false => format!("{column} ×{weight}"),
        })
        .collect();
    table.columns.push(TableColumn {
        label: label(&name),
        how: format!(
            "The weighted mean of each row's percentile among the table's rows with a value in {}; null where any is null, ranked last.",
            each.join(", ")
        ),
        name,
        unit: Some("fraction".to_owned()),
        origin: None,
    });
    table.rank = Some(rank);
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use rust_decimal::Decimal;
    use serde_json::json;
    use taji_brokerage::read::{BarsMeta, bars_part_batch};
    use taji_brokerage::reference::{
        Source as Stated, Unit, constituents, details, earnings, fundamentals, screener, statistics,
    };
    use taji_brokerage::{Answer, Miss, Part, Policy, ProviderId, ReadError, Rows, Source};
    use taji_indicators::defs;
    use taji_types::{OHLCV, px};

    use super::*;

    /// Monday 2024-04-01, midnight UTC: eight weeks with no market holiday.
    const MONDAY: i64 = 1_711_929_600;

    /// A trigger it does not read is refused with that trigger's fault; a
    /// member beside `trigger` is refused by name.
    #[test]
    fn a_where_answers_its_own_error() {
        let refused = |filter: Value| {
            serde_json::from_value::<Where>(filter)
                .unwrap_err()
                .to_string()
        };
        let trigger = |of: Value| {
            json!({"symbol": "equity:SPY", "when": "crosses_up", "of": of,
                   "price": 3, "session": "regular"})
        };
        let said = refused(
            json!({"trigger": trigger(json!({"indicator": {"name": "rsi", "plot": "rsi"}}))}),
        );
        assert!(said.contains("missing field `params`"), "{said}");
        let said = refused(json!({"trigger": trigger(json!("price")), "and": 1}));
        assert!(said.contains("unknown field `and`"), "{said}");
    }

    /// `n` weekday bars from [`MONDAY`], bar `i` closing at `base + i`.
    fn bars(n: usize, base: f64) -> Vec<OHLCV> {
        (0..n)
            .map(|i| {
                let d = |v: f64| px::from_f64(v).unwrap();
                let close = base + i as f64;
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

    /// Bar `i`'s start.
    fn day(i: usize) -> i64 {
        bars(i + 1, 0.0)[i].time
    }

    /// 11:00 New York on bar 30's day: bar 29 is the last closed, bar 30 forming.
    fn at() -> i64 {
        day(30) + 15 * 3_600
    }

    fn dec(v: f64) -> Option<Decimal> {
        Some(Decimal::try_from(v).unwrap())
    }

    fn provider() -> ProviderId {
        taji_alpaca::provider()
    }

    /// A plane serving planted bars and rows whatever `at` asks, so a table
    /// drops what was not yet knowable itself; each read logged.
    #[derive(Default)]
    struct Planted {
        bars: HashMap<String, Vec<OHLCV>>,
        rows: HashMap<(&'static str, String), RecordBatch>,
        asked: Mutex<Vec<Get>>,
    }

    use arrow::array::RecordBatch;

    impl Planted {
        fn bars(mut self, item: &str, bars: Vec<OHLCV>) -> Self {
            self.bars.insert(item.into(), bars);
            self
        }

        /// `item` as a read names it (`index:$SPX`); `""` for a read of none.
        fn rows(mut self, product: DataProduct, item: &str, batch: RecordBatch) -> Self {
            let item = match item {
                "" => String::new(),
                item => crate::it(item).to_string(),
            };
            self.rows.insert((product.wire(), item), batch);
            self
        }

        fn asked(&self) -> Vec<Get> {
            self.asked.lock().unwrap().clone()
        }
    }

    #[async_trait::async_trait]
    impl HistoryPlane for Planted {
        async fn get(
            &self,
            g: &Get,
            _: &Policy,
            _: i64,
        ) -> Result<Result<Answer, Miss>, ReadError> {
            self.asked.lock().unwrap().push(g.clone());
            taji_trading::hub::products::fundamental_kind(g)?;
            let keys: Vec<Option<Subject>> = match g.symbols.as_slice() {
                [] => vec![None],
                symbols => symbols.iter().cloned().map(Some).collect(),
            };
            let parts = (keys.into_iter())
                .filter_map(|symbol| {
                    let item = symbol
                        .as_ref()
                        .map_or_else(String::new, ToString::to_string);
                    let batch = if g.product == DataProduct::Bars {
                        let bars: Vec<OHLCV> = (self.bars.get(&item)?.iter())
                            .filter(|b| g.from.is_none_or(|from| b.time >= from) && b.time < g.to)
                            .cloned()
                            .collect();
                        let knowable: Vec<i64> = bars.iter().map(|b| b.time + 86_400).collect();
                        let meta = BarsMeta {
                            symbol: item.clone(),
                            provider: Some(provider()),
                            timeframe: Timeframe::Daily,
                            adjustment: None,
                            dataset_id: None,
                        };
                        bars_part_batch(&meta, &bars, &knowable).unwrap()
                    } else {
                        self.rows.get(&(g.product.wire(), item))?.clone()
                    };
                    Some(Part {
                        tried: Vec::new(),
                        class: symbol.as_ref().and_then(Subject::class),
                        symbol,
                        provider: Some(provider()),
                        source: Source::Vendor,
                        fetched_at_utc: None,
                        through_utc: None,
                        count: batch.num_rows(),
                        clamped: false,
                        rows: Rows::Batch(batch),
                        error: None,
                        cost_usd: None,
                        segments: Vec::new(),
                    })
                })
                .collect();
            Ok(Ok(Answer {
                product: g.product,
                parts,
                missing: Vec::new(),
            }))
        }
    }

    fn spec(value: Value) -> Spec {
        serde_json::from_value(value).expect("a table spec")
    }

    /// `spec` computed on `plane` as of `at` under `dir`.
    fn on(
        plane: &dyn HistoryPlane,
        spec: Value,
        at: i64,
        lists: &[(String, Vec<Subject>)],
        dir: &Path,
    ) -> Result<Table, String> {
        let host = IndicatorHost::of(defs::DEFS);
        compute(
            self::spec(spec),
            at,
            &Context {
                desk: DeskId::new(),
                dir,
                host: &host,
                lane: Lane::shared(),
                hub: plane,
                lists,
                world: &World::default(),
                now: at + 30 * 86_400,
                progress: &|_, _| true,
            },
        )
    }

    fn computed(plane: &dyn HistoryPlane, spec: Value) -> Table {
        let dir = tempfile::tempdir().unwrap();
        on(plane, spec, at(), &[], dir.path()).expect("computes")
    }

    /// Each row's cell in column `at`: its value and provider.
    type Cells = Vec<(String, Option<(f64, Option<String>)>)>;

    fn column(table: &Table, at: usize) -> Cells {
        (table.rows.iter())
            .map(|row| {
                let cell = row.cells[at].as_ref();
                (
                    row.symbol.clone(),
                    cell.map(|c| (c.value, c.provider.clone())),
                )
            })
            .collect()
    }

    fn alpaca() -> Option<String> {
        Some(provider().wire().to_owned())
    }

    #[test]
    fn last_is_the_close_of_the_last_bar_closed_by_the_instant_and_stored_so() {
        let plane = Planted::default().bars("equity:SIMA", bars(40, 100.0));
        let dir = tempfile::tempdir().unwrap();
        let spec = json!({"universe": {"list": ["equity:SIMA"]}, "columns": ["last"]});
        let table = on(&plane, spec, at(), &[], dir.path()).expect("computes");
        // Bar 30 is still forming at the instant.
        assert_eq!(
            column(&table, 0),
            [("equity:SIMA".into(), Some((129.0, alpaca())))]
        );
        let cell = table.rows[0].cells[0].as_ref().unwrap();
        assert!(
            day(29) < cell.at_utc && cell.at_utc < day(30),
            "{}",
            cell.at_utc
        );
        assert_eq!(table.computed_utc, at());
        assert_eq!(table.columns[0].unit.as_deref(), Some("price"));
        assert!(table.asked_at(&plane));
    }

    impl Table {
        /// Whether every read `plane` was asked carried the table's instant.
        fn asked_at(&self, plane: &Planted) -> bool {
            let asked = plane.asked();
            !asked.is_empty() && asked.iter().all(|g| g.at == Some(self.computed_utc))
        }
    }

    #[test]
    fn a_statistic_is_its_latest_row_knowable_by_the_instant() {
        let ns = |utc: i64| utc * 1_000_000_000;
        let row = |utc: i64, rank: f64| statistics::Row {
            symbol: "SIMA".into(),
            ts_event: ns(utc),
            ts_init: ns(utc),
            stat: Some(Stat::IvRank),
            price: dec(rank),
            ..Default::default()
        };
        let rows = [
            row(day(20), 40.0),
            row(day(29), 55.0),
            row(at() + 3_600, 99.0),
        ];
        let plane = Planted::default().rows(
            DataProduct::Statistics,
            "equity:SIMA",
            statistics::to_batch(&rows).unwrap(),
        );
        let table = computed(
            &plane,
            json!({"universe": {"list": ["equity:SIMA"]}, "columns": [{"statistic": "iv_rank"}]}),
        );
        assert_eq!(
            column(&table, 0),
            [("equity:SIMA".into(), Some((55.0, alpaca())))]
        );
        assert_eq!(table.rows[0].cells[0].as_ref().unwrap().at_utc, day(29));
        assert!(table.asked_at(&plane));
    }

    fn line(item: &str, knowable: i64, value: f64, by: &str) -> fundamentals::Row {
        fundamentals::Row {
            symbol: item.split(':').next_back().unwrap().into(),
            item: item.into(),
            knowable_utc: knowable,
            kind: Some(FundamentalKind::Ratios),
            period: Some(Period::Ttm),
            line: Some(Line::ReturnOnEquity),
            value: dec(value),
            unit: Some(Unit::Percent),
            provider: Some(by.into()),
            ..Default::default()
        }
    }

    fn lines(plane: Planted, item: &str, rows: &[fundamentals::Row]) -> Planted {
        plane.rows(
            DataProduct::Fundamentals,
            item,
            fundamentals::to_batch(rows).unwrap(),
        )
    }

    #[test]
    fn a_line_is_its_latest_row_and_one_not_from_edgar_is_named_not_point_in_time() {
        let plane = Planted::default();
        let plane = lines(
            plane,
            "equity:SIMA",
            &[line("equity:SIMA", day(10), 0.2, "edgar")],
        );
        let plane = lines(
            plane,
            "equity:SIMB",
            &[
                line("equity:SIMB", day(12), 0.3, "alpaca"),
                line("equity:SIMB", at() + 3_600, 0.9, "alpaca"),
            ],
        );
        let table = computed(
            &plane,
            json!({"universe": {"list": ["equity:SIMA", "equity:SIMB"]},
                   "columns": [{"line": "return_on_equity", "as": "roe"}]}),
        );
        assert_eq!(
            column(&table, 0),
            [
                ("equity:SIMA".into(), Some((0.2, Some("edgar".into())))),
                ("equity:SIMB".into(), Some((0.3, Some("alpaca".into())))),
            ]
        );
        let roe = &table.columns[0];
        assert_eq!(
            (roe.name.as_str(), roe.unit.as_deref()),
            ("roe", Some("percent"))
        );
        assert!(
            roe.how
                .ends_with("Not point-in-time: fundamentals rows from alpaca."),
            "{}",
            roe.how
        );
        assert!(table.gaps.is_empty(), "{:?}", table.gaps);
    }

    /// A free install's P/E is a provider's own beside the company's profile, not a filing's line.
    #[test]
    fn a_line_no_fundamentals_row_states_is_details_own() {
        let stated = |item: &str, knowable: i64| {
            details::to_batch(&[details::Row {
                symbol: item.split(':').next_back().unwrap().into(),
                item: item.into(),
                knowable_utc: knowable,
                pe: dec(24.5),
                sources: vec![Stated {
                    column: "pe".into(),
                    provider: "yahoo".into(),
                }],
                ..Default::default()
            }])
            .unwrap()
        };
        let filed = fundamentals::Row {
            line: Some(Line::Pe),
            unit: Some(Unit::Ratio),
            ..line("equity:SIMA", day(10), 19.0, "massive")
        };
        let mut plane = lines(Planted::default(), "equity:SIMA", &[filed]);
        for (item, knowable) in [
            ("equity:SIMA", day(20)),
            ("equity:SIMB", day(20)),
            ("equity:SIMC", at() + 60),
        ] {
            plane = plane.rows(DataProduct::Details, item, stated(item, knowable));
        }
        let table = computed(
            &plane,
            json!({"universe": {"list": ["equity:SIMA", "equity:SIMB", "equity:SIMC"]},
                   "columns": [{"line": "pe"}]}),
        );
        assert_eq!(
            column(&table, 0),
            [
                ("equity:SIMA".into(), Some((19.0, Some("massive".into())))),
                ("equity:SIMB".into(), Some((24.5, Some("yahoo".into())))),
                ("equity:SIMC".into(), None),
            ]
        );
        let how = &table.columns[0].how;
        assert!(how.contains("; with none, details' own."), "{how}");
    }

    /// A plane of no rows, a `details` read refused as `0` says.
    struct Unprofiled(fn(&Get) -> ReadError);

    #[async_trait::async_trait]
    impl HistoryPlane for Unprofiled {
        async fn get(
            &self,
            g: &Get,
            _: &Policy,
            _: i64,
        ) -> Result<Result<Answer, Miss>, ReadError> {
            match g.product {
                DataProduct::Details => Err(self.0(g)),
                product => Ok(Ok(Answer {
                    product,
                    parts: Vec::new(),
                    missing: Vec::new(),
                })),
            }
        }
    }

    /// A replayed year's P/E, which `details` states for now alone, is a gap
    /// of the line, not of a profile no source could have served; one its
    /// vendor failed says so.
    #[test]
    fn a_line_no_details_source_serves_is_its_own_gap() {
        let table = |refused| {
            let spec = json!({"universe": {"list": ["equity:SIMA"]}, "columns": [{"line": "pe"}]});
            let gaps = computed(&Unprofiled(refused), spec).gaps;
            (gaps.into_iter())
                .map(|gap| gap.need.product)
                .collect::<Vec<_>>()
        };
        let unserved = |g: &Get| ReadError::NotServed {
            product: g.product,
            class: None,
            skipped: Vec::new(),
            reason: "details is now-only on yahoo".into(),
            tried: Vec::new(),
        };
        let failed = |g: &Get| ReadError::Vendor {
            provider: provider(),
            reason: g.product.wire().into(),
            tried: Vec::new(),
        };
        assert_eq!(table(unserved), ["fundamentals"]);
        assert_eq!(table(failed), ["details", "fundamentals"]);
    }

    #[test]
    fn a_look_ahead_row_fills_nothing_as_of_before_it() {
        let knowable = day(20) + 15 * 3_600;
        let plane = lines(
            Planted::default(),
            "equity:SIMA",
            &[line("equity:SIMA", knowable, 0.4, "edgar")],
        );
        let spec = json!({"universe": {"list": ["equity:SIMA"]}, "columns": [{"line": "return_on_equity"}]});
        let dir = tempfile::tempdir().unwrap();
        let before = on(&plane, spec.clone(), knowable - 1, &[], dir.path()).unwrap();
        assert_eq!(before.rows[0].cells, [None]);
        let [gap] = &before.gaps[..] else {
            panic!("one gap: {:?}", before.gaps)
        };
        assert_eq!(
            (gap.symbol.as_deref(), gap.need.product.as_str()),
            (Some("equity:SIMA"), "fundamentals")
        );
        let then = on(&plane, spec, knowable, &[], dir.path()).unwrap();
        assert_eq!(column(&then, 0)[0].1, Some((0.4, Some("edgar".into()))));
        assert!(then.gaps.is_empty());
    }

    #[test]
    fn a_plot_is_its_output_at_the_last_closed_bar() {
        let plane = Planted::default().bars("equity:SIMA", bars(40, 100.0));
        let table = computed(
            &plane,
            json!({"universe": {"list": ["equity:SIMA"]},
                   "columns": [{"plot": "sma", "params": {"period": 5}}]}),
        );
        // The mean of bars 25 to 29's closes.
        assert_eq!(
            column(&table, 0),
            [("equity:SIMA".into(), Some((127.0, alpaca())))]
        );
        assert_eq!(table.columns[0].name, "sma");
    }

    const RSI_RS: &str = include_str!("../../taji-script/examples/rsi.rs");

    /// `spec` computed on `plane` as of [`at`] under `dir`, `desk` holding
    /// `mine@1` and `mine@2`.
    fn on_desk(plane: &dyn HistoryPlane, spec: Value, desk: DeskId, dir: &Path) -> Table {
        let host = IndicatorHost::of(defs::DEFS);
        for n in [1, 2] {
            (host.customs).insert(
                Some(desk),
                crate::indicators::tests::version("mine", n, RSI_RS),
            );
        }
        compute(
            self::spec(spec),
            at(),
            &Context {
                desk,
                dir,
                host: &host,
                lane: Lane::shared(),
                hub: plane,
                lists: &[],
                world: &World::default(),
                now: at() + 30 * 86_400,
                progress: &|_, _| true,
            },
        )
        .expect("computes")
    }

    #[test]
    fn heavy_a_plot_over_a_desk_custom_stores_its_exact_version_as_origin_and_a_built_in_none() {
        let plane = Planted::default().bars("equity:SIMA", bars(40, 100.0));
        let dir = tempfile::tempdir().unwrap();
        let spec = json!({"universe": {"list": ["equity:SIMA"]},
                          "columns": [{"plot": "mine", "output": "rsi"},
                                      {"plot": "mine@1", "as": "pinned"},
                                      {"plot": "sma", "params": {"period": 5}}]});
        let table = on_desk(&plane, spec, DeskId::new(), dir.path());
        std::fs::create_dir_all(dir.path().join(TABLES)).unwrap();
        table.store(dir.path()).unwrap();
        let stored = study::runs::stored(dir.path(), table.id.parse().unwrap()).expect("stored");
        let origins: Vec<Option<Sourced>> =
            stored.columns.iter().map(|c| c.origin.clone()).collect();
        assert_eq!(
            origins,
            [
                Some(Sourced::yours("mine@2".into())),
                Some(Sourced::yours("mine@1".into())),
                None
            ]
        );
        assert!(
            origins[0]
                .as_ref()
                .is_some_and(|o| o.badge.is_none() && o.lead.is_none() && o.said.is_none())
        );

        // A table stored before origins loads as it was, each column's null.
        let path = dir.path().join(TABLES).join(format!("{}.json", table.id));
        let mut body: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        for column in body["columns"].as_array_mut().unwrap() {
            column.as_object_mut().unwrap().remove("origin");
        }
        std::fs::write(&path, body.to_string()).unwrap();
        let older = study::runs::stored(dir.path(), table.id.parse().unwrap()).expect("loads");
        assert!(older.columns.iter().all(|c| c.origin.is_none()));
        assert_eq!(older.rows, table.rows);
    }

    #[test]
    fn heavy_the_tables_read_fills_a_yours_columns_badge_off_the_desks_studies() {
        let plane = Planted::default().bars("equity:SIMA", bars(40, 100.0));
        let dir = tempfile::tempdir().unwrap();
        let spec = json!({"universe": {"list": ["equity:SIMA"]},
                          "columns": [{"plot": "mine@2"}, {"plot": "sma", "params": {"period": 5}}]});
        let desk = DeskId::new();
        let table = on_desk(&plane, spec, desk, dir.path());
        std::fs::create_dir_all(dir.path().join(TABLES)).unwrap();
        table.store(dir.path()).unwrap();
        let read = |dir: &Path| {
            let mut tables = study::runs::tables(dir).0;
            assert_eq!(
                badged(&mut tables, dir, desk),
                [crate::wire::Served::Desk(desk, "mine@2".into())]
            );
            let [table] = &tables[..] else {
                panic!("one table")
            };
            assert!(table.columns[1].origin.is_none());
            table.columns[0].origin.clone().expect("yours")
        };
        let untested = read(dir.path());
        assert_eq!(
            untested.badge.as_ref().map(|b| b.text.as_str()),
            Some(crate::badge::UNTESTED)
        );
        assert_eq!(
            untested.said.as_deref(),
            Some("Read mine@2, written on this desk: untested")
        );
        assert_eq!(
            untested.lead.as_deref(),
            Some("Read mine@2, written on this desk: ")
        );

        let on = |name: &str| crate::badge::tests::trigger(crate::badge::tests::rsi(name));
        crate::badge::tests::stored(dir.path(), "s1", 100, "done", on("mine@2"), &["2 of 3"]);
        let tested = read(dir.path());
        let badge = tested.badge.expect("filled");
        assert!(badge.tested);
        assert_eq!(badge.study.as_deref(), Some("s1"));
        assert_eq!(
            tested.said,
            Some(format!("{}{}", tested.lead.as_deref().unwrap(), badge.text))
        );
    }

    /// `toy-v3.levels`, registered once: a written plugin's product, its
    /// rows a knowable instant, a time and a `score`.
    fn written_levels() {
        use arrow::datatypes::{DataType, Field, Schema};
        static LEVELS: std::sync::OnceLock<DataProduct> = std::sync::OnceLock::new();
        LEVELS.get_or_init(|| {
            let schema = std::sync::Arc::new(Schema::new(vec![
                Field::new("knowable_utc", DataType::Int64, false),
                Field::new("ts_utc", DataType::Int64, false),
                Field::new("score", DataType::Float64, true),
            ]));
            crate::plugin::declare_product_words("toy-v3.levels", Vec::new());
            DataProduct::register("toy-v3.levels", "Toy levels.", &[], schema).expect("registers")
        });
    }

    /// A fold over a written plugin's product stores the version seated as
    /// it computed and the hosts it reached as its origin, by
    /// `Registry::written` through the world; its read wears the badge of the
    /// product column it folds, a count none, and serves that version, never
    /// a Desk custom.
    #[test]
    fn a_fold_over_a_written_product_wears_its_version_hosts_and_columns_badge() {
        written_levels();
        let reach = "Reaches a.example.com. New in toy-v3@2: a.example.com.";
        let world = World {
            written: vec![crate::plugin::readiness::Writing {
                product: "toy-v3.levels".into(),
                name: "toy-v3@2".into(),
                reach: Some(reach.into()),
                checking: None,
                unlinked: None,
            }],
            ..World::default()
        };
        let dir = tempfile::tempdir().unwrap();
        let host = IndicatorHost::of(defs::DEFS);
        let spec = json!({"universe": {"list": ["equity:SIMA"]},
                          "columns": [{"fold": "last", "product": "toy-v3.levels", "column": "score",
                                       "last": 1, "as": "score"},
                                      {"fold": "count", "product": "toy-v3.levels", "last": 3, "as": "n"},
                                      {"fold": "count", "product": "earnings", "last": 4, "as": "reports"}]});
        let table = compute(
            self::spec(spec),
            at(),
            &Context {
                desk: DeskId::new(),
                dir: dir.path(),
                host: &host,
                lane: Lane::shared(),
                hub: &Planted::default(),
                lists: &[],
                world: &world,
                now: at() + 30 * 86_400,
                progress: &|_, _| true,
            },
        )
        .expect("computes");
        let written = Sourced::written("toy-v3@2".into(), Some(reach.into()));
        let origins: Vec<Option<&Sourced>> =
            table.columns.iter().map(|c| c.origin.as_ref()).collect();
        assert_eq!(origins, [Some(&written), Some(&written), None]);
        assert_eq!(table.written("score"), Some(&written));
        assert_eq!(
            (table.custom("score"), table.written("reports")),
            (None, None)
        );

        std::fs::create_dir_all(dir.path().join(TABLES)).unwrap();
        table.store(dir.path()).unwrap();
        let served = crate::wire::Served::Written {
            name: "toy-v3@2".into(),
            reach: Some(reach.into()),
        };
        let read = |dir: &Path| {
            let mut tables = study::runs::tables(dir).0;
            assert_eq!(
                badged(&mut tables, dir, DeskId::new()),
                [served.clone(), served.clone()]
            );
            let [table] = &tables[..] else {
                panic!("one table")
            };
            (table.written("score").cloned(), table.written("n").cloned())
        };
        let (score, n) = read(dir.path());
        let score = score.expect("written");
        assert_eq!(
            (
                score.badge.map(|b| b.text),
                score.said.as_deref(),
                score.reach.as_deref()
            ),
            (
                Some(crate::badge::UNTESTED.to_owned()),
                Some("Read toy-v3@2, written on this machine: untested"),
                Some(reach)
            )
        );
        assert_eq!(n.as_ref(), Some(&written), "a count folds no column");

        crate::badge::tests::stored(
            dir.path(),
            "s1",
            100,
            "done",
            json!({"product": "toy-v3.levels", "where": {"score": {"above": 0}},
                   "symbols": ["equity:SIMA"]}),
            &["1 of 2"],
        );
        let (score, _) = read(dir.path());
        let score = score.expect("written");
        let badge = score.badge.expect("filled");
        assert_eq!(badge.study.as_deref(), Some("s1"));
        assert_eq!(
            score.said,
            Some(format!(
                "Read toy-v3@2, written on this machine: {}",
                badge.text
            ))
        );
    }

    fn earning(i: i64, knowable: i64, surprise: f64) -> earnings::Row {
        earnings::Row {
            symbol: "SIMA".into(),
            item: "equity:SIMA".into(),
            knowable_utc: knowable,
            report_date: chrono::DateTime::from_timestamp(knowable, 0).map(|t| t.date_naive()),
            fiscal_year: Some(2_000 + i),
            eps_surprise_pct: dec(surprise),
            ..Default::default()
        }
    }

    /// SIMA's five reports by the instant and one after it; SIMB has none.
    fn reporting() -> Planted {
        let surprises = [1.0, -1.0, 2.0, 3.0, -2.0];
        let mut rows: Vec<_> = (surprises.iter().enumerate())
            .map(|(i, &s)| earning(i as i64, day(5 + 5 * i), s))
            .collect();
        rows.push(earning(9, at() + 3_600, 5.0));
        Planted::default()
            .bars("equity:SIMA", bars(40, 100.0))
            .bars("equity:SIMB", bars(40, 50.0))
            .rows(
                DataProduct::Earnings,
                "equity:SIMA",
                earnings::to_batch(&rows).unwrap(),
            )
    }

    #[test]
    fn a_fold_counts_and_means_the_last_rows_where_passes() {
        let plane = reporting();
        let table = computed(
            &plane,
            json!({"universe": {"list": ["equity:SIMA", "equity:SIMB"]}, "columns": [
                {"fold": "count", "product": "earnings", "where": {"eps_surprise_pct": {"above": 0}},
                 "last": 4, "as": "beats"},
                {"fold": "mean", "product": "earnings", "column": "eps_surprise_pct", "last": 4},
            ]}),
        );
        // The last four by the instant: -1, 2, 3, -2.
        assert_eq!(
            column(&table, 0),
            [
                ("equity:SIMA".into(), Some((2.0, alpaca()))),
                ("equity:SIMB".into(), None)
            ]
        );
        assert_eq!(column(&table, 1)[0].1, Some((0.5, alpaca())));
        assert_eq!(table.rows[0].cells[0].as_ref().unwrap().at_utc, day(25));
        assert_eq!(table.columns[1].name, "mean_eps_surprise_pct");
        let [gap] = &table.gaps[..] else {
            panic!("one gap: {:?}", table.gaps)
        };
        assert_eq!(
            (gap.symbol.as_deref(), gap.need.product.as_str()),
            (Some("equity:SIMB"), "earnings")
        );
        assert!(table.asked_at(&plane));
    }

    #[test]
    fn a_fold_over_fundamentals_keeps_the_period_it_names() {
        let income = |knowable: i64, period: Period, value: f64| fundamentals::Row {
            kind: Some(FundamentalKind::Income),
            period: Some(period),
            line: Some(Line::NetIncome),
            unit: Some(Unit::USD),
            ..line("equity:SIMA", knowable, value, "edgar")
        };
        // Annual 5, -1, 4 and, filed between them, quarterly losses.
        let rows = [
            income(day(2), Period::Annual, 5.0),
            income(day(5), Period::Quarterly, -2.0),
            income(day(12), Period::Annual, -1.0),
            income(day(15), Period::Quarterly, -3.0),
            income(day(22), Period::Annual, 4.0),
            income(day(25), Period::Quarterly, -1.0),
        ];
        let plane = lines(Planted::default(), "equity:SIMA", &rows);
        let fold = |period: Option<&str>| {
            json!({"fold": "count", "product": "fundamentals", "line": "consolidated_net_income_loss",
                   "period": period, "where": {"value": {"above": 0}}, "last": 3})
        };
        let spec = |period: Option<&str>, name: &str| {
            let mut column = fold(period);
            column["as"] = json!(name);
            column
        };
        let table = computed(
            &plane,
            json!({"universe": {"list": ["equity:SIMA"]},
                   "columns": [spec(Some("annual"), "annual"), spec(None, "any")]}),
        );
        // The last three annual rows hold two profits; of any period, one.
        assert_eq!(column(&table, 0)[0].1, Some((2.0, Some("edgar".into()))));
        assert_eq!(column(&table, 1)[0].1, Some((1.0, Some("edgar".into()))));
        assert!(
            table.columns[0]
                .how
                .contains("last 3 annual fundamentals rows of"),
            "{}",
            table.columns[0].how
        );
        let dir = tempfile::tempdir().unwrap();
        let why = on(
            &plane,
            json!({"universe": {"list": ["equity:SIMA"]}, "columns": [spec(Some("yearly"), "x")]}),
            at(),
            &[],
            dir.path(),
        )
        .unwrap_err();
        assert!(why.starts_with("no period yearly: annual, "), "{why}");
    }

    #[test]
    fn a_fold_over_fundamentals_names_the_providers_that_are_not_point_in_time() {
        let plane = lines(
            Planted::default(),
            "equity:SIMA",
            &[
                line("equity:SIMA", day(10), 0.2, "edgar"),
                line("equity:SIMA", day(12), 0.3, "alpaca"),
            ],
        );
        let table = computed(
            &plane,
            json!({"universe": {"list": ["equity:SIMA"]}, "columns": [
                {"fold": "mean", "product": "fundamentals", "line": "return_on_equity",
                 "column": "value", "last": 2},
                {"fold": "count", "product": "earnings", "last": 2},
            ]}),
        );
        assert!(
            table.columns[0]
                .how
                .ends_with("Not point-in-time: fundamentals rows from alpaca."),
            "{}",
            table.columns[0].how
        );
        assert!(!table.columns[1].how.contains("Not point-in-time"));
    }

    #[test]
    fn an_implied_move_is_priced_after_each_rows_next_earnings() {
        let ns = |utc: i64| utc * 1_000_000_000;
        let date = |utc: i64| chrono::DateTime::from_timestamp(utc, 0).map(|t| t.date_naive());
        let details = |item: &str, knowable: i64, next: i64| {
            details::to_batch(&[details::Row {
                symbol: item.split(':').next_back().unwrap().into(),
                item: item.into(),
                knowable_utc: knowable,
                next_earnings: date(next),
                ..Default::default()
            }])
            .unwrap()
        };
        let moved = statistics::to_batch(&[statistics::Row {
            symbol: "SIMA".into(),
            ts_event: ns(day(29)),
            ts_init: ns(day(29)),
            stat: Some(Stat::ImpliedMove),
            price: dec(0.06),
            ..Default::default()
        }])
        .unwrap();
        // SIMA reports in three days; SIMB's date has passed; SIMC's details
        // were known only after the instant.
        let plane = Planted::default()
            .rows(
                DataProduct::Details,
                "equity:SIMA",
                details("equity:SIMA", day(20), day(33)),
            )
            .rows(DataProduct::Statistics, "equity:SIMA", moved)
            .rows(
                DataProduct::Details,
                "equity:SIMB",
                details("equity:SIMB", day(20), day(10)),
            )
            .rows(
                DataProduct::Details,
                "equity:SIMC",
                details("equity:SIMC", at() + 60, day(33)),
            );
        let table = computed(
            &plane,
            json!({"universe": {"list": ["equity:SIMA", "equity:SIMB", "equity:SIMC"]},
                   "columns": [{"statistic": "implied_move", "after": "next_earnings"}]}),
        );
        assert_eq!(
            column(&table, 0),
            [
                ("equity:SIMA".into(), Some((0.06, alpaca()))),
                ("equity:SIMB".into(), None),
                ("equity:SIMC".into(), None),
            ]
        );
        let after: Vec<(String, Option<String>)> = (plane.asked().iter())
            .filter(|g| g.product == DataProduct::Statistics)
            .map(|g| (g.symbols[0].to_string(), g.words.get("after").cloned()))
            .collect();
        let day33 = date(day(33)).unwrap().to_string();
        assert_eq!(after, [("equity:SIMA".to_owned(), Some(day33))]);
        let gaps: Vec<(&str, &str)> = (table.gaps.iter())
            .map(|g| (g.symbol.as_deref().unwrap(), g.need.product.as_str()))
            .collect();
        assert_eq!(
            gaps,
            [("equity:SIMB", "details"), ("equity:SIMC", "details")]
        );
        assert!(
            table.gaps[0].why.contains("past next_earnings"),
            "{}",
            table.gaps[0].why
        );
        assert!(table.asked_at(&plane));
        let dir = tempfile::tempdir().unwrap();
        let why = on(
            &plane,
            json!({"universe": {"list": ["equity:SIMA"]},
                   "columns": [{"statistic": "iv", "after": "next_earnings"}]}),
            at(),
            &[],
            dir.path(),
        )
        .unwrap_err();
        assert_eq!(why, "iv: after prices implied_move alone");
    }

    #[test]
    fn a_study_column_reads_its_field_off_each_symbols_study_as_of_the_instant() {
        let plane = reporting();
        let study = json!({"events": {"product": "earnings"}, "horizons": [1]});
        let table = computed(
            &plane,
            json!({"universe": {"list": ["equity:SIMA"]}, "columns": [
                {"study": study, "field": "events"},
                {"study": study, "field": "median_abs", "as": "reaction"},
            ]}),
        );
        // The report after the instant is no event.
        assert_eq!(
            column(&table, 0),
            [("equity:SIMA".into(), Some((5.0, None)))]
        );
        assert_eq!(table.rows[0].cells[1], None, "under the floor");
        let [gap] = &table.gaps[..] else {
            panic!("one gap: {:?}", table.gaps)
        };
        assert!(gap.why.starts_with("insufficient"), "{}", gap.why);
        assert!(table.asked_at(&plane));
        assert!(
            (table.assumed.iter()).any(|a| a.param == "reaction.measure"),
            "{:?}",
            table.assumed
        );
        let listed = json!({"universe": {"list": ["equity:SIMA"]}, "columns": [
            {"study": {"events": {"product": "earnings", "symbols": ["equity:SIMA"]}}, "field": "n"}]});
        let dir = tempfile::tempdir().unwrap();
        let why = on(&plane, listed, at(), &[], dir.path()).unwrap_err();
        assert!(why.contains("its events name none"), "{why}");
    }

    #[test]
    fn where_keeps_the_rows_its_tests_or_its_trigger_pass() {
        // SIMC's bars are not served: a gap, never one the filter left out.
        let plane = Planted::default()
            .bars("equity:SIMA", bars(40, 100.0))
            .bars("equity:SIMB", bars(40, 50.0));
        let universe = json!({"list": ["equity:SIMA", "equity:SIMB", "equity:SIMC"]});
        let tested = computed(
            &plane,
            json!({"universe": universe, "columns": ["last"], "where": {"last": {"above": 100}}}),
        );
        let kept: Vec<&str> = tested.rows.iter().map(|r| r.symbol.as_str()).collect();
        assert_eq!(kept, ["equity:SIMA"]);
        assert_eq!(tested.filtered, 1);
        let trigger =
            json!({"symbol": "equity:SIMA", "when": "above", "price": 100, "session": "regular"});
        let fired = computed(
            &plane,
            json!({"universe": universe, "columns": ["last"], "where": {"trigger": trigger}}),
        );
        let kept: Vec<&str> = fired.rows.iter().map(|r| r.symbol.as_str()).collect();
        assert_eq!(kept, ["equity:SIMA"]);
        assert_eq!(fired.filtered, 1);
        let dir = tempfile::tempdir().unwrap();
        let unknown =
            json!({"universe": universe, "columns": ["last"], "where": {"pe": {"above": 1}}});
        assert!(
            on(&plane, unknown, at(), &[], dir.path())
                .unwrap_err()
                .contains("no column")
        );
        // One row is its own latest: eq_latest would pass every row.
        let latest = json!({"universe": universe, "columns": ["last"], "where": {"last": {"eq_latest": true}}});
        let refused = on(&plane, latest, at(), &[], dir.path()).unwrap_err();
        assert!(refused.contains("where last: eq_latest"), "{refused}");
    }

    #[test]
    fn the_universe_is_a_watchlist_a_hotlist_constituents_or_a_reads_items() {
        let ranked = |rank: i64, symbol: &str| screener::Row {
            rank,
            symbol: symbol.into(),
            item: format!("equity:{symbol}"),
            knowable_utc: at() - 60,
            ..Default::default()
        };
        let member = |symbol: &str| constituents::Row {
            symbol: symbol.into(),
            knowable_utc: at() + 86_400,
            ..Default::default()
        };
        let plane = Planted::default()
            .rows(
                DataProduct::Screener,
                "",
                screener::to_batch(&[ranked(1, "SIMB"), ranked(2, "SIMA")]).unwrap(),
            )
            .rows(
                DataProduct::Constituents,
                "index:SIMX",
                constituents::to_batch(&[member("SIMC"), member("SIMA")]).unwrap(),
            )
            .rows(
                DataProduct::Constituents,
                "equity:SIMF",
                constituents::to_batch(&[member("SIMB")]).unwrap(),
            );
        let lists = [
            ("Main".to_owned(), vec![crate::it("equity:SIMA")]),
            ("Other".to_owned(), vec![crate::it("equity:SIMC")]),
        ];
        let dir = tempfile::tempdir().unwrap();
        let rows_of = |universe: Value| {
            let table = on(
                &plane,
                json!({"universe": universe, "columns": []}),
                at(),
                &lists,
                dir.path(),
            )
            .expect("computes");
            let symbols: Vec<String> = table.rows.iter().map(|r| r.symbol.clone()).collect();
            (symbols, table)
        };
        assert_eq!(rows_of(json!({"watchlist": null})).0, ["equity:SIMA"]);
        assert_eq!(rows_of(json!({"watchlist": "Other"})).0, ["equity:SIMC"]);
        let (hot, table) = rows_of(json!({"hotlist": "volume_gainers"}));
        assert_eq!(hot, ["equity:SIMB", "equity:SIMA"]);
        assert_eq!(table.title, "Hotlist volume_gainers");
        let (members, _) = rows_of(json!({"constituents": "equity:SIMF"}));
        assert_eq!(members, ["equity:SIMB"], "a fund's");
        let (members, table) = rows_of(json!({"constituents": "index:SIMX"}));
        assert!(table.gaps.is_empty(), "{:?}", table.gaps);
        assert_eq!(members, ["equity:SIMC", "equity:SIMA"]);
        let today = Assumed {
            param: "universe".into(),
            value: AssumedValue::Word("members as of today".into()),
        };
        assert!(table.assumed.contains(&today), "{:?}", table.assumed);
        let read = json!([{"item": "equity:SIMB", "eps_estimate": 1.0}, {"item": "equity:SIMB"}]);
        assert_eq!(rows_of(read).0, ["equity:SIMB"]);
        // Only the constituents read goes without `at`: the product takes none.
        let asked = plane.asked();
        let unpinned: Vec<DataProduct> = (asked.iter())
            .filter(|g| g.at != Some(at()))
            .map(|g| g.product)
            .collect();
        assert_eq!(unpinned, [DataProduct::Constituents; 2]);
        let missing = on(
            &plane,
            json!({"universe": {"watchlist": "Nope"}, "columns": []}),
            at(),
            &lists,
            dir.path(),
        );
        assert_eq!(missing.unwrap_err(), "no watchlist Nope on this desk");
        // A hotlist, an index or a fund served empty is a gap naming the read.
        for (universe, why) in [
            (
                json!({"hotlist": "volume_gainers"}),
                "screener served no item",
            ),
            (
                json!({"constituents": "index:SIMY"}),
                "constituents served no symbol",
            ),
            (
                json!({"constituents": "equity:SIMG"}),
                "constituents served no symbol",
            ),
        ] {
            let spec = json!({"universe": universe, "columns": []});
            let table = on(&Planted::default(), spec, at(), &lists, dir.path()).expect("computes");
            assert!(table.rows.is_empty());
            assert_eq!(table.gaps.len(), 1, "{:?}", table.gaps);
            assert!(table.gaps[0].why.starts_with(why), "{}", table.gaps[0].why);
        }
    }

    /// `(product, class)` of each need, in order.
    fn words(needs: &[Need]) -> Vec<(&str, Option<&str>)> {
        (needs.iter())
            .map(|n| (n.product.as_str(), n.class.as_deref()))
            .collect()
    }

    /// The needs of a table over `universe` with `columns`.
    fn needs_of(universe: Value, columns: Value) -> Vec<Need> {
        needs(&spec(json!({"universe": universe, "columns": columns})))
    }

    #[test]
    fn a_lists_needs_are_its_columns_on_each_class_it_lists() {
        let found = needs_of(
            json!({"list": ["equity:SIMA", "future:ESZ25"]}),
            json!(["last", {"line": "return_on_equity"}]),
        );
        assert_eq!(
            words(&found),
            [
                ("bars", Some("equity")),
                ("fundamentals", Some("equity")),
                ("bars", Some("future")),
                ("fundamentals", Some("future")),
            ]
        );
    }

    #[test]
    fn a_hotlists_needs_are_its_screener_and_its_columns_on_equity() {
        let found = needs_of(json!({"hotlist": "volume_gainers"}), json!(["last"]));
        assert_eq!(
            words(&found),
            [("screener", Some("equity")), ("bars", Some("equity"))]
        );
    }

    #[test]
    fn constituents_needs_are_the_index_read_and_its_columns_on_equity() {
        let found = needs_of(
            json!({"constituents": "index:SIMX"}),
            json!([{"fold": "count", "product": "earnings", "last": 4}]),
        );
        assert_eq!(
            words(&found),
            [
                ("constituents", Some("index")),
                ("earnings", Some("equity"))
            ]
        );
    }

    #[test]
    fn a_watchlists_needs_are_its_columns_on_no_class_it_knows() {
        let found = needs_of(
            json!({"watchlist": null}),
            json!(["last", {"plot": "sma"}, {"statistic": "iv_rank"}]),
        );
        assert_eq!(words(&found), [("bars", None), ("statistics", None)]);
    }

    #[test]
    fn a_reads_needs_are_its_columns_on_the_class_of_each_item_it_names() {
        let rows =
            json!([{"item": "equity:SIMB"}, {"item": "future:ESZ25"}, {"item": "equity:SIMA"}]);
        let found = needs_of(rows, json!(["last"]));
        assert_eq!(
            words(&found),
            [("bars", Some("equity")), ("bars", Some("future"))]
        );
    }

    #[test]
    fn an_implied_move_after_a_report_needs_details_and_the_implied_move_of_statistics() {
        let found = needs_of(
            json!({"list": ["equity:SIMA"]}),
            json!([{"statistic": "implied_move", "after": "next_earnings"}]),
        );
        assert_eq!(
            words(&found),
            [("details", Some("equity")), ("statistics", Some("equity"))]
        );
        assert_eq!(found[1].fields, ["implied_move"]);
    }

    /// What `compute` asks the plane, as `(product, class)`, sorted and once each.
    fn read(plane: &Planted) -> Vec<(String, Option<String>)> {
        let mut read: Vec<(String, Option<String>)> = (plane.asked().iter())
            .map(|g| {
                let class = g
                    .class
                    .or_else(|| g.symbols.first().and_then(Subject::class));
                (
                    g.product.wire().to_owned(),
                    class.map(|c| c.wire().to_owned()),
                )
            })
            .collect();
        read.sort();
        read.dedup();
        read
    }

    fn needed(spec: &Spec) -> Vec<(String, Option<String>)> {
        let mut needed: Vec<_> = (needs(spec).into_iter())
            .map(|n| (n.product, n.class))
            .collect();
        needed.sort();
        needed.dedup();
        needed
    }

    /// The seam that keeps `needs` honest: it is the products and classes the
    /// compute reads, no more and no fewer.
    #[test]
    fn a_tables_needs_are_what_its_compute_reads() {
        let details = details::to_batch(&[details::Row {
            symbol: "SIMA".into(),
            item: "equity:SIMA".into(),
            knowable_utc: day(20),
            next_earnings: chrono::DateTime::from_timestamp(day(33), 0).map(|t| t.date_naive()),
            ..Default::default()
        }])
        .unwrap();
        let plane = reporting().rows(DataProduct::Details, "equity:SIMA", details);
        let study = json!({"events": {"product": "earnings"}, "horizons": [1]});
        let all = json!({"universe": {"list": ["equity:SIMA"]}, "columns": [
            "last",
            {"plot": "sma"},
            {"line": "return_on_equity"},
            {"statistic": "iv_rank"},
            {"statistic": "implied_move", "after": "next_earnings", "as": "moved"},
            {"fold": "count", "product": "earnings", "last": 4},
            {"study": study, "field": "events"},
        ]});
        let dir = tempfile::tempdir().unwrap();
        on(&plane, all.clone(), at(), &[], dir.path()).expect("computes");
        assert_eq!(read(&plane), needed(&spec(all)));

        let trigger =
            json!({"symbol": "equity:SIMA", "when": "above", "price": 100, "session": "regular"});
        let kept = json!({"universe": {"list": ["equity:SIMA"]}, "columns": [],
                          "where": {"trigger": trigger}});
        let plane = reporting();
        on(&plane, kept.clone(), at(), &[], dir.path()).expect("computes");
        assert_eq!(read(&plane), needed(&spec(kept)));
        assert_eq!(
            read(&plane),
            [("bars".to_owned(), Some("equity".to_owned()))]
        );
    }

    #[test]
    fn a_universes_needs_are_the_read_it_makes() {
        for universe in [
            json!({"hotlist": "volume_gainers"}),
            json!({"constituents": "index:SIMX"}),
            json!({"constituents": "equity:SIMF"}),
        ] {
            let plane = Planted::default();
            let table = json!({"universe": universe, "columns": []});
            let dir = tempfile::tempdir().unwrap();
            on(&plane, table.clone(), at(), &[], dir.path()).expect("computes");
            assert_eq!(read(&plane), needed(&spec(table)), "{universe}");
        }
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
        ) -> Result<Result<Answer, Miss>, ReadError> {
            Err(ReadError::Vendor {
                tried: vec![taji_brokerage::read::Tried {
                    provider: provider(),
                    why: "vendor down".into(),
                }],
                provider: provider(),
                reason: "vendor down".into(),
            })
        }
    }

    #[test]
    fn a_refused_read_is_a_null_cell_and_a_gap_naming_the_providers_tried() {
        let table = computed(
            &Refusing,
            json!({"universe": {"list": ["equity:SIMA", "equity:SIMB"]},
                   "columns": ["last", {"plot": "sma"}]}),
        );
        assert!(table.rows.iter().all(|row| row.cells == [None, None]));
        let gaps: Vec<(Option<&str>, Vec<ProviderId>)> = (table.gaps.iter())
            .map(|g| {
                (
                    g.symbol.as_deref(),
                    g.tried.iter().map(|t| t.provider).collect(),
                )
            })
            .collect();
        assert_eq!(
            gaps,
            [
                (Some("equity:SIMA"), vec![provider()]),
                (Some("equity:SIMB"), vec![provider()])
            ]
        );
    }

    #[test]
    fn a_refused_member_read_is_a_gap_naming_the_index_or_the_fund() {
        for asked in ["index:$SIMX", "equity:SIMF"] {
            let table = computed(
                &Refusing,
                json!({"universe": {"constituents": asked}, "columns": []}),
            );
            assert!(table.rows.is_empty());
            let [gap] = table.gaps.as_slice() else {
                panic!("{asked}: {:?}", table.gaps);
            };
            assert_eq!(gap.symbol.as_deref(), Some(asked));
            assert_eq!(gap.need.product, "constituents");
            assert_eq!(gap.tried[0].provider, provider(), "{:?}", gap.tried);
        }
    }

    /// Bars that stop sessions before the last the calendar closes by the
    /// instant (a live edge refused) are no `last`: a stale close is null,
    /// its gap naming the provider and the day it answered through.
    #[test]
    fn a_close_older_than_the_last_bar_closed_by_the_instant_is_null_with_a_gap() {
        let plane = (Planted::default())
            .bars("equity:SIMA", bars(25, 100.0))
            .bars("equity:SIMB", bars(40, 100.0));
        let table = computed(
            &plane,
            json!({"universe": {"list": ["equity:SIMA", "equity:SIMB"]}, "columns": ["last"]}),
        );
        assert_eq!(
            column(&table, 0),
            [
                ("equity:SIMA".into(), None),
                ("equity:SIMB".into(), Some((129.0, alpaca())))
            ]
        );
        let [gap] = table.gaps.as_slice() else {
            panic!("{:?}", table.gaps);
        };
        assert_eq!(gap.symbol.as_deref(), Some("equity:SIMA"));
        assert!(gap.why.contains(&card::date(day(24))), "{}", gap.why);
        assert!(gap.why.contains(&card::date(day(29))), "{}", gap.why);
        assert_eq!(gap.tried[0].provider, provider(), "{:?}", gap.tried);
    }

    /// A table of `a` and `b` over four symbols, `b` null on the last.
    fn planted() -> Table {
        let cell = |value: f64| {
            Some(TableCell {
                value,
                provider: None,
                at_utc: MONDAY,
            })
        };
        let row = |symbol: &str, a: f64, b: Option<f64>| TableRow {
            symbol: symbol.into(),
            cells: vec![cell(a), b.and_then(cell)],
        };
        let column = |name: &str| TableColumn {
            name: name.into(),
            label: label(name),
            unit: None,
            how: String::new(),
            origin: None,
        };
        Table {
            id: "planted".into(),
            spec: spec(json!({"universe": {"list": []}, "columns": []})),
            rank: None,
            title: String::new(),
            computed_utc: MONDAY,
            columns: vec![column("a"), column("b")],
            rows: vec![
                row("equity:S1", 1.0, Some(10.0)),
                row("equity:S2", 2.0, Some(30.0)),
                row("equity:S3", 3.0, Some(20.0)),
                row("equity:S4", 4.0, None),
            ],
            filtered: 0,
            gaps: Vec::new(),
            assumed: Vec::new(),
            due: Due::Close,
            reading: None,
        }
    }

    #[test]
    fn rank_weighs_percentiles_among_the_non_null_and_ranks_a_null_last() {
        let mut table = planted();
        let by: Rank =
            serde_json::from_value(json!({"of": "t", "weights": {"a": 1, "b": -1}})).unwrap();
        ranked(&mut table, by.clone()).expect("ranks");
        // a: 1/4, 2/4, 3/4 of four; b, low ranking high: 3/3, 1/3, 2/3 of three.
        let scores: Vec<(&str, Option<f64>)> = (table.rows.iter())
            .map(|row| (row.symbol.as_str(), row.cells[2].as_ref().map(|c| c.value)))
            .collect();
        let near = |got: Option<f64>, want: f64| got.is_some_and(|got| (got - want).abs() < 1e-12);
        let order: Vec<&str> = scores.iter().map(|(s, _)| *s).collect();
        assert_eq!(order, ["equity:S3", "equity:S1", "equity:S2", "equity:S4"]);
        assert!(near(scores[0].1, (0.75 + 2.0 / 3.0) / 2.0), "{scores:?}");
        assert!(near(scores[1].1, (0.25 + 1.0) / 2.0), "{scores:?}");
        assert!(near(scores[2].1, (0.5 + 1.0 / 3.0) / 2.0), "{scores:?}");
        assert_eq!(scores[3].1, None);
        let score = table.columns.last().unwrap();
        assert_eq!(score.name, "score");
        assert!(score.how.contains("b ×1, low ranks high"), "{}", score.how);
        assert_eq!(table.rank, Some(by));

        let mut unranked = planted();
        let none: Rank = serde_json::from_value(json!({"of": "t", "weights": {"c": 1}})).unwrap();
        assert!(
            ranked(&mut unranked, none)
                .unwrap_err()
                .contains("no column")
        );
        assert_eq!(unranked, planted());
    }
}
