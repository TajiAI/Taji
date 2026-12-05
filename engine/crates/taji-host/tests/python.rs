//! Python processes on Taji's interpreter (`TAJI_PYTHON`, else the repo's
//! `.python`), confined by this OS's sandbox: a plugin script and a source's
//! worker. `python_gate.sh` runs them.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use serde_json::{Value, json};
use taji_host::{Asked, Asks, Process, Runtime, Spec};
use taji_plugin::Refusal;
use taji_plugin::vendor::python::{self, CallError, Module, Worker};

fn runtime() -> Runtime {
    let home = std::env::var_os("TAJI_PYTHON").map_or_else(
        || PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../.python"),
        PathBuf::from,
    );
    Runtime::at(home).unwrap()
}

fn block_on<T>(test: impl Future<Output = T>) -> T {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(test)
}

fn no_asks() -> Asks {
    Asks {
        get: Arc::new(|_, _| Box::pin(async { (503, String::new(), Vec::new()) })),
        stream: Arc::new(|_, _, _| Err(Refusal::new(503, "starting", "nothing streams here"))),
    }
}

/// A plugin `main.py` in `plugins/py`, found as the kernel finds it.
fn plugin(plugins: &Path, state: &Path, script: &str) -> taji_host::Hosted {
    plugin_with(plugins, state, "", script)
}

/// `plugin` whose manifest ends with `more`.
fn plugin_with(plugins: &Path, state: &Path, more: &str, script: &str) -> taji_host::Hosted {
    let dir = plugins.join("py");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("taji-plugin.toml"),
        format!(
            r#"
id = "py"
name = "Py"
version = "0.1.0"
taji = ">=0.1, <0.2"

[process]
run = ["main.py"]
python = {{}}

[[kernel.verbs]]
route = "py/say"
description = "Says."
schema = {{ type = "object" }}
scopes = ["local"]
{more}"#
        ),
    )
    .unwrap();
    std::fs::write(dir.join("main.py"), script).unwrap();
    let mut found = taji_host::discover(
        plugins,
        state,
        &Ok(runtime()),
        taji_host::sandbox::probe,
        no_asks(),
    );
    found.pop().unwrap().map_err(|(_, why)| why).unwrap()
}

const SAY: &str = r#"
import taji

p = taji.plugin()


@p.verb("py/say")
def say(args, bindings):
    print("said on fd 1")
    return {"said": args["text"]}


p.run()
"#;

fn say(text: &str) -> Value {
    json!({ "route": "py/say", "bindings": {}, "args": { "text": text } })
}

fn worker(state: &Path) -> Process {
    Process::new(worker_spec(state), &taji_host::sandbox::probe())
}

fn worker_spec(state: &Path) -> Spec {
    let rt = runtime();
    Spec {
        id: "worker".into(),
        argv: rt.argv("--worker"),
        code: rt.home.clone(),
        home: state.join("plugins/worker"),
        call_timeout: Duration::from_secs(30),
        hosts: Vec::new(),
        installed: false,
        relay: None,
        read: Vec::new(),
        env: Vec::new(),
        python: Some((rt, None)),
    }
}

const LANES: Module = Module {
    key: "taji_lanes",
    file: "lanes.py",
    source: std::borrow::Cow::Borrowed(
        "import threading\n\ndef add(a, b):\n    return a + b\n\ndef lane():\n    return threading.current_thread().name\n",
    ),
};
const WAIT: Duration = Duration::from_secs(30);

#[test]
#[ignore = "runs Python: python_gate.sh"]
fn a_python_plugin_says_hello_and_answers_a_verb() {
    let (plugins, state) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let hosted = plugin(plugins.path(), state.path(), SAY);
    block_on(async {
        let said = hosted.process().call("verb", say("hi")).await.unwrap();
        assert_eq!(said, json!({ "said": "hi" }));
        let refused = hosted
            .process()
            .call("subscribe", json!({}))
            .await
            .unwrap_err();
        assert_eq!(
            (refused.status, refused.error.as_str()),
            (400, "unknown_kind")
        );
        hosted.process().stop().await;
    });
}

fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap().flatten() {
        let (src, dst) = (entry.path(), to.join(entry.file_name()));
        if src.is_dir() {
            copy_dir(&src, &dst);
        } else {
            std::fs::copy(&src, &dst).unwrap();
        }
    }
}

/// A plugin with a `lock` lays its environment from PyPI: `python_gate.sh`'s online legs start those.
#[test]
#[ignore = "runs Python: python_gate.sh"]
fn every_lockless_python_plugin_in_the_tree_says_hello() {
    let tree = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../plugins");
    let mut found: Vec<PathBuf> = std::fs::read_dir(&tree)
        .unwrap()
        .flatten()
        .map(|entry| entry.path())
        .filter(|dir| {
            std::fs::read_to_string(dir.join("taji-plugin.toml"))
                .ok()
                .and_then(|text| taji_plugin::Manifest::try_parse(&text).ok())
                .and_then(|m| m.process?.python)
                .is_some_and(|python| python.lock.is_none())
        })
        .collect();
    found.sort();
    assert!(
        !found.is_empty(),
        "no lockless Python plugin under {}",
        tree.display()
    );
    let mut failed = Vec::new();
    for code in &found {
        let id = code.file_name().unwrap().to_string_lossy().into_owned();
        let (plugins, state) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        copy_dir(code, &plugins.path().join(&id));
        let hosted = taji_host::discover(
            plugins.path(),
            state.path(),
            &Ok(runtime()),
            taji_host::sandbox::probe,
            no_asks(),
        )
        .pop()
        .unwrap();
        let why = match hosted {
            Err((_, why)) => Some(why),
            Ok(hosted) => block_on(async {
                let started = hosted.process().start().await;
                hosted.process().stop().await;
                started.err()
            }),
        };
        if let Some(why) = why {
            let log = std::fs::read_to_string(state.path().join("plugins").join(&id).join("log"))
                .unwrap_or_default();
            let lines: Vec<&str> = log.lines().collect();
            let tail = lines[lines.len().saturating_sub(20)..].join("\n");
            failed.push(format!("{id}: {why}\n{tail}"));
        }
    }
    assert!(failed.is_empty(), "{}", failed.join("\n\n"));
}

#[test]
#[ignore = "runs Python: python_gate.sh"]
fn a_planted_module_in_data_is_not_imported() {
    let (plugins, state) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let hosted = plugin(plugins.path(), state.path(), SAY);
    // `data` is its `HOME`, which it writes: `-I` keeps the user site under it off `sys.path`, so
    // neither `usercustomize` runs nor `taji`'s `import json` finds the plant.
    let site = state
        .path()
        .join("plugins/py/data/.local/lib/python3.15/site-packages");
    std::fs::create_dir_all(&site).unwrap();
    for planted in ["json.py", "usercustomize.py"] {
        std::fs::write(site.join(planted), "raise SystemExit('planted')\n").unwrap();
    }
    block_on(async {
        let said = hosted.process().call("verb", say("hi")).await.unwrap();
        assert_eq!(said, json!({ "said": "hi" }));
        hosted.process().stop().await;
    });
    let log = std::fs::read_to_string(state.path().join("plugins/py/log")).unwrap();
    assert!(!log.contains("planted"), "{log}");
}

#[test]
#[ignore = "runs Python: python_gate.sh"]
fn stdout_writes_land_in_the_log_not_the_protocol() {
    let (plugins, state) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let hosted = plugin(
        plugins.path(),
        state.path(),
        &format!("print('loaded on fd 1')\n{SAY}"),
    );
    block_on(async {
        for text in ["one", "two"] {
            let said = hosted.process().call("verb", say(text)).await.unwrap();
            assert_eq!(said, json!({ "said": text }));
        }
        hosted.process().stop().await;
    });
    let log = std::fs::read_to_string(state.path().join("plugins/py/log")).unwrap();
    assert!(
        log.contains("loaded on fd 1") && log.contains("said on fd 1"),
        "{log}"
    );
}

