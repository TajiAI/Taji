//! The strategies' list, the arm verb and its form on a booted kernel with
//! no proposal: an empty list, and the refusals that answer before a
//! proposal is found; a plugin's live opt-in, which no plugin here can take.
//! Then the strategy gate's rows (G1, `scripts/strategy_gate.sh`): an
//! installed plugin's rows proposed, armed, run, halted, crashed and tampered
//! with, which only a package installed from a signed registry, under an
//! unlocked vault, can show.

// On Windows an armed child is refused, so most of what the rows' tests share lies unused.
#![cfg_attr(windows, allow(dead_code, unused_imports))]

use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use super::kernel::{self, Kernel};
use super::{boot, boot_with, example};

pub const COVERS: &[(&str, fn())] = &[
    ("/read/strategies", none_listed),
    ("strategies/{desk}/{id}/{name}/arm", no_proposal),
    ("strategies/{desk}/{id}/{name}/disarm", none_armed),
    ("strategies/{desk}/{id}/{name}/halt", none_armed),
    ("strategies/{desk}/{id}/{name}/resume", none_armed),
    ("plugins/live", no_live_opt_in),
];

const DIGEST: &str =
    r#"{"digest":"0000000000000000000000000000000000000000000000000000000000000000"}"#;

/// The active Desk's id.
fn desk(kernel: &Kernel) -> String {
    let (code, desks) = kernel.json("GET", "/read/desks", "");
    assert_eq!(code, 200, "{desks}");
    let desks = desks.as_array().unwrap();
    let active = desks.iter().find(|d| d["active"] == true).unwrap();
    active["id"].as_str().unwrap().to_string()
}

/// `code` and its `error` word, asserted to be `want`.
fn refused(said: (u16, Value), want: (u16, &str), what: &str) {
    assert_eq!(
        (said.0, said.1["error"].as_str()),
        (want.0, Some(want.1)),
        "{what}: {}",
        said.1
    );
}

/// With nothing proposed or armed, the list is empty to the person and the
/// agent alike, and each `link` account lists none and sets nothing aside.
#[test]
fn none_listed() {
    let mut kernel = boot();
    let read = |kernel: &Kernel| {
        let (code, listed) = kernel.json("GET", "/read/strategies", "");
        assert_eq!((code, &listed), (200, &serde_json::json!({"rows": []})));
    };
    read(&kernel);
    let agent = kernel.rest_agent_token();
    kernel.rest_holding(&agent, |kernel| read(kernel));
    let (code, link) = kernel.json("GET", "/read/link", "");
    assert_eq!(code, 200, "{link}");
    let accounts = link["accounts"].as_array().unwrap();
    assert!(!accounts.is_empty(), "{link}");
    for account in accounts {
        assert_eq!(account["strategies"], serde_json::json!([]), "{account}");
        assert_eq!(account["allocated_usd"], "0", "{account}");
    }
}

/// With nothing proposed, `hello`'s `trend` on the active Desk has no form
/// and no arm (404 `proposal`), whatever the digest; a name off the pattern
/// is 400 `bad_ask` before anything is looked up; the agent, which may arm,
/// hears the same 404 on the form and the arm.
#[test]
fn no_proposal() {
    let mut kernel = boot();
    let desk = desk(&kernel);
    let at = |name: &str| format!("strategies/{desk}/hello/{name}/arm");
    let (form, arm) = (
        format!("/read/{}", at("trend")),
        format!("/verb/{}", at("trend")),
    );
    refused(kernel.json("GET", &form, ""), (404, "proposal"), "form");
    refused(kernel.json("POST", &arm, DIGEST), (404, "proposal"), "arm");
    refused(
        kernel.json("GET", &format!("/read/{}", at("Trend")), ""),
        (400, "bad_ask"),
        "form off the pattern",
    );
    refused(
        kernel.json("POST", &format!("/verb/{}", at("Trend")), DIGEST),
        (400, "bad_ask"),
        "arm off the pattern",
    );
    let agent = kernel.rest_agent_token();
    kernel.rest_holding(&agent, |kernel| {
        refused(
            kernel.json("GET", &form, ""),
            (404, "proposal"),
            "agent's form",
        );
        refused(
            kernel.json("POST", &arm, DIGEST),
            (404, "proposal"),
            "agent's arm",
        );
    });
}

