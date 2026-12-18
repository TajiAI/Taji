//! An armed child, started by `taji_host::child::armed` from a row's
//! snapshot: this test binary, copied in as `snapshot/program`, speaks
//! `taji-automation/1`. It says the first line of `hello` in its `HOME`
//! where that file is, else its hello; it reads its parameters' `mode` off
//! the answer, appends each line it reads or writes to `lines.jsonl` in its
//! `HOME` as `{dir, line}`, and answers each call `null` (in `park`, the
//! first only once the second is answered). Its modes: `crash` exits 3;
//! `huge` sends a line past `MAX_LINE`; `asks` sends nine `facts` asks and
//! writes the answers to `answers.json` once it holds eight; `reach`,
//! `write` and `report` write what they saw to `report.json` in their
//! working directory. Each then serves calls until its stdin closes. With a
//! file `sdk` in its `HOME` it is instead [`sdk_child`], a program on
//! `taji_sdk::automation::Program`.

// On Windows an armed child is refused, so one test runs and most of what the others share lies unused.
#![cfg_attr(windows, allow(dead_code, unused_imports))]

use std::io::Write;
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use taji_host::child::{ArmedRun, ArmedStart, Laid, Off, armed};
use taji_host::{Asked, Ceiling, FED_DEPTH, Fed, Gate, Phase, Spec, Told};
use taji_sdk::automation::{Decision, Program};
use taji_types::testing::{HANG, until_async};
use tokio::sync::mpsc;

mod common;

/// The row's key.
const KEY: &str = "seat:desk/acme/buy";

fn main() {
    let first = std::env::args().next().unwrap_or_default();
    if Path::new(&first)
        .file_name()
        .is_some_and(|n| n == "program")
    {
        let home = PathBuf::from(std::env::var("HOME").unwrap());
        if home.join("sdk").exists() {
            sdk_child();
        }
        child();
    }
    let tests: &[(&str, fn())] = &[
        #[cfg(not(windows))]
        (
            "a_snapshot_swapped_after_arming_is_not_started",
            a_snapshot_swapped_after_arming_is_not_started,
        ),
        #[cfg(not(windows))]
        (
            "a_restart_hashes_the_snapshot_again",
            a_restart_hashes_the_snapshot_again,
        ),
        #[cfg(not(windows))]
        (
            "an_armed_child_reaches_no_host",
            an_armed_child_reaches_no_host,
        ),
        #[cfg(not(windows))]
        (
            "an_armed_child_writes_only_its_state",
            an_armed_child_writes_only_its_state,
        ),
        #[cfg(not(windows))]
        (
            "an_armed_child_is_handed_no_token_and_no_path",
            an_armed_child_is_handed_no_token_and_no_path,
        ),
        #[cfg(not(windows))]
        (
            "the_armed_childs_ninth_ask_is_dropped",
            the_armed_childs_ninth_ask_is_dropped,
        ),
        #[cfg(not(windows))]
        (
            "an_armed_child_line_past_max_line_is_an_exit",
            an_armed_child_line_past_max_line_is_an_exit,
        ),
        #[cfg(not(windows))]
        (
            "park_is_a_call_answered_by_id",
            park_is_a_call_answered_by_id,
        ),
        #[cfg(not(windows))]
        (
            "an_armed_childs_bad_hello_is_a_counted_exit",
            an_armed_childs_bad_hello_is_a_counted_exit,
        ),
        #[cfg(not(windows))]
        (
            "an_armed_childs_fifth_exit_is_off_until_it_is_resumed",
            an_armed_childs_fifth_exit_is_off_until_it_is_resumed,
        ),
        #[cfg(not(windows))]
        (
            "anew_starts_an_off_armed_child_again",
            anew_starts_an_off_armed_child_again,
        ),
        #[cfg(not(windows))]
        (
            "a_snapshot_not_as_armed_is_told_changed",
            a_snapshot_not_as_armed_is_told_changed,
        ),
        #[cfg(not(windows))]
        (
            "the_sdks_armed_child_resumes_its_decision_and_feed_after_a_kill",
            the_sdks_armed_child_resumes_its_decision_and_feed_after_a_kill,
        ),
        #[cfg(windows)]
        (
            "an_armed_child_on_windows_is_refused_until_its_sandbox_is_probed",
            an_armed_child_on_windows_is_refused_until_its_sandbox_is_probed,
        ),
    ];
    common::run(tests);
}

