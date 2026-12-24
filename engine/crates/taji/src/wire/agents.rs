//! `agent`: this kernel as each platform's MCP server (`<taji> mcp`), the
//! agent platforms this machine has, and the verb that registers the one with
//! the others. `taji register` (`agent/src/register.ts`, run through
//! `taji-bun`) finds the platforms and writes their configs; the kernel holds
//! its last `list`, read again at boot, after each verb and on `detect`, so a
//! read never spawns. The three verbs are answered on the connection thread:
//! each runs a child for a second or two. MCP `commit` can post
//! `agent/detect`, `agent/connect` and `agent/disconnect`, but each is held
//! for human approval (202) unless sent by hand. What each agent ([`Asker`])
//! read of a Desk custom or a written plugin since its last order is marked
//! here ([`Agents::mark`]), in memory only, and taken by its next. Their
//! instrument comparisons are kept here too, the newest 16
//! ([`Agents::compare`]); they and what each staged draft names are written
//! to `agent-proposals.json` and read at boot.

use crate::wire::Code;
use std::collections::{HashMap, VecDeque};
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use taji_brokerage::queue::{self, Budget, Charge, Kind};
use taji_trading::ModelEvent;

use super::data::bad_ask;
use super::{Reply, Request, Served};
use crate::agent::Hand;
use crate::badge::Sourced;
use crate::study::compare::IdeaCompare;
use crate::wire::ws::Stamper;

/// `move_first`'s words: the copy Gatekeeper runs, or a mounted image, is gone
/// once the user drags Taji out, and an agent registered with it finds nothing.
pub(crate) const MOVE_FIRST: &str = "drag Taji to Applications, then open it from there";

const NO_REGISTER: &str = "this install has no taji-register program";

const NO_BRIDGE: &str = "this install has no taji-mcp program";

const PLATFORMS: &str = "platforms is a non-empty array of the ids agent.platforms names";

/// What a `taji register` child takes from this kernel's environment, when set:
/// `TAJI_WIRE`, which it writes into each entry.
const HANDED: [&str; 1] = ["TAJI_WIRE"];

type Register = Arc<dyn Fn() -> Result<Command, String> + Send + Sync>;

/// The `agent` token's `GET`s a [`WINDOW`] admits.
const READS: u32 = 600;

/// The `agent` token's other requests a [`WINDOW`] admits.
const WRITES: u32 = 120;

const WINDOW: Duration = Duration::from_secs(60);

/// The most marks held of one asker: the newest.
const MARKS: usize = 8;

/// The most marks held of all, as an asker names itself: the newest.
const ALL_MARKS: usize = 32 * MARKS;

/// The most comparisons kept: the newest.
const COMPARES: usize = 16;

/// Beside `agent.json`: [`Saved`].
const PROPOSALS: &str = "agent-proposals.json";

/// What survives a relaunch: the comparison counter, the comparisons kept, and per account what its draft names.
#[derive(Default, Deserialize)]
struct Saved {
    counted: u64,
    compares: VecDeque<IdeaCompare>,
    proposed: HashMap<String, (Vec<Sourced>, CompareId)>,
}

/// An agent platform `taji register list` finds on this machine.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Platform {
    /// add-mcp's word for it.
    pub id: String,
    /// The platform as add-mcp spells it for a person.
    pub name: String,
    /// The file its entry lives in (`~`-shortened).
    pub config: String,
    /// Whether the platform's config holds a `taji` entry.
    pub registered: bool,
    /// What its entry runs, `null` with none.
    pub command: Option<String>,
    /// Whether `command` runs `bridge`; the list itself does not say.
    #[serde(default)]
    pub current: bool,
}

/// This kernel as an MCP server and the platforms registered with it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct AgentRegistration {
    /// The first request on the `agent` token, the MCP bridge's, to this state dir (RFC3339 UTC), `null` before one.
    pub first_at: Option<String>,
    /// This kernel's absolute path, which each platform's entry runs with the one argument `mcp`.
    pub bridge: String,
    /// One row per platform `taji register list` finds, read at boot, after each verb and on `detect` and held between: a read never spawns. `null` where this kernel has no `taji-register` program.
    pub platforms: Option<Vec<Platform>>,
}

