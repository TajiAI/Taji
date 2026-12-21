//! A signal's badge (Evidence8): `untested`, or what the newest `done` study
//! on its Desk that names it found, off that study's first row. Only
//! a `done` study holding a card counts: a failed, cancelled or planted
//! (not yet run) one is no test. One function over the Desk's stored
//! studies ([`crate::study::runs::studies`]), so the catalog row, a table
//! pane's head and an alert's note read one badge; `GET
//! /read/desk/<id>/badge` serves it. A figure a Desk custom or a written
//! plugin computed is [`Sourced`]: its origin beside its badge, and the
//! hosts a written plugin reaches ([`reach`]). Every word a client prints is
//! here.

use std::collections::BTreeMap;
use std::path::Path;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use taji_chart_objects::DeskId;
use taji_indicators_host::{Found, IndicatorHost};
use taji_pane_layout::{Condition, Operand, ProductColumn, Trigger};

use crate::catalog::Origin;
use crate::study::card::{Card, Row};
use crate::study::events::{Compare, Equals};
use crate::study::runs::{self, RunState, StudyRun};
use crate::study::{Each, Events, Spec};
use crate::wire::{Code, Reply};

/// A signal no `done` study on its Desk names.
pub const UNTESTED: &str = "untested";
/// Leads a tested badge's text.
pub const TESTED_ON: &str = "tested on";
/// Leads a tested badge's text where the study held an event from a
/// `stated` row ([`crate::study::stat::STATED`]).
pub const STATED_ON: &str = "tested on the source's times:";
/// Says where a Desk custom's figure came from, in a fire's text and a
/// [`Sourced`]'s `said`: decision 6's words, never who typed it.
pub const WRITTEN_HERE: &str = "written on this desk";
/// Says where a written plugin's product came from, in a [`Sourced`]'s `lead`.
pub const WRITTEN_MACHINE: &str = "written on this machine";
/// Leads a [`Sourced`]'s `said`.
const READ: &str = "Read";
/// The symbols a badge names before it counts the rest.
const NAMED: usize = 3;

/// Whether a study tested a signal, and what it found.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Badge {
    /// Whether a `done` study on the Desk holding a card names it.
    pub tested: bool,
    /// `untested`, or `tested on <symbols>, <trigger words>: <lead>: <verdict>`
    /// off the newest such study's first row; `tested on the source's times:
    /// <symbols>, …` where that study held an event from a row its source
    /// stated the time of.
    pub text: String,
    /// That study's id; `null` untested.
    pub study: Option<String>,
    /// When that study ran, UTC seconds; `null` untested.
    pub at_utc: Option<i64>,
    /// `<hits> of <n>` off that row's periods; absent untested.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub short: Option<String>,
}

/// A figure a Desk custom, a written plugin or a process plugin computed:
/// which, its badge and the hosts it reaches.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Sourced {
    pub origin: Origin,
    /// The custom's `name@N`, the written plugin's `<id>@N`, or the process plugin's id.
    pub name: String,
    /// Its badge, as `badge?indicator=<name>` serves it; `null` where stored,
    /// filled at read, on a written plugin (its pane's badge is the study of
    /// any column of the product, which no `badge?` form serves), on an
    /// approval's written plugin and on a table's count of its rows, which
    /// name no column.
    pub badge: Option<Badge>,
    /// `Read <name>, written on this desk: `, what a client draws before the
    /// badge; `null` where `badge` is, but a written plugin's, `Read <id>@N,
    /// written on this machine: `, and a process plugin's, `Read <id>: `.
    pub lead: Option<String>,
    /// `lead` and the badge's text, a written plugin's without a badge `lead`
    /// and `reach`, a process plugin's `lead` and `computed by <id>, not a
    /// Taji study`; `null` where `lead` is.
    pub said: Option<String>,
    /// The written plugin's hosts: `Reaches <h1>, <h2>.`, then `New in
    /// <id>@N: <added>.` until its next seat; `null` for a Desk custom and a
    /// plugin that reaches no host.
    pub reach: Option<String>,
}

