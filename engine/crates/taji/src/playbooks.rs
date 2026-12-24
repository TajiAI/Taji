//! Playbooks: a question's method as data. A playbook is
//! `agent/skills/taji/playbooks/<id>.md`, embedded here at build so the
//! kernel and the skill cannot disagree: front matter (`id`, `question`,
//! `params`, `steps`, `card`), YAML whose structured values are written as
//! JSON, then the prose the agent follows (`## When`, `## Say`, `## Never`,
//! `## Keep`, optional `## Desk`: one fenced `json` block, a
//! [`crate::recipe::Recipe`]). A [`Recipe`] is data over four step kinds
//! and no control flow: `read`, `study`, `table` and `rank`. A step member
//! written `$<name>` takes a param or an earlier read's value, a member of
//! `card.layers` a param. A run takes the study machinery's own thread, lane
//! and progress ([`Runs`]), and opens its view, an answer over the desk: on
//! its first table as that starts, else once its steps end, the last study's
//! card then in the table's place; a recipe of the trader's own runs through
//! the same check, refused only where it cannot run, a constraint by its id.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::{Arc, LazyLock, Mutex, PoisonError, mpsc};

use rust_embed::Embed;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use taji_brokerage::{DataProduct, Get, Subject};
use taji_chart_objects::DeskId;
use taji_chart_objects::agent_dto::{Lease, LeaseLayer};
use taji_script::Lane;

use crate::catalog::Origin;
use crate::plugin::Registry;
use crate::plugin::readiness::{Readiness, World};
use crate::stock_panes::{CardProps, StoredTable, StudyCard, TableProps, TableSource};
use crate::study::card::{self, Card, Gap};
use crate::study::run::Carried;
use crate::study::runs::{Note, Runs, Setup, StudyRun, TableRun};
use crate::study::stat::{Assumed, AssumedValue};
use crate::study::{Events, Spec, events, run as study};
use crate::table::{self, Table};
use crate::watches::Unread;
use crate::wire::{Code, Reply, Request};
use taji_plugin::Need;

/// The shipped playbooks. Cargo does not watch a proc macro's folder, so
/// [`build.rs`](../build.rs) re-runs this crate when it changes.
#[derive(Embed)]
#[folder = "../../../agent/skills/taji/playbooks/"]
struct Files;

/// Every shipped playbook, by id. A file that does not parse is this
/// build's defect, which `every_shipped_playbook_checks` catches.
static SHIPPED: LazyLock<Vec<Parsed>> = LazyLock::new(|| {
    let mut shipped: Vec<Parsed> = (Files::iter())
        .map(|name| {
            let file = Files::get(&name).expect("an embedded file");
            let text = std::str::from_utf8(&file.data).expect("UTF-8");
            let stem = name.strip_suffix(".md").unwrap_or(&name);
            Parsed::parse(stem, text).unwrap_or_else(|why| panic!("playbooks/{name}: {why}"))
        })
        .collect();
    shipped.sort_by(|a, b| a.id.cmp(&b.id));
    shipped
});

/// A playbook file, parsed.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Parsed {
    pub(crate) id: String,
    question: String,
    recipe: Recipe,
    pub(crate) prose: Prose,
}

/// A method as data: its params, its steps run in order, and its card's layout.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Recipe {
    /// Each param by name; one with no default the run must give.
    #[serde(default)]
    pub params: BTreeMap<String, Param>,
    /// Run in order: each `{read: …}`, `{study: …}`, `{table: …}` or `{rank: …}`.
    pub steps: Vec<Step>,
    /// The view's layout; its `layers`, each `{definition, params}`, are
    /// leased on the desk's focused chart, and a `lead` of `each_event` runs
    /// each study, and plants each on a Desk built from it, with `each_event`.
    #[serde(default)]
    pub card: Option<Value>,
}

/// One param of a recipe.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Param {
    /// What it is.
    #[serde(default)]
    pub about: Option<String>,
    /// Taken where the run gives none, and listed in `assumed` then.
    #[serde(default)]
    pub default: Option<Value>,
    /// What the screen's item fills, where it fills any; absent, nothing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fills: Option<ParamFill>,
}

/// What a window fills a param with from the item on screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ParamFill {
    /// One item id, `kind:key`.
    Symbol,
    /// A list of item ids.
    Symbols,
    /// Events, the `when` shape a study's `events` takes.
    Signal,
}

/// One step: its kind, and its body, any member of which may be `$<name>`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[schemars(rename = "RecipeStep")]
#[serde(rename_all = "snake_case")]
pub enum Step {
    /// A read: a product's rows, or one figure of the latest.
    Read(Value),
    /// A study's `Spec` (`POST /verb/desk/<id>/studies/run`); its
    /// `events.rank` may name an earlier table step by its `as`.
    Study(Value),
    /// A `TableSpec`: one row per symbol of a universe, as of now.
    Table(Value),
    /// A `RankSpec`: an earlier table's rows scored by the weighted mean of
    /// their columns' percentiles, and ordered by it.
    Rank(Value),
}

/// A `read` step's body.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Read {
    /// The name later steps take its value by, `$<as>`.
    #[serde(rename = "as")]
    pub name: String,
    /// The product read.
    pub product: String,
    /// The items read, `kind:key`; none for `economic`.
    #[serde(default)]
    #[schemars(with = "Vec<String>")]
    pub symbols: Vec<Subject>,
    /// `statistics`: the rows of this statistic alone.
    #[serde(default)]
    pub stat: Option<String>,
    /// `statistics`: a `YYYY-MM-DD` date, adding each symbol's
    /// `implied_move` on the first expiry after it.
    #[serde(default)]
    pub after: Option<String>,
    /// This column of the latest row, one figure; every row when unset.
    #[serde(default)]
    pub column: Option<String>,
    /// The span's start, UTC seconds.
    #[serde(default)]
    pub from_utc: Option<i64>,
    /// Read as of this UTC second (C4); now when unset.
    #[serde(default)]
    pub to_utc: Option<i64>,
}

/// A playbook's prose: what the agent says and never says around its card.
#[derive(Debug, Clone, PartialEq, Serialize, JsonSchema)]
pub struct Prose {
    /// Which questions it answers, and which it does not.
    pub when: String,
    /// What the answer must state, gaps included.
    pub say: String,
    /// What the answer must never state.
    pub never: String,
    /// What the kept tool does; alerts worth offering.
    pub keep: String,
    /// The desk it builds in one pass; `null` for none.
    pub desk: Option<crate::recipe::Recipe>,
}

/// A playbook whole, flat, as a file holds it and `Playbook` reads back.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Written {
    /// Its id, and its file's stem.
    pub id: String,
    /// The question it answers.
    pub question: String,
    /// Each param by name; one with no default the run must give.
    #[serde(default)]
    pub params: BTreeMap<String, Param>,
    /// Run in order.
    pub steps: Vec<Step>,
    /// The view's layout.
    #[serde(default)]
    pub card: Option<Value>,
    /// Which questions it answers, and which it does not.
    pub when: String,
    /// What the answer must state, gaps included.
    pub say: String,
    /// What the answer must never state.
    pub never: String,
    /// What the kept tool does; alerts worth offering.
    pub keep: String,
    /// The desk it builds in one pass.
    #[serde(default)]
    pub desk: Option<crate::recipe::Recipe>,
    /// The one-line note of the version a write stores, ≤ 1 KiB; never in the file.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub note: String,
}

impl Written {
    /// The shipped file form, which [`Parsed::parse`] reads. Every front
    /// matter value is JSON, so a question opening `[` or `"` reads back as
    /// written.
    #[must_use]
    pub fn text(&self) -> String {
        fn json(value: &impl Serialize) -> String {
            serde_json::to_string(value).expect("plain data renders")
        }
        let mut text = format!(
            "---\nid: {}\nquestion: {}\nparams: {}\n",
            json(&self.id),
            json(&self.question),
            json(&self.params),
        );
        if self.steps.is_empty() {
            text.push_str("steps: []\n");
        } else {
            text.push_str("steps:\n");
            for step in &self.steps {
                text.push_str(&format!("  - {}\n", json(step)));
            }
        }
        if let Some(card) = &self.card {
            text.push_str(&format!("card: {}\n", json(card)));
        }
        text.push_str("---\n");
        for (heading, prose) in [
            ("When", &self.when),
            ("Say", &self.say),
            ("Never", &self.never),
            ("Keep", &self.keep),
        ] {
            text.push_str(&format!("## {heading}\n\n{prose}\n\n"));
        }
        if let Some(desk) = &self.desk {
            let block = serde_json::to_string_pretty(desk).expect("plain data renders");
            text.push_str(&format!("## Desk\n\n```json\n{block}\n```\n"));
        }
        text
    }

    /// [`Self::text`], refused where it would not read back as posted: the
    /// file holds prose trimmed, and a prose line opening `## ` is a heading.
    ///
    /// # Errors
    /// Each member that would read back otherwise, or why the file would not parse.
    pub fn file(&self) -> Result<String, String> {
        let text = self.text();
        let again = Parsed::parse(&self.id, &text)
            .map_err(|why| format!("would not read back: {why}"))?
            .written();
        let filed = Written {
            note: String::new(),
            ..self.clone()
        };
        if again == filed {
            return Ok(text);
        }
        let (posted, read) = (json!(filed), json!(again));
        let differs: Vec<&str> = (posted.as_object().into_iter().flatten())
            .filter(|(member, value)| read.get(member.as_str()) != Some(*value))
            .map(|(member, _)| member.as_str())
            .collect();
        Err(format!(
            "{} would not read back as posted: prose is trimmed, and a line opening ## is a heading",
            differs.join(", ")
        ))
    }
}

/// One playbook as the index lists it.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct PlaybookEntry {
    /// The id its route takes.
    pub id: String,
    /// The question it answers.
    pub question: String,
    /// Each param by name, with its default.
    pub params: BTreeMap<String, Param>,
    /// What its steps read at their defaults, derived from them; a step
    /// that takes a param with no default adds its needs at the run.
    pub needs: Vec<Need>,
    /// On each class `needs` are read at, those no linked, on provider serves.
    pub readiness: Vec<Readiness>,
    pub origin: Origin,
}

/// `GET /read/playbooks`: every playbook, by id; a Desk's index, its saved
/// ones after.
#[derive(Debug, Serialize, JsonSchema)]
pub struct Playbooks(pub Vec<PlaybookEntry>);

/// One playbook whole: its entry, its steps and card, and its prose.
#[derive(Debug, Serialize, JsonSchema)]
pub struct Playbook {
    #[serde(flatten)]
    pub entry: PlaybookEntry,
    /// Run in order.
    pub steps: Vec<Step>,
    /// The view's layout.
    pub card: Option<Value>,
    #[serde(flatten)]
    pub prose: Prose,
}

/// A playbook's run: the params it is given.
#[derive(Debug, Clone, PartialEq, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PlaybookParams {
    /// Each param by name; the rest take their defaults.
    #[serde(default)]
    pub params: BTreeMap<String, Value>,
}

/// A recipe of the trader's own, and its params.
#[derive(Debug, Clone, PartialEq, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct InlineRecipe {
    pub recipe: Recipe,
    /// Each param by name; the rest take their defaults.
    #[serde(default)]
    pub params: BTreeMap<String, Value>,
}

/// What a playbook run is asked for.
#[derive(Debug, Clone, PartialEq)]
pub enum Asked {
    /// A playbook by id: the Desk's saved one, else a shipped one.
    Named {
        id: String,
        params: BTreeMap<String, Value>,
    },
    Inline(InlineRecipe),
}

/// What a playbook run answers.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct PlaybookRun {
    /// Its id: `GET /read/desk/<id>/playbooks/runs/<run>` reads it on.
    pub id: String,
    /// Each study step's run, in step order; one still `running` reads on at
    /// `GET /read/desk/<id>/studies/<study>`.
    pub studies: Vec<StudyRun>,
    /// Each table step's run, in step order; `cancel` at
    /// `POST /verb/desk/<id>/tables/<table>/cancel`.
    pub tables: Vec<TableRun>,
    /// The last study's card once every step has ended; `null` before, or
    /// with no study run.
    pub card: Option<Card>,
    /// The last table, ranked where a rank step scored it, once every step
    /// has ended; `null` before, or with no table step.
    pub table: Option<Table>,
    /// `card` and `table` as the kernel words them, then each of `read`, for
    /// the agent to quote.
    pub text: Option<String>,
    /// Each `read` step's value by its `as`: a figure of the run's instant,
    /// never one as it stood at a past event.
    pub read: BTreeMap<String, Value>,
    /// The answer it opened: its first table's from that table's start, then
    /// its last study's card, else its last table's, once every step has
    /// ended; `null` before, with nothing to show, or closed before its card
    /// took its place.
    pub view: Option<View>,
    /// What was not served: each failed read's, then each study card's and
    /// table's, then a view the desk refused.
    pub gaps: Vec<Gap>,
    /// Every param and spec member Taji defaulted.
    pub assumed: Vec<Assumed>,
    /// Why a step stopped the run; `null` while it runs or once it ends whole.
    pub reason: Option<String>,
}

/// A run's view: an answer floating over the desk (`GET
/// /read/desk/<id>/layout`'s `answers`), a `taji.card` on the last study and
/// its table with the recipe's layers leased on the focused chart, else a
/// `taji.table` on the last table.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct View {
    /// Its id, which `focus_pane`, `close_pane`, `set_props` and `keep` take.
    pub pane: u32,
}

/// Where a run opens its view: the desk's focused chart its lease names,
/// and a `layout/add_pane` body answered on the loop, the answer's id.
pub struct Opens {
    pub chart: Option<u32>,
    pub add: Box<Add>,
}

/// Opens a body in the place of the run's answer before it, where it opened
/// one, else as an answer of its own; `None` where that one was closed.
pub type Add = dyn Fn(Value, Option<u32>) -> Result<Option<u32>, String> + Send;