/// The armed child: its hello, then its mode, then each call answered.
fn child() -> ! {
    let home = PathBuf::from(std::env::var("HOME").unwrap());
    let kept = |dir: &str, line: &str| {
        let mut file = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(home.join("lines.jsonl"))
            .unwrap();
        writeln!(file, "{}", json!({ "dir": dir, "line": line })).unwrap();
    };
    let say = |line: String| {
        kept("out", &line);
        let mut out = std::io::stdout().lock();
        writeln!(out, "{line}").unwrap();
        out.flush().unwrap();
    };
    let hello = std::fs::read_to_string(home.join("hello"))
        .unwrap_or_else(|_| json!({ "hello": "taji-automation/1" }).to_string());
    say(hello.trim_end().to_string());
    let mut lines = std::io::stdin().lines();
    let answer = lines.next().unwrap().unwrap();
    kept("in", &answer);
    let answer: Value = serde_json::from_str(&answer).unwrap();
    let params = &answer["params"];
    let mode = params["mode"].as_str().unwrap_or_default();
    match mode {
        "crash" => std::process::exit(3),
        "huge" => say("x".repeat(taji_plugin::MAX_LINE + 1)),
        "asks" => {
            for n in 1..=9 {
                say(json!({ "ask": n, "facts": {} }).to_string());
            }
        }
        "reach" => {
            let addr = params["addr"].as_str().unwrap();
            reported(&json!({
                "proxy": std::env::var("HTTP_PROXY").ok(),
                "direct": TcpStream::connect(addr).is_ok(),
            }));
        }
        "write" => {
            let wrote: Vec<bool> = (params["files"].as_array().unwrap().iter())
                .map(|file| std::fs::write(file.as_str().unwrap(), "x").is_ok())
                .collect();
            reported(&json!({ "wrote": wrote }));
        }
        "report" => {
            let state = Path::new(params["state"].as_str().unwrap());
            let env: serde_json::Map<String, Value> =
                std::env::vars().map(|(k, v)| (k, json!(v))).collect();
            reported(&json!({
                "args": std::env::args().collect::<Vec<_>>(),
                "cwd": std::env::current_dir().unwrap(),
                "env": env,
                "read_wire_token": std::fs::read(state.join("wire-token")).is_ok(),
                "namespaces": namespaces(),
            }));
        }
        _ => {}
    }
    let (mut answers, mut held) = (Vec::new(), None);
    for line in lines {
        let line = line.unwrap();
        kept("in", &line);
        let msg: Value = serde_json::from_str(&line).unwrap();
        if msg.get("ask").is_some() {
            answers.push(msg);
            if answers.len() == 8 {
                reported_as("answers.json", &json!(answers));
            }
            continue;
        }
        let Some(id) = msg.get("id") else { continue };
        let answer = json!({ "id": id, "ok": null }).to_string();
        if mode == "park" && held.is_none() {
            held = Some(answer);
            continue;
        }
        say(answer);
        if let Some(first) = held.take() {
            say(first);
        }
    }
    std::process::exit(0)
}

/// This process's pid and user namespaces, as `/proc/self/ns` links them
/// (`pid:[4026531836]`); `null` where it cannot read one.
fn namespaces() -> Value {
    let link = |ns: &str| std::fs::read_link(format!("/proc/self/ns/{ns}")).ok();
    json!({ "pid": link("pid"), "user": link("user") })
}

/// A market buy of one SPY share, as the kernel's `OrderKind` JSON.
fn buy() -> Value {
    json!({ "Order": {
        "instrument": { "Equity": { "symbol": "SPY" } }, "side": "Buy", "qty": "1",
        "entry": "Market", "exits": [], "tif": "Gtc", "session": "regular",
        "notional": null, "effect": null, "constraints": null, "chase": null,
    } })
}