/// The bridge, its platforms and the chats open on the running agent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct AgentSetup {
    #[serde(flatten)]
    pub registration: AgentRegistration,
    /// Every chat open on the running agent that was asked or loaded, highest precedence first,
    /// then by session; `[]` while no agent runs.
    pub hands: Vec<Hand>,
}

/// A kept comparison's `cmp-<n>`, `None` for none.
type CompareId = Option<String>;

/// An agent draft's provenance: what [`Agents::proposed`] answers.
pub struct Proposed {
    pub origin: Vec<Sourced>,
    pub instruments: Option<IdeaCompare>,
}

/// Whose marks a request on the `agent` token leaves and takes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Asker {
    /// A panel chat's session, which its tag proves.
    Chat(String),
    /// An outside client's session, one a bridge connection: two windows of one
    /// client are two agents.
    Client(String),
    /// Every request that names neither.
    Unnamed,
}

impl Asker {
    #[must_use]
    pub fn of(request: &Request) -> Self {
        match (&request.by, &request.client) {
            (Some(chat), _) => Self::Chat(chat.session.clone()),
            (None, Some(client)) => Self::Client(client.session.clone()),
            (None, None) => Self::Unnamed,
        }
    }
}

/// What the routes act on: one per kernel.
pub struct Agents {
    /// Where `agent.json`, the first MCP request's mark, is.
    state: PathBuf,
    /// `None` where this kernel has no `taji-register` program.
    register: Option<Register>,
    /// This kernel's executable, registered as each platform's MCP command.
    exe: PathBuf,
    /// Whether this kernel may rewrite the person's agent configs unasked ([`rewrites`]).
    rewrites: bool,
    /// [`HANDED`] as this kernel was launched with them.
    env: Vec<(&'static str, OsString)>,
    /// `<taji home>/skills/taji`, what `connect` copies; why there is none
    /// where no home is known.
    skill: Result<PathBuf, String>,
    /// The last `list`, `None` before one answered.
    platforms: Mutex<Option<Vec<Platform>>>,
    /// `agent.json`'s `first_at`, read at boot and moved only by
    /// [`Agents::seen`] and [`Agents::forgot`]: a hand-edited mark is seen at
    /// relaunch.
    first_at: Mutex<Option<String>>,
    /// Held while a verb's children run, so two clicks never write one
    /// config at once.
    busy: Mutex<()>,
    /// The `agent` token's requests, charged on arrival ([`Agents::admit`]).
    reads: Arc<Budget>,
    writes: Arc<Budget>,
    /// What the budgets read as now.
    now: Arc<dyn Fn() -> tokio::time::Instant + Send + Sync>,
    /// Each Desk custom and written plugin version an asker read since the
    /// last order it placed, oldest first, distinct for each.
    marks: Mutex<VecDeque<(Asker, Served)>>,
    /// Per account, what the agent that staged the draft there, and each that edited it since, had read by then, and the comparison it names.
    proposed: Mutex<HashMap<String, (Vec<Sourced>, CompareId)>>,
    /// The comparisons counted, and the newest [`COMPARES`] of them, oldest first.
    compares: Mutex<(u64, VecDeque<IdeaCompare>)>,
}

impl Agents {
    /// The kernel's, over its state dir. The list is not read here: the
    /// caller runs [`Agents::detect`] off the boot path.
    #[must_use]
    pub fn boot(state: &Path) -> Self {
        let saved = std::fs::read(state.join(PROPOSALS))
            .ok()
            .and_then(|bytes| serde_json::from_slice::<Saved>(&bytes).ok())
            .unwrap_or_default();
        Self {
            state: state.to_path_buf(),
            register: register_factory(),
            exe: taji_bun::exe(),
            rewrites: rewrites(taji_bun::packaged(), |name| std::env::var_os(name)),
            env: handed(),
            skill: crate::home::taji_home().map(|home| home.join("skills").join("taji")),
            platforms: Mutex::new(None),
            first_at: Mutex::new(first_at(state)),
            busy: Mutex::new(()),
            reads: Budget::new("agent_reads", READS, WINDOW),
            writes: Budget::new("agent_writes", WRITES, WINDOW),
            now: Arc::new(tokio::time::Instant::now),
            marks: Mutex::new(VecDeque::new()),
            proposed: Mutex::new(saved.proposed),
            compares: Mutex::new((saved.counted, saved.compares)),
        }
    }