impl Parsed {
    /// The file `<stem>.md`'s text, parsed and checked against its defaults.
    pub(crate) fn parse(stem: &str, text: &str) -> Result<Self, String> {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Front {
            id: String,
            question: String,
            #[serde(default)]
            params: BTreeMap<String, Param>,
            steps: Vec<Step>,
            #[serde(default)]
            card: Option<Value>,
        }
        let rest = text
            .strip_prefix("---\n")
            .ok_or("no front matter: the file opens with ---")?;
        let (head, body) = rest
            .split_once("\n---\n")
            .ok_or("the front matter does not close with ---")?;
        let front: Front = serde_json::from_value(Value::Object(front_matter(head)?))
            .map_err(|e| e.to_string())?;
        if front.id != stem {
            return Err(format!("id {} in a file named {stem}", front.id));
        }
        Ok(Self {
            id: front.id,
            question: front.question,
            recipe: Recipe {
                params: front.params,
                steps: front.steps,
                card: front.card,
            },
            prose: prose(body)?,
        })
    }

    pub(crate) fn entry(&self, world: &World, origin: Origin) -> PlaybookEntry {
        let needs = needs(&self.recipe, &defaults(&self.recipe.params));
        PlaybookEntry {
            id: self.id.clone(),
            question: self.question.clone(),
            params: self.recipe.params.clone(),
            readiness: world.needs(&needs),
            needs,
            origin,
        }
    }

    fn whole(&self, world: &World, origin: Origin) -> Playbook {
        Playbook {
            entry: self.entry(world, origin),
            steps: self.recipe.steps.clone(),
            card: self.recipe.card.clone(),
            prose: self.prose.clone(),
        }
    }

    /// The flat form `playbooks/write` posts.
    pub(crate) fn written(&self) -> Written {
        Written {
            id: self.id.clone(),
            question: self.question.clone(),
            params: self.recipe.params.clone(),
            steps: self.recipe.steps.clone(),
            card: self.recipe.card.clone(),
            when: self.prose.when.clone(),
            say: self.prose.say.clone(),
            never: self.prose.never.clone(),
            keep: self.prose.keep.clone(),
            desk: self.prose.desk.clone(),
            note: String::new(),
        }
    }
}

/// Front matter as JSON: each unindented `key: value` line a member, its
/// value continued on the indented lines below it. A value opening `{` or
/// `[` is JSON, one opening `- ` a list of them, anything else a string.
fn front_matter(head: &str) -> Result<Map<String, Value>, String> {
    let mut entries: Vec<(String, String)> = Vec::new();
    for line in head.lines().filter(|line| !line.trim().is_empty()) {
        if line.starts_with([' ', '\t']) {
            let (_, raw) = entries
                .last_mut()
                .ok_or_else(|| format!("`{line}` is indented under no key"))?;
            raw.push('\n');
            raw.push_str(line.trim());
        } else {
            let (key, raw) =
                (line.split_once(':')).ok_or_else(|| format!("`{line}` is not key: value"))?;
            entries.push((key.trim().to_owned(), raw.trim().to_owned()));
        }
    }
    (entries.into_iter())
        .map(|(key, raw)| {
            let value = scalar(raw.trim()).map_err(|e| format!("{key}: {e}"))?;
            Ok((key, value))
        })
        .collect()
}

fn scalar(raw: &str) -> Result<Value, String> {
    if raw.starts_with("- ") {
        let mut items: Vec<String> = Vec::new();
        for line in raw.lines() {
            match line.strip_prefix("- ") {
                Some(item) => items.push(item.to_owned()),
                None => items
                    .last_mut()
                    .expect("the first line opens one")
                    .push_str(line),
            }
        }
        return items.iter().map(|item| scalar(item)).collect();
    }
    if raw.starts_with(['{', '[', '"']) {
        return serde_json::from_str(raw).map_err(|e| e.to_string());
    }
    Ok(Value::String(raw.to_owned()))
}

/// The prose under each `## ` heading.
fn prose(body: &str) -> Result<Prose, String> {
    let mut sections: BTreeMap<String, String> = BTreeMap::new();
    let mut at: Option<String> = None;
    for line in body.lines() {
        if let Some(heading) = line.strip_prefix("## ") {
            let heading = heading.trim().to_lowercase();
            if !["when", "say", "never", "keep", "desk"].contains(&heading.as_str()) {
                return Err(format!("## {heading}: When, Say, Never, Keep or Desk"));
            }
            sections.insert(heading.clone(), String::new());
            at = Some(heading);
        } else if let Some(at) = &at {
            let text = sections.get_mut(at).expect("opened at its heading");
            text.push_str(line);
            text.push('\n');
        }
    }
    let mut take = |name: &str| sections.remove(name).map(|text| text.trim().to_owned());
    let mut needed = |name: &str| take(name).ok_or_else(|| format!("no ## {name} section"));
    Ok(Prose {
        when: needed("when")?,
        say: needed("say")?,
        never: needed("never")?,
        keep: needed("keep")?,
        desk: take("desk").as_deref().map(desk).transpose()?,
    })
}

/// A `## Desk` section's text: one fenced `json` block, a recipe.
fn desk(text: &str) -> Result<crate::recipe::Recipe, String> {
    let lines: Vec<&str> = text.lines().collect();
    let fences = (lines.iter()).filter(|line| line.trim_start().starts_with("```"));
    if fences.count() > 2 {
        return Err(DESK_SECOND.to_owned());
    }
    match lines.as_slice() {
        ["```json", block @ .., "```"] => {
            serde_json::from_str(&block.join("\n")).map_err(|e| format!("## Desk: {e}"))
        }
        _ => Err(DESK_PROSE.to_owned()),
    }
}

/// A `## Desk` holding anything beside its block.
const DESK_PROSE: &str = "## Desk holds one fenced json block and nothing else";
/// A `## Desk` holding two blocks.
const DESK_SECOND: &str = "## Desk holds a second block: one recipe, one block";

/// Every shipped playbook, by id.
pub(crate) fn shipped() -> impl Iterator<Item = &'static Parsed> {
    SHIPPED.iter()
}

/// `GET /read/playbooks[/<id>]`, answered on the connection thread off the
/// embedded files; `None` for every other request.
pub fn intercept(request: &Request, registry: &Registry) -> Option<Reply> {
    if request.method != "GET" {
        return None;
    }
    if request.path == "/read/playbooks" {
        return Some(Reply::of(200, &index(None, &World::now(registry))));
    }
    let id = request.path.strip_prefix("/read/playbooks/")?;
    Some(match SHIPPED.iter().find(|p| p.id == id) {
        Some(p) => Reply::of(200, &p.whole(&World::now(registry), Origin::Taji)),
        None => Reply::refusal(Code::NotFound, format!("no playbook {id}")),
    })
}

/// The versioned directory of the playbook `id` the Desk under `dir` saves;
/// `None` for an id no file name can hold.
fn versions_of(dir: &Path, id: &str) -> Option<std::path::PathBuf> {
    crate::desks_dir::is_segment(id).then(|| dir.join(crate::desks_dir::PLAYBOOKS).join(id))
}

/// Version `n` of the playbook `id` saved under `dir`, read and parsed.
fn version_text(at: &Path, id: &str, n: u32) -> Result<Parsed, String> {
    let file = at.join(format!("{n}.md"));
    let text = std::fs::read_to_string(&file).map_err(|e| format!("{}: {e}", file.display()))?;
    Parsed::parse(id, &text)
}

/// The playbook `id` the Desk saved under `dir` at version `n`, else at its
/// seated one; `None` where it holds no such version. One that does not parse
/// (edited by hand) is `None`, logged.
pub(crate) fn saved_at(dir: &Path, id: &str, n: Option<u32>) -> Option<Parsed> {
    let at = versions_of(dir, id)?;
    let held = crate::desks_dir::versions(&at, crate::desks_dir::PLAYBOOK_FILES);
    let n = match n {
        Some(n) => held.versions.iter().any(|k| k.version == n).then_some(n)?,
        None => held.seated?,
    };
    version_text(&at, id, n)
        .inspect_err(|why| log::warn!("playbooks: {}@{n}: {why}", at.display()))
        .ok()
}

/// The playbooks a Desk saved under `dir`, each at its seated version, by id.
pub(crate) fn saved(dir: &Path) -> Vec<Parsed> {
    let Ok(ids) = std::fs::read_dir(dir.join(crate::desks_dir::PLAYBOOKS)) else {
        return Vec::new();
    };
    let mut saved: Vec<Parsed> = (ids.filter_map(Result::ok))
        .filter(|entry| entry.path().is_dir())
        .filter_map(|entry| saved_at(dir, entry.file_name().to_str()?, None))
        .collect();
    saved.sort_by(|a, b| a.id.cmp(&b.id));
    saved
}

/// `POST /verb/desk/<id>/playbooks/<playbook>/seat`: version `n` of the
/// playbook `id` saved under `dir` is the one read and run; the head clears the
/// pointer, and the version already seated changes nothing. The versions as
/// then read.
///
/// # Errors
/// 404 `not_found` for an id the Desk saved no version of, 404 `version` for an
/// `n` it does not hold, 400 `bad_ask` for a version that does not parse,
/// 500 `io`.
pub fn seat(dir: &Path, id: &str, n: u32) -> Result<crate::wire::DeskVersions, Reply> {
    let none = || Reply::refusal(Code::NotFound, format!("this desk saved no playbook {id}"));
    let at = versions_of(dir, id).ok_or_else(none)?;
    let before = crate::desks_dir::versions(&at, crate::desks_dir::PLAYBOOK_FILES);
    if before.versions.is_empty() {
        return Err(none());
    }
    if before.seated == Some(n) {
        return Ok(before);
    }
    if !before.versions.iter().any(|k| k.version == n) {
        return Err(crate::written::no_version(id, n));
    }
    version_text(&at, id, n).map_err(|why| Reply::refusal(Code::BadAsk, why))?;
    let pointer = (before.head != Some(n)).then_some(n);
    crate::desks_dir::seat(&at, pointer).map_err(|e| Reply::refusal(Code::Io, e))?;
    Ok(crate::desks_dir::versions(
        &at,
        crate::desks_dir::PLAYBOOK_FILES,
    ))
}

/// The version of the playbook `id` saved under `dir` that its reads and runs
/// take; `None` for an id it saved no version of.
pub(crate) fn seated(dir: &Path, id: &str) -> Option<u32> {
    let at = versions_of(dir, id)?;
    crate::desks_dir::versions(&at, crate::desks_dir::PLAYBOOK_FILES).seated
}

/// The playbook `id`: the one the Desk saved under `dir`, else a shipped one.
fn found(dir: Option<&Path>, id: &str) -> Option<(Parsed, Origin)> {
    let mine = dir.and_then(|dir| saved_at(dir, id, None));
    (mine.map(|p| (p, Origin::Yours)))
        .or_else(|| Some((SHIPPED.iter().find(|p| p.id == id)?.clone(), Origin::Taji)))
}

/// Every shipped playbook, then those the Desk saved under `dir`.
#[must_use]
pub fn index(dir: Option<&Path>, world: &World) -> Playbooks {
    let shipped = SHIPPED.iter().map(|p| p.entry(world, Origin::Taji));
    let mine = dir.map(saved).unwrap_or_default();
    let mine = mine.iter().map(|p| p.entry(world, Origin::Yours));
    Playbooks(shipped.chain(mine).collect())
}

/// `GET /read/desk/<id>/playbooks/<playbook>`: the playbook `id`, the Desk's
/// first ([`found`]).
#[must_use]
pub fn one(dir: Option<&Path>, id: &str, world: &World) -> Option<Playbook> {
    let (parsed, origin) = found(dir, id)?;
    Some(parsed.whole(world, origin))
}

/// `POST /verb/desk/<id>/playbooks/write`: `written` held as a Desk's saved
/// playbook is on `desk` ([`crate::recipe::saved`]), then written under its
/// `dir`; it as the one read then serves it.
///
/// # Errors
/// 400 `bad_ask` naming every refusal, `<path>: <why>` under the playbook,
/// or for a note past 1 KiB; 500 `io` for the filesystem's.
pub fn save(
    dir: &Path,
    written: &Written,
    ground: &crate::recipe::Ground,
    desk: DeskId,
) -> Result<Playbook, Reply> {
    if written.note.len() > crate::written::MAX_NOTE {
        return Err(Reply::refusal(Code::BadAsk, "note is past 1 KiB"));
    }
    let refused = crate::recipe::saved(written, ground, ground.host, desk);
    if !refused.is_empty() {
        let refused: Vec<String> = (refused.into_iter())
            .map(|(at, why)| match at.as_str() {
                "" => why,
                at => format!("{at}: {why}"),
            })
            .collect();
        return Err(Reply::refusal(Code::BadAsk, refused.join("; ")));
    }
    write(dir, written).map_err(|e| Reply::refusal(Code::Io, format!("{}: {e}", dir.display())))?;
    Ok(one(Some(dir), &written.id, ground.world).expect("a written playbook reads back"))
}

/// `one` as the next version `<dir>/playbooks/<id>/<N>.md` with its note,
/// unless its text is the head's; either way the head is seated. `one` is
/// checked first ([`crate::recipe::saved`]), so its id is a file stem.
///
/// # Errors
/// The filesystem's refusal.
pub fn write(dir: &Path, one: &Written) -> std::io::Result<()> {
    let at = dir.join(crate::desks_dir::PLAYBOOKS).join(&one.id);
    let text = one.text();
    let head =
        (crate::desks_dir::kept(&at, crate::desks_dir::PLAYBOOK_FILES).last()).map(|k| k.version);
    let head = head.and_then(|n| std::fs::read_to_string(at.join(format!("{n}.md"))).ok());
    if head.as_deref() != Some(text.as_str()) {
        crate::desks_dir::write_version(&at, "md", 0, &text, &one.note)?;
    }
    crate::desks_dir::seat(&at, None)
}

/// A run as it stands: what its steps gathered, and the studies and tables
/// it started, by id, which [`Playing::now`] reads as they stand; and the
/// body its view was last asked open with.
#[derive(Debug)]
pub struct Playing {
    ran: PlaybookRun,
    studies: Vec<String>,
    tables: Vec<String>,
    asked: Option<Value>,
}