/// The SDK's armed child: its `seated` and each `park` written to
/// `seated.json` and `parked.json`; each decision pending decided again and
/// its unplaced intents placed; then its feed after its kept cursor, the
/// facts it yields (two on a first run, one once resumed) written to
/// `facts.json`; on a first run, then, a decision of two buys and both placed.
fn sdk_child() -> ! {
    let (lane, _) = Program::new()
        .on_park(|park| reported_as("parked.json", &json!({ "deadline_ms": park.deadline_ms })))
        .on_seated(|_, seated| {
            let told =
                json!({ "classes": seated.orders.classes, "limits": seated.caps.position_limits });
            reported_as("seated.json", &told);
        })
        .start();
    let pending = lane.pending();
    for d in &pending {
        lane.turn(|t| {
            let d = t.decide(d)?;
            d.unplaced().try_for_each(|i| t.place(i).map(drop))
        })
        .unwrap();
    }
    let feed = lane.feed().unwrap();
    let facts: Vec<Value> = (feed.take(if pending.is_empty() { 2 } else { 1 }))
        .map(|fed| fed.fact)
        .collect();
    reported_as("facts.json", &json!(facts));
    if pending.is_empty() {
        lane.turn(|t| {
            let d = t.decide(&Decision::new("open", "buy").order(buy()).order(buy()))?;
            d.intents().iter().try_for_each(|i| t.place(i).map(drop))
        })
        .unwrap();
    }
    loop {
        std::thread::park();
    }
}

/// `report.json` in the working directory, written whole.
fn reported(report: &Value) {
    reported_as("report.json", report);
}

fn reported_as(name: &str, report: &Value) {
    std::fs::write("report.part", report.to_string()).unwrap();
    std::fs::rename("report.part", name).unwrap();
}

/// A row of the plugin `acme` armed under a state dir of its own.
struct Row {
    _root: tempfile::TempDir,
    /// The kernel's state dir.
    state: PathBuf,
    plugin: Spec,
    start: ArmedStart,
}

impl Row {
    /// Armed with `params`: this binary and they copied into its snapshot,
    /// their digests the copies'.
    fn armed(params: &Value) -> Self {
        let root = short();
        let state = common::real(root.path());
        let code = state.join("packages/acme");
        let dir = state.join("automations/desk/acme/buy");
        let snapshot = dir.join("snapshot");
        for made in [&code, &snapshot, &dir.join("state")] {
            std::fs::create_dir_all(made).unwrap();
        }
        let program = snapshot.join("program");
        std::fs::copy(std::env::current_exe().unwrap(), &program).unwrap();
        let params_file = snapshot.join("params.json");
        std::fs::write(&params_file, params.to_string()).unwrap();
        let start = ArmedStart {
            key: KEY.into(),
            program_digest: digest(&program),
            program: Laid::Copy(program),
            params_digest: digest(&params_file),
            params: params_file,
            state: dir.join("state"),
            ceiling: Ceiling::SIDECAR,
        };
        let plugin = Spec {
            id: "acme".into(),
            argv: Vec::new(),
            code,
            home: state.join("plugins/acme"),
            state: state.clone(),
            call_timeout: HANG,
            hosts: Vec::new(),
            installed: true,
            relay: None,
            read: Vec::new(),
            env: Vec::new(),
            python: None,
            bun: None,
            ceiling: None,
            resolve: taji_host::proxy::system,
        };
        Self {
            _root: root,
            state,
            plugin,
            start,
        }
    }

    /// Armed again with `params` in place of its own.
    fn with(mut self, params: &Value) -> Self {
        std::fs::write(&self.start.params, params.to_string()).unwrap();
        self.start.params_digest = digest(&self.start.params);
        self
    }

    fn program(&self) -> PathBuf {
        let Laid::Copy(program) = &self.start.program;
        program.clone()
    }

    /// The row's state directory, the child's `HOME`.
    fn own(&self) -> &Path {
        &self.start.state
    }

    /// Its run file `strategy-<h>.<ext>`, in its plugin's `run`.
    fn file(&self, ext: &str) -> PathBuf {
        let named = hex(&Sha256::digest(KEY.as_bytes()));
        (self.plugin.home.join("run")).join(format!("strategy-{}.{ext}", &named[..16]))
    }

    fn log(&self) -> String {
        std::fs::read_to_string(self.file("log")).unwrap_or_default()
    }

    /// `name` in its state directory once the child has written it.
    async fn written(&self, name: &str) -> Value {
        let file = self.own().join(name);
        until_async(&format!("the child's {name}"), || file.is_file()).await;
        serde_json::from_str(&std::fs::read_to_string(file).unwrap()).unwrap()
    }

