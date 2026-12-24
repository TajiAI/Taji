//! The recipe: a whole desk as one document, `POST /verb/desks/new`'s
//! `recipe` and a playbook's `## Desk`. It is symbolic and carries no kernel
//! id: panes sit inline in each layout's tree, a tool is a playbook step named
//! by its `as`, a custom by its bare name. What a desk keeps that no recipe
//! can say (drawings, answers, the account) is left out.
//!
//! [`check`] holds a recipe to the verbs' own validators before anything is
//! minted or written, every failure in one answer, and states its canonical
//! form. Unlike boot, it refuses what is malformed; like boot, it admits
//! what nobody holds (a `<plugin>.<word>` pane, a binding, a product column
//! or operand), marked `not_built`. [`of`] reads a desk back as a recipe.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use taji_brokerage::{DataProduct, Subject};
use taji_chart_objects::registry::IndicatorRegistry;
use taji_chart_objects::source::{ChartObjectSource, ObjectOwner};
use taji_chart_objects::{DeskId, ObjectId};
use taji_indicators::manifest::Manifest;
use taji_indicators_host::customs::{Customs, Version};
use taji_indicators_host::{Found, IndicatorHost};
use taji_pane_layout::desk::{Link, Sync};
use taji_pane_layout::persist::capture_shelf;
use taji_pane_layout::tree::{self, Dir};
use taji_pane_layout::{
    Desk, DeskLayoutRecord, Listed, Operand, PaneKindRecord, ProductColumn, Trigger, Watch,
    WatchColumn, Watchlists,
};
use taji_plugin::Need;
use taji_types::Timeframe;

mod build;
mod of;
pub use build::{Built, Tool, built};
pub use of::of;

use crate::playbooks::{self, Step, Written};
use crate::plugin::readiness::{self, NeedPlan, World};
use crate::stock_panes::{
    self, CardProps, NodeStatus, Refused, TableProps, TableSource, ViewProps,
};
use crate::study::shelf::Shelf;
use crate::study::{Events, Spec};
use crate::table::{self, Table};
use crate::watches::{self, AlertSpec};

/// A desk as one document.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "RecipeDesk")]
pub struct Recipe {
    /// At least one, in strip order.
    pub layouts: Vec<Layout>,
    /// The layout shown, an index of `layouts`.
    #[serde(default)]
    pub active: usize,
    /// Each `{table: …}`, `{rank: …}` or `{study: …}` step, as `playbooks/run`
    /// takes it; each table and study with a unique `as`. A playbook's
    /// `## Desk` with none takes the playbook's own steps.
    #[serde(default)]
    pub tools: Vec<Step>,
    #[serde(default)]
    pub customs: Vec<Custom>,
    /// Each as `watches/add` takes it; an indicator operand names a custom bare.
    #[serde(default)]
    pub alerts: Vec<AlertSpec>,
    /// The active watchlist's rows.
    #[serde(default)]
    pub watchlist: Vec<Listed>,
    #[serde(default)]
    pub watchlists: Watchlists,
    /// The trader's own playbooks, saved on the desk.
    #[serde(default)]
    pub playbooks: Vec<Written>,
}

/// A desk read back as a recipe, with what it leaves out.
#[derive(Debug, Clone, PartialEq, Serialize, JsonSchema)]
pub struct DeskRecipe {
    pub recipe: Recipe,
    /// What the desk holds that the recipe does not carry, each in a
    /// sentence: drawings and the alerts on them, a popup, a chart's view or
    /// frozen window, a card's question, on-focus count and count since
    /// Keep, an alert ended, an alert's start of the agent, another version
    /// of a custom, a custom's expected answers.
    pub left_out: Vec<String>,
}

/// One named layout.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "RecipeLayout")]
pub struct Layout {
    /// Its name on the strip.
    pub name: String,
    /// `null` for an empty canvas.
    pub tree: Option<Node>,
    #[serde(default)]
    pub sync: Sync,
}

/// A layout's tree: a split of two, or a stack of tabs.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
#[schemars(rename = "RecipeNode")]
pub enum Node {
    /// Two nodes either side of a line.
    Split {
        /// `row`: `a` left of `b`; `col`: `a` above `b`.
        dir: Dir,
        /// The boundary's canvas line along `dir`, of the 24.
        at: u8,
        a: Box<Node>,
        b: Box<Node>,
    },
    /// Tabs.
    Stack {
        /// The tabs, in tab order.
        panes: Vec<Pane>,
        /// The tab drawn, an index of `panes`.
        #[serde(default)]
        active: usize,
    },
}

/// One pane, inline in its stack.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "RecipePane")]
pub struct Pane {
    /// A core kind, or `<plugin>.<word>`.
    pub kind: PaneKindRecord,
    /// The kind's props; a `taji.table`'s and a `taji.card`'s name tools by `as`.
    #[serde(default)]
    pub props: Option<Value>,
    /// A chart's item, `kind:key`; absent, the active chart's.
    #[serde(default)]
    #[schemars(with = "Option<String>")]
    pub symbol: Option<Subject>,
    /// A chart's interval; absent, the active chart's.
    #[serde(default)]
    #[schemars(with = "Option<String>")]
    pub timeframe: Option<Timeframe>,
    /// The link group.
    #[serde(default)]
    pub link: Option<Link>,
    /// The tool the user had this pane in, as they know it: `Thinkorswim`. 1 to 40 characters, not blank; the pane's head names it.
    #[serde(default)]
    pub from: Option<String>,
    /// A chart's indicators and layers, in z order.
    #[serde(default)]
    pub indicators: Vec<Binding>,
}

/// An indicator or layer bound on a chart.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "RecipeIndicator")]
pub struct Binding {
    /// A built-in's or a plugin's id, or a custom's bare name.
    pub definition: String,
    /// Its settings; absent ones take the definition's defaults.
    #[serde(default)]
    pub params: Map<String, Value>,
    /// Drawn; `true` unless stated.
    #[serde(default = "shown")]
    pub visible: bool,
}

fn shown() -> bool {
    true
}

/// A custom indicator, carried as its source.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "RecipeCustom")]
pub struct Custom {
    /// The bare name a binding or an operand takes it by.
    pub name: String,
    /// Its Rust source.
    pub source: String,
}

/// What a recipe is checked against beside itself.
pub struct Ground<'a> {
    /// The providers and enabled plugins: which pane kinds are held.
    pub world: &'a World,
    /// The indicator registry bindings, plots and operands resolve through,
    /// then the recipe's own customs.
    pub host: &'a IndicatorHost,
    /// What a chart naming no symbol or timeframe takes: the active Desk's
    /// focused chart's, else `TAJI_SYMBOL`'s, as a plain `desks/new` does.
    pub chart: (Subject, Timeframe),
    /// The sessions an alert's chart reads by class ([`watches::chart_session`]).
    pub settings: Option<&'a crate::wire::settings::Settings>,
    pub now: i64,
}

/// A recipe [`check`] passed.
#[derive(Debug)]
pub struct Checked {
    /// The canonical form: tools as tables in `as` order, each followed by
    /// its ranks, then studies in `as` order; customs by name; playbooks by
    /// id; and the recipe's own defaults filled (a chart's symbol and
    /// timeframe, a product column's words); each tool and alert as [`of`]
    /// reads it back, a tool's spec otherwise as posted.
    pub recipe: Recipe,
    /// Each item nobody holds, by path: built as "Not built" in a dry run,
    /// refused at a build, a pane excepted (built drawing "Not built").
    pub not_built: Vec<String>,
    /// Each custom by name, compiled and checked: what a build holds.
    pub customs: Vec<(String, Manifest)>,
    /// Each custom's definition, in `customs`' order: kept by the build that
    /// stores it, else dropped with this.
    pub compiled: Vec<crate::customs::Scratch>,
    /// Each alert as checked, in `recipe.alerts`' order, its tools by name:
    /// what a build holds. One nobody holds is not here.
    pub watches: Vec<Watch>,
}

/// One failure: the item's path (`layouts[0].pane[2]`, `tools.t`,
/// `alerts[1]`) and why.
pub type Refusal = (String, String);

/// Why a tool appears in a recipe nothing names.
const UNNAMED: &str = "nothing names it: a pane, a {tool} operand or column, a study layer or a carried rank study names a tool";
/// Why a recipe's tool may not revise a study.
const REVISES: &str = "a recipe carries lineage as `carried`";

/// `recipe` held to the verbs' own validators: tools to
/// [`playbooks::check`] and [`table::planned`] (each plot resolved, each
/// rank's weights against the checked columns, a rank study's table ranked);
/// panes to [`stock_panes::check`] and the pane kinds; bindings to the
/// registry; customs to [`crate::customs::named`] and the custom compile;
/// alerts to [`watches::adding`] and [`watches::checked`]; watchlist columns
/// to [`crate::watchlist::checked`]; every name a tool, custom or `$param`
/// takes resolved. Nothing is minted, written or held.
///
/// # Errors
/// Every failure, each at its path.
pub fn check(recipe: &Recipe, ground: &Ground) -> Result<Checked, Vec<Refusal>> {
    let mut c = Checking {
        ground,
        desk: DeskId::new(),
        host: ground.host.clone(),
        refused: Vec::new(),
        not_built: Vec::new(),
        named: BTreeSet::new(),
        tables: BTreeMap::new(),
        studies: BTreeMap::new(),
    };
    c.host.customs = Arc::new(Customs::default());
    let mut out = recipe.clone();
    c.unbound(recipe);
    if recipe.layouts.is_empty() {
        c.refuse("layouts", "a recipe holds one layout or more".into());
    } else if recipe.active >= recipe.layouts.len() {
        c.refuse(
            "active",
            format!("one of the {} layouts", recipe.layouts.len()),
        );
    }
    let named: BTreeSet<&str> = recipe.customs.iter().map(|c| c.name.as_str()).collect();
    let mut bare = |definition: &str| {
        of::pinned(definition, |name| named.contains(name))
            .map_or(definition, |(name, _)| name)
            .to_owned()
    };
    let (customs, compiled) = c.customs(&mut out.customs);
    c.tools(&mut out.tools, &mut bare);
    let chart = c.layouts(&mut out.layouts, recipe.active);
    let watches = c.alerts(&mut out.alerts, chart, &mut bare);
    c.columns(&mut out.watchlists.columns);
    c.playbooks(&mut out.playbooks);
    c.unnamed(&out.tools);
    if c.refused.is_empty() {
        Ok(Checked {
            recipe: out,
            not_built: c.not_built,
            customs,
            compiled,
            watches,
        })
    } else {
        Err(c.refused)
    }
}

/// `desk`, a `playbook`'s `## Desk`, bound to `bound` (its params, given or
/// defaulted): its tools the playbook's own steps where it names none, each
/// study with `each_event` where the playbook's card leads with it
/// ([`playbooks::each_event`]), each `$name` substituted through the whole
/// block, a view's own aside ([`bound_view`]).
///
/// # Errors
/// A block that is no recipe once substituted.
pub fn played(
    desk: &Recipe,
    playbook: &playbooks::Recipe,
    bound: &Map<String, Value>,
) -> Result<Recipe, String> {
    let mut desk = desk.clone();
    if desk.tools.is_empty() {
        desk.tools.clone_from(&playbook.steps);
        if playbooks::each_event(playbook) {
            for step in &mut desk.tools {
                if let Step::Study(Value::Object(body)) = step {
                    body.insert("each_event".into(), Value::Bool(true));
                }
            }
        }
    }
    let value = serde_json::to_value(&desk).map_err(|e| e.to_string())?;
    let mut played: Recipe =
        serde_json::from_value(playbooks::substituted(&value, bound)).map_err(|e| e.to_string())?;
    for (pane, written) in played.panes_mut().into_iter().zip(desk.panes_mut()) {
        if stock_panes::word(&pane.kind) == stock_panes::VIEW {
            pane.props = written.props.as_ref().map(|props| bound_view(props, bound));
        }
    }
    Ok(played)
}

/// A view's `props` with `bound` in them: a `$name` one of its own params has
/// is that param's, whose `default` alone takes the value `bound` has for it.
fn bound_view(props: &Value, bound: &Map<String, Value>) -> Value {
    let own = props.get("params").and_then(Value::as_object);
    let mut rest = bound.clone();
    rest.retain(|name, _| !own.is_some_and(|own| own.contains_key(name)));
    let mut out = playbooks::substituted(props, &rest);
    for (name, param) in own.into_iter().flatten() {
        if let Some(default) = param.get("default") {
            out["params"][name]["default"] = playbooks::substituted(default, bound);
        }
    }
    out
}

impl Recipe {
    /// Its layouts' panes, in order.
    fn panes_mut(&mut self) -> Vec<&mut Pane> {
        let mut panes = Vec::new();
        for tree in self.layouts.iter_mut().filter_map(|l| l.tree.as_mut()) {
            tree.panes_mut(&mut panes);
        }
        panes
    }
}

/// Route words a playbook id would shadow under `desk/<id>/playbooks/`.
const ROUTE_WORDS: [&str; 3] = ["run", "runs", "write"];