impl Playing {
    /// The run on `desk` as it stands, its studies and tables read off `runs`,
    /// its table's `yours` columns badged off the studies under `dir`; what
    /// they serve beside it.
    #[must_use]
    pub fn now(
        held: &Mutex<Self>,
        runs: &Runs,
        desk: DeskId,
        dir: &Path,
    ) -> (PlaybookRun, Vec<crate::wire::Served>) {
        let (mut now, studies, tables) = {
            let held = lock(held);
            (held.ran.clone(), held.studies.clone(), held.tables.clone())
        };
        now.studies = (studies.iter())
            .filter_map(|id| runs.one(desk, None, id))
            .collect();
        now.tables = (tables.iter())
            .filter_map(|id| runs.table_run(desk, id))
            .collect();
        let yours = (now.table.as_mut())
            .map(|table| table::badged(std::slice::from_mut(table), dir, desk))
            .unwrap_or_default();
        (now, yours)
    }

    /// [`Self::now`] as its 200, serving its `yours` columns.
    fn reply(held: &Mutex<Self>, runs: &Runs, desk: DeskId, dir: &Path) -> Reply {
        let (now, served) = Self::now(held, runs, desk, dir);
        Reply {
            served,
            ..Reply::of(200, &now)
        }
    }
}

/// `GET /read/desk/<id>/playbooks/runs/<run>`: `desk`'s run `id` as it stands,
/// since Taji started, and what each `yours` column it serves marks.
#[must_use]
pub fn read_back(
    runs: &Runs,
    desk: DeskId,
    dir: &Path,
    id: &str,
) -> Option<(PlaybookRun, Vec<crate::wire::Served>)> {
    Some(Playing::now(
        runs.playbook(desk, id)?.as_ref(),
        runs,
        desk,
        dir,
    ))
}

/// Runs `asked` on `setup`'s desk, on a thread and a script lane of its own,
/// its studies and tables held in `runs`, its view opened through `opens`: its
/// first table's as that starts, where no study ran before it, then [`view`]'s.
/// The reply the connection thread waits on: the run once it ends, else at
/// [`crate::study::runs::ANSWER`] after its first study or table starts, as it
/// stands.
///
/// # Errors
/// 404 for no playbook of that id, the Desk's or shipped; 400 for a recipe [`check`] refuses
/// or a param with no default left out.
pub fn run(runs: &Runs, setup: Setup, asked: Asked, opens: Opens) -> Result<Reply, Reply> {
    let (recipe, given, question) = match asked {
        Asked::Named { id, params } => {
            let (named, _) = found(Some(&setup.dir), &id)
                .ok_or_else(|| Reply::refusal(Code::NotFound, format!("no playbook {id}")))?;
            (named.recipe, params, Some(named.question))
        }
        Asked::Inline(InlineRecipe { recipe, params }) => (recipe, params, None),
    };
    let layer = |layer: &LeaseLayer| leasable(&setup.host, setup.desk, layer);
    let (bound, assumed) = bound(&recipe, &given, setup.now, &layer)?;
    let id = taji_types::ids::mint("playbook").to_string();
    let (desk, dir) = (setup.desk, setup.dir.clone());
    let playing = Arc::new(Mutex::new(Playing {
        ran: PlaybookRun {
            id: id.clone(),
            studies: Vec::new(),
            tables: Vec::new(),
            card: None,
            table: None,
            text: None,
            read: BTreeMap::new(),
            view: None,
            gaps: Vec::new(),
            assumed: assumed.clone(),
            reason: None,
        },
        studies: Vec::new(),
        tables: Vec::new(),
        asked: None,
    }));
    runs.hold_playbook(desk, &id, playing.clone());
    let (notes, heard) = mpsc::channel();
    let (held, mine) = (runs.clone(), playing.clone());
    std::thread::Builder::new()
        .name("taji-playbook".into())
        .spawn(move || {
            let lane = Lane::start();
            let started = |id: &str| drop(notes.send(Note::Started(id.to_owned())));
            let carried = Carried {
                question,
                ..Carried::default()
            };
            let ended = steps(
                &held,
                &setup,
                &lane,
                &recipe,
                bound.clone(),
                &assumed,
                &carried,
                &mine,
                &opens,
                &started,
            )
            .map(|()| {
                let body = view(&recipe, &bound, &lock(&mine), &setup, opens.chart);
                if let Some(body) = body {
                    open(&mine, &opens, body);
                }
            });
            // Read back after the answer, the reason is all a failed step leaves.
            if let Err(why) = &ended {
                lock(&mine).ran.reason = Some(why.clone());
            }
            let ended = ended.map(|()| Playing::reply(&mine, &held, desk, &setup.dir));
            let _ = notes.send(Note::Ended(ended));
        })
        .expect("spawn a playbook");
    let held = runs.clone();
    Ok(runs.answer(heard, move |_| Playing::reply(&playing, &held, desk, &dir)))
}

/// Opens `body` as the run's view, in the place of the one before it, once a
/// body; a refusal is a gap, the view as it was.
fn open(playing: &Mutex<Playing>, opens: &Opens, body: Value) {
    let before = {
        let mut held = lock(playing);
        if held.asked.as_ref() == Some(&body) {
            return;
        }
        held.asked = Some(body.clone());
        held.ran.view.as_ref().map(|view| view.pane)
    };
    let kind = body["kind"].as_str().unwrap_or_default().to_owned();
    let opened = (opens.add)(body, before);
    let ran = &mut lock(playing).ran;
    match opened {
        Ok(pane) => ran.view = pane.map(|pane| View { pane }),
        Err(why) => ran.gaps.push(unviewed(kind, &why)),
    }
}

/// `recipe` bound to `given` and its defaults by [`check`], every param
/// given or defaulted, and what was defaulted.
///
/// # Errors
/// 400 for what [`check`] refuses or a param with no default left out.
fn bound(
    recipe: &Recipe,
    given: &BTreeMap<String, Value>,
    now: i64,
    layer: &dyn Fn(&LeaseLayer) -> Result<(), String>,
) -> Result<(Map<String, Value>, Vec<Assumed>), Reply> {
    let (bound, assumed) =
        check(recipe, given, now, layer).map_err(|why| Reply::refusal(Code::BadAsk, why))?;
    if let Some(name) = recipe.params.keys().find(|name| !bound.contains_key(*name)) {
        return Err(Reply::refusal(
            Code::BadAsk,
            format!("param {name} has no default: give it"),
        ));
    }
    Ok((bound, assumed))
}

/// `desks/new`'s `playbook`: the playbook `id`'s `## Desk`, the Desk's under
/// `dir` first ([`found`]), bound to `given` and its defaults
/// ([`crate::recipe::played`]); with the playbook's question and what was
/// defaulted, which its studies are planted with. Its card is not built, so
/// its layers are not judged.
///
/// # Errors
/// 404 for no playbook of that id; 400 for one with no `## Desk`, params
/// [`bound`] refuses, or a block that is no recipe once bound.
pub fn founding(
    dir: Option<&Path>,
    id: &str,
    given: &BTreeMap<String, Value>,
    now: i64,
) -> Result<(crate::recipe::Recipe, String, Vec<Assumed>), Reply> {
    let (named, _) = found(dir, id)
        .ok_or_else(|| Reply::refusal(Code::NotFound, format!("no playbook {id}")))?;
    let desk = (named.prose.desk.as_ref())
        .ok_or_else(|| Reply::refusal(Code::BadAsk, format!("playbook {id} has no ## Desk")))?;
    let (bound, assumed) = bound(&named.recipe, given, now, &|_| Ok(()))?;
    let recipe = crate::recipe::played(desk, &named.recipe, &bound)
        .map_err(|why| Reply::refusal(Code::BadRecipe, format!("desk: {why}")))?;
    Ok((recipe, named.question, assumed))
}

fn lock(held: &Mutex<Playing>) -> std::sync::MutexGuard<'_, Playing> {
    held.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The `layout/add_pane` body of `ran`'s view on `setup`'s desk: a card on
/// its last study, its table above it and the recipe's `card.layers` leased
/// on `chart`, each taking the study as its `study` word where it reads one,
/// on the symbol the study's bands are of; else a table pane on its last
/// table; `None` with neither.
fn view(
    recipe: &Recipe,
    bound: &Map<String, Value>,
    playing: &Playing,
    setup: &Setup,
    chart: Option<u32>,
) -> Option<Value> {
    let table = playing.ran.table.as_ref().map(|t| t.id.clone());
    let Some((study, card)) = playing.studies.last().zip(playing.ran.card.as_ref()) else {
        return Some(table_view(table?));
    };
    let props = CardProps::Study(StudyCard {
        study: study.clone(),
        table,
        part: None,
    });
    let layers: Vec<LeaseLayer> = (layers(recipe, bound).expect("checked").into_iter())
        .map(|mut layer| {
            let takes = match setup.host.resolve(Some(setup.desk), &layer.definition) {
                Ok(taji_indicators_host::Found::Layer(found)) => {
                    found.words.iter().any(|w| w.name == "study")
                }
                _ => false,
            };
            if takes {
                if !layer.params.is_object() {
                    layer.params = json!({});
                }
                layer.params["study"] = json!(study);
            }
            layer
        })
        .collect();
    let symbol = (card.rows.iter())
        .find_map(|row| Some(row.paths.as_ref()?.today.as_ref()?.symbol.clone()))
        .or_else(|| match card.symbols.as_slice() {
            [one] => Some(one.clone()),
            _ => None,
        });
    let lease = (chart.filter(|_| !layers.is_empty())).map(|chart| Lease {
        chart,
        symbol,
        layers,
    });
    Some(json!({
        "kind": crate::stock_panes::CARD,
        "props": props,
        "provisional": true,
        "lease": lease,
    }))
}

/// The `layout/add_pane` body of a view on `table`.
fn table_view(table: String) -> Value {
    let props = TableProps {
        source: TableSource::Table(StoredTable { table }),
        columns: Vec::new(),
        sort: None,
        line: None,
        title: None,
    };
    json!({"kind": crate::stock_panes::TABLE, "props": props, "provisional": true})
}

/// The gap a view the desk refused leaves: no product went unserved, so its
/// need names the view's pane kind.
fn unviewed(kind: String, why: &str) -> Gap {
    Gap {
        symbol: None,
        why: format!("no view: {why}"),
        tried: Vec::new(),
        need: Need {
            product: kind,
            span: "live".to_owned(),
            class: None,
            fields: Vec::new(),
            back: None,
            fresh: None,
            optional: false,
        },
        would: Vec::new(),
    }
}

/// Why `layer` is no layer of an enabled plugin on `desk` taking its params
/// ([`taji_indicators_host::Layer::words`]), as `add_pane` refuses one.
pub(crate) fn leasable(
    host: &taji_indicators_host::IndicatorHost,
    desk: DeskId,
    layer: &LeaseLayer,
) -> Result<(), String> {
    match host.resolve(Some(desk), &layer.definition) {
        Ok(taji_indicators_host::Found::Layer(found)) => found.words(&layer.params).map(drop),
        _ => Err(format!(
            "{} is no layer of an enabled plugin",
            layer.definition
        )),
    }
}

/// `recipe` bound to `given` and its defaults, and what was defaulted. A
/// param with no default left out stays unbound, its value given at the run:
/// a step taking it is checked then, as one taking an earlier read's is.
///
/// # Errors
/// A param it does not declare, an unknown
/// kind or member, a `$<name>` naming no param nor an earlier read's, a
/// product that is none, a `card.layers` row that is no `{definition,
/// params}` or that `layer` refuses, a rank of no earlier table, a study
/// judging its events by a read's value (a figure of now, C4's, [`of_now`]), or a
/// study spec [`study::plan`] refuses (a constraint by its id). A table spec
/// [`table::compute`] refuses is refused when it runs.
pub fn check(
    recipe: &Recipe,
    given: &BTreeMap<String, Value>,
    now: i64,
    layer: &dyn Fn(&LeaseLayer) -> Result<(), String>,
) -> Result<(Map<String, Value>, Vec<Assumed>), String> {
    if let Some(name) = given.keys().find(|name| !recipe.params.contains_key(*name)) {
        let declared: Vec<&str> = recipe.params.keys().map(String::as_str).collect();
        return Err(match declared.as_slice() {
            [] => format!("no param {name}: this recipe takes none"),
            declared => format!("no param {name}: this recipe takes {}", declared.join(", ")),
        });
    }
    let mut bound = Map::new();
    let mut assumed = Vec::new();
    for (name, param) in &recipe.params {
        match (given.get(name), &param.default) {
            (Some(value), _) => {
                bound.insert(name.clone(), value.clone());
            }
            (None, Some(default)) => {
                bound.insert(name.clone(), default.clone());
                assumed.push(Assumed {
                    param: name.clone(),
                    value: taken(default),
                });
            }
            (None, None) => {}
        }
    }
    for (k, one) in (layers(recipe, &bound)
        .map_err(|e| format!("card layers: {e}"))?
        .iter())
    .enumerate()
    {
        layer(one).map_err(|why| format!("card layers: {k}: {why}"))?;
    }
    let (mut read, mut tables) = (BTreeSet::new(), BTreeSet::new());
    for (i, step) in recipe.steps.iter().enumerate() {
        let n = i + 1;
        let body = step.body();
        let mut names = BTreeSet::new();
        references(body, &mut names);
        if let Some(name) = names
            .iter()
            .find(|name| !recipe.params.contains_key(*name) && !read.contains(*name))
        {
            return Err(format!(
                "step {n}: ${name} is no param nor an earlier read's"
            ));
        }
        if let Step::Study(_) = step
            && let Some(name) = of_now(body, &bound, &read).map_err(|e| format!("step {n}: {e}"))?
        {
            return Err(format!(
                "step {n}: C4: ${name} is read as it is now, not as it stood at each event; \
                 a study judges its events by a figure or a column of the event's own row"
            ));
        }
        let later = names.iter().any(|name| !bound.contains_key(name));
        let body = substituted(body, &bound);
        match step {
            Step::Read(_) => {
                let name = body["as"]
                    .as_str()
                    .ok_or_else(|| format!("step {n}: a read names itself with as"))?
                    .to_owned();
                if !later {
                    let one: Read =
                        serde_json::from_value(body).map_err(|e| format!("step {n}: {e}"))?;
                    product(&one.product).map_err(|e| format!("step {n}: {e}"))?;
                }
                if bound.contains_key(&name) || !read.insert(name.clone()) {
                    return Err(format!("step {n}: as {name} is taken"));
                }
            }
            Step::Table(_) => {
                let name = body.get("as").and_then(Value::as_str).map(str::to_owned);
                if !later {
                    serde_json::from_value::<table::Spec>(body)
                        .map_err(|e| format!("step {n}: {e}"))?;
                }
                if let Some(name) = name
                    && !tables.insert(name.clone())
                {
                    return Err(format!("step {n}: as {name} is taken"));
                }
            }
            Step::Rank(_) => {
                let of = body.get("of").and_then(Value::as_str).unwrap_or_default();
                if !tables.contains(of) {
                    return Err(format!(
                        "step {n}: rank of {of}: no earlier table is named so"
                    ));
                }
                if !later {
                    serde_json::from_value::<table::Rank>(body)
                        .map_err(|e| format!("step {n}: {e}"))?;
                }
            }
            _ if later => {}
            Step::Study(_) => {
                let spec: Spec =
                    serde_json::from_value(body).map_err(|e| format!("step {n}: {e}"))?;
                study::plan(&spec, now).map_err(|e| format!("step {n}: {e}"))?;
            }
        }
    }
    Ok((bound, assumed))
}

