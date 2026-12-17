//! A process plugin's children: the programs its process asks the kernel to
//! start with `{ask: n, child: {argv, read, write, env, net}}`, where its
//! manifest holds `[process.children]`. Each runs once ([`Budget::Once`]),
//! in the sandbox under its plugin's policy capped further: it reads its
//! plugin's code, the `read` entries and its own directory,
//! `<home>/children/<k>/`, which is its working directory, `HOME` and
//! `TMPDIR`, and writes that directory; `argv[0]` and `read`'s entries name
//! `code/<path>` or `data/<path>`, `write`'s `data/<path>`, each inside and
//! there. Its plugin writes `data`, so it could swap a directory there for a
//! link between an ask's check and the child's start, which mounts each
//! grant where its path then leads: so a grant never names a path under
//! `data`, and `data` swapped for a link refuses the ask. A `data/` entry in `read` or `argv[0]` grants the whole of
//! `<home>/data` read-only, and one in `write` grants it read-write; the
//! child's own directory lies outside `data`, and its process reads
//! `<home>/children` ([`ROOM`]) to reach a socket there. On macOS, whose
//! Seatbelt denies a connect under that read-only grant, its process
//! reaches each socket the child binds through the kernel's mirror of it in
//! `<home>/tmp/children/<k>` ([`mirror`]), while the process that last bound
//! or listened on it is alive in the child's process group. An ask's answer
//! names where its
//! process connects as `sockets`: on macOS that mirror, elsewhere the
//! child's own directory. Its environment is
//! its plugin's, `PATH` fixed to `/usr/bin:/bin`, and the names `env` sets of
//! those `[process.children] env` declares. `net: "parent"` runs it behind a
//! proxy of its own to its plugin's hosts, with no relay; `"none"`, behind
//! none. It runs at lowered priority, its log and pid file at
//! `<home>/run/child-<k>.{log,pid}`, its stdout a part of its log, its tree
//! under [`CHILD`], and its plugin's children's trees together under
//! [`CHILDREN`], past which the newest is ended. At most `max` run at once.
//! Its exit counts against nothing; its end is called to the run that asked,
//! `{id, ended: {child, status, why}}`, once the ask's answer is on that
//! run's stdin, `why` a ceiling's sentence or `null`. Each ends with the run
//! that asked: asked, its stdin closed, [`GRACE`], then killed, its log
//! reading `parent ended`, and no run is told of it; until it has ended it
//! holds its place under `max` and counts in its plugin's total. Its log's
//! lines, a spawn that failed and an end past its ceiling or the total are
//! told to its process's health as `child:<k>` ([`Told::Program`]). On
//! Windows none starts until its sandbox's probe (P3) has run.
//!
//! An armed child ([`armed`]) is none of these: the kernel starts it itself
//! for a strategy's row, from the program and parameters armed, on a
//! [`Process`] of its own keyed by the row, greeted `taji-automation/1`, its
//! exits counted, its fifth in ten minutes off until [`ArmedRun::anew`]; each
//! turn off is told ([`ArmedRun::on_off`]) as an [`Off`]. Its every start reads the snapshot's program and
//! parameters, hashes both, and starts nothing where either is not what was
//! armed; between that hash and the program's exec a process running as you
//! can still change the laid file (S2's gap). It runs with no network, at
//! normal priority, reading its program alone and writing its row's state,
//! its `HOME`, `TMPDIR` and working directory; no `PATH`. Its log and pid
//! file are its plugin's `run/strategy-<h>.{log,pid}`, `<h>` the first 16
//! hex of its key's sha256.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock, Weak};

use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};
use taji_plugin::{ChildrenDecl, Manifest, Refusal};
use tokio::sync::{oneshot, watch};

use crate::ceiling::{self, Ceiling, Trees};
use crate::process::{self, Back, Built, Life, Process, Spec, Teller, Told, Unbuilt, lock};
use crate::proxy::Proxy;
use crate::sandbox::{Backend, Gate, Policy};
use crate::sidecar::{GRACE, working};
use crate::supervise::{
    Budget, Confine, End, Held, Log, NotStarted, Running, Slot, Start, pump_log,
};
#[cfg(target_os = "macos")]
use mirror::Mirror;

#[cfg(target_os = "macos")]
mod mirror;

/// A child's: a toolchain's run's, [`Ceiling::TOOL`] (decision 9).
pub const CHILD: Ceiling = Ceiling::TOOL;

/// The directory under a plugin's home its children's own lie in, outside
/// its `data`.
pub const ROOM: &str = "children";