/// Why `one`, a playbook saved on `desk` (`playbooks/write`, a recipe's
/// `playbooks`), cannot be: an id that is no file stem, or that a shipped
/// playbook or a route word takes; a file that would not read back as posted
/// ([`Written::file`]); what a run's [`playbooks::check`] refuses at its
/// defaults, a param with none left to the run and card layers resolved
/// through `host`; and its `## Desk`, bound to those defaults ([`played`]), as
/// [`check`] refuses it. Each at its path
/// under the playbook: `""` itself, `desk[.<path>]` its desk's. None when it
/// holds.
#[must_use]
pub fn saved(one: &Written, ground: &Ground, host: &IndicatorHost, desk: DeskId) -> Vec<Refusal> {
    if !playbook_id(&one.id) {
        return vec![(String::new(), "an id is [a-z][a-z0-9-], 64 at most".into())];
    }
    if playbooks::shipped().any(|p| p.id == one.id) || ROUTE_WORDS.contains(&one.id.as_str()) {
        return vec![(String::new(), format!("{} is taken", one.id))];
    }
    let mut refused: Vec<Refusal> = one
        .file()
        .err()
        .map(|why| (String::new(), why))
        .into_iter()
        .collect();
    let recipe = playbooks::Recipe {
        params: one.params.clone(),
        steps: one.steps.clone(),
        card: one.card.clone(),
    };
    let layer = |layer: &_| playbooks::leasable(host, desk, layer);
    let bound = match playbooks::check(&recipe, &BTreeMap::new(), ground.now, &layer) {
        Ok((bound, _)) => bound,
        Err(why) => {
            refused.push((String::new(), why));
            return refused;
        }
    };
    let Some(desk) = &one.desk else {
        return refused;
    };
    match played(desk, &recipe, &bound).map(|desk| check(&desk, ground)) {
        Err(why) => refused.push(("desk".into(), why)),
        Ok(Err(desk)) => {
            refused.extend(desk.into_iter().map(|(at, why)| (under("desk", &at), why)))
        }
        Ok(Ok(_)) => {}
    }
    refused
}

/// `at` under `path`: `path` itself where `at` is empty.
fn under(path: &str, at: &str) -> String {
    match at {
        "" => path.to_owned(),
        at => format!("{path}.{at}"),
    }
}

struct Checking<'a> {
    ground: &'a Ground<'a>,
    /// The Desk the recipe's customs are held under, in `host` alone.
    desk: DeskId,
    /// `ground.host` with the recipe's customs in place of every Desk's.
    host: IndicatorHost,
    refused: Vec<Refusal>,
    not_built: Vec<String>,
    /// Each tool something names, by `as`.
    named: BTreeSet<String>,
    /// Each table tool as it will be planted: its columns, title and rank.
    tables: BTreeMap<String, Arc<Table>>,
    /// Each study tool, and the table its `events.rank` names.
    studies: BTreeMap<String, Option<String>>,
}

impl Checking<'_> {
    fn refuse(&mut self, path: impl Into<String>, why: String) {
        self.refused.push((path.into(), why));
    }

    /// A `$name` left anywhere a recipe is read: only a playbook's `## Desk`
    /// takes params, substituted before it is checked ([`played`]).
    fn unbound(&mut self, recipe: &Recipe) {
        let mut recipe = recipe.clone();
        // A view declares its own params, which its check holds each `$name` to.
        for pane in recipe.panes_mut() {
            if stock_panes::word(&pane.kind) == stock_panes::VIEW {
                pane.props = None;
            }
        }
        let mut value = serde_json::to_value(&recipe).expect("plain data renders");
        if let Some(members) = value.as_object_mut() {
            members.remove("customs");
            members.remove("playbooks");
            for alert in (members.get_mut("alerts").and_then(Value::as_array_mut))
                .into_iter()
                .flatten()
            {
                if let Some(alert) = alert.as_object_mut() {
                    alert.remove("message");
                    alert.remove("name");
                }
            }
        }
        let mut names = BTreeSet::new();
        playbooks::references(&value, &mut names);
        for name in names {
            self.refuse(
                format!("${name}"),
                "names no param: a recipe takes params only as a playbook's desk".into(),
            );
        }
    }

    /// Each custom named, compiled and checked, held under `desk` in `host`
    /// at version 1, as a build writes it, and its definition; sorted by name.
    fn customs(
        &mut self,
        customs: &mut [Custom],
    ) -> (Vec<(String, Manifest)>, Vec<crate::customs::Scratch>) {
        customs.sort_by(|a, b| a.name.cmp(&b.name));
        let (mut held, mut compiled) = (Vec::new(), Vec::new());
        for (k, custom) in customs.iter().enumerate() {
            let path = format!("customs.{}", custom.name);
            if customs[..k].iter().any(|other| other.name == custom.name) {
                self.refuse(path, "a second custom of this name".into());
                continue;
            }
            if let Err(why) = crate::customs::named(&self.host, self.desk, &custom.name) {
                self.refuse(path, why);
                continue;
            }
            let (scratch, manifest, report) = match crate::customs::checked(&custom.source) {
                Ok(checked) => checked,
                Err(errors) => {
                    let first = errors.first().map_or_else(String::new, |e| {
                        format!(": {}:{} {}", e.line, e.column, e.message)
                    });
                    self.refuse(path, format!("the source does not compile{first}"));
                    continue;
                }
            };
            if let Some((why, fix)) = crate::customs::failed(&report) {
                self.refuse(path, format!("{why}: {fix}"));
                continue;
            }
            self.host.customs.insert(
                Some(self.desk),
                Version {
                    name: custom.name.clone(),
                    n: 1,
                    source: custom.source.as_str().into(),
                    manifest: Some(manifest.clone()),
                    held: None,
                },
            );
            held.push((custom.name.clone(), manifest));
            compiled.push(scratch);
        }
        (held, compiled)
    }

    /// Each tool through the step check a run takes, its table planned and
    /// ranked; then the tools in canonical order, each body as `of` reads it
    /// back, its customs through `bare`.
    fn tools(&mut self, tools: &mut [Step], bare: &mut impl FnMut(&str) -> String) {
        let name = |body: &Value| body.get("as").and_then(Value::as_str).map(str::to_owned);
        let mut ranks: BTreeMap<String, table::Rank> = BTreeMap::new();
        let mut read: Vec<(usize, Step)> = Vec::new();
        let mut taken = BTreeSet::new();
        for (i, step) in tools.iter().enumerate() {
            let body = step.body();
            let path = match (step, name(body)) {
                (Step::Rank(_), _) => format!("tools[{i}]"),
                (_, Some(name)) => format!("tools.{name}"),
                _ => format!("tools[{i}]"),
            };
            if let Step::Read(_) = step {
                self.refuse(
                    path,
                    "a recipe's tools are table, rank and study steps: a read is a playbook's"
                        .into(),
                );
                continue;
            }
            if !matches!(step, Step::Rank(_)) {
                match name(body) {
                    None => {
                        self.refuse(path, "a tool names itself with as".into());
                        continue;
                    }
                    Some(name) if !taken.insert(name.clone()) => {
                        self.refuse(path, format!("as {name} is taken"));
                        continue;
                    }
                    Some(_) => {}
                }
            }
            if let Step::Rank(_) = step {
                match serde_json::from_value::<table::Rank>(body.clone()) {
                    Err(e) => self.refuse(path, e.to_string()),
                    Ok(rank) => {
                        read.push((i, Step::Rank(of::body(&rank, bare))));
                        let earlier = tools[..i].iter().any(|t| {
                            matches!(t, Step::Table(_))
                                && name(t.body()).as_deref() == Some(&rank.of)
                        });
                        if ranks.contains_key(&rank.of) {
                            self.refuse(path, format!("{} is ranked twice", rank.of));
                        } else if earlier {
                            ranks.insert(rank.of.clone(), rank);
                        } else {
                            self.refuse(
                                path,
                                format!("rank of {}: no earlier table tool is named so", rank.of),
                            );
                        }
                    }
                }
                continue;
            }
            let alone = playbooks::Recipe {
                params: BTreeMap::new(),
                steps: vec![step.clone()],
                card: None,
            };
            if let Err(why) =
                playbooks::check(&alone, &BTreeMap::new(), self.ground.now, &|_| Ok(()))
            {
                self.refuse(
                    path,
                    why.strip_prefix("step 1: ").unwrap_or(&why).to_owned(),
                );
                continue;
            }
            let as_ = name(body).expect("named above");
            match step {
                Step::Study(_) => {
                    let spec: Spec = serde_json::from_value(body.clone()).expect("checked");
                    if spec.revises.is_some() {
                        self.refuse(path, REVISES.into());
                        continue;
                    }
                    let rank = match &spec.events {
                        Events::Rank(ranked) => Some(ranked.rank.clone()),
                        _ => None,
                    };
                    read.push((i, Step::Study(of::body(&spec, bare))));
                    self.studies.insert(as_, rank);
                }
                _ => {
                    let spec: table::Spec = serde_json::from_value(body.clone()).expect("checked");
                    for (k, column) in spec.columns.iter().enumerate() {
                        if let table::Column::Plot(plot) = column {
                            let params = Value::Object(plot.params.clone());
                            let drawn =
                                watches::plotted(&plot.plot, &params, &self.host, self.desk)
                                    .and_then(|(_, plots)| match &plot.output {
                                        Some(output) if !plots.contains(output) => {
                                            Err(format!("output is one of {}", plots.join(", ")))
                                        }
                                        _ => Ok(()),
                                    });
                            if let Err(why) = drawn {
                                self.refuse(path.clone(), format!("columns[{k}]: {why}"));
                            }
                        }
                    }
                    read.push((i, Step::Table(of::body(&spec, bare))));
                    self.planned(as_, spec);
                }
            }
        }
        for (i, step) in read {
            tools[i] = step;
        }
        for (of, rank) in ranks {
            let Some(table) = self.tables.get(&of).cloned() else {
                continue;
            };
            let mut table = (*table).clone();
            if let Err(why) = table::ranked(&mut table, rank) {
                self.refuse(format!("tools.{of}.rank"), why);
            }
            self.tables.insert(of, Arc::new(table));
        }
        for (as_, rank) in self.studies.clone() {
            let Some(rank) = rank else { continue };
            match self.tables.get(&rank) {
                None => self.refuse(
                    format!("tools.{as_}"),
                    format!("events.rank {rank}: no table tool is named so"),
                ),
                Some(table) if table.rank.is_none() => {
                    self.refuse(
                        format!("tools.{as_}"),
                        format!("events.rank {rank}: the table is not ranked"),
                    );
                }
                Some(_) => {}
            }
        }
        let order = |step: &Step| -> (u8, String, u8) {
            let body = step.body();
            match step {
                Step::Table(_) => (0, name(body).unwrap_or_default(), 0),
                Step::Rank(_) => (
                    0,
                    body.get("of")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_owned(),
                    1,
                ),
                _ => (1, name(body).unwrap_or_default(), 0),
            }
        };
        tools.sort_by_key(order);
    }

    /// `spec` as its plant will hold it, unranked.
    fn planned(&mut self, as_: String, spec: table::Spec) {
        match table::planned("", spec, None, self.ground.now) {
            Ok(table) => {
                self.tables.insert(as_, Arc::new(table));
            }
            Err(why) => self.refuse(format!("tools.{as_}"), why),
        }
    }

    /// Each layout's tree and panes; the chart an alert reads, the first of
    /// the active layout's, else the ground's.
    fn layouts(&mut self, layouts: &mut [Layout], active: usize) -> (Subject, Timeframe) {
        let mut chart = None;
        for (i, layout) in layouts.iter_mut().enumerate() {
            let Some(node) = &mut layout.tree else {
                continue;
            };
            let mut ids = 0;
            let root = shaped(node, &mut ids);
            let valid = tree::Tree { root, focused: 1 }.is_valid();
            if !valid {
                self.refuse(
                    format!("layouts[{i}].tree"),
                    format!("each split's at leaves {} lines a side and each stack's active is one of its panes", tree::MIN),
                );
            }
            let mut panes = Vec::new();
            node.panes_mut(&mut panes);
            for (k, pane) in panes.into_iter().enumerate() {
                let path = format!("layouts[{i}].pane[{k}]");
                if let Some(held) = self.pane(&path, pane)
                    && i == active
                    && chart.is_none()
                {
                    chart = Some(held);
                }
            }
        }
        chart.unwrap_or_else(|| self.ground.chart.clone())
    }

    /// One pane: its kind held or `not_built`, its props its kind's naming
    /// tools there are, a chart's item and interval filled and its bindings
    /// through the registry; a chart's item and interval.
    fn pane(&mut self, path: &str, pane: &mut Pane) -> Option<(Subject, Timeframe)> {
        let word = stock_panes::word(&pane.kind);
        if let PaneKindRecord::Plugin(kind) = &pane.kind
            && !kind.contains('.')
        {
            self.refuse(
                path,
                format!(
                    "{kind} is no pane kind: built-in kinds: {}; a plugin's is <plugin>.<word>",
                    crate::catalog::core_kinds()
                ),
            );
            return None;
        }
        if (pane.from.as_deref())
            .is_some_and(|from| from.trim().is_empty() || from.chars().count() > 40)
        {
            self.refuse(path, "from is 1 to 40 characters, not blank".into());
        }
        if !held(self.ground.world, &pane.kind) {
            self.not_built.push(path.to_owned());
        }
        let props = pane.props.clone().unwrap_or(Value::Null);
        match stock_panes::check(&word, &props) {
            Err(Refused::NoProps) => self.refuse(path, format!("{word} panes hold no props")),
            Err(Refused::Bad(why)) => self.refuse(path, format!("props: {why}")),
            Ok(()) => self.props(path, &word, &props),
        }
        if pane.kind != PaneKindRecord::Chart {
            if pane.symbol.is_some() || pane.timeframe.is_some() || !pane.indicators.is_empty() {
                self.refuse(
                    path,
                    format!(
                        "{word} panes take no symbol, timeframe or indicators: a chart's alone"
                    ),
                );
            }
            return None;
        }
        let symbol = pane
            .symbol
            .get_or_insert_with(|| self.ground.chart.0.clone())
            .clone();
        let timeframe = *pane.timeframe.get_or_insert(self.ground.chart.1);
        for (j, binding) in pane.indicators.iter().enumerate() {
            self.binding(&format!("{path}.indicators[{j}]"), binding);
        }
        Some((symbol, timeframe))
    }

    /// A stock pane's props: the tools they name, by `as`.
    fn props(&mut self, path: &str, word: &str, props: &Value) {
        if props.is_null() {
            return;
        }
        let (table, study) = match word {
            stock_panes::TABLE => match serde_json::from_value::<TableProps>(props.clone())
                .expect("checked")
                .source
            {
                TableSource::Table(stored) => (Some(stored.table), None),
                TableSource::Product(_) => (None, None),
            },
            stock_panes::CARD => {
                match serde_json::from_value::<CardProps>(props.clone()).expect("checked") {
                    CardProps::Study(card) => (card.table, Some(card.study)),
                    CardProps::Product(_) | CardProps::Indicator(_) => (None, None),
                }
            }
            _ => (None, None),
        };
        if let Some(table) = table {
            self.table_named(path, &table);
        }
        if let Some(study) = study {
            self.study_named(path, &study);
        }
    }

    /// Whether `name` is a table tool's, refused at `path` where it is not.
    fn table_named(&mut self, path: &str, name: &str) -> bool {
        if self.tables.contains_key(name) {
            self.named.insert(name.to_owned());
            return true;
        }
        self.refuse(path, format!("no table tool {name}"));
        false
    }

    fn study_named(&mut self, path: &str, name: &str) {
        match self.studies.get(name).cloned() {
            Some(rank) => {
                self.named.insert(name.to_owned());
                // A carried rank study names its table.
                self.named.extend(rank);
            }
            None => self.refuse(path, format!("no study tool {name}")),
        }
    }

    /// A binding: built by the registry (its params checked) where its
    /// definition resolves, `not_built` where nobody holds it; a layer's
    /// `study` word names a study tool, as does a `study` param naming one on
    /// a binding nobody holds.
    fn binding(&mut self, path: &str, binding: &Binding) {
        let study = binding.params.get("study").and_then(Value::as_str);
        let found = match self.host.resolve(Some(self.desk), &binding.definition) {
            Ok(found) => found,
            Err(_) => {
                self.not_built.push(path.to_owned());
                // Nobody holds the definition to say `study` is its word: a
                // study tool of that name is named, as the read-back carries it.
                if let Some(study) = study.filter(|s| self.studies.contains_key(*s)) {
                    self.study_named(path, study);
                }
                return;
            }
        };
        let params = Value::Object(binding.params.clone());
        let source = ChartObjectSource {
            owner: ObjectOwner::Builtin,
            desk_id: self.desk,
            model: None,
            turn_id: None,
        };
        if let Err(why) =
            self.host
                .get_or_build(&binding.definition, params, ObjectId::new(), source)
        {
            self.refuse(path, why.to_string());
        }
        if let Found::Layer(layer) = found
            && layer.words.iter().any(|w| w.name == "study")
            && let Some(study) = study
        {
            self.study_named(path, study);
        }
    }

    /// Each alert as `watches/add` takes it, on the recipe's `chart`, its
    /// tools the planted tables; then as `of` reads its watch back, its
    /// customs through `bare`. The watches it holds.
    fn alerts(
        &mut self,
        alerts: &mut [AlertSpec],
        chart: (Subject, Timeframe),
        bare: &mut impl FnMut(&str) -> String,
    ) -> Vec<Watch> {
        let mut held: Vec<Watch> = Vec::new();
        for (i, spec) in alerts.iter_mut().enumerate() {
            let path = format!("alerts[{i}]");
            if spec.drawing.value().is_some() {
                self.refuse(
                    path,
                    "a recipe carries no drawing, nor an alert on one".into(),
                );
                continue;
            }
            let (trigger, mut alert) = match watches::adding(spec, self.ground.now) {
                Ok(made) => made,
                Err(why) => {
                    self.refuse(path, why);
                    continue;
                }
            };
            // `desks/new` is not gated: starting the agent is opted into per watch, by approval.
            alert.notify.agent = false;
            let operands: Vec<&Operand> = trigger.operands().collect();
            if operands.iter().any(|one| self.unheld(one)) {
                self.not_built.push(path);
                continue;
            }
            let tables: Vec<String> = (operands.iter())
                .filter_map(|one| match one {
                    Operand::Tool { tool } => Some(tool.table.clone()),
                    _ => None,
                })
                .collect();
            if !tables.iter().all(|table| self.table_named(&path, table)) {
                continue;
            }
            let mut watch = watches::new(trigger, alert, self.ground.now);
            let settings = self.ground.settings;
            let session = |trigger: &Trigger| match trigger {
                Trigger::Level {
                    symbol, interval, ..
                } => {
                    let tf =
                        (interval.as_deref().and_then(Timeframe::from_word)).unwrap_or(chart.1);
                    watches::chart_session(symbol, tf, None, settings)
                }
                Trigger::Instant { .. } => taji_pane_layout::desk::BarSession::Regular,
            };
            let tables = self.tables.clone();
            let annotations = watches::Sets::new();
            let ground = watches::Ground {
                host: &self.host,
                desk: self.desk,
                chart: chart.1,
                session: &session,
                time_based: true,
                annotations: &annotations,
                table: &|name| tables.get(name).cloned(),
                now: self.ground.now,
            };
            if let Err(why) = watches::checked(&mut watch, spec.session.value().is_some(), &ground)
            {
                self.refuse(path, why);
                continue;
            }
            if watches::duplicate(&held, &watch.trigger) {
                self.refuse(path, "the recipe holds that alert twice".into());
                continue;
            }
            *spec = of::alert(&watch, bare);
            held.push(watch);
        }
        held
    }

    /// Whether `operand` reads a product of a plugin no enabled plugin is.
    fn unheld(&self, operand: &Operand) -> bool {
        match operand {
            Operand::Product { product } => self.unheld_product(product),
            _ => false,
        }
    }

    fn unheld_product(&self, column: &ProductColumn) -> bool {
        column
            .name
            .split_once('.')
            .is_some_and(|(plugin, _)| self.ground.world.plugin(plugin).is_none())
    }

    /// The watchlist's added columns as `watchlist/set` checks them, each
    /// alone so every failure is said, then together; a `{tool}` column's
    /// table a table tool.
    fn columns(&mut self, columns: &mut Vec<WatchColumn>) {
        let tables = self.tables.clone();
        let table = |name: &str| tables.get(name).map(|t| (**t).clone());
        let (mut kept, mut unbuilt) = (Vec::new(), Vec::new());
        for (k, column) in columns.iter().enumerate() {
            let path = format!("watchlist.columns[{k}]");
            match column {
                WatchColumn::Product { product } if self.unheld_product(product) => {
                    unbuilt.push(column.clone());
                    continue;
                }
                WatchColumn::Tool { tool } if !self.table_named(&path, &tool.table) => continue,
                _ => {}
            }
            let mut alone = vec![column.clone()];
            match crate::watchlist::checked(&mut alone, &table) {
                Ok(()) => kept.push(column.clone()),
                Err(why) => self.refuse(path, why.reason()),
            }
        }
        match crate::watchlist::checked(&mut kept, &table) {
            Ok(()) => {
                // Canonical paths: the unbuilt columns follow the checked ones.
                let paths = (kept.len()..kept.len() + unbuilt.len())
                    .map(|k| format!("watchlist.columns[{k}]"));
                self.not_built.extend(paths);
                *columns = kept.into_iter().chain(unbuilt).collect();
            }
            Err(why) => self.refuse("watchlist.columns", why.reason()),
        }
    }

    /// Each saved playbook as `playbooks/write` holds it ([`saved`]), its id
    /// once; sorted by id.
    fn playbooks(&mut self, written: &mut [Written]) {
        written.sort_by(|a, b| a.id.cmp(&b.id));
        for (k, one) in written.iter().enumerate() {
            let path = format!("playbooks.{}", one.id);
            if written[..k].iter().any(|other| other.id == one.id) {
                self.refuse(path, "a second playbook of this id".into());
                continue;
            }
            for (at, why) in saved(one, self.ground, &self.host, self.desk) {
                self.refuse(under(&path, &at), why);
            }
        }
    }

    /// A table or study tool nothing names (amendment 9): it would be planted
    /// and never kept current.
    fn unnamed(&mut self, tools: &[Step]) {
        for step in tools {
            if matches!(step, Step::Rank(_)) {
                continue;
            }
            if let Some(name) = step.body().get("as").and_then(Value::as_str)
                && (self.tables.contains_key(name) || self.studies.contains_key(name))
                && !self.named.contains(name)
            {
                self.refuse(format!("tools.{name}"), UNNAMED.into());
            }
        }
    }
}

