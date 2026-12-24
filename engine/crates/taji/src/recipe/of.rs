//! [`of`]: a desk read back as a recipe, `GET /read/desk/<id>/recipe`. Every
//! layout, active or shelved, its panes inline; the tools what something on
//! the desk names, each under the name it takes; the Desk's customs, alerts
//! and watchlists. What a recipe cannot say is named in `left_out`.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use serde::Deserialize;
use serde_json::{Map, Value};
use taji_chart_objects::AnnotationStore;
use taji_pane_layout::persist::capture_shelf;
use taji_pane_layout::tree;
use taji_pane_layout::{
    ColumnRef, Condition, DeskLayoutRecord, Operand, PaneRecord, PaneView, ShelvedLayout, State,
    Trigger, Watch, WatchColumn,
};
use taji_pane_layout::{Desk, PaneKindRecord};

use super::{Binding, Custom, DeskRecipe, Layout, Node, Pane, Recipe};
use crate::desks_dir::{self, STUDIES};
use crate::playbooks::{self, Step};
use crate::stock_panes::{self, CardProps, TableProps, TableSource};
use crate::study::shelf::Shelf;
use crate::study::{Events, Spec};
use crate::table::{self, Table};
use crate::watches::{self, AlertSpec, Said};

/// `desk`, whose directory is `dir` and its studies and tables `stored`'s, as
/// a recipe and what it leaves out; with no `dir` its layouts and tools alone,
/// no disk read.
#[must_use]
pub fn of(desk: &Desk, dir: Option<&Path>, stored: &Shelf) -> DeskRecipe {
    let shelves: Vec<(&str, ShelvedLayout)> = (desk.layouts.iter())
        .map(|slot| {
            let shelf = slot.shelved.clone().unwrap_or_else(|| capture_shelf(desk));
            (slot.name.as_str(), shelf)
        })
        .collect();
    let mut tools = Tools {
        dir,
        stored,
        tables: Vec::new(),
        studies: Vec::new(),
        names: BTreeMap::new(),
        unread: Vec::new(),
    };
    for (_, shelf) in &shelves {
        for record in &shelf.panes {
            tools.pane(record);
        }
    }
    for named in desk.columns() {
        if let ColumnRef::Tool(tool) = named.column {
            tools.table(&tool.table);
        }
    }

    let customs = dir.map(desks_dir::indicators).unwrap_or_default();
    let seated = (dir.into_iter())
        .flat_map(|dir| {
            (customs.iter()).filter_map(move |stored| {
                let at = dir.join(desks_dir::INDICATORS).join(&stored.name);
                Some((stored.name.clone(), desks_dir::seated(&at)?))
            })
        })
        .collect();
    let mut out = Reading {
        tools: &tools,
        customs,
        seated,
        bound: BTreeMap::new(),
        left_out: tools.unread.clone(),
    };
    let layouts = (shelves.iter())
        .map(|(name, shelf)| out.layout(name, shelf))
        .collect();
    let alerts = out.alerts(desk);
    let watchlists = out.watchlists(desk);
    let tools = out.tools();
    let customs = out.customs();
    let mut left_out = out.left_out;
    left_out.extend(desk_left_out(desk, dir));
    DeskRecipe {
        recipe: Recipe {
            layouts,
            active: (desk.layouts.iter())
                .position(|slot| slot.shelved.is_none())
                .unwrap_or_default(),
            tools,
            customs,
            alerts,
            watchlist: desk.watchlist.clone(),
            watchlists,
            playbooks: (dir.map(playbooks::saved).unwrap_or_default().iter())
                .map(playbooks::Parsed::written)
                .collect(),
        },
        left_out,
    }
}

/// What the recipe leaves out of a stored study beside its spec.
#[derive(Default, Deserialize)]
struct Held {
    #[serde(default)]
    question: Option<String>,
    #[serde(default)]
    kept_utc: Option<i64>,
    card: Option<Focus>,
}

#[derive(Deserialize)]
struct Focus {
    on_focus: usize,
}

/// The tools a desk names, each stored under its directory, by id, in the
/// order first named, and the name each takes.
struct Tools<'a> {
    dir: Option<&'a Path>,
    stored: &'a Shelf,
    tables: Vec<(String, &'a Table)>,
    studies: Vec<(String, &'a Spec)>,
    names: BTreeMap<String, String>,
    /// Each study named whose spec no longer reads, as `left_out` says it.
    unread: Vec<String>,
}

impl Tools<'_> {
    /// What a pane names: a table pane's table, a card's study and table
    /// where both are carried, a layer's study.
    fn pane(&mut self, record: &PaneRecord) {
        match props_tools(record) {
            Some((table, study)) => {
                let mark = (self.tables.len(), self.studies.len());
                let carried = study.is_none_or(|study| self.study(&study))
                    && table.is_none_or(|table| self.table(&table));
                if !carried {
                    self.drop_since(mark);
                }
            }
            None => {
                for binding in &record.indicators {
                    if let Some(study) = layer_study(&binding.snapshot.params) {
                        self.study(study);
                    }
                }
            }
        }
    }

    /// Whether the table `id` is carried: stored under the desk's directory.
    fn table(&mut self, id: &str) -> bool {
        if self.names.contains_key(id) {
            return true;
        }
        let Some(table) = (self.stored.table(id)).and_then(|stored| stored.table.as_ref()) else {
            return false;
        };
        self.name(id, table.spec.name.as_deref().unwrap_or("table"));
        self.tables.push((id.to_owned(), table));
        true
    }

    /// Whether the study `id` is carried: stored, and its rank study's table
    /// with it.
    fn study(&mut self, id: &str) -> bool {
        if self.names.contains_key(id) {
            return true;
        }
        let Some(study) = self.stored.study(id) else {
            return false;
        };
        let spec = match &study.spec {
            Ok(spec) => spec,
            Err(refused) => {
                let said = format!("study {id}: {}", refused.reason);
                if !self.unread.contains(&said) {
                    self.unread.push(said);
                }
                return false;
            }
        };
        if let Events::Rank(ranked) = &spec.events
            && !self.table(&ranked.rank)
        {
            return false;
        }
        self.name(id, spec.name.as_deref().unwrap_or("study"));
        self.studies.push((id.to_owned(), spec));
        true
    }

    /// Drops each tool carried since the counts `mark`: a pane its props
    /// cannot name ([`Reading::props`]) carries none.
    fn drop_since(&mut self, (tables, studies): (usize, usize)) {
        for (id, _) in self.tables.drain(tables..) {
            self.names.remove(&id);
        }
        for (id, _) in self.studies.drain(studies..) {
            self.names.remove(&id);
        }
    }

    /// `id` named `wanted`, else `wanted-2`, `wanted-3`, the first not taken.
    fn name(&mut self, id: &str, wanted: &str) {
        let taken: BTreeSet<&String> = self.names.values().collect();
        let name = std::iter::once(wanted.to_owned())
            .chain((2..).map(|n| format!("{wanted}-{n}")))
            .find(|name| !taken.contains(name))
            .expect("a free name");
        self.names.insert(id.to_owned(), name);
    }
}