/// The first of `read`'s values a `study` body judges its events by, a figure
/// of now (C4): its member that, alone in a spec with `bound` taken and every
/// other name a figure, reads a feature ([`Spec::reads`]), sets a
/// threshold, or filters its event rows. A member naming a read that does
/// not parse alone is refused, as the hand list's is.
fn of_now(
    study: &Value,
    bound: &Map<String, Value>,
    read: &BTreeSet<String>,
) -> Result<Option<String>, serde_json::Error> {
    let Some(members) = study.as_object() else {
        return Ok(None);
    };
    for (key, member) in members {
        let mut names = BTreeSet::new();
        references(member, &mut names);
        let Some(name) = names.iter().find(|name| read.contains(*name)).cloned() else {
            continue;
        };
        let figures: Map<String, Value> = (names.into_iter())
            .filter(|name| !bound.contains_key(name))
            .map(|name| (name, json!(0)))
            .collect();
        let mut alone = json!({"events": {"list": []}});
        alone[key] = substituted(&substituted(member, bound), &figures);
        let spec: Spec = serde_json::from_value(alone)?;
        let filtered = matches!(&spec.events, Events::Product { filter, .. } if !filter.is_empty());
        let judges = spec.reads().next().is_some() || spec.threshold.is_some() || filtered;
        if judges {
            return Ok(Some(name));
        }
    }
    Ok(None)
}

/// `recipe`'s `card.layers` with `bound`'s params taken, each a
/// `{definition, params}`; none unset.
fn layers(
    recipe: &Recipe,
    bound: &Map<String, Value>,
) -> Result<Vec<LeaseLayer>, serde_json::Error> {
    match recipe.card.as_ref().and_then(|card| card.get("layers")) {
        Some(layers) => serde_json::from_value(substituted(layers, bound)),
        None => Ok(Vec::new()),
    }
}

impl Step {
    pub(crate) fn body(&self) -> &Value {
        match self {
            Self::Read(body) | Self::Study(body) | Self::Table(body) | Self::Rank(body) => body,
        }
    }
}

impl Read {
    /// What it reads on `symbol`'s class, or on none.
    fn need(&self, symbol: Option<&Subject>) -> Need {
        let implied = taji_brokerage::reference::Stat::ImpliedMove.word();
        Need {
            product: self.product.clone(),
            span: "history".to_owned(),
            class: symbol.and_then(Subject::class).map(|c| c.wire().to_owned()),
            fields: (self.after.iter()).map(|_| implied.to_owned()).collect(),
            back: crate::study::back(self.from_utc),
            fresh: None,
            optional: false,
        }
    }
}

/// What `recipe`'s steps read with `bound` taken, each step's derived from
/// it ([`crate::study::needs`], [`table::needs`], [`Read::need`]); a step
/// still taking a name `bound` lacks adds none, nor does a rank, which reads
/// the table it scores.
#[must_use]
pub fn needs(recipe: &Recipe, bound: &Map<String, Value>) -> Vec<Need> {
    let mut out: Vec<Need> = Vec::new();
    for step in &recipe.steps {
        let (Step::Read(body) | Step::Study(body) | Step::Table(body)) = step else {
            continue;
        };
        let body = substituted(body, bound);
        let mut unbound = BTreeSet::new();
        references(&body, &mut unbound);
        if !unbound.is_empty() {
            continue;
        }
        let read: Vec<Need> = match step {
            Step::Read(_) => serde_json::from_value::<Read>(body).map_or_else(
                |_| Vec::new(),
                |one| match one.symbols.as_slice() {
                    [] => vec![one.need(None)],
                    symbols => symbols.iter().map(|s| one.need(Some(s))).collect(),
                },
            ),
            Step::Study(_) => serde_json::from_value::<Spec>(body)
                .map_or_else(|_| Vec::new(), |spec| crate::study::needs(&spec)),
            _ => serde_json::from_value::<table::Spec>(body)
                .map_or_else(|_| Vec::new(), |spec| table::needs(&spec)),
        };
        for need in read {
            if !out.contains(&need) {
                out.push(need);
            }
        }
    }
    out
}

/// Each param's default, by name: what a run giving none binds.
#[must_use]
pub fn defaults(params: &BTreeMap<String, Param>) -> Map<String, Value> {
    (params.iter())
        .filter_map(|(name, param)| Some((name.clone(), param.default.clone()?)))
        .collect()
}

/// The product `word` names.
fn product(word: &str) -> Result<DataProduct, String> {
    let unclassed = [
        DataProduct::Economic,
        DataProduct::Series,
        DataProduct::Ipos,
    ];
    (DataProduct::of_wire(word))
        .or_else(|| unclassed.into_iter().find(|p| p.wire() == word))
        .ok_or_else(|| format!("no product {word}"))
}

/// A default as `assumed` lists it.
fn taken(value: &Value) -> AssumedValue {
    match value {
        Value::String(word) => AssumedValue::Word(word.clone()),
        Value::Array(_) => serde_json::from_value(value.clone()).map_or_else(
            |_| AssumedValue::Word(value.to_string()),
            AssumedValue::Bars,
        ),
        _ => AssumedValue::Word(value.to_string()),
    }
}

/// The name a string `$<name>` refers to; a `$` before no word is literal.
fn reference(text: &str) -> Option<&str> {
    let name = text.strip_prefix('$')?;
    let word = name.starts_with(|c: char| c.is_ascii_lowercase() || c == '_')
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_');
    word.then_some(name)
}

/// Every name `value` refers to.
pub(crate) fn references(value: &Value, out: &mut BTreeSet<String>) {
    match value {
        Value::String(text) => out.extend(reference(text).map(str::to_owned)),
        Value::Array(items) => items.iter().for_each(|item| references(item, out)),
        Value::Object(members) => members.values().for_each(|member| references(member, out)),
        _ => {}
    }
}

/// `value` with each reference `bound` holds replaced by its value.
pub(crate) fn substituted(value: &Value, bound: &Map<String, Value>) -> Value {
    match value {
        Value::String(text) => (reference(text).and_then(|name| bound.get(name)))
            .cloned()
            .unwrap_or_else(|| value.clone()),
        Value::Array(items) => Value::Array(items.iter().map(|v| substituted(v, bound)).collect()),
        Value::Object(members) => Value::Object(
            (members.iter())
                .map(|(key, member)| (key.clone(), substituted(member, bound)))
                .collect(),
        ),
        _ => value.clone(),
    }
}

/// Runs `recipe`'s steps in order on this thread, each study and table on
/// `lane` and held in `runs`, gathering into `playing`; then words the last
/// card and table. A read that fails is a gap, and a later step reading its
/// value does not run. A rank scores the table its `of` names and stores it
/// again. Where the card leads with `each_event`, each study runs with it.
/// The first table opens the run's view as it starts, where no study ran.
///
/// # Errors
/// A step that does not build once earlier reads are bound, a study or table
/// that never started, or a rank [`Runs::rank`] refuses.
#[allow(clippy::too_many_arguments)]
fn steps(
    runs: &Runs,
    setup: &Setup,
    lane: &Lane,
    recipe: &Recipe,
    mut bound: Map<String, Value>,
    assumed: &[Assumed],
    carried: &Carried,
    playing: &Mutex<Playing>,
    opens: &Opens,
    started: &dyn Fn(&str),
) -> Result<(), String> {
    let mut tables: BTreeMap<String, Table> = BTreeMap::new();
    let mut lines = Vec::new();
    let each_event = self::each_event(recipe);
    for (i, step) in recipe.steps.iter().enumerate() {
        let n = i + 1;
        let body = substituted(step.body(), &bound);
        let mut unread = BTreeSet::new();
        references(&body, &mut unread);
        if !unread.is_empty() {
            continue;
        }
        let built = |e: serde_json::Error| format!("step {n}: {e}");
        match step {
            Step::Read(_) => {
                let one: Read = serde_json::from_value(body).map_err(built)?;
                match self::read(&one, setup) {
                    Ok(value) => {
                        lines.push(said(&one, &value, setup.now));
                        lock(playing)
                            .ran
                            .read
                            .insert(one.name.clone(), value.clone());
                        bound.insert(one.name, value);
                    }
                    Err(gaps) => lock(playing).ran.gaps.extend(gaps),
                }
            }
            Step::Study(_) => {
                let mut body = body;
                if let Some(rank) = body.pointer_mut("/events/rank")
                    && let Some(table) = rank.as_str().and_then(|name| tables.get(name))
                {
                    *rank = json!(table.id);
                }
                let mut spec: Spec = serde_json::from_value(body).map_err(built)?;
                spec.each_event |= each_event;
                let one = runs.study(setup, lane, spec, assumed, carried, &|id| {
                    lock(playing).studies.push(id.to_owned());
                    started(id);
                })?;
                let ran = &mut lock(playing).ran;
                if let Some(card) = &one.card {
                    ran.gaps.extend(card.gaps.iter().cloned());
                    assume(ran, &card.assumed);
                }
                ran.card = one.card;
            }
            Step::Table(_) => {
                let spec: table::Spec = serde_json::from_value(body).map_err(built)?;
                let name = spec.name.clone();
                let one = runs.table(setup, lane, spec, &|id| {
                    let first = {
                        let mut held = lock(playing);
                        held.tables.push(id.to_owned());
                        held.tables.len() == 1 && held.studies.is_empty()
                    };
                    if first {
                        open(playing, opens, table_view(id.to_owned()));
                    }
                    started(id);
                })?;
                let ran = &mut lock(playing).ran;
                ran.gaps.extend(one.gaps.iter().cloned());
                assume(ran, &one.assumed);
                ran.table = Some(one.clone());
                tables.extend(name.map(|name| (name, one)));
            }
            Step::Rank(_) => {
                let rank: table::Rank = serde_json::from_value(body).map_err(built)?;
                let of = rank.of.clone();
                let mut one = (tables.remove(&of))
                    .ok_or_else(|| format!("step {n}: rank of {of}: that table did not run"))?;
                (runs.rank(setup.desk, &setup.dir, &mut one, rank))
                    .map_err(|e| format!("step {n}: {e}"))?;
                lock(playing).ran.table = Some(one.clone());
                tables.insert(of, one);
            }
        }
    }
    let ran = &mut lock(playing).ran;
    let text: Vec<String> = (ran.card.as_ref().map(Card::text).into_iter())
        .chain(ran.table.as_ref().map(table_text))
        .collect();
    let words = (!text.is_empty()).then(|| text.join("\n\n"));
    let text: Vec<String> = words.into_iter().chain(lines).collect();
    ran.text = (!text.is_empty()).then(|| text.join("\n"));
    Ok(())
}

/// Whether `recipe`'s card leads with `each_event`: each of its studies then
/// runs with `each_event`, run or planted on a Desk.
pub(crate) fn each_event(recipe: &Recipe) -> bool {
    (recipe.card.as_ref()).and_then(|card| card.get("lead")) == Some(&json!("each_event"))
}

/// `each` of `assumed` `ran` does not list yet, listed.
fn assume(ran: &mut PlaybookRun, assumed: &[Assumed]) {
    for each in assumed {
        if !ran.assumed.contains(each) {
            ran.assumed.push(each.clone());
        }
    }
}

/// The rows a table's text lists; its read holds the rest.
const TEXT_ROWS: usize = 10;

/// `table` as the kernel words it: its title and instant, its first
/// [`TEXT_ROWS`] rows' cells by column, each figure in its column's unit,
/// then its gaps and what it assumed.
fn table_text(table: &Table) -> String {
    let mut lines = vec![format!(
        "{}, as of {}: {} rows.",
        table.title,
        card::date(table.computed_utc),
        table.rows.len()
    )];
    for row in table.rows.iter().take(TEXT_ROWS) {
        let cells: Vec<String> = (table.columns.iter().zip(&row.cells))
            .map(|(column, cell)| match cell {
                Some(cell) => format!("{} {}", column.label, figure(cell.value, column)),
                None => format!("{} none", column.label),
            })
            .collect();
        lines.push(format!("{}: {}.", row.symbol, cells.join(", ")));
    }
    if let Some(more) = table.rows.len().checked_sub(TEXT_ROWS).filter(|&n| n > 0) {
        lines.push(format!("{more} more rows in the table."));
    }
    lines.extend(table.gaps.iter().map(Gap::text));
    lines.extend(crate::study::stat::assumed(&table.assumed));
    lines.join("\n")
}

/// `value` worded in `column`'s unit: a fraction as a percent, a price to the
/// cent, a count whole, a `fundamentals` unit after the figure.
fn figure(value: f64, column: &table::TableColumn) -> String {
    let plain = |value: f64| {
        let text = format!("{value:.4}");
        let text = text.trim_end_matches('0').trim_end_matches('.');
        text.to_owned()
    };
    match column.unit.as_deref() {
        Some("fraction") => format!("{:.1}%", value * 100.0),
        Some("percent") => format!("{}%", plain(value)),
        Some("price") => format!("{value:.2}"),
        Some("count") => format!("{value:.0}"),
        Some("ratio") | None => plain(value),
        Some(unit) => format!("{} {unit}", plain(value)),
    }
}

