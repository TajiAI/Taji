//! What an unused written plugin gives back while the kernel is quiet: its
//! `<state dir>/plugins/<id>/run/`, which its next run makes again, after
//! [`Policy::reap_idle`], and its process, which its next call starts again,
//! after [`Policy::idle_stop`]. Its versions, its record in `plugins.json`
//! and all else in its directory stay (I7).
//!
//! The loop's poll asks [`Reaper::due`] and hands a [`Sweep`] to a blocking
//! thread, never on a boot that keeps no Desk (S1), nor at an answer's
//! eviction. A plugin is in use while its id is anywhere in what the loop
//! holds ([`Sweep::named`]), another plugin's manifest, a file kept under the
//! Desks or beside them, its own recorded chains or the vault: a match inside
//! a longer word counts, and so does whatever cannot be read. An approval is
//! held by the wire alone, so one parked or settled holds every sweep for
//! [`APPROVAL_LIFE`].

use std::collections::BTreeMap;
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

use taji_plugin::Manifest;
use taji_trading::ModelEvent;
use tokio::sync::broadcast::{Receiver, error::TryRecvError};

use crate::install::{Installed, lock, removed};
use crate::wire::approvals::APPROVAL_LIFE;
use crate::wire::ws::{Stamped, Stamper};

/// Between two sweeps.
const EVERY: Duration = Duration::from_secs(60);
/// The file in a `run/` whose modified time is when its plugin was last in use.
const STAMP: &str = "used";
/// How far [`STAMP`] may trail the use it marks, so a plugin in use costs one write an hour.
const TRAILS: Duration = Duration::from_secs(60 * 60);

/// How long a written plugin goes unused before it gives back what.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Policy {
    /// Its `run/`.
    pub(crate) reap_idle: Duration,
    /// Its process.
    pub(crate) idle_stop: Duration,
}

impl Default for Policy {
    fn default() -> Self {
        Self {
            reap_idle: Duration::from_secs(7 * 24 * 60 * 60),
            idle_stop: Duration::from_secs(15 * 60),
        }
    }
}

/// When to sweep, and when each plugin was last found in use.
pub(crate) struct Reaper {
    policy: Policy,
    changes: Receiver<Stamped>,
    /// When an approval was last parked or settled.
    approvals: Option<SystemTime>,
    swept: Option<SystemTime>,
    /// By id; a sweep holds it, so one runs at a time.
    used: Arc<Mutex<BTreeMap<String, SystemTime>>>,
}

impl Reaper {
    pub(crate) fn new(policy: Policy, changes: &Stamper) -> Self {
        Self {
            policy,
            changes: changes.subscribe(),
            approvals: None,
            swept: None,
            used: Arc::default(),
        }
    }

    /// Whether to sweep at `now`; every poll asks, `quiet` or not.
    pub(crate) fn due(&mut self, now: SystemTime, quiet: bool) -> bool {
        loop {
            match self.changes.try_recv() {
                Ok(Stamped(_, ModelEvent::Changed { path })) if path == "approvals" => {
                    self.approvals = Some(now);
                }
                Ok(_) => {}
                // One of those missed may have been an approval's.
                Err(TryRecvError::Lagged(_)) => self.approvals = Some(now),
                Err(TryRecvError::Empty | TryRecvError::Closed) => break,
            }
        }
        let life = Duration::from_secs(APPROVAL_LIFE.unsigned_abs());
        let past = |at: Option<SystemTime>, span| at.is_none_or(|at| age(now, at) >= span);
        let due = quiet
            && past(self.approvals, life)
            && past(self.swept, EVERY)
            && self.used.try_lock().is_ok();
        if due {
            self.swept = Some(now);
        }
        due
    }

    /// The sweep of `installed` at `now`, `desks` the Desks' directory.
    pub(crate) fn sweep(
        &self,
        installed: Arc<Installed>,
        desks: PathBuf,
        named: String,
        now: SystemTime,
    ) -> Sweep {
        Sweep {
            installed,
            desks,
            named,
            now,
            policy: self.policy,
            used: self.used.clone(),
        }
    }
}