    /// The lines the child kept, `dir` `in` or `out`.
    fn kept(&self, dir: &str) -> Vec<Value> {
        std::fs::read_to_string(self.own().join("lines.jsonl"))
            .unwrap_or_default()
            .lines()
            .map(|l| serde_json::from_str::<Value>(l).unwrap())
            .filter(|l| l["dir"] == dir)
            .map(|l| serde_json::from_str(l["line"].as_str().unwrap()).unwrap())
            .collect()
    }

    /// `test` run on its armed child under this host's sandbox, stopped
    /// after; on a shut sandbox, the refusal of its arming.
    fn run(&self, test: impl AsyncFnOnce(&ArmedRun)) {
        self.run_on(test, |test| block_on(test));
    }

    /// [`Self::run`] on one thread, whose clock [`advance`] moves.
    fn run_clocked(&self, test: impl AsyncFnOnce(&ArmedRun)) {
        self.run_on(test, |test| {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap()
                .block_on(test);
        });
    }

    fn run_on<T: AsyncFnOnce(&ArmedRun)>(
        &self,
        test: T,
        on: impl FnOnce(std::pin::Pin<Box<dyn Future<Output = ()> + '_>>),
    ) {
        let gate: Gate = taji_host::sandbox::probe(false);
        // Linux CI lays bubblewrap: a refusal there would pass every test without starting a child.
        if cfg!(target_os = "linux")
            && let Err(why) = &gate
        {
            panic!(
                "bubblewrap is missing or refused on this Linux host, so no armed child runs confined: {why}"
            );
        }
        let run = armed(&self.plugin, &gate, self.start.clone());
        if let Err(why) = &gate {
            let refusal = run.err().expect("a shut sandbox arms no child");
            assert_eq!(
                (refusal.status, refusal.error.as_str(), &refusal.reason),
                (503, "sandbox", why)
            );
            assert!(!self.plugin.home.join("run").exists(), "nothing made");
            return;
        }
        let run = run.unwrap();
        on(Box::pin(async {
            test(&run).await;
            run.process().stop().await;
        }));
    }
}

fn digest(file: &Path) -> String {
    hex(&Sha256::digest(std::fs::read(file).unwrap()))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// A state dir under `/tmp` on Unix, whatever `TMPDIR` names.
fn short() -> tempfile::TempDir {
    let root = if cfg!(unix) {
        PathBuf::from("/tmp")
    } else {
        std::env::temp_dir()
    };
    tempfile::tempdir_in(root).unwrap()
}

fn block_on<T>(test: impl Future<Output = T>) -> T {
    tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(test)
}

/// A loopback listener counting the connections it accepts.
fn listener() -> (SocketAddr, Arc<AtomicUsize>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let at = listener.local_addr().unwrap();
    let accepted = Arc::new(AtomicUsize::new(0));
    let counted = accepted.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            counted.fetch_add(1, Ordering::SeqCst);
            drop(stream);
        }
    });
    (at, accepted)
}

/// One byte appended to `file`.
fn swap(file: &Path) {
    let mut f = std::fs::OpenOptions::new().append(true).open(file).unwrap();
    f.write_all(b"\0").unwrap();
}

fn a_snapshot_swapped_after_arming_is_not_started() {
    for (swapped, what) in [("program", "program"), ("params.json", "parameters")] {
        let row = Row::armed(&json!({ "mode": "wait" }));
        let file = row.program().with_file_name(swapped);
        swap(&file);
        row.run(async |run| {
            let started = run.process().start().await;
            let why = started.expect_err("a swapped snapshot starts nothing");
            let changed = format!(
                "its {what} changed after you armed it: {} hashes {}, armed {}",
                file.display(),
                digest(&file),
                if what == "program" {
                    &row.start.program_digest
                } else {
                    &row.start.params_digest
                }
            );
            assert_eq!(why, format!("not started: {changed}"));
            assert_eq!(run.process().phase(), Phase::Off(why));
            assert!(!row.log().contains("started pid"), "{}", row.log());
            assert!(!row.file("pid").exists());
            assert!(!row.own().join("lines.jsonl").exists(), "nothing ran");
        });
    }
}

