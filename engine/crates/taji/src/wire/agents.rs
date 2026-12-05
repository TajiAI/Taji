//! `agent`: the MCP bridge beside this binary, the agent platforms this
//! machine has, and the verb that registers the one with the others.
//! `taji-register` (`agent/src/register.ts`, compiled beside this binary)
//! finds the platforms and writes their configs; the kernel holds its last
//! `list`, read again at boot, after each verb and on `detect`, so a read never
//! spawns. The three verbs are answered on the connection thread: each runs
//! a child for a second or two. MCP `commit` can post `agent/detect`,
//! `agent/connect` and `agent/disconnect`, but each is held for human approval
//! (202) unless sent by hand.

use crate::wire::Code;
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
use super::{Reply, Request};
use crate::agent::Hand;
use crate::wire::ws::Stamper;

/// `move_first`'s words: the copy Gatekeeper runs, or a mounted image, is gone
/// once the user drags Taji out, and an agent registered with it finds nothing.
pub(crate) const MOVE_FIRST: &str = "drag Taji to Applications, then open it from there";

const NO_REGISTER: &str = "this install has no taji-register beside taji";

const PLATFORMS: &str = "platforms is a non-empty array of the ids agent.platforms names";

/// What a `taji-register` child takes from this kernel's environment, when set:
/// `TAJI_WIRE`, which it writes into each entry.
const HANDED: [&str; 1] = ["TAJI_WIRE"];

/// The `agent` token's `GET`s a [`WINDOW`] admits.
const READS: u32 = 600;

/// The `agent` token's other requests a [`WINDOW`] admits.
const WRITES: u32 = 120;

const WINDOW: Duration = Duration::from_secs(60);

/// An agent platform `taji-register list` finds on this machine.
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

/// The MCP bridge beside this binary and the platforms registered with it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct AgentRegistration {
    /// The first request on the `agent` token, the MCP bridge's, to this state dir (RFC3339 UTC), `null` before one.
    pub first_at: Option<String>,
    /// The absolute path of the `taji-mcp` beside this binary (`taji-mcp.exe` on Windows), `TAJI_BRIDGE` overriding.
    pub bridge: String,
    /// One row per platform `taji-register list` finds, read at boot, after each verb and on `detect`
    /// and held between: a read never spawns. `null` where there is no `taji-register` beside this
    /// binary (`TAJI_REGISTER` overriding).
    pub platforms: Option<Vec<Platform>>,
}

/// The bridge, its platforms and the chats open on the running agent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct AgentSetup {
    #[serde(flatten)]
    pub registration: AgentRegistration,
    /// Every chat open on the running adapter that was asked or loaded, highest precedence first,
    /// then by session; `[]` while no agent runs.
    pub hands: Vec<Hand>,
}

/// What the routes act on: one per kernel.
pub struct Agents {
    /// Where `agent.json`, the first MCP request's mark, is.
    state: PathBuf,
    /// The `taji-mcp` an agent is registered with.
    bridge: PathBuf,
    /// `None` where there is no `taji-register` to ask.
    register: Option<PathBuf>,
    /// This binary.
    exe: PathBuf,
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
}

impl Agents {
    /// The kernel's, over its state dir. The list is not read here: the
    /// caller runs [`Agents::detect`] off the boot path.
    #[must_use]
    pub fn boot(state: &Path) -> Self {
        let exe = std::env::current_exe().unwrap_or_default();
        Self {
            state: state.to_path_buf(),
            bridge: bridge_path(&exe),
            register: register_path(&exe),
            env: handed(),
            skill: crate::home::taji_home().map(|home| home.join("skills").join("taji")),
            exe,
            platforms: Mutex::new(None),
            first_at: Mutex::new(first_at(state)),
            busy: Mutex::new(()),
            reads: Budget::new("agent_reads", READS, WINDOW),
            writes: Budget::new("agent_writes", WRITES, WINDOW),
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

    /// One `agent` request of `method` against its budget, a `GET` the reads'
    /// and any other the writes': 429 `rate_limited` naming `budget` and
    /// `rest_after` (UTC seconds) once it is spent. Nothing waits.
    pub fn admit(&self, method: &str) -> Result<(), Reply> {
        let (budget, noun) = if method == "GET" {
            (&self.reads, "reads")
        } else {
            (&self.writes, "writes")
        };
        // `Read` refuses when short; `Write` would charge into debt.
        let held = match queue::admit(Kind::Read, vec![Charge::one(budget)]) {
            Ok(_) => return Ok(()),
            Err(held) => held,
        };
        let wait_ms = held.retry_after_ms();
        let secs = wait_ms.div_ceil(1000);
        let quota = budget.spend().quota.unwrap_or_default();
        Err(Reply::refusal_with(
            Code::RateLimited,
            format_args!(
                "{quota} of the agent's {noun} in the last minute; the next is admitted in {secs} s"
            ),
            json!({
                "budget": budget.name(),
                "rest_after": rest_after(chrono::Utc::now().timestamp_millis(), wait_ms),
            }),
        ))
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
        registration(first_at, &self.bridge, platforms.as_deref())
    }

    /// The first request on the `agent` token, the MCP bridge's, this state
    /// dir ever heard: `agent.json`, created
    /// once (`create_new`, so racing kernels write it once) and framed as
    /// `agent`, whose `first_at` it is. Once marked, a request touches no file.
    pub fn seen(&self, changes: &Stamper) {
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
        let at = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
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
        match self.relist(register) {
            Ok(()) => {
                changed(changes);
                Reply::of(200, &self.registration())
            }
            Err(lines) => Reply::refusal(Code::Register, lines.join("\n")),
        }
    }

    /// The boot's, after [`Agents::detect`]: each row registered with any
    /// other command (an older install, a dev checkout, another copy) is
    /// registered with this bridge and its skill copied again; rows never
    /// registered are left. A bridge `connect` would refuse as `move_first`,
    /// or one absent from disk (a dev kernel beside no `taji-mcp`), repairs
    /// nothing.
    pub fn repair(&self, changes: &Stamper) {
        let (Some(register), Ok(skill)) = (&self.register, &self.skill) else {
            return;
        };
        if must_move(&self.exe) || !self.bridge.exists() {
            return;
        }
        let bridge = self.bridge.to_string_lossy();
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
            run(register, &self.env, &args("mcp", Some(&self.bridge), &ids)),
            run(register, &self.env, &args("skills", Some(skill), &ids)),
        ] {
            if let Err(lines) = said {
                log::warn!("agents: repair: {}", lines.join("; "));
            }
        }
        for (id, command) in &stale {
            log::info!("agents: repaired {id} (was {command})");
        }
        if let Err(lines) = self.relist(register) {
            log::warn!("agent: the list after a repair: {}", lines.join("; "));
        }
        changed(changes);
    }

    /// `POST /verb/agent/connect {platforms?}`: the bridge registered, then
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
        let skill = match &self.skill {
            Ok(skill) => skill,
            Err(why) => return Reply::refusal(Code::Register, why),
        };
        let _busy = self.busy.lock().unwrap_or_else(PoisonError::into_inner);
        let said = vec![
            run(
                register,
                &self.env,
                &args("mcp", Some(&self.bridge), &named),
            ),
            run(register, &self.env, &args("skills", Some(skill), &named)),
        ];
        self.settled(register, said, changes)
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
        let said = vec![run(register, &self.env, &args("remove", None, &named))];
        self.settled(register, said, changes)
    }