impl Sourced {
    /// The Desk custom `name` (`name@N`), its badge not yet read.
    #[must_use]
    pub fn yours(name: String) -> Self {
        Self {
            origin: Origin::Yours,
            name,
            badge: None,
            lead: None,
            said: None,
            reach: None,
        }
    }

    /// The Desk custom `name` (`name@N`) a study read: no badge, `said` its
    /// `lead`, stopped.
    #[must_use]
    pub fn custom(name: String) -> Self {
        let lead = format!("{READ} {name}, {WRITTEN_HERE}: ");
        Self {
            said: Some(lead.trim_end_matches(": ").to_owned()),
            lead: Some(lead),
            ..Self::yours(name)
        }
    }

    /// The process plugin `id` whose node or Desk summary key a read held:
    /// no badge, `said` its `lead` and C6's words. `shipped` with this build,
    /// it is `Taji`'s by origin, as the catalog has it.
    #[must_use]
    pub fn plugin(id: String, shipped: bool) -> Self {
        let lead = format!("{READ} {id}: ");
        let said = format!("{lead}computed by {id}, not a Taji study");
        Self {
            origin: if shipped {
                Origin::Taji
            } else {
                Origin::Plugin
            },
            name: id,
            badge: None,
            lead: Some(lead),
            said: Some(said),
            reach: None,
        }
    }

    /// The written plugin version `name` (`<id>@N`) that served a read, its
    /// hosts `reach`: no badge, since the read names no column; `said` its
    /// `lead` and `reach` (the sentence's own stop left to the client), or
    /// the `lead` alone, stopped, where it reaches no host.
    #[must_use]
    pub fn written(name: String, reach: Option<String>) -> Self {
        let lead = format!("{READ} {name}, {WRITTEN_MACHINE}: ");
        let said = match &reach {
            Some(reach) => format!("{lead}{}", reach.trim_end_matches('.')),
            None => lead.trim_end_matches(": ").to_string(),
        };
        Self {
            origin: Origin::Yours,
            name,
            badge: None,
            lead: Some(lead),
            said: Some(said),
            reach,
        }
    }

    /// Fills its badge, `lead` and `said` off `studies`, as [`badge`] reads them.
    pub fn read(&mut self, studies: &[(i64, StudyRun)]) {
        let badge = badge(studies, &Signal::Custom(self.name.clone()));
        self.lead = Some(format!("{READ} {}, {WRITTEN_HERE}: ", self.name));
        self.tested(badge);
    }

    /// Wears `badge`, the one of the column its figure is: `said` its `lead`
    /// and the badge's text.
    pub fn tested(&mut self, badge: Badge) {
        self.said = Some(format!(
            "{}{}",
            self.lead.as_deref().unwrap_or_default(),
            badge.text
        ));
        self.badge = Some(badge);
    }
}

/// The hosts a written plugin version `name` (`<id>@N`) reaches, the
/// kernel's sentence: `Reaches <h1>, <h2>.`, then `New in <name>: <added>.`
/// while its seat's `added` holds any; `None` for no host.
#[must_use]
pub fn reach(name: &str, hosts: &[String], added: &[String]) -> Option<String> {
    if hosts.is_empty() {
        return None;
    }
    let reaches = format!("Reaches {}.", hosts.join(", "));
    Some(match added {
        [] => reaches,
        added => format!("{reaches} New in {name}: {}.", added.join(", ")),
    })
}

/// What a badge is of.
#[derive(Debug, Clone, PartialEq)]
pub enum Signal {
    /// A built-in, or an installed plugin's script or layer: its bare name,
    /// matched ignoring any pin.
    Indicator(String),
    /// A Desk custom: its `name@N`, matched exactly, every edit new code.
    Custom(String),
    /// A product's column, matched by name, column and words.
    Product(ProductColumn),
    /// A written plugin's product, by name: a study reading it on any column.
    Written(String),
    /// A stored table, by id: a rank study on it, or a study of any of
    /// `columns`, the signals its columns' own badges are of ([`crate::table::Table::signal`]).
    Table { id: String, columns: Vec<Signal> },
}