fn a_restart_hashes_the_snapshot_again() {
    let row = Row::armed(&json!({ "mode": "crash" }));
    row.run(async |run| {
        let process = run.process();
        assert_eq!(process.start().await, Ok(()));
        until_async("its counted exit", || process.phase() == Phase::Exited).await;
        swap(&row.program());
        let why = loop {
            let started = process.start().await;
            let why = started.expect_err("a restart of a swapped snapshot starts nothing");
            if !why.contains("it restarts on a call after") {
                break why;
            }
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        };
        assert!(
            why.starts_with("not started: its program changed after you armed it"),
            "{why}"
        );
        assert_eq!(row.log().matches("started pid").count(), 1, "{}", row.log());
    });
}

fn an_armed_child_reaches_no_host() {
    let (addr, accepted) = listener();
    let row = Row::armed(&json!({ "mode": "reach", "addr": addr.to_string() }));
    row.run(async |run| {
        run.process().start().await.unwrap();
        let report = row.written("report.json").await;
        assert_eq!(report, json!({ "proxy": null, "direct": false }));
        assert_eq!(accepted.load(Ordering::SeqCst), 0, "nothing reached {addr}");
    });
}

fn an_armed_child_writes_only_its_state() {
    let probe = short();
    let row = Row::armed(&json!({ "mode": "wait" }));
    let snapshot = row.program().with_file_name("planted");
    let data = row.plugin.home.join("data");
    std::fs::create_dir_all(&data).unwrap();
    let outside = [
        snapshot,
        data.join("planted"),
        row.own().with_file_name("row.json"),
        row.state.join("escaped"),
        row.plugin.code.join("planted"),
        common::real(probe.path()).join("planted"),
    ];
    let mut files = vec![row.own().join("own")];
    files.extend(outside.iter().cloned());
    let row = row.with(&json!({ "mode": "write", "files": files }));
    row.run(async |run| {
        run.process().start().await.unwrap();
        let wrote = row.written("report.json").await["wrote"].clone();
        assert_eq!(wrote[0], true, "its own state: {wrote}");
        for file in &outside {
            assert!(!file.exists(), "{} written", file.display());
        }
    });
}

fn an_armed_child_is_handed_no_token_and_no_path() {
    let row = Row::armed(&json!({ "mode": "wait" }));
    std::fs::write(row.state.join("wire-token"), "a-wire-token").unwrap();
    let state = row.state.clone();
    let row = row.with(&json!({ "mode": "report", "state": state }));
    row.run(async |run| {
        run.process().start().await.unwrap();
        let report = row.written("report.json").await;
        let own = json!(row.own());
        assert_eq!(report["cwd"], own);
        assert_eq!(report["args"], json!([row.program()]), "its program alone");
        let env = report["env"].as_object().unwrap();
        // `PWD`, where its backend's shell sets it, is its working directory;
        // `SHLVL`, and `SHELL` naming it, where that shell is `/bin/sh` (macOS), are the shell's own;
        // on macOS, the user's text encoding, as launchd gives every process.
        let mut names: Vec<&str> = (env.keys().map(String::as_str))
            .filter(|name| *name != "PWD" || env[*name] != own)
            .filter(|name| *name != "SHLVL" || cfg!(target_os = "linux"))
            .filter(|name| {
                *name != "SHELL" || cfg!(target_os = "linux") || env[*name] != json!("/bin/sh")
            })
            .filter(|name| *name != "__CF_USER_TEXT_ENCODING" || !cfg!(target_os = "macos"))
            .collect();
        names.sort_unstable();
        assert_eq!(names, ["HOME", "TMPDIR"], "{env:?}");
        assert_eq!(env["HOME"], own);
        assert_eq!(env["TMPDIR"], own);
        assert_eq!(report["read_wire_token"], false);
        // Bubblewrap starts it in a pid and a user namespace of its own (`--unshare-pid`, `--unshare-user`).
        if cfg!(target_os = "linux") {
            let ours = namespaces();
            for ns in ["pid", "user"] {
                let theirs = &report["namespaces"][ns];
                assert!(
                    theirs.is_string() && *theirs != ours[ns],
                    "the armed child ran in {ns} namespace {theirs}, not one of its own beside ours, {}: bubblewrap did not confine it",
                    ours[ns]
                );
            }
        }
    });
}