/// With nothing armed, `hello`'s `trend` on the active Desk has nothing to
/// halt, disarm or resume (404 `not_found`); a name off the pattern is 400
/// `bad_ask`; the agent may halt, disarm and resume, so hears that 404.
#[test]
fn none_armed() {
    let mut kernel = boot();
    let desk = desk(&kernel);
    let at = |name: &str, verb: &str| format!("/verb/strategies/{desk}/hello/{name}/{verb}");
    for verb in ["halt", "disarm", "resume"] {
        refused(
            kernel.json("POST", &at("trend", verb), "{}"),
            (404, "not_found"),
            verb,
        );
        refused(
            kernel.json("POST", &at("Trend", verb), "{}"),
            (400, "bad_ask"),
            &format!("{verb} off the pattern"),
        );
    }
    let agent = kernel.rest_agent_token();
    kernel.rest_holding(&agent, |kernel| {
        for verb in ["halt", "disarm", "resume"] {
            refused(
                kernel.json("POST", &at("trend", verb), "{}"),
                (404, "not_found"),
                &format!("agent's {verb}"),
            );
        }
    });
}

/// No plugin here is installed from Taji's registry, so none is opted in to
/// trade live: `hello`'s form is 409 `not_installed`, its row reads `live`
/// false, a set is 403 `hand` but on the by-hand sheet token and a clear
/// changes nothing; the agent may neither (403 `scope`).
#[test]
fn no_live_opt_in() {
    let mut kernel = boot();
    refused(
        kernel.json("GET", "/read/plugins/hello/live", ""),
        (409, "not_installed"),
        "form",
    );
    let (code, plugins) = kernel.json("GET", "/read/plugins", "");
    assert_eq!(code, 200, "{plugins}");
    let hello = (plugins.as_array().unwrap().iter())
        .find(|row| row["id"] == "hello")
        .unwrap();
    assert_eq!(hello["live"], Value::Bool(false), "{hello}");
    let set = |on: bool| format!(r#"{{"id":"hello","on":{on},"digest":"0"}}"#);
    refused(
        kernel.json("POST", "/verb/plugins/live", &set(true)),
        (403, "hand"),
        "set",
    );
    let (code, cleared) = kernel.json("POST", "/verb/plugins/live", &set(false));
    assert_eq!(
        (code, cleared),
        (200, serde_json::json!({"id": "hello", "live": false}))
    );
    let agent = kernel.rest_agent_token();
    kernel.rest_holding(&agent, |kernel| {
        for on in [true, false] {
            refused(
                kernel.json("POST", "/verb/plugins/live", &set(on)),
                (403, "scope"),
                "agent's",
            );
        }
    });
}

// The trading rows (G1): a gate copy of `docs/plugins/examples/strategy`
// installed from a signed registry, proposed, armed from `local`, and
// trading on `taji_sim`.

/// A Friday an hour after the close, frozen.
const CLOCK: &str = "2026-12-04T22:00:00Z";
/// [`CLOCK`] in UTC seconds.
const NOW: i64 = 1_796_421_600;
/// `at` for the scheduled buy: due on the session's last bar, closing at 21:00Z.
const AT: i64 = 1_796_418_000;
const PASSWORD: &str = "g1-throwaway";

/// `(file, as the example has it, as the gate's copy has it)`: `fake`'s
/// symbol for SPY and QQQ, which nothing here serves; a Market entry for the
/// Limit, since `taji_sim` here prices nothing and fills a Market alone
/// (`examples/headless`); and no `hours`,
/// since [`CLOCK`] is after the close.
const PATCHES: [(&str, &str, &str); 7] = [
    (
        "src/lib.rs",
        r#"pub const SCHEDULED_SYMBOL: &str = "SPY";"#,
        r#"pub const SCHEDULED_SYMBOL: &str = "FAKE";"#,
    ),
    (
        "src/lib.rs",
        r#"pub const ON_CALL_SYMBOL: &str = "QQQ";"#,
        r#"pub const ON_CALL_SYMBOL: &str = "FAKE";"#,
    ),
    (
        "src/lib.rs",
        r#"kinds: vec!["limit".into()],"#,
        r#"kinds: vec!["market".into()],"#,
    ),
    (
        "src/lib.rs",
        r#""entry": { "Limit": price.to_string() }, "exits": [],"#,
        r#""entry": "Market", "exits": [],"#,
    ),
    ("src/lib.rs", "hours: Some(Hours::Rth),", "hours: None,"),
    (
        "src/lib.rs",
        "{Caps, Hours, Orders, Proposal, Runner}",
        "{Caps, Orders, Proposal, Runner}",
    ),
    (
        "taji-plugin.toml",
        r#"kinds = ["limit"]"#,
        r#"kinds = ["market"]"#,
    ),
];

/// `bytes` at `path` unless it holds them already, so an unchanged copy
/// leaves Cargo's fingerprints alone; written aside then renamed, for the
/// tests building it at once.
fn lay(path: &Path, bytes: &[u8]) {
    if std::fs::read(path).is_ok_and(|now| now == bytes) {
        return;
    }
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    static LAID: AtomicUsize = AtomicUsize::new(0);
    let n = LAID.fetch_add(1, Ordering::Relaxed);
    let aside = path.with_extension(format!("{}-{n}.tmp", std::process::id()));
    std::fs::write(&aside, bytes).unwrap();
    std::fs::rename(&aside, path).unwrap();
}

/// Every file under `from` laid under `to`, `target/` aside, each once: as
/// `patched` has it under its path here, else as it is. No other bytes are
/// ever laid, so an unchanged copy is not built again.
fn lay_tree(from: &Path, to: &Path, patched: &BTreeMap<PathBuf, String>) {
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let name = entry.file_name();
        if name == "target" {
            continue;
        }
        let (from, to) = (entry.path(), to.join(&name));
        if entry.file_type().unwrap().is_dir() {
            lay_tree(&from, &to, patched);
        } else if let Some(text) = patched.get(&from) {
            lay(&to, text.as_bytes());
        } else {
            lay(&to, &std::fs::read(&from).unwrap());
        }
    }
}