/// A stock pane's props as the tools they name, `(table, study)`; `None` for
/// any other pane.
fn props_tools(record: &PaneRecord) -> Option<(Option<String>, Option<String>)> {
    match stock_panes::word(&record.kind).as_str() {
        stock_panes::TABLE => match TableProps::deserialize(&record.props).ok()?.source {
            TableSource::Table(stored) => Some((Some(stored.table), None)),
            TableSource::Product(_) => Some((None, None)),
        },
        stock_panes::CARD => match CardProps::deserialize(&record.props).ok()? {
            CardProps::Study(card) => Some((card.table, Some(card.study))),
            CardProps::Product(_) | CardProps::Indicator(_) => Some((None, None)),
        },
        _ => None,
    }
}

/// The stored tool a stock pane's props name, as its word and id, the
/// study before its table: where the recipe carries no props for the pane,
/// that tool's file is gone or no longer reads.
pub(super) fn gone(record: &PaneRecord) -> Option<(&'static str, String)> {
    match props_tools(record)? {
        (_, Some(study)) => Some(("study", study)),
        (Some(table), None) => Some(("table", table)),
        (None, None) => None,
    }
}

/// The study a layer's `study` word names, by id.
fn layer_study(params: &Value) -> Option<&str> {
    let study = params.get("study")?.as_str()?;
    uuid::Uuid::parse_str(study).is_ok().then_some(study)
}

/// The recipe built off the desk's [`Tools`]: each custom version a binding,
/// operand or tool names collected as it is made bare, and what is left out.
struct Reading<'a> {
    tools: &'a Tools<'a>,
    customs: Vec<desks_dir::Stored>,
    /// Each seated custom's seated version, by name.
    seated: BTreeMap<String, u32>,
    /// Each custom's versions named, by name.
    bound: BTreeMap<String, BTreeSet<u32>>,
    left_out: Vec<String>,
}