/// A playbook id, its file's stem: `[a-z][a-z0-9-]{0,63}`.
fn playbook_id(id: &str) -> bool {
    id.len() <= 64
        && id.starts_with(|c: char| c.is_ascii_lowercase())
        && id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

/// `node` as a layout tree with stand-in ids, panes numbered from 1 in tree
/// order, so [`tree::Tree::is_valid`] judges it.
fn shaped(node: &Node, ids: &mut u32) -> tree::Node {
    match node {
        Node::Split { dir, at, a, b } => {
            let a = shaped(a, ids);
            let b = shaped(b, ids);
            *ids += 1;
            tree::Node::Split {
                id: 10_000 + *ids,
                dir: *dir,
                at: *at,
                a: Box::new(a),
                b: Box::new(b),
            }
        }
        Node::Stack { panes, active } => {
            let first = *ids + 1;
            *ids += panes.len() as u32;
            tree::Node::Stack {
                panes: (first..=*ids).collect(),
                // Past the stack, which `is_valid` refuses.
                active: first + *active as u32,
            }
        }
    }
}

impl Node {
    /// Its panes, in tree order.
    fn panes(&self) -> Vec<&Pane> {
        match self {
            Self::Split { a, b, .. } => a.panes().into_iter().chain(b.panes()).collect(),
            Self::Stack { panes, .. } => panes.iter().collect(),
        }
    }

    /// Its panes, in tree order.
    fn panes_mut<'a>(&'a mut self, out: &mut Vec<&'a mut Pane>) {
        match self {
            Self::Split { a, b, .. } => {
                a.panes_mut(out);
                b.panes_mut(out);
            }
            Self::Stack { panes, .. } => out.extend(panes.iter_mut()),
        }
    }
}

/// One line of the requirements sheet: an item of a checked recipe and
/// whether what it reads is linked.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
#[schemars(rename = "RecipeItem")]
pub struct Item {
    /// Where it sits in the recipe: `layouts[0].pane[2]`, `….indicators[1]`,
    /// `….root.children[0]` (a `taji.view`'s node, of kind `pane`),
    /// `tools.t`, `alerts[0]`, `watchlist.columns[1]`, `customs.<name>`,
    /// `playbooks.<id>`.
    pub path: String,
    pub kind: ItemKind,
    /// A pane's kind, a binding's definition, a tool's `as`, an alert's
    /// symbol, a column's product or table, a custom's name, a playbook's id.
    pub id: String,
    /// The word the sheet shows.
    pub title: String,
    pub state: State,
    /// Each need it comes to, on the class it is judged on.
    pub needs: Vec<NeedPlan>,
    /// What it says to a person: `Ready: bars from Yahoo`,
    /// `Needs order book on equities: link Schwab`, `Not built: no pane acme.flow`.
    pub sentence: String,
}

/// What an item is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum ItemKind {
    Pane,
    Indicator,
    Layer,
    Tool,
    Alert,
    Column,
    Custom,
    Playbook,
}

/// Whether an item's data is linked. Readiness is linkage: a `ready` item
/// can still gap at the read.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum State {
    /// A linked, on provider serves each need.
    Ready,
    /// A need no linked, on provider serves.
    NoData,
    /// Nobody holds it.
    NotBuilt,
    /// A pane over a written plugin's product while a write of its id checks.
    Checking,
    /// A pane over a written plugin's product while its `[sign_in]` is unlinked.
    Waiting,
    /// A pane over a written plugin's product, its version seated serving.
    Live,
    /// A pane over a written plugin's product whose version seated does not serve, or threw since its seat on the pane's read, served past by none since.
    Fault,
    /// A pane over a written plugin's product whose version seated no longer loads.
    Stale,
    /// A pane whose stored props this Taji cannot read, kept as they are.
    Unread,
}