/// `one`'s `value` in a line of the run's text: a figure, or each row's
/// columns, named as read at its instant and at no event's.
fn said(one: &Read, value: &Value, now: i64) -> String {
    let at = jiff::Timestamp::from_second(one.to_utc.unwrap_or(now)).map_or_else(
        |_| now.to_string(),
        |at| at.strftime("%Y-%m-%d %H:%M UTC").to_string(),
    );
    let cell = |value: &Value| match value {
        Value::String(text) => text.clone(),
        other => other.to_string(),
    };
    let rows: Vec<String> = match value {
        Value::Array(rows) => (rows.iter())
            .map(|row| match row {
                Value::Object(row) => (row.iter())
                    .map(|(column, value)| format!("{column} {}", cell(value)))
                    .collect::<Vec<_>>()
                    .join(", "),
                other => cell(other),
            })
            .collect(),
        figure => vec![cell(figure)],
    };
    let rows = if rows.is_empty() {
        "no rows".to_owned()
    } else {
        rows.join("; ")
    };
    format!(
        "{}, read as of {at}, not as it stood at any event: {rows}.",
        one.name
    )
}

/// `one`'s value: its rows as objects, or its column of the latest row. A
/// read that fails is a gap on each symbol it names, with the providers tried.
fn read(one: &Read, setup: &Setup) -> Result<Value, Vec<Gap>> {
    let gaps = |Unread { why, tried, .. }: Unread| {
        let symbols: Vec<Option<&Subject>> = match one.symbols.as_slice() {
            [] => vec![None],
            symbols => symbols.iter().map(Some).collect(),
        };
        (symbols.into_iter())
            .map(|symbol| {
                let need = one.need(symbol);
                Gap {
                    symbol: symbol.map(ToString::to_string),
                    why: why.clone(),
                    tried: tried.clone(),
                    would: (setup.world.plan(&need, None).would.into_iter())
                        .map(str::to_owned)
                        .collect(),
                    need,
                }
            })
            .collect::<Vec<_>>()
    };
    let product = product(&one.product).map_err(|why| gaps(why.into()))?;
    let to = one.to_utc.unwrap_or(setup.now);
    let g = Get {
        from: one.from_utc,
        at: Some(to),
        words: (one.after.iter())
            .map(|day| ("after".to_owned(), day.clone()))
            .collect(),
        ..Get::new(product, one.symbols.clone(), to)
    };
    let mut rows = (setup.reads.rows)(&g)
        .and_then(|parts| {
            let batches: Vec<_> = parts.into_iter().map(|part| part.batch).collect();
            events::objects(&batches, product).map_err(Unread::from)
        })
        .map_err(gaps)?;
    if let Some(stat) = &one.stat {
        rows.retain(|row| row.get("stat").and_then(Value::as_str) == Some(stat));
    }
    match &one.column {
        None => Ok(Value::Array(rows.into_iter().map(Value::Object).collect())),
        Some(column) => (rows.last())
            .and_then(|row| row.get(column))
            .filter(|cell| !cell.is_null())
            .cloned()
            .ok_or_else(|| gaps(format!("no {column} in {}", product.wire()).into())),
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn recipe(value: Value) -> Recipe {
        serde_json::from_value(value).expect("a recipe")
    }

    /// A layer check passing every layer: no plugin's layers are seated here.
    fn any_layer(_: &LeaseLayer) -> Result<(), String> {
        Ok(())
    }

    /// A table's text words each figure by its column's unit, a fraction as a
    /// percent, and lists its top rows, not every row.
    #[test]
    fn a_tables_text_words_figures_by_unit_and_lists_its_top_rows() {
        let column = |name: &str, unit: Option<&str>| table::TableColumn {
            name: name.into(),
            label: name.into(),
            unit: unit.map(str::to_owned),
            how: String::new(),
            origin: None,
        };
        let cell = |value: f64| {
            Some(table::TableCell {
                value,
                provider: None,
                at_utc: 0,
            })
        };
        let rows = (0..TEXT_ROWS + 2)
            .map(|k| table::TableRow {
                symbol: format!("equity:SIM{k}"),
                cells: vec![cell(129.5), cell(5.0 / 6.0), cell(3.0), None],
            })
            .collect();
        let t = Table {
            id: "table-1".into(),
            spec: serde_json::from_value(json!({"universe": {"list": []}, "columns": []})).unwrap(),
            title: "Ranked".into(),
            rank: None,
            computed_utc: 1_765_000_000,
            columns: vec![
                column("Last", Some("price")),
                column("Score", Some("fraction")),
                column("Events", Some("count")),
                column("Iv", None),
            ],
            rows,
            filtered: 0,
            gaps: Vec::new(),
            assumed: Vec::new(),
            due: crate::study::runs::Due::Close,
            reading: None,
        };
        let text = table_text(&t);
        assert!(
            text.contains("equity:SIM0: Last 129.50, Score 83.3%, Events 3, Iv none."),
            "{text}"
        );
        assert!(!text.contains(&format!("SIM{TEXT_ROWS}:")), "{text}");
        assert!(text.contains("2 more rows"), "{text}");
    }

    /// A card layer's `$<name>` takes the param, given or defaulted, before
    /// the layer is judged; one its check refuses is refused by its index.
    #[test]
    fn a_card_layer_is_judged_with_its_params_taken_and_refused_by_its_index() {
        let r = recipe(json!({
            "params": {"layer": {"default": "taji.path_bands"}, "n": {"default": 2}},
            "steps": [{"study": {"events": listed()}}],
            "card": {"layers": [{"definition": "$layer", "params": {"n": "$n"}}]},
        }));
        let judged = Mutex::new(Vec::new());
        let layer = |one: &LeaseLayer| {
            judged.lock().unwrap().push(json!(one));
            Ok(())
        };
        let given = BTreeMap::from([("layer".to_owned(), json!("fake.walls"))]);
        check(&r, &given, 1_765_000_000, &layer).expect("checks");
        assert_eq!(
            judged.into_inner().unwrap(),
            [json!({"definition": "fake.walls", "params": {"n": 2}})]
        );

        let r = recipe(json!({
            "steps": [{"study": {"events": listed()}}],
            "card": {"layers": [
                {"definition": "taji.path_bands", "params": {}},
                {"definition": "taji.path_bands", "params": {"nope": 1}},
            ]},
        }));
        let refused = |layer: &LeaseLayer| match layer.params.get("nope") {
            Some(_) => Err("nope: no word of taji.paths".to_owned()),
            None => Ok(()),
        };
        assert_eq!(
            check(&r, &BTreeMap::new(), 1_765_000_000, &refused).unwrap_err(),
            "card layers: 1: nope: no word of taji.paths"
        );
    }

    fn refused(recipe: Value, given: Value) -> String {
        let given = serde_json::from_value(given).expect("params");
        check(&self::recipe(recipe), &given, 1_765_000_000, &any_layer).expect_err("refused")
    }

    fn listed() -> Value {
        json!({"list": [{"symbol": "equity:SIMQ", "at_utc": 1_700_000_000}]})
    }

    #[test]
    fn every_shipped_playbook_checks() {
        assert!(!SHIPPED.is_empty());
        // `taji.sessions` is the kernel's plugin's, registered at boot.
        taji_host::register_products(&taji_plugin::Plugin::manifest(&crate::sessions::Sessions))
            .expect("registers");
        // Index day trade's default product.
        let gex = include_str!("../../../../plugins/taji-gex/taji-plugin.toml");
        taji_host::register_products(&taji_plugin::Manifest::try_parse(gex).expect("parses"))
            .expect("registers");
        // Order flow's default product.
        let flow = include_str!("../../../../plugins/taji-orderflow/taji-plugin.toml");
        taji_host::register_products(&taji_plugin::Manifest::try_parse(flow).expect("parses"))
            .expect("registers");
        for p in SHIPPED.iter() {
            assert!(!p.prose.say.is_empty(), "{}", p.id);
            // Each param with no default, as the agent gives it.
            let given = (p.recipe.params.iter())
                .filter(|(_, param)| param.default.is_none())
                .map(|(name, _)| match name.as_str() {
                    "report" => (name.clone(), json!("2026-01-29")),
                    _ => (name.clone(), listed()),
                })
                .collect();
            check(&p.recipe, &given, 1_765_000_000, &any_layer)
                .unwrap_or_else(|why| panic!("{}: {why}", p.id));
        }
    }

    /// earnings-hold quotes each case's implied move and the card's coverage
    /// line word for word, never says Taji holds no past implied move, never
    /// counts reactions against one, and keeps the watchlisting that records
    /// the chain.
    #[test]
    fn earnings_hold_quotes_the_implied_moves_its_card_holds() {
        let p = (SHIPPED.iter().find(|p| p.id == "earnings-hold")).expect("shipped");
        let (say, never, keep) = (&p.prose.say, &p.prose.never, &p.prose.keep);
        assert!(say.contains("implied at that close"), "{say}");
        assert!(
            say.contains("`Implied moves:` line, word for word"),
            "{say}"
        );
        assert!(
            !format!("{say} {never}").contains("does not hold"),
            "{say} {never}"
        );
        assert!(
            never.contains("beat their implied move, past or today's"),
            "{never}"
        );
        assert!(keep.contains("watchlist the name"), "{keep}");
    }

    /// A Desk built from a playbook whose card leads with `each_event` plants
    /// its studies with it, as a run of that playbook runs them.
    #[test]
    fn a_desk_from_an_each_event_playbook_plants_its_studies_with_it() {
        let mut written = (SHIPPED.iter().find(|p| p.id == "earnings-hold"))
            .expect("shipped")
            .written();
        written.id = "hold-desk".into();
        written.desk = Some(
            serde_json::from_value(json!({"layouts": [{"name": "Main",
                "tree": {"stack": {"panes": [{"kind": "chart"}]}}}]}))
            .expect("a recipe"),
        );
        let dir = tempfile::tempdir().unwrap();
        written.file().expect("a file");
        write(dir.path(), &written).expect("saved");
        let given = BTreeMap::from([("report".to_owned(), json!("2026-12-18"))]);
        let (recipe, ..) =
            founding(Some(dir.path()), "hold-desk", &given, 1_765_000_000).expect("a desk");
        let studies: Vec<&Value> = (recipe.tools.iter())
            .filter_map(|step| match step {
                Step::Study(body) => Some(body),
                _ => None,
            })
            .collect();
        assert_eq!(studies.len(), 1, "{:?}", recipe.tools);
        assert_eq!(studies[0]["each_event"], true, "{}", studies[0]);
    }

    /// A shipped `## Desk`, bound at its params' defaults, is a recipe `check` passes.
    #[test]
    fn every_shipped_desk_checks() {
        let desks: Vec<_> = shipped().filter(|p| p.prose.desk.is_some()).collect();
        assert!(!desks.is_empty());
        for p in desks {
            let desk = p.prose.desk.as_ref().expect("a desk");
            let played = crate::recipe::played(desk, &p.recipe, &defaults(&p.recipe.params))
                .unwrap_or_else(|why| panic!("{}: {why}", p.id));
            let played = serde_json::to_value(&played).expect("serializes");
            if let Err(refused) = crate::recipe::tests::checked(played) {
                panic!("{}: {refused:?}", p.id);
            }
        }
    }

    #[test]
    fn every_shipped_playbook_renders_and_parses_back_equal() {
        for p in SHIPPED.iter() {
            let text = p
                .written()
                .file()
                .unwrap_or_else(|why| panic!("{}: {why}", p.id));
            let again = Parsed::parse(&p.id, &text).unwrap_or_else(|why| panic!("{why}\n{text}"));
            assert_eq!(&again, p);
        }
    }

    fn desked(desk: &str) -> String {
        let text = "---\nid: x\nquestion: \"[A]: real?\"\nsteps: []\n---\n## When\nAsked.\n## Say\nCounts.\n## Never\nLevels.\n## Keep\nAn alert.\n";
        format!("{text}## Desk\n\n{desk}\n")
    }

    #[test]
    fn a_desk_is_one_json_block_holding_a_recipe() {
        let block = "```json\n{\"layouts\": [{\"name\": \"Main\", \"tree\": {\"stack\": {\"panes\": [{\"kind\": \"chart\", \"timeframe\": \"D\"}]}}}], \"tools\": [{\"table\": {\"as\": \"t\"}}]}\n```";
        let p = Parsed::parse("x", &desked(block)).expect("parses");
        assert_eq!(p.question, "[A]: real?");
        let desk = p.prose.desk.clone().expect("a desk");
        assert_eq!(
            desk,
            serde_json::from_value::<crate::recipe::Recipe>(json!({
                "layouts": [{"name": "Main", "tree": {"stack": {"panes": [
                    {"kind": "chart", "timeframe": "D"}]}}}],
                "tools": [{"table": {"as": "t"}}],
            }))
            .unwrap()
        );
        assert_eq!(
            Parsed::parse("x", &p.written().text()).expect("reads back"),
            p
        );

        let prose = Parsed::parse("x", &desked(&format!("A desk for it.\n\n{block}")));
        assert_eq!(prose.expect_err("prose"), DESK_PROSE);
        let after = Parsed::parse("x", &desked(&format!("{block}\nThen trade.")));
        assert_eq!(after.expect_err("prose after"), DESK_PROSE);
        let second = Parsed::parse("x", &desked(&format!("{block}\n\n{block}")));
        assert_eq!(second.expect_err("a second block"), DESK_SECOND);
        let unknown = Parsed::parse(
            "x",
            &desked("```json\n{\"layouts\": [], \"panes\": []}\n```"),
        );
        assert!(
            unknown
                .expect_err("no recipe")
                .starts_with("## Desk: unknown field `panes`")
        );
    }

    #[test]
    fn front_matter_reads_words_json_and_lists_of_json() {
        let text = "---\nid: x\nquestion: Is it: real?\nparams: {\"h\": {\"default\": [5]}}\nsteps:\n  - {\"study\":\n     {\"events\": \"$when\"}}\n  - {\"read\": {}}\ncard: {\"lead\": \"verdict\"}\n---\n## When\nAsked.\n\n## Say\nCounts.\n## Never\nLevels.\n## Keep\nAn alert.\n";
        let p = Parsed::parse("x", text).expect("parses");
        assert_eq!(p.question, "Is it: real?");
        assert_eq!(
            p.recipe.steps,
            [
                Step::Study(json!({"events": "$when"})),
                Step::Read(json!({}))
            ]
        );
        assert_eq!(p.prose.say, "Counts.");
        assert_eq!(p.prose.desk, None);
        let err = Parsed::parse("y", text).expect_err("misnamed");
        assert_eq!(err, "id x in a file named y");
        let err = Parsed::parse("x", &text.replace("## Keep", "## Later")).expect_err("a heading");
        assert!(err.starts_with("## later"), "{err}");
    }

    #[test]
    fn a_default_taken_is_assumed_and_a_given_param_is_not() {
        let r = recipe(json!({
            "params": {"when": {}, "horizons": {"default": [5, 20]}},
            "steps": [{"study": {"events": "$when", "horizons": "$horizons"}}],
        }));
        let given = BTreeMap::from([("when".to_owned(), listed())]);
        let (bound, assumed) = check(&r, &given, 1_765_000_000, &any_layer).expect("checks");
        assert_eq!(bound["horizons"], json!([5, 20]));
        assert_eq!(
            assumed,
            [Assumed {
                param: "horizons".into(),
                value: AssumedValue::Bars(vec![5, 20])
            }]
        );
        let given = BTreeMap::from([
            ("when".to_owned(), listed()),
            ("horizons".to_owned(), json!([1])),
        ]);
        assert_eq!(
            check(&r, &given, 1_765_000_000, &any_layer)
                .expect("checks")
                .1,
            []
        );
    }

    /// A step reading one figure, as `$rank`.
    fn rank() -> Value {
        json!({"read": {"as": "rank", "product": "statistics", "symbols": ["equity:SIMQ"], "stat": "iv_rank", "column": "price"}})
    }

    #[test]
    fn a_recipe_is_refused_only_where_it_cannot_run_with_its_reason() {
        let study = |spec: Value| json!({"steps": [{"study": spec}]});
        let cases = [
            (
                "a table with no universe",
                json!({"steps": [{"table": {"columns": []}}]}),
                json!({}),
                "step 1: missing field `universe`",
            ),
            (
                "a rank of no table",
                json!({"steps": [{"study": {"events": listed()}}, {"rank": {"of": "t", "weights": {"last": 1}}}]}),
                json!({}),
                "step 2: rank of t: no earlier table is named so",
            ),
            (
                "two tables of one name",
                json!({"steps": [
                    {"table": {"as": "t", "universe": {"list": ["equity:SIMQ"]}, "columns": ["last"]}},
                    {"table": {"as": "t", "universe": {"list": ["equity:SIMQ"]}, "columns": ["last"]}},
                ]}),
                json!({}),
                "step 2: as t is taken",
            ),
            (
                "two reads of one name",
                json!({"steps": [
                    {"read": {"as": "x", "product": "earnings"}},
                    {"read": {"as": "x", "product": "earnings"}},
                ]}),
                json!({}),
                "step 2: as x is taken",
            ),
            (
                "a rank of an earlier table",
                json!({"steps": [
                    {"table": {"as": "t", "universe": {"list": ["equity:SIMQ"]}, "columns": ["last"]}},
                    {"rank": {"of": "t", "weights": {"last": 1}}},
                ]}),
                json!({}),
                "",
            ),
            (
                "events of no product",
                study(json!({"events": {"product": "nope", "symbols": ["equity:SIMQ"]}})),
                json!({}),
                "step 1: events come from earnings, economic, statistics or a plugin's product, not nope",
            ),
            (
                "a read of no product",
                json!({"steps": [{"read": {"as": "x", "product": "nope"}}]}),
                json!({}),
                "step 1: no product nope",
            ),
            (
                "a name nothing binds",
                study(json!({"events": "$when"})),
                json!({}),
                "step 1: $when is no param nor an earlier read's",
            ),
            (
                "a param not yet given",
                json!({"params": {"when": {}}, "steps": [{"study": {"events": "$when", "measure": "forward"}}]}),
                json!({}),
                "",
            ),
            (
                "a later step taking an earlier read's value",
                json!({"steps": [
                    {"read": {"as": "reported", "product": "earnings", "symbols": ["equity:SIMQ"], "column": "knowable_utc"}},
                    {"study": {"events": {"list": [{"symbol": "equity:SIMQ", "at_utc": "$reported"}]}}},
                ]}),
                json!({}),
                "",
            ),
            (
                "a param given to none",
                json!({"steps": []}),
                json!({"when": 1}),
                "no param when: this recipe takes none",
            ),
            (
                "a split on an event's own column",
                study(
                    json!({"events": {"product": "earnings", "symbols": ["equity:SIMQ"]}, "splits": [{"of": {"column": "eps_surprise_pct"}, "above": 0}], "measure": "forward"}),
                ),
                json!({}),
                "",
            ),
        ];
        for (case, recipe, given, why) in cases {
            if why.is_empty() {
                let given = serde_json::from_value(given).unwrap();
                check(&self::recipe(recipe), &given, 1_765_000_000, &any_layer).expect(case);
                continue;
            }
            assert_eq!(refused(recipe, given), why, "{case}");
        }
        // A split on a figure read now is look-ahead: refused by C4's id.
        let why = refused(
            study(json!({"events": listed(), "splits": [{"of": {"column": "iv"}, "above": 0}]})),
            json!({}),
        );
        assert!(why.starts_with("step 1: C4: "), "{why}");
        // A member naming a read that does not parse alone is refused, not passed.
        let why = refused(
            json!({"steps": [rank(), {"study": {"events": listed(), "only": "$rank"}}]}),
            json!({}),
        );
        assert!(why.starts_with("step 2: "), "{why}");
        assert!(!why.contains("C4"), "{why}");
        // An unknown kind is no step.
        let err = serde_json::from_value::<Recipe>(json!({"steps": [{"scan": {}}]})).unwrap_err();
        assert!(err.to_string().contains("unknown variant `scan`"), "{err}");
    }

    /// A read's figure is of now: a study judging past events by it is
    /// look-ahead wherever it sits, a feature holding one found in each member
    /// through `Spec::reads`.
    #[test]
    fn a_study_judged_by_a_reads_figure_is_refused_by_c4() {
        for (case, study) in [
            (
                "a hit's threshold",
                json!({"events": listed(), "hit": "exceeds", "threshold": "$rank"}),
            ),
            (
                "a split on an event's column",
                json!({"events": {"product": "earnings", "symbols": ["equity:SIMQ"]}, "splits": [{"of": {"column": "eps_surprise_pct"}, "above": "$rank"}]}),
            ),
            (
                "a split on time",
                json!({"events": listed(), "splits": [{"of": "time", "above": "$rank"}]}),
            ),
            (
                "an only on time",
                json!({"events": listed(), "only": [{"of": "time", "above": "$rank"}]}),
            ),
            (
                "a filter of the events",
                json!({"events": {"product": "statistics", "symbols": ["equity:SIMQ"], "where": {"price": {"above": "$rank"}}}}),
            ),
            (
                "a feature of splits",
                json!({"events": listed(), "splits": [{"of": {"trend": "$rank"}, "above": 0}]}),
            ),
            (
                "a feature of only",
                json!({"events": listed(), "only": [{"of": {"trend": "$rank"}, "above": 0}]}),
            ),
            (
                "a feature of near",
                json!({"events": listed(), "near": [{"of": {"trend": "$rank"}}]}),
            ),
        ] {
            let why = refused(json!({"steps": [rank(), {"study": study}]}), json!({}));
            assert!(
                why.starts_with("step 2: C4: $rank is read as it is now"),
                "{case}: {why}"
            );
        }
    }

    #[test]
    fn the_index_lists_what_the_steps_read_at_their_defaults() {
        let r = recipe(json!({
            "params": {
                "symbols": {"default": ["equity:AAPL"]},
                "when": {},
            },
            "steps": [
                {"read": {"as": "x", "product": "statistics", "symbols": "$symbols"}},
                {"study": {"events": {"product": "earnings", "symbols": "$symbols"}}},
                {"study": {"events": "$when"}},
            ],
        }));
        let bound = Map::from_iter([("symbols".to_owned(), json!(["equity:AAPL"]))]);
        let words: Vec<(String, Option<String>)> = (needs(&r, &bound).into_iter())
            .map(|need| (need.product, need.class))
            .collect();
        let equity = Some("equity".to_owned());
        assert_eq!(
            words,
            [
                ("statistics".into(), equity.clone()),
                ("bars".into(), equity.clone()),
                ("earnings".into(), equity),
            ]
        );
    }

    fn earnings_season(world: &World) -> PlaybookEntry {
        (SHIPPED.iter().find(|p| p.id == "earnings-season"))
            .expect("shipped")
            .entry(world, Origin::Taji)
    }

    #[test]
    fn earnings_seasons_index_lists_what_its_table_and_study_read() {
        let entry = earnings_season(&World::default());
        let read: BTreeSet<&str> = entry.needs.iter().map(|n| n.product.as_str()).collect();
        assert_eq!(
            read,
            BTreeSet::from(["bars", "constituents", "details", "earnings", "statistics"])
        );
        let implied = (entry.needs.iter()).find(|n| n.product == "statistics");
        assert_eq!(
            implied.map(|n| n.fields.as_slice()),
            Some(&["implied_move".to_owned()][..])
        );
        // Behind `implied_move` readiness reads a chain.
        let missing: BTreeSet<&str> = (entry.readiness.iter())
            .flat_map(|r| &r.missing)
            .map(|m| m.product.as_str())
            .collect();
        assert_eq!(
            missing,
            BTreeSet::from(["bars", "chains", "constituents", "details", "earnings"])
        );
    }

    #[test]
    fn earnings_seasons_readiness_names_the_earnings_provider_not_linked() {
        use crate::plugin::readiness::Server;
        use taji_brokerage::InstrumentClass::{Equity, Index, Option as Opt};
        use taji_plugin::vendor::Span::History;
        let server = |id: &'static str, on, reads, fills| Server {
            id,
            name: id.to_owned(),
            reads,
            fills,
            unclassed: &[],
            metered: false,
            linked: on,
            on,
        };
        let world = World {
            shipped: Vec::new(),
            servers: vec![
                server(
                    "linked",
                    true,
                    &[
                        (Equity, DataProduct::Bars, History),
                        (Equity, DataProduct::Statistics, History),
                        (Equity, DataProduct::Details, History),
                        (Index, DataProduct::Bars, History),
                        (Index, DataProduct::Constituents, History),
                        (Opt, DataProduct::Chains, History),
                    ],
                    &[(Opt, DataProduct::Chains, &["bid", "ask"])],
                ),
                server(
                    "reporter",
                    false,
                    &[(Equity, DataProduct::Earnings, History)],
                    &[],
                ),
            ],
            plugins: Vec::new(),
            written: Vec::new(),
        };
        let entry = earnings_season(&world);
        let missing: Vec<(&str, &[&str])> = (entry.readiness.iter())
            .flat_map(|r| &r.missing)
            .map(|m| (m.product.as_str(), m.providers.as_slice()))
            .collect();
        assert_eq!(missing, [("earnings", &["reporter"][..])]);
    }

    /// Its VIX split is a bars read: a provider of `index` bars meets every
    /// need it has on `index`.
    #[test]
    fn index_day_trades_vix_split_is_met_by_index_bars() {
        use crate::plugin::readiness::Server;
        use taji_brokerage::InstrumentClass::{Equity, Index};
        use taji_plugin::vendor::Span::History;
        let world = World {
            shipped: Vec::new(),
            servers: vec![Server {
                id: "bars",
                name: "bars".to_owned(),
                reads: &[
                    (Equity, DataProduct::Bars, History),
                    (Index, DataProduct::Bars, History),
                ],
                fills: &[],
                unclassed: &[],
                metered: false,
                linked: true,
                on: true,
            }],
            plugins: Vec::new(),
            written: Vec::new(),
        };
        let entry = (SHIPPED.iter().find(|p| p.id == "index-day-trade"))
            .expect("shipped")
            .entry(&world, Origin::Taji);
        assert!(
            (entry.needs.iter())
                .any(|n| n.product == "bars" && n.class.as_deref() == Some("index")),
            "{:?}",
            entry.needs
        );
        let unmet: Vec<(&str, &str)> = (entry.readiness.iter())
            .flat_map(|r| r.missing.iter().map(|m| (r.class, m.product.as_str())))
            .collect();
        assert_eq!(unmet, [("equity", "taji-gex.levels")]);
    }

    #[test]
    fn a_read_refused_is_a_gap_naming_the_providers_tried() {
        let tried = vec![taji_brokerage::read::Tried {
            provider: taji_alpaca::provider(),
            why: "statistics: vendor down".into(),
        }];
        let refused = tried.clone();
        let setup = Setup {
            desk: taji_chart_objects::DeskId::new(),
            dir: std::env::temp_dir(),
            host: taji_indicators_host::IndicatorHost::of(taji_indicators::defs::DEFS),
            reads: crate::study::runs::Reads {
                bars: Box::new(|_: &crate::data::SubscriptionKey, _, _| Ok(Vec::new().into())),
                rows: Box::new(move |_: &Get| {
                    Err(Unread {
                        why: "vendor down".into(),
                        tried: refused.clone(),
                        unserved: false,
                    })
                }),
            },
            hub: Arc::new(taji_trading::hub::Local),
            lists: Vec::new(),
            world: World::default(),
            store: taji_trading::hub::store::Store::own_memory(),
            now: 1_765_000_000,
        };
        let one: Read = serde_json::from_value(
            json!({"as": "x", "product": "statistics", "symbols": ["equity:SIMQ"]}),
        )
        .unwrap();
        let gaps = read(&one, &setup).expect_err("refused");
        assert_eq!(gaps.len(), 1);
        assert_eq!(gaps[0].tried, tried);
    }

    /// A plane whose every read waits on its gate, then is refused.
    struct Gated(Mutex<mpsc::Receiver<()>>);

    #[async_trait::async_trait]
    impl taji_trading::hub::HistoryPlane for Gated {
        async fn get(
            &self,
            _: &Get,
            _: &taji_brokerage::Policy,
            _: i64,
        ) -> Result<Result<taji_brokerage::Answer, taji_brokerage::Miss>, taji_brokerage::ReadError>
        {
            let gate = self.0.lock().unwrap();
            let _ = gate.recv_timeout(std::time::Duration::from_secs(10));
            Err(taji_brokerage::ReadError::Vendor {
                tried: Vec::new(),
                provider: taji_alpaca::provider(),
                reason: "vendor down".into(),
            })
        }
    }

    /// A view the desk refuses after the steps ran is one of the run's gaps.
    #[test]
    fn a_view_refused_is_a_gap_of_the_run() {
        let (open, gate) = mpsc::channel::<()>();
        drop(open);
        let (runs, dir) = (Runs::default(), tempfile::tempdir().unwrap());
        let setup = Setup {
            desk: taji_chart_objects::DeskId::new(),
            dir: dir.path().to_owned(),
            host: taji_indicators_host::IndicatorHost::of(taji_indicators::defs::DEFS),
            reads: crate::study::runs::Reads {
                bars: Box::new(|_: &crate::data::SubscriptionKey, _, _| Ok(Vec::new().into())),
                rows: Box::new(|_: &Get| Ok(Vec::new())),
            },
            hub: Arc::new(Gated(Mutex::new(gate))),
            lists: Vec::new(),
            world: World::default(),
            store: taji_trading::hub::store::Store::own_memory(),
            now: 1_765_000_000,
        };
        let asked = Asked::Inline(InlineRecipe {
            recipe: recipe(json!({"steps": [
                {"table": {"universe": {"list": ["equity:SIMQ"]}, "columns": ["last"]}},
            ]})),
            params: BTreeMap::new(),
        });
        let opens = Opens {
            chart: None,
            add: Box::new(|_, _| Err("no window".into())),
        };
        let answered = run(&runs, setup, asked, opens).expect("runs").settled();
        let ran: Value = serde_json::from_slice(&answered.body).expect("a run");
        assert_eq!(ran["view"], Value::Null, "{ran}");
        let gaps = ran["gaps"].as_array().expect("gaps");
        assert!(
            gaps.iter()
                .any(|gap| gap["why"] == "no view: no window"
                    && gap["need"]["product"] == "taji.table"),
            "{ran}"
        );
    }

    /// The pane is on the desk from the table's start: the answer made while
    /// every read still waits carries its view.
    #[test]
    fn a_runs_view_opens_as_its_first_table_starts() {
        let (open, gate) = mpsc::channel::<()>();
        let (mut runs, dir) = (Runs::default(), tempfile::tempdir().unwrap());
        // It answers as the table starts.
        runs.answer = std::time::Duration::ZERO;
        let setup = Setup {
            hub: Arc::new(Gated(Mutex::new(gate))),
            ..refusing(dir.path())
        };
        let asked = Asked::Inline(InlineRecipe {
            recipe: recipe(json!({"steps": [
                {"table": {"universe": {"list": ["equity:SIMQ"]}, "columns": ["last"]}},
            ]})),
            params: BTreeMap::new(),
        });
        let (sent, opened) = mpsc::channel();
        let opens = Opens {
            chart: None,
            add: Box::new(move |body, _| {
                sent.send(body).expect("the test listens");
                Ok(Some(7))
            }),
        };
        let answered = run(&runs, setup, asked, opens).expect("runs").settled();
        let ran: Value = serde_json::from_slice(&answered.body).expect("a run");
        assert_eq!(ran["tables"][0]["state"], "running", "{ran}");
        assert_eq!(ran["view"], json!({"pane": 7}), "{ran}");
        let body = opened.try_recv().expect("opened");
        assert_eq!(body["kind"], crate::stock_panes::TABLE);
        assert_eq!(body["props"]["source"]["table"], ran["tables"][0]["id"]);
        drop(open);
    }

    /// Each view a run opens and the pane whose place it takes: its first
    /// table's as that starts, unless a study ran before it, then its last.
    #[test]
    fn a_runs_steps_say_what_it_opens_and_in_whose_place() {
        let table = json!({"table": {"universe": {"list": ["equity:SIMQ"]}, "columns": ["last"]}});
        let study = json!({"study": {"events": listed()}});
        let (tabled, carded) = (crate::stock_panes::TABLE, crate::stock_panes::CARD);
        for (steps, wanted) in [
            (vec![&study], vec![(carded, None)]),
            (vec![&study, &table], vec![(carded, None)]),
            (vec![&table], vec![(tabled, None)]),
            (
                vec![&table, &table],
                vec![(tabled, None), (tabled, Some(7))],
            ),
            (
                vec![&table, &study],
                vec![(tabled, None), (carded, Some(7))],
            ),
        ] {
            let (mut runs, dir) = (Runs::default(), tempfile::tempdir().unwrap());
            runs.answer = taji_trading::hub::fake::HANG;
            let asked = Asked::Inline(InlineRecipe {
                recipe: recipe(json!({ "steps": steps })),
                params: BTreeMap::new(),
            });
            let (sent, opened) = mpsc::channel();
            let opens = Opens {
                chart: None,
                add: Box::new(move |body, before| {
                    let kind = body["kind"].as_str().unwrap_or_default().to_owned();
                    sent.send((kind, before)).expect("the test listens");
                    Ok(Some(7))
                }),
            };
            let answered = run(&runs, refusing(dir.path()), asked, opens).expect("runs");
            let ran: Value = serde_json::from_slice(&answered.settled().body).expect("a run");
            assert_eq!(ran["view"], json!({"pane": 7}), "{ran}");
            let opened: Vec<_> = opened.iter().collect();
            let opened: Vec<_> = opened.iter().map(|(k, at)| (k.as_str(), *at)).collect();
            assert_eq!(opened, wanted, "{steps:?}");
        }
    }

    /// A run's table reads as the tables read does: a `yours` column with
    /// its badge, which its reply serves.
    #[test]
    fn a_runs_reply_serves_its_tables_yours_column_with_its_badge() {
        let dir = tempfile::tempdir().unwrap();
        let table: Table = serde_json::from_value(json!({
            "id": "t1", "rank": null, "title": "1 symbols", "computed_utc": 0,
            "spec": {"universe": {"list": ["equity:SIMA"]}, "columns": [{"plot": "mine@2"}]},
            "columns": [{"name": "mine", "label": "mine", "unit": null, "how": "plot",
                         "origin": {"origin": "yours", "name": "mine@2", "badge": null, "said": null}}],
            "rows": [], "gaps": [], "assumed": [],
        }))
        .expect("a table");
        let playing = Mutex::new(Playing {
            ran: PlaybookRun {
                id: "p1".into(),
                studies: Vec::new(),
                tables: Vec::new(),
                card: None,
                table: Some(table),
                text: None,
                read: BTreeMap::new(),
                view: None,
                gaps: Vec::new(),
                assumed: Vec::new(),
                reason: None,
            },
            studies: Vec::new(),
            tables: Vec::new(),
            asked: None,
        });
        let desk = DeskId::new();
        let reply = Playing::reply(&playing, &Runs::default(), desk, dir.path());
        assert_eq!(
            reply.served,
            [crate::wire::Served::Desk(desk, "mine@2".to_owned())]
        );
        let now: Value = serde_json::from_slice(&reply.body).expect("a run");
        assert_eq!(
            now["table"]["columns"][0]["origin"]["said"],
            "Read mine@2, written on this desk: untested"
        );
    }

    #[test]
    fn a_step_failing_after_the_answer_leaves_its_reason_in_the_read_back() {
        let (open, gate) = mpsc::channel();
        let (runs, dir) = (Runs::default(), tempfile::tempdir().unwrap());
        let setup = Setup {
            desk: taji_chart_objects::DeskId::new(),
            dir: dir.path().to_owned(),
            host: taji_indicators_host::IndicatorHost::of(taji_indicators::defs::DEFS),
            reads: crate::study::runs::Reads {
                bars: Box::new(|_: &crate::data::SubscriptionKey, _, _| Ok(Vec::new().into())),
                rows: Box::new(|_: &Get| Ok(Vec::new())),
            },
            hub: Arc::new(Gated(Mutex::new(gate))),
            lists: Vec::new(),
            world: World::default(),
            store: taji_trading::hub::store::Store::own_memory(),
            now: 1_765_000_000,
        };
        let desk = setup.desk;
        let recipe = recipe(json!({"steps": [
            {"table": {"as": "t", "universe": {"list": ["equity:SIMQ"]}, "columns": ["last"]}},
            {"rank": {"of": "t", "weights": {"nope": 1}}},
        ]}));
        let asked = Asked::Inline(InlineRecipe {
            recipe,
            params: BTreeMap::new(),
        });
        let opens = Opens {
            chart: None,
            add: Box::new(|_, _| Err("no window".into())),
        };
        let answered = run(&runs, setup, asked, opens).expect("runs").settled();
        let ran: Value = serde_json::from_slice(&answered.body).expect("a run");
        let id = ran["id"]
            .as_str()
            .expect("running at the answer")
            .to_owned();
        assert_eq!(ran["reason"], Value::Null);
        drop(open);
        let mut reason = None;
        taji_types::testing::until("the step fails", || {
            reason = read_back(&runs, desk, dir.path(), &id).and_then(|(ran, _)| ran.reason);
            reason.is_some()
        });
        let reason = reason.unwrap();
        assert!(reason.starts_with("step 2: weights nope"), "{reason}");
    }

    /// A playbook saved on a Desk: a table step on two symbols, defaulted.
    fn mine(id: &str, question: &str) -> Value {
        json!({"id": id, "question": question,
            "params": {"symbols": {"about": "The symbols ranked.", "default": ["equity:SIMA", "equity:SIMB"]}},
            "steps": [{"table": {"as": "t", "universe": {"list": "$symbols"}, "columns": ["last"]}}],
            "when": "Asked which is highest.", "say": "Each last.", "never": "A target.",
            "keep": "The table."})
    }

    /// `written` saved under `dir` as `playbooks/write` saves it.
    fn saved(dir: &Path, written: Value) -> Result<Playbook, Reply> {
        let (world, host) = (
            World::default(),
            taji_indicators_host::IndicatorHost::of(taji_indicators::defs::DEFS),
        );
        let ground = crate::recipe::Ground {
            world: &world,
            host: &host,
            chart: ("equity:SIMA".parse().unwrap(), taji_types::Timeframe::Daily),
            settings: None,
            now: 1_765_000_000,
        };
        let written = serde_json::from_value(written).expect("a playbook");
        save(dir, &written, &ground, DeskId::new())
    }

    /// The members `playbook` reads back that `written` posts.
    fn posted(playbook: &Playbook, written: &Value) -> Value {
        let back = json!(playbook);
        (written.as_object().unwrap().keys())
            .map(|member| (member.clone(), back[member].clone()))
            .collect()
    }

    /// A Desk on `dir` whose every read is refused at once.
    fn refusing(dir: &Path) -> Setup {
        let (open, gate) = mpsc::channel::<()>();
        drop(open);
        Setup {
            desk: DeskId::new(),
            dir: dir.to_owned(),
            host: taji_indicators_host::IndicatorHost::of(taji_indicators::defs::DEFS),
            reads: crate::study::runs::Reads {
                bars: Box::new(|_: &crate::data::SubscriptionKey, _, _| Ok(Vec::new().into())),
                rows: Box::new(|_: &Get| Ok(Vec::new())),
            },
            hub: Arc::new(Gated(Mutex::new(gate))),
            lists: Vec::new(),
            world: World::default(),
            store: taji_trading::hub::store::Store::own_memory(),
            now: 1_765_000_000,
        }
    }

    #[test]
    fn a_saved_playbook_reads_back_as_posted_listed_after_the_shipped_and_runs() {
        let dir = tempfile::tempdir().unwrap();
        let written = mine("highest", "Which is highest?");
        let answered = saved(dir.path(), written.clone()).expect("saved");
        assert_eq!(posted(&answered, &written), written);
        assert_eq!(answered.entry.origin, Origin::Yours);
        let one = one(Some(dir.path()), "highest", &World::default()).expect("read back");
        assert_eq!(posted(&one, &written), written);

        let index = index(Some(dir.path()), &World::default()).0;
        let ids: Vec<(&str, Origin)> = index.iter().map(|p| (p.id.as_str(), p.origin)).collect();
        assert_eq!(ids.len(), SHIPPED.len() + 1);
        assert_eq!(ids.last(), Some(&("highest", Origin::Yours)));
        assert!(
            ids[..SHIPPED.len()]
                .iter()
                .all(|(_, origin)| *origin == Origin::Taji)
        );

        let asked = |id: &str| Asked::Named {
            id: id.to_owned(),
            params: BTreeMap::new(),
        };
        let opens = || Opens {
            chart: None,
            add: Box::new(|_, _| Err("no window".into())),
        };
        let runs = Runs::default();
        let answered = run(&runs, refusing(dir.path()), asked("highest"), opens())
            .expect("runs")
            .settled();
        let ran: Value = serde_json::from_slice(&answered.body).expect("a run");
        assert_eq!(ran["tables"].as_array().map(Vec::len), Some(1), "{ran}");
        let none = run(&runs, refusing(dir.path()), asked("lowest"), opens()).expect_err("none");
        assert_eq!(none.status, 404);
    }

    #[test]
    fn the_index_serves_what_a_param_fills() {
        let served = json!(index(None, &World::default()));
        let param = |id: &str, name: &str| {
            let entry = served.as_array().unwrap().iter().find(|e| e["id"] == id);
            entry.expect("a playbook")["params"][name].clone()
        };
        assert_eq!(param("gap-day", "symbol")["fills"], "symbol");
        assert_eq!(param("earnings-hold", "symbols")["fills"], "symbols");
        assert_eq!(param("event-reaction", "symbols")["fills"], "symbols");
        assert_eq!(param("is-this-real", "when")["fills"], "signal");
        let report = param("earnings-hold", "report");
        assert!(
            report.is_object() && report.get("fills").is_none(),
            "{report}"
        );
    }

    #[test]
    fn a_param_with_no_default_saves_and_its_run_asks_for_it() {
        let dir = tempfile::tempdir().unwrap();
        let real = SHIPPED.iter().find(|p| p.id == "is-this-real").unwrap();
        let mut written = json!(real.written());
        written["id"] = json!("my-real");
        let answered = saved(dir.path(), written.clone()).expect("saved");
        assert_eq!(posted(&answered, &written), written);
        let one = one(Some(dir.path()), "my-real", &World::default()).expect("read back");
        assert_eq!(posted(&one, &written), written);

        let asked = |params: Value| Asked::Named {
            id: "my-real".to_owned(),
            params: serde_json::from_value(params).unwrap(),
        };
        let opens = || Opens {
            chart: None,
            add: Box::new(|_, _| Err("no window".into())),
        };
        let runs = Runs::default();
        let refused =
            run(&runs, refusing(dir.path()), asked(json!({})), opens()).expect_err("asks for when");
        assert_eq!(
            (refused.status, refused.reason()),
            (400, "param when has no default: give it".to_owned())
        );
        let answered = run(
            &runs,
            refusing(dir.path()),
            asked(json!({"when": listed()})),
            opens(),
        )
        .expect("runs")
        .settled();
        let ran: Value = serde_json::from_slice(&answered.body).expect("a run");
        assert_eq!(ran["studies"].as_array().map(Vec::len), Some(1), "{ran}");
    }

    /// The `when` the window's ask box builds for Is this real? on a horizontal line drawn at 100.5 on a
    /// regular-session 5m AAPL chart, byte for byte as `ui/src/shell/prompt.render.test.tsx` asserts it posts.
    const DRAWN_LINE: &str = r#"{"trigger":{"symbol":"equity:AAPL","when":"crosses","price":100.5,"interval":"5m","session":"regular"},"symbols":["equity:AAPL"],"timeframe":"5m"}"#;

    #[test]
    fn the_windows_drawn_line_signal_is_events_and_runs_is_this_real() {
        let when: Value = serde_json::from_str(DRAWN_LINE).unwrap();
        serde_json::from_value::<crate::study::Events>(when.clone())
            .expect("the window's when is Events");
        // What it built before: a move's `value`, no session.
        let before = json!({"trigger": {"symbol": "equity:AAPL", "when": "crosses", "value": 100.5, "interval": "5m"},
                            "symbols": ["equity:AAPL"], "timeframe": "5m"});
        serde_json::from_value::<crate::study::Events>(before).expect_err("refused");
        let dir = tempfile::tempdir().unwrap();
        let bars = crate::study::run::tests::walk(500, None);
        let mut setup = refusing(dir.path());
        setup.now = bars.last().expect("bars").time + 86_400;
        setup.reads.bars =
            Box::new(move |_: &crate::data::SubscriptionKey, _, _| Ok(bars.clone().into()));
        let opens = Opens {
            chart: None,
            add: Box::new(|_, _| Err("no window".into())),
        };
        let asked = Asked::Named {
            id: "is-this-real".to_owned(),
            params: BTreeMap::from([("when".to_owned(), when)]),
        };
        let answered = run(&Runs::default(), setup, asked, opens)
            .expect("runs")
            .settled();
        let ran: Value = serde_json::from_slice(&answered.body).expect("a run");
        assert!(ran["reason"].is_null(), "{ran}");
        assert_eq!(ran["studies"][0]["state"], "done", "{ran}");
        assert!(ran["card"]["rows"][0]["events"].as_u64() > Some(0), "{ran}");
    }

    /// AAPL up `pct`% in a bar, as `is-this-real` takes it for `when` and a study for its `events`.
    fn jumps(pct: u32) -> Value {
        json!({"trigger": {"symbol": "equity:AAPL", "when": "moving_up_pct",
                           "value": pct, "bars": 1, "session": "regular"}})
    }

    /// The card of `is-this-real` run on [`jumps`] over `bars`, stored under `dir`.
    fn is_it_real(dir: &Path, bars: &[taji_types::OHLCV], pct: u32) -> Value {
        let mut setup = refusing(dir);
        setup.now = bars.last().expect("bars").time + 86_400;
        let bars = bars.to_vec();
        setup.reads.bars =
            Box::new(move |_: &crate::data::SubscriptionKey, _, _| Ok(bars.clone().into()));
        let opens = Opens {
            chart: None,
            add: Box::new(|_, _| Err("no window".into())),
        };
        let asked = Asked::Named {
            id: "is-this-real".to_owned(),
            params: BTreeMap::from([("when".to_owned(), jumps(pct))]),
        };
        let answered = run(&Runs::default(), setup, asked, opens)
            .expect("runs")
            .settled();
        let ran: Value = serde_json::from_slice(&answered.body).expect("a run");
        ran["card"].clone()
    }

    #[test]
    fn a_playbook_asked_again_on_its_symbols_is_its_next_variant_and_divides_the_bar() {
        let dir = tempfile::tempdir().unwrap();
        let bars = crate::study::run::tests::walk(500, Some(0.01));
        let cards = [3, 4, 5].map(|pct| is_it_real(dir.path(), &bars, pct));
        let read =
            (cards.each_ref()).map(|card| (card["variant"].clone(), card["variants"].clone()));
        assert_eq!(read, [1, 2, 3].map(|n| (json!(n), json!(n))));
        let bar = |card: &Value| card["rows"][0]["all"]["test"]["bar"].as_f64();
        let first = bar(&cards[0]).expect("over the floor");
        assert_eq!(bar(&cards[2]), Some(first / 3.0), "{}", cards[2]);
    }

    /// A question tried by `studies/run` is the same question asked of a
    /// playbook, and the other way round: neither starts its count again.
    #[test]
    fn a_playbook_and_a_study_asking_one_question_share_its_count() {
        let dir = tempfile::tempdir().unwrap();
        let bars = crate::study::run::tests::walk(500, Some(0.01));
        let studied = |pct| {
            let spec = json!({"events": jumps(pct), "horizons": [5, 20]});
            let spec = serde_json::from_value(spec).expect("a spec");
            let ran = crate::study::run::tests::run_on(spec, &bars, dir.path()).expect("runs");
            ran.card.variant
        };
        assert_eq!([studied(2), studied(3)], [1, 2]);
        assert_eq!(is_it_real(dir.path(), &bars, 3)["variant"], 3);
        assert_eq!(studied(4), 4);
    }

    /// The questions of the Desk's own playbooks, as the index lists them.
    fn questions(dir: &Path) -> Vec<String> {
        (index(Some(dir), &World::default()).0.into_iter())
            .filter(|p| p.origin == Origin::Yours)
            .map(|p| p.question)
            .collect()
    }

    #[test]
    fn a_second_write_keeps_the_first_version() {
        let dir = tempfile::tempdir().unwrap();
        let at = dir.path().join(crate::desks_dir::PLAYBOOKS).join("highest");
        saved(dir.path(), mine("highest", "Which is highest?")).expect("saved");
        let again = saved(dir.path(), mine("highest", "Which is highest now?")).expect("saved");
        assert_eq!(again.entry.question, "Which is highest now?");
        assert_eq!(questions(dir.path()), ["Which is highest now?"]);
        let held = crate::desks_dir::versions(&at, crate::desks_dir::PLAYBOOK_FILES);
        assert_eq!(
            (held.head, held.seated, held.versions.len()),
            (Some(2), Some(2), 2)
        );
        let first = saved_at(dir.path(), "highest", Some(1)).expect("version 1");
        assert_eq!(first.question, "Which is highest?");
        let row = crate::catalog::saved_playbook(dir.path(), "highest@1", &World::default())
            .expect("highest@1");
        let source = row.authored.expect("its text").source;
        assert!(
            source.contains("question: \"Which is highest?\"\n"),
            "{source}"
        );
        assert_eq!(row.id, "highest");
        for missing in ["highest@3", "highest@01", "highest@x", "nope@1"] {
            assert!(
                crate::catalog::saved_playbook(dir.path(), missing, &World::default()).is_none(),
                "{missing}"
            );
        }

        saved(dir.path(), mine("highest", "Which is highest now?")).expect("saved");
        assert_eq!(
            crate::desks_dir::kept(&at, crate::desks_dir::PLAYBOOK_FILES).len(),
            2,
            "the head's text stores nothing"
        );
    }

    #[test]
    fn a_seated_playbook_is_what_saved_reads() {
        let dir = tempfile::tempdir().unwrap();
        let at = dir.path().join(crate::desks_dir::PLAYBOOKS).join("highest");
        saved(dir.path(), mine("highest", "Which is highest?")).expect("saved");
        saved(dir.path(), mine("highest", "Which is highest now?")).expect("saved");

        let held = seat(dir.path(), "highest", 1).expect("seated");
        assert_eq!((held.head, held.seated), (Some(2), Some(1)));
        assert_eq!(questions(dir.path()), ["Which is highest?"]);
        let world = World::default();
        let one = one(Some(dir.path()), "highest", &world).expect("highest");
        assert_eq!(one.entry.question, "Which is highest?");

        saved(dir.path(), mine("highest", "Which is highest now?")).expect("saved");
        assert_eq!(
            crate::desks_dir::seated(&at),
            None,
            "a write seats the head"
        );
        assert_eq!(questions(dir.path()), ["Which is highest now?"]);

        seat(dir.path(), "highest", 1).expect("seated");
        let back = seat(dir.path(), "highest", 2).expect("the head seated");
        assert_eq!(back.seated, Some(2));
        assert_eq!(
            crate::desks_dir::seated(&at),
            None,
            "seating the head clears the pointer"
        );
        assert_eq!(
            seat(dir.path(), "highest", 2).expect("already").seated,
            Some(2)
        );
    }

    #[test]
    fn a_playbook_seat_refuses_what_it_cannot_read() {
        let dir = tempfile::tempdir().unwrap();
        let code = |r: Result<crate::wire::DeskVersions, Reply>| {
            let r = r.expect_err("refused");
            let body: Value = serde_json::from_slice(&r.body).unwrap();
            (
                r.status,
                body["error"].as_str().unwrap_or_default().to_owned(),
            )
        };
        assert_eq!(
            code(seat(dir.path(), "highest", 1)),
            (404, "not_found".into())
        );
        assert_eq!(code(seat(dir.path(), "..", 1)), (404, "not_found".into()));
        saved(dir.path(), mine("highest", "Which is highest?")).expect("saved");
        assert_eq!(
            code(seat(dir.path(), "highest", 2)),
            (404, "version".into())
        );
        let at = dir.path().join(crate::desks_dir::PLAYBOOKS).join("highest");
        crate::desks_dir::write_version(&at, "md", 0, "no front matter", "").unwrap();
        crate::desks_dir::write_version(&at, "md", 0, &written_text("highest"), "").unwrap();
        assert_eq!(
            code(seat(dir.path(), "highest", 2)),
            (400, "bad_ask".into())
        );
        assert_eq!(questions(dir.path()), ["Which is highest?"]);
    }

    /// `mine(id, …)`'s file text.
    fn written_text(id: &str) -> String {
        let written: Written = serde_json::from_value(mine(id, "Which is highest?")).unwrap();
        written.text()
    }

    #[test]
    fn the_note_never_enters_the_playbook_file() {
        let dir = tempfile::tempdir().unwrap();
        let at = dir.path().join(crate::desks_dir::PLAYBOOKS).join("highest");
        let mut noted = mine("highest", "Which is highest?");
        noted["note"] = json!("ranked by last");
        let answered = saved(dir.path(), noted.clone()).expect("saved");
        assert!(json!(answered).get("note").is_none());
        let text = std::fs::read_to_string(at.join("1.md")).unwrap();
        assert!(!text.contains("ranked by last"), "{text}");
        assert_eq!(text, written_text("highest"));
        assert_eq!(
            crate::desks_dir::kept(&at, crate::desks_dir::PLAYBOOK_FILES)[0].note,
            "ranked by last"
        );
        let written: Written = serde_json::from_value(noted.clone()).unwrap();
        assert_eq!(written.file(), Ok(text));
        assert_eq!(
            saved_at(dir.path(), "highest", None)
                .unwrap()
                .written()
                .note,
            ""
        );

        noted["note"] = json!("x".repeat(crate::written::MAX_NOTE + 1));
        noted["question"] = json!("Which is highest now?");
        let refused = saved(dir.path(), noted).expect_err("refused");
        assert_eq!(
            (refused.status, refused.reason()),
            (400, "note is past 1 KiB".into())
        );
        assert_eq!(
            crate::desks_dir::kept(&at, crate::desks_dir::PLAYBOOK_FILES).len(),
            1
        );
    }

    /// A write is refused for an id taken or outside the pattern, for prose that
    /// would not read back as posted, and for what a run refuses; none is kept.
    #[test]
    fn a_write_refused_for_its_id_its_prose_or_its_steps_keeps_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let kept = dir.path().join(crate::desks_dir::PLAYBOOKS);
        let id = |id: &str| mine(id, "Which?");
        let pattern = "an id is [a-z][a-z0-9-], 64 at most";
        let mut prose = id("highest");
        prose["when"] = json!(" Asked. ");
        prose["say"] = json!("Each last.\n## Keep\nNothing.");
        for (case, written, why) in [
            (
                "a shipped id",
                id("earnings-season"),
                "earnings-season is taken",
            ),
            ("the route word run", id("run"), "run is taken"),
            ("the route word runs", id("runs"), "runs is taken"),
            ("the route word write", id("write"), "write is taken"),
            ("a path", id("../x"), pattern),
            ("a capital", id("Highest"), pattern),
            ("65 letters", id(&"x".repeat(65)), pattern),
            (
                "prose that would not read back",
                prose,
                "say, when would not read back as posted: prose is trimmed, and a line opening ## is a heading",
            ),
        ] {
            let refused = saved(dir.path(), written).expect_err(case);
            assert_eq!(
                (refused.status, refused.reason()),
                (400, why.to_owned()),
                "{case}"
            );
        }
        let mut unrun = id("highest");
        unrun["steps"][0]["table"]["columns"] = json!(7);
        let refused = saved(dir.path(), unrun).expect_err("columns no table takes");
        assert!(
            refused.reason().starts_with("step 1: "),
            "{}",
            refused.reason()
        );
        assert!(!kept.exists());

        saved(dir.path(), id("highest")).expect("saved");
        assert!(kept.exists());
    }
}
