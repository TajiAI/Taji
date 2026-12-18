//! Python processes on Taji's interpreter (`TAJI_PYTHON`, else the repo's
//! `.python`), confined by this OS's sandbox: a plugin script and a source's
//! worker. `python_gate.sh` runs them.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use serde_json::{Value, json};
use taji_host::{Asked, Asks, Kind, Process, Runtime, Spec};
use taji_plugin::vendor::python::{self, CallError, Module, Worker};
use taji_plugin::{Manifest, Refusal};

#[path = "common/logs.rs"]
mod logs;

/// Moves the paused clock by `by`: past a first exit's owed delay.
async fn advance(by: Duration) {
    tokio::time::pause();
    tokio::time::advance(by).await;
    tokio::time::resume();
}

fn runtime() -> Runtime {
    let home = std::env::var_os("TAJI_PYTHON").map_or_else(
        || PathBuf::from(env!("TAJI_CHECKOUT")).join(".python"),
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
        stream: Arc::new(|_, _, _, _| Err(Refusal::new(503, "starting", "nothing streams here"))),
        scan: Arc::new(|_| {
            Box::pin(async {
                Err(taji_plugin::Refusal::new(
                    503,
                    "starting",
                    "nothing scans here",
                ))
            })
        }),
        held: Arc::new(|_| {
            Box::pin(async {
                Err(taji_plugin::Refusal::new(
                    503,
                    "starting",
                    "nothing is held here",
                ))
            })
        }),
        buy: Arc::new(|_| Box::pin(async { (503, String::new(), Vec::new()) })),
        document: Arc::new(|_, _| Box::pin(async { (503, String::new(), Vec::new()) })),
        desks: Arc::new(Vec::new),
        records: false,
        orders: Arc::new(|_, _, _| {
            Box::pin(async {
                Err(taji_plugin::Refusal::new(
                    503,
                    "starting",
                    "nothing places here",
                ))
            })
        }),
        order_feeds: Arc::new(|_, _, _| {
            Err(taji_plugin::Refusal::new(
                503,
                "starting",
                "nothing feeds here",
            ))
        }),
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
taji = ">=0.4, <0.5"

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
    Process::new(worker_spec(state), &taji_host::sandbox::probe(false))
}

fn worker_spec(state: &Path) -> Spec {
    let rt = runtime();
    Spec {
        id: "worker".into(),
        argv: rt.argv("--worker"),
        code: rt.home.clone(),
        home: state.join("plugins/worker"),
        state: state.to_path_buf(),
        call_timeout: HANG,
        hosts: Vec::new(),
        installed: false,
        relay: None,
        read: Vec::new(),
        env: Vec::new(),
        python: Some((rt, None)),
        bun: None,
        ceiling: None,
        resolve: taji_host::proxy::system,
    }
}

const LANES: Module = Module {
    key: "taji_lanes",
    file: "lanes.py",
    source: std::borrow::Cow::Borrowed(
        "import threading\n\ndef add(a, b):\n    return a + b\n\ndef lane():\n    return threading.current_thread().name\n",
    ),
};
use taji_types::testing::HANG;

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
    let tree = Path::new(env!("TAJI_CHECKOUT")).join("plugins");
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
            let home = state.path().join("plugins").join(&id);
            let said = logs::said(&home.join("log"), &home.join("run"));
            failed.push(format!("{id}: {why}\n{said}"));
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
        let sum: i64 = w.call(&LANES, "add", json!([2, 3]), HANG).await.unwrap();
        assert_eq!(sum, 5);
        let fore: String = w.call(&LANES, "lane", json!([]), HANG).await.unwrap();
        assert_eq!(fore, "fore");
        let behind: String = python::background("behind", w.call(&LANES, "lane", json!([]), HANG))
            .await
            .unwrap();
        assert_eq!(behind, "behind");
        let failed = w
            .call::<Value>(&LANES, "add", json!([2, "x"]), HANG)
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
    let process = Process::new(spec, &taji_host::sandbox::probe(true));
    let w = Worker::over(Arc::new(process.clone()));
    block_on(async {
        let (kind, roots): (String, u64) = w.call(&TRUST, "trust", json!([]), HANG).await.unwrap();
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
        let failed = w.call::<Value>(&LANES, "add", json!([2, "x"]), HANG).await;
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
        let sum: i64 = w.call(&LANES, "add", json!([1, 2]), HANG).await.unwrap();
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
        tokio::time::timeout(HANG, exits.recv())
            .await
            .unwrap()
            .unwrap();
        let gone = process.call("call", unloaded.clone()).await.unwrap_err();
        assert_eq!((gone.status, gone.error.as_str()), (502, "plugin_exited"));

        advance(Duration::from_secs(1)).await;
        let refused = process.call("call", unloaded.clone()).await.unwrap_err();
        assert_eq!((refused.status, refused.error.as_str()), (404, "no_module"));
        let sum: i64 = w.call(&LANES, "add", json!([1, 2]), HANG).await.unwrap();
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
        None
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


ended = asyncio.Event()


@p.stream
async def stream(sub):
    if sub["sub"] == "bad":
        # Its waiters wake past this step, which sends its end.
        ended.set()
        raise ValueError("boom")
    await ended.wait()
    for _ in range(3):
        p.push(sub["sub"], [])
    await asyncio.Event().wait()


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
            let (key, value) = tokio::time::timeout(HANG, rx.recv())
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
        taji_types::testing::until_async(&format!("{want:?}"), || events() == want).await;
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
        // A `b` restarted would show again in the full list below.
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

#[test]
#[ignore = "runs Python: python_gate.sh"]
fn a_raise_reaches_the_caller_with_its_place() {
    let (plugins, state) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let script = "import taji\n\np = taji.plugin()\n\n\n@p.verb(\"py/say\")\ndef say(args, bindings):\n    raise ValueError(args[\"text\"])\n\n\np.run()\n";
    let hosted = plugin(plugins.path(), state.path(), script);
    block_on(async {
        let r = hosted
            .process()
            .call("verb", say("raised"))
            .await
            .unwrap_err();
        let at = taji_plugin::At {
            file: "main.py".into(),
            line: 8,
            column: 5,
        };
        assert_eq!(
            (r.status, r.error.as_str(), r.at),
            (500, "python", Some(at)),
            "{}",
            r.reason
        );
        hosted.process().stop().await;
    });
}

#[test]
#[ignore = "runs Python: python_gate.sh"]
fn a_raise_is_refused_with_its_place_in_the_plugins_own_files() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("taji-plugin.toml"),
        r#"
id = "py"
version = "0.1.0"

[process]
run = ["main.py"]
python = {}

[[kernel.verbs]]
route = "py/say"
"#,
    )
    .unwrap();
    std::fs::create_dir(dir.path().join("pkg")).unwrap();
    std::fs::write(
        dir.path().join("pkg/parse.py"),
        "import json\n\né = json.loads\n\n\ndef parse(text):\n    sign = \"é\"; return é(sign + text)\n",
    )
    .unwrap();
    std::fs::write(
        dir.path().join("main.py"),
        r#"import os
import taji
from pkg.parse import parse

p = taji.plugin(os.path.join(os.path.dirname(os.path.abspath(__file__)), "taji-plugin.toml"))


@p.verb("py/say")
def say(args, bindings):
    if args["text"] == "refuse":
        raise taji.Refused(400, "bad_args", "not that")
    return parse(args["text"])
"#,
    )
    .unwrap();
    // The SDK's test seam, `handle`, on Taji's interpreter: the protocol's answer as the plugin sends it.
    let handled = |text: &str| -> Value {
        let out = std::process::Command::new(runtime().interpreter())
            .args(["-I", "-c"])
            .arg(
                "import json, sys\nsys.path[:0] = sys.argv[1:3]\nimport main\n\
                 print(json.dumps(main.p.handle(sys.argv[3])))",
            )
            .arg(runtime().home.join("sdk"))
            .arg(dir.path())
            .arg(json!({ "id": 7, "verb": say(text) }).to_string())
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        serde_json::from_slice(&out.stdout).unwrap()
    };
    let raised = handled("$TOY");
    // Python counts the call's column in UTF-8 bytes, 24 of them before it: the column counts 23 characters.
    assert_eq!(
        raised[0]["refusal"]["at"],
        json!({ "file": "pkg/parse.py", "line": 7, "column": 24 }),
        "{raised}"
    );
    assert_eq!(raised[0]["refusal"]["error"], "python");
    let refused = handled("refuse");
    assert_eq!(
        refused,
        json!([{ "id": 7, "refusal": { "status": 400, "error": "bad_args", "reason": "not that" } }])
    );
}

/// The manifest of plugin `id` running `main.py` on Taji's Python, declaring `packages`, ending with `more`.
fn declaring(id: &str, packages: &[&str], more: &str) -> String {
    format!(
        r#"
id = "{id}"
name = "Py"
version = "0.1.0"
taji = ">=0.4, <0.5"

[process]
run = ["main.py"]

[process.python]
packages = {packages:?}

[[kernel.verbs]]
route = "{id}/say"
description = "Says."
schema = {{ type = "object" }}
scopes = ["local"]
{more}"#
    )
}

/// `manifest` and `main.py` in `<root>/<id>`, loaded as `kind` on `python`.
fn loaded(
    root: &Path,
    state: &Path,
    python: &Result<Runtime, String>,
    kind: Kind,
    (id, manifest): (&str, &str),
) -> Result<taji_host::Hosted, String> {
    let code = root.join(id);
    std::fs::create_dir_all(&code).unwrap();
    std::fs::write(code.join("taji-plugin.toml"), manifest).unwrap();
    std::fs::write(code.join("main.py"), IMPORTS).unwrap();
    taji_host::load(
        &code,
        state,
        python,
        &no_asks(),
        kind,
        taji_host::proxy::system,
        |_| Ok(taji_host::Backend::Unsandboxed),
    )
    .map_err(|(_, why)| why)
}

#[test]
fn a_plugin_not_written_here_declaring_packages_is_refused_naming_lock() {
    let (root, state) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    for kind in [Kind::Dev, Kind::Installed, Kind::Bundled] {
        let why = loaded(
            root.path(),
            state.path(),
            &Err("no Python here".into()),
            kind,
            ("py", &declaring("py", &["polars"], "")),
        )
        .err();
        assert_eq!(
            why.as_deref(),
            Some(
                "[process.python] `packages` is resolved only by a write on this machine: name this plugin's hashed requirements file in `lock` instead"
            ),
            "{kind:?}"
        );
    }
}

#[test]
fn a_written_plugin_declaring_packages_with_no_stored_lock_is_refused_naming_it() {
    let (root, state) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let why = loaded(
        root.path(),
        state.path(),
        &Err("no Python here".into()),
        Kind::Written { version: 2 },
        ("py", &declaring("py", &["polars>=2.2"], "")),
    )
    .err();
    assert_eq!(
        why.as_deref(),
        Some(
            "py@2 holds no requirements.lock for its packages (polars>=2.2): the write that stores a version resolves it"
        )
    );
}

#[test]
fn a_written_sources_packages_gain_certifi() {
    let packages = |packages: &[&str], more: &str| {
        let manifest = Manifest::try_parse(&declaring("py", packages, more)).unwrap();
        taji_host::python::packages(&manifest)
    };
    let source = "\n[grants.net]\nhosts = [\"example.com\"]\n";
    assert_eq!(packages(&["polars"], ""), ["polars"]);
    assert_eq!(packages(&[], ""), Vec::<String>::new());
    assert_eq!(packages(&["polars"], source), ["polars", "certifi"]);
    assert_eq!(packages(&[], source), ["certifi"]);
}

/// Answers `{id}/say {text}` with what importing the module `text` did, and the
/// trust it would check TLS with.
const IMPORTS: &str = r#"
import importlib
import os
import ssl
import taji

p = taji.plugin()


@p.verb(os.environ["TAJI_PLUGIN"] + "/say")
def say(args, bindings):
    try:
        importlib.import_module(args["text"])
        imported = True
    except ImportError as e:
        imported = type(e).__name__
    roots = ssl.create_default_context().cert_store_stats()["x509_ca"]
    return {"imported": imported, "cert_file": os.environ.get("SSL_CERT_FILE"), "roots": roots}


p.run()
"#;

/// The Python checkers' lock, `taji_python::CHECKERS`, as the checkout carries it.
fn checkers_lock() -> Vec<u8> {
    std::fs::read(Path::new(env!("TAJI_CHECKOUT")).join("substrate/taji-python/checkers.lock"))
        .unwrap()
}

#[test]
fn python_checkers_holding_no_ruff_are_err_naming_it() {
    let (home, checkers, dir) = (
        tempfile::tempdir().unwrap(),
        tempfile::tempdir().unwrap(),
        tempfile::tempdir().unwrap(),
    );
    let bin = checkers.path().join("bin");
    std::fs::create_dir(&bin).unwrap();
    std::fs::write(bin.join(format!("ty{}", std::env::consts::EXE_SUFFIX)), "").unwrap();
    std::fs::write(dir.path().join("main.py"), "print(1)\n").unwrap();
    let rt = Runtime {
        home: home.path().to_path_buf(),
    };
    let why = taji_host::lint::python(
        &rt,
        checkers.path(),
        None,
        dir.path(),
        &Ok(taji_host::Backend::Unsandboxed),
        &taji_host::registry::Runs::new(
            Arc::new(taji_host::supervise::Log::new(home.path().join("log"))),
            home.path().join("run"),
        ),
    )
    .unwrap_err();
    let ruff = bin.join(format!("ruff{}", std::env::consts::EXE_SUFFIX));
    assert_eq!(
        why,
        format!(
            "the Python checkers hold no ruff: {} is not a file",
            ruff.display()
        )
    );
}

#[test]
#[ignore = "runs Python: python_gate.sh"]
fn laying_the_python_checkers_that_cannot_resolve_pypi_is_unreached() {
    fn offline(_: &str, _: u16) -> std::io::Result<Vec<std::net::SocketAddr>> {
        Err(std::io::Error::other("no network"))
    }
    let state = tempfile::tempdir().unwrap();
    let lock = state.path().join("checkers.lock");
    std::fs::write(&lock, checkers_lock()).unwrap();
    let runs = taji_host::registry::Runs::new(
        Arc::new(taji_host::supervise::Log::new(state.path().join("log"))),
        state.path().join("run"),
    );
    let laid = block_on(async {
        tokio::time::timeout(
            HANG,
            taji_host::python::environment(
                &runtime(),
                &lock,
                state.path(),
                offline,
                || taji_host::sandbox::probe(true),
                &runs,
            ),
        )
        .await
        .expect("no answer in the hang guard")
    });
    assert_eq!(
        laid,
        Err(taji_host::registry::Fail::Unreached {
            host: "pypi.org".into(),
            why: "\"pypi.org\" did not resolve: no network".into(),
        })
    );
}

/// A backend whose environment is not laid asks the network gate before its
/// start's lay, which runs behind a proxy: refused there, as stock Ubuntu
/// refuses one from a terminal without `slirp4netns`, it reads that gate's
/// sentence and runs nothing.
#[test]
#[ignore = "runs Python: python_gate.sh"]
fn a_start_that_must_lay_on_a_host_without_the_network_sandbox_reads_its_sentence() {
    const SHUT: &str = "a plugin with network access: no sandbox: needs `slirp4netns`";
    let (root, state) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let code = root.path().join("polar");
    std::fs::create_dir_all(&code).unwrap();
    std::fs::write(code.join("requirements.lock"), checkers_lock()).unwrap();
    let manifest = declaring("polar", &["polars"], "");
    std::fs::write(code.join("taji-plugin.toml"), manifest).unwrap();
    std::fs::write(code.join("main.py"), IMPORTS).unwrap();
    let hosted = taji_host::load(
        &code,
        state.path(),
        &Ok(runtime()),
        &no_asks(),
        Kind::Written { version: 1 },
        taji_host::proxy::system,
        |network| {
            if network {
                Err(SHUT.into())
            } else {
                taji_host::sandbox::probe(false)
            }
        },
    )
    .map_err(|(_, why)| why)
    .unwrap();
    let started = block_on(hosted.process().start());
    assert_eq!(started, Err(format!("not started: {SHUT}")));
    assert!(
        !state.path().join("python").exists(),
        "no lay began: {:?}",
        std::fs::read_to_string(state.path().join("plugins/polar/log"))
    );
}

/// The tests that lay from PyPI, by this module's name: an offline run (CI's Python step, `python_gate.sh`
/// without `GATE_ONLINE`) skips them.
mod network {
    use taji_host::lint::{Diagnostic, Step};

    use super::*;

    /// The checkers laid from their lock into `state`, as a write's `packages` step lays them.
    async fn checkers(state: &Path) -> PathBuf {
        let lock = state.join("checkers.lock");
        std::fs::write(&lock, checkers_lock()).unwrap();
        let runs = taji_host::registry::Runs::new(
            Arc::new(taji_host::supervise::Log::new(state.join("log"))),
            state.join("run"),
        );
        let rt = runtime();
        let laid = taji_host::python::environment(
            &rt,
            &lock,
            state,
            taji_host::proxy::system,
            || taji_host::sandbox::probe(true),
            &runs,
        );
        laid.await.unwrap_or_else(|fail| {
            let said = crate::logs::said(&state.join("log"), &state.join("run"));
            panic!("{fail}\n{said}")
        })
    }

    /// `files` in a directory of their own, held to the checkers laid in `state` against the environment `env`.
    fn linted(
        state: &Path,
        env: Option<&Path>,
        files: &[(&str, &str)],
    ) -> Result<Vec<Diagnostic>, String> {
        let checkers = block_on(checkers(state));
        let dir = tempfile::tempdir().unwrap();
        for (path, text) in files {
            let path = dir.path().join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }
        taji_host::lint::python(
            &runtime(),
            &checkers,
            env,
            dir.path(),
            &taji_host::sandbox::probe(false),
            &taji_host::registry::Runs::new(
                Arc::new(taji_host::supervise::Log::new(state.join("lint.log"))),
                state.join("run"),
            ),
        )
    }

    /// `[(file, line, column, rule)]` of `found`.
    fn placed(found: &[Diagnostic]) -> Vec<(&str, u32, u32, &str)> {
        found
            .iter()
            .map(|d| (d.file.as_str(), d.line, d.column, d.rule.as_str()))
            .collect()
    }

    const CLEAN: &str = "import taji\n\np = taji.plugin()\np.run()\n";

    #[test]
    #[ignore = "lays from a registry: needs the network"]
    fn clean_source_answers_no_diagnostic() {
        let state = tempfile::tempdir().unwrap();
        let found = linted(state.path(), None, &[("main.py", CLEAN)]).unwrap();
        assert_eq!(found, []);
    }

    /// ty honours its own `# ty: ignore` and `@no_type_check` whatever
    /// `respect-type-ignore-comments` says: each is a finding at its place,
    /// so the author cannot mark the write's own check away.
    #[test]
    #[ignore = "lays from a registry: needs the network"]
    fn a_ty_ignore_comment_and_no_type_check_are_findings_at_their_place() {
        let state = tempfile::tempdir().unwrap();
        let source = "from typing import no_type_check\n\nx: int = \"a\"  # ty: ignore\ny: int = \"b\"  #ty:ignore[invalid-assignment]\n\n\n@no_type_check\ndef f() -> int:\n    return \"s\"\n\n\nprint(x, y, f)\n";
        let found = linted(state.path(), None, &[("main.py", source)]).unwrap();
        assert_eq!(
            placed(&found),
            [
                ("main.py", 1, 20, "no_type_check"),
                ("main.py", 3, 15, "ty: ignore"),
                ("main.py", 4, 15, "ty: ignore"),
                ("main.py", 7, 2, "no_type_check"),
            ]
        );
        assert!(found.iter().all(|d| d.step == Step::Types), "{found:?}");
    }

    #[test]
    #[ignore = "lays from a registry: needs the network"]
    fn an_unused_import_is_ruffs_f401_at_its_line_and_column() {
        let state = tempfile::tempdir().unwrap();
        let source = "import taji\nimport os\n\np = taji.plugin()\np.run()\n";
        let found = linted(state.path(), None, &[("main.py", source)]).unwrap();
        assert_eq!(
            found,
            [Diagnostic {
                file: "main.py".into(),
                line: 2,
                column: 8,
                rule: "F401".into(),
                message: "`os` imported but unused".into(),
                step: Step::Lint,
            }]
        );
    }

    /// ty is given no `--python` (it resolves that path to its DOS name,
    /// which Windows' container refuses), so it would find a `.venv` in its
    /// project: the author's own `.venv` hides no undeclared package, and
    /// the author's own modules still import.
    #[test]
    #[ignore = "lays from a registry: needs the network"]
    fn an_authors_venv_hides_no_undeclared_package() {
        let state = tempfile::tempdir().unwrap();
        let cfg = format!("home = {}\nversion = 3.15.2\n", state.path().display());
        let files = [
            (
                "main.py",
                "import helper\nimport ghost\n\nprint(helper.X, ghost)\n",
            ),
            ("helper.py", "X = 1\n"),
            (".venv/pyvenv.cfg", cfg.as_str()),
            (".venv/lib/python3.15/site-packages/ghost.py", "Y = 1\n"),
            (".venv/Lib/site-packages/ghost.py", "Y = 1\n"),
        ];
        let found = linted(state.path(), None, &files).unwrap();
        assert_eq!(placed(&found), [("main.py", 2, 8, "import-not-found")]);
    }

    #[test]
    #[ignore = "lays from a registry: needs the network"]
    fn an_undeclared_package_is_tys_import_not_found_at_its_line_and_column() {
        let state = tempfile::tempdir().unwrap();
        let source = "import taji\nimport pandas\n\nprint(taji, pandas)\n";
        let found = linted(state.path(), None, &[("main.py", source)]).unwrap();
        assert_eq!(placed(&found), [("main.py", 2, 8, "import-not-found")]);
        assert!(found[0].message.contains("`pandas`"), "{found:?}");
    }

    #[test]
    #[ignore = "lays from a registry: needs the network"]
    fn an_int_plus_a_str_is_tys_unsupported_operator_at_its_line_and_column() {
        let state = tempfile::tempdir().unwrap();
        let source = "x = 1\ny = 1 + \"a\"\nprint(x, y)\n";
        let found = linted(state.path(), None, &[("main.py", source)]).unwrap();
        assert_eq!(placed(&found), [("main.py", 2, 5, "unsupported-operator")]);
    }

    #[test]
    #[ignore = "lays from a registry: needs the network"]
    fn a_noqa_comment_silences_no_ruff_finding() {
        let state = tempfile::tempdir().unwrap();
        let source = "import taji\nimport os  # noqa\n\np = taji.plugin()\np.run()\n";
        let found = linted(state.path(), None, &[("main.py", source)]).unwrap();
        assert_eq!(placed(&found), [("main.py", 2, 8, "F401")]);
    }

    #[test]
    #[ignore = "lays from a registry: needs the network"]
    fn a_file_wide_ruff_noqa_comment_silences_no_ruff_finding() {
        let state = tempfile::tempdir().unwrap();
        let source = "# ruff: noqa\nimport taji\nimport os\n\np = taji.plugin()\np.run()\n";
        let found = linted(state.path(), None, &[("main.py", source)]).unwrap();
        assert_eq!(placed(&found), [("main.py", 3, 8, "F401")]);
    }

    #[test]
    #[ignore = "lays from a registry: needs the network"]
    fn a_type_ignore_comment_silences_no_ty_finding() {
        let state = tempfile::tempdir().unwrap();
        let source = "import taji\nimport pandas  # type: ignore\n\nprint(taji, pandas)\n";
        let found = linted(state.path(), None, &[("main.py", source)]).unwrap();
        assert_eq!(placed(&found), [("main.py", 2, 8, "import-not-found")]);
    }

    #[test]
    #[ignore = "lays from a registry: needs the network"]
    fn a_builtin_of_tajis_python_is_no_undefined_name() {
        let state = tempfile::tempdir().unwrap();
        let source = "x = frozendict(a=1)\nprint(x)\n";
        let found = linted(state.path(), None, &[("main.py", source)]).unwrap();
        assert_eq!(found, []);
    }

    #[test]
    #[ignore = "lays from a registry: needs the network"]
    fn a_file_an_ignore_file_names_or_named_like_an_option_is_still_checked() {
        let state = tempfile::tempdir().unwrap();
        let files = [
            ("main.py", CLEAN),
            (".gitignore", "*.py\n"),
            (".ignore", "*.py\n"),
            ("build/more.py", "import os\nx = 1 + \"a\"\n"),
            ("--version.py", "import os\n"),
        ];
        let found = linted(state.path(), None, &files).unwrap();
        assert_eq!(
            placed(&found),
            [
                ("--version.py", 1, 8, "F401"),
                ("build/more.py", 1, 8, "F401"),
                ("build/more.py", 2, 5, "unsupported-operator")
            ]
        );
    }

    #[test]
    #[ignore = "lays from a registry: needs the network"]
    fn a_declared_laid_package_imports_clean() {
        let (state, scratch) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let manifest = declaring("six", &["six"], "");
        let env = block_on(async {
            let lock = scratch.path().join("requirements.lock");
            let run = state.path().join("plugins/six/run");
            std::fs::write(
                &lock,
                resolved(&manifest, &scratch.path().join("s"), &run).await,
            )
            .unwrap();
            let runs = taji_host::registry::Runs::new(
                Arc::new(taji_host::supervise::Log::new(scratch.path().join("log"))),
                scratch.path().join("run"),
            );
            let rt = runtime();
            let laid = taji_host::python::environment(
                &rt,
                &lock,
                state.path(),
                taji_host::proxy::system,
                || taji_host::sandbox::probe(true),
                &runs,
            );
            laid.await.unwrap()
        });
        let source = "import six\n\nprint(six.PY3)\n";
        let found = linted(state.path(), Some(&env), &[("main.py", source)]).unwrap();
        assert_eq!(found, []);
        let found = linted(state.path(), None, &[("main.py", source)]).unwrap();
        assert_eq!(
            placed(&found),
            [("main.py", 1, 8, "import-not-found")],
            "the same source without its environment"
        );
    }

    /// `packages(manifest)` resolved by `python::resolve` in `scratch`, its
    /// pid file in `run`, as a write does.
    async fn resolved(manifest: &str, scratch: &Path, run: &Path) -> Vec<u8> {
        let packages = taji_host::python::packages(&Manifest::try_parse(manifest).unwrap());
        std::fs::create_dir_all(scratch).unwrap();
        let runs = taji_host::registry::Runs::new(
            Arc::new(taji_host::supervise::Log::new(scratch.join("log"))),
            run.to_path_buf(),
        );
        let backend = taji_host::sandbox::probe(true).unwrap();
        let rt = runtime();
        let lock = taji_host::python::resolve(
            &rt,
            &packages,
            scratch,
            taji_host::proxy::system,
            backend,
            &runs,
        );
        lock.await.unwrap_or_else(|fail| {
            let said = crate::logs::said(&scratch.join("log"), run);
            panic!("{fail}\n{said}")
        })
    }

    /// Written plugin `id` at version 1 under `root`, its lock resolved in `scratch` and stored, started on `state`.
    async fn written(
        root: &Path,
        state: &Path,
        scratch: &Path,
        (id, manifest): (&str, &str),
    ) -> (taji_host::Hosted, Vec<u8>) {
        let lock = resolved(
            manifest,
            scratch,
            &state.join("plugins").join(id).join("run"),
        )
        .await;
        let code = root.join(id);
        std::fs::create_dir_all(&code).unwrap();
        std::fs::write(code.join("requirements.lock"), &lock).unwrap();
        std::fs::write(code.join("taji-plugin.toml"), manifest).unwrap();
        std::fs::write(code.join("main.py"), IMPORTS).unwrap();
        let hosted = taji_host::load(
            &code,
            state,
            &Ok(runtime()),
            &no_asks(),
            Kind::Written { version: 1 },
            taji_host::proxy::system,
            taji_host::sandbox::probe,
        )
        .map_err(|(_, why)| why)
        .unwrap();
        // Its start lays the environment, which a call's timeout does not wait out.
        hosted.process().start().await.unwrap();
        (hosted, lock)
    }

    /// What `{id}/say {module}` answers.
    async fn imports(hosted: &taji_host::Hosted, id: &str, module: &str) -> Value {
        let said =
            json!({ "route": format!("{id}/say"), "bindings": {}, "args": { "text": module } });
        let answer = hosted.process().call("verb", said).await;
        answer.unwrap_or_else(|r| panic!("{r:?}"))
    }

    /// Each environment laid in `state`.
    fn laid(state: &Path) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(state.join("python/envs"))
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }

    #[test]
    #[ignore = "lays from a registry: needs the network"]
    fn a_written_plugin_imports_the_packages_it_declares_and_no_other() {
        let (root, state, scratch) = (
            tempfile::tempdir().unwrap(),
            tempfile::tempdir().unwrap(),
            tempfile::tempdir().unwrap(),
        );
        let manifest = declaring("polar", &["polars"], "");
        block_on(async {
            let (hosted, _) = written(
                root.path(),
                state.path(),
                scratch.path(),
                ("polar", &manifest),
            )
            .await;
            assert_eq!(imports(&hosted, "polar", "polars").await["imported"], true);
            assert_eq!(
                imports(&hosted, "polar", "pandas").await["imported"],
                "ModuleNotFoundError",
                "pandas is in Taji's own environment, which a written plugin does not import from"
            );
            hosted.process().stop().await;
        });
    }

    #[test]
    #[ignore = "lays from a registry: needs the network"]
    fn a_written_plugin_declaring_pandas_imports_it() {
        let (root, state, scratch) = (
            tempfile::tempdir().unwrap(),
            tempfile::tempdir().unwrap(),
            tempfile::tempdir().unwrap(),
        );
        let manifest = declaring("panda", &["pandas"], "");
        block_on(async {
            let (hosted, lock) = written(
                root.path(),
                state.path(),
                scratch.path(),
                ("panda", &manifest),
            )
            .await;
            let lock = String::from_utf8(lock).unwrap();
            assert!(lock.contains("\npandas=="), "{lock}");
            assert_eq!(imports(&hosted, "panda", "pandas").await["imported"], true);
            hosted.process().stop().await;
        });
    }

    #[test]
    #[ignore = "lays from a registry: needs the network"]
    fn two_written_plugins_declaring_the_same_packages_share_one_lock_and_one_environment() {
        let (root, state, scratch) = (
            tempfile::tempdir().unwrap(),
            tempfile::tempdir().unwrap(),
            tempfile::tempdir().unwrap(),
        );
        let mut locks = Vec::new();
        block_on(async {
            for id in ["one", "two"] {
                let manifest = declaring(id, &["six"], "");
                let scratch = scratch.path().join(id);
                let (hosted, lock) =
                    written(root.path(), state.path(), &scratch, (id, &manifest)).await;
                assert_eq!(imports(&hosted, id, "six").await["imported"], true);
                hosted.process().stop().await;
                locks.push(lock);
            }
        });
        assert_eq!(
            String::from_utf8_lossy(&locks[0]),
            String::from_utf8_lossy(&locks[1])
        );
        assert_eq!(laid(state.path()), [python::env_name(&locks[0])]);
        for id in ["one", "two"] {
            let left: Vec<_> = std::fs::read_dir(scratch.path().join(id))
                .unwrap()
                .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
                .collect();
            assert_eq!(
                left,
                ["log"],
                "the resolve leaves its scratch as it found it"
            );
        }
    }

    #[test]
    #[ignore = "lays from a registry: needs the network"]
    fn a_written_sources_ssl_cert_file_is_its_certifi_bundle() {
        let (root, state, scratch) = (
            tempfile::tempdir().unwrap(),
            tempfile::tempdir().unwrap(),
            tempfile::tempdir().unwrap(),
        );
        let manifest = declaring("vendor", &[], "\n[grants.net]\nhosts = [\"example.com\"]\n");
        block_on(async {
            let (hosted, lock) = written(
                root.path(),
                state.path(),
                scratch.path(),
                ("vendor", &manifest),
            )
            .await;
            assert!(
                String::from_utf8(lock).unwrap().starts_with("certifi=="),
                "a source with no packages still locks certifi"
            );
            let said = imports(&hosted, "vendor", "certifi").await;
            assert_eq!(said["imported"], true);
            let cert_file = PathBuf::from(said["cert_file"].as_str().unwrap());
            assert!(cert_file.ends_with("certifi/cacert.pem"), "{said}");
            assert!(said["roots"].as_u64().unwrap() > 0, "{said}");
            hosted.process().stop().await;
        });
    }
}