/// One pass over the written plugins.
pub(crate) struct Sweep {
    installed: Arc<Installed>,
    desks: PathBuf,
    /// The text of what the loop holds that may name a plugin: every Desk's
    /// layouts and answers, the running studies, the drafts and what your
    /// agent read for them.
    named: String,
    now: SystemTime,
    policy: Policy,
    used: Arc<Mutex<BTreeMap<String, SystemTime>>>,
}

impl Sweep {
    /// Blocking.
    pub(crate) fn run(&self) {
        let mut used = lock(&self.used);
        let manifests = self.installed.registry.manifests();
        for id in self.installed.written_ids() {
            let home = self.home(&id);
            if self.held(&id, &manifests) {
                self.touch(&mut used, id, &home);
                continue;
            }
            let run = home.join("run");
            let ran = std::fs::symlink_metadata(&run).is_ok_and(|m| m.is_dir());
            let up = (self.installed.registry.process(&id)).filter(taji_host::Process::up);
            // A `run/` never stamped may have been in use since its last log line.
            if ran && !run.join(STAMP).exists() {
                self.touch(&mut used, id, &home);
                continue;
            }
            let idle = age(self.now, last_used(&home, used.get(&id).copied()));
            let due = match &up {
                Some(process) => {
                    idle >= self.policy.idle_stop
                        && !process.reading()
                        && self.stoppable(&id, &manifests)
                }
                None => ran && idle >= self.policy.reap_idle + TRAILS,
            };
            if !due {
                continue;
            }
            match self.kept(&id) {
                Ok(false) => {}
                Ok(true) => {
                    self.touch(&mut used, id, &home);
                    continue;
                }
                Err(e) => {
                    log::warn!("plugin {id}: left as it is, what may use it is unread: {e}");
                    self.touch(&mut used, id, &home);
                    continue;
                }
            }
            let Some(_act) = self.installed.try_busy(&id) else {
                continue;
            };
            match up {
                Some(process) => {
                    crate::block_on(process.recycle());
                    log::info!("plugin {id}: stopped, unused; its next call starts it");
                }
                None => match reap(&home) {
                    Ok(()) => log::info!("plugin {id}: removed its run/, unused"),
                    Err(e) => log::warn!("plugin {id}: its run/ is not removed: {e}"),
                },
            }
        }
    }

    fn home(&self, id: &str) -> PathBuf {
        self.installed.host.state.join("plugins").join(id)
    }

    /// Whether the loop or another plugin's manifest names `id`.
    fn held(&self, id: &str, manifests: &[Manifest]) -> bool {
        self.named.contains(id)
            || (manifests.iter()).any(|m| m.id != id && format!("{m:?}").contains(id))
    }

    /// Whether nothing `id`'s process pushes unasked would be lost with it:
    /// its live feeds' subs and its nodes' readers are not to be seen here.
    fn stoppable(&self, id: &str, manifests: &[Manifest]) -> bool {
        let busy = format!("{id}: ");
        !self.installed.registry.boots(id)
            && (manifests.iter().find(|m| m.id == id)).is_some_and(|m| {
                let mut reads = m.sources.iter().flat_map(|s| s.reads.iter().flatten());
                m.nodes.is_empty() && !reads.any(|r| r.span == "live")
            })
            && !(self.installed.registry.busy().iter()).any(|item| item.starts_with(&busy))
    }

    /// Whether anything on disk holds `id`: a Desk's files, the state dir's
    /// that name plugins, the chains it asked the recorder to hold, the vault.
    ///
    /// # Errors
    /// What could not be read.
    fn kept(&self, id: &str) -> io::Result<bool> {
        crate::behind::flush();
        let state = &self.installed.host.state;
        for file in ["agent-proposals.json", "settings.json", "prefer.json"] {
            if names(&state.join(file), id)? {
                return Ok(true);
            }
        }
        let chains = read(&self.home(id).join("record.json"))?;
        if !matches!(chains.trim_ascii(), b"" | b"[]") {
            return Ok(true);
        }
        let vault = taji_secrets::VaultHandle::open(state).map_err(io::Error::other)?;
        if taji_secrets::ProviderId::new(id).is_ok_and(|p| vault.present(&p)) {
            return Ok(true);
        }
        names(&self.desks, id)
    }