/// `signal`'s badge among `studies` (`(at_utc, run)`, as
/// [`runs::studies`] reads them): the newest `done` one naming it.
#[must_use]
pub fn badge<'a>(studies: impl IntoIterator<Item = &'a (i64, StudyRun)>, signal: &Signal) -> Badge {
    newest(studies.into_iter(), signal).unwrap_or_else(untested)
}

/// [`badge`] of the newest study testing `own`, a watch's trigger, itself
/// (the same `when` on the same operands and params); else `signal`'s
/// badge, so it never claims another condition's test.
#[must_use]
pub fn badge_on(studies: &[(i64, StudyRun)], signal: &Signal, own: &Trigger) -> Badge {
    let same = studies
        .iter()
        .filter(|(_, run)| match run.spec.as_ref().map(|s| &s.events) {
            Some(Events::Trigger { trigger, .. }) => same_condition(trigger, own),
            _ => false,
        });
    newest(same, signal).unwrap_or_else(|| badge(studies, signal))
}

fn untested() -> Badge {
    Badge {
        tested: false,
        text: UNTESTED.to_owned(),
        study: None,
        at_utc: None,
        short: None,
    }
}

fn newest<'a>(
    studies: impl Iterator<Item = &'a (i64, StudyRun)>,
    signal: &Signal,
) -> Option<Badge> {
    let (at, run, spec, card, row) = studies
        .filter(|(_, run)| run.state == RunState::Done)
        .filter_map(|(at, run)| Some((at, run, run.spec.as_ref()?)))
        .filter(|(.., spec)| names(spec, signal))
        .filter_map(|(at, run, spec)| {
            let card = run.card.as_ref()?;
            Some((*at, run, spec, card, card.rows.first()?))
        })
        .max_by(|a, b| (a.0, &a.1.id).cmp(&(b.0, &b.1.id)))?;
    Some(Badge {
        tested: true,
        text: text(spec, card, row),
        study: Some(run.id.clone()),
        at_utc: Some(at),
        short: Some(format!("{} of {}", row.scored.all.hits, row.scored.all.n)),
    })
}

/// Whether two triggers' conditions test one thing: each `when` and each
/// operand alike, a plot's legend title aside.
fn same_condition(a: &Trigger, b: &Trigger) -> bool {
    let (
        Trigger::Level {
            condition: a,
            and: a_and,
            ..
        },
        Trigger::Level {
            condition: b,
            and: b_and,
            ..
        },
    ) = (a, b)
    else {
        return false;
    };
    let (a, b): (Vec<_>, Vec<_>) = (
        std::iter::once(a).chain(a_and).collect(),
        std::iter::once(b).chain(b_and).collect(),
    );
    a.len() == b.len()
        && a.iter().zip(&b).all(|(a, b)| {
            a.when() == b.when()
                && (a.operands().into_iter())
                    .zip(b.operands())
                    .all(|pair| match pair {
                        (Some(a), Some(b)) => same_operand(a, b),
                        (a, b) => a.is_none() && b.is_none(),
                    })
        })
}

fn same_operand(a: &Operand, b: &Operand) -> bool {
    match (a, b) {
        (Operand::Indicator { indicator: a }, Operand::Indicator { indicator: b }) => {
            (&a.name, &a.params, &a.plot) == (&b.name, &b.params, &b.plot)
        }
        _ => a == b,
    }
}

/// `tested on <symbols>, <trigger words>: <lead>: <verdict>`, led by
/// [`STATED_ON`] where `card` is stated.
fn text(spec: &Spec, card: &Card, row: &Row) -> String {
    let symbols = &card.symbols;
    let mut on: Vec<String> = symbols.iter().take(NAMED).cloned().collect();
    if symbols.len() > NAMED {
        on.push(format!("and {} more", symbols.len() - NAMED));
    }
    let tested = if card.stated.is_some() {
        STATED_ON
    } else {
        TESTED_ON
    };
    format!(
        "{tested} {}, {}: {}: {}",
        on.join(", "),
        words(&spec.events),
        row.scored.lead,
        row.scored.verdict
    )
}