/// A pane as the layout read says it: its item's state and sentence, and who
/// would serve the needs no linked provider does.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PaneState {
    pub state: State,
    pub sentence: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub would: Vec<String>,
}

/// `judged`, a pane reading `product` with `words` of a written plugin, as
/// its product's readiness `writing` and its version `seated` say it
/// (Fault1): `checking` while a write checks, `waiting` while its
/// `[sign_in]` is unlinked, `stale` or `fault` off its plugin's fault, `fault`
/// off the newest throw of its read no read served past, `no_data` or
/// `not_built` as judged, else `live` once seated, with no sentence. A throw
/// keeps health `live`, so its row decides; a disabled plugin's pane is as judged.
#[must_use]
pub fn written_pane(
    judged: PaneState,
    writing: Option<&crate::plugin::readiness::Writing>,
    seated: &crate::written::health::Seated,
    product: &str,
    words: &BTreeMap<String, String>,
) -> PaneState {
    use crate::plugin::readiness::words;
    use crate::written::health::{FaultKind, HealthState};
    let name = &seated.name;
    let (state, sentence) = if let Some(next) = writing.and_then(|w| w.checking.as_deref()) {
        (State::Checking, words::checking(next))
    } else if let Some((_, how)) = writing.and_then(|w| w.unlinked) {
        (State::Waiting, words::waiting(name, how))
    } else if let Some(fault) = seated.fault.as_ref().or_else(|| {
        (seated.thrown.iter().rev()).find(|f| {
            f.read
                .as_ref()
                .is_some_and(|read| read.names(product, words))
        })
    }) {
        match (fault.kind, &fault.place, fault.line) {
            (FaultKind::Stale, _, _) => (State::Stale, fault.message.clone()),
            (FaultKind::Throw, Some(at), Some(line)) => (
                State::Fault,
                format!("{name} threw at {at}:{line}: {}", fault.message),
            ),
            _ => (State::Fault, words::written(name, &fault.message)),
        }
    } else {
        match seated.state {
            HealthState::Fault => (State::Fault, words::written(name, "not serving")),
            HealthState::Waiting => (State::Waiting, words::written(name, "waiting for you")),
            _ if matches!(judged.state, State::NoData | State::NotBuilt) => return judged,
            HealthState::Starting | HealthState::Live => {
                return PaneState {
                    state: State::Live,
                    sentence: None,
                    would: Vec::new(),
                };
            }
            HealthState::Off => return judged,
        }
    };
    PaneState {
        state,
        sentence: Some(sentence),
        would: Vec::new(),
    }
}

/// Each pane of `desk`'s active layout that its own recipe carries, by pane
/// id, as [`plan`] judges it: from its kind, held or not, or the plugin
/// product a `taji.table` or `taji.card` reads, and the chart it follows;
/// one over a written plugin's product as
/// [`written_pane`] says it, `seated` that plugin's version seated by id. An
/// answer and the popup, which no recipe carries, are in it where a
/// `taji.view`, judged as a docked one is, or, an answer, where over a written
/// plugin's product, judged as such a pane, from `ready`. Any of the three
/// whose props this Taji cannot read is `unread`. The desk's studies and
/// tables are `stored`'s, so no disk is read.
#[must_use]
pub fn pane_states(
    desk: &Desk,
    stored: &Shelf,
    ground: &Ground,
    seated: &dyn Fn(&str) -> Option<crate::written::health::Seated>,
) -> BTreeMap<u32, PaneState> {
    let recipe = of(desk, None, stored).recipe;
    let shelf = capture_shelf(desk);
    // `judged` as a written plugin's pane, `None` unless the read is one's product.
    let written = |kind: &PaneKindRecord, props: &serde_json::Value, judged: PaneState| {
        let kind = stock_panes::word(kind);
        let product = stock_panes::product(&kind, props)?;
        let seated = seated(product.split_once('.')?.0)?;
        let writing = (ground.world.written.iter()).find(|w| w.product == product);
        let words = stock_panes::asked_words(&kind, props);
        Some(written_pane(judged, writing, &seated, product, &words))
    };
    let ready = || PaneState {
        state: State::Ready,
        sentence: None,
        would: Vec::new(),
    };
    let viewed = |kind: &PaneKindRecord, props: &serde_json::Value| {
        let view = stock_panes::view(kind, props)?;
        Some(said(view_item(ground.world, String::new(), view)))
    };
    let answers = (desk.answers.iter()).filter_map(|answer| {
        let (kind, props) = (&answer.kind, &answer.props);
        let state = written(kind, props, ready()).or_else(|| viewed(kind, props))?;
        Some((answer.pane_id, state))
    });
    let unread = desk.unread().into_keys().map(|id| {
        let state = PaneState {
            state: State::Unread,
            sentence: Some(readiness::words::UNREAD.to_owned()),
            would: Vec::new(),
        };
        (id, state)
    });
    let mut states: BTreeMap<u32, PaneState> = answers.collect();
    let popup = (shelf.panes.iter()).find(|pane| Some(pane.pane_id) == shelf.popup);
    states.extend(popup.and_then(|pane| Some((pane.pane_id, viewed(&pane.kind, &pane.props)?))));
    let (DeskLayoutRecord::Tree(tree), Some(layout)) =
        (&shelf.layout, recipe.layouts.get(recipe.active))
    else {
        states.extend(unread);
        return states;
    };
    let charts = charts(&recipe);
    let tools = tools(&recipe);
    let held = (tree.panes().into_iter()).filter(|id| shelf.panes.iter().any(|p| p.pane_id == *id));
    let panes = held
        .zip(layout.tree.iter().flat_map(Node::panes))
        .enumerate()
        .map(|(k, (id, pane))| {
            let path = format!("layouts[{}].pane[{k}]", recipe.active);
            let built = self::held(ground.world, &pane.kind);
            let record = shelf.panes.iter().find(|p| p.pane_id == id);
            let gone = record.and_then(of::gone).filter(|_| pane.props.is_none());
            let item = match gone {
                Some((what, tool)) => {
                    let word = stock_panes::word(&pane.kind);
                    unbuilt(path, ItemKind::Pane, word.clone(), word, what, &tool)
                }
                None => pane_item(
                    ground.world,
                    &charts,
                    &tools,
                    recipe.active,
                    path,
                    pane,
                    built,
                ),
            };
            let judged = said(item);
            let state = record.and_then(|p| written(&p.kind, &p.props, judged.clone()));
            (id, state.unwrap_or(judged))
        });
    states.extend(panes.chain(unread));
    states
}

/// `item` as its pane says it.
fn said(item: Item) -> PaneState {
    let mut would: Vec<String> = Vec::new();
    let short =
        (item.needs.iter()).filter(|plan| item.state == State::NoData && plan.asks.is_empty());
    for id in short.flat_map(|plan| &plan.would) {
        if !would.iter().any(|w| w == id) {
            would.push((*id).to_owned());
        }
    }
    PaneState {
        state: item.state,
        sentence: Some(item.sentence),
        would,
    }
}

/// Whether a pane of `kind` is held: a plugin's kind where an enabled plugin
/// declares it.
fn held(world: &World, kind: &PaneKindRecord) -> bool {
    let PaneKindRecord::Plugin(kind) = kind else {
        return true;
    };
    (world.plugins.iter())
        .flat_map(|m| m.ui.iter().flat_map(|ui| &ui.panes))
        .any(|p| p.kind == *kind)
}

/// Each layout's charts, with their link and symbol.
fn charts(recipe: &Recipe) -> Vec<Vec<(Option<Link>, Subject)>> {
    (recipe.layouts.iter())
        .map(|layout| {
            (layout.tree.iter().flat_map(Node::panes))
                .filter(|pane| pane.kind == PaneKindRecord::Chart)
                .filter_map(|pane| Some((pane.link, pane.symbol.clone()?)))
                .collect()
        })
        .collect()
}

/// An item whose `needs` are resolved: `no_data` where one has no asks.
fn ready(
    world: &World,
    path: String,
    kind: ItemKind,
    id: String,
    title: String,
    needs: Vec<NeedPlan>,
) -> Item {
    let short = needs.iter().any(|plan| plan.asks.is_empty());
    Item {
        path,
        kind,
        id,
        title,
        state: if short { State::NoData } else { State::Ready },
        sentence: world.sentence(&needs),
        needs,
    }
}

/// An item nobody holds: `what` the word for it, `nobody` its id.
fn unbuilt(
    path: String,
    kind: ItemKind,
    id: String,
    title: String,
    what: &str,
    nobody: &str,
) -> Item {
    Item {
        path,
        kind,
        id,
        title,
        state: State::NotBuilt,
        needs: Vec::new(),
        sentence: readiness::words::not_built(what, nobody),
    }
}

/// The symbol `pane` in layout `i` is judged on: a chart's own, else the
/// chart it follows: its link group's, else its layout's first, else any
/// layout's.
fn followed<'a>(
    charts: &'a [Vec<(Option<Link>, Subject)>],
    i: usize,
    pane: &'a Pane,
) -> Option<&'a Subject> {
    match (&pane.symbol, pane.kind == PaneKindRecord::Chart) {
        (Some(symbol), true) => Some(symbol),
        _ => (charts[i].iter())
            .find(|(link, _)| pane.link.is_some() && *link == pane.link)
            .or_else(|| charts[i].first())
            .or_else(|| charts.iter().flatten().next())
            .map(|(_, symbol)| symbol),
    }
}

/// Whether a read of `product` can name a chart's symbol: not a core product
/// that takes none, nor one that takes an index alone or reads its members.
fn reads_a_charts(product: &str) -> bool {
    use DataProduct::{Constituents, IndexDaily, Registered};
    match DataProduct::of_wire(product) {
        None | Some(Registered(_)) => true,
        Some(Constituents | IndexDaily) => false,
        Some(core) => core.takes().contains(&"symbols"),
    }
}

/// `pane`'s item at `path` in layout `i`, on the symbol it is judged on
/// ([`followed`]); a table or card over a tool of `tools` on that tool's
/// needs, `not_built` where the recipe holds none by its name; a table or
/// card over a plugin's product ([`stock_panes::product`]) on that product:
/// `not_built` where no enabled plugin owns it, else on the needs it declares.
/// A plugin pane's read that cannot name the chart's symbol
/// ([`reads_a_charts`]) is judged on any class it is served for.
fn pane_item(
    world: &World,
    charts: &[Vec<(Option<Link>, Subject)>],
    tools: &BTreeMap<&str, (String, Vec<Need>)>,
    i: usize,
    path: String,
    pane: &Pane,
    built: bool,
) -> Item {
    let word = stock_panes::word(&pane.kind);
    let followed = followed(charts, i, pane);
    let on = |m, needs: Vec<Need>| on(world, m, &needs, followed);
    let tool = (pane.props.as_ref()).and_then(|props| match word.as_str() {
        stock_panes::TABLE => Some(("table", props.pointer("/source/table")?.as_str()?)),
        stock_panes::CARD => Some(("study", props.get("study")?.as_str()?)),
        _ => None,
    });
    if !built {
        unbuilt(
            path,
            ItemKind::Pane,
            word.clone(),
            word.clone(),
            "pane",
            &word,
        )
    } else if let Some(view) = view(pane) {
        view_item(world, path, view)
    } else if let Some((what, name)) = tool {
        match tools.get(name) {
            Some((title, needs)) => ready(
                world,
                path,
                ItemKind::Pane,
                word,
                title.clone(),
                world.plans(None, needs, None),
            ),
            None => unbuilt(path, ItemKind::Pane, word, name.to_owned(), what, name),
        }
    } else if let Some((id, name)) = (pane.props.as_ref())
        .and_then(|props| stock_panes::product(&word, props))
        .and_then(|product| product.split_once('.'))
    {
        let product = format!("{id}.{name}");
        let owned =
            (world.plugin(id)).and_then(|m| Some((m, m.products.iter().find(|p| p.name == name)?)));
        match owned {
            None => unbuilt(
                path,
                ItemKind::Pane,
                word,
                product.clone(),
                "product",
                &product,
            ),
            Some((m, decl)) => ready(
                world,
                path,
                ItemKind::Pane,
                word,
                product,
                on(Some(m), decl.needs.clone()),
            ),
        }
    } else if let Some(core) = crate::catalog::core_pane(&pane.kind) {
        let needs = on(None, core.needs(world));
        ready(
            world,
            path,
            ItemKind::Pane,
            word,
            core.title.to_owned(),
            needs,
        )
    } else {
        let (m, decl) = (world.plugins.iter())
            .find_map(|m| Some((m, m.ui.as_ref()?.panes.iter().find(|p| p.kind == word)?)))
            .expect("a held pane is declared");
        let needs = (decl.reads.iter())
            .filter_map(|route| world.routed(route))
            .flat_map(|need| {
                let symbol = followed.filter(|_| reads_a_charts(&need.product));
                self::on(world, Some(m), &[need], symbol)
            })
            .collect();
        ready(world, path, ItemKind::Pane, word, decl.label.clone(), needs)
    }
}

