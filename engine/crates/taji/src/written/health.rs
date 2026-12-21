//! A plugin's health (Fault3), `GET /read/plugins/<id>/health`, for every
//! plugin Taji runs: its state, read off its record (a written or installed
//! plugin's), the boot's hold, its seat and its process's [`Phase`]; one
//! `processes` row per program it runs, each holding the newest [`FAULTS`]
//! faults and [`TAIL`] log lines told ([`Told`]) since boot, in memory:
//! `main`, its own process's, of every version seated; `window`, the faults
//! Taji's window reports of a written pane ([`Installed::pane_fault`]);
//! `sidecar:<name>`,
//! each `[[sidecars]]` row's ([`Told::Program`]); `child:<k>`,
//! [`CHILDREN`] of the children its process asked for, each running and the
//! newest ended ([`Kept::program`]); and `strategy:<desk>/<name>`, each of
//! its armed children's since its first start ([`Installed::armed_health`]).
//! A sidecar's, a child's or an armed child's log tail is served to `local`
//! and `sheet` alone (decision 14):
//! what a program beside the plugin prints, a sign-in URL among it, reaches
//! no agent or page; so is `main`'s, but for a plugin the agent wrote. And
//! its products' row counts. A throw keeps the read it was of, and the
//! reads served are kept by product and words: a pane over a read is
//! `fault` until one is served past its throw ([`Seated::thrown`]). Each
//! fault, each start of its process and each read served past a throw frames
//! `changed plugins/<id>/health`; a log line or any other row served does
//! not, so a chatty plugin frames nothing by talking.

use std::collections::{BTreeMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, Weak};

use serde::Serialize;
use taji_brokerage::ProviderId;
use taji_host::process::clip;
use taji_host::registry::Fail;
use taji_host::sidecar::Sidecars;
use taji_host::{Phase, Process, ReadAsk, Told};
use taji_plugin::Scope;

use crate::install::{Installed, lock};
use crate::plugin::Registry;
use crate::wire::{Code, Reply};

/// The faults kept per program, newest last.
const FAULTS: usize = 32;
/// The log lines kept per program, newest last.
const TAIL: usize = 50;
/// The children kept per plugin: each running, then the newest ended.
const CHILDREN: usize = 16;

/// `GET /read/plugins/<id>/health`.
#[derive(Debug, Serialize, schemars::JsonSchema)]
pub struct PluginHealth {
    pub state: HealthState,
    /// One row per program the plugin runs: `main`, its own process, which a compiled-in plugin has none of; `window`, its pane in Taji's window, for a plugin your agent wrote whose seated version declares one; `sidecar:<name>`, each of its `[[sidecars]]` rows; `child:<k>`, 16 of the children its process asked for since Taji started: each still running, then the newest that ended; `strategy:<desk>/<name>`, each strategy of its that Taji started as an armed child, from its first start: an `exit` fault as it restarts, a `start` fault where it could not start (its program changed, or its sandbox), and an `off` fault, its sentence saying what starts it again, at its fifth exit in 10 minutes.
    pub processes: Vec<HealthProcess>,
    /// Each of its products, by its `<id>.<name>`: the products of the version seated, and any other a version served rows of since Taji started; a plugin with no process of its own counts none.
    pub rows: BTreeMap<String, HealthRows>,
}

/// What the plugin is doing now.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, schemars::JsonSchema)]
#[serde(rename_all = "lowercase")]
#[schemars(rename = "PluginHealthState")]
pub enum HealthState {
    /// Disabled, or not seated.
    Off,
    /// Seated, its process not yet past its hello: it starts at its next read.
    Starting,
    /// Its process is past its hello, or, a plugin with no process of its own, seated, whatever its sidecars' rows hold.
    Live,
    /// Its `[sign_in]` key is not yet typed.
    Waiting,
    /// It should serve and does not: its process is off or exited, its start failed, or its version no longer loads. `faults` says why.
    Fault,
}

/// One program of the plugin.
#[derive(Debug, Serialize, schemars::JsonSchema)]
#[schemars(rename = "PluginProcess")]
pub struct HealthProcess {
    /// `main`, the plugin's own process; `window`, its written pane in Taji's window; `sidecar:<name>`, a `[[sidecars]]` row's; `child:<k>`, a child its process asked for; `strategy:<desk>/<name>`, an armed child of its strategy.
    pub name: String,
    /// The newest 32, oldest first.
    pub faults: Vec<HealthFault>,
    /// The newest 50 lines of its log, its stderr's and Taji's about it, oldest first, each cut at 1,024 bytes; `null` but to the `local` and `sheet` tokens, save a written plugin's `main`, served to every token; `window`'s is always empty (a process plugin's sidecar's, or a child's, holds its stdout's too; a compiled-in plugin's sidecar's stdout goes to its plugin).
    pub log_tail: Option<Vec<String>>,
}

/// One fault.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, schemars::JsonSchema)]
#[schemars(rename = "PluginFault")]
pub struct HealthFault {
    /// When Taji saw it, Unix seconds.
    pub at_utc: i64,
    /// The file a throw names, or the product a refused row is of, 200 characters at most; `null` for a fault of the process.
    #[serde(rename = "where")]
    pub place: Option<String>,
    pub kind: FaultKind,
    /// What happened, in words; where the plugin's own, 200 characters at most.
    pub message: String,
    /// The throw's line, from 1; `null` for any other fault.
    pub line: Option<u32>,
    /// The throw's column, from 1; `null` for any other fault.
    pub column: Option<u32>,
    /// The written version whose process it was; `null` for a plugin no written record holds.
    pub version: Option<u32>,
    /// The read a throw was of; `null` for any other fault, or a throw of no read.
    pub read: Option<HealthRead>,
}

/// A read, as `get/<product>` asks it.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, schemars::JsonSchema)]
#[schemars(rename = "PluginRead")]
pub struct HealthRead {
    /// `<id>.<name>`.
    pub product: String,
    /// Its words, `symbols` the item asked as `<class>:<key>`, absent for none.
    pub words: BTreeMap<String, String>,
}

impl From<ReadAsk> for HealthRead {
    fn from(ask: ReadAsk) -> Self {
        let mut words = ask.words;
        if let Some(asked) = ask.asked {
            words.insert("symbols".into(), format!("{}:{asked}", ask.class));
        }
        Self {
            product: ask.product,
            words,
        }
    }
}

impl HealthRead {
    /// Whether a pane reading `product` with `words` asks this read: the
    /// same product and words, its item one of the pane's `symbols`.
    #[must_use]
    pub fn names(&self, product: &str, words: &BTreeMap<String, String>) -> bool {
        let others = |words: &BTreeMap<String, String>| {
            let mut words = words.clone();
            let symbols = words.remove("symbols");
            (words, symbols)
        };
        let ((mine, item), (theirs, symbols)) = (others(&self.words), others(words));
        let subject = |text: &str| text.trim().parse::<taji_brokerage::Subject>().ok();
        self.product == product
            && mine == theirs
            && match (item.as_deref().and_then(subject), symbols) {
                (None, symbols) => item.is_none() && symbols.is_none_or(|s| s.trim().is_empty()),
                (Some(item), Some(symbols)) => symbols
                    .split(',')
                    .any(|s| subject(s).as_ref() == Some(&item)),
                (Some(_), None) => false,
            }
    }
}