/// A plugin's children's together: 8 GiB, the newest ended first past it.
pub const CHILDREN: u64 = 8 << 30;

/// The `why` of a child ended with the run that asked for it.
const PARENT_ENDED: &str = "parent ended";

/// The bytes `sun_path` holds, its NUL included.
#[cfg(target_os = "macos")]
const SUN_PATH: usize = 104;
#[cfg(not(target_os = "macos"))]
const SUN_PATH: usize = 108;

/// One process plugin's children.
pub struct Children {
    decl: ChildrenDecl,
    /// Its process's, with no relay.
    spec: Spec,
    gate: Arc<dyn Fn(bool) -> Gate + Send + Sync>,
    ceiling: Ceiling,
    total: u64,
    live: Mutex<Live>,
    /// How many children run.
    count: watch::Sender<usize>,
    /// Where each child's log, failed start and end past a ceiling are
    /// told, as [`Told::Program`] `child:<k>`: its process's health.
    teller: Teller,
}

#[derive(Default)]
struct Live {
    /// The last `<k>` given.
    last: u64,
    /// Each running child, by `<k>`: the newest last, one ending with the
    /// run that asked among them until it has ended.
    running: BTreeMap<u64, Kid>,
    /// Whether the total's sampler runs.
    sampling: bool,
}

struct Kid {
    pid: u32,
    end: End,
    /// Sent when the run that asked has ended; taken once sent.
    over: Option<oneshot::Sender<()>>,
    /// The total's sentence, where it ended this one.
    total: Arc<OnceLock<String>>,
}

/// A `child` ask's body, each path resolved.
struct Asked {
    argv: Vec<String>,
    /// Its `code/` entries.
    read: Vec<PathBuf>,
    /// What it holds of `data`.
    data: Data,
    env: Vec<(String, String)>,
    /// `net: "parent"`.
    net: bool,
}

/// What a child is granted of its plugin's `data`: all of it or none.
enum Data {
    None,
    Read,
    Write,
}

impl Children {
    /// The children `m`'s `[process.children]` lets its process ask for,
    /// `spec` its process's: each under `ceiling`, all of them under `total`
    /// bytes, by `gate`'s backend. `None` where it declares none.
    #[must_use]
    pub fn new(
        m: &Manifest,
        spec: &Spec,
        gate: Arc<dyn Fn(bool) -> Gate + Send + Sync>,
        ceiling: Ceiling,
        total: u64,
    ) -> Option<Arc<Self>> {
        let decl = m.process.as_ref()?.children.clone()?;
        Some(Arc::new(Self {
            decl,
            spec: Spec {
                relay: None,
                ..spec.clone()
            },
            gate,
            ceiling,
            total,
            live: Mutex::default(),
            count: watch::Sender::new(0),
            teller: Teller::default(),
        }))
    }

    /// `process`'s `child` asks answered here, its children ended at each
    /// end of its run, and what each tells told to its health.
    pub fn follow(self: &Arc<Self>, process: &Process) {
        let health = process.teller();
        self.teller.hear(move |told| health.tell(told));
        let me = self.clone();
        process
            .on_child(move |back, body, answered| Box::pin(me.clone().ask(back, body, answered)));
        let count = self.count.clone();
        process.on_stop(move || {
            let mut count = count.subscribe();
            Box::pin(async move {
                let _ = count.wait_for(|n| *n == 0).await;
            })
        });
        let me = self.clone();
        process.on_life(move |life| {
            if *life != Life::Started {
                me.parent_ended();
            }
        });
    }

    /// Every running child told its parent has ended, once; each holds its
    /// place until it has.
    fn parent_ended(&self) {
        for kid in lock(&self.live).running.values_mut() {
            if let Some(over) = kid.over.take() {
                let _ = over.send(());
            }
        }
    }