/// The view `pane` holds, as [`stock_panes::view`] reads it.
fn view(pane: &Pane) -> Option<ViewProps> {
    stock_panes::view(&pane.kind, pane.props.as_ref()?)
}

/// `view`'s item at `path`, on all its parts' needs: `not_built` where a part
/// reads what nobody holds, in those parts' words.
fn view_item(world: &World, path: String, view: ViewProps) -> Item {
    let nodes = stock_panes::view_readiness(&view, world);
    let word = stock_panes::VIEW.to_owned();
    let title = view.title.unwrap_or_else(|| word.clone());
    let gone: Vec<&str> = (nodes.iter())
        .filter(|node| node.status == NodeStatus::NotBuilt)
        .map(|node| node.detail.as_str())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    let mut needs: Vec<NeedPlan> = Vec::new();
    for plan in nodes.iter().flat_map(|node| &node.needs) {
        if !needs.contains(plan) {
            needs.push(plan.clone());
        }
    }
    let item = ready(world, path, ItemKind::Pane, word, title, needs);
    if gone.is_empty() {
        return item;
    }
    Item {
        state: State::NotBuilt,
        sentence: gone.join("; "),
        ..item
    }
}

/// Each node of the view at `path` that reads something, as an item of its pane's.
fn node_items(view: &ViewProps, world: &World, path: &str) -> Vec<Item> {
    (stock_panes::view_readiness(view, world).into_iter())
        .filter(|node| !node.products.is_empty())
        .map(|node| Item {
            path: format!("{path}.{}", node.node_id),
            kind: ItemKind::Pane,
            id: stock_panes::VIEW.to_owned(),
            title: node.products.join(", "),
            state: match node.status {
                NodeStatus::Ready => State::Ready,
                NodeStatus::MissingData => State::NoData,
                NodeStatus::NotBuilt => State::NotBuilt,
            },
            needs: node.needs,
            sentence: node.detail,
        })
        .collect()
}

/// `checked`'s requirements sheet: one item per pane, each of a `taji.view`'s
/// nodes that reads something after it and each binding after its
/// chart, then each table and study tool, alert, added watchlist column,
/// custom and saved playbook, every need resolved by [`World::plan`]. A pane
/// is judged on the class of its chart, another pane on the chart it
/// follows: its link group's, else its layout's first, else the recipe's; a
/// plugin pane's read that takes no chart symbol, on any class it is served for.
#[must_use]
pub fn plan(checked: &Checked, world: &World) -> Vec<Item> {
    let recipe = &checked.recipe;
    let built = |path: &str| !checked.not_built.iter().any(|p| p == path);
    let item = |path, kind, id, title, needs| ready(world, path, kind, id, title, needs);
    let mut items = Vec::new();
    let charts = charts(recipe);
    let tools = tools(recipe);
    for (i, layout) in recipe.layouts.iter().enumerate() {
        for (k, pane) in layout.tree.iter().flat_map(Node::panes).enumerate() {
            let path = format!("layouts[{i}].pane[{k}]");
            items.push(pane_item(
                world,
                &charts,
                &tools,
                i,
                path.clone(),
                pane,
                built(&path),
            ));
            if built(&path)
                && let Some(view) = view(pane)
            {
                items.extend(node_items(&view, world, &path));
            }
            let followed = followed(&charts, i, pane);
            for (j, binding) in pane.indicators.iter().enumerate() {
                let path = format!("{path}.indicators[{j}]");
                let id = binding.definition.clone();
                items.push(match bound(binding, world, built(&path)) {
                    Ok((kind, title, m, needs)) => {
                        item(path, kind, id, title, on(world, m, &needs, followed))
                    }
                    Err((kind, what)) => unbuilt(path, kind, id.clone(), id.clone(), what, &id),
                });
            }
        }
    }
    for (name, (title, needs)) in &tools {
        items.push(item(
            format!("tools.{name}"),
            ItemKind::Tool,
            (*name).to_owned(),
            title.clone(),
            world.plans(None, needs, None),
        ));
    }
    for (i, alert) in recipe.alerts.iter().enumerate() {
        let path = format!("alerts[{i}]");
        let symbol = alert.symbol.value().and_then(|s| s.parse::<Subject>().ok());
        let id = alert.symbol.value().cloned().unwrap_or_default();
        let title = alert.name.value().cloned().unwrap_or_else(|| {
            alert
                .symbol
                .value()
                .map_or_else(|| "Alert".to_owned(), |s| format!("Alert on {s}"))
        });
        let operands = [&alert.of, &alert.price, &alert.upper];
        if !built(&path) {
            let product = (operands.iter().filter_map(|said| said.value()))
                .find_map(|operand| match operand {
                    Operand::Product { product } => Some(product.name.clone()),
                    _ => None,
                })
                .unwrap_or_default();
            items.push(unbuilt(
                path,
                ItemKind::Alert,
                id,
                title,
                "product",
                &product,
            ));
            continue;
        }
        let mut needs: Vec<Need> = Vec::new();
        if symbol.is_some() {
            needs.push(Need {
                span: "live".into(),
                ..world.need(DataProduct::Quotes.wire())
            });
        }
        for operand in operands.iter().filter_map(|said| said.value()) {
            match operand {
                Operand::Product { product } => needs.push(world.need(&product.name)),
                Operand::Indicator { .. } => needs.push(Need {
                    span: "history".into(),
                    ..world.need(DataProduct::Bars.wire())
                }),
                _ => {}
            }
        }
        let plans = on(world, None, &needs, symbol.as_ref());
        items.push(item(path, ItemKind::Alert, id, title, plans));
    }
    for (k, column) in recipe.watchlists.columns.iter().enumerate() {
        let path = format!("watchlist.columns[{k}]");
        let (id, label, needs) = match column {
            WatchColumn::Product { product } => (
                product.name.clone(),
                product.label.clone(),
                vec![world.need(&product.name)],
            ),
            WatchColumn::Tool { tool } => (tool.table.clone(), tool.label.clone(), Vec::new()),
            WatchColumn::Figure(_) => continue,
        };
        let title = label.unwrap_or_else(|| id.clone());
        items.push(if built(&path) {
            item(
                path,
                ItemKind::Column,
                id,
                title,
                world.plans(None, &needs, None),
            )
        } else {
            unbuilt(path, ItemKind::Column, id.clone(), title, "product", &id)
        });
    }
    for custom in &recipe.customs {
        items.push(item(
            format!("customs.{}", custom.name),
            ItemKind::Custom,
            custom.name.clone(),
            custom.name.clone(),
            Vec::new(),
        ));
    }
    for one in &recipe.playbooks {
        let steps = playbooks::Recipe {
            params: one.params.clone(),
            steps: one.steps.clone(),
            card: one.card.clone(),
        };
        let needs = playbooks::needs(&steps, &playbooks::defaults(&one.params));
        items.push(item(
            format!("playbooks.{}", one.id),
            ItemKind::Playbook,
            one.id.clone(),
            one.question.clone(),
            world.plans(None, &needs, None),
        ));
    }
    items
}

/// Each table and study tool of `recipe` by its name: its title and needs.
fn tools(recipe: &Recipe) -> BTreeMap<&str, (String, Vec<Need>)> {
    let tables: BTreeMap<&str, table::Spec> = (recipe.tools.iter())
        .filter(|step| matches!(step, Step::Table(_)))
        .filter_map(|step| {
            let name = step.body().get("as")?.as_str()?;
            Some((name, serde_json::from_value(step.body().clone()).ok()?))
        })
        .collect();
    (recipe.tools.iter())
        .filter_map(|step| {
            let name = step.body().get("as")?.as_str()?;
            let tool = match step {
                Step::Table(_) => (format!("Table {name}"), table::needs(tables.get(name)?)),
                Step::Study(body) => {
                    let spec: Spec = serde_json::from_value(body.clone()).ok()?;
                    let needs = match &spec.events {
                        Events::Rank(ranked) => (tables.get(ranked.rank.as_str())).map_or_else(
                            || crate::study::needs(&spec),
                            |table| crate::study::ranked_needs(&spec, table),
                        ),
                        _ => crate::study::needs(&spec),
                    };
                    (format!("Study {name}"), needs)
                }
                _ => return None,
            };
            Some((name, tool))
        })
        .collect()
}

/// `needs` of `m` read on `symbol`, each judged on the class it reads
/// `symbol` as ([`World::plan`]); with no symbol, on any.
fn on(
    world: &World,
    m: Option<&taji_plugin::Manifest>,
    needs: &[Need],
    symbol: Option<&Subject>,
) -> Vec<NeedPlan> {
    (needs.iter())
        .flat_map(|need| {
            world.plans(
                m,
                std::slice::from_ref(need),
                symbol.and_then(Subject::class),
            )
        })
        .collect()
}

type Bound<'w> = (
    ItemKind,
    String,
    Option<&'w taji_plugin::Manifest>,
    Vec<Need>,
);

/// What `binding` is: a layer's kind, label, plugin and its product as one
/// need; an indicator's, its name, plugin and what that plugin's row
/// declares it needs; a built-in's or a custom's, its chart's bars. Not `built`, its kind and the word
/// its sentence names that by.
fn bound<'w>(
    binding: &Binding,
    world: &'w World,
    built: bool,
) -> Result<Bound<'w>, (ItemKind, &'static str)> {
    let name = (binding.definition.split_once('@')).map_or(binding.definition.as_str(), |(n, _)| n);
    let layer = (world.plugins.iter()).find_map(|m| {
        Some((
            m,
            m.ui.as_ref()?
                .layers
                .iter()
                .find(|l| l.id == binding.definition)?,
        ))
    });
    if !built {
        return Err(if binding.definition.contains('.') {
            (ItemKind::Layer, "layer")
        } else {
            (ItemKind::Indicator, "indicator")
        });
    }
    if let Some((m, layer)) = layer {
        return Ok((
            ItemKind::Layer,
            layer.label.clone(),
            Some(m),
            vec![world.need(&layer.product)],
        ));
    }
    let declared = (world.plugins.iter())
        .find_map(|m| Some((m, m.indicators.iter().find(|i| i.name == name)?)));
    let title = name.to_owned();
    Ok(match declared {
        Some((m, decl)) => (ItemKind::Indicator, title, Some(m), decl.needs.clone()),
        None => (
            ItemKind::Indicator,
            title,
            None,
            vec![world.need(DataProduct::Bars.wire())],
        ),
    })
}

/// The sheet as the agent quotes it: a count line, then each item's title,
/// path and sentence.
#[must_use]
pub fn text(items: &[Item]) -> String {
    let counts: Vec<String> = [
        (State::Ready, "ready"),
        (State::NoData, "need data"),
        (State::NotBuilt, "not built"),
    ]
    .into_iter()
    .map(|(state, word)| {
        (
            items.iter().filter(|item| item.state == state).count(),
            word,
        )
    })
    .filter(|(n, _)| *n > 0)
    .map(|(n, word)| format!("{n} {word}"))
    .collect();
    let lines =
        (items.iter()).map(|item| format!("{} ({}): {}", item.title, item.path, item.sentence));
    std::iter::once(counts.join(" · "))
        .chain(lines)
        .collect::<Vec<_>>()
        .join("\n")
}

#[cfg(test)]
pub(crate) mod tests {
    use std::path::Path;

    use serde_json::json;

    use super::*;

    #[test]
    fn a_recipe_reads_its_defaults_and_refuses_an_unknown_member() {
        let recipe: Recipe = serde_json::from_value(json!({
            "layouts": [{"name": "Main", "tree": {"split": {"dir": "col", "at": 14,
                "a": {"stack": {"panes": [{"kind": "chart", "timeframe": "D",
                    "indicators": [{"definition": "sma"}]}]}},
                "b": {"stack": {"panes": [{"kind": "taji.table", "props": {"table": "t"}},
                    {"kind": "acme.flow"}], "active": 1}}}}}],
        }))
        .expect("a recipe");
        let Some(Node::Split { a, .. }) = &recipe.layouts[0].tree else {
            panic!("a split");
        };
        let Node::Stack { panes, active } = a.as_ref() else {
            panic!("a stack");
        };
        assert_eq!((*active, panes[0].kind.clone()), (0, PaneKindRecord::Chart));
        assert!(panes[0].indicators[0].visible);
        assert_eq!(recipe.layouts[0].sync, Sync::default());
        let again: Recipe =
            serde_json::from_value(serde_json::to_value(&recipe).unwrap()).expect("reads back");
        assert_eq!(again, recipe);

        let unknown = serde_json::from_value::<Recipe>(json!({
            "layouts": [{"name": "Main", "tree": {"stack": {"panes": [], "pane": 1}}}],
        }))
        .expect_err("refused")
        .to_string();
        assert!(unknown.contains("unknown field `pane`"), "{unknown}");
    }

    use taji_plugin::Plugin;

    /// 2024-12-16, a Monday, 22:00 UTC.
    pub(super) const NOW: i64 = 1_734_386_400;
    pub(super) const MA_SRC: &str = include_str!("../../taji-script/examples/ma_src.rs");