    /// [`Agents::boot`] whose budgets admit `reads` and `writes` a `window`.
    #[cfg(test)]
    #[must_use]
    pub fn budgeted(state: &Path, reads: u32, writes: u32, window: Duration) -> Self {
        Self {
            reads: Budget::new("agent_reads", reads, window),
            writes: Budget::new("agent_writes", writes, window),
            ..Self::boot(state)
        }
    }

    /// These budgets reading `now` as their clock.
    #[cfg(test)]
    #[must_use]
    pub fn clocked(self, now: impl Fn() -> tokio::time::Instant + Send + Sync + 'static) -> Self {
        Self {
            now: Arc::new(now),
            ..self
        }
    }

    /// One `agent` request of `method` against its budget, a `GET` the reads'
    /// by the `reads` it makes ([`super::sums::count`]) and any other the
    /// writes' by one: 429 `rate_limited` naming `budget` and
    /// `rest_after` (UTC seconds) once it is spent. Nothing waits.
    pub fn admit(&self, method: &str, reads: u32) -> Result<(), Reply> {
        let (budget, noun, cost) = if method == "GET" {
            (&self.reads, "reads", reads)
        } else {
            (&self.writes, "writes", 1)
        };
        // `Read` refuses when short; `Write` would charge into debt.
        let now = (self.now)();
        let charge = Charge {
            budget: budget.clone(),
            cost,
        };
        let held = match queue::admit_at(Kind::Read, vec![charge], now) {
            Ok(_) => return Ok(()),
            Err(held) => held,
        };
        let wait_ms = u64::try_from(held.until.saturating_duration_since(now).as_millis())
            .unwrap_or(u64::MAX);
        let secs = wait_ms.div_ceil(1000);
        let quota = budget.spend().quota.unwrap_or_default();
        Err(Reply::refusal_with(
            Code::RateLimited,
            format_args!(
                "{quota} of the agent's {noun} in the last minute; the next is admitted in {secs} s"
            ),
            json!({
                "budget": budget.name(),
                "rest_after": rest_after(chrono::DateTime::<chrono::Utc>::from(taji_types::clock::system_now()).timestamp_millis(), wait_ms),
            }),
        ))
    }

    /// `asker` read `mark`: its newest mark, a repeat moved up as it last
    /// served, its oldest past [`MARKS`] dropped, and the oldest of all past
    /// [`ALL_MARKS`].
    pub fn mark(&self, asker: &Asker, mark: Served) {
        let mut marks = self.marks.lock().unwrap_or_else(PoisonError::into_inner);
        marks.retain(|(by, held)| by != asker || !held.same(&mark));
        marks.push_back((asker.clone(), mark));
        let mut its = (0..marks.len()).filter(|&at| marks[at].0 == *asker);
        if let (Some(oldest), true) = (its.next(), its.count() >= MARKS) {
            marks.remove(oldest);
        }
        if marks.len() > ALL_MARKS {
            marks.pop_front();
        }
    }

    /// Every mark of `asker`, oldest first, none left.
    pub fn take(&self, asker: &Asker) -> Vec<Served> {
        let mut marks = self.marks.lock().unwrap_or_else(PoisonError::into_inner);
        let (its, others) = marks.drain(..).partition(|(by, _)| by == asker);
        *marks = others;
        its.into_iter().map(|(_, mark)| mark).collect()
    }

    /// Every mark of `asker`, oldest first, kept: what an agent's stage records.
    pub fn peek(&self, asker: &Asker) -> Vec<Served> {
        let marks = self.marks.lock().unwrap_or_else(PoisonError::into_inner);
        (marks.iter().filter(|(by, _)| by == asker))
            .map(|(_, mark)| mark.clone())
            .collect()
    }