    /// After a verb's children: the list again (the last one kept when it
    /// fails), `changed agent`, and the node — or 502 with every line they
    /// printed when one of them failed, since a config may have moved anyway.
    fn settled(
        &self,
        register: &Path,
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

    fn relist(&self, register: &Path) -> Result<(), Vec<String>> {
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
/// whose entry runs this bridge: what a boot that laid new resources calls, so
/// the agents Taji is connected to read the skill it now ships. No
/// `taji-register`, or no platform current, does nothing; a failure is a log
/// line and the boot goes on.
pub fn skill_resync(taji_home: &Path) {
    let exe = std::env::current_exe().unwrap_or_default();
    let Some(register) = register_path(&exe) else {
        return;
    };
    match resync(&register, &bridge_path(&exe), &handed(), taji_home) {
        Ok(lines) => lines.iter().for_each(|line| log::info!("agent: {line}")),
        Err(lines) => log::warn!(
            "agent: the skill was not copied again: {}",
            lines.join("; ")
        ),
    }
}

/// [`skill_resync`] with its paths handed over: the list, then `skills` for
/// the rows whose entry runs `bridge`.
fn resync(
    register: &Path,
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

/// `taji-mcp` beside this binary, `TAJI_BRIDGE` overriding: a dev launch has
/// none beside `target/debug/taji`.
fn bridge_path(exe: &Path) -> PathBuf {
    std::env::var_os("TAJI_BRIDGE")
        .filter(|path| !path.is_empty())
        .map_or_else(|| beside(exe, "taji-mcp"), PathBuf::from)
}

/// `taji-register` beside this binary when it is there, `TAJI_REGISTER`
/// overriding: how a test hands over a script.
fn register_path(exe: &Path) -> Option<PathBuf> {
    match std::env::var_os("TAJI_REGISTER").filter(|path| !path.is_empty()) {
        Some(path) => Some(PathBuf::from(path)),
        None => Some(beside(exe, "taji-register")).filter(|path| path.is_file()),
    }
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

/// `name` beside `exe`, with the OS's executable suffix.
pub(crate) fn beside(exe: &Path, name: &str) -> PathBuf {
    exe.with_file_name(format!("{name}{}", std::env::consts::EXE_SUFFIX))
}

/// `<mode> [<path>] [--agent <id>]…`, as `taji-register` takes them.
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

/// `taji-register <args>`: its lines when it exits 0, else every line it
/// printed, stdout then stderr. [`HANDED`] reaches it from `env` alone.
fn run(
    register: &Path,
    env: &[(&str, OsString)],
    args: &[OsString],
) -> Result<Vec<String>, Vec<String>> {
    let mut command = Command::new(register);
    command.args(args).stdin(Stdio::null());
    for name in HANDED {
        command.env_remove(name);
    }
    command.envs(env.iter().map(|(name, value)| (name, value)));
    let out = crate::home::no_window(&mut command)
        .output()
        .map_err(|e| vec![format!("{}: {e}", register.display())])?;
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
        said.push(format!("taji-register exited {}", out.status));
    }
    Err(said)
}

/// `taji-register list`'s one JSON line: a [`Platform`] per platform found.
fn listed(register: &Path, env: &[(&str, OsString)]) -> Result<Vec<Platform>, Vec<String>> {
    let lines = run(register, env, &args("list", None, &[]))?;
    let rows = lines
        .last()
        .and_then(|line| serde_json::from_str::<Vec<Platform>>(line).ok());
    match rows {
        Some(rows) => Ok(rows),
        None if lines.is_empty() => Err(vec!["taji-register list printed nothing".to_string()]),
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