impl HealthFault {
    /// A fault of `kind` seen now, of version `version`'s process, at no place.
    fn now(kind: FaultKind, message: String, version: Option<u32>) -> Self {
        Self {
            at_utc: taji_types::clock::now().as_second(),
            place: None,
            kind,
            message,
            line: None,
            column: None,
            version,
            read: None,
        }
    }
}

/// What a fault is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, schemars::JsonSchema)]
#[serde(rename_all = "lowercase")]
#[schemars(rename = "PluginFaultKind")]
pub enum FaultKind {
    /// A read threw in the plugin's own files, or its written pane threw in Taji's window.
    Throw,
    /// It exited unasked: `main` restarts at its next call after its backoff, a sidecar once its backoff has passed (a compiled-in plugin's at its plugin's next start of it); off at its fifth exit in 10 minutes.
    Exit,
    /// Its process tree passed its ceiling on memory or CPU, or a child its plugin's children's together, and was killed.
    Ceiling,
    /// It did not start.
    Start,
    /// Its process did not start: its environment was not laid, its registry not reached.
    Network,
    /// Rows it answered or pushed were refused off its product's columns.
    Rows,
    /// The version seated no longer loads.
    Stale,
    /// A sidecar or an armed child off after its fifth exit in 10 minutes, the sentence saying what starts it again.
    Off,
}

/// A written plugin's version seated, as a pane over its product reads it
/// ([`crate::recipe::written_pane`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Seated {
    /// `<id>@N`.
    pub name: String,
    /// Its health's `state`.
    pub state: HealthState,
    /// While `state` is `fault`, its process's newest fault, whatever it names.
    pub fault: Option<HealthFault>,
    /// The throws of this version since its seat, oldest first, each of a
    /// read no read of the same product and words was served after.
    pub thrown: Vec<HealthFault>,
}

/// One product's rows.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, schemars::JsonSchema)]
#[schemars(rename = "PluginRows")]
pub struct HealthRows {
    /// When it last answered or pushed rows its columns held, Unix seconds; `null` for never.
    pub last_utc: Option<i64>,
    /// The rows it answered or pushed that its columns held.
    pub count: u64,
    /// The rows of each answer or push refused off its columns.
    pub rejected: u64,
}

/// What one program told.
#[derive(Default)]
struct Program {
    faults: VecDeque<HealthFault>,
    /// Every fault told, those let go among them.
    told: u64,
    tail: VecDeque<String>,
    /// A child's end told ([`Told::Ended`]).
    ended: bool,
}

/// What one plugin's programs told: its process's, `main`, and each
/// beside it by its row's name.
#[derive(Default)]
struct Kept {
    main: Program,
    /// Its written pane's faults.
    window: Program,
    beside: BTreeMap<String, Program>,
    rows: BTreeMap<String, HealthRows>,
    /// The newest child whose row was let go.
    gone: Option<u64>,
    /// `main`'s `told` at the plugin's last seat: a fault past it came after.
    seat: u64,
    /// Each read served, by its product and words, with `main`'s `told`
    /// then: a throw of it at or below that number was served past.
    served: BTreeMap<HealthRead, u64>,
}

impl Program {
    /// Each fault kept, oldest first, with its number: `told` once it was told.
    fn numbered(&self) -> impl Iterator<Item = (u64, &HealthFault)> {
        let first = self.told + 1 - self.faults.len() as u64;
        (first..).zip(&self.faults)
    }
}

impl Kept {
    /// `main`'s throws of `version` past its seat whose read no read served past.
    fn thrown(&self, version: u32) -> Vec<HealthFault> {
        (self.main.numbered())
            .filter(|(k, f)| {
                *k > self.seat && f.kind == FaultKind::Throw && f.version == Some(version)
            })
            .filter(|(k, f)| {
                (f.read.as_ref()).is_none_or(|read| self.served.get(read).is_none_or(|s| s < k))
            })
            .map(|(_, f)| f.clone())
            .collect()
    }

    /// `read` served now; whether that serves past a throw of it.
    fn serve(&mut self, read: HealthRead) -> bool {
        let told = self.main.told;
        let past = self.served.insert(read.clone(), told).unwrap_or(0);
        (self.main.numbered()).any(|(k, f)| k > past && f.read.as_ref() == Some(&read))
    }

    /// The program `name` names, `main` for `None`. A child past
    /// [`CHILDREN`] kept takes the place of the oldest that ended, else of
    /// the oldest; `None` for a child whose row was let go, or one older,
    /// which would push out a newer one. At most 8 children run at once, so
    /// a child still running keeps its row.
    fn program(&mut self, name: Option<&str>) -> Option<&mut Program> {
        let Some(name) = name else {
            return Some(&mut self.main);
        };
        if let Some(k) = child(name).filter(|_| !self.beside.contains_key(name)) {
            if self.gone.is_some_and(|gone| k <= gone) {
                return None;
            }
            let mut kids: Vec<_> = (self.beside.iter())
                .filter_map(|(n, program)| Some((!program.ended, child(n)?, n.clone())))
                .collect();
            kids.sort();
            for (_, k, gone) in kids.iter().take((kids.len() + 1).saturating_sub(CHILDREN)) {
                self.gone = self.gone.max(Some(*k));
                self.beside.remove(gone);
            }
        }
        Some(self.beside.entry(name.to_string()).or_default())
    }
}

impl Program {
    /// `fault` kept as the newest, past [`FAULTS`] in place of the oldest.
    fn keep(&mut self, fault: HealthFault) {
        self.faults.push_back(fault);
        self.told += 1;
        if self.faults.len() > FAULTS {
            self.faults.pop_front();
        }
    }
}

/// `child:<k>`'s `<k>`.
fn child(name: &str) -> Option<u64> {
    name.strip_prefix("child:")?.parse().ok()
}

/// Every plugin's [`Kept`], by id.
#[derive(Default)]
pub(crate) struct Healths(Mutex<BTreeMap<String, Kept>>);

impl Healths {
    /// `process`, of written version `version` of plugin `id` (`None` for
    /// any other plugin), told into `id`'s health, its sidecars' and
    /// children's too, each fault and start framed on `registry`; a written
    /// version's answers kept under `state` ([`super::served`]).
    pub(crate) fn watch(
        self: &Arc<Self>,
        id: &str,
        version: Option<u32>,
        process: &Process,
        (registry, state): (&Arc<Registry>, &Path),
    ) {
        let kept = version.map(|_| state.to_path_buf());
        process.on_health(self.hearer(id, version, registry, kept));
    }

    /// A compiled-in plugin `id`'s `sidecars` told into its health.
    pub(crate) fn hear(self: &Arc<Self>, id: &str, sidecars: &Sidecars, registry: &Arc<Registry>) {
        sidecars.on_health(self.hearer(id, None, registry, None));
    }