fn the_armed_childs_ninth_ask_is_dropped() {
    let row = Row::armed(&json!({ "mode": "asks" }));
    row.run(async |run| {
        let process = run.process();
        let dropped = "dropped ask 9: 8 asks unanswered or untaken";
        let heard = Arc::new(Mutex::new(false));
        let hears = heard.clone();
        process.on_health(move |told| {
            if matches!(&told, Told::Line(line) if line.contains(dropped)) {
                *hears.lock().unwrap() = true;
            }
        });
        let held = Arc::new(tokio::sync::Semaphore::new(0));
        let gate = held.clone();
        process.on_ask(move |kind, _| -> Asked {
            let gate = gate.clone();
            Box::pin(async move {
                let _go = gate.acquire().await.unwrap();
                Ok(json!({ "kind": kind }))
            })
        });
        process.start().await.unwrap();
        until_async("the ninth ask dropped", || *heard.lock().unwrap()).await;
        assert!(row.log().contains(dropped), "{}", row.log());
        held.add_permits(8);
        let mut answers = row
            .written("answers.json")
            .await
            .as_array()
            .unwrap()
            .clone();
        answers.sort_by_key(|a| a["ask"].as_u64());
        let want: Vec<Value> = (1..=8)
            .map(|n| json!({ "ask": n, "ok": { "kind": "facts" } }))
            .collect();
        assert_eq!(answers, want, "the ninth has no answer");
        assert_eq!(process.phase(), Phase::Live, "one drop is no exit");
    });
}

fn an_armed_child_line_past_max_line_is_an_exit() {
    let row = Row::armed(&json!({ "mode": "huge" }));
    row.run(async |run| {
        let process = run.process();
        process.start().await.unwrap();
        until_async("its exit", || process.phase() != Phase::Live).await;
        assert_eq!(process.phase(), Phase::Exited, "counted: a delay is owed");
        let said = "taji: exited (sent a line over 16 MiB)";
        assert!(row.log().contains(said), "{}", row.log());
    });
}

fn park_is_a_call_answered_by_id() {
    let row = Row::armed(&json!({ "mode": "park" }));
    row.run(async |run| {
        let process = run.process();
        process.start().await.unwrap();
        // Joined in this order, the park is written before the seated.
        let (park, seated) = tokio::join!(
            process.call("park", json!({ "deadline_ms": 30000 })),
            process.call("seated", json!({ "key": KEY })),
        );
        assert_eq!((park, seated), (Ok(Value::Null), Ok(Value::Null)));
        let calls: Vec<Value> = row.kept("in").into_iter().skip(1).collect();
        assert_eq!(calls.len(), 2, "both calls kept in its state: {calls:?}");
        let (p, s) = (&calls[0]["id"], &calls[1]["id"]);
        assert_eq!(
            calls,
            [
                json!({ "id": p, "park": { "deadline_ms": 30000 } }),
                json!({ "id": s, "seated": { "key": KEY } }),
            ]
        );
        let out: Vec<Value> = row.kept("out").into_iter().skip(1).collect();
        assert_eq!(
            out,
            [
                json!({ "id": s, "ok": null }),
                json!({ "id": p, "ok": null })
            ],
            "answered last, the park still answers its own call"
        );
    });
}

fn an_armed_childs_bad_hello_is_a_counted_exit() {
    let row = Row::armed(&json!({ "mode": "wait" }));
    let said = json!({ "hello": "taji-plugin/1", "id": "acme" });
    std::fs::write(row.own().join("hello"), said.to_string()).unwrap();
    row.run(async |run| {
        let process = run.process();
        let started = process.start().await;
        let why = started.expect_err("a bad hello starts no run");
        let want = format!(
            "{KEY} exited (its first line must be {{\"hello\": \"taji-automation/1\"}}; got {said}; see {})",
            row.file("log").display()
        );
        assert_eq!(why, want);
        assert_eq!(process.phase(), Phase::Exited, "counted, not off");
    });
}

/// Moves the paused clock by `by`.
async fn advance(by: std::time::Duration) {
    tokio::time::pause();
    tokio::time::advance(by).await;
    tokio::time::resume();
}

/// Each turn off `run` tells.
fn offs(run: &ArmedRun) -> Arc<Mutex<Vec<Off>>> {
    let offs = Arc::new(Mutex::new(Vec::new()));
    let told = offs.clone();
    run.on_off(move |off| told.lock().unwrap().push(off));
    offs
}