#[test]
#[ignore = "runs Python: python_gate.sh"]
fn a_worker_loads_a_module_and_calls_it_by_lane() {
    let state = tempfile::tempdir().unwrap();
    let process = worker(state.path());
    let w = Worker::over(Arc::new(process.clone()));
    block_on(async {
        let sum: i64 = w.call(&LANES, "add", json!([2, 3]), WAIT).await.unwrap();
        assert_eq!(sum, 5);
        let fore: String = w.call(&LANES, "lane", json!([]), WAIT).await.unwrap();
        assert_eq!(fore, "fore");
        let behind: String = python::background("behind", w.call(&LANES, "lane", json!([]), WAIT))
            .await
            .unwrap();
        assert_eq!(behind, "behind");
        let failed = w
            .call::<Value>(&LANES, "add", json!([2, "x"]), WAIT)
            .await
            .unwrap_err();
        assert!(
            matches!(&failed, CallError::Python(why) if why.starts_with("TypeError: ")),
            "{failed}"
        );
        assert_eq!(w.data(), state.path().join("plugins/worker/data"));
        process.stop().await;
    });
}

/// Seatbelt keeps a worker from `trustd`, which every TLS check through
/// macOS's trust store asks, so behind its proxy the first-party lock's
/// client checks against the system's roots as a file.
#[cfg(target_os = "macos")]
#[test]
#[ignore = "runs Python: python_gate.sh"]
fn a_proxied_worker_checks_tls_against_the_system_roots_file() {
    const TRUST: Module = Module {
        key: "taji_trust",
        file: "trust.py",
        source: std::borrow::Cow::Borrowed(
            "import httpcore2\n\ndef trust():\n    ctx = httpcore2.default_ssl_context()\n    kind = type(ctx).__module__\n    return [kind, ctx.cert_store_stats()['x509_ca'] if kind == 'ssl' else 0]\n",
        ),
    };
    let state = tempfile::tempdir().unwrap();
    let lock = state.path().join("first-party.lock");
    std::fs::write(&lock, python::LOCK).unwrap();
    let spec = Spec {
        hosts: vec!["pypi.org".into()],
        python: Some((runtime(), Some(lock))),
        ..worker_spec(state.path())
    };
    let process = Process::new(spec, &taji_host::sandbox::probe());
    let w = Worker::over(Arc::new(process.clone()));
    block_on(async {
        let (kind, roots): (String, u64) = w.call(&TRUST, "trust", json!([]), WAIT).await.unwrap();
        assert_eq!(kind, "ssl");
        assert!(roots > 0, "{roots}");
        process.stop().await;
    });
}

#[test]
#[ignore = "runs Python: python_gate.sh"]
fn a_workers_python_error_lands_in_its_log() {
    let state = tempfile::tempdir().unwrap();
    let process = worker(state.path());
    let w = Worker::over(Arc::new(process.clone()));
    block_on(async {
        let failed = w.call::<Value>(&LANES, "add", json!([2, "x"]), WAIT).await;
        assert!(matches!(failed, Err(CallError::Python(_))), "{failed:?}");
        process.stop().await;
    });
    let log = std::fs::read_to_string(state.path().join("plugins/worker/log")).unwrap();
    assert!(
        log.contains("Traceback") && log.contains("in add") && log.contains("TypeError: "),
        "{log}"
    );
}