/// What a study's events are, in words: a trigger's conditions, a product's
/// tests, a ranking's picks.
fn words(events: &Events) -> String {
    match events {
        Events::Trigger { trigger, .. } => match &**trigger {
            Trigger::Level { condition, and, .. } => (std::iter::once(condition).chain(and))
                .map(Condition::words)
                .collect::<Vec<_>>()
                .join(" and "),
            Trigger::Instant { .. } => "Time alert".to_owned(),
        },
        Events::List { .. } => "listed events".to_owned(),
        Events::Product {
            product, filter, ..
        } => {
            let tests: Vec<String> = (filter.iter())
                .map(|(column, compare)| format!("{column} {}", compared(compare)))
                .collect();
            match tests.is_empty() {
                true => format!("{product} rows"),
                false => format!("{product} rows where {}", tests.join(" and ")),
            }
        }
        Events::Rank(ranked) => {
            let each = match ranked.each {
                Each::Week => "week",
                Each::Month => "month",
                Each::Quarter => "quarter",
                Each::Year => "year",
            };
            format!("top {} each {each}", ranked.top)
        }
    }
}

/// A column's test in words: `is 5`, `above 0 and below 1`.
fn compared(compare: &Compare) -> String {
    let mut out = Vec::new();
    match &compare.eq {
        Some(Equals::Text(text)) => out.push(format!("is {text}")),
        Some(Equals::Num(num)) => out.push(format!("is {num}")),
        Some(Equals::Bool(flag)) => out.push(format!("is {flag}")),
        None => {}
    }
    out.extend(compare.above.map(|above| format!("above {above}")));
    out.extend(compare.below.map(|below| format!("below {below}")));
    out.extend(
        compare
            .like_latest
            .map(|like| format!("within {}% of the latest", like.within * 100.0)),
    );
    if compare.eq_latest {
        out.push("is the latest".to_owned());
    }
    out.join(" and ")
}

/// Whether `spec`'s events name `signal`: an operand of its trigger, an
/// `Events::Product` test on the column, or on the product, a ranking of
/// the table or what names one of its columns.
fn names(spec: &Spec, signal: &Signal) -> bool {
    match (&spec.events, signal) {
        (events, Signal::Table { id, columns }) => {
            matches!(events, Events::Rank(ranked) if ranked.rank == *id)
                || columns.iter().any(|column| names(spec, column))
        }
        (Events::Product { product, .. }, Signal::Written(name)) => product == name,
        (
            Events::Product {
                product, filter, ..
            },
            Signal::Product(column),
        ) => {
            filter.contains_key(&column.column)
                && same_column(
                    &ProductColumn {
                        name: product.clone(),
                        column: column.column.clone(),
                        words: BTreeMap::new(),
                        label: None,
                    },
                    column,
                )
        }
        (Events::Trigger { trigger, .. }, _) => {
            (trigger.operands()).any(|operand| operand_names(operand, signal))
        }
        _ => false,
    }
}

fn operand_names(operand: &Operand, signal: &Signal) -> bool {
    match (operand, signal) {
        (Operand::Indicator { indicator }, Signal::Indicator(name)) => {
            bare(&indicator.name) == name
        }
        (Operand::Indicator { indicator }, Signal::Custom(name)) => indicator.name == *name,
        (Operand::Product { product }, Signal::Product(column)) => same_column(product, column),
        (Operand::Product { product }, Signal::Written(name)) => product.name == *name,
        _ => false,
    }
}

/// A name without its pin: `rsi@1` is `rsi`.
fn bare(name: &str) -> &str {
    name.split_once('@').map_or(name, |(name, _)| name)
}

/// Whether `a` and `b` are one column: of one product and column, their
/// words as an add holds them ([`crate::indicators::canonical_words`]), a
/// study's posted words included.
fn same_column(a: &ProductColumn, b: &ProductColumn) -> bool {
    // As a query spells a word, so `5`, `5.0` and `"5"` are one word.
    let spelled = |column: &ProductColumn| -> BTreeMap<String, String> {
        (crate::indicators::canonical_words(&column.name, &column.words).into_iter())
            .map(|(w, v)| {
                let word = match v {
                    Value::String(word) => word,
                    Value::Number(n) => n.as_f64().map_or_else(|| n.to_string(), |n| n.to_string()),
                    other => other.to_string(),
                };
                (w, word)
            })
            .collect()
    };
    (&a.name, &a.column, spelled(a)) == (&b.name, &b.column, spelled(b))
}