/// `target/gate/strategy/`, the copy's home, kept from run to run.
fn gate_dir() -> PathBuf {
    let target = Path::new(env!("CARGO_BIN_EXE_taji")).ancestors().nth(2);
    target.unwrap().join("gate/strategy")
}

/// The example's crate copied under `target/gate/strategy/`, [`PATCHES`]
/// applied, built there: its manifest, process and child program, as
/// `setup.sh` stages them.
fn gate_copy() -> [PathBuf; 3] {
    let checkout = Path::new(env!("TAJI_CHECKOUT"));
    let gate = gate_dir();
    let code = gate.join("strategy");
    let example = checkout.join("docs/plugins/examples/strategy/strategy");
    let mut patched: BTreeMap<PathBuf, String> = BTreeMap::new();
    for (file, from, to) in PATCHES {
        let file = example.join(file);
        let text = patched
            .entry(file.clone())
            .or_insert_with(|| std::fs::read_to_string(&file).unwrap());
        assert_eq!(text.matches(from).count(), 1, "{}: {from}", file.display());
        *text = text.replace(from, to);
    }
    let sdk = r#"path = "../../../../../packages/taji-rs""#;
    let manifest = std::fs::read_to_string(example.join("Cargo.toml")).unwrap();
    assert_eq!(manifest.matches(sdk).count(), 1, "Cargo.toml: {sdk}");
    let sdk_at = checkout.join("packages/taji-rs");
    patched.insert(
        example.join("Cargo.toml"),
        manifest.replace(sdk, &format!("path = {:?}", sdk_at.display().to_string())),
    );
    lay_tree(&example, &code, &patched);
    let built = Command::new(env!("CARGO"))
        .args([
            "build",
            "--locked",
            "--message-format=json-render-diagnostics",
        ])
        .env("CARGO_TARGET_DIR", gate.join("target"))
        // Small programs: each row packs, installs and snapshots them, inside a heavy test's 35 s.
        .env("CARGO_PROFILE_DEV_DEBUG", "0")
        .env("CARGO_PROFILE_DEV_STRIP", "debuginfo")
        .current_dir(&code)
        .output()
        .unwrap();
    assert!(
        built.status.success(),
        "{}",
        String::from_utf8_lossy(&built.stderr)
    );
    let program = |name: &str| {
        (String::from_utf8_lossy(&built.stdout).lines())
            .filter_map(|line| serde_json::from_str::<Value>(line).ok())
            .filter(|line| line["reason"] == "compiler-artifact" && line["target"]["name"] == name)
            .find_map(|line| line["executable"].as_str().map(PathBuf::from))
            .unwrap_or_else(|| panic!("{name} among the artifacts"))
    };
    [
        code.join("taji-plugin.toml"),
        program("strategy"),
        program("scheduled-buy"),
    ]
}