    fn hearer(
        self: &Arc<Self>,
        id: &str,
        version: Option<u32>,
        registry: &Arc<Registry>,
        kept: Option<PathBuf>,
    ) -> impl Fn(Told) + Send + Sync + 'static {
        let (healths, registry, id) = (
            Arc::downgrade(self),
            Arc::downgrade(registry),
            id.to_string(),
        );
        move |told| {
            if let Told::Answered { read, rows } = told {
                if let Some(state) = &kept {
                    super::served::keep(state, &read.into(), &rows);
                }
                return;
            }
            if let Some(healths) = healths.upgrade() {
                healths.told(&id, version, told, &registry);
            }
        }
    }

    fn told(&self, id: &str, version: Option<u32>, told: Told, registry: &Weak<Registry>) {
        let (name, told) = match told {
            Told::Program { name, told } => (Some(name), *told),
            told => (None, told),
        };
        let name = name.as_deref();
        let fault = |kind, message| HealthFault::now(kind, message, version);
        let framed = match told {
            Told::Started => {
                // A program beside the plugin has its row from its first start, a quiet one too.
                if name.is_some() {
                    let mut kept = lock(&self.0);
                    let _ = kept.entry(id.to_string()).or_default().program(name);
                }
                true
            }
            Told::Answered { .. } => false,
            Told::Line(line) => {
                let mut kept = lock(&self.0);
                let kept = kept.entry(id.to_string()).or_default();
                if let Some(program) = kept.program(name) {
                    program.tail.push_back(line);
                    if program.tail.len() > TAIL {
                        program.tail.pop_front();
                    }
                }
                false
            }
            Told::Rows {
                product,
                served,
                refused,
                read,
            } => {
                let cleared = {
                    let mut kept = lock(&self.0);
                    let kept = kept.entry(id.to_string()).or_default();
                    let rows = kept.rows.entry(product.clone()).or_default();
                    if served > 0 {
                        rows.count += served as u64;
                        rows.last_utc = Some(taji_types::clock::now().as_second());
                    }
                    if let Some((n, _)) = &refused {
                        rows.rejected += *n as u64;
                    }
                    let answered = read.filter(|_| refused.is_none());
                    answered.is_some_and(|read| kept.serve(read.into()))
                };
                let Some((_, why)) = refused else {
                    // A read served past its throw moves its panes' state.
                    if cleared {
                        self.frame(id, version, registry);
                    }
                    return;
                };
                self.fault(
                    id,
                    name,
                    HealthFault {
                        place: Some(product),
                        ..fault(FaultKind::Rows, clip(&why))
                    },
                );
                true
            }
            Told::Threw(refusal, read) => {
                let at = refusal.at.as_ref();
                self.fault(
                    id,
                    name,
                    HealthFault {
                        place: at.map(|at| clip(&at.file)),
                        line: at.map(|at| at.line),
                        column: at.map(|at| at.column),
                        read: read.map(HealthRead::from),
                        ..fault(FaultKind::Throw, refusal.reason)
                    },
                );
                true
            }
            Told::Exited { status, breach } => {
                self.fault(
                    id,
                    name,
                    match breach {
                        Some(breach) => fault(FaultKind::Ceiling, breach),
                        None => fault(FaultKind::Exit, status),
                    },
                );
                true
            }
            Told::Unstarted { why, unlaid } => {
                self.fault(
                    id,
                    name,
                    match unlaid {
                        // Decision 5: a start that cannot lay its environment says what a write would.
                        Some(Fail::Unreached { host, .. }) => fault(
                            FaultKind::Network,
                            super::unreached(id, "its packages", &host),
                        ),
                        _ => fault(FaultKind::Start, why),
                    },
                );
                true
            }
            Told::Off(why) => {
                self.fault(id, name, fault(FaultKind::Off, format!("off after {why}")));
                true
            }
            Told::Ended => {
                let mut kept = lock(&self.0);
                if let Some(program) = kept.entry(id.to_string()).or_default().program(name) {
                    program.ended = true;
                }
                false
            }
            Told::Program { .. } => false,
        };
        if framed {
            self.frame(id, version, registry);
        }
    }

    /// `changed plugins/<id>/health`, and each Desk's layout for a written
    /// version's, whose panes' state it moves.
    fn frame(&self, id: &str, version: Option<u32>, registry: &Weak<Registry>) {
        if let Some(registry) = registry.upgrade() {
            registry.framed(format!("plugins/{id}/health"));
            if version.is_some() {
                registry.layouts_framed();
            }
        }
    }

    /// `fault` kept as the newest of `id`'s program `name` (`main` for
    /// `None`), unless [`Kept::program`] keeps no such program.
    fn fault(&self, id: &str, name: Option<&str>, fault: HealthFault) {
        let mut kept = lock(&self.0);
        if let Some(program) = kept.entry(id.to_string()).or_default().program(name) {
            program.keep(fault);
        }
    }

    /// `id`'s faults told so far, for a [`Self::seat_at`] once its start succeeds.
    pub(crate) fn mark(&self, id: &str) -> u64 {
        lock(&self.0).get(id).map_or(0, |kept| kept.main.told)
    }

    /// `id` seated: its faults told up to `mark` came before.
    pub(crate) fn seat_at(&self, id: &str, mark: u64) {
        lock(&self.0).entry(id.to_string()).or_default().seat = mark;
    }

    /// The fault a launch holds `id`'s version `version` with: it no longer loads, `why`.
    pub(crate) fn stale(&self, id: &str, version: u32, why: String) {
        let stale = HealthFault::now(FaultKind::Stale, why, Some(version));
        self.fault(id, None, stale);
    }
}

impl Installed {
    /// A written plugin `id`'s pane threw in Taji's window (decision 16):
    /// `message` kept cut as a `throw` of `window` under the seated version,
    /// placed at its own source by `stack`'s innermost frame in that
    /// version's modules ([`super::pane::frame`]), unplaced with none, and
    /// dropped when its first frame there names a version not seated. A kept fault frames
    /// `changed plugins/<id>/health`.
    ///
    /// # Errors
    /// 404 `not_found` for an id no written plugin holds.
    pub fn pane_fault(&self, id: &str, message: &str, stack: &str) -> Result<(), Reply> {
        let Some(written) = self.written(id) else {
            return Err(Reply::refusal(
                Code::NotFound,
                format!("{id} is no plugin your agent wrote"),
            ));
        };
        let placed = match super::pane::frame(id, stack, |n| self.dir(id, n)) {
            Some((n, _)) if written.seated != Some(n) => return Ok(()),
            Some((_, placed)) => placed,
            None => None,
        };
        let Some(seated) = written.seated else {
            return Ok(());
        };
        let (place, line, column) = placed.map_or((None, None, None), |(file, line, column)| {
            (Some(file), Some(line), Some(column))
        });
        let fault = HealthFault {
            place,
            line,
            column,
            ..HealthFault::now(FaultKind::Throw, clip(message), Some(seated))
        };
        lock(&self.health.0)
            .entry(id.to_string())
            .or_default()
            .window
            .keep(fault);
        self.registry.framed(format!("plugins/{id}/health"));
        Ok(())
    }

    /// Where an armed child tells its plugin's health: kept under the program
    /// it names, `strategy:<desk>/<name>`, as a sidecar's or a child's is.
    #[must_use]
    pub fn armed_health(&self) -> crate::strategies::armed::Health {
        let (healths, registry) = (Arc::downgrade(&self.health), Arc::downgrade(&self.registry));
        Arc::new(move |id, told| {
            if let Some(healths) = healths.upgrade() {
                healths.told(id, None, told, &registry);
            }
        })
    }