/// A `crash` child started and exited five times, each delay it owes passed.
async fn crashed_five(process: &taji_host::Process) {
    for owed in [1, 2, 4, 8, 0] {
        assert_eq!(process.start().await, Ok(()));
        until_async("its exit", || process.phase() != Phase::Live).await;
        advance(std::time::Duration::from_secs(owed)).await;
    }
}

/// An armed row's fifth exit in ten minutes turns its lane off until it is
/// resumed, and says so: no boot of Taji resumes it.
fn an_armed_childs_fifth_exit_is_off_until_it_is_resumed() {
    let row = Row::armed(&json!({ "mode": "crash" }));
    row.run_clocked(async |run| {
        let (process, offs) = (run.process(), offs(run));
        crashed_five(process).await;
        let off = format!(
            "{KEY} exited (exit code 3), its 5th exit in 10 minutes; off until you resume it"
        );
        assert_eq!(process.status(), Err(off.clone()));
        assert_eq!(*offs.lock().unwrap(), [Off::Exits(off)]);
    });
}

/// `anew` turns an off lane idle with no exit counted: it starts again, and
/// its next exit owes the first delay.
fn anew_starts_an_off_armed_child_again() {
    let row = Row::armed(&json!({ "mode": "crash" }));
    row.run_clocked(async |run| {
        let process = run.process();
        crashed_five(process).await;
        run.anew();
        assert_eq!(process.phase(), Phase::Idle);
        assert_eq!(process.start().await, Ok(()));
        until_async("its exit", || process.phase() != Phase::Live).await;
        assert_eq!(process.phase(), Phase::Exited, "its first exit since");
        assert_eq!(row.log().matches("started pid").count(), 6, "{}", row.log());
    });
}

/// A start whose snapshot no longer hashes to what was armed is told as
/// changed, apart from a start the spawn refused.
fn a_snapshot_not_as_armed_is_told_changed() {
    let row = Row::armed(&json!({ "mode": "wait" }));
    swap(&row.program().with_file_name("params.json"));
    row.run(async |run| {
        let offs = offs(run);
        let why = run.process().start().await.expect_err("nothing started");
        assert!(why.contains("changed after you armed it"), "{why}");
        assert_eq!(*offs.lock().unwrap(), [Off::Changed(why)]);
    });
}

#[cfg(windows)]
fn an_armed_child_on_windows_is_refused_until_its_sandbox_is_probed() {
    let row = Row::armed(&json!({ "mode": "wait" }));
    let refusal = armed(
        &row.plugin,
        &Ok(taji_host::Backend::ProcessContainer),
        row.start.clone(),
    )
    .err()
    .unwrap();
    assert_eq!((refusal.status, refusal.error.as_str()), (503, "sandbox"));
}