#[test]
#[ignore = "runs Python: python_gate.sh"]
fn a_restarted_worker_answers_no_module() {
    let state = tempfile::tempdir().unwrap();
    let process = worker(state.path());
    let w = Worker::over(Arc::new(process.clone()));
    let unloaded = json!({ "module": "taji_lanes", "lane": "fore", "name": "add", "args": [1, 2] });
    let (exited, mut exits) = tokio::sync::mpsc::unbounded_channel();
    process.on_life(move |life| {
        if matches!(life, taji_host::process::Life::Exited) {
            let _ = exited.send(());
        }
    });
    block_on(async {
        let refused = process.call("call", unloaded.clone()).await.unwrap_err();
        assert_eq!((refused.status, refused.error.as_str()), (404, "no_module"));
        let sum: i64 = w.call(&LANES, "add", json!([1, 2]), WAIT).await.unwrap();
        assert_eq!(sum, 3);

        let pid = std::fs::read_to_string(state.path().join("plugins/worker/pid")).unwrap();
        let pid = pid.split(' ').next().unwrap().to_string();
        #[cfg(unix)]
        let killed = std::process::Command::new("kill")
            .args(["-9", &pid])
            .status();
        // Git Bash's `kill` signals no Windows pid.
        #[cfg(windows)]
        let killed = std::process::Command::new("taskkill")
            .args(["/F", "/PID", &pid])
            .stdout(std::process::Stdio::null())
            .status();
        assert!(killed.unwrap().success());
        // Seen, not assumed: under bwrap the pid may be the wrapper's, its Python still answering a moment.
        tokio::time::timeout(WAIT, exits.recv())
            .await
            .unwrap()
            .unwrap();
        let gone = process.call("call", unloaded.clone()).await.unwrap_err();
        assert_eq!((gone.status, gone.error.as_str()), (502, "plugin_exited"));

        let end = tokio::time::Instant::now() + WAIT;
        let refused = loop {
            let refused = process.call("call", unloaded.clone()).await.unwrap_err();
            if refused.error != "plugin_exited" || tokio::time::Instant::now() > end {
                break refused;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        };
        assert_eq!((refused.status, refused.error.as_str()), (404, "no_module"));
        let sum: i64 = w.call(&LANES, "add", json!([1, 2]), WAIT).await.unwrap();
        assert_eq!(sum, 3);
        process.stop().await;
    });
}

/// A source of `bars`, read and live, as `plugins/pyfeed` declares it.
const BARS_SOURCE: &str = r#"
[[sources]]
id = "py"
reads = [
  { class = "crypto", product = "bars", span = "history" },
  { class = "crypto", product = "bars", span = "live", delay_s = 0 },
]
bars = { timeframes = ["1m"] }
"#;

/// What the plugin sends the kernel, as `(key, value)`.
fn heard(hosted: &taji_host::Hosted) -> tokio::sync::mpsc::UnboundedReceiver<(String, Value)> {
    let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
    hosted.process().on_message(move |key, value| {
        let _ = tx.send((key.to_string(), value.clone()));
    });
    rx
}

#[test]
#[ignore = "runs Python: python_gate.sh"]
fn a_stream_that_raises_ends_only_its_own_sub() {
    let (plugins, state) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let script = r#"
import asyncio
import taji

p = taji.plugin()


@p.verb("py/say")
def say(args, bindings):
    return {}


@p.read("bars")
def bars(ask):
    return []


@p.stream
async def stream(sub):
    if sub["sub"] == "bad":
        raise ValueError("boom")
    while True:
        p.push(sub["sub"], [])
        await asyncio.sleep(0.1)


p.run()
"#;
    let hosted = plugin_with(plugins.path(), state.path(), BARS_SOURCE, script);
    let mut rx = heard(&hosted);
    block_on(async {
        let subs = json!({ "subs": [{ "sub": "bad" }, { "sub": "sibling" }] });
        hosted.process().call("subscribe", subs).await.unwrap();
        let mut ends = Vec::new();
        let mut pushes_after_end = 0;
        while pushes_after_end < 3 {
            let (key, value) = tokio::time::timeout(WAIT, rx.recv())
                .await
                .unwrap()
                .unwrap();
            match key.as_str() {
                "end" => ends.push((
                    value["sub"].clone(),
                    value["status"].clone(),
                    value["reason"].clone(),
                )),
                "push" if !ends.is_empty() && value["sub"] == "sibling" => pushes_after_end += 1,
                _ => {}
            }
        }
        assert_eq!(
            ends,
            [(json!("bad"), json!(500), json!("ValueError: boom"))]
        );
        hosted.process().stop().await;
    });
}

#[test]
#[ignore = "runs Python: python_gate.sh"]
fn a_subscribe_starts_and_cancels_only_the_subs_that_changed() {
    let (plugins, state) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let script = r#"
import asyncio
import os
import taji

p = taji.plugin()


@p.verb("py/say")
def say(args, bindings):
    return {}


@p.read("bars")
def bars(ask):
    return []


def note(what):
    with open(os.path.join(os.environ["HOME"], "events.log"), "a") as log:
        log.write(what + "\n")


@p.stream
async def stream(sub):
    note(f"start {sub['sub']}")
    try:
        await asyncio.sleep(3600)
    except asyncio.CancelledError:
        note(f"cancel {sub['sub']}")
        raise


p.run()
"#;
    let hosted = plugin_with(plugins.path(), state.path(), BARS_SOURCE, script);
    let log = state.path().join("plugins/py/data/events.log");
    let events = || -> Vec<String> {
        let mut lines: Vec<String> = std::fs::read_to_string(&log)
            .unwrap_or_default()
            .lines()
            .map(str::to_string)
            .collect();
        lines.sort();
        lines
    };
    let until = async |want: &[&str]| {
        let end = tokio::time::Instant::now() + WAIT;
        while events() != want {
            assert!(
                tokio::time::Instant::now() < end,
                "{:?} is not {want:?}",
                events()
            );
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    };
    block_on(async {
        let set = |ids: &[&str]| json!({ "subs": ids.iter().map(|id| json!({ "sub": id })).collect::<Vec<_>>() });
        hosted
            .process()
            .call("subscribe", set(&["a", "b"]))
            .await
            .unwrap();
        until(&["start a", "start b"]).await;
        hosted
            .process()
            .call("subscribe", set(&["b", "c"]))
            .await
            .unwrap();
        until(&["cancel a", "start a", "start b", "start c"]).await;
        tokio::time::sleep(Duration::from_millis(300)).await;
        assert_eq!(events(), ["cancel a", "start a", "start b", "start c"]);
        hosted.process().call("subscribe", set(&[])).await.unwrap();
        until(&[
            "cancel a", "cancel b", "cancel c", "start a", "start b", "start c",
        ])
        .await;
        hosted.process().stop().await;
    });
}

#[test]
#[ignore = "runs Python: python_gate.sh"]
fn run_refuses_a_manifest_read_with_no_handler() {
    let (plugins, state) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let script = r#"
import taji

p = taji.plugin()


@p.verb("py/say")
def say(args, bindings):
    return {}


p.run()
"#;
    let hosted = plugin_with(plugins.path(), state.path(), BARS_SOURCE, script);
    block_on(async {
        hosted.process().call("verb", say("hi")).await.unwrap_err();
        hosted.process().stop().await;
    });
    let log = std::fs::read_to_string(state.path().join("plugins/py/log")).unwrap();
    assert!(
        log.contains("needs a handler it does not register: read bars, stream"),
        "{log}"
    );
}

#[test]
#[ignore = "runs Python: python_gate.sh"]
fn a_plugin_gets_a_product_and_its_refusal() {
    let (plugins, state) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let script = r#"
import base64
import taji

p = taji.plugin()


@p.verb("py/say")
async def say(args, bindings):
    got = await p.get(args["text"], "symbols=TOY")
    return {"status": got["status"], "body": base64.b64decode(got["body_b64"]).decode()}


p.run()
"#;
    let hosted = plugin(plugins.path(), state.path(), script);
    hosted.process().on_ask(|kind, body| -> Asked {
        Box::pin(async move {
            assert_eq!(kind, "get");
            match body["product"].as_str().unwrap() {
                "bars" => Ok(json!({
                    "status": 200,
                    "content_type": "text/plain",
                    "body_b64": "aGVsbG8=",
                })),
                other => Err(Refusal::new(403, "not_granted", format!("no `{other}`"))),
            }
        })
    });
    block_on(async {
        let got = hosted.process().call("verb", say("bars")).await.unwrap();
        assert_eq!(got, json!({ "status": 200, "body": "hello" }));
        let refused = hosted
            .process()
            .call("verb", say("quotes"))
            .await
            .unwrap_err();
        assert_eq!(
            (refused.status, refused.error.as_str()),
            (403, "not_granted")
        );
        hosted.process().stop().await;
    });
}