impl Reading<'_> {
    fn layout(&mut self, name: &str, shelf: &ShelvedLayout) -> Layout {
        if shelf.popup.is_some() {
            self.left_out.push(format!("layout {name}'s popup pane"));
        }
        let panes: BTreeMap<u32, Pane> = (shelf.panes.iter())
            .map(|record| {
                let view = shelf.pane_views.get(&record.pane_id);
                (record.pane_id, self.pane(name, record, view))
            })
            .collect();
        Layout {
            name: name.to_owned(),
            tree: match &shelf.layout {
                DeskLayoutRecord::Tree(tree) => Some(node(&tree.root, &panes)),
                DeskLayoutRecord::Empty => None,
            },
            sync: shelf.sync,
        }
    }

    fn pane(&mut self, layout: &str, record: &PaneRecord, view: Option<&PaneView>) -> Pane {
        let chart = record.kind == PaneKindRecord::Chart;
        let symbol = record.symbol.as_ref().map(ToString::to_string);
        let on = || {
            format!(
                "the {} chart in layout {layout}",
                symbol.as_deref().unwrap_or("")
            )
        };
        if record.window.is_some() {
            self.left_out
                .push(format!("the frozen window of {}: rebuilt live", on()));
        }
        if chart
            && view.is_some_and(|view| {
                let picked = PaneView {
                    link: None,
                    from: None,
                    bars: 0,
                    ..view.clone()
                };
                picked != PaneView::default()
            })
        {
            self.left_out.push(format!(
                "the view of {}: its style, scale, compares and panes",
                on()
            ));
        }
        let mut indicators: Vec<&taji_pane_layout::IndicatorRecord> =
            record.indicators.iter().collect();
        indicators.sort_by_key(|one| one.z_index);
        let indicators = (indicators.into_iter())
            .filter_map(|one| {
                let mut params = match &one.snapshot.params {
                    Value::Object(params) => params.clone(),
                    _ => Map::new(),
                };
                if let Some(study) = layer_study(&one.snapshot.params) {
                    match self.tools.names.get(study) {
                        Some(name) => {
                            params.insert("study".into(), name.clone().into());
                        }
                        None => {
                            self.left_out.push(format!(
                                "the {} layer on {}: its study is no longer stored",
                                one.snapshot.definition,
                                on()
                            ));
                            return None;
                        }
                    }
                }
                Some(Binding {
                    definition: self.bare(&one.snapshot.definition),
                    params,
                    visible: one.visible,
                })
            })
            .collect();
        Pane {
            kind: record.kind.clone(),
            props: self.props(record),
            symbol: record.symbol.clone(),
            timeframe: record.timeframe,
            link: view.and_then(|view| view.link),
            from: view.and_then(|view| view.from.clone()),
            indicators,
        }
    }

    /// A pane's props as stored, a stock pane's tools by name; `None` where
    /// they name a tool the desk does not hold. Those this Taji cannot read
    /// are as stored whatever they name.
    fn props(&self, record: &PaneRecord) -> Option<Value> {
        if record.props.is_null() {
            return None;
        }
        let mut props = record.props.clone();
        if stock_panes::unread(&record.kind, &props).is_some() {
            return Some(props);
        }
        let slots: &[&str] = match stock_panes::word(&record.kind).as_str() {
            stock_panes::TABLE => &["/source/table"],
            stock_panes::CARD => &["/study", "/table"],
            _ => &[],
        };
        for slot in slots {
            if let Some(Value::String(id)) = props.pointer_mut(slot) {
                id.clone_from(self.tools.names.get(id.as_str())?);
            }
        }
        Some(props)
    }

    /// Each active or paused alert as `watches/add` takes it, its tools by
    /// name; one on a drawing, one ended and one on a table the desk no
    /// longer holds left out, and starting the agent, which a recipe never does.
    fn alerts(&mut self, desk: &Desk) -> Vec<AlertSpec> {
        let (mut drawn, mut ended, mut paused, mut gone, mut woken) = (0, 0, 0, 0, 0);
        let mut out = Vec::new();
        for watch in &desk.watches {
            if matches!(watch.state, State::Triggered | State::Expired) {
                ended += 1;
                continue;
            }
            if let Trigger::Level {
                condition: Condition::Drawing { .. },
                ..
            } = &watch.trigger
            {
                drawn += 1;
                continue;
            }
            let mut spec = alert(watch, &mut |definition| self.bare(definition));
            if let Said::Is(notify) = &mut spec.notify
                && notify.agent.take() == Some(true)
            {
                woken += 1;
            }
            let mut held = true;
            for said in [&mut spec.of, &mut spec.price, &mut spec.upper] {
                if let Said::Is(Operand::Tool { tool }) = said {
                    match self.tools.names.get(&tool.table) {
                        Some(name) => tool.table.clone_from(name),
                        None => held = false,
                    }
                }
            }
            if !held {
                gone += 1;
                continue;
            }
            paused += usize::from(watch.state == State::Paused);
            out.push(spec);
        }
        for (n, what) in [
            (drawn, "on a drawing"),
            (ended, "that has ended"),
            (gone, "on a table the desk no longer holds"),
            (woken, "starting your agent: rebuilt without it"),
        ] {
            if n > 0 {
                self.left_out.push(format!("{} {what}", count(n, "alert")));
            }
        }
        if paused > 0 {
            self.left_out
                .push(format!("{} paused: rebuilt active", count(paused, "alert")));
        }
        out
    }

    /// The desk's lists, each tool column's table by name; one on a table
    /// the desk no longer holds left out.
    fn watchlists(&mut self, desk: &Desk) -> taji_pane_layout::Watchlists {
        let mut lists = desk.watchlists.clone();
        let names = &self.tools.names;
        let before = lists.columns.len();
        lists.columns.retain_mut(|column| match column {
            WatchColumn::Tool { tool } => names
                .get(&tool.table)
                .map(|name| tool.table.clone_from(name))
                .is_some(),
            _ => true,
        });
        let gone = before - lists.columns.len();
        if gone > 0 {
            self.left_out.push(format!(
                "{} on a table the desk no longer holds",
                count(gone, "watchlist column")
            ));
        }
        lists
    }

    /// Each tool as a step, in the canonical order: tables by name, each
    /// with its rank, then studies by name; each spec as stored, its
    /// lineage as `carried`, and a card's question, on-focus count and
    /// count since Keep left out.
    fn tools(&mut self) -> Vec<Step> {
        let tools = self.tools;
        let names = &tools.names;
        let lineages = tools.dir.map(crate::study::run::stored).unwrap_or_default();
        let mut tables: Vec<(&String, Vec<Step>)> = Vec::new();
        for (id, table) in &tools.tables {
            let name = &names[id];
            let spec = table::Spec {
                name: Some(name.clone()),
                ..table.spec.clone()
            };
            let mut steps = vec![Step::Table(self.body(&spec))];
            if let Some(rank) = &table.rank {
                let rank = table::Rank {
                    of: name.clone(),
                    ..rank.clone()
                };
                steps.push(Step::Rank(self.body(&rank)));
            }
            tables.push((name, steps));
        }
        let mut studies: Vec<(&String, Step)> = Vec::new();
        for (id, spec) in &tools.studies {
            let name = &names[id];
            let held = stock_panes::file::<Held>(tools.dir, STUDIES, id).unwrap_or_default();
            let me = lineages.iter().find(|one| one.id == *id);
            let carried = me.map_or(0, |me| {
                let members = lineages.iter().filter(|one| one.root == me.root).count();
                me.carried
                    .saturating_add(u32::try_from(members).unwrap_or(u32::MAX))
                    - 1
            });
            let mut spec = Spec {
                name: Some(name.clone()),
                revises: None,
                carried: (carried > 0).then_some(carried),
                ..(*spec).clone()
            };
            if let Events::Rank(ranked) = &mut spec.events {
                ranked.rank.clone_from(&names[&ranked.rank]);
            }
            if held.question.is_some() {
                self.left_out.push(format!(
                    "the question study {name} was asked as: its card is titled by its symbols and measure"
                ));
            }
            if held.card.as_ref().is_some_and(|card| card.on_focus > 0) {
                self.left_out.push(format!(
                    "study {name}'s on-focus count: counted afresh on the new desk"
                ));
            }
            if held.kept_utc.is_some() {
                self.left_out.push(format!(
                    "what study {name} counted since it was kept: counted afresh from its next Keep"
                ));
            }
            studies.push((name, Step::Study(self.body(&spec))));
        }
        tables.sort_by(|a, b| a.0.cmp(b.0));
        studies.sort_by(|a, b| a.0.cmp(b.0));
        (tables.into_iter().flat_map(|(_, steps)| steps))
            .chain(studies.into_iter().map(|(_, step)| step))
            .collect()
    }

    fn body(&mut self, spec: &impl serde::Serialize) -> Value {
        body(spec, &mut |definition| self.bare(definition))
    }

    /// The Desk's customs, by name, each at the newest Rust version something
    /// names, else its seated one, else its newest; another version named, and
    /// every AssemblyScript one, is left out, as are its expected answers.
    fn customs(&mut self) -> Vec<Custom> {
        let mut newest: BTreeMap<&str, &desks_dir::Stored> = BTreeMap::new();
        for stored in &self.customs {
            if !stored.rust {
                let what = format!("{}@{}", stored.name, stored.n);
                self.left_out.push(crate::customs::assemblyscript(&what));
                continue;
            }
            let bound = self.bound.get(&stored.name);
            let seated = self.seated.get(&stored.name);
            let wanted = |one: &desks_dir::Stored| {
                let named = bound.is_some_and(|bound| bound.contains(&one.n));
                (named, seated == Some(&one.n), one.n)
            };
            if newest
                .get(stored.name.as_str())
                .is_none_or(|held| wanted(held) < wanted(stored))
            {
                newest.insert(&stored.name, stored);
            }
        }
        for (name, stored) in &newest {
            for n in self.bound.get(*name).into_iter().flatten() {
                if *n != stored.n {
                    self.left_out.push(format!(
                        "{name}@{n}, named here: the recipe carries {name}@{}",
                        stored.n
                    ));
                }
            }
            let answers = (self.tools.dir).map(|dir| {
                desks_dir::expected(&dir.join(desks_dir::INDICATORS).join(name), stored.n)
            });
            if answers.is_some_and(|held| held.map_or(true, |cases| !cases.is_empty())) {
                self.left_out.push(format!(
                    "{name}'s expected answers: the new desk's {name} is held to none"
                ));
            }
        }
        (newest.into_values())
            .map(|stored| Custom {
                name: stored.name.clone(),
                source: stored.source.clone(),
            })
            .collect()
    }

    /// `definition` bare where it is `name@N` of a custom the recipe
    /// carries, one with a Rust version, its `N` bound.
    fn bare(&mut self, definition: &str) -> String {
        match pinned(definition, |name| {
            self.customs.iter().any(|c| c.rust && c.name == name)
        }) {
            Some((name, n)) => {
                if let Ok(n) = n.parse() {
                    self.bound.entry(name.to_owned()).or_default().insert(n);
                }
                name.to_owned()
            }
            None => definition.to_owned(),
        }
    }
}

/// `definition` as a custom's name and version where it is `name@N` and
/// `custom` holds `name`.
pub(super) fn pinned(definition: &str, custom: impl Fn(&str) -> bool) -> Option<(&str, &str)> {
    definition.split_once('@').filter(|(name, _)| custom(name))
}