    /// Written plugin `id`'s version seated, as its panes read it; `None`
    /// for an id no written record holds, or none seated. `linked` is the
    /// device's links, as the kernel holds them.
    #[must_use]
    pub fn seated_version(&self, id: &str, linked: &[ProviderId]) -> Option<Seated> {
        let n = lock(&self.records).get(id)?.written.as_ref()?.seated?;
        let state = self.health_over(id, Scope::Agent, linked).ok()?.state;
        let all = lock(&self.health.0);
        let kept = all.get(id).filter(|_| state != HealthState::Off);
        Some(Seated {
            name: format!("{id}@{n}"),
            state,
            fault: (kept.and_then(|k| k.main.faults.back()))
                .filter(|_| state == HealthState::Fault)
                .cloned(),
            thrown: kept.map(|k| k.thrown(n)).unwrap_or_default(),
        })
    }

    /// `GET /read/plugins/<id>/health`, read by a token of `scope`.
    ///
    /// # Errors
    /// 404 `not_found` for an id no plugin Taji runs holds.
    pub fn health(&self, id: &str, scope: Scope) -> Result<PluginHealth, Reply> {
        self.health_over(id, scope, &crate::entitlements::link::data_linked())
    }

    fn health_over(
        &self,
        id: &str,
        scope: Scope,
        linked: &[ProviderId],
    ) -> Result<PluginHealth, Reply> {
        let record = lock(&self.records).get(id).cloned();
        let manifest = (self.registry.manifests().into_iter()).find(|m| m.id == id);
        if record.is_none() && manifest.is_none() {
            return Err(Reply::refusal(
                Code::NotFound,
                format!("{id} is no plugin Taji runs"),
            ));
        }
        let written = record.as_ref().and_then(|r| r.written.as_ref());
        let off = record.as_ref().is_some_and(|r| !r.enabled)
            || written.is_some_and(|w| w.seated.is_none());
        let process = self.registry.process(id);
        let state = if off {
            HealthState::Off
        } else if lock(&self.refused).contains_key(id) {
            HealthState::Fault
        } else {
            match (process.as_ref().map(Process::phase), &manifest) {
                (Some(Phase::Off(_) | Phase::Exited), _) | (_, None) => HealthState::Fault,
                (None, Some(m)) if m.process.is_some() => HealthState::Fault,
                (_, Some(m)) if crate::plugin::readiness::unlinked(m, linked).is_some() => {
                    HealthState::Waiting
                }
                (Some(Phase::Idle), _) => HealthState::Starting,
                (Some(Phase::Live) | None, _) => HealthState::Live,
            }
        };
        let tails = matches!(scope, Scope::Local | Scope::Sheet);
        let (all, none) = (lock(&self.health.0), Kept::default());
        let kept = all.get(id).unwrap_or(&none);
        let read = |program: &Program, tail: bool| HealthProcess {
            name: String::new(),
            faults: program.faults.iter().cloned().collect(),
            log_tail: tail.then(|| program.tail.iter().cloned().collect()),
        };
        let mut processes = Vec::new();
        // A plugin not seated is read as the process it last ran, where it has one.
        let runs = match &manifest {
            Some(m) => m.process.is_some(),
            None => {
                written.is_some()
                    || record.as_ref().is_some_and(|r| self.packaged_runs(id, r))
                    || !(kept.main.faults.is_empty() && kept.main.tail.is_empty())
            }
        };
        if runs {
            processes.push(HealthProcess {
                name: "main".into(),
                ..read(&kept.main, tails || written.is_some())
            });
        }
        if written.is_some() && manifest.as_ref().is_some_and(super::pane::declares) {
            processes.push(HealthProcess {
                name: "window".into(),
                ..read(&kept.window, true)
            });
        }
        let mut beside: Vec<String> = (manifest.iter())
            .flat_map(|m| &m.sidecars)
            .map(|row| format!("sidecar:{}", row.name))
            .collect();
        let mut told: Vec<&String> = (kept.beside.keys())
            .filter(|name| !beside.contains(name))
            .collect();
        told.sort_by_key(|name| (child(name), *name));
        beside.extend(told.into_iter().cloned());
        for name in beside {
            let program = kept.beside.get(&name);
            let program =
                program.map_or_else(|| read(&Program::default(), tails), |p| read(p, tails));
            processes.push(HealthProcess { name, ..program });
        }
        let mut rows = kept.rows.clone();
        let owned = manifest.iter().filter(|m| m.process.is_some());
        for product in owned.flat_map(|m| &m.products) {
            rows.entry(format!("{id}.{}", product.name)).or_default();
        }
        Ok(PluginHealth {
            state,
            processes,
            rows,
        })
    }
}

#[cfg(all(test, unix))]
pub(crate) mod tests {
    use serde_json::{Value, json};
    use taji_plugin::Manifest;

    use crate::install::tests::Rig;
    use crate::written::tests::heavy_routes::{manifest, plugin, stored};
    use crate::written::{File, Files, MANIFEST};

    /// `is-number` 7.0.0's lock, as `bun install --lockfile-only` resolved it.
    const LOCK: &str = r#"{
  "lockfileVersion": 2,
  "configVersion": 1,
  "workspaces": {
    "": {
      "dependencies": {
        "is-number": "7.0.0",
      },
    },
  },
  "packages": {
    "is-number": ["is-number@7.0.0", "", {}, "sha512-41Cifkg6e8TylSpdtTpeLVMqvSBEVzTttHvERD741+pnZ8ANv0004MRL43QKPDlK9cGvNp6NZWZUBlbGXYxxng=="],
  }
}
"#;

    /// `mine`'s script, whose `read` throws at line 5.
    const THROWS: &str = r#"import { plugin } from "@taji/process";