    /// A child started for `back`'s run as `body` asks: `{child, dir, sockets}`.
    async fn ask(
        self: Arc<Self>,
        back: Back,
        body: Value,
        answered: oneshot::Receiver<()>,
    ) -> Result<Value, Refusal> {
        if cfg!(windows) {
            return Err(Refusal::new(
                503,
                "sandbox",
                "a child starts on Windows once its sandbox's probe (P3) has run",
            ));
        }
        let spec = &self.spec;
        let spawn = |why: String| Refusal::new(500, "spawn", why);
        let data = process::made(&spec.home.join("data")).map_err(spawn)?;
        let asked = self.asked(&body, &data)?;
        let network = asked.net && !spec.hosts.is_empty();
        let backend = (self.gate)(network).map_err(|why| Refusal::new(503, "sandbox", why))?;
        let home = process::made(&spec.home).map_err(spawn)?;
        let k = {
            let mut live = lock(&self.live);
            self.room(&live)?;
            let children = home.join(ROOM);
            // One left by an earlier run of the kernel is not handed out again.
            while {
                live.last += 1;
                std::fs::symlink_metadata(children.join(live.last.to_string())).is_ok()
            } {}
            live.last
        };
        let name = k.to_string();
        let dir = working(&home, &[ROOM, &name]).map_err(spawn)?;
        let named = format!("../{ROOM}/{name}");
        #[cfg(target_os = "macos")]
        let (mut mirror, sockets) = (
            Mirror::made(&home, &name).map_err(spawn)?,
            format!("../tmp/{ROOM}/{name}"),
        );
        #[cfg(not(target_os = "macos"))]
        let sockets = named.clone();
        socket_room(&data.join(&sockets)).map_err(spawn)?;
        let file = process::made(&spec.home.join("run"))
            .map_err(spawn)?
            .join(format!("child-{k}"));
        let told = self.teller.program(format!("child:{k}"));
        let log = Arc::new(Log::telling(file.with_extension("log"), told));
        let proxy = if asked.net {
            process::proxied(spec, None, &log).await.map_err(spawn)?
        } else {
            None
        };
        let mut policy = process::policy(spec, proxy.as_ref()).map_err(spawn)?;
        let own = dir.to_string_lossy().into_owned();
        for (name, value) in &mut policy.env {
            if name == "HOME" || name == "TMPDIR" {
                value.clone_from(&own);
            }
        }
        policy.env.push(("PATH".into(), "/usr/bin:/bin".into()));
        policy.env.extend(asked.env);
        policy.read.extend(asked.read);
        policy.write = vec![dir.clone()];
        match asked.data {
            Data::None => {}
            Data::Read => policy.read.push(data),
            Data::Write => policy.write.push(data),
        }
        let start = Start {
            argv: asked.argv,
            cwd: dir,
            confine: Confine::sandboxed(backend, policy),
            ceiling: Some(self.ceiling),
            low: true,
        };
        let slot = Slot::telling(log.clone(), file.with_extension("pid"), Budget::Once, None);
        let (over, overs) = oneshot::channel();
        let total = Arc::new(OnceLock::new());
        let running = {
            let mut live = lock(&self.live);
            self.room(&live)?;
            // Its end has been told already, so nothing would end this one.
            if !back.current() {
                return Err(spawn(format!("{} exited before it started", spec.id)));
            }
            let mut running = slot.start(start).map_err(|not| match not {
                NotStarted::Spawn(why) | NotStarted::Held(Held::Off(why)) => spawn(why),
                NotStarted::Held(Held::Owed(_)) => spawn("a delay is owed".into()),
            })?;
            let stdout = std::mem::replace(&mut running.stdout, Box::new(std::io::empty()));
            pump_log(stdout, log.clone());
            #[cfg(target_os = "macos")]
            if let Some(group) = ceiling::group(sysinfo::Pid::from_u32(running.pid)) {
                mirror.watch(group, log.clone());
            }
            let kid = Kid {
                pid: running.pid,
                end: running.end.clone(),
                over: Some(over),
                total: total.clone(),
            };
            live.running.insert(k, kid);
            self.count.send_replace(live.running.len());
            if !live.sampling {
                live.sampling = true;
                sample(Arc::downgrade(&self), self.total);
            }
            running
        };
        let ended = Ended {
            k,
            running,
            overs,
            total,
            back,
            answered,
            log,
            _proxy: proxy,
            #[cfg(target_os = "macos")]
            mirror,
        };
        tokio::spawn(self.clone().ended(ended));
        Ok(json!({ "child": name, "dir": named, "sockets": sockets }))
    }

    /// `429 children` while `max` run.
    fn room(&self, live: &Live) -> Result<(), Refusal> {
        let max = self.decl.max;
        if live.running.len() < usize::try_from(max).unwrap_or(usize::MAX) {
            return Ok(());
        }
        Err(Refusal::new(
            429,
            "children",
            format!(
                "{} runs its [process.children] `max` of {max} children: ask again once one has ended",
                self.spec.id
            ),
        ))
    }