    /// `read` as what the agent had read before its stage or edit on
    /// `account`, and `compare` as the comparison its draft names: `None`
    /// keeps the one recorded. A stage replaces the draft's origin; an
    /// edit adds what was read since, by name, to the one kept.
    pub fn propose(
        &self,
        account: &str,
        read: Vec<Sourced>,
        compare: Option<CompareId>,
        edit: bool,
    ) {
        let mut proposed = self.proposed.lock().unwrap_or_else(PoisonError::into_inner);
        let compare = compare.unwrap_or_else(|| proposed.get(account)?.1.clone());
        let mut origin = if edit {
            proposed
                .remove(account)
                .map_or_else(Vec::new, |(origin, _)| origin)
        } else {
            Vec::new()
        };
        for sourced in read {
            if origin.iter().all(|kept| kept.name != sourced.name) {
                origin.push(sourced);
            }
        }
        proposed.insert(account.to_owned(), (origin, compare));
        drop(proposed);
        self.save();
    }

    /// [`Saved`] written; a failure is logged, the memory kept.
    fn save(&self) {
        let proposed = self.proposed.lock().unwrap_or_else(PoisonError::into_inner);
        let compares = self.compares.lock().unwrap_or_else(PoisonError::into_inner);
        let path = self.state.join(PROPOSALS);
        let written = serde_json::to_vec(
            &json!({ "counted": compares.0, "compares": &compares.1, "proposed": &*proposed }),
        )
        .map_err(std::io::Error::from)
        .and_then(|bytes| taji_persist::write_atomic(&path, &bytes));
        if let Err(e) = written {
            log::warn!("agents: the proposals were not written to {path:?}: {e}");
        }
    }

    /// What the agent had read before its last stage or edit on `account`
    /// (`[]` for none), and the comparison its draft names while it is kept.
    pub fn proposed(&self, account: &str) -> Proposed {
        let (origin, compare) = {
            let proposed = self.proposed.lock().unwrap_or_else(PoisonError::into_inner);
            proposed.get(account).cloned().unwrap_or_default()
        };
        Proposed {
            origin,
            instruments: compare.and_then(|id| self.compared(&id)),
        }
    }

    /// `compared` kept as the next `cmp-<n>`, the oldest past [`COMPARES`] dropped.
    pub fn compare(&self, mut compared: IdeaCompare) -> IdeaCompare {
        let mut compares = self.compares.lock().unwrap_or_else(PoisonError::into_inner);
        compares.0 += 1;
        compared.id = format!("cmp-{}", compares.0);
        compares.1.push_back(compared.clone());
        if compares.1.len() > COMPARES {
            compares.1.pop_front();
        }
        drop(compares);
        self.save();
        compared
    }

    /// The kept comparison `id`, `None` once dropped.
    pub fn compared(&self, id: &str) -> Option<IdeaCompare> {
        let compares = self.compares.lock().unwrap_or_else(PoisonError::into_inner);
        compares.1.iter().find(|c| c.id == id).cloned()
    }

    /// `GET /read/agent` less `hands`, off the last list.
    #[must_use]
    pub fn registration(&self) -> AgentRegistration {
        let platforms = self
            .platforms
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let first_at = self
            .first_at
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        registration(first_at, &self.exe, platforms.as_deref())
    }

    /// The first request on the `agent` token, the MCP bridge's, this state
    /// dir ever heard: `agent.json`, created
    /// once (`create_new`, so racing kernels write it once) and framed as
    /// `agent`, its `first_at` being `at`. Once marked, a request touches no file.
    pub fn seen(&self, changes: &Stamper, at: jiff::Timestamp) {
        let mut first = self.first_at.lock().unwrap_or_else(PoisonError::into_inner);
        if first.is_some() {
            return;
        }
        let Ok(mut file) = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(self.state.join("agent.json"))
        else {
            return;
        };
        let at = at.strftime("%Y-%m-%dT%H:%M:%SZ").to_string();
        if std::io::Write::write_all(&mut file, json!({ "first_at": at }).to_string().as_bytes())
            .is_ok()
        {
            *first = Some(at);
            drop(first);
            changed(changes);
        }
    }

    /// A wiped device is a first run: the mark goes, and the agent must
    /// connect again.
    pub fn forgot(&self, changes: &Stamper) {
        let had =
            std::mem::take(&mut *self.first_at.lock().unwrap_or_else(PoisonError::into_inner))
                .is_some();
        if std::fs::remove_file(self.state.join("agent.json")).is_ok() || had {
            changed(changes);
        }
    }