const p = plugin();
p.read("mine.level", async () => {
  throw new Error("no level here");
});
p.stream(async (sub) => {
  p.end(sub.sub, 503, "no level here");
});
p.run();
"#;

    fn file(path: &str, text: &str) -> File {
        File {
            path: path.into(),
            text: text.into(),
        }
    }

    fn health(rig: &Rig, id: &str) -> Value {
        crate::wire::to_wire(
            rig.installed
                .health(id, taji_plugin::Scope::Local)
                .expect("a plugin Taji runs"),
        )
    }

    /// What a plugin chose to say is kept cut, as a throw's reason is: a
    /// refused row's key in its fault's `message`, a throw's file in `where`.
    #[test]
    fn a_faults_text_the_plugin_chose_is_kept_cut() {
        use taji_host::Told;
        let healths = super::Healths::default();
        let long = "x".repeat(1 << 20);
        let rows = Told::Rows {
            product: "mine.level".into(),
            served: 0,
            refused: Some((1, format!("row 0: no column {long}"))),
            read: None,
        };
        healths.told("mine", Some(1), rows, &std::sync::Weak::new());
        let mut threw = taji_plugin::Refusal::new(500, "typescript", "Error: no level here");
        threw.at = Some(taji_plugin::At {
            file: long,
            line: 1,
            column: 1,
        });
        healths.told(
            "mine",
            Some(1),
            Told::Threw(threw, None),
            &std::sync::Weak::new(),
        );
        let kept = crate::install::lock(&healths.0);
        let faults = &kept["mine"].main.faults;
        assert_eq!(faults[0].message.chars().count(), 200);
        assert_eq!(
            faults[1].place.as_ref().map(|file| file.chars().count()),
            Some(200)
        );
    }

    /// A throw of the seated version moves its panes' state: it frames
    /// each Desk's layout after its health (ADR 0001).
    #[test]
    fn a_throw_of_the_seated_version_frames_each_desks_layout() {
        use taji_host::Told;
        let rig = Rig::new();
        rig.registry.seed(["d1".to_string(), "d2".to_string()]);
        let threw = taji_plugin::Refusal::new(500, "typescript", "Error: no level here");
        let registry = std::sync::Arc::downgrade(&rig.registry);
        (rig.installed.health).told("mine", Some(1), Told::Threw(threw, None), &registry);
        assert_eq!(
            rig.framed(),
            ["plugins/mine/health", "desk/d1/layout", "desk/d2/layout"]
        );
    }

    /// Children past 16 kept, none ended, leave their rows, the oldest
    /// first, by number: `child:10` is newer than `child:9`. One that left
    /// and tells again (still running, or its end told late) does not come
    /// back.
    #[test]
    fn the_newest_sixteen_childrens_rows_are_kept() {
        use taji_host::Told;
        let healths = super::Healths::default();
        for k in (1..=17).chain([1]) {
            let line = Told::Program {
                name: format!("child:{k}"),
                told: Box::new(Told::Line("hi".into())),
            };
            healths.told("kids", None, line, &std::sync::Weak::new());
        }
        let ended = Told::Program {
            name: "child:1".into(),
            told: Box::new(Told::Exited {
                status: "killed".into(),
                breach: Some("ceiling: memory past 4 GiB".into()),
            }),
        };
        healths.told("kids", None, ended, &std::sync::Weak::new());
        let kept = crate::install::lock(&healths.0);
        let mut kept: Vec<_> = (kept["kids"].beside.keys())
            .filter_map(|name| super::child(name))
            .collect();
        kept.sort_unstable();
        assert_eq!(kept, (2..=17).collect::<Vec<_>>());
    }

    /// A child still running keeps its row while newer children that ended
    /// cycle through the other 15, so its later ceiling reaches its row.
    #[test]
    fn a_running_childs_row_outlasts_sixteen_newer_ended_ones() {
        use taji_host::Told;
        let healths = super::Healths::default();
        let tell = |k: u64, told: Told| {
            let told = Told::Program {
                name: format!("child:{k}"),
                told: Box::new(told),
            };
            healths.told("kids", None, told, &std::sync::Weak::new());
        };
        tell(1, Told::Line("long".into()));
        for k in 2..=18 {
            tell(k, Told::Line("short".into()));
            tell(k, Told::Ended);
        }
        tell(
            1,
            Told::Exited {
                status: "killed".into(),
                breach: Some("ceiling: memory past 4 GiB".into()),
            },
        );
        let kept = crate::install::lock(&healths.0);
        let mut kids: Vec<_> = (kept["kids"].beside.keys())
            .filter_map(|name| super::child(name))
            .collect();
        kids.sort_unstable();
        let want: Vec<u64> = std::iter::once(1).chain(4..=18).collect();
        assert_eq!(kids, want);
        let faults = &kept["kids"].beside["child:1"].faults;
        assert_eq!(faults.len(), 1);
        assert_eq!(faults[0].kind, super::FaultKind::Ceiling);
    }

    /// A child's end past a ceiling is a `ceiling` fault on its own row, and
    /// a sidecar turned off an `off` fault on its own, neither on `main`.
    #[test]
    fn a_childs_ceiling_and_a_sidecars_off_are_faults_of_their_rows() {
        use taji_host::Told;
        let healths = super::Healths::default();
        let tells = [
            (
                "child:3",
                Told::Exited {
                    status: "killed".into(),
                    breach: Some("ceiling: children's memory past 8 GiB".into()),
                },
            ),
            (
                "sidecar:side",
                Told::Off("its 5th exit in 10 minutes".into()),
            ),
        ];
        for (name, told) in tells {
            let told = Told::Program {
                name: name.into(),
                told: Box::new(told),
            };
            healths.told("kids", None, told, &std::sync::Weak::new());
        }
        let kept = crate::install::lock(&healths.0);
        let kept = &kept["kids"];
        assert!(kept.main.faults.is_empty());
        let fault = |name: &str| {
            let fault = &kept.beside[name].faults[0];
            (fault.kind, fault.message.clone(), fault.version)
        };
        assert_eq!(
            fault("child:3"),
            (
                super::FaultKind::Ceiling,
                "ceiling: children's memory past 8 GiB".into(),
                None
            )
        );
        assert_eq!(
            fault("sidecar:side"),
            (
                super::FaultKind::Off,
                "off after its 5th exit in 10 minutes".into(),
                None
            )
        );
    }

    /// Decision 5: a seated version whose environment is gone (its directory
    /// deleted, or state copied without it) lays it at its start; offline, that
    /// start faults with the write's sentence, kind `network`.
    #[test]
    fn heavy_a_seated_version_whose_environment_is_gone_starts_offline_into_a_network_fault() {
        let mut rig = Rig::new();
        let mut sent = plugin("mine", "");
        sent.push(file(
            "package.json",
            r#"{"dependencies": {"is-number": "7.0.0"}}"#,
        ));
        let files = Files::parse(sent).unwrap();
        let m = Manifest::try_parse(files.manifest()).unwrap();
        let n = rig
            .installed
            .store("mine", &files, &m, "a note", None)
            .unwrap();
        // As its write left it, its lock beside its files, seated.
        std::fs::write(rig.state().join("plugins/mine/1/bun.lock"), LOCK).unwrap();
        rig.installed
            .keep_with(|records| {
                let w = records.get_mut("mine").unwrap().written.as_mut().unwrap();
                w.seated = Some(n);
            })
            .unwrap();
        rig.reboot();
        assert_eq!(health(&rig, "mine")["state"], "starting");
        let process = rig.registry.process("mine").expect("seated at boot");
        let started = rig.rt.block_on(process.start());
        assert!(started.is_err(), "{started:?}");
        let read = health(&rig, "mine");
        assert_eq!(read["state"], "fault", "{read}");
        let main = &read["processes"][0];
        assert_eq!(main["name"], "main");
        let fault = &main["faults"][0];
        assert_eq!(
            (&fault["kind"], &fault["message"], &fault["version"]),
            (
                &json!("network"),
                &json!(
                    "mine needs the network once, to lay its packages: registry.npmjs.org could not be reached. Nothing was stored."
                ),
                &json!(1)
            ),
            "{read}"
        );
        assert_eq!(main["faults"].as_array().unwrap().len(), 1, "{read}");
        let tail = main["log_tail"].as_array().unwrap();
        assert!(
            tail.iter()
                .any(|l| l.as_str().unwrap().contains("not started:")),
            "{read}"
        );
    }

    #[test]
    fn heavy_a_throws_fault_carries_its_file_line_and_version() {
        let rig = Rig::new();
        stored(&rig, "mine", plugin("mine", ""));
        let throws = vec![
            file("main.ts", THROWS),
            file(MANIFEST, &manifest("mine", "")),
        ];
        assert_eq!(stored(&rig, "mine", throws), 2);
        let process = rig.registry.process("mine").expect("seated");
        rig.rt.block_on(process.start()).unwrap();
        rig.framed();
        let read = json!({
            "source": "mine", "product": "mine.level", "class": "index", "asked": null,
            "from": 0, "to": 60, "limit": null, "words": {},
        });
        let refused = rig.rt.block_on(process.call("read", read)).unwrap_err();
        assert_eq!(refused.error, "typescript", "{refused:?}");
        assert_eq!(rig.framed(), ["plugins/mine/health"], "the throw framed");
        let read = health(&rig, "mine");
        assert_eq!(read["state"], "live", "{read}");
        let faults = read["processes"][0]["faults"].as_array().unwrap();
        assert_eq!(faults.len(), 1, "{read}");
        let fault = &faults[0];
        assert_eq!(
            (
                &fault["kind"],
                &fault["where"],
                &fault["line"],
                &fault["version"]
            ),
            (&json!("throw"), &json!("main.ts"), &json!(5), &json!(2)),
            "{read}"
        );
        assert!(fault["column"].as_u64().is_some_and(|c| c >= 1), "{read}");
        assert_eq!(fault["message"], "Error: no level here");
        // Its stack comes on stderr, which nothing orders with the refusal on stdout.
        taji_types::testing::until("its stack reaches the log's tail", || {
            let tail = &health(&rig, "mine")["processes"][0]["log_tail"];
            (tail.as_array().unwrap().iter()).any(|l| l.as_str().unwrap().contains("no level here"))
        });
        assert!(rig.framed().is_empty(), "a log line frames nothing");
        for scope in [taji_plugin::Scope::Agent, taji_plugin::Scope::Page] {
            let read = crate::wire::to_wire(rig.installed.health("mine", scope).unwrap());
            assert!(
                read["processes"][0]["log_tail"].is_array(),
                "a written plugin's main tail reaches {scope}: {read}"
            );
        }
        assert_eq!(
            read["rows"],
            json!({ "mine.level": { "last_utc": null, "count": 0, "rejected": 0 } })
        );
        rig.rt.block_on(rig.installed.disable("mine")).unwrap();
        assert_eq!(
            rig.framed(),
            ["get/mine.level", "plugins/mine/health"],
            "the disable framed its product's read and its health"
        );
        assert_eq!(health(&rig, "mine")["state"], "off");
    }

    /// `mine`'s seated version's process started and read once, which `THROWS` throws.
    fn read_once(rig: &Rig) {
        let process = rig.registry.process("mine").expect("seated");
        rig.rt.block_on(process.start()).unwrap();
        let read = json!({
            "source": "mine", "product": "mine.level", "class": "index", "asked": null,
            "from": 0, "to": 60, "limit": null, "words": {},
        });
        let _ = rig.rt.block_on(process.call("read", read));
    }

    /// A ready pane over `mine.level`, as its written plugin's state says it.
    fn pane(rig: &Rig) -> crate::recipe::PaneState {
        pane_on(rig, None)
    }

    /// A ready pane over `mine.level` of `symbols`, as its written plugin's state says it.
    fn pane_on(rig: &Rig, symbols: Option<&str>) -> crate::recipe::PaneState {
        let judged = crate::recipe::PaneState {
            state: crate::recipe::State::Ready,
            sentence: Some("Ready".into()),
            would: Vec::new(),
        };
        let seated = rig
            .installed
            .seated_version("mine", &crate::entitlements::link::data_linked())
            .expect("a written plugin");
        let words = (symbols.into_iter())
            .map(|symbols| ("symbols".to_owned(), symbols.to_owned()))
            .collect();
        crate::recipe::written_pane(judged, None, &seated, "mine.level", &words)
    }

    /// `mine.level`'s read of `equity:<asked>`.
    fn asked(asked: &str) -> taji_host::ReadAsk {
        taji_host::ReadAsk {
            product: "mine.level".into(),
            class: "equity".into(),
            asked: Some(asked.into()),
            words: std::collections::BTreeMap::new(),
        }
    }

    /// `mine@n`'s read of `equity:<on>` thrown at `main.ts:5`, as its process tells it.
    fn threw(rig: &Rig, n: u32, on: &str) {
        let mut threw = taji_plugin::Refusal::new(500, "typescript", "Error: no level here");
        threw.at = Some(taji_plugin::At {
            file: "main.ts".into(),
            line: 5,
            column: 9,
        });
        let registry = std::sync::Arc::downgrade(&rig.registry);
        let told = taji_host::Told::Threw(threw, Some(asked(on)));
        rig.installed.health.told("mine", Some(n), told, &registry);
    }

    /// `mine@n`'s read of `equity:<on>` answered and served, as its source tells it.
    fn served(rig: &Rig, n: u32, on: &str) {
        let registry = std::sync::Arc::downgrade(&rig.registry);
        let told = taji_host::Told::Rows {
            product: "mine.level".into(),
            served: 1,
            refused: None,
            read: Some(asked(on)),
        };
        rig.installed.health.told("mine", Some(n), told, &registry);
    }

    const BOOM: Option<&str> = Some("equity:BOOM");
    const FAKE: Option<&str> = Some("equity:FAKE");

    /// M8 Wave R, D2: a throw is its read's fault: BOOM's throw faults a pane
    /// over BOOM, or over FAKE and BOOM, and leaves one over FAKE `live`. Its
    /// row names the read, as `get/mine.level` asks it.
    #[test]
    fn heavy_a_throw_faults_the_panes_over_its_read_alone() {
        use crate::recipe::State;
        let rig = Rig::new();
        let n = stored(&rig, "mine", plugin("mine", ""));
        threw(&rig, n, "BOOM");
        let thrown = format!("mine@{n} threw at main.ts:5: Error: no level here");
        assert_eq!(
            (pane_on(&rig, BOOM).state, pane_on(&rig, BOOM).sentence),
            (State::Fault, Some(thrown))
        );
        assert_eq!(
            pane_on(&rig, Some("equity:FAKE, equity:BOOM")).state,
            State::Fault
        );
        assert_eq!(pane_on(&rig, FAKE).state, State::Live);
        assert_eq!(pane(&rig).state, State::Live, "a read of no item");
        let read = health(&rig, "mine");
        assert_eq!(
            read["processes"][0]["faults"][0]["read"],
            json!({ "product": "mine.level", "words": { "symbols": "equity:BOOM" } }),
            "{read}"
        );
    }

    /// The next read of the same product and words served clears its fault,
    /// framed; another read's does not; a throw after it faults again.
    #[test]
    fn heavy_a_served_read_clears_its_fault() {
        use crate::recipe::State;
        let rig = Rig::new();
        let n = stored(&rig, "mine", plugin("mine", ""));
        threw(&rig, n, "BOOM");
        served(&rig, n, "FAKE");
        assert_eq!(
            pane_on(&rig, BOOM).state,
            State::Fault,
            "FAKE's read is another"
        );
        rig.framed();
        served(&rig, n, "BOOM");
        assert_eq!(pane_on(&rig, BOOM).state, State::Live);
        assert_eq!(rig.framed(), ["plugins/mine/health"], "the clear framed");
        served(&rig, n, "BOOM");
        assert!(
            rig.framed().is_empty(),
            "a served read clearing nothing frames nothing"
        );
        threw(&rig, n, "BOOM");
        assert_eq!(pane_on(&rig, BOOM).state, State::Fault);
    }

    /// A disabled plugin's pane is never `fault`; enable is a seat for
    /// health, so its throws before it are past.
    #[test]
    fn heavy_a_disabled_plugin_is_never_fault_and_enable_seats_its_health() {
        use crate::recipe::State;
        let rig = Rig::new();
        let n = stored(&rig, "mine", plugin("mine", ""));
        threw(&rig, n, "BOOM");
        rig.rt.block_on(rig.installed.disable("mine")).unwrap();
        assert_eq!(health(&rig, "mine")["state"], "off");
        assert_eq!(pane_on(&rig, BOOM).state, State::Ready, "off is as judged");
        rig.rt
            .block_on(rig.installed.enable("mine", None, false))
            .unwrap();
        assert_eq!(
            pane_on(&rig, BOOM).state,
            State::Live,
            "its throw is before the enable"
        );
        threw(&rig, n, "BOOM");
        assert_eq!(pane_on(&rig, BOOM).state, State::Fault);
    }

    /// A throw told as soon as a seat returns shows: the seat is marked
    /// before its version starts.
    #[test]
    fn heavy_a_throw_right_after_a_seat_shows() {
        use crate::recipe::State;
        let rig = Rig::new();
        stored(&rig, "mine", plugin("mine", ""));
        let n = stored(&rig, "mine", plugin("mine", "about = \"two\"\n"));
        threw(&rig, n, "BOOM");
        assert_eq!(pane_on(&rig, BOOM).state, State::Fault);
        seat(&rig, n - 1);
        threw(&rig, n - 1, "BOOM");
        assert_eq!(
            pane_on(&rig, BOOM).state,
            State::Fault,
            "the version before throws too"
        );
    }

    /// waveA:44 W1: a version that fails to start seats nothing, so the
    /// seated version's fault stands.
    #[test]
    fn heavy_a_seat_refused_at_its_start_keeps_the_fault() {
        use crate::recipe::State;
        let rig = Rig::new();
        let n = stored(&rig, "mine", plugin("mine", ""));
        threw(&rig, n, "BOOM");
        let two = exits(&rig);
        let refused = rig
            .rt
            .block_on(rig.installed.seat_version("mine", two, true));
        assert_eq!(refused.expect_err("its start fails").status, 502);
        assert_eq!(pane_on(&rig, BOOM).state, State::Fault);
    }

    /// An enable refused at its start seats nothing: the seated version's
    /// throw stays past its seat. Off or unseated, no pane shows it, so the
    /// kept throws are read.
    #[test]
    fn heavy_an_enable_refused_at_its_start_keeps_the_fault() {
        let rig = Rig::new();
        stored(&rig, "mine", plugin("mine", ""));
        rig.rt.block_on(rig.installed.disable("mine")).unwrap();
        let two = exits(&rig);
        seat(&rig, two);
        threw(&rig, two, "BOOM");
        let refused = rig.rt.block_on(rig.installed.enable("mine", None, false));
        assert_eq!(refused.expect_err("its start fails").status, 502);
        let thrown = crate::install::lock(&rig.installed.health.0)["mine"].thrown(two);
        assert_eq!(thrown.len(), 1);
    }

    /// `mine`'s next version, stored unseated, whose process throws before its hello.
    fn exits(rig: &Rig) -> u32 {
        let exits = vec![
            file("main.ts", "throw new Error(\"no start\");\n"),
            file(MANIFEST, &manifest("mine", "")),
        ];
        let files = Files::parse(exits).unwrap();
        let m = Manifest::try_parse(files.manifest()).unwrap();
        (rig.installed.store("mine", &files, &m, "a note", None)).unwrap()
    }

    fn seat(rig: &Rig, n: u32) {
        (rig.rt.block_on(rig.installed.seat_version("mine", n, true))).expect("seated");
    }

    /// M8 Decision 2: a throw of the version seated, newer than its seat, is
    /// its pane's `fault`, worded off the row, while health reads `live`.
    #[test]
    fn heavy_a_throw_of_the_seated_version_is_a_fault_pane() {
        use crate::recipe::{PaneState, State};
        let rig = Rig::new();
        stored(&rig, "mine", plugin("mine", ""));
        let throws = vec![
            file("main.ts", THROWS),
            file(MANIFEST, &manifest("mine", "")),
        ];
        assert_eq!(stored(&rig, "mine", throws), 2);
        let live = PaneState {
            state: State::Live,
            sentence: None,
            would: Vec::new(),
        };
        assert_eq!(pane(&rig), live);
        read_once(&rig);
        assert_eq!(health(&rig, "mine")["state"], "live");
        assert_eq!(
            pane(&rig),
            PaneState {
                state: State::Fault,
                sentence: Some("mine@2 threw at main.ts:5: Error: no level here".into()),
                would: Vec::new(),
            }
        );
    }

    /// A seat past the throw is `live`: the version before, and the one
    /// that threw seated again, whose throw is older than its seat.
    #[test]
    fn heavy_a_seat_past_the_throw_is_live() {
        use crate::recipe::State;
        let rig = Rig::new();
        stored(&rig, "mine", plugin("mine", ""));
        let throws = vec![
            file("main.ts", THROWS),
            file(MANIFEST, &manifest("mine", "")),
        ];
        stored(&rig, "mine", throws);
        read_once(&rig);
        assert_eq!(pane(&rig).state, State::Fault);
        seat(&rig, 1);
        assert_eq!((pane(&rig).state, pane(&rig).sentence), (State::Live, None));
        seat(&rig, 2);
        assert_eq!(
            pane(&rig).state,
            State::Live,
            "its throw is older than the seat"
        );
        read_once(&rig);
        assert_eq!(pane(&rig).state, State::Fault, "it throws again");
    }

    /// `kids`, a `TAJI_PLUGINS` process plugin under `root`: its process
    /// asks for one child, `kid`, once past its hello; its sidecar `side`
    /// exits 1 at each start. Each says one line on its stderr.
    fn kids(root: &std::path::Path) -> std::path::PathBuf {
        use std::os::unix::fs::PermissionsExt;
        let dir = root.join("kids");
        std::fs::create_dir(&dir).unwrap();
        let manifest = "id = \"kids\"\nname = \"Kids\"\nversion = \"0.1.0\"\ntaji = \">=0.4, <0.5\"\n\n[process]\nrun = [\"bin\"]\n\n[process.children]\nmax = 2\n\n[[sidecars]]\nname = \"side\"\nrun = [\"side\"]\n";
        std::fs::write(dir.join("taji-plugin.toml"), manifest).unwrap();
        let bin = r#"#!/bin/sh
printf '%s\n' '{"hello":"taji-plugin/1","id":"kids"}'
IFS= read -r hello
echo main says hi >&2
printf '%s\n' '{"ask":1,"child":{"argv":["code/kid"],"net":"none"}}'
while IFS= read -r line; do
  case $line in
    *'"id":'*) n=${line#*\"id\":}; n=${n%%[,\}]*}; printf '{"id":%s,"ok":null}\n' "$n" ;;
  esac
done
"#;
        for (name, text) in [
            ("bin", bin),
            ("kid", "#!/bin/sh\necho kid says hi >&2\n"),
            ("side", "#!/bin/sh\necho side says hi >&2\nexit 1\n"),
        ] {
            std::fs::write(dir.join(name), text).unwrap();
            let mode = std::fs::Permissions::from_mode(0o755);
            std::fs::set_permissions(dir.join(name), mode).unwrap();
        }
        root.to_path_buf()
    }

    /// A compiled-in plugin of the one `[[sidecars]]` row `absent`, whose
    /// program is beside no kernel, keeping the `Sidecar` its build is handed.
    struct Absent(std::sync::Arc<std::sync::Mutex<Option<taji_plugin::launch::Sidecar>>>);
    impl taji_plugin::Plugin for Absent {
        fn manifest(&self) -> Manifest {
            Manifest::parse(
                "id = \"absent\"\nname = \"Absent\"\nversion = \"0.1.0\"\n\n[[sidecars]]\nname = \"absent\"\nrun = [\"absent\"]\n",
            )
        }
        fn build(&self, k: &mut taji_plugin::Build) {
            *self.0.lock().unwrap() = Some(k.sidecar("absent"));
        }
    }

    /// A compiled-in plugin that declares a pane.
    struct Paned;
    impl taji_plugin::Plugin for Paned {
        fn manifest(&self) -> Manifest {
            Manifest::parse(
                "id = \"paned\"\nname = \"Paned\"\nversion = \"0.1.0\"\ntaji = \">=0.4, <0.5\"\n\n[[ui.panes]]\nkind = \"paned.board\"\nlabel = \"Board\"\n",
            )
        }
        fn build(&self, _: &mut taji_plugin::Build) {}
    }

    #[test]
    fn a_paned_plugin_that_is_not_written_has_no_window_row() {
        let mut rig = Rig::new();
        rig.reboot_with(|registry, wake| {
            registry.add(std::sync::Arc::new(Paned), wake, None);
        });
        let read = health(&rig, "paned");
        assert_eq!(read["processes"], json!([]), "{read}");
    }

    /// A rig booted with `kids` under `TAJI_PLUGINS` and `Absent` compiled
    /// in; `kids` started, its child ended and its sidecar's first exit
    /// told, and `Absent`'s sidecar refused once.
    pub(crate) fn booted() -> (Rig, tempfile::TempDir) {
        let mut rig = Rig::short();
        let plugins = tempfile::tempdir().unwrap();
        let (dir, state) = (kids(plugins.path()), rig.state());
        let sidecar = std::sync::Arc::default();
        let absent = Absent(std::sync::Arc::clone(&sidecar));
        rig.reboot_with(|registry, wake| {
            registry.add(std::sync::Arc::new(absent), wake, None);
            registry.host(
                &dir,
                &state,
                &Err(String::new()),
                wake,
                |_| Ok(taji_host::Backend::Unsandboxed),
                crate::wire::ws::process_asks(
                    Default::default(),
                    None,
                    std::sync::Arc::new(Vec::new),
                ),
            );
        });
        let sidecar = sidecar.lock().unwrap().take().expect("built");
        assert!(
            rig.rt.block_on(sidecar.start([])).is_err(),
            "beside no kernel"
        );
        let process = rig.registry.process("kids").expect("admitted");
        rig.rt.block_on(process.start()).unwrap();
        let said = |row: &Value, what: &str| {
            (row["log_tail"].as_array().into_iter().flatten())
                .any(|l| l.as_str().is_some_and(|l| l.contains(what)))
        };
        taji_types::testing::until("kids, its child and its sidecar each told", || {
            let read = health(&rig, "kids");
            let rows = read["processes"].as_array().unwrap();
            rows.len() == 3
                && said(&rows[0], "main says hi")
                && said(&rows[1], "side says hi")
                && !rows[1]["faults"].as_array().unwrap().is_empty()
                && said(&rows[2], "kid says hi")
                && said(&rows[2], "exited")
        });
        (rig, plugins)
    }

    /// Done-when: health lists `main`, each sidecar and each child, for a
    /// plugin no written record holds; a compiled-in plugin, which runs no
    /// process of its own, lists its sidecars alone. Each fault of a plugin
    /// with no written version reads `version: null`.
    #[test]
    fn heavy_health_lists_main_each_sidecar_and_each_child() {
        let (rig, _plugins) = booted();
        let read = health(&rig, "kids");
        let rows = read["processes"].as_array().unwrap();
        let names: Vec<_> = rows.iter().map(|row| row["name"].clone()).collect();
        assert_eq!(names, ["main", "sidecar:side", "child:1"], "{read}");
        assert_eq!(read["state"], "live", "{read}");
        let fault = &rows[1]["faults"][0];
        assert_eq!(
            (&fault["kind"], &fault["message"], &fault["version"]),
            (&json!("exit"), &json!("exit code 1"), &Value::Null),
            "{read}"
        );
        assert!(rows[2]["faults"].as_array().unwrap().is_empty(), "{read}");
        let read = health(&rig, "absent");
        assert_eq!(read["state"], "live", "{read}");
        let rows = read["processes"].as_array().unwrap();
        assert_eq!(rows.len(), 1, "{read}");
        assert_eq!(rows[0]["name"], "sidecar:absent", "{read}");
        let fault = &rows[0]["faults"][0];
        assert_eq!(fault["kind"], "start", "{read}");
        assert!(
            (fault["message"].as_str().unwrap()).starts_with("absent is not beside "),
            "{read}"
        );
        assert_eq!(read["rows"], json!({}), "{read}");
        let refused = rig
            .installed
            .health("nobody", taji_plugin::Scope::Local)
            .unwrap_err();
        assert_eq!(refused.status, 404);
    }

    /// Decision 13: a process plugin's sidecar that exits at each start is
    /// off at its fifth exit in 10 minutes: its row holds five `exit`
    /// faults, then the `off` sentence, and `main` none.
    #[test]
    fn heavy_a_sidecars_fifth_exit_reads_off_on_its_row() {
        let (rig, _plugins) = booted();
        let kinds = || {
            let read = health(&rig, "kids");
            let side = (read["processes"].as_array().unwrap().iter())
                .find(|row| row["name"] == "sidecar:side")
                .cloned()
                .unwrap();
            (side["faults"].as_array().unwrap().iter())
                .map(|f| (f["kind"].clone(), f["message"].clone()))
                .collect::<Vec<_>>()
        };
        taji_types::testing::until("the sidecar off", || {
            kinds().iter().any(|(kind, _)| kind == "off")
        });
        let exit = (json!("exit"), json!("exit code 1"));
        let mut want = vec![exit; 5];
        want.push((
            json!("off"),
            json!("off after its 5th exit in 10 minutes, until Taji restarts or the plugin is loaded again"),
        ));
        assert_eq!(kinds(), want);
        let main = &health(&rig, "kids")["processes"][0];
        assert_eq!(main["name"], "main");
        assert!(main["faults"].as_array().unwrap().is_empty(), "{main}");
    }

    /// Decision 14: a sidecar's or a child's log tail is served to `local`
    /// and `sheet` alone, as is the `main` tail of any plugin the agent did
    /// not write; a written plugin's `main` tail goes to every token, as
    /// before (`heavy_a_throws_fault_carries_its_file_line_and_version`).
    #[test]
    fn heavy_health_serves_no_sidecar_log_tail_to_the_agent_or_page() {
        use taji_plugin::Scope;
        let (rig, _plugins) = booted();
        for scope in [Scope::Local, Scope::Agent, Scope::Page, Scope::Sheet] {
            let read = crate::wire::to_wire(rig.installed.health("kids", scope).unwrap());
            let tails: Vec<bool> = (read["processes"].as_array().unwrap().iter())
                .map(|row| row["log_tail"].is_array())
                .collect();
            let served = matches!(scope, Scope::Local | Scope::Sheet);
            assert_eq!(tails, [served, served, served], "{scope}: {read}");
        }
        for scope in [Scope::Agent, Scope::Page] {
            let read = crate::wire::to_wire(rig.installed.health("absent", scope).unwrap());
            assert_eq!(read["processes"][0]["log_tail"], Value::Null, "{scope}");
        }
    }
}