/// `spec` as a recipe's step body, `check`'s answer and `of`'s read alike: a
/// member it leaves unset absent rather than `null`, as it was posted, and
/// each custom through `bare`.
pub(super) fn body(spec: &impl serde::Serialize, bare: &mut impl FnMut(&str) -> String) -> Value {
    let mut value = serde_json::to_value(spec).expect("plain data renders");
    unset(&mut value);
    bare_in(&mut value, bare);
    value
}

/// `watch` as a recipe's alert, `check`'s answer and `of`'s read alike: as
/// `watches/add` takes it ([`watches::said`]), each custom through `bare`.
pub(super) fn alert(watch: &Watch, bare: &mut impl FnMut(&str) -> String) -> AlertSpec {
    let mut value = serde_json::to_value(watches::said(watch)).expect("plain data renders");
    bare_in(&mut value, bare);
    serde_json::from_value(value).expect("an alert reads back")
}

/// Each custom `value` names through `bare`: a table's `plot` and an
/// indicator operand's `name`.
fn bare_in(value: &mut Value, bare: &mut impl FnMut(&str) -> String) {
    match value {
        Value::Object(members) => {
            for (key, member) in members.iter_mut() {
                match (key.as_str(), &mut *member) {
                    ("plot", Value::String(plot)) => *plot = bare(plot),
                    ("indicator", Value::Object(plot)) => {
                        if let Some(Value::String(name)) = plot.get_mut("name") {
                            *name = bare(name);
                        }
                        for member in plot.values_mut() {
                            bare_in(member, bare);
                        }
                    }
                    _ => bare_in(member, bare),
                }
            }
        }
        Value::Array(items) => items.iter_mut().for_each(|item| bare_in(item, bare)),
        _ => {}
    }
}

/// Every `null` member dropped: a stored spec writes each unset member
/// `null`, which reads as absent.
fn unset(value: &mut Value) {
    match value {
        Value::Object(members) => {
            members.retain(|_, member| !member.is_null());
            members.values_mut().for_each(unset);
        }
        Value::Array(items) => items.iter_mut().for_each(unset),
        _ => {}
    }
}

/// `node` with each pane inline, from `panes` by id.
fn node(one: &tree::Node, panes: &BTreeMap<u32, Pane>) -> Node {
    match one {
        tree::Node::Split { dir, at, a, b, .. } => Node::Split {
            dir: *dir,
            at: *at,
            a: Box::new(node(a, panes)),
            b: Box::new(node(b, panes)),
        },
        tree::Node::Stack { panes: ids, active } => Node::Stack {
            panes: ids.iter().filter_map(|id| panes.get(id).cloned()).collect(),
            active: (ids.iter().filter(|id| panes.contains_key(id)))
                .position(|id| id == active)
                .unwrap_or_default(),
        },
    }
}

/// What the desk holds outside its layouts and tools that no recipe says.
fn desk_left_out(desk: &Desk, dir: Option<&Path>) -> Vec<String> {
    let drawings: usize = (desk.annotations.values())
        .map(|set| AnnotationStore::new(set).annotations().len())
        .sum();
    let documents = dir.map_or(0, |dir| desks_dir::documents(dir).len());
    let instructions = dir.is_some_and(|dir| !desks_dir::read_instructions(dir).trim().is_empty());
    [
        (drawings, "drawing"),
        (desk.series.len(), "registered series column"),
        (desk.answers.len(), "answer"),
        (desk.notes.len(), "note"),
        (desk.symbol_notes.len(), "symbol note"),
        (documents, "document"),
    ]
    .into_iter()
    .filter(|(n, _)| *n > 0)
    .map(|(n, what)| count(n, what))
    .chain(instructions.then(|| "DESK.md".to_owned()))
    .chain((desk.capital_allocation != 0.0).then(|| "the capital allocation".to_owned()))
    .collect()
}

/// `n` `what`s, `1 alert`, `2 alerts`.
fn count(n: usize, what: &str) -> String {
    format!("{n} {what}{}", if n == 1 { "" } else { "s" })
}

#[cfg(test)]
mod tests {
    use serde_json::json;
    use taji_pane_layout::tree::Dir;
    use taji_pane_layout::{Alert, KindPane, PaneLayout, Tree};
    use taji_types::Timeframe;

    use super::*;
    use crate::desks_dir::TABLES;
    use crate::recipe::tests::{NOW, checked};
    use crate::stock_panes::{CARD, TABLE};
    use crate::study::run;

    fn mint(kind: &'static str) -> String {
        taji_types::ids::mint(kind).to_string()
    }

    /// [`super::of`] off what `dir` stores.
    fn of(desk: &Desk, dir: Option<&Path>) -> DeskRecipe {
        super::of(desk, dir, &dir.map(Shelf::load).unwrap_or_default())
    }

    /// A rank playbook's tools as asking stores them: table `t` ranked on
    /// momentum, and rank study `record` on it run from the question; their
    /// ids.
    fn asked(dir: &Path) -> (String, String) {
        let t = mint("table");
        let spec = serde_json::from_value(json!({"as": "t",
            "universe": {"list": ["equity:SIMA", "equity:SIMB"]},
            "columns": ["last", {"plot": "roc", "params": {"length": 5}, "as": "momentum"}]}))
        .expect("a table spec");
        let rank = serde_json::from_value(json!({"of": "t", "weights": {"momentum": 1}})).unwrap();
        table::plant(dir, &t, spec, Some(rank), NOW).expect("planted");
        let s = mint("study");
        run::plant(dir, &s, record(&t), Some("Which ranks best?"), &[]).expect("planted");
        (t, s)
    }

    /// An alert that starts the agent is rebuilt without it, and says so.
    #[test]
    fn an_alert_starting_the_agent_is_read_without_it() {
        let dir = tempfile::tempdir().unwrap();
        let (t, s) = asked(dir.path());
        let mut desk = kept(&t, &s);
        let mut woken = alert(json!({"when": "above", "price": 5.0}));
        woken.alert.notify.agent = true;
        desk.watches.push(woken);
        let read = of(&desk, Some(dir.path()));
        let notify = serde_json::to_value(&read.recipe.alerts[0].notify).unwrap();
        assert_ne!(notify["agent"], json!(true), "{notify}");
        assert!(
            (read.left_out.iter())
                .any(|one| one == "1 alert starting your agent: rebuilt without it"),
            "{:?}",
            read.left_out
        );
    }

    fn record(table: &str) -> Spec {
        serde_json::from_value(json!({"as": "record",
            "events": {"rank": table, "top": 2, "each": "week"},
            "measure": "forward", "horizons": [5], "from_utc": 1_577_836_800}))
        .expect("a rank study")
    }

    fn alert(of: Value) -> taji_pane_layout::Watch {
        let mut trigger = json!({"symbol": "equity:SIMA", "session": "regular"});
        trigger
            .as_object_mut()
            .unwrap()
            .extend(of.as_object().unwrap().clone());
        let trigger = serde_json::from_value(trigger).expect("a trigger");
        watches::new(trigger, Alert::default(), 0)
    }