    /// `id` in use now, stamped in its `run/` where it has one.
    fn touch(&self, used: &mut BTreeMap<String, SystemTime>, id: String, home: &Path) {
        used.insert(id, self.now);
        let stamp = home.join("run").join(STAMP);
        let fresh = modified(&stamp).is_some_and(|at| age(self.now, at) < TRAILS);
        if !fresh && let Ok(file) = std::fs::File::create(stamp) {
            let _ = file.set_modified(self.now);
        }
    }
}

/// How long before `now` `at` was; zero for one after it.
fn age(now: SystemTime, at: SystemTime) -> Duration {
    now.duration_since(at).unwrap_or_default()
}

fn modified(path: &Path) -> Option<SystemTime> {
    std::fs::symlink_metadata(path).ok()?.modified().ok()
}

/// The latest of `used` and what `home` shows: a write or a start (itself), a
/// read answered (`served/`), a run or a [`STAMP`] (`run/` and its files).
fn last_used(home: &Path, used: Option<SystemTime>) -> SystemTime {
    let run = home.join("run");
    let files = (std::fs::read_dir(&run).into_iter().flatten().flatten()).map(|e| e.path());
    ([home.to_path_buf(), home.join("served"), run.clone()].into_iter())
        .chain(files)
        .filter_map(|path| modified(&path))
        .chain(used)
        .max()
        .unwrap_or(SystemTime::UNIX_EPOCH)
}

/// `path`'s bytes; none where it is absent.
fn read(path: &Path) -> io::Result<Vec<u8>> {
    match std::fs::read(path) {
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(Vec::new()),
        read => read,
    }
}