    /// `body` read and each path resolved, `data` its plugin's.
    ///
    /// # Errors
    /// `400 bad_ask` for a body of the wrong shape; `403 child` for a path
    /// or a name outside what its manifest grants.
    fn asked(&self, body: &Value, data: &Path) -> Result<Asked, Refusal> {
        let bad = |why: &str| Refusal::new(400, "bad_ask", format!("a child ask {why}"));
        let refused = |why: String| Refusal::new(403, "child", why);
        let Some(fields) = body.as_object() else {
            return Err(bad("is {argv, read, write, env, net}"));
        };
        if let Some(other) =
            (fields.keys()).find(|k| !["argv", "read", "write", "env", "net"].contains(&k.as_str()))
        {
            return Err(bad(&format!(
                "has no `{other}`: it is {{argv, read, write, env, net}}"
            )));
        }
        let strings = |key: &str| -> Result<Vec<&str>, Refusal> {
            match fields.get(key) {
                None => Ok(Vec::new()),
                Some(Value::Array(items)) => (items.iter())
                    .map(|item| {
                        item.as_str()
                            .ok_or_else(|| bad(&format!("`{key}` holds strings alone")))
                    })
                    .collect(),
                Some(_) => Err(bad(&format!("`{key}` is an array of strings"))),
            }
        };
        // Its path, and whether it lies under `data/`.
        let place = |what: &str, raw: &str, code: bool| -> Result<(PathBuf, bool), Refusal> {
            let (root, rel, under) = match (raw.strip_prefix("code/"), raw.strip_prefix("data/")) {
                (Some(rel), _) if code => (self.spec.code.as_path(), rel, "code/"),
                (_, Some(rel)) => (data, rel, "data/"),
                _ => {
                    let roots = if code { "code/ or data/" } else { "data/" };
                    return Err(refused(format!(
                        "a child's {what} is under {roots}: `{raw}` is not"
                    )));
                }
            };
            let path = crate::inside(root, rel, &format!("a child's {what} under {under}"))
                .map_err(refused)?;
            Ok((path, under == "data/"))
        };
        let argv = strings("argv")?;
        let Some((run0, rest)) = argv.split_first() else {
            return Err(bad("names its program in `argv`"));
        };
        let program = place("`argv[0]`", run0, true)?;
        let reads = (strings("read")?.into_iter())
            .map(|raw| place("`read`", raw, true))
            .collect::<Result<Vec<_>, _>>()?;
        let (mut read, mut granted) = (Vec::new(), Data::None);
        for (path, under) in std::iter::once(program.clone()).chain(reads) {
            if under {
                granted = Data::Read;
            } else {
                read.push(path);
            }
        }
        for raw in strings("write")? {
            place("`write`", raw, false)?;
            granted = Data::Write;
        }
        let env = match fields.get("env") {
            None => Vec::new(),
            Some(Value::Object(env)) => (env.iter())
                .map(|(name, value)| {
                    if !self.decl.env.contains(name) {
                        return Err(refused(format!(
                            "[process.children] `env` does not name `{name}`"
                        )));
                    }
                    let value = value
                        .as_str()
                        .ok_or_else(|| bad(&format!("sets `{name}` to a string")))?;
                    Ok((name.clone(), value.to_string()))
                })
                .collect::<Result<_, _>>()?,
            Some(_) => return Err(bad("sets `env` as an object of strings")),
        };
        let net = match fields.get("net").and_then(Value::as_str) {
            Some("parent") => true,
            Some("none") => false,
            _ => return Err(bad("names its `net`, \"parent\" or \"none\"")),
        };
        Ok(Asked {
            argv: std::iter::once(program.0.to_string_lossy().into_owned())
                .chain(rest.iter().map(|arg| (*arg).to_string()))
                .collect(),
            read,
            data: granted,
            env,
            net,
        })
    }

    /// Child `k`'s end: its own, or the total's, or with the run that asked;
    /// logged, and but for the last, called to that run.
    async fn ended(self: Arc<Self>, ended: Ended) {
        let Ended {
            k,
            mut running,
            overs,
            total,
            back,
            answered,
            log,
            _proxy,
            #[cfg(target_os = "macos")]
            mirror,
        } = ended;
        let own = tokio::select! {
            ended = running.ended() => Some(ended),
            _ = overs => None,
        };
        let (status, why) = match own {
            Some(ended) => match total.get() {
                // Its slot told its own breach; the total's is its plugin's.
                Some(total) => {
                    log.tell(Told::Exited {
                        status: ended.status.said.clone(),
                        breach: Some(total.clone()),
                    });
                    (ended.status, Some(total.clone()))
                }
                None => (ended.status, ended.breach),
            },
            None => (running.stop(GRACE).await.status, Some(PARENT_ENDED.into())),
        };
        {
            let mut live = lock(&self.live);
            live.running.remove(&k);
            self.count.send_replace(live.running.len());
        }
        #[cfg(target_os = "macos")]
        drop(mirror);
        log.line(&format!(
            "exited ({})",
            why.as_deref().unwrap_or(&status.said)
        ));
        log.tell(Told::Ended);
        if why.as_deref() == Some(PARENT_ENDED) {
            return;
        }
        let _ = answered.await;
        let told = json!({ "child": k.to_string(), "status": status.code, "why": why });
        if let Err(r) = back.call("ended", told).await {
            log.line(&format!(
                "its end not told: {} {}: {}",
                r.status, r.error, r.reason
            ));
        }
    }
}