    /// The kernel plugin's panes held, no provider.
    pub(super) fn world() -> World {
        World {
            shipped: Vec::new(),
            servers: Vec::new(),
            plugins: vec![crate::sessions::Sessions.manifest()],
            written: Vec::new(),
        }
    }

    pub(crate) fn checked(recipe: Value) -> Result<Checked, Vec<Refusal>> {
        let (world, host) = (world(), IndicatorHost::of(taji_indicators::defs::DEFS));
        let ground = Ground {
            world: &world,
            host: &host,
            chart: ("equity:SIMA".parse().unwrap(), Timeframe::Daily),
            settings: None,
            now: NOW,
        };
        check(&serde_json::from_value(recipe).expect("a recipe"), &ground)
    }

    /// The refusals of `recipe`, each `path: why`.
    fn refused(recipe: Value) -> Vec<String> {
        let refusals = checked(recipe).expect_err("refused");
        refusals
            .into_iter()
            .map(|(path, why)| format!("{path}: {why}"))
            .collect()
    }

    /// One layout: a chart above a table pane on `t` and a card on `record`
    /// over it; `record` a rank study of `t`, posted before it.
    fn desk() -> Value {
        json!({
            "layouts": [{"name": "Main", "tree": {"split": {"dir": "col", "at": 14,
                "a": {"stack": {"panes": [{"kind": "chart", "indicators": [{"definition": "sma"}]}]}},
                "b": {"stack": {"panes": [
                    {"kind": "taji.table", "props": {"source": {"table": "t"}}},
                    {"kind": "taji.card", "props": {"study": "record", "table": "t"}}]}}}}}],
            "tools": [
                {"study": {"as": "record", "events": {"rank": "t", "top": 2, "each": "week"},
                           "measure": "forward", "horizons": [5], "from_utc": 1_577_836_800}},
                {"table": {"as": "t", "universe": {"list": ["equity:SIMA", "equity:SIMB"]},
                           "columns": ["last", {"plot": "roc", "params": {"length": 5}, "as": "momentum"}]}},
                {"rank": {"of": "t", "weights": {"momentum": 1}}},
            ],
        })
    }