/// `GET /read/desk/<id>/badge?<query>` on `desk`, its studies and tables
/// under `dir`.
#[must_use]
pub fn read(query: &str, host: &IndicatorHost, desk: DeskId, dir: Option<&Path>) -> Reply {
    match signal(query, host, desk, dir) {
        Ok(signal) => {
            let studies = dir.map(runs::studies).unwrap_or_default();
            Reply::of(200, &badge(&studies, &signal))
        }
        Err(refused) => refused,
    }
}

/// The one signal `query` names: `indicator=`, `product=&column=` with the
/// product's words, or `table=`.
fn signal(
    query: &str,
    host: &IndicatorHost,
    desk: DeskId,
    dir: Option<&Path>,
) -> Result<Signal, Reply> {
    let bad = |reason: String| Reply::refusal(Code::BadAsk, reason);
    let mut words: BTreeMap<String, String> = BTreeMap::new();
    for pair in query.split('&').filter(|pair| !pair.is_empty()) {
        let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
        if !value.is_empty() {
            let key = taji_trading::unescape(key);
            words
                .entry(key)
                .or_insert_with(|| taji_trading::unescape(value));
        }
    }
    let named: Vec<&str> = (["indicator", "product", "table"].into_iter())
        .filter(|key| words.contains_key(*key))
        .collect();
    let [subject] = named[..] else {
        return Err(bad(
            "a badge names one of indicator, product or table".to_owned()
        ));
    };
    let value = words.remove(subject).unwrap_or_default();
    if subject == "product" {
        let column = (words.remove("column"))
            .ok_or_else(|| bad("a product's badge names its column".to_owned()))?;
        if words.contains_key("symbols") {
            return Err(bad(
                "a product column is read on its row's symbol: no symbols".to_owned(),
            ));
        }
        let declared = crate::plugin::product_words(&value).unwrap_or_default();
        let typed = |key: &str, word: String| {
            (declared.iter().find(|d| d.name == key))
                .and_then(|d| crate::wire::data::word_value(d, &word).ok())
                .unwrap_or(Value::String(word))
        };
        return Ok(Signal::Product(ProductColumn {
            name: value,
            column,
            words: (words.into_iter())
                .map(|(key, word)| (key.clone(), typed(&key, word)))
                .collect(),
            label: None,
        }));
    }
    if let Some(key) = words.keys().next() {
        return Err(bad(format!("{key} is no word of a {subject}'s badge")));
    }
    let missing =
        |what: &str| Reply::refusal(Code::NotFound, format!("no {what} {value} on this desk"));
    if subject == "table" {
        let id = uuid::Uuid::parse_str(&value).map_err(|_| missing("table"))?;
        let held = dir.and_then(|dir| runs::stored(dir, id));
        return held
            .map(|table| table.signal())
            .ok_or_else(|| missing("table"));
    }
    resolved(host, desk, &value).ok_or_else(|| missing("indicator"))
}

/// The signal an indicator `definition` is on `desk`; `None` when it resolves to nothing.
pub(crate) fn resolved(host: &IndicatorHost, desk: DeskId, definition: &str) -> Option<Signal> {
    match host.resolve(Some(desk), definition).ok()? {
        Found::Def(def) => Some(Signal::Indicator(def.name.to_owned())),
        Found::Script(Some(_), version) => Some(Signal::Custom(version.definition())),
        Found::Script(None, version) => Some(Signal::Indicator(version.name.clone())),
        Found::Layer(layer) => Some(Signal::Indicator(layer.decl.id.clone())),
    }
}