/// A started child, as its end is waited on.
struct Ended {
    k: u64,
    running: Running,
    overs: oneshot::Receiver<()>,
    total: Arc<OnceLock<String>>,
    back: Back,
    answered: oneshot::Receiver<()>,
    log: Arc<Log>,
    /// Its way out, closed with it.
    _proxy: Option<Proxy>,
    /// Its sockets' mirror, removed at its end.
    #[cfg(target_os = "macos")]
    mirror: Mirror,
}

/// The children's trees sampled together each [`ceiling::SAMPLE`] while any
/// runs: past `total` bytes, the newest not yet ended by it is killed, the
/// total's sentence its `why`.
fn sample(children: Weak<Children>, total: u64) {
    std::thread::spawn(move || {
        let mut trees = Trees::new();
        loop {
            let Some(me) = children.upgrade() else { return };
            let roots: Vec<(u64, u32)> = {
                let mut live = lock(&me.live);
                if live.running.is_empty() {
                    live.sampling = false;
                    return;
                }
                (live.running.iter())
                    .filter(|(_, kid)| kid.total.get().is_none())
                    .map(|(k, kid)| (*k, kid.pid))
                    .collect()
            };
            if trees.footprint(roots.iter().map(|&(_, pid)| pid)) > total
                && let Some((newest, _)) = roots.last()
                && let Some(kid) = lock(&me.live).running.get(newest)
            {
                let _ = (kid.total).set(format!(
                    "ceiling: children's memory past {}",
                    ceiling::size(total)
                ));
                kid.end.kill();
            }
            drop(me);
            std::thread::sleep(ceiling::SAMPLE);
        }
    });
}

/// Where an armed child's program lies for its start.
#[derive(Debug, Clone)]
pub enum Laid {
    /// The kernel's snapshot copy, bound read-only and run where it lies.
    Copy(PathBuf),
}

/// What an armed child is started from: its row's snapshot and digests.
#[derive(Debug, Clone)]
pub struct ArmedStart {
    /// The row's key: its lane's, and its run files'.
    pub key: String,
    pub program: Laid,
    /// The program's sha256 as armed, lowercase hex.
    pub program_digest: String,
    /// The snapshot's `params.json`.
    pub params: PathBuf,
    /// Its sha256 as armed, lowercase hex.
    pub params_digest: String,
    /// The row's state directory: all it writes.
    pub state: PathBuf,
    /// What its tree may hold: the kernel's [`Ceiling::SIDECAR`].
    pub ceiling: Ceiling,
}

/// An armed child's lane: a [`Process`] keyed by its row, whose every
/// start hashes the snapshot again, so no restart skips the hash.
pub struct ArmedRun(Process);

/// Why an armed child's lane turned off ([`ArmedRun::on_off`]), with its
/// sentence, as its status reads it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Off {
    /// Its fifth counted exit in 10 minutes: off until [`ArmedRun::anew`].
    Exits(String),
    /// Its snapshot is not what was armed: nothing started.
    Changed(String),
    /// Its start failed otherwise: the spawn's or the sandbox's sentence.
    Unstarted(String),
}

impl ArmedRun {
    /// Its lane: its calls, asks, health and starts.
    #[must_use]
    pub fn process(&self) -> &Process {
        &self.0
    }

    /// Off no more, its counted exits and the delay it owes cleared: its
    /// next start runs. A run past its hello is left running.
    pub fn anew(&self) {
        self.0.anew();
    }

    /// `f` told each turn off but a stop's, after its life is told; one
    /// hearer, set once.
    pub fn on_off(&self, f: impl Fn(Off) + Send + Sync + 'static) {
        self.0.on_off(f);
    }
}