    /// What it is called, the edit of [`desk`], and the path and sentence
    /// that edit is refused with.
    type Broken = (&'static str, fn(&mut Value), &'static str, &'static str);

    fn each_is_refused(rows: &[Broken]) {
        for (case, edit, path, why) in rows {
            let mut recipe = desk();
            edit(&mut recipe);
            let refusals = checked(recipe).expect_err(case);
            assert!(
                refusals.contains(&((*path).to_owned(), (*why).to_owned())),
                "{case}: {refusals:?}"
            );
        }
    }

    #[test]
    fn a_tool_no_run_would_take_or_nothing_names_is_refused_at_its_path() {
        each_is_refused(&[
            (
                "a table's second rank, which its plant cannot keep",
                |recipe| {
                    (recipe["tools"].as_array_mut().unwrap())
                        .push(json!({"rank": {"of": "t", "as": "again", "weights": {"last": 1}}}));
                },
                "tools[3]",
                "t is ranked twice",
            ),
            (
                "a read step",
                |recipe| {
                    recipe["tools"].as_array_mut().unwrap().push(
                        json!({"read": {"as": "r", "product": "statistics", "symbols": ["equity:SIMA"]}}),
                    );
                },
                "tools.r",
                "a recipe's tools are table, rank and study steps: a read is a playbook's",
            ),
            (
                "a tool with no as",
                |recipe| {
                    let study = recipe["tools"][0]["study"].as_object_mut().unwrap();
                    study.remove("as");
                },
                "tools[0]",
                "a tool names itself with as",
            ),
            (
                "an as already taken",
                |recipe| recipe["tools"][0]["study"]["as"] = json!("t"),
                "tools.t",
                "as t is taken",
            ),
            (
                "an output its plot does not draw",
                |recipe| recipe["tools"][1]["table"]["columns"][1]["output"] = json!("nope"),
                "tools.t",
                "columns[1]: output is one of roc",
            ),
            (
                "a weight on no column of the table",
                |recipe| recipe["tools"][2]["rank"]["weights"] = json!({"surprise": 1}),
                "tools.t.rank",
                "weights surprise: no column of that name",
            ),
            (
                "a rank of no earlier table",
                |recipe| recipe["tools"][2]["rank"]["of"] = json!("u"),
                "tools[2]",
                "rank of u: no earlier table tool is named so",
            ),
            (
                "a rank study of an unranked table",
                |recipe| {
                    recipe["tools"].as_array_mut().unwrap().pop();
                },
                "tools.record",
                "events.rank t: the table is not ranked",
            ),
            (
                "a study that revises one",
                |recipe| {
                    recipe["tools"][0]["study"]["revises"] =
                        json!("6f1d2c1e-55b0-4c6b-9a43-0d6a3c1f2b7e");
                },
                "tools.record",
                REVISES,
            ),
            (
                "a tool nothing names",
                |recipe| {
                    recipe["layouts"][0]["tree"]["split"]["b"]["stack"]["panes"]
                        .as_array_mut()
                        .unwrap()
                        .pop();
                },
                "tools.record",
                UNNAMED,
            ),
        ]);
    }

    /// The canonical form: tables, each with its rank, then studies; a
    /// chart's symbol and timeframe filled; a tool spec as posted, its
    /// `to_utc` still absent.
    #[test]
    fn a_recipe_checks_into_its_canonical_form() {
        let recipe = checked(desk()).expect("checks").recipe;
        let kinds: Vec<&str> = (recipe.tools.iter())
            .map(|step| match step {
                Step::Table(_) => "table",
                Step::Rank(_) => "rank",
                _ => "study",
            })
            .collect();
        assert_eq!(kinds, ["table", "rank", "study"]);
        assert_eq!(
            recipe.tools[2],
            serde_json::from_value(desk()["tools"][0].clone()).unwrap()
        );
        assert!(recipe.tools[2].body().get("to_utc").is_none());
        let Some(Node::Split { a, .. }) = &recipe.layouts[0].tree else {
            panic!("a split");
        };
        let Node::Stack { panes, .. } = a.as_ref() else {
            panic!("a stack");
        };
        assert_eq!(
            (
                panes[0].symbol.as_ref().map(ToString::to_string),
                panes[0].timeframe
            ),
            (Some("equity:SIMA".to_owned()), Some(Timeframe::Daily))
        );
        let again = checked(serde_json::to_value(&recipe).unwrap()).expect("checks again");
        assert_eq!(again.recipe, recipe);
    }

    /// Faults in three places answer together, each at its path.
    #[test]
    fn three_faults_answer_together() {
        let mut recipe = desk();
        recipe["tools"][1]["table"]["columns"][0] = json!({"statistic": "nope"});
        recipe["layouts"][0]["tree"]["split"]["b"]["stack"]["panes"][0]["kind"] = json!("chrat");
        recipe["alerts"] = json!([{"symbol": "equity:SIMA", "when": "above"}]);
        let why = refused(recipe);
        assert!(
            why.iter().any(|w| w == "tools.t: no statistic nope"),
            "{why:?}"
        );
        assert!(
            why.iter().any(|w| w
                .starts_with("layouts[0].pane[1]: chrat is no pane kind: built-in kinds: chart,")),
            "{why:?}"
        );
        assert!(why.iter().any(|w| w.starts_with("alerts[0]: ")), "{why:?}");
    }

    #[test]
    fn heavy_a_plot_resolves_through_the_host_then_the_recipes_customs_which_compile() {
        let mut recipe = desk();
        recipe["tools"][1]["table"]["columns"][1]["plot"] = json!("mine");
        assert!(
            refused(recipe.clone())
                .contains(&"tools.t: columns[1]: no indicator mine on this desk".to_owned())
        );
        recipe["tools"][1]["table"]["columns"][1] =
            json!({"plot": "mine", "output": "ma", "as": "momentum"});
        recipe["customs"] = json!([{"name": "mine", "source": MA_SRC}]);
        let checked = checked(recipe).expect("checks");
        assert_eq!(checked.customs.len(), 1);
        let mut recipe = desk();
        recipe["customs"] = json!([{"name": "mine", "source": "export default 5 +;"}]);
        let why = refused(recipe);
        assert!(
            why.iter()
                .any(|w| w.starts_with("customs.mine: the source does not compile")),
            "{why:?}"
        );
    }

    #[test]
    fn heavy_every_releases_desk_playbook_and_indicator_open() {
        taji_host::register_products(&crate::sessions::Sessions.manifest()).expect("registers");
        // Held, so an indicator two releases left alike compiles once.
        let mut opened = Vec::new();
        for (release, dir) in crate::made::releases() {
            println!("made/{release}");
            let text = |file: &str| std::fs::read_to_string(dir.join(file)).unwrap();
            let playbook = playbooks::Parsed::parse("made-gap", &text("playbook.md"));
            let mut desk: Value = serde_json::from_str(&text("desk.json")).unwrap();
            desk["customs"] = json!([{"name": "made", "source": text("indicator.rs")}]);
            desk["playbooks"] = json!([playbook.expect("a playbook").written()]);
            let desk = checked(desk).expect("a desk");
            assert_eq!(desk.not_built, Vec::<String>::new());
            let cases =
                crate::expected::load_indicator_file(&dir.join("indicator.expected.json")).unwrap();
            let held = crate::customs::check(&text("indicator.rs"), &cases);
            let report = held.report.expect("compiles");
            let expected = (report.invariants.iter()).filter(|one| one.name == "expected");
            assert_eq!(expected.clone().count(), cases.len());
            assert!(expected.clone().all(|one| one.ok), "{report:?}");
            opened.push(desk);
        }
    }

    /// A chart beside a ladder that came `from`.
    fn laddered(from: &str) -> Value {
        json!({"layouts": [{"name": "Main", "tree": {"stack": {"panes": [
            {"kind": "chart"}, {"kind": "ladder", "from": from}]}}}]})
    }

    #[test]
    fn a_pane_tree_custom_column_param_or_playbook_no_verb_would_take_is_refused_at_its_path() {
        const FROM: &str = "from is 1 to 40 characters, not blank";
        const NAME: &str = "name is [a-z][a-z0-9_]*, 64 at most, and no Windows device name";
        each_is_refused(&[
            (
                "a pane naming no tool",
                |recipe| {
                    recipe["layouts"][0]["tree"]["split"]["b"]["stack"]["panes"][0]["props"]["source"]
                        ["table"] = json!("u");
                },
                "layouts[0].pane[1]",
                "no table tool u",
            ),
            (
                "a from of 41 characters",
                |recipe| *recipe = laddered(&"x".repeat(41)),
                "layouts[0].pane[1]",
                FROM,
            ),
            (
                "a blank from",
                |recipe| *recipe = laddered(" "),
                "layouts[0].pane[1]",
                FROM,
            ),
            (
                "a tree that does not fit the canvas",
                |recipe| recipe["layouts"][0]["tree"]["split"]["at"] = json!(1),
                "layouts[0].tree",
                "each split's at leaves 3 lines a side and each stack's active is one of its panes",
            ),
            (
                "a custom named a path",
                |recipe| recipe["customs"] = json!([{"name": "../../x", "source": MA_SRC}]),
                "customs.../../x",
                NAME,
            ),
            (
                "a custom named a Windows device",
                |recipe| recipe["customs"] = json!([{"name": "con", "source": MA_SRC}]),
                "customs.con",
                NAME,
            ),
            (
                "a custom named a built-in",
                |recipe| recipe["customs"] = json!([{"name": "sma", "source": MA_SRC}]),
                "customs.sma",
                "sma is a built-in indicator's name: choose another",
            ),
            (
                "a watchlist column that is no number",
                |recipe| {
                    recipe["watchlists"] =
                        json!({"columns": [{"product": {"name": "quotes", "column": "symbol"}}]});
                },
                "watchlist.columns[0]",
                "quotes: no number or bool column symbol",
            ),
            (
                "a param outside a playbook's desk",
                |recipe| recipe["tools"][0]["study"]["top"] = json!("$top"),
                "$top",
                "names no param: a recipe takes params only as a playbook's desk",
            ),
            (
                "a playbook's id that is no file stem",
                |recipe| recipe["playbooks"] = json!([written("../x", Value::Null)]),
                "playbooks.../x",
                "an id is [a-z][a-z0-9-], 64 at most",
            ),
            (
                "a shipped playbook's id",
                |recipe| recipe["playbooks"] = json!([written("earnings-season", Value::Null)]),
                "playbooks.earnings-season",
                "earnings-season is taken",
            ),
            (
                "a route word as a playbook's id",
                |recipe| recipe["playbooks"] = json!([written("runs", Value::Null)]),
                "playbooks.runs",
                "runs is taken",
            ),
        ]);
    }

    #[test]
    fn props_are_their_kinds_and_a_kind_holding_none_takes_none() {
        let mut recipe = desk();
        let panes = &mut recipe["layouts"][0]["tree"]["split"]["b"]["stack"]["panes"];
        panes[0]["props"] = json!({"source": 5});
        panes.as_array_mut().unwrap().extend([
            json!({"kind": "notes", "props": {"x": 1}}),
            json!({"kind": "acme.heat", "props": {"x": 1}}),
        ]);
        let why = refused(recipe);
        assert!(
            why.iter()
                .any(|w| w.starts_with("layouts[0].pane[1]: props: ")),
            "{why:?}"
        );
        assert!(
            why.contains(&"layouts[0].pane[3]: notes panes hold no props".to_owned()),
            "{why:?}"
        );
        assert!(
            why.contains(&"layouts[0].pane[4]: acme.heat panes hold no props".to_owned()),
            "{why:?}"
        );
    }

    /// A definition the registry holds is built by it, or refused; one it does
    /// not is admitted. The canonical form moves an unbuilt column last; its
    /// path is where it lands.
    #[test]
    fn an_indicator_a_pane_kind_or_a_product_nobody_holds_is_not_built_at_its_canonical_path() {
        let mut recipe = desk();
        let chart = &mut recipe["layouts"][0]["tree"]["split"]["a"]["stack"]["panes"][0];
        chart["indicators"] =
            json!([{"definition": "sma", "params": {"length": "x"}}, {"definition": "acme.heat"}]);
        let why = refused(recipe.clone());
        assert!(
            why.iter()
                .any(|w| w.starts_with("layouts[0].pane[0].indicators[0]: ")),
            "{why:?}"
        );
        recipe["layouts"][0]["tree"]["split"]["a"]["stack"]["panes"][0]["indicators"] =
            json!([{"definition": "acme.heat"}]);
        assert_eq!(
            checked(recipe).expect("admitted").not_built,
            ["layouts[0].pane[0].indicators[0]"]
        );

        let mut recipe = desk();
        recipe["layouts"][0]["tree"]["split"]["b"]["stack"]["panes"]
            .as_array_mut()
            .unwrap()
            .push(json!({"kind": "acme.flow"}));
        let not_built = checked(recipe).expect("a pane admitted").not_built;
        assert_eq!(not_built, ["layouts[0].pane[3]"]);

        let mut recipe = desk();
        recipe["watchlists"] =
            json!({"columns": [{"product": {"name": "acme.flow", "column": "net"}}]});
        recipe["alerts"] = json!([{"symbol": "equity:SIMA", "when": "above", "interval": "D",
            "of": {"product": {"name": "acme.flow", "column": "net"}}, "price": 3}]);
        let not_built = checked(recipe).expect("a product admitted").not_built;
        assert_eq!(not_built, ["alerts[0]", "watchlist.columns[0]"]);

        let mut recipe = desk();
        recipe["watchlists"] = json!({"columns": [
            {"product": {"name": "acme.flow", "column": "net"}},
            {"product": {"name": "quotes", "column": "bid"}}]});
        let checked = checked(recipe).expect("two columns admitted");
        let WatchColumn::Product { product } = &checked.recipe.watchlists.columns[1] else {
            panic!("a product column");
        };
        assert_eq!(product.name, "acme.flow");
        assert_eq!(checked.not_built, ["watchlist.columns[1]"]);
    }

    /// An alert on a tool's rank and a watchlist column on a tool's column
    /// check against the table as it will be planted, before anything is
    /// written, and are labelled off it.
    #[test]
    fn a_tool_operand_and_column_check_before_any_write() {
        let mut recipe = desk();
        recipe["alerts"] = json!([{"symbol": "equity:SIMA", "when": "below",
            "of": {"tool": {"table": "t", "column": "rank"}}, "price": 3}]);
        recipe["watchlists"] = json!({"columns": [{"tool": {"table": "t", "column": "momentum"}}]});
        let recipe = checked(recipe).expect("checks").recipe;
        let Some(WatchColumn::Tool { tool }) = recipe.watchlists.columns.first() else {
            panic!("a tool column");
        };
        assert_eq!(
            tool.label.as_deref(),
            Some("2 symbols: Last, Momentum · Momentum")
        );
        let Some(Operand::Tool { tool }) = recipe.alerts[0].of.value() else {
            panic!("a tool operand");
        };
        assert_eq!(
            tool.label.as_deref(),
            Some("2 symbols: Last, Momentum · Rank")
        );
    }

    #[test]
    fn an_alert_is_refused_as_watches_add_refuses_it_and_states_its_defaults() {
        let mut recipe = desk();
        recipe["alerts"] = json!([
            {"symbol": "equity:SIMA", "when": "above", "price": 5},
            {"symbol": "equity:SIMA", "when": "above", "price": 5},
            {"drawing": "6f1d2c1e-55b0-4c6b-9a43-0d6a3c1f2b7e", "when": "crosses"},
            {"symbol": "equity:SIMA", "when": "below", "of": {"tool": {"table": "t", "column": "nope"}}, "price": 3},
        ]);
        let why = refused(recipe.clone());
        assert!(
            why.contains(&"alerts[1]: the recipe holds that alert twice".to_owned()),
            "{why:?}"
        );
        assert!(
            why.contains(&"alerts[2]: a recipe carries no drawing, nor an alert on one".to_owned()),
            "{why:?}"
        );
        assert!(
            why.iter()
                .any(|w| w.starts_with("alerts[3]: table t has no column nope")),
            "{why:?}"
        );
        recipe["alerts"].as_array_mut().unwrap().truncate(1);
        let alert = &checked(recipe).expect("checks").recipe.alerts[0];
        assert_eq!(
            (
                alert.session.value().is_some(),
                alert.trigger.value().is_some()
            ),
            (true, true)
        );
    }

    /// A recipe's alert never starts the agent: `desks/new` is not gated, so
    /// an agent's recipe would otherwise opt a watch in without approval.
    #[test]
    fn a_recipe_never_starts_the_agent() {
        let mut recipe = desk();
        recipe["alerts"] = json!([{"symbol": "equity:SIMA", "when": "above", "price": 5,
            "notify": {"agent": true}}]);
        let checked = checked(recipe).expect("checks");
        assert!(!checked.watches[0].alert.notify.agent);
        let notify = serde_json::to_value(&checked.recipe.alerts[0].notify).unwrap();
        assert_ne!(notify["agent"], json!(true), "{notify}");
    }

    /// `recipe` built as `desks/new` builds it, its tools planted under
    /// `dir`: the answer's recipe and the desk read back at once.
    fn answered_and_read(recipe: &Recipe, dir: &Path) -> (Recipe, Recipe) {
        let checked = checked(serde_json::to_value(recipe).unwrap()).expect("checks");
        let mut n = 100;
        let Built {
            meta,
            record,
            tools,
        } = built(&checked, None, NOW, || {
            n += 1;
            n
        });
        for tool in tools {
            match tool {
                Tool::Table { id, spec, rank } => table::plant(dir, &id, *spec, rank, NOW),
                Tool::Study { id, spec } => crate::study::run::plant(dir, &id, *spec, None, &[]),
            }
            .expect("planted");
        }
        let panes = (record.panes.iter())
            .map(|r| {
                let pane: Box<dyn taji_chart::Pane> = match (&r.symbol, r.timeframe) {
                    (Some(symbol), Some(tf)) if r.kind == PaneKindRecord::Chart => {
                        Box::new(taji_chart::ChartPane::new(
                            r.pane_id,
                            taji_chart::ChartEngine::new(800.0, 600.0),
                            taji_chart::ChartBinding::new(symbol.clone(), tf),
                        ))
                    }
                    _ => Box::new(taji_pane_layout::KindPane {
                        id: r.pane_id,
                        kind: r.kind.clone(),
                        props: r.props.clone(),
                        unread: None,
                    }),
                };
                (r.pane_id, pane)
            })
            .collect();
        let desk = Desk::from_record(meta, &record, panes, &mut |_| None).expect("a desk");
        (
            checked.recipe,
            of(&desk, Some(dir), &Shelf::load(dir)).recipe,
        )
    }

    /// Decision 4: the answer's recipe is the desk read back at once. The
    /// shipped earnings-season desk at its defaults (integer weights, a
    /// fold's partial `where`), an alert stating only its level, and a pane's
    /// `from`.
    #[test]
    fn a_built_desk_reads_back_as_its_answer() {
        let (earnings, _, _) =
            playbooks::founding(None, "earnings-season", &BTreeMap::new(), NOW).expect("a desk");
        let alerted = serde_json::from_value(json!({
            "layouts": [{"name": "Main", "tree": {"stack": {"panes": [{"kind": "chart"}]}}}],
            "alerts": [{"symbol": "equity:SIMA", "when": "below", "price": 100}],
        }))
        .expect("a recipe");
        let from = serde_json::from_value(laddered("Thinkorswim")).expect("a recipe");
        let [_, _, read] = [
            ("the earnings season", earnings),
            ("an alert's level alone", alerted),
            ("a pane's from", from),
        ]
        .map(|(case, recipe)| {
            let dir = tempfile::tempdir().unwrap();
            let (answer, read) = answered_and_read(&recipe, dir.path());
            assert_eq!(read, answer, "{case}");
            read
        });
        assert_eq!(
            read.layouts[0].tree.as_ref().unwrap().panes()[1]
                .from
                .as_deref(),
            Some("Thinkorswim")
        );
    }

    pub(super) fn written(id: &str, desk: Value) -> Value {
        json!({"id": id, "question": "Which ranks best?",
            "params": {"top": {"default": 2}},
            "steps": [
                {"table": {"as": "t", "universe": {"list": ["equity:SIMA", "equity:SIMB"]},
                           "columns": ["last", {"plot": "roc", "params": {"length": 5}, "as": "momentum"}]}},
                {"rank": {"of": "t", "weights": {"momentum": 1}}},
                {"study": {"as": "record", "events": {"rank": "t", "top": "$top", "each": "week"},
                           "measure": "forward", "horizons": [5], "from_utc": 1_577_836_800}},
            ],
            "when": "w", "say": "s", "never": "n", "keep": "k", "desk": desk})
    }

    /// A saved playbook's desk takes its steps and its params' defaults.
    #[test]
    fn a_playbooks_desk_takes_its_steps_and_params() {
        let mut inner = desk();
        inner.as_object_mut().unwrap().remove("tools");
        let mut recipe = desk();
        recipe["playbooks"] = json!([written("ranked", inner.clone())]);
        checked(recipe).expect("checks");
        let mut recipe = desk();
        inner["layouts"][0]["tree"]["split"]["b"]["stack"]["panes"][0]["props"]["source"]["table"] =
            json!("$nope");
        recipe["playbooks"] = json!([written("ranked", inner)]);
        let why = refused(recipe);
        assert!(
            why.iter().any(|w| w.starts_with("playbooks.ranked.desk.")),
            "{why:?}"
        );
    }

    /// Put in the view's own words, the playbook's value leaves a control that moves nothing.
    #[test]
    fn a_views_name_is_its_own_params_though_the_playbook_has_one_of_that_name() {
        let desk = |own: &Value, words: &Value| -> Recipe {
            let view = json!({"params": {"own": own}, "root": {"type": "tick",
                "value": {"product": "bars", "words": words, "column": "close"}}});
            serde_json::from_value(json!({"layouts": [{"name": "Main", "tree": {"stack": {
                "panes": [{"kind": "taji.view", "props": view}]}}}]}))
            .expect("a recipe")
        };
        let playbook = playbooks::Recipe {
            params: BTreeMap::new(),
            steps: Vec::new(),
            card: Default::default(),
        };
        let symbol = |default: &str| json!({"type": "symbol", "default": default});
        let number = |default: Value| json!({"type": "number", "default": default});
        let picked = |bars: &str| json!({"symbols": "$own", "timeframe": bars, "limit": "5"});
        let slid =
            |bars: &str| json!({"symbols": "equity:SIMA", "timeframe": bars, "limit": "$own"});
        let (sima, simb) = ("equity:SIMA", "equity:SIMB");
        for (case, given, own, words, played_own, played_words) in [
            (
                "a symbol",
                json!(simb),
                symbol(sima),
                picked("$bars"),
                symbol(sima),
                picked("D"),
            ),
            (
                "the playbook's its default",
                json!(simb),
                symbol("$own"),
                picked("$bars"),
                symbol(simb),
                picked("D"),
            ),
            (
                "a number",
                json!(20),
                number(json!(5)),
                slid("$bars"),
                number(json!(5)),
                slid("D"),
            ),
            (
                "the playbook's number its default",
                json!(20),
                number(json!("$own")),
                slid("$bars"),
                number(json!(20)),
                slid("D"),
            ),
        ] {
            let bound = json!({"own": given, "bars": "D"});
            let got = played(&desk(&own, &words), &playbook, bound.as_object().unwrap());
            assert_eq!(got, Ok(desk(&played_own, &played_words)), "{case}");
            checked(serde_json::to_value(got.unwrap()).unwrap())
                .unwrap_or_else(|why| panic!("{case}: {why:?}"));
        }
    }
}

#[cfg(test)]
mod plan {
    use taji_brokerage::InstrumentClass::{Equity, Index};
    use taji_plugin::vendor::Span;

    use serde_json::json;

    use super::tests::{MA_SRC, NOW, written};
    use super::*;
    use crate::plugin::readiness::Server;

    type Reads = &'static [(taji_brokerage::InstrumentClass, DataProduct, Span)];
    const NEWS: Reads = &[
        (Equity, DataProduct::News, Span::History),
        (Equity, DataProduct::Details, Span::History),
    ];