    /// Kept: a daily chart above a table pane on `t` and `record`'s card
    /// over it; an alert on `t`'s rank and a watchlist column of its
    /// momentum.
    fn kept(t: &str, s: &str) -> Desk {
        let mut grid = PaneLayout::create();
        grid.insert_pane_with(1, |id| {
            Box::new(taji_chart::ChartPane::new(
                id,
                taji_chart::ChartEngine::new(800.0, 600.0),
                taji_chart::ChartBinding::new(crate::it("equity:SIMA"), Timeframe::Daily),
            ))
        });
        for (id, kind, props) in [
            (2, TABLE, json!({"source": {"table": t}})),
            (3, CARD, json!({"study": s, "table": t})),
        ] {
            grid.insert_pane_with(id, |id| {
                Box::new(KindPane {
                    id,
                    kind: PaneKindRecord::Plugin(kind.into()),
                    props,
                    unread: None,
                })
            });
        }
        let stack = |panes: Vec<u32>| tree::Node::Stack {
            active: panes[0],
            panes,
        };
        grid.set_workspace_layout(Tree {
            root: tree::Node::Split {
                id: 10,
                dir: Dir::Col,
                at: 14,
                a: Box::new(stack(vec![1])),
                b: Box::new(stack(vec![2, 3])),
            },
            focused: 1,
        })
        .expect("a tree");
        let mut desk = Desk::new(grid);
        desk.watches
            .push(alert(json!({"when": "below", "price": 3.0,
            "of": {"tool": {"table": t, "column": "rank"}}})));
        let column = json!({"tool": {"table": t, "column": "momentum"}});
        (desk.watchlists.columns).push(serde_json::from_value(column).expect("a column"));
        desk
    }

    /// A desk made by asking and keeping reads back as a recipe `check`
    /// passes: its tools by name, a card's study and table among them.
    #[test]
    fn a_kept_desk_reads_back_as_a_recipe_check_passes() {
        let dir = tempfile::tempdir().unwrap();
        let (t, s) = asked(dir.path());
        let read = of(&kept(&t, &s), Some(dir.path()));
        let recipe = serde_json::to_value(&read.recipe).unwrap();
        checked(recipe.clone()).expect("checks");
        assert_eq!(
            recipe["tools"],
            json!([
                {"table": {"as": "t", "universe": {"list": ["equity:SIMA", "equity:SIMB"]},
                    "columns": ["last", {"plot": "roc", "params": {"length": 5}, "as": "momentum"}]}},
                {"rank": {"of": "t", "weights": {"momentum": 1.0}}},
                {"study": {"as": "record", "events": {"rank": "t", "top": 2, "each": "week"},
                    "measure": "forward", "horizons": [5], "from_utc": 1_577_836_800}},
            ])
        );
        let b = &recipe["layouts"][0]["tree"]["split"]["b"]["stack"]["panes"];
        assert_eq!(b[1]["props"], json!({"study": "record", "table": "t"}));
        assert_eq!(recipe["alerts"][0]["of"]["tool"]["table"], "t");
    }

    /// A drawing's alert, an ended one and a popup are named in `left_out`,
    /// as is the card's question.
    #[test]
    fn what_no_recipe_says_is_left_out() {
        let dir = tempfile::tempdir().unwrap();
        let (t, s) = asked(dir.path());
        let mut desk = kept(&t, &s);
        desk.watches.push(alert(json!({"when": "crosses",
            "drawing": "6f1d2c1e-55b0-4c6b-9a43-0d6a3c1f2b7e", "shape": "trend_line"})));
        let mut ended = alert(json!({"when": "above", "price": 5.0}));
        ended.state = State::Triggered;
        desk.watches.push(ended);
        let grid = desk.layout.as_grid_mut().expect("a grid");
        grid.popup_pane(&PaneKindRecord::Notes, || {
            let pane = KindPane {
                id: 9,
                kind: PaneKindRecord::Notes,
                props: Value::Null,
                unread: None,
            };
            (9, Box::new(pane))
        })
        .expect("a popup");
        let read = of(&desk, Some(dir.path()));
        for said in [
            "1 alert on a drawing",
            "1 alert that has ended",
            "layout Layout 1's popup pane",
            "the question study record was asked as: its card is titled by its symbols and measure",
        ] {
            assert!(
                read.left_out.iter().any(|one| one == said),
                "{said}: {:?}",
                read.left_out
            );
        }
        assert_eq!(read.recipe.alerts.len(), 1);
        checked(serde_json::to_value(&read.recipe).unwrap()).expect("checks");
    }

    /// An AssemblyScript version is left out, named with the sentence a bound
    /// one faults with; a Rust version above it is carried. An alert naming
    /// a name with no Rust version keeps its pin; one naming the
    /// AssemblyScript version of a carried name is moved to the carried one,
    /// whose expected answers are named too.
    #[test]
    fn an_assemblyscript_version_is_left_out_with_its_sentence() {
        let dir = tempfile::tempdir().unwrap();
        for name in ["old", "mine"] {
            let versions = dir.path().join(desks_dir::INDICATORS).join(name);
            std::fs::create_dir_all(&versions).unwrap();
            std::fs::write(versions.join("1.ts"), "export {};\n").unwrap();
        }
        let case = serde_json::from_value(json!({
            "name": "a-day", "symbol": "equity:TOY", "timeframe": "15m",
            "bars": [[1_767_623_400, 10, 10, 10, 10, 100]], "by": "trader", "said": "10 at 9:30",
            "values": [{"at": 1_767_623_400, "value": 10}]
        }))
        .unwrap();
        let mine = dir.path().join(desks_dir::INDICATORS).join("mine");
        let n = desks_dir::write_indicator(&mine, 0, "// mine\n", "", &[case]).unwrap();
        let mut desk = Desk::new(PaneLayout::create());
        for name in ["old@1", "mine@1"] {
            desk.watches
                .push(alert(json!({"when": "above", "price": 1.0,
                "of": {"indicator": {"name": name, "params": {}, "plot": "t"}}})));
        }
        let read = of(&desk, Some(dir.path()));
        for name in ["old", "mine"] {
            let said = crate::customs::assemblyscript(&format!("{name}@1"));
            assert!(read.left_out.contains(&said), "{said}: {:?}", read.left_out);
        }
        let named: Vec<Value> = (read.recipe.alerts.iter())
            .map(|one| serde_json::to_value(one).unwrap()["of"]["indicator"]["name"].clone())
            .collect();
        assert_eq!(named, [json!("old@1"), json!("mine")]);
        let moved = "mine@1, named here: the recipe carries mine@2".to_owned();
        assert!(read.left_out.contains(&moved), "{:?}", read.left_out);
        let held = "mine's expected answers: the new desk's mine is held to none".to_owned();
        assert!(read.left_out.contains(&held), "{:?}", read.left_out);
        assert!(
            !read
                .left_out
                .iter()
                .any(|one| one.starts_with("old@1, named here")),
            "{:?}",
            read.left_out
        );
        assert_eq!(
            read.recipe.customs,
            [Custom {
                name: "mine".into(),
                source: "// mine\n".into(),
            }]
        );
        assert_eq!(n, 2);
    }