/// `example()`'s `registry` subcommand, on `root`'s dirs alone.
fn registry(root: &Path, args: &[&OsStr]) -> String {
    let out = Command::new(example())
        .arg("registry")
        .args(args)
        .env("HOME", root)
        .env("TAJI_HOME", root.join("home"))
        .env("TAJI_STATE_DIR", root.join("state"))
        .env("TAJI_STORE_DIR", root.join("store"))
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "registry {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

/// [`gate_copy`] staged under `root/publish` and packed into
/// `root/registry` under a throwaway key, whose public half it answers.
fn packed(root: &Path) -> String {
    let package = root.join("publish/strategy");
    std::fs::create_dir_all(package.join("bin")).unwrap();
    // One test at a time lays, builds and copies it: the tests share it, each
    // in a process of its own under nextest, and a build relinks its programs.
    let gate = gate_dir();
    std::fs::create_dir_all(&gate).unwrap();
    let held = std::fs::File::create(gate.join("lock")).unwrap();
    held.lock().unwrap();
    let [manifest, process, child] = gate_copy();
    std::fs::copy(manifest, package.join("taji-plugin.toml")).unwrap();
    std::fs::copy(process, package.join("strategy")).unwrap();
    std::fs::copy(child, package.join("bin/scheduled-buy")).unwrap();
    drop(held);
    let key = root.join("registry.key");
    let public = registry(root, &["keygen".as_ref(), key.as_os_str()]);
    let registry_dir = root.join("registry");
    registry(
        root,
        &[
            "pack".as_ref(),
            "--registry".as_ref(),
            registry_dir.as_os_str(),
            "--key".as_ref(),
            key.as_os_str(),
            "--publisher".as_ref(),
            "Gate".as_ref(),
            package.as_os_str(),
        ],
    );
    let mut settings: serde_json::Map<String, Value> =
        serde_json::from_str(&kernel::data_settings(&[])).unwrap();
    settings.insert(
        "taji.plugins.registry".into(),
        format!("file://{}", registry_dir.display()).into(),
    );
    std::fs::create_dir_all(root.join("state")).unwrap();
    std::fs::write(
        root.join("state/settings.json"),
        Value::Object(settings).to_string(),
    )
    .unwrap();
    public
}

/// Polls `read` every 100 ms until it answers `Some`, panicking with its
/// last `None`'s words past [`kernel::HANG`].
fn poll<T>(what: &str, mut read: impl FnMut() -> Result<T, String>) -> T {
    let deadline = Instant::now() + kernel::HANG;
    loop {
        match read() {
            Ok(done) => return done,
            Err(last) => assert!(Instant::now() < deadline, "{what}: {last}"),
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// A kernel on [`CLOCK`] with the gate's copy installed from its registry,
/// live, under a minted vault.
struct Rig {
    kernel: Kernel,
    desk: String,
    public: String,
}

impl Rig {
    fn new() -> Rig {
        let root = tempfile::tempdir().unwrap();
        let public = packed(root.path());
        let kernel = Rig::boot(root, &public);
        let desk = desk(&kernel);
        let (code, offers) = kernel.json("GET", "/read/plugins/index", "");
        assert_eq!(code, 200, "{offers}");
        let offer = (offers.as_array().unwrap().iter())
            .find(|o| o["id"] == "strategy")
            .unwrap_or_else(|| panic!("no offer: {offers}"))
            .clone();
        let install = json!({"id": "strategy", "version": "0.1.0", "consent": offer["digest"]});
        let (code, said) = kernel.json("POST", "/verb/plugins/install", &install.to_string());
        assert_eq!(code, 200, "install: {said}");
        let rig = Rig {
            kernel,
            desk,
            public,
        };
        rig.live();
        let mint = json!({ "password": PASSWORD }).to_string();
        let (code, said) = rig.kernel.json("POST", "/verb/link/vault/mint", &mint);
        assert_eq!(code, 200, "mint: {said}");
        rig
    }

    fn boot(root: tempfile::TempDir, public: &str) -> Kernel {
        boot_with(root, |command| {
            command
                .env("TAJI_CLOCK", CLOCK)
                .env("TAJI_REGISTRY_KEY", public);
            // A Windows runner has no isolation to start a process plugin in.
            #[cfg(windows)]
            command.env("TAJI_UNSANDBOXED", "1");
        })
    }

    /// Until the plugin's process runs.
    fn live(&self) {
        poll("the plugin live", || {
            let (code, health) = self.kernel.json("GET", "/read/plugins/strategy/health", "");
            (code == 200 && health["state"] == "live")
                .then_some(())
                .ok_or(health.to_string())
        });
    }

    /// Quit, its plugins stopped and its lanes parked.
    fn quit(&mut self) {
        let (code, said) = self.kernel.json("POST", "/verb/ui/quit", "{}");
        assert_eq!(code, 200, "quit: {said}");
        let status = self.kernel.child.wait().unwrap();
        assert!(status.success(), "the kernel quit {status}");
    }

    /// Quit, `between` run on its state dir, then booted again on the same
    /// state and the vault unlocked.
    fn relaunch(&mut self, between: impl FnOnce(&Path)) {
        self.quit();
        between(&self.kernel.root.path().join("state"));
        let root = std::mem::replace(&mut self.kernel.root, tempfile::tempdir().unwrap());
        self.kernel = Rig::boot(root, &self.public);
        self.live();
        let unlock = json!({ "password": PASSWORD }).to_string();
        let (code, said) = self.kernel.json("POST", "/verb/link/vault/unlock", &unlock);
        assert_eq!(code, 200, "unlock: {said}");
    }

    /// `POST /verb/desk/<desk>/strategy/<verb>`.
    fn verb(&self, verb: &str, body: Value) -> (u16, Value) {
        let path = format!("/verb/desk/{}/strategy/{verb}", self.desk);
        self.kernel.json("POST", &path, &body.to_string())
    }

    /// The example's two rows proposed, each answering its digest.
    fn proposed(&self) -> Value {
        let (code, proposed) = self.verb("propose", json!({ "at": AT }));
        assert_eq!(code, 200, "propose: {proposed}");
        let rows = proposed["rows"].as_array().unwrap();
        assert_eq!(rows.len(), 2, "{proposed}");
        for row in rows {
            assert!(row["digest"].is_string(), "proposed with refusals: {row}");
        }
        proposed
    }

    /// `/strategies/<desk>/strategy/<name>/<verb>`, read or verb.
    fn at(&self, how: &str, name: &str, verb: &str) -> String {
        format!("/{how}/strategies/{}/strategy/{name}/{verb}", self.desk)
    }

    /// `name` armed from `local` on the digest its form shows.
    fn armed(&self, name: &str) -> Value {
        let (code, form) = self.kernel.json("GET", &self.at("read", name, "arm"), "");
        assert_eq!(code, 200, "form: {form}");
        let digest = json!({ "digest": form["digest"] }).to_string();
        let (code, armed) = self
            .kernel
            .json("POST", &self.at("verb", name, "arm"), &digest);
        assert_eq!((code, &armed["state"]), (200, &json!("armed")), "{armed}");
        armed
    }

    /// `name`'s row on `GET /read/strategies`.
    fn row(&self, name: &str) -> Option<Value> {
        let (code, rows) = self.kernel.json("GET", "/read/strategies", "");
        assert_eq!(code, 200, "{rows}");
        (rows["rows"].as_array().unwrap().iter())
            .find(|row| row["name"] == name)
            .cloned()
    }

    /// `scheduled_buy` armed and its child started once: its pid.
    fn running(&self) -> u32 {
        self.proposed();
        self.armed("scheduled_buy");
        poll("the armed child started", || {
            (self.child_pid())
                .filter(|pid| self.starts() == 1 && alive(*pid))
                .ok_or(format!("{} starts", self.starts()))
        })
    }

    /// `scheduled_buy`'s row once `done` holds of it.
    fn row_until(&self, what: &str, done: impl Fn(&Value) -> bool) -> Value {
        poll(what, || {
            let row = self.row("scheduled_buy");
            row.clone()
                .filter(|row| done(row))
                .ok_or(format!("{row:?}"))
        })
    }

    /// The armed child's run file `ext` (`log` or `pid`), in its plugin's `run/`.
    fn child_file(&self, ext: &str) -> Option<PathBuf> {
        let run = (self.kernel.root.path()).join("state/plugins/strategy/run");
        (std::fs::read_dir(run).ok()?)
            .filter_map(Result::ok)
            .map(|e| e.path())
            .find(|p| {
                p.file_name()
                    .unwrap()
                    .to_string_lossy()
                    .starts_with("strategy-")
                    && p.extension().is_some_and(|e| e == ext)
            })
    }

    /// The armed child's log, its lines and its stderr.
    fn child_log(&self) -> String {
        (self.child_file("log"))
            .and_then(|log| std::fs::read_to_string(log).ok())
            .unwrap_or_default()
    }

    /// How many times the armed child was started, by its log.
    fn starts(&self) -> usize {
        (self.child_file("log"))
            .and_then(|log| std::fs::read_to_string(log).ok())
            .map_or(0, |log| log.matches("started pid ").count())
    }

    /// The armed child's pid while its pid file names one.
    fn child_pid(&self) -> Option<u32> {
        let text = std::fs::read_to_string(self.child_file("pid")?).ok()?;
        text.split_whitespace().next()?.parse().ok()
    }

    /// The account's orders the row's key placed: an order's source names
    /// the key's seat, its `seat:` aside.
    fn seat_orders(&self, key: &str) -> Vec<Value> {
        let seat = key.strip_prefix("seat:").unwrap();
        let (code, orders) = self.kernel.json("GET", "/read/trading/taji_sim/orders", "");
        assert_eq!(code, 200, "{orders}");
        (orders["rows"].as_array().unwrap().iter())
            .filter(|o| o["intent"]["source"]["Seat"] == seat)
            .cloned()
            .collect()
    }

    /// The fills of FAKE so far.
    fn fills(&self) -> Vec<Value> {
        let (code, fills) = self.kernel.json("GET", "/read/trading/taji_sim/fills", "");
        assert_eq!(code, 200, "{fills}");
        fills.as_array().unwrap().clone()
    }

    /// `scheduled_buy` armed, its child's buy filled once: its key. First
    /// the session's 1m bars of FAKE are read through now, as a chart reads
    /// them, so the store holds them: the child's bars start with the one it
    /// is due on, and none closes live here.
    fn traded(&self) -> String {
        let (from, to) = ((AT - 23_400).to_string(), NOW.to_string());
        assert_eq!(self.kernel.bars("1m", &from, &to).len(), 390);
        self.proposed();
        let key = self.armed("scheduled_buy")["key"]
            .as_str()
            .unwrap()
            .to_string();
        let fill = poll("the armed child's fill", || {
            let fills = self.fills();
            fills
                .first()
                .cloned()
                .ok_or_else(|| format!("{:?}\n{}", self.seat_orders(&key), self.child_log()))
        });
        assert_eq!(
            (&fill["item"], &fill["side"], &fill["qty"]),
            (&json!("equity:FAKE"), &json!("Buy"), &json!("1")),
            "{fill}"
        );
        key
    }
}

/// The gate's copy proposes both rows: each answers its key and digest, and
/// the list reads them `proposed`, armed nowhere.
#[test]
fn propose() {
    let rig = Rig::new();
    let proposed = rig.proposed();
    for name in ["scheduled_buy", "on_call"] {
        let row = rig
            .row(name)
            .unwrap_or_else(|| panic!("{name}: {proposed}"));
        assert_eq!(row["state"], "proposed", "{row}");
        let key = format!("seat:{}/strategy/{name}", rig.desk);
        assert_eq!(row["key"], key, "{row}");
    }
}

/// `local` reads the form and arms on its digest: the row reads `armed`,
/// and another digest is 409 `consent`, arming nothing.
#[test]
fn arm_local() {
    let rig = Rig::new();
    rig.proposed();
    let (code, form) = rig
        .kernel
        .json("GET", &rig.at("read", "on_call", "arm"), "");
    assert_eq!(code, 200, "{form}");
    assert!(!form["lines"].as_array().unwrap().is_empty(), "{form}");
    refused(
        rig.kernel
            .json("POST", &rig.at("verb", "on_call", "arm"), DIGEST),
        (409, "consent"),
        "another digest",
    );
    assert_eq!(rig.row("on_call").unwrap()["state"], "proposed");
    rig.armed("scheduled_buy");
    assert_eq!(rig.row("scheduled_buy").unwrap()["state"], "armed");
}

/// The armed child buys one FAKE at market on `taji_sim` and it fills,
/// once: still one order of its key after the child is killed and started
/// again, which reads its position and buys nothing more.
// `taji_host::child::armed` refuses every armed child on Windows until its sandbox's probe (P3).
#[cfg(not(windows))]
#[test]
fn trade() {
    let rig = Rig::new();
    let key = rig.traded();
    let orders = rig.seat_orders(&key);
    assert_eq!(orders.len(), 1, "{orders:?}");
    let starts = rig.starts();
    let pid = rig.child_pid().expect("the child's pid");
    kill(pid);
    poll("the child started again", || {
        (rig.starts() > starts && rig.child_pid().is_some_and(|p| p != pid))
            .then_some(())
            .ok_or(format!("{} starts", rig.starts()))
    });
    assert_eq!(rig.seat_orders(&key).len(), 1);
    assert_eq!(rig.fills().len(), 1, "{:?}", rig.fills());
}

/// `pid` killed, as a crash ends it.
fn kill(pid: u32) {
    let killed = Command::new("kill")
        .args(["-KILL", &pid.to_string()])
        .status()
        .unwrap();
    assert!(killed.success(), "kill {pid}");
}

/// Whether `pid` runs.
fn alive(pid: u32) -> bool {
    (Command::new("kill").args(["-0", &pid.to_string()]))
        .stderr(std::process::Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

/// Whether `row` lists `word` among its conditions.
fn conditioned(row: &Value, word: &str) -> bool {
    (row["conditions"].as_array()).is_some_and(|c| c.iter().any(|c| c == word))
}

/// Your halt holds the row and leaves its child running; your resume arms
/// it again, the same child still running.
// `taji_host::child::armed` refuses every armed child on Windows until its sandbox's probe (P3).
#[cfg(not(windows))]
#[test]
fn halt_keeps_child() {
    let rig = Rig::new();
    let pid = rig.running();
    let reason = json!({ "reason": "g1" }).to_string();
    let (code, halted) = rig
        .kernel
        .json("POST", &rig.at("verb", "scheduled_buy", "halt"), &reason);
    assert_eq!(code, 200, "{halted}");
    assert_eq!(
        (&halted["state"], &halted["holder"]),
        (&json!("held"), &json!("person")),
        "{halted}"
    );
    let row = rig.row("scheduled_buy").unwrap();
    assert_eq!(
        (&row["state"], &row["holds"]["person"]),
        (&json!("held"), &json!("g1")),
        "{row}"
    );
    assert!(alive(pid) && rig.starts() == 1, "{}", rig.child_log());
    let (code, resumed) = rig
        .kernel
        .json("POST", &rig.at("verb", "scheduled_buy", "resume"), "{}");
    assert_eq!(
        (code, &resumed["state"]),
        (200, &json!("armed")),
        "{resumed}"
    );
    assert_eq!(rig.row("scheduled_buy").unwrap()["state"], "armed");
    assert!(alive(pid) && rig.starts() == 1, "{}", rig.child_log());
}

/// The kernel's quit sends the armed child `park` before its plugins stop:
/// its log reads the park's 30 s deadline before its exit. It has traded by
/// then: a child that has not said its hello is sent no call, and one alive
/// may not have.
// `taji_host::child::armed` refuses every armed child on Windows until its sandbox's probe (P3).
#[cfg(not(windows))]
#[test]
fn quit_parks() {
    let mut rig = Rig::new();
    rig.traded();
    rig.quit();
    let log = rig.child_log();
    let parked = log.find("scheduled-buy: parked for 30000 ms");
    let exited = log.rfind("exited");
    assert!(parked.is_some() && parked < exited, "{log}");
}

/// Five exits of the armed child in ten minutes, each a kill, hold its row
/// `crashed` with no sixth start; your resume starts it again. Meanwhile
/// your own drafts stage and place on the account, each timed and printed.
// `taji_host::child::armed` refuses every armed child on Windows until its sandbox's probe (P3).
#[cfg(not(windows))]
#[test]
fn crash_five() {
    let rig = Rig::new();
    rig.running();
    let done = std::sync::atomic::AtomicBool::new(false);
    let timed = std::thread::scope(|s| {
        let drafts = s.spawn(|| drafts(&rig.kernel, &done));
        for n in 1..=5 {
            let pid = poll("the child's start", || {
                (rig.child_pid())
                    .filter(|pid| rig.starts() == n && alive(*pid))
                    .ok_or(format!("{} starts, start {n} awaited", rig.starts()))
            });
            kill(pid);
        }
        let row = rig.row_until("held crashed", |row| conditioned(row, "crashed"));
        assert_eq!((&row["state"], rig.starts()), (&json!("held"), 5), "{row}");
        done.store(true, Ordering::Relaxed);
        drafts.join().unwrap()
    });
    let (code, resumed) = rig
        .kernel
        .json("POST", &rig.at("verb", "scheduled_buy", "resume"), "{}");
    assert_eq!(
        (code, &resumed["state"]),
        (200, &json!("armed")),
        "{resumed}"
    );
    poll("the child started again", || {
        (rig.starts() == 6 && rig.child_pid().is_some_and(alive))
            .then_some(())
            .ok_or(format!("{} starts", rig.starts()))
    });
    let n = timed[0].len();
    let [stage, place] = timed.map(|mut ms| {
        ms.sort_by(f64::total_cmp);
        let at = |q: f64| ms[((ms.len() - 1) as f64 * q).round() as usize];
        format!(
            "p50 {:.1} ms, p99 {:.1} ms, max {:.1} ms",
            at(0.5),
            at(0.99),
            at(1.0)
        )
    });
    println!("crash_five drafts: {n} staged and placed; stage {stage}; place {place}");
}

/// Your market drafts of one FAKE on `taji_sim`, each staged then placed,
/// one every 200 ms until `done`: each stage's and each place's
/// milliseconds, on the wire.
fn drafts(kernel: &Kernel, done: &std::sync::atomic::AtomicBool) -> [Vec<f64>; 2] {
    let stage = json!({"symbol": "equity:FAKE", "side": "buy", "qty": 1, "order_type": "market",
                       "price": "101.15", "spot": "101.15"})
    .to_string();
    let ms = |since: Instant| since.elapsed().as_secs_f64() * 1e3;
    let mut timed = [Vec::new(), Vec::new()];
    while !done.load(Ordering::Relaxed) {
        let since = Instant::now();
        let (code, staged) = kernel.json("POST", "/verb/trading/taji_sim/draft/stage", &stage);
        timed[0].push(ms(since));
        assert_eq!(code, 200, "stage: {staged}");
        let place = json!({ "rev": staged["rev"] }).to_string();
        let since = Instant::now();
        let (code, placed) = kernel.json("POST", "/verb/trading/taji_sim/draft/place", &place);
        timed[1].push(ms(since));
        assert_eq!(code, 202, "place: {placed}");
        std::thread::sleep(Duration::from_millis(200));
    }
    timed
}

/// The armed child's program changed after you armed it: its next start
/// hashes it, starts nothing and holds the row `program_changed`.
// `taji_host::child::armed` refuses every armed child on Windows until its sandbox's probe (P3).
#[cfg(not(windows))]
#[test]
fn swap() {
    let rig = Rig::new();
    let pid = rig.running();
    let state = rig.kernel.root.path().join("state");
    let program = rig_dir(&state, &rig.desk).join("snapshot/program");
    let mut bytes = std::fs::read(&program).unwrap();
    bytes.push(0);
    // Laid beside it and renamed over it: the running child holds the file busy.
    let swapped = program.with_extension("swapped");
    std::fs::write(&swapped, bytes).unwrap();
    std::fs::rename(&swapped, &program).unwrap();
    kill(pid);
    let row = rig.row_until("held program_changed", |row| row["state"] == "held");
    assert_eq!(row["conditions"], json!(["program_changed"]), "{row}");
    assert_eq!(rig.starts(), 1, "{}", rig.child_log());
}

/// An armed row's `row.json` edited while Taji is closed, its notional cap
/// raised: at the next boot's unlock its MAC fails, it is held `failed` and
/// its child never starts.
// `taji_host::child::armed` refuses every armed child on Windows until its sandbox's probe (P3).
#[cfg(not(windows))]
#[test]
fn edit() {
    let mut rig = Rig::new();
    rig.running();
    let desk = rig.desk.clone();
    rig.relaunch(|state| {
        let file = rig_dir(state, &desk).join("row.json");
        let mut row: Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
        assert_eq!(row["gate"]["notional_cap"], "200", "{row}");
        row["gate"]["notional_cap"] = json!("2000");
        std::fs::write(&file, row.to_string()).unwrap();
    });
    let row = rig.row_until("held failed", |row| conditioned(row, "failed"));
    assert_eq!(
        (&row["state"], &row["conditions"]),
        (&json!("held"), &json!(["failed"])),
        "{row}"
    );
    assert_eq!(rig.starts(), 1, "{}", rig.child_log());
}

/// A disarmed row's `row.json` and `snapshot/` put back while Taji is
/// closed arm nothing: at the next boot's unlock the vault's index names
/// its key no more, so it is held `failed` and its child never starts.
// `taji_host::child::armed` refuses every armed child on Windows until its sandbox's probe (P3).
#[cfg(not(windows))]
#[test]
fn restore() {
    let mut rig = Rig::new();
    rig.running();
    let kept = rig.kernel.root.path().join("kept");
    std::fs::create_dir_all(&kept).unwrap();
    let dir = rig_dir(&rig.kernel.root.path().join("state"), &rig.desk);
    taji::paths::copy_tree(&dir.join("row.json"), &kept.join("row.json")).unwrap();
    taji::paths::copy_tree(&dir.join("snapshot"), &kept.join("snapshot")).unwrap();
    let (code, disarmed) =
        rig.kernel
            .json("POST", &rig.at("verb", "scheduled_buy", "disarm"), "{}");
    assert_eq!(
        (code, &disarmed["state"]),
        (200, &json!("disarmed")),
        "{disarmed}"
    );
    assert!(!dir.join("row.json").exists());
    let desk = rig.desk.clone();
    rig.relaunch(|state| {
        let dir = rig_dir(state, &desk);
        taji::paths::copy_tree(&kept.join("row.json"), &dir.join("row.json")).unwrap();
        taji::paths::copy_tree(&kept.join("snapshot"), &dir.join("snapshot")).unwrap();
    });
    let row = rig.row_until("held failed", |row| conditioned(row, "failed"));
    assert_eq!(
        (&row["state"], &row["conditions"]),
        (&json!("held"), &json!(["failed"])),
        "{row}"
    );
    assert_eq!(rig.starts(), 1, "{}", rig.child_log());
}

/// `scheduled_buy`'s row directory under `state` on `desk`.
fn rig_dir(state: &Path, desk: &str) -> PathBuf {
    (state.join("automations").join(desk)).join("strategy/scheduled_buy")
}