    fn server(id: &'static str, reads: Reads, linked: bool, on: bool) -> Server {
        Server {
            id,
            name: id.to_uppercase(),
            reads,
            fills: &[],
            unclassed: &[],
            metered: false,
            linked,
            on,
        }
    }

    /// One provider linked and on serving bars and quotes; news
    /// and details served only by one linked and off and one unlinked.
    fn world() -> World {
        World {
            servers: vec![
                server(
                    "on",
                    &[
                        (Equity, DataProduct::Bars, Span::History),
                        (Equity, DataProduct::Quotes, Span::Live),
                        (Equity, DataProduct::Quotes, Span::Now),
                    ],
                    true,
                    true,
                ),
                server("off", NEWS, true, false),
                server("far", NEWS, false, false),
            ],
            ..super::tests::world()
        }
    }

    /// A chart, a news pane, a pane kind nobody holds and a table pane;
    /// one tool, alert, added column, custom and saved playbook.
    fn sheet() -> Vec<Item> {
        let recipe = json!({
            "layouts": [{"name": "Main", "tree": {"split": {"dir": "col", "at": 14,
                "a": {"stack": {"panes": [{"kind": "chart", "indicators": [{"definition": "sma"}]}]}},
                "b": {"stack": {"panes": [
                    {"kind": "news"},
                    {"kind": "acme.flow"},
                    {"kind": "taji.table", "props": {"source": {"table": "t"}}}]}}}}}],
            "tools": [{"table": {"as": "t", "universe": {"list": ["equity:SIMA"]}, "columns": ["last"]}}],
            "alerts": [{"symbol": "equity:SIMA", "when": "above", "price": 5}],
            "watchlists": {"columns": [{"product": {"name": "quotes", "column": "bid"}}]},
            "customs": [{"name": "mine", "source": MA_SRC}],
            "playbooks": [written("ranked", Value::Null)],
        });
        let (world, host) = (world(), IndicatorHost::of(taji_indicators::defs::DEFS));
        let ground = Ground {
            world: &world,
            host: &host,
            chart: ("equity:SIMA".parse().unwrap(), Timeframe::Daily),
            settings: None,
            now: NOW,
        };
        let checked = check(&serde_json::from_value(recipe).unwrap(), &ground).expect("checks");
        plan(&checked, &world)
    }

    fn at<'a>(items: &'a [Item], path: &str) -> &'a Item {
        (items.iter())
            .find(|item| item.path == path)
            .unwrap_or_else(|| panic!("no item at {path}: {items:#?}"))
    }

    #[test]
    fn heavy_a_sheet_says_of_each_item_whether_what_it_reads_is_linked_and_who_serves_it() {
        let items = sheet();
        let chart = at(&items, "layouts[0].pane[0]");
        assert_eq!((chart.kind, chart.state), (ItemKind::Pane, State::Ready));
        assert_eq!(chart.needs[0].asks, ["on"]);
        assert_eq!(chart.needs[0].class, Some("equity"));
        assert_eq!(chart.sentence, "Ready: bars from ON");
        let sma = at(&items, "layouts[0].pane[0].indicators[0]");
        assert_eq!((sma.kind, sma.state), (ItemKind::Indicator, State::Ready));

        // The news pane follows the chart's class and names both who would serve.
        let news = at(&items, "layouts[0].pane[1]");
        assert_eq!(news.state, State::NoData);
        for plan in &news.needs {
            assert!(plan.asks.is_empty(), "{plan:?}");
            assert_eq!(plan.would, ["far", "off"]);
        }
        assert_eq!(
            news.sentence,
            "Needs news on equities: link FAR or turn on OFF; Needs instrument details on equities: link FAR or turn on OFF"
        );

        let flow = at(&items, "layouts[0].pane[2]");
        assert_eq!((flow.kind, flow.state), (ItemKind::Pane, State::NotBuilt));
        assert_eq!(flow.sentence, "Not built: no pane acme.flow");

        for (path, kind) in [
            ("layouts[0].pane[3]", ItemKind::Pane),
            ("tools.t", ItemKind::Tool),
            ("alerts[0]", ItemKind::Alert),
            ("watchlist.columns[0]", ItemKind::Column),
            ("customs.mine", ItemKind::Custom),
            ("playbooks.ranked", ItemKind::Playbook),
        ] {
            let item = at(&items, path);
            assert_eq!((item.kind, item.state), (kind, State::Ready), "{item:?}");
        }
        assert_eq!(at(&items, "tools.t").needs[0].asks, ["on"]);
        assert_eq!(at(&items, "alerts[0]").sentence, "Ready: quotes from ON");
        assert_eq!(items.len(), 10);

        let text = text(&items);
        let mut lines = text.lines();
        assert_eq!(lines.next(), Some("8 ready · 1 need data · 1 not built"));
        assert_eq!(
            lines.nth(3),
            Some("acme.flow (layouts[0].pane[2]): Not built: no pane acme.flow")
        );
    }

    /// A view's nodes follow its pane, each at its place with what it lacks;
    /// its own `$param`s are no playbook's, and one it lacks is its refusal.
    #[test]
    fn a_views_nodes_are_items_after_its_pane() {
        let mut world = world();
        let ui = world.plugins[0].ui.as_mut().expect("its [ui]");
        ui.panes.retain(|pane| pane.kind != stock_panes::VIEW);
        let mut pane = ui.panes[0].clone();
        pane.kind = stock_panes::VIEW.into();
        ui.panes.push(pane);
        let host = IndicatorHost::of(taji_indicators::defs::DEFS);
        let ground = Ground {
            world: &world,
            host: &host,
            chart: ("equity:SIMA".parse().unwrap(), Timeframe::Daily),
            settings: None,
            now: NOW,
        };
        let recipe = |symbols: &str| -> Recipe {
            let view = json!({"title": "Mine",
                "params": {"who": {"type": "select", "default": "equity:SIMA", "options": [{"value": "equity:SIMA"}]}},
                "root": {"type": "stack", "children": [
                    {"type": "segmented", "param": "who"},
                    {"type": "tick", "value": {"product": "quotes", "words": {"symbols": symbols}, "column": "bid"}},
                    {"type": "tick", "value": {"product": "depth", "words": {"symbols": symbols}, "column": "bid"}},
                    {"type": "tick", "value": {"product": "acme.flow", "column": "net"}}]}});
            serde_json::from_value(
                json!({"layouts": [{"name": "Main", "tree": {"stack": {"panes": [
                {"kind": "taji.view", "props": view}]}}}]}),
            )
            .expect("a recipe")
        };
        let checked = check(&recipe("$who"), &ground).expect("checks");
        let items = plan(&checked, &world);
        let said: Vec<_> = (items.iter())
            .map(|item| (item.path.as_str(), item.title.as_str(), item.state))
            .collect();
        assert_eq!(
            said,
            [
                ("layouts[0].pane[0]", "Mine", State::NotBuilt),
                (
                    "layouts[0].pane[0].root.children[1]",
                    "quotes",
                    State::Ready
                ),
                (
                    "layouts[0].pane[0].root.children[2]",
                    "depth",
                    State::NoData
                ),
                (
                    "layouts[0].pane[0].root.children[3]",
                    "acme.flow",
                    State::NotBuilt
                ),
            ]
        );
        assert!(items.iter().all(|item| item.kind == ItemKind::Pane));
        assert_eq!(items[0].sentence, "Not built: no product acme.flow");
        let refused = check(&recipe("$gone"), &ground).expect_err("refused");
        assert_eq!(
            refused,
            [(
                "layouts[0].pane[0]".to_owned(),
                "props: root.children[1]: words.symbols: no param gone".to_owned()
            )]
        );
    }

    /// The item at `path` of a recipe of `panes` over `SIMA`, planned in `world`.
    fn planned(world: &World, panes: Value, path: &str) -> Item {
        let recipe = json!({
            "layouts": [{"name": "Main", "tree": {"stack": {"panes": panes}}}],
        });
        let host = IndicatorHost::of(taji_indicators::defs::DEFS);
        let ground = Ground {
            world,
            host: &host,
            chart: ("equity:SIMA".parse().unwrap(), Timeframe::Daily),
            settings: None,
            now: NOW,
        };
        let checked = check(&serde_json::from_value(recipe).unwrap(), &ground).expect("checks");
        at(&plan(&checked, world), path).clone()
    }

    #[test]
    fn a_pane_is_judged_on_the_class_it_reads_and_an_indicator_on_its_charts_bars() {
        let on = |reads: Reads| World {
            servers: vec![server("on", reads, true, true)],
            ..super::tests::world()
        };
        // An equity's chain reads option chains; its statistics strip is a use.
        let chains = on(&[(
            taji_brokerage::InstrumentClass::Option,
            DataProduct::Chains,
            Span::History,
        )]);
        let panes = json!([{"kind": "chart"}, {"kind": "chain"}]);
        let chain = planned(&chains, panes, "layouts[0].pane[1]");
        assert_eq!(chain.state, State::Ready, "{}", chain.sentence);

        // An equity's bars, and an index's members and quotes.
        let beside = |kind: &str, toml: &str| {
            let world = World {
                plugins: vec![taji_plugin::Manifest::parse(toml)],
                ..on(&[
                    (Equity, DataProduct::Bars, Span::History),
                    (Index, DataProduct::Constituents, Span::History),
                    (Index, DataProduct::Quotes, Span::Now),
                ])
            };
            let panes = json!([{"kind": "chart"}, {"kind": kind}]);
            planned(&world, panes, "layouts[0].pane[1]")
        };
        let sectors = include_str!("../../../../plugins/taji-sectors/taji-plugin.toml");
        let map = beside("taji-sectors.map", sectors);
        assert_eq!(map.state, State::Ready, "{}", map.sentence);
        assert_eq!(map.needs[0].asks, ["on"]);
        let tape = beside(
            "acme.tape",
            r#"id = "acme"
name = "Acme"
version = "0.1.0"
taji = ">=0.4, <0.5"

[grants]
reads = ["quotes"]

[[ui.panes]]
kind = "acme.tape"
label = "Tape"
description = "The chart's quote."
reads = ["/get/quotes"]
"#,
        );
        assert_eq!(tape.state, State::NoData, "{}", tape.sentence);
        assert_eq!(tape.needs[0].class, Some("equity"));

        // A built-in indicator reads its chart's bars, which nobody serves here.
        let rsi = planned(
            &super::tests::world(),
            json!([{"kind": "chart", "indicators": [{"definition": "rsi"}]}]),
            "layouts[0].pane[0].indicators[0]",
        );
        assert_eq!(rsi.state, State::NoData, "{rsi:?}");
    }

    #[test]
    fn heavy_a_dry_or_refused_recipe_with_computed_custom_leaves_nothing_on_the_lane() {
        let computed = |tag: &str| {
            format!(
                r#"use taji::*;

#[derive(Clone)]
pub struct C {{
    h: Series,
    t: Plot,
}}

impl Indicator for C {{
    const NAME: &'static str = "Computed";
    const PANE: Pane = Pane::Own;
    fn new(d: &mut Declare) -> Self {{
        let _ = d.interval("tf", "1h");
        let h = d.bars("h").interval_input("tf").done();
        C {{ h, t: d.plot("t", Kind::Line) }}
    }}
    fn next(&mut self, _: &Bar, ctx: &Ctx, out: &mut Out<'_>) {{
        out.set(self.t, ctx.last(self.h).time);
    }}
}}

taji::export!(C);
// {tag}
"#
            )
        };
        let dry_src = computed("dry recipe computed custom cache test");
        let refused_src = computed("refused recipe computed custom cache test");
        let (world, host) = (world(), IndicatorHost::of(taji_indicators::defs::DEFS));
        let ground = Ground {
            world: &world,
            host: &host,
            chart: ("equity:SIMA".parse().unwrap(), Timeframe::Daily),
            settings: None,
            now: NOW,
        };

        let dry: Recipe = serde_json::from_value(json!({
            "layouts": [{"name": "Main", "tree": {"stack": {"panes": [
                {"kind": "chart", "indicators": [{"definition": "mine", "params": {"tf": "2h"}}]}
            ]}}}],
            "customs": [{"name": "mine", "source": dry_src}],
            "alerts": [{
                "symbol": "equity:SIMA",
                "of": {"indicator": {"name": "mine", "params": {"tf": "2h"}, "plot": "t"}},
                "when": "above",
                "price": 1.0,
            }],
        }))
        .unwrap();
        let checked = check(&dry, &ground).expect("dry recipe checks");
        assert!(checked.customs[0].1.computed);
        drop(checked);
        assert!(!taji_script::Lane::shared().holds(&dry_src));

        let refused: Recipe = serde_json::from_value(json!({
            "layouts": [{"name": "Main", "tree": {"stack": {"panes": [
                {"kind": "chart", "indicators": [{"definition": "mine", "params": {"tf": "2h"}}]},
                {"kind": "chart", "indicators": [{"definition": "mine", "params": {"unknown": 1}}]}
            ]}}}],
            "customs": [{"name": "mine", "source": refused_src}],
        }))
        .unwrap();
        assert!(check(&refused, &ground).is_err());
        assert!(!taji_script::Lane::shared().holds(&refused_src));
    }
}