    /// A custom nothing names is carried at its seated version; one a binding
    /// names, at the version named.
    #[test]
    fn a_recipe_carries_a_custom_at_its_seated_version_unless_one_is_named() {
        let dir = tempfile::tempdir().unwrap();
        for name in ["seated", "named"] {
            let at = dir.path().join(desks_dir::INDICATORS).join(name);
            for text in ["// one\n", "// two\n", "// three\n"] {
                desks_dir::write_version(&at, "rs", 0, text, "").unwrap();
            }
            desks_dir::seat(&at, Some(2)).unwrap();
        }
        let mut desk = Desk::new(PaneLayout::create());
        desk.watches
            .push(alert(json!({"when": "above", "price": 1.0,
            "of": {"indicator": {"name": "named@3", "params": {}, "plot": "t"}}})));
        let read = of(&desk, Some(dir.path()));
        let carried: Vec<(&str, &str)> = (read.recipe.customs.iter())
            .map(|c| (c.name.as_str(), c.source.as_str()))
            .collect();
        assert_eq!(carried, [("named", "// three\n"), ("seated", "// two\n")]);
    }

    /// A saved playbook is the recipe's, as `playbooks/write` held it.
    #[test]
    fn a_desk_with_a_saved_playbook_reads_back_with_it() {
        let dir = tempfile::tempdir().unwrap();
        let written: playbooks::Written = serde_json::from_value(json!({
            "id": "highest", "question": "Which is highest?",
            "steps": [{"table": {"as": "t", "universe": {"list": ["equity:SIMA"]}, "columns": ["last"]}}],
            "when": "Asked which is highest.", "say": "Each last.", "never": "A target.",
            "keep": "The table."}))
        .expect("a playbook");
        playbooks::write(dir.path(), &written).expect("saved");
        let desk = Desk::new(PaneLayout::create());
        assert_eq!(of(&desk, Some(dir.path())).recipe.playbooks, [written]);
        assert!(of(&desk, None).recipe.playbooks.is_empty());
    }

    /// A revision of a study carried 2 reads `carried` 3: its root's 2 plus
    /// the lineage's two studies here, less one.
    #[test]
    fn carried_is_the_lineages_count_less_one() {
        let dir = tempfile::tempdir().unwrap();
        let (t, root) = asked(dir.path());
        let path = |id: &str| dir.path().join(STUDIES).join(format!("{id}.json"));
        let stamp = |id: &str, root: &str| {
            let mut stored: Value =
                serde_json::from_slice(&std::fs::read(path(id)).unwrap()).unwrap();
            stored["root"] = root.into();
            stored["carried"] = 2.into();
            std::fs::write(path(id), stored.to_string()).unwrap();
        };
        stamp(&root, &root);
        let revision = mint("study");
        run::plant(dir.path(), &revision, record(&t), None, &[]).expect("planted");
        stamp(&revision, &root);
        let read = of(&kept(&t, &revision), Some(dir.path()));
        let Some(Step::Study(study)) = read.recipe.tools.last() else {
            panic!("a study");
        };
        assert_eq!(study["carried"], 3);
    }

    /// An ended alert names no column: the table only it read is no tool,
    /// and nothing keeps it current.
    #[test]
    fn the_visitor_skips_an_ended_alerts_columns() {
        let dir = tempfile::tempdir().unwrap();
        let (t, s) = asked(dir.path());
        let (u, _) = asked(dir.path());
        let mut desk = kept(&t, &s);
        let mut ended = alert(json!({"when": "below", "price": 3.0,
            "of": {"tool": {"table": u, "column": "rank"}}}));
        ended.state = State::Expired;
        desk.watches.push(ended);
        let tables: Vec<&str> = (desk.columns())
            .filter_map(|named| match named.column {
                ColumnRef::Tool(tool) => Some(tool.table.as_str()),
                ColumnRef::Product(_) => None,
            })
            .collect();
        assert_eq!(tables, [t.as_str(), t.as_str()]);
        assert!(!stock_panes::named(&desk).contains(&crate::study::runs::Kept::Table(u.clone())));
        let read = of(&desk, Some(dir.path()));
        assert_eq!(read.recipe.tools.len(), 3, "{:?}", read.recipe.tools);
    }

    /// A card whose study is no longer stored carries neither tool: its
    /// props read back `null`, and nothing would name its table.
    #[test]
    fn a_card_missing_its_study_carries_no_tool() {
        let dir = tempfile::tempdir().unwrap();
        let (t, s) = asked(dir.path());
        let (u, _) = asked(dir.path());
        let mut desk = kept(&t, &s);
        let grid = desk.layout.as_grid_mut().expect("a grid");
        grid.replace_pane(
            3,
            Box::new(KindPane {
                id: 3,
                kind: PaneKindRecord::Plugin(CARD.into()),
                props: json!({"study": mint("study"), "table": u}),
                unread: None,
            }),
        );
        let recipe = serde_json::to_value(&of(&desk, Some(dir.path())).recipe).unwrap();
        checked(recipe.clone()).expect("checks");
        let b = &recipe["layouts"][0]["tree"]["split"]["b"]["stack"]["panes"];
        assert_eq!(b[1]["props"], Value::Null);
    }

    /// Props this Taji cannot read are read back as stored, whatever they name.
    #[test]
    fn a_pane_this_taji_cannot_read_reads_back_as_stored() {
        let dir = tempfile::tempdir().unwrap();
        let (t, s) = asked(dir.path());
        let mut desk = kept(&t, &s);
        let newer = json!({"study": s, "table": t, "part": "gauge"});
        let grid = desk.layout.as_grid_mut().expect("a grid");
        grid.replace_pane(
            3,
            Box::new(KindPane {
                id: 3,
                kind: PaneKindRecord::Plugin(CARD.into()),
                props: newer.clone(),
                unread: None,
            }),
        );
        let recipe = serde_json::to_value(&of(&desk, Some(dir.path())).recipe).unwrap();
        let b = &recipe["layouts"][0]["tree"]["split"]["b"]["stack"]["panes"];
        assert_eq!(b[1]["props"], newer);
    }

    /// A card whose study's spec no longer reads carries no tool, and
    /// `left_out` names the study.
    #[test]
    fn a_card_whose_study_no_longer_reads_is_named_left_out() {
        let dir = tempfile::tempdir().unwrap();
        let (t, s) = asked(dir.path());
        let path = dir.path().join(STUDIES).join(format!("{s}.json"));
        let mut stored: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        stored["spec"]["split"] = json!({"column": "iv", "above": 0});
        std::fs::write(&path, stored.to_string()).unwrap();
        let read = of(&kept(&t, &s), Some(dir.path()));
        let said = format!("study {s}: {}", crate::study::runs::UNREAD);
        assert!(read.left_out.contains(&said), "{:?}", read.left_out);
        let recipe = serde_json::to_value(&read.recipe).unwrap();
        let b = &recipe["layouts"][0]["tree"]["split"]["b"]["stack"]["panes"];
        assert_eq!(b[1]["props"], Value::Null);
    }