/// Whether `path`, or any file under it but a Desk's `documents/`, holds
/// `id`; a link, never followed, counts as holding it.
fn names(path: &Path, id: &str) -> io::Result<bool> {
    let kind = match std::fs::symlink_metadata(path) {
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(false),
        meta => meta?.file_type(),
    };
    if kind.is_symlink() {
        return Ok(true);
    }
    if !kind.is_dir() {
        return Ok(String::from_utf8_lossy(&read(path)?).contains(id));
    }
    let entries = match std::fs::read_dir(path) {
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(false),
        entries => entries?,
    };
    for entry in entries {
        let entry = entry?;
        if entry.file_name() != "documents" && names(&entry.path(), id)? {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Removes `home`'s `run/`, renamed first to a name a boot clears, so a crash
/// leaves no half of one.
fn reap(home: &Path) -> io::Result<()> {
    let gone = home.join(format!("check-{}", taji_types::ids::mint("check").simple()));
    std::fs::rename(home.join("run"), &gone)?;
    removed(&gone)
}

#[cfg(test)]
mod tests {
    use serde_json::json;
    use taji_pane_layout::{Desk, PaneLayout, persist};

    use super::*;
    use crate::written::{File, Files};

    const DAY: Duration = Duration::from_secs(24 * 60 * 60);

    /// A state dir whose record holds `mine` alone, at version 1, its
    /// process never started, and its `run/` holding a log.
    struct Laid {
        state: tempfile::TempDir,
        installed: Arc<Installed>,
        changes: Stamper,
        reaper: Reaper,
        /// When it was laid, by the disk's stamp, which no test clock moves; every sweep is told its own `now` after it.
        at: SystemTime,
    }

    impl Laid {
        fn new() -> Self {
            let state = tempfile::tempdir().unwrap();
            let installed = Installed::idle(state.path());
            let file = |path: &str, text: &str| File {
                path: path.into(),
                text: text.into(),
            };
            let files = Files::parse(vec![
                file(
                    "taji-plugin.toml",
                    "id = \"mine\"\nname = \"Mine\"\nversion = \"0.1.0\"\ntaji = \">=0.4, <0.5\"\n\n[process]\nrun = [\"main.py\"]\n",
                ),
                file("main.py", "print(1)\n"),
            ])
            .unwrap();
            let m = Manifest::try_parse(files.manifest()).unwrap();
            let n = installed.store("mine", &files, &m, "a note", None).unwrap();
            assert_eq!(n, 1);
            let changes = Stamper::booted();
            let reaper = Reaper::new(Policy::default(), &changes);
            let mut laid = Self {
                state,
                installed,
                changes,
                reaper,
                at: SystemTime::UNIX_EPOCH,
            };
            std::fs::create_dir_all(laid.run()).unwrap();
            std::fs::write(laid.run().join("tsc.log"), "started pid 41\n").unwrap();
            laid.at = modified(&laid.run().join("tsc.log")).unwrap();
            std::fs::create_dir_all(laid.desks()).unwrap();
            laid
        }

        fn home(&self) -> PathBuf {
            self.state.path().join("plugins/mine")
        }

        fn run(&self) -> PathBuf {
            self.home().join("run")
        }

        fn desks(&self) -> PathBuf {
            self.state.path().join("desks")
        }

        /// A sweep `after` it was laid, the loop holding `named`.
        fn sweep(&self, after: Duration, named: &str) {
            (self.reaper)
                .sweep(
                    self.installed.clone(),
                    self.desks(),
                    named.into(),
                    self.at + after,
                )
                .run();
        }

        /// `named` held at the eighth day keeps `run/`, and seven days from then.
        fn held_by(&self, named: &str, what: &str) {
            self.sweep(Duration::ZERO, "");
            self.sweep(8 * DAY, named);
            assert!(self.run().is_dir(), "{what} keeps it");
            self.sweep(14 * DAY, "");
            assert!(self.run().is_dir(), "{what} was let go six days ago");
            self.sweep(16 * DAY, "");
            assert!(!self.run().exists(), "{what} was let go eight days ago");
        }
    }

    /// Each file under `dir`, by path, and its bytes.
    fn bytes(dir: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
        let mut out = BTreeMap::new();
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                out.extend(bytes(&path));
            } else {
                out.insert(path.clone(), std::fs::read(&path).unwrap());
            }
        }
        out
    }

    /// What the loop holds of `desk`, as it gives it to a sweep.
    fn text(desk: &Desk) -> String {
        serde_json::to_string(&persist::capture(desk)).unwrap()
    }

    fn pane() -> persist::PaneKindRecord {
        persist::PaneKindRecord::Plugin("mine.pane".into())
    }

    #[test]
    fn an_unused_run_goes_and_its_versions_and_record_stay_byte_for_byte() {
        let laid = Laid::new();
        let kept = |laid: &Laid| {
            (
                bytes(&laid.home().join("1")),
                std::fs::read(laid.state.path().join("plugins.json")).unwrap(),
            )
        };
        let before = kept(&laid);
        assert!(!before.0.is_empty(), "version 1 has files");
        laid.sweep(Duration::ZERO, "");
        laid.sweep(8 * DAY, "");
        assert!(!laid.run().exists(), "eight days unused");
        assert_eq!(kept(&laid), before);
        let left: Vec<_> = (std::fs::read_dir(laid.home()).unwrap())
            .map(|e| e.unwrap().file_name())
            .collect();
        assert_eq!(left, ["1"], "nothing of the removal is left");
    }

    #[test]
    fn a_run_used_within_the_week_stays() {
        let laid = Laid::new();
        laid.sweep(Duration::ZERO, "");
        laid.sweep(7 * DAY - Duration::from_secs(60), "");
        assert!(laid.run().is_dir());
    }

    /// How long it went unused before its first sweep nobody recorded.
    #[test]
    fn a_run_never_stamped_is_stamped_and_not_removed() {
        let laid = Laid::new();
        laid.sweep(30 * DAY, "");
        assert!(laid.run().join(STAMP).is_file());
        laid.sweep(36 * DAY, "");
        assert!(laid.run().is_dir(), "six days since the stamp");
    }

    #[test]
    fn the_stamp_outlives_the_kernel() {
        let mut laid = Laid::new();
        laid.sweep(Duration::ZERO, "");
        laid.sweep(5 * DAY, &json!({ "kind": "mine.pane" }).to_string());
        laid.reaper = Reaper::new(Policy::default(), &laid.changes);
        laid.sweep(8 * DAY, "");
        assert!(
            laid.run().is_dir(),
            "in use three days ago, before the boot"
        );
    }

    /// A read answered rewrites a file of its `served/`.
    #[cfg(unix)]
    #[test]
    fn a_read_answered_within_the_week_keeps_it() {
        let laid = Laid::new();
        laid.sweep(Duration::ZERO, "");
        let served = laid.home().join("served");
        std::fs::create_dir_all(&served).unwrap();
        (std::fs::File::open(&served).unwrap())
            .set_modified(laid.at + 5 * DAY)
            .unwrap();
        laid.sweep(8 * DAY, "");
        assert!(laid.run().is_dir());
    }

    #[test]
    fn a_pane_of_the_active_layout_keeps_it() {
        let mut desks = crate::fake::stack_with_pane("equity:AAPL").0;
        let id = desks.all()[0].id;
        let desk = desks.get_mut(id).unwrap();
        let mut record = persist::capture(desk);
        let mut pane = persist::PaneRecord::of_kind(1, pane());
        pane.symbol = None;
        record.1.panes = vec![pane];
        let named = serde_json::to_string(&record).unwrap();
        Laid::new().held_by(&named, "the active layout");
    }

    #[test]
    fn a_pane_of_a_shelved_layout_keeps_it() {
        let mut desk = Desk::new(PaneLayout::create());
        let mut shelf = persist::capture_shelf(&desk);
        shelf.panes = vec![persist::PaneRecord::of_kind(1, pane())];
        desk.layouts.push(persist::LayoutSlot {
            id: 2,
            name: "shelved".into(),
            shelved: Some(shelf),
        });
        Laid::new().held_by(&text(&desk), "a shelved layout");
    }

    /// An open answer keeps it, and its eviction by newer ones removes nothing.
    #[test]
    fn an_answer_keeps_it_and_its_eviction_does_not_reap_it() {
        let mut desks = crate::fake::stack_with_pane("equity:AAPL").0;
        let id = desks.all()[0].id;
        let mut answer = |kind| {
            desks
                .answer_add(id, kind, json!({}), None, None, 1)
                .unwrap();
            text(&desks.all()[0])
        };
        let open = answer(pane());
        assert!(open.contains("mine.pane"));
        let mut evicted = String::new();
        for _ in 0..taji_pane_layout::answers::HELD {
            evicted = answer(persist::PaneKindRecord::News);
        }
        assert!(!evicted.contains("mine.pane"), "evicted");
        let laid = Laid::new();
        laid.sweep(Duration::ZERO, "");
        laid.sweep(8 * DAY, &open);
        laid.sweep(8 * DAY + EVERY, &evicted);
        assert!(laid.run().is_dir(), "the eviction reaps nothing");
    }

    /// Each file that names it, kept on disk alone.
    #[test]
    fn a_file_naming_it_keeps_it() {
        for (file, text) in [
            (
                "desks/one/layout.json",
                r#"{"panes":[{"kind":"mine.pane"}]}"#,
            ),
            ("desks/one/studies/s1.json", r#"{"needs":["mine.level"]}"#),
            ("desks/one/tables/t.json", r#"{"columns":["mine.level"]}"#),
            ("agent-proposals.json", r#"{"sim":[{"name":"mine@1"}]}"#),
            ("settings.json", r#"{"alert":"mine.level"}"#),
            ("prefer.json", r#"{"data":["mine"]}"#),
            ("plugins/mine/record.json", r#"["equity:AAPL"]"#),
        ] {
            let laid = Laid::new();
            laid.sweep(Duration::ZERO, "");
            let at = laid.state.path().join(file);
            std::fs::create_dir_all(at.parent().unwrap()).unwrap();
            std::fs::write(&at, text).unwrap();
            laid.sweep(8 * DAY, "");
            assert!(laid.run().is_dir(), "{file} keeps it");
            std::fs::remove_file(&at).unwrap();
            laid.sweep(16 * DAY, "");
            assert!(!laid.run().exists(), "{file} gone, it goes");
        }
    }

    #[test]
    fn a_vault_record_keeps_it() {
        let laid = Laid::new();
        laid.sweep(Duration::ZERO, "");
        let vault = taji_secrets::VaultHandle::open(laid.state.path())
            .and_then(|h| h.unlock(&taji_secrets::SecretBytes::from_slice(b"reaper-test-pass")))
            .expect("a test vault opens");
        let id = taji_secrets::ProviderId::new("mine").unwrap();
        vault
            .store(&id, &taji_secrets::SecretBytes::from_slice(b"secret"))
            .expect("stored");
        laid.sweep(8 * DAY, "");
        assert!(laid.run().is_dir());
    }

    /// A vault that does not parse may hold its record.
    #[test]
    fn what_cannot_be_read_keeps_it() {
        let laid = Laid::new();
        laid.sweep(Duration::ZERO, "");
        std::fs::create_dir_all(laid.state.path().join("secrets")).unwrap();
        std::fs::write(laid.state.path().join("secrets/vault.taji"), "torn").unwrap();
        laid.sweep(8 * DAY, "");
        assert!(laid.run().is_dir());
    }

    #[cfg(unix)]
    #[test]
    fn a_link_among_the_desks_keeps_it() {
        let laid = Laid::new();
        laid.sweep(Duration::ZERO, "");
        std::os::unix::fs::symlink("/nowhere", laid.desks().join("moved")).unwrap();
        laid.sweep(8 * DAY, "");
        assert!(laid.run().is_dir());
    }

    #[test]
    fn an_act_on_it_keeps_it() {
        let laid = Laid::new();
        laid.sweep(Duration::ZERO, "");
        let act = laid.installed.try_busy("mine").unwrap();
        laid.sweep(8 * DAY, "");
        assert!(laid.run().is_dir());
        drop(act);
        laid.sweep(8 * DAY, "");
        assert!(!laid.run().exists());
    }

    /// Only the ids a record holds as written are looked at.
    #[test]
    fn a_directory_no_written_record_names_is_left() {
        let laid = Laid::new();
        let run = laid.state.path().join("plugins/other/run");
        std::fs::create_dir_all(&run).unwrap();
        laid.sweep(Duration::ZERO, "");
        laid.sweep(30 * DAY, "");
        assert!(run.is_dir());
    }

    /// What its process pushes unasked, a live feed's rows or its nodes, is
    /// lost with it; history alone is read again.
    #[test]
    fn a_live_feed_or_a_node_keeps_its_process() {
        let laid = Laid::new();
        let sweep =
            (laid.reaper).sweep(laid.installed.clone(), laid.desks(), String::new(), laid.at);
        let source = |span: &str| {
            format!(
                "[[sources]]\nid = \"mine\"\nreads = [{{ class = \"index\", product = \"quotes\", {span} }}]\n"
            )
        };
        let node = "[[kernel.nodes]]\npath = \"mine\"\ndescription = \"Its node.\"\n";
        for (declares, stops) in [
            (String::new(), true),
            (source("span = \"history\""), true),
            (source("span = \"live\", delay_s = 0"), false),
            (node.into(), false),
        ] {
            let m = Manifest::try_parse(&format!(
                "id = \"mine\"\nname = \"Mine\"\nversion = \"0.1.0\"\ntaji = \">=0.4, <0.5\"\n\n[process]\nrun = [\"main.py\"]\n\n{declares}"
            ))
            .unwrap_or_else(|why| panic!("{declares}: {why}"));
            assert_eq!(sweep.stoppable("mine", &[m]), stops, "{declares}");
        }
    }

    #[test]
    fn a_sweep_is_due_once_a_minute_while_quiet() {
        let mut laid = Laid::new();
        assert!(!laid.reaper.due(laid.at, false), "not quiet");
        assert!(laid.reaper.due(laid.at, true));
        assert!(!laid.reaper.due(laid.at + EVERY / 2, true));
        assert!(laid.reaper.due(laid.at + EVERY, true));
    }

    /// The frame is heard at a poll that is not quiet too.
    #[test]
    fn a_pending_approval_holds_every_sweep_for_its_life() {
        let mut laid = Laid::new();
        let changed = |path: &str| ModelEvent::Changed { path: path.into() };
        laid.changes.send(changed("approvals"));
        laid.changes.send(changed("desk/x/layout"));
        assert!(!laid.reaper.due(laid.at, false));
        let life = Duration::from_secs(APPROVAL_LIFE.unsigned_abs());
        assert!(!laid.reaper.due(laid.at + life - EVERY, true));
        assert!(laid.reaper.due(laid.at + life, true));
    }

    #[test]
    fn frames_missed_hold_it_as_an_approval_does() {
        let mut laid = Laid::new();
        for _ in 0..10_000 {
            laid.changes.send(ModelEvent::Changed { path: "x".into() });
        }
        assert!(!laid.reaper.due(laid.at, true));
    }

    /// Its process, run by Bun, on a real host.
    #[cfg(unix)]
    mod heavy_process {
        use super::*;
        use crate::install::tests::Rig;
        use crate::written::tests::heavy_routes::{plugin, stored};

        fn swept(rig: &Rig, reaper: &Reaper, after: Duration, named: &str) {
            let now = modified(&rig.state().join("plugins/mine")).unwrap() + after;
            let desks = rig.state().join("desks");
            (reaper.sweep(rig.installed.clone(), desks, named.into(), now)).run();
        }

        fn up(rig: &Rig) -> bool {
            rig.registry.process("mine").expect("seated").up()
        }

        #[test]
        fn an_unused_process_stops_and_its_next_call_starts_it() {
            let rig = Rig::new();
            stored(&rig, "mine", plugin("mine", ""));
            assert!(up(&rig), "its seat started it");
            let reaper = Reaper::new(Policy::default(), &Stamper::booted());
            let quarter = Policy::default().idle_stop;
            swept(&rig, &reaper, Duration::ZERO, "");
            swept(&rig, &reaper, quarter / 2, "");
            assert!(up(&rig), "used within the quarter hour");
            swept(&rig, &reaper, 2 * quarter, "mine.pane");
            assert!(up(&rig), "a pane shows it");
            swept(&rig, &reaper, 4 * quarter, "");
            assert!(!up(&rig), "a half hour unused");
            let process = rig.registry.process("mine").unwrap();
            // Whatever it answers, the call reached a run.
            let _ = rig.rt.block_on(process.call("read", json!({})));
            assert!(up(&rig), "its next call starts it");
        }

        /// One whose node the kernel reads is never stopped.
        #[test]
        fn an_unused_process_with_a_node_is_not_stopped() {
            let rig = Rig::new();
            let node = "[[kernel.nodes]]\npath = \"mine\"\ndescription = \"Its node.\"\n";
            stored(&rig, "mine", plugin("mine", node));
            let reaper = Reaper::new(Policy::default(), &Stamper::booted());
            swept(&rig, &reaper, Duration::ZERO, "");
            swept(&rig, &reaper, 2 * Policy::default().idle_stop, "");
            assert!(up(&rig));
        }

        /// One answering a read is stopped only once that read has ended.
        #[test]
        fn a_process_with_a_read_open_is_not_stopped() {
            let rig = Rig::new();
            let mut files = plugin("mine", "");
            let main = files.iter_mut().find(|f| f.path == "main.ts").unwrap();
            let never = (main.text).replace("async () => [row]", "() => new Promise(() => {})");
            assert_ne!(main.text, never);
            main.text = never;
            stored(&rig, "mine", files);
            let reaper = Reaper::new(Policy::default(), &Stamper::booted());
            swept(&rig, &reaper, Duration::ZERO, "");
            let process = rig.registry.process("mine").unwrap();
            let asked = process.clone();
            let open = (rig.rt)
                .spawn(async move { asked.call("read", json!({ "product": "mine.level" })).await });
            taji_types::testing::until("the read is open", || process.reading());
            swept(&rig, &reaper, 2 * Policy::default().idle_stop, "");
            assert!(up(&rig), "a read is open");
            open.abort();
            taji_types::testing::until("the read has ended", || !process.reading());
            swept(&rig, &reaper, 2 * Policy::default().idle_stop, "");
            assert!(!up(&rig), "no read is open");
        }

        /// A running process keeps its `run/`, however long unused: the sweep stops it alone.
        #[test]
        fn a_running_process_keeps_its_run() {
            let rig = Rig::new();
            stored(&rig, "mine", plugin("mine", ""));
            let run = rig.state().join("plugins/mine/run");
            std::fs::create_dir_all(&run).unwrap();
            let reaper = Reaper::new(Policy::default(), &Stamper::booted());
            swept(&rig, &reaper, Duration::ZERO, "");
            swept(&rig, &reaper, 30 * DAY, "");
            assert!(!up(&rig) && run.is_dir());
        }
    }
}