    /// `POST /verb/agent/detect`, and the boot's own read: the list again.
    pub fn detect(&self, changes: &Stamper) -> Reply {
        let Some(register) = &self.register else {
            return Reply::refusal(Code::NoRegister, NO_REGISTER);
        };
        let _busy = self.busy.lock().unwrap_or_else(PoisonError::into_inner);
        match self.relist(register.as_ref()) {
            Ok(()) => {
                changed(changes);
                Reply::of(200, &self.registration())
            }
            Err(lines) => Reply::refusal(Code::Register, lines.join("\n")),
        }
    }

    /// The boot's, after [`Agents::detect`]: each row registered with any
    /// other command (an older install, a dev checkout, another copy) is
    /// registered with this kernel and its skill copied again; rows never
    /// registered are left. Nothing is written where [`rewrites`] says no, nor
    /// by a binary `connect` would refuse as `move_first`.
    pub fn repair(&self, changes: &Stamper) {
        if !self.rewrites || must_move(&self.exe) {
            return;
        }
        let (Some(register), Ok(skill)) = (&self.register, &self.skill) else {
            return;
        };
        let bridge = self.exe.to_string_lossy();
        let stale: Vec<(String, String)> = self
            .platforms
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .iter()
            .flatten()
            .filter(|row| row.registered && !runs(row, &bridge))
            .filter_map(|row| Some((row.id.clone(), row.command.clone()?)))
            .collect();
        if stale.is_empty() {
            return;
        }
        let ids: Vec<String> = stale.iter().map(|(id, _)| id.clone()).collect();
        let _busy = self.busy.lock().unwrap_or_else(PoisonError::into_inner);
        for said in [
            run(
                register.as_ref(),
                &self.env,
                &args("mcp", Some(&self.exe), &ids),
            ),
            run(
                register.as_ref(),
                &self.env,
                &args("skills", Some(skill), &ids),
            ),
        ] {
            if let Err(lines) = said {
                log::warn!("agents: repair: {}", lines.join("; "));
            }
        }
        for (id, command) in &stale {
            log::info!("agents: repaired {id} (was {command})");
        }
        if let Err(lines) = self.relist(register.as_ref()) {
            log::warn!("agent: the list after a repair: {}", lines.join("; "));
        }
        changed(changes);
    }

    /// `POST /verb/agent/connect {platforms?}`: this kernel registered, then
    /// the skill copied, with every platform found or those named.
    fn connect(&self, body: &[u8], changes: &Stamper) -> Reply {
        let named = match named(body) {
            Ok(named) => named,
            Err(refusal) => return refusal,
        };
        if must_move(&self.exe) {
            return Reply::refusal(Code::MoveFirst, MOVE_FIRST);
        }
        let Some(register) = &self.register else {
            return Reply::refusal(Code::NoRegister, NO_REGISTER);
        };
        if !has_program("taji-mcp", "agent/src/mcp/stdio.ts") {
            return Reply::refusal(Code::NoRegister, NO_BRIDGE);
        }
        let skill = match &self.skill {
            Ok(skill) => skill,
            Err(why) => return Reply::refusal(Code::Register, why),
        };
        let _busy = self.busy.lock().unwrap_or_else(PoisonError::into_inner);
        let said = vec![
            run(
                register.as_ref(),
                &self.env,
                &args("mcp", Some(&self.exe), &named),
            ),
            run(
                register.as_ref(),
                &self.env,
                &args("skills", Some(skill), &named),
            ),
        ];
        self.settled(register.as_ref(), said, changes)
    }

    /// `POST /verb/agent/disconnect {platforms?}`: the entry and the skill's
    /// copy removed from every platform found or those named.
    fn disconnect(&self, body: &[u8], changes: &Stamper) -> Reply {
        let named = match named(body) {
            Ok(named) => named,
            Err(refusal) => return refusal,
        };
        let Some(register) = &self.register else {
            return Reply::refusal(Code::NoRegister, NO_REGISTER);
        };
        let _busy = self.busy.lock().unwrap_or_else(PoisonError::into_inner);
        let said = vec![run(
            register.as_ref(),
            &self.env,
            &args("remove", None, &named),
        )];
        self.settled(register.as_ref(), said, changes)
    }