/// The SDK's armed child on the host's armed run: its hello, its `seated`,
/// a decide and two places, a feed of two facts, a SIGKILL with its second
/// place unanswered, then a restart that sends the same decision and only
/// the unplaced intent, resumes its feed after its kept cursor, and answers a
/// park. The host's spawn, sandbox, hello, ask, order-feed framing and calls
/// are real; the kernel's lane (its `seated`, its door's answers and its
/// facts) is played here, as `taji`'s lane would answer.
fn the_sdks_armed_child_resumes_its_decision_and_feed_after_a_kill() {
    let row = Row::armed(&json!({ "mode": "sdk" }));
    std::fs::write(row.own().join("sdk"), "").unwrap();
    row.run(async |run| {
        let process = run.process();
        // As `taji`'s lane says it: classes as words, limits by underlying.
        let seated = json!({
            "key": KEY, "desk": "desk", "name": "buy", "account": "sim-1", "side": "sim",
            "bound": true, "why": null,
            "orders": { "classes": ["equity"], "kinds": ["market"], "reprice": false },
            "reads": [],
            "caps": {
                "notional_cap": "1000", "max_contracts": "1", "max_future_contracts": "0",
                "max_intents_per_minute": 6, "max_ref_price_age_ms": 5000,
                "position_limits": { "SPY": "10" },
            },
            "through": { "n": 0, "at": null }, "open": [],
        });
        process.greet(move || serde_json::Map::from_iter([("seated".to_owned(), seated.clone())]));
        let asked = Arc::new(Mutex::new(Vec::<(String, Value)>::new()));
        let asks = asked.clone();
        process.on_ask(move |kind, body| -> Asked {
            let places = {
                let mut asks = asks.lock().unwrap();
                asks.push((kind.clone(), body.clone()));
                asks.iter().filter(|(k, _)| k == "place").count()
            };
            Box::pin(async move {
                match kind.as_str() {
                    "decide" => Ok(json!({ "at": "2026-12-15T15:00:00Z" })),
                    // The first run's second place is never answered: it is killed waiting.
                    "place" if places == 2 => std::future::pending().await,
                    "place" => {
                        let intent = &body["intent"];
                        let outcome = json!({ "Accepted": { "intent_id": intent } });
                        Ok(json!({ "intent_id": intent, "outcome": outcome, "held": false }))
                    }
                    other => panic!("no `{other}` asked"),
                }
            })
        });
        let fed = Arc::new(Mutex::new(Vec::<(Value, mpsc::Sender<Fed>)>::new()));
        let feeds = fed.clone();
        process.on_order_feed(move |kind, body| {
            assert_eq!(kind, "feed");
            let (tx, rx) = mpsc::channel(FED_DEPTH);
            feeds.lock().unwrap().push((body, tx));
            Ok(rx)
        });
        let at = |m: u64| json!({ "n": m, "at": format!("2026-12-15T15:00:0{m}Z") });
        let fact = |m: u64| json!({ "Filled": { "n": m } });
        let feed = async |nth: usize| {
            until_async("its feed", || fed.lock().unwrap().len() > nth).await;
            fed.lock().unwrap()[nth].clone()
        };
        let asks = async |n: usize| {
            until_async(&format!("{n} asks"), || asked.lock().unwrap().len() >= n).await;
            asked.lock().unwrap().clone()
        };

        process.start().await.unwrap();
        let told = row.written("seated.json").await;
        assert_eq!(
            told,
            json!({ "classes": ["equity"], "limits": { "SPY": "10" } })
        );
        let (body, tx) = feed(0).await;
        assert_eq!(body, json!({ "after": null }));
        for m in [1, 2] {
            let line = json!({ "at": at(m), "fact": fact(m) });
            tx.send(Fed::Line(line)).await.unwrap();
        }
        assert_eq!(row.written("facts.json").await, json!([fact(1), fact(2)]));
        let first = asks(3).await;
        let kinds: Vec<&str> = first.iter().map(|(k, _)| k.as_str()).collect();
        assert_eq!(kinds, ["decide", "place", "place"]);
        let (decided, placed) = (&first[0].1, &first[2].1);
        let intents = decided["intents"].as_array().unwrap();
        assert_eq!(
            decided,
            &json!({ "id": "open", "intents": intents, "decision": "buy", "detail": null })
        );
        assert_eq!(first[1].1["intent"], intents[0]);
        assert_eq!(
            placed,
            &json!({ "decision": "open", "intent": intents[1], "order": buy() })
        );

        let pid = std::fs::read_to_string(row.file("pid")).unwrap();
        let pid = pid.split_whitespace().next().unwrap().to_owned();
        let killed = std::process::Command::new("kill")
            .args(["-9", &pid])
            .status()
            .unwrap();
        assert!(killed.success());
        until_async("its exit", || process.phase() != Phase::Live).await;
        std::fs::remove_file(row.own().join("facts.json")).unwrap();
        while let Err(why) = process.start().await {
            assert!(why.contains("it restarts on a call after"), "{why}");
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }

        let again = asks(5).await;
        assert_eq!(
            again[3],
            ("decide".to_owned(), decided.clone()),
            "the same ids"
        );
        assert_eq!(
            again[4],
            ("place".to_owned(), placed.clone()),
            "its unplaced alone"
        );
        let (body, tx) = feed(1).await;
        assert_eq!(body, json!({ "after": at(2) }), "after its kept cursor");
        let line = json!({ "at": at(3), "fact": fact(3) });
        tx.send(Fed::Line(line)).await.unwrap();
        assert_eq!(row.written("facts.json").await, json!([fact(3)]));
        let parked = process.call("park", json!({ "deadline_ms": 30000 })).await;
        assert_eq!(parked, Ok(Value::Null));
        assert_eq!(
            row.written("parked.json").await,
            json!({ "deadline_ms": 30000 })
        );
        assert_eq!(asked.lock().unwrap().len(), 5, "nothing asked twice");
    });
}