    /// `kept`, its chart holding a layer of a plugin nobody holds whose
    /// `study` is a second stored study, and a pane of that plugin.
    #[test]
    fn a_disabled_plugins_layer_and_pane_check_and_judge_their_panes() {
        use crate::recipe::{Ground, PaneState, State as Judged, check, pane_states, plan};
        use taji_chart_objects::ObjectId;
        use taji_chart_objects::source::{ChartObjectSource, ObjectOwner};
        let dir = tempfile::tempdir().unwrap();
        let (t, s) = asked(dir.path());
        let (_, other) = asked(dir.path());
        let mut desk = kept(&t, &s);
        let host = taji_indicators_host::IndicatorHost::of(taji_indicators::defs::DEFS);
        let source = ChartObjectSource {
            owner: ObjectOwner::User,
            desk_id: desk.id,
            model: None,
            turn_id: None,
        };
        let layer = host.held(
            ObjectId::new(),
            source,
            "acme.bands".into(),
            json!({"study": other}),
        );
        let grid = desk.layout.as_grid_mut().expect("a grid");
        (grid.chart_pane_mut(1).expect("the chart"))
            .engine_mut(taji_chart::DirtyReasons::empty())
            .chart_objects_mut()
            .add(layer)
            .expect("seats");
        grid.insert_pane_with(4, |id| {
            Box::new(KindPane {
                id,
                kind: PaneKindRecord::Plugin("acme.flow".into()),
                props: Value::Null,
                unread: None,
            })
        });
        let stack = |panes: Vec<u32>| tree::Node::Stack {
            active: panes[0],
            panes,
        };
        grid.set_workspace_layout(Tree {
            root: tree::Node::Split {
                id: 10,
                dir: Dir::Col,
                at: 14,
                a: Box::new(stack(vec![1])),
                b: Box::new(stack(vec![2, 3, 4])),
            },
            focused: 1,
        })
        .expect("a tree");

        let world = crate::recipe::tests::world();
        let ground = Ground {
            world: &world,
            host: &host,
            chart: (crate::it("equity:SIMA"), Timeframe::Daily),
            settings: None,
            now: NOW,
        };
        let read = of(&desk, Some(dir.path()));
        let checked = check(&read.recipe, &ground).expect("checks");
        assert_eq!(
            checked.not_built,
            ["layouts[0].pane[0].indicators[0]", "layouts[0].pane[3]"]
        );
        let items = plan(&checked, &world);
        let states = pane_states(&desk, &Shelf::load(dir.path()), &ground, &|_| None);
        let judged = |k: usize| {
            let item = (items.iter())
                .find(|item| item.path == format!("layouts[0].pane[{k}]"))
                .expect("an item");
            PaneState {
                state: item.state,
                sentence: Some(item.sentence.clone()),
                would: Vec::new(),
            }
        };
        assert_eq!(
            states.into_iter().collect::<Vec<_>>(),
            [
                (1, judged(0)),
                (2, judged(1)),
                (3, judged(2)),
                (4, judged(3))
            ]
        );
        assert_eq!(
            judged(3),
            PaneState {
                state: Judged::NotBuilt,
                sentence: Some("Not built: no pane acme.flow".into()),
                would: Vec::new(),
            }
        );
    }

    /// A docked view is judged by its parts: `not_built` in the words of the
    /// one nobody holds, else `no_data` naming who would serve what it lacks.
    #[test]
    fn a_docked_view_is_judged_by_its_parts() {
        use crate::plugin::readiness::{Server, World};
        use crate::recipe::{Ground, State as Judged, pane_states};
        use taji_brokerage::{DataProduct, InstrumentClass::Equity};
        let mut world = World {
            servers: vec![Server {
                id: "far",
                name: "FAR".into(),
                reads: &[(Equity, DataProduct::Quotes, taji_plugin::vendor::Span::Now)],
                fills: &[],
                unclassed: &[],
                metered: false,
                linked: false,
                on: false,
            }],
            ..crate::recipe::tests::world()
        };
        let ui = world.plugins[0].ui.as_mut().expect("its [ui]");
        let mut pane = ui.panes[0].clone();
        pane.kind = crate::stock_panes::VIEW.into();
        ui.panes.push(pane);
        let host = taji_indicators_host::IndicatorHost::of(taji_indicators::defs::DEFS);
        let ground = Ground {
            world: &world,
            host: &host,
            chart: (crate::it("equity:SIMA"), Timeframe::Daily),
            settings: None,
            now: NOW,
        };
        let judged = |parts: Value| {
            let mut grid = PaneLayout::create();
            grid.insert_pane_with(1, |id| {
                Box::new(KindPane {
                    id,
                    kind: PaneKindRecord::Plugin(crate::stock_panes::VIEW.into()),
                    props: json!({"root": {"type": "stack", "children": parts}}),
                    unread: None,
                })
            });
            grid.set_workspace_layout(Tree {
                root: tree::Node::Stack {
                    active: 1,
                    panes: vec![1],
                },
                focused: 1,
            })
            .expect("a tree");
            let states = pane_states(&Desk::new(grid), &Shelf::default(), &ground, &|_| None);
            let view = states[&1].clone();
            (view.state, view.sentence.expect("a sentence"), view.would)
        };
        let bid = json!({"type": "tick", "value": {"product": "quotes", "words": {"symbols": "equity:SIMA"}, "column": "bid"}});
        let net = json!({"type": "tick", "value": {"product": "gone.flow", "column": "net"}});
        assert_eq!(
            judged(json!([bid, net])),
            (
                Judged::NotBuilt,
                "Not built: no product gone.flow".into(),
                Vec::new()
            )
        );
        assert_eq!(
            judged(json!([bid])),
            (
                Judged::NoData,
                "Needs quotes on equities: link FAR".into(),
                vec!["far".into()]
            )
        );
    }