    /// After a verb's children: the list again (the last one kept when it
    /// fails), `changed agent`, and the node — or 502 with every line they
    /// printed when one of them failed, since a config may have moved anyway.
    fn settled(
        &self,
        register: &dyn Fn() -> Result<Command, String>,
        said: Vec<Result<Vec<String>, Vec<String>>>,
        changes: &Stamper,
    ) -> Reply {
        if let Err(lines) = self.relist(register) {
            log::warn!("agent: the list after a verb: {}", lines.join("; "));
        }
        changed(changes);
        let failed = said.iter().any(Result::is_err);
        let lines: Vec<String> = said
            .into_iter()
            .flat_map(|said| match said {
                Ok(lines) | Err(lines) => lines,
            })
            .collect();
        if failed {
            Reply::refusal(Code::Register, lines.join("\n"))
        } else {
            Reply::of(200, &self.registration())
        }
    }

    fn relist(&self, register: &dyn Fn() -> Result<Command, String>) -> Result<(), Vec<String>> {
        let rows = listed(register, &self.env)?;
        *self
            .platforms
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = Some(rows);
        Ok(())
    }
}

/// `GET /read/agent`: the kernel's `node` with `hands`, each of `hands` with
/// its `flow` the one whose hand-off holds its chat, and a held one as that
/// flow's `GET /read/flows` serves it, so the two reads agree; then highest
/// precedence first again, since a flow lifts a state. `flows` is read only
/// when a flow holds a chat, before the holders are named: a read that finds a
/// flow done ends its hand-off.
pub fn read(
    node: Reply,
    mut hands: Vec<Hand>,
    carry: &super::carry::Carry,
    flows: impl FnOnce() -> Value,
) -> Reply {
    let Ok(registration) = serde_json::from_slice::<AgentRegistration>(&node.body) else {
        return node;
    };
    let flows = hands
        .iter()
        .any(|hand| carry.flow_of(&hand.session).is_some())
        .then(flows)
        .unwrap_or_default();
    for hand in &mut hands {
        let Some(flow) = carry.flow_of(&hand.session) else {
            continue;
        };
        let served = serde_json::from_value::<Option<Hand>>(flows[flow.as_str()]["hand"].clone())
            .expect("a flow's hand is a Hand");
        match served {
            Some(served) => *hand = served,
            None => hand.flow = Some(flow),
        }
    }
    crate::agent::rank(&mut hands);
    Reply::of(
        node.status,
        &AgentSetup {
            registration,
            hands,
        },
    )
}

/// `POST /verb/agent/{detect,connect,disconnect}`; `None` is "not this route".
#[must_use]
pub fn intercept(request: &Request, at: &Agents, changes: &Stamper) -> Option<Reply> {
    if request.method != "POST" {
        return None;
    }
    Some(match request.path.strip_prefix("/verb/agent/")? {
        "detect" => match super::answers::ask::<super::answers::Nothing>(&request.body) {
            Ok(_) => at.detect(changes),
            Err(refused) => refused,
        },
        "connect" => at.connect(&request.body, changes),
        "disconnect" => at.disconnect(&request.body, changes),
        _ => return None,
    })
}

/// The skill copied again, from `<taji_home>/skills/taji`, to every platform
/// whose entry runs this kernel: what a boot that laid new resources or a
/// plugin's skill files calls, and a seat or unseat that moved those files,
/// so the agents Taji is connected to read the skill it now lays. One copy
/// runs at a time, since each replaces the copies whole. Nothing is copied
/// where [`rewrites`] says no; no `taji-register` program, or no platform
/// current, does nothing; a failure is a log line and the boot goes on.
pub fn skill_resync(taji_home: &Path) {
    static ONE: std::sync::Mutex<()> = std::sync::Mutex::new(());
    if !rewrites(taji_bun::packaged(), |name| std::env::var_os(name)) {
        return;
    }
    let _one = ONE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let Some(register) = register_factory() else {
        return;
    };
    match resync(register.as_ref(), &taji_bun::exe(), &handed(), taji_home) {
        Ok(lines) => lines.iter().for_each(|line| log::info!("agent: {line}")),
        Err(lines) => log::warn!(
            "agent: the skill was not copied again: {}",
            lines.join("; ")
        ),
    }
}

/// [`skill_resync`] with its factory and paths handed over: the list, then
/// `skills` for the rows whose entry runs `bridge`.
fn resync(
    register: &dyn Fn() -> Result<Command, String>,
    bridge: &Path,
    env: &[(&str, OsString)],
    taji_home: &Path,
) -> Result<Vec<String>, Vec<String>> {
    let bridge = bridge.to_string_lossy();
    let current: Vec<String> = listed(register, env)?
        .iter()
        .filter(|row| runs(row, &bridge))
        .map(|row| row.id.clone())
        .collect();
    if current.is_empty() {
        return Ok(Vec::new());
    }
    let skill = taji_home.join("skills").join("taji");
    run(register, env, &args("skills", Some(&skill), &current))
}

/// The registration from its parts: each row as the list answered it, plus `current`.
pub(super) fn registration(
    first_at: Option<String>,
    bridge: &Path,
    platforms: Option<&[Platform]>,
) -> AgentRegistration {
    let bridge = bridge.to_string_lossy().into_owned();
    let platforms = platforms.map(|rows| {
        rows.iter()
            .map(|row| Platform {
                current: runs(row, &bridge),
                ..row.clone()
            })
            .collect()
    });
    AgentRegistration {
        first_at,
        bridge,
        platforms,
    }
}

/// Whether a platform's entry runs `bridge`: `false` for one an older install
/// or another copy left, and for none at all.
fn runs(row: &Platform, bridge: &str) -> bool {
    row.command.as_deref() == Some(bridge)
}

/// The first whole UTC second at or after `wait_ms` past `now_ms`.
fn rest_after(now_ms: i64, wait_ms: u64) -> i64 {
    now_ms
        .saturating_add_unsigned(wait_ms)
        .saturating_add(999)
        .div_euclid(1000)
}

/// `first_at` off `<state dir>/agent.json`, which the first MCP request
/// writes ([`Agents::seen`]): `None` before one.
fn first_at(state: &Path) -> Option<String> {
    let mark = std::fs::read(state.join("agent.json")).ok()?;
    let mark = serde_json::from_slice::<Value>(&mark).ok()?;
    mark["first_at"].as_str().map(str::to_string)
}

/// Whether a kernel may rewrite the person's agent configs unasked, at boot or
/// when its skill moves: a packaged one on the person's own folders. A
/// checkout kernel (debug or release), or one on throwaway folders
/// ([`crate::home::throwaway`]), leaves them to a `connect` the person asks for.
fn rewrites(packaged: bool, var: impl Fn(&str) -> Option<OsString>) -> bool {
    packaged && !crate::home::throwaway_from(var)
}

/// Whether this binary runs where it cannot stay: the copy Gatekeeper
/// translocates a quarantined app to, or a mounted disk image. Either path is
/// gone once Taji is in Applications, and either is read-only; a writable
/// external drive under `/Volumes` is not.
pub(crate) fn must_move(exe: &Path) -> bool {
    moves(exe, on_read_only_disk)
}

fn moves(exe: &Path, read_only: impl Fn(&Path) -> bool) -> bool {
    let path = exe.to_string_lossy();
    (path.starts_with("/private/var/folders/") && path.contains("/AppTranslocation/"))
        || read_only(exe)
}

/// Whether the filesystem holding `path`, or its nearest existing ancestor, is mounted read-only: on macOS only,
/// where a mounted disk image is; elsewhere a read-only install (`/nix/store`) is where the binary lives.
#[cfg(target_os = "macos")]
fn on_read_only_disk(path: &Path) -> bool {
    use std::os::unix::ffi::OsStrExt;
    let Some(at) = path.ancestors().find(|at| at.exists()) else {
        return false;
    };
    let Ok(at) = std::ffi::CString::new(at.as_os_str().as_bytes()) else {
        return false;
    };
    let mut disk = std::mem::MaybeUninit::<libc::statvfs>::zeroed();
    // SAFETY: `at` is NUL-terminated and `disk` is a statvfs-sized buffer; it is read only when the call returns 0.
    unsafe {
        libc::statvfs(at.as_ptr(), disk.as_mut_ptr()) == 0
            && disk.assume_init().f_flag & libc::ST_RDONLY != 0
    }
}

#[cfg(not(target_os = "macos"))]
fn on_read_only_disk(_: &Path) -> bool {
    false
}

fn has_program(name: &str, source: &str) -> bool {
    taji_bun::script(name, source).is_file()
}

fn register_factory() -> Option<Register> {
    has_program("taji-register", "agent/src/register.ts").then(|| {
        Arc::new(|| taji_bun::program("taji-register", "agent/src/register.ts")) as Register
    })
}

/// [`HANDED`] as this kernel was launched with them, the ones set.
fn handed() -> Vec<(&'static str, OsString)> {
    HANDED
        .into_iter()
        .filter_map(|name| {
            std::env::var_os(name)
                .filter(|value| !value.is_empty())
                .map(|value| (name, value))
        })
        .collect()
}

/// `<mode> [<path>] [--agent <id>]…`, as `taji register` takes them.
fn args(mode: &str, path: Option<&Path>, named: &[String]) -> Vec<OsString> {
    std::iter::once(OsString::from(mode))
        .chain(path.map(|path| path.as_os_str().to_os_string()))
        .chain(
            named
                .iter()
                .flat_map(|id| [OsString::from("--agent"), OsString::from(id)]),
        )
        .collect()
}

/// `taji register <args>`: its lines when it exits 0, else every line it
/// printed, stdout then stderr. [`HANDED`] reaches it from `env` alone.
fn run(
    register: &dyn Fn() -> Result<Command, String>,
    env: &[(&str, OsString)],
    args: &[OsString],
) -> Result<Vec<String>, Vec<String>> {
    let mut command = register().map_err(|why| vec![format!("taji register: {why}")])?;
    command.args(args).stdin(Stdio::null());
    for name in HANDED {
        command.env_remove(name);
    }
    command.envs(env.iter().map(|(name, value)| (name, value)));
    let out = crate::home::no_window(&mut command)
        .output()
        .map_err(|e| vec![format!("taji register: {e}")])?;
    let lines = |bytes: &[u8]| -> Vec<String> {
        String::from_utf8_lossy(bytes)
            .lines()
            .map(str::trim_end)
            .filter(|line| !line.is_empty())
            .map(str::to_string)
            .collect()
    };
    if out.status.success() {
        return Ok(lines(&out.stdout));
    }
    let mut said = lines(&out.stdout);
    said.extend(lines(&out.stderr));
    if said.is_empty() {
        said.push(format!("taji register exited {}", out.status));
    }
    Err(said)
}

/// `taji register list`'s one JSON line: a [`Platform`] per platform found.
fn listed(
    register: &dyn Fn() -> Result<Command, String>,
    env: &[(&str, OsString)],
) -> Result<Vec<Platform>, Vec<String>> {
    let lines = run(register, env, &args("list", None, &[]))?;
    let rows = lines
        .last()
        .and_then(|line| serde_json::from_str::<Vec<Platform>>(line).ok());
    match rows {
        Some(rows) => Ok(rows),
        None if lines.is_empty() => Err(vec!["taji register list printed nothing".to_string()]),
        None => Err(lines),
    }
}

/// The platforms a `connect` or `disconnect` acts on.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PlatformPick {
    /// Ids `agent.platforms` names, at least one; absent, every platform found.
    #[serde(default)]
    pub platforms: Option<Vec<String>>,
}

/// The ids `body` names, none for every platform found.
fn named(body: &[u8]) -> Result<Vec<String>, Reply> {
    let PlatformPick { platforms } = super::answers::ask(body)?;
    match platforms {
        None => Ok(Vec::new()),
        Some(ids) if !ids.is_empty() && ids.iter().all(|id| is_id(id)) => Ok(ids),
        Some(_) => Err(bad_ask(PLATFORMS)),
    }
}

/// An add-mcp agent id: lowercase letters, digits and dashes.
fn is_id(id: &str) -> bool {
    (1..=64).contains(&id.len())
        && id
            .bytes()
            .all(|b| matches!(b, b'a'..=b'z' | b'0'..=b'9' | b'-'))
}

fn changed(changes: &Stamper) {
    let _ = changes.send(ModelEvent::Changed {
        path: "agent".into(),
    });
}

#[cfg(test)]
mod tests;