/// What a fire's text badges for `operand`; `None` for a number or the spot.
/// A plot that no longer resolves (a deleted custom) is matched exactly as named.
#[must_use]
pub fn operand_signal(operand: &Operand, host: &IndicatorHost, desk: DeskId) -> Option<Signal> {
    match operand {
        Operand::Value(_) | Operand::Price(_) => None,
        Operand::Indicator { indicator } => Some(
            resolved(host, desk, &indicator.name)
                .unwrap_or_else(|| Signal::Custom(indicator.name.clone())),
        ),
        Operand::Product { product } => Some(Signal::Product(product.clone())),
        Operand::Tool { tool } => Some(Signal::Table {
            id: tool.table.clone(),
            columns: Vec::new(),
        }),
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use serde_json::json;

    use super::*;
    use crate::desks_dir::STUDIES;

    /// A study stored under `dir` as a run stores it: `state`, ran `at`,
    /// with one row per lead, and no card with none.
    pub(crate) fn stored(dir: &Path, id: &str, at: i64, state: &str, events: Value, rows: &[&str]) {
        let tally = json!({"n": 3, "hits": 2, "test": null});
        let rows: Vec<Value> = (rows.iter())
            .map(|lead| {
                json!({
                    "horizon": {"bars": 1}, "events": 3,
                    "all": tally, "recent": tally, "rest": tally,
                    "finding": {"state": "insufficient", "cases": []},
                    "lead": lead, "verdict": "insufficient: 3 periods",
                    "paths": null,
                })
            })
            .collect();
        let card = json!({
            "symbols": ["equity:SIMA"], "timeframe": "D", "bar": "day",
            "from_utc": null, "to_utc": null, "variant": 1, "variants": 1,
            "on_focus": 0, "rows": rows, "gaps": [], "assumed": [], "listed": null,
            "costs": "Gross of costs.", "survivorship": "Listed symbols only.", "fixed": "Past only.",
        });
        let study = json!({
            "id": id, "spec": {"events": events}, "state": state, "done": 1, "of": 1,
            "card": (!rows.is_empty()).then_some(card), "reason": null,
            "at_utc": at, "root": id, "symbols": ["equity:SIMA"], "played": [],
        });
        std::fs::create_dir_all(dir.join(STUDIES)).unwrap();
        let path = dir.join(STUDIES).join(format!("{id}.json"));
        std::fs::write(path, serde_json::to_vec(&study).unwrap()).unwrap();
    }

    /// A trigger on SIMA whose source is `of`, crossing 30.
    pub(crate) fn trigger(of: Value) -> Value {
        json!({"trigger": {"symbol": "equity:SIMA", "when": "crosses", "of": of, "price": 30,
                           "interval": "D", "session": "regular"}})
    }

    pub(crate) fn rsi(name: &str) -> Value {
        json!({"indicator": {"name": name, "params": {"length": 14}, "plot": "rsi"}})
    }

    fn badge_of(dir: &Path, signal: &Signal) -> Badge {
        badge(&runs::studies(dir), signal)
    }

    #[test]
    fn a_built_in_is_untested_until_a_studys_trigger_names_it_at_any_pin() {
        let dir = tempfile::tempdir().unwrap();
        let signal = Signal::Indicator("rsi".into());
        let untested = badge_of(dir.path(), &signal);
        assert_eq!(
            untested,
            Badge {
                tested: false,
                text: UNTESTED.into(),
                study: None,
                at_utc: None,
                short: None,
            }
        );
        stored(
            dir.path(),
            "s1",
            100,
            "done",
            trigger(rsi("rsi@1")),
            &["2 of 3"],
        );
        assert_eq!(
            badge_of(dir.path(), &signal),
            Badge {
                tested: true,
                text: "tested on equity:SIMA, rsi (14) Crossing 30.00: 2 of 3: insufficient: 3 periods"
                    .into(),
                study: Some("s1".into()),
                at_utc: Some(100),
                short: Some("2 of 3".into()),
            }
        );
        assert!(!badge_of(dir.path(), &Signal::Indicator("ema".into())).tested);
    }

    #[test]
    fn a_custom_is_tested_at_its_exact_version_alone() {
        let dir = tempfile::tempdir().unwrap();
        stored(
            dir.path(),
            "s1",
            100,
            "done",
            trigger(rsi("mine@2")),
            &["2 of 3"],
        );
        assert!(badge_of(dir.path(), &Signal::Custom("mine@2".into())).tested);
        assert!(!badge_of(dir.path(), &Signal::Custom("mine@3".into())).tested);
    }

    #[test]
    fn a_product_column_is_named_by_a_trigger_operand_and_by_a_product_studys_where() {
        let dir = tempfile::tempdir().unwrap();
        let column = |words: Value| {
            Signal::Product(ProductColumn {
                name: "fake.levels".into(),
                column: "call_wall".into(),
                words: serde_json::from_value(words).unwrap(),
                label: None,
            })
        };
        let operand = json!({"product": {"name": "fake.levels", "column": "call_wall",
                                         "words": {"rate_pct": 4}}});
        let events = json!({"trigger": {"symbol": "equity:SIMA", "when": "crosses", "of": "price",
                                        "price": operand, "interval": "5m", "session": "regular"}});
        stored(dir.path(), "s1", 100, "done", events, &["4 of 9"]);
        let asked = column(json!({"rate_pct": "4"}));
        assert_eq!(
            badge_of(dir.path(), &asked).text,
            "tested on equity:SIMA, Crossing call_wall: 4 of 9: insufficient: 3 periods"
        );
        assert!(
            !badge_of(dir.path(), &column(json!({}))).tested,
            "other words"
        );

        let dir = tempfile::tempdir().unwrap();
        let events = json!({"product": "fake.levels", "where": {"call_wall": {"above": 0}},
                            "symbols": ["equity:SIMA"]});
        stored(dir.path(), "s2", 100, "done", events, &["1 of 2"]);
        assert_eq!(
            badge_of(dir.path(), &column(json!({}))).text,
            "tested on equity:SIMA, fake.levels rows where call_wall above 0: 1 of 2: insufficient: 3 periods"
        );
        let other = Signal::Product(ProductColumn {
            name: "fake.levels".into(),
            column: "put_wall".into(),
            words: BTreeMap::new(),
            label: None,
        });
        assert!(!badge_of(dir.path(), &other).tested);
    }

    /// A study with an event from a `stated` row says so before its test:
    /// the times are the source's, which Taji cannot check (decision 11).
    #[test]
    fn a_study_marked_stated_reads_tested_on_the_sources_times() {
        let dir = tempfile::tempdir().unwrap();
        let events = json!({"product": "acme.levels", "where": {"score": {"above": 0}},
                            "symbols": ["equity:SIMA"]});
        stored(dir.path(), "s1", 100, "done", events, &["1 of 2"]);
        let path = dir.path().join(STUDIES).join("s1.json");
        let mut study: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        study["card"]["stated"] = json!(crate::study::stat::STATED);
        std::fs::write(&path, serde_json::to_vec(&study).unwrap()).unwrap();
        let score = Signal::Product(ProductColumn {
            name: "acme.levels".into(),
            column: "score".into(),
            words: BTreeMap::new(),
            label: None,
        });
        assert_eq!(
            badge_of(dir.path(), &score).text,
            "tested on the source's times: equity:SIMA, acme.levels rows where score above 0: 1 of 2: insufficient: 3 periods"
        );
    }

    #[test]
    fn a_table_is_named_by_a_rank_study_on_it() {
        let dir = tempfile::tempdir().unwrap();
        let events = json!({"rank": "t1", "top": 5, "each": "week"});
        stored(dir.path(), "s1", 100, "done", events, &["6 of 10"]);
        let table = |id: &str| Signal::Table {
            id: id.into(),
            columns: Vec::new(),
        };
        assert_eq!(
            badge_of(dir.path(), &table("t1")).text,
            "tested on equity:SIMA, top 5 each week: 6 of 10: insufficient: 3 periods"
        );
        assert!(!badge_of(dir.path(), &table("t2")).tested);
    }

    #[test]
    fn a_failed_or_cancelled_study_is_no_test_and_the_newest_done_wins() {
        let dir = tempfile::tempdir().unwrap();
        let signal = Signal::Indicator("rsi".into());
        stored(dir.path(), "s1", 300, "failed", trigger(rsi("rsi@1")), &[]);
        stored(
            dir.path(),
            "s2",
            200,
            "cancelled",
            trigger(rsi("rsi@1")),
            &["9 of 9"],
        );
        assert!(!badge_of(dir.path(), &signal).tested);
        stored(
            dir.path(),
            "s3",
            100,
            "done",
            trigger(rsi("rsi@1")),
            &["1 of 3"],
        );
        stored(
            dir.path(),
            "s4",
            150,
            "done",
            trigger(rsi("rsi")),
            &["2 of 3"],
        );
        let newest = badge_of(dir.path(), &signal);
        assert_eq!(
            (newest.study.as_deref(), newest.at_utc),
            (Some("s4"), Some(150))
        );
        assert!(newest.text.contains(": 2 of 3: "), "{}", newest.text);
    }

    /// A study planted before it runs, or done with no card, is no test.
    #[test]
    fn a_study_without_a_card_is_no_test() {
        let dir = tempfile::tempdir().unwrap();
        let signal = Signal::Indicator("rsi".into());
        stored(dir.path(), "s1", 0, "running", trigger(rsi("rsi@1")), &[]);
        stored(dir.path(), "s2", 100, "done", trigger(rsi("rsi@1")), &[]);
        assert_eq!(badge_of(dir.path(), &signal).text, UNTESTED);
    }

    /// An alert added with no words names the column a study tested with
    /// them written at their defaults: one column, one set of words.
    #[test]
    fn an_alert_on_default_words_reads_a_studys_test_of_them() {
        crate::indicators::tests::toy_walls();
        let dir = tempfile::tempdir().unwrap();
        let walls = |words: Value| json!({"product": {"name": "toy-k2.walls", "column": "call_wall", "words": words}});
        stored(
            dir.path(),
            "s1",
            100,
            "done",
            trigger(walls(json!({"rate_pct": 4}))),
            &["2 of 3"],
        );
        let body = trigger(walls(json!({})))["trigger"].clone();
        let (mut alerted, alert) =
            crate::watches::adding(&serde_json::from_value(body).unwrap(), 0).unwrap();
        let (host, desk) = (
            IndicatorHost::of(taji_indicators::defs::DEFS),
            DeskId::new(),
        );
        crate::watches::bind(
            &mut alerted,
            &alert,
            &crate::watches::Sets::new(),
            true,
            0,
            &host,
            desk,
            taji_pane_layout::desk::BarSession::Regular,
            true,
        )
        .unwrap();
        let of = alerted.operands().next().expect("an operand");
        let signal = operand_signal(of, &host, desk).expect("a signal");
        assert!(badge_of(dir.path(), &signal).tested, "{signal:?}");
    }

    /// A written plugin's read names its version and every host it reaches,
    /// those its seat added again; one reaching no host names none.
    #[test]
    fn a_written_plugins_read_names_its_version_and_hosts() {
        let hosts = ["a.example.com".to_string(), "b.example.com".to_string()];
        let added = ["b.example.com".to_string()];
        assert_eq!(
            reach("mine@2", &hosts, &[]).as_deref(),
            Some("Reaches a.example.com, b.example.com.")
        );
        let new = reach("mine@2", &hosts, &added);
        assert_eq!(
            new.as_deref(),
            Some("Reaches a.example.com, b.example.com. New in mine@2: b.example.com.")
        );
        assert_eq!(reach("mine@2", &[], &[]), None);

        let read = Sourced::written("mine@2".into(), new);
        assert_eq!(
            (
                read.origin,
                read.badge,
                read.lead.as_deref(),
                read.said.as_deref()
            ),
            (
                Origin::Yours,
                None,
                Some("Read mine@2, written on this machine: "),
                Some(
                    "Read mine@2, written on this machine: Reaches a.example.com, b.example.com. New in mine@2: b.example.com"
                )
            )
        );
        let backend = Sourced::written("calc@1".into(), None);
        assert_eq!(
            (backend.said.as_deref(), backend.reach),
            (Some("Read calc@1, written on this machine"), None)
        );
    }
}