    /// A table or card over a stored tool is judged by the tool on the
    /// layout: `no_data` where a column's read has no linked provider,
    /// `not_built` once its file is gone.
    #[test]
    fn a_table_or_card_over_a_stored_tool_is_judged_by_the_tool() {
        use crate::plugin::readiness::Server;
        use crate::recipe::{Ground, State as Judged, pane_states};
        use taji_brokerage::{DataProduct, InstrumentClass::Equity};
        use taji_plugin::vendor::Span;
        let dir = tempfile::tempdir().unwrap();
        let (t, s) = asked(dir.path());
        let host = taji_indicators_host::IndicatorHost::of(taji_indicators::defs::DEFS);
        let bars = crate::plugin::readiness::World {
            servers: vec![Server {
                id: "on",
                name: "ON".into(),
                reads: &[(Equity, DataProduct::Bars, Span::History)],
                fills: &[],
                unclassed: &[],
                metered: false,
                linked: true,
                on: true,
            }],
            ..crate::recipe::tests::world()
        };
        let ground = Ground {
            world: &bars,
            host: &host,
            chart: (crate::it("equity:SIMA"), Timeframe::Daily),
            settings: None,
            now: NOW,
        };
        let ready = pane_states(&kept(&t, &s), &Shelf::load(dir.path()), &ground, &|_| None);
        assert_eq!(
            (ready[&2].state, ready[&3].state),
            (Judged::Ready, Judged::Ready),
            "{ready:?}"
        );

        let c = mint("table");
        let chains = serde_json::from_value(json!({"as": "c",
            "universe": {"list": ["equity:SIMA"]}, "columns": [{"statistic": "iv"}]}))
        .expect("a table spec");
        table::plant(dir.path(), &c, chains, None, NOW).expect("planted");
        let short = pane_states(&kept(&c, &s), &Shelf::load(dir.path()), &ground, &|_| None);
        assert_eq!(short[&2].state, Judged::NoData, "{short:?}");

        std::fs::remove_file(dir.path().join(TABLES).join(format!("{t}.json"))).unwrap();
        let gone = pane_states(&kept(&t, &s), &Shelf::load(dir.path()), &ground, &|_| None);
        assert_eq!(
            (gone[&2].state, gone[&3].state),
            (Judged::NotBuilt, Judged::NotBuilt),
            "{gone:?}"
        );
        assert_eq!(gone[&2].sentence, Some(format!("Not built: no table {t}")));
    }

    /// A table or card over a product is judged by it, titled or not: over
    /// a written product, `live` or `fault` off its version seated; over a
    /// product no enabled plugin owns, `not_built`; over one whose declared
    /// needs no linked, on provider serves, `no_data` with who would; over a
    /// written product whose version seated no longer loads, `stale`.
    #[test]
    fn a_table_or_card_is_judged_by_its_product() {
        use crate::plugin::readiness::{Server, Writing};
        use crate::recipe::{Ground, State as Judged, pane_states};
        use crate::written::health::{FaultKind, HealthFault, HealthRead, HealthState, Seated};
        use taji_brokerage::{DataProduct, InstrumentClass::Equity};
        use taji_plugin::vendor::Span;
        let mut grid = PaneLayout::create();
        grid.insert_pane_with(1, |id| {
            Box::new(taji_chart::ChartPane::new(
                id,
                taji_chart::ChartEngine::new(800.0, 600.0),
                taji_chart::ChartBinding::new(crate::it("equity:SIMA"), Timeframe::Daily),
            ))
        });
        let panes = [
            (
                2,
                TABLE,
                json!({"source": {"product": "mine.levels"}, "title": "My levels"}),
            ),
            (3, CARD, json!({"product": "mine.levels", "columns": ["v"]})),
            (
                4,
                TABLE,
                json!({"source": {"product": "gone.levels"}, "title": "Gone"}),
            ),
            (
                5,
                TABLE,
                json!({"source": {"product": "taji.sessions"}, "title": "Gaps"}),
            ),
            (
                6,
                TABLE,
                json!({"source": {"product": "old.levels"}, "title": "Old"}),
            ),
        ];
        for (id, kind, props) in panes.clone() {
            grid.insert_pane_with(id, |id| {
                Box::new(KindPane {
                    id,
                    kind: PaneKindRecord::Plugin(kind.into()),
                    props,
                    unread: None,
                })
            });
        }
        grid.set_workspace_layout(Tree {
            root: tree::Node::Split {
                id: 10,
                dir: Dir::Col,
                at: 14,
                a: Box::new(tree::Node::Stack {
                    active: 1,
                    panes: vec![1],
                }),
                b: Box::new(tree::Node::Stack {
                    active: 2,
                    panes: panes.iter().map(|(id, _, _)| *id).collect(),
                }),
            },
            focused: 1,
        })
        .expect("a tree");
        let desk = Desk::new(grid);

        let mine = taji_plugin::Manifest::parse(&crate::plugin::tests::levels("mine"));
        let world = crate::plugin::readiness::World {
            shipped: Vec::new(),
            servers: vec![Server {
                id: "off",
                name: "OFF".into(),
                reads: &[(Equity, DataProduct::Bars, Span::History)],
                fills: &[],
                unclassed: &[],
                metered: false,
                linked: true,
                on: false,
            }],
            plugins: [crate::recipe::tests::world().plugins, vec![mine]].concat(),
            written: vec![Writing {
                product: "mine.levels".into(),
                name: "mine@2".into(),
                reach: None,
                checking: None,
                unlinked: None,
            }],
        };
        let host = taji_indicators_host::IndicatorHost::of(taji_indicators::defs::DEFS);
        let ground = Ground {
            world: &world,
            host: &host,
            chart: (crate::it("equity:SIMA"), Timeframe::Daily),
            settings: None,
            now: NOW,
        };
        let fault = |kind: FaultKind, message: &str, version| HealthFault {
            at_utc: NOW,
            place: None,
            kind,
            message: message.into(),
            line: None,
            column: None,
            version: Some(version),
            read: (kind == FaultKind::Throw).then(|| HealthRead {
                product: "mine.levels".into(),
                words: BTreeMap::new(),
            }),
        };
        let judge = |thrown: bool| {
            pane_states(&desk, &Shelf::default(), &ground, &|id| match id {
                "mine" => Some(Seated {
                    name: "mine@2".into(),
                    state: HealthState::Live,
                    fault: None,
                    thrown: thrown
                        .then(|| fault(FaultKind::Throw, "boom", 2))
                        .into_iter()
                        .collect(),
                }),
                "old" => Some(Seated {
                    name: "old@1".into(),
                    state: HealthState::Fault,
                    fault: Some(fault(FaultKind::Stale, "old@1 no longer loads", 1)),
                    thrown: Vec::new(),
                }),
                _ => None,
            })
        };
        let live = judge(false);
        assert_eq!(
            (live[&2].state, live[&3].state),
            (Judged::Live, Judged::Live),
            "{live:?}"
        );
        let thrown = judge(true);
        assert_eq!(
            (thrown[&2].state, thrown[&3].state),
            (Judged::Fault, Judged::Fault),
            "{thrown:?}"
        );
        assert_eq!(live[&4].state, Judged::NotBuilt, "{live:?}");
        assert_eq!(
            live[&4].sentence.as_deref(),
            Some("Not built: no product gone.levels")
        );
        assert_eq!(
            (live[&5].state, &live[&5].would),
            (Judged::NoData, &vec!["off".to_owned()]),
            "{live:?}"
        );
        assert_eq!(live[&6].state, Judged::Stale, "{live:?}");
    }
}