/// The armed child `start` names, of `plugin`'s, under `gate`'s backend.
/// It spawns nothing until its first start.
///
/// # Errors
/// `503 sandbox` on a shut gate, and on Windows until its sandbox's probe
/// (P3) has run; `500 spawn` where its run directory was not made.
pub fn armed(plugin: &Spec, gate: &Gate, start: ArmedStart) -> Result<ArmedRun, Refusal> {
    if cfg!(windows) {
        return Err(Refusal::new(
            503,
            "sandbox",
            "an armed child starts on Windows once its sandbox's probe (P3) has run",
        ));
    }
    if let Err(why) = gate {
        return Err(Refusal::new(503, "sandbox", why.clone()));
    }
    let run =
        process::made(&plugin.home.join("run")).map_err(|why| Refusal::new(500, "spawn", why))?;
    let named = hex(&Sha256::digest(start.key.as_bytes()));
    let files = run.join(format!("strategy-{}", &named[..16]));
    let spec = Spec {
        id: start.key.clone(),
        argv: Vec::new(),
        hosts: Vec::new(),
        relay: None,
        read: Vec::new(),
        env: Vec::new(),
        python: None,
        bun: None,
        ceiling: Some(start.ceiling),
        ..plugin.clone()
    };
    let built: Built = Arc::new(move |backend| start.built(backend));
    Ok(ArmedRun(Process::armed(spec, gate, &files, built)))
}

impl ArmedStart {
    /// This start under `backend`: the snapshot hashed now, and run only
    /// where both digests are the armed ones; its parameters, from the bytes
    /// hashed, for its hello's answer.
    fn built(&self, backend: Backend) -> Result<(Start, Map<String, Value>), Unbuilt> {
        let Laid::Copy(laid) = &self.program;
        // Resolved before the hash, so the path hashed is the one bound and run (seatbelt matches real paths).
        let program = process::real(laid).map_err(|e| format!("{}: {e}", laid.display()))?;
        let read =
            |path: &Path| std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()));
        let held = |what: &str, path: &Path, bytes: &[u8], armed: &str| {
            let got = hex(&Sha256::digest(bytes));
            if got == armed {
                return Ok(());
            }
            Err(Unbuilt {
                why: format!(
                    "its {what} changed after you armed it: {} hashes {got}, armed {armed}",
                    path.display()
                ),
                changed: true,
            })
        };
        held("program", laid, &read(&program)?, &self.program_digest)?;
        let params = read(&self.params)?;
        held("parameters", &self.params, &params, &self.params_digest)?;
        let params: Value = serde_json::from_slice(&params)
            .map_err(|e| format!("{}: {e}", self.params.display()))?;
        let state = process::made(&self.state)?;
        let own = state.to_string_lossy().into_owned();
        let mut env = vec![("HOME".into(), own.clone()), ("TMPDIR".into(), own)];
        if let Some(pin) = taji_plugin::clock::start() {
            env.push(("TAJI_CLOCK".into(), pin));
        }
        let policy = Policy {
            read: vec![program.clone()],
            write: vec![state.clone()],
            env,
            proxy: None,
        };
        let start = Start {
            argv: vec![program.to_string_lossy().into_owned()],
            cwd: state,
            confine: Confine::sandboxed(backend, policy),
            ceiling: Some(self.ceiling),
            low: false,
        };
        Ok((start, Map::from_iter([("params".into(), params)])))
    }
}

/// `bytes` as lowercase hex.
fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// `500 spawn` where a socket the child binds in `dir`, its name one byte,
/// would not fit `sun_path`: its parent connects to it by its whole path.
fn socket_room(dir: &Path) -> Result<(), String> {
    let at = dir.as_os_str().len() + 2;
    if at < SUN_PATH {
        return Ok(());
    }
    Err(format!(
        "{} is {} bytes: a socket in it, its name one byte, would be {at}, and a socket's path is under {SUN_PATH}",
        dir.display(),
        dir.as_os_str().len()
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_child_dir_too_long_for_a_socket_is_refused() {
        let at = |n: usize| PathBuf::from(format!("/{}", "a".repeat(n - 1)));
        assert_eq!(socket_room(&at(SUN_PATH - 3)), Ok(()));
        let long = at(SUN_PATH - 2);
        assert_eq!(
            socket_room(&long),
            Err(format!(
                "{} is {} bytes: a socket in it, its name one byte, would be {SUN_PATH}, and a socket's path is under {SUN_PATH}",
                long.display(),
                SUN_PATH - 2
            ))
        );
    }
}
