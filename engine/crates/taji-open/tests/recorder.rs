//! The recorder with no window: the headless kernel, its clock pinned short
//! of a session close, holds a subscription to `rec.levels`, a `store = true`
//! `values` product a shelved layout's layer binds on FAKE, and reads FAKE's
//! chain off `fake` at the close; `GET /read/recorder` lists both with their
//! first day and rows, and `recorder_off` stops both. Its own binary,
//! `harness = false`: re-executed as `child`, it is plugin `rec`'s process,
//! which writes each `subscribe` call's subs to `subs` in its `HOME` (its data
//! dir under the kernel's root) and pushes one row per sub.

use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

mod kernel;

use kernel::Kernel;

const MANIFEST: &str = r#"
id = "rec"
name = "Rec"
version = "0.1.0"
taji = ">=0.4, <0.5"

[process]
run = ["child", "child"]

[[sources]]
id = "rec"
reads = [{ class = "equity", product = "rec.levels", span = "live", delay_s = 0 }]

[[products]]
name = "levels"
description = "A toy level."
shape = "values"
store = true
columns = [{ name = "ts_utc", type = "int" }, { name = "v", type = "float" }]

[[ui.layers]]
id = "rec.lines"
label = "Lines"
product = "rec.levels"
renderer = "taji.levels"
"#;

/// Fri 2026-11-13, 16:00 ET.
const CLOSE: i64 = 1_794_603_600;
/// How far short of [`CLOSE`] the kernel's clock starts, when `rec` spawns (the
/// test never calls `clock/start`): the layer is bound by then.
const AHEAD_S: i64 = 2;

fn main() {
    if std::env::args().nth(1).is_some_and(|a| a == "child") {
        child();
    }
    let tests: [(&str, fn()); 1] = [(
        "a_bound_product_and_a_listed_chain_are_recorded_with_no_window",
        a_bound_product_and_a_listed_chain_are_recorded_with_no_window,
    )];
    taji_plugin::harness::run(&tests);
}

/// `taji-plugin/1`'s plugin side: every call answered `{}`, a read with no
/// rows; a `subscribe` call's subs written to `$HOME/subs`, then one row
/// pushed to each.
fn child() -> ! {
    let subs = Path::new(&std::env::var("HOME").unwrap()).join("subs");
    let mut out = std::io::stdout();
    let id = std::env::var("TAJI_PLUGIN").unwrap();
    writeln!(
        out,
        "{}",
        json!({ "hello": "taji-plugin/1", "id": id, "version": "0.1.0" })
    )
    .unwrap();
    out.flush().unwrap();
    for line in std::io::stdin().lock().lines() {
        let msg: Value = serde_json::from_str(&line.unwrap()).unwrap();
        let Some(id) = msg["id"].as_u64() else {
            continue;
        };
        let ok = if msg.get("read").is_some() {
            json!({ "rows": [] })
        } else {
            json!({})
        };
        writeln!(out, "{}", json!({ "id": id, "ok": ok })).unwrap();
        if let Some(asked) = msg["subscribe"]["subs"].as_array() {
            std::fs::write(&subs, Value::Array(asked.clone()).to_string()).unwrap();
            let now = taji_types::clock::now().as_second();
            for sub in asked {
                let row = json!({ "ts_utc": now, "v": 1.5 });
                writeln!(
                    out,
                    "{}",
                    json!({ "push": { "sub": sub["sub"], "rows": [row] } })
                )
                .unwrap();
            }
        }
        out.flush().unwrap();
    }
    std::process::exit(0)
}

/// `examples/headless`, built beside the kernel.
fn example() -> PathBuf {
    Path::new(env!("CARGO_BIN_EXE_taji"))
        .with_file_name("examples")
        .join(format!("headless{}", std::env::consts::EXE_SUFFIX))
}

fn a_bound_product_and_a_listed_chain_are_recorded_with_no_window() {
    let root = tempfile::tempdir().unwrap();
    let plugin = root.path().join("plugins").join("rec");
    std::fs::create_dir_all(&plugin).unwrap();
    std::fs::copy(std::env::current_exe().unwrap(), plugin.join("child")).unwrap();
    std::fs::write(plugin.join("taji-plugin.toml"), MANIFEST).unwrap();
    let plugins = root.path().join("plugins");
    let dir = root.path().to_path_buf();
    let pin = jiff::Timestamp::from_second(CLOSE - AHEAD_S).unwrap();
    let kernel = Kernel::boot(
        &example(),
        root,
        |command| {
            command
                .env("TAJI_PLUGINS", &plugins)
                .env("TAJI_UNSANDBOXED", "1")
                .env("TAJI_SYMBOL", "equity:FAKE")
                .env("TAJI_CLOCK", format!("{pin}@ready"));
        },
        |kernel| {
            kernel
                .ask("GET", "/read/link", "")
                .is_some_and(|(s, _)| s == 200)
        },
    );
    let json = |method: &str, path: &str, body: &Value| -> Value {
        let (status, body) = kernel.ask(method, path, &body.to_string()).unwrap();
        let body = serde_json::from_slice(&body).unwrap_or(Value::Null);
        assert_eq!(status, 200, "{method} {path}: {body}");
        body
    };
    let desks = json("GET", "/read/desks", &Value::Null);
    let desk = (desks.as_array().unwrap().iter())
        .find(|desk| desk["active"] == true)
        .and_then(|desk| desk["id"].as_str())
        .unwrap_or_else(|| panic!("no active desk: {desks}"))
        .to_string();
    json(
        "POST",
        &format!("/verb/desk/{desk}/watchlist/clear"),
        &json!({}),
    );
    json(
        "POST",
        &format!("/verb/desk/{desk}/watchlist/add"),
        &json!({ "symbol": "equity:FAKE" }),
    );
    let deadline = Instant::now() + Duration::from_secs(60);
    while kernel
        .ask("GET", "/read/catalog/layer/rec.lines", "")
        .is_none_or(|(status, _)| status != 200)
    {
        assert!(Instant::now() < deadline, "rec.lines was never listed");
        std::thread::sleep(Duration::from_millis(250));
    }
    let layer = json!({ "definition": "rec.lines", "params": {} });
    let added = json(
        "POST",
        &format!("/verb/desk/{desk}/chart/1/add_indicator"),
        &layer,
    );
    assert!(
        added["node"]
            .as_str()
            .is_some_and(|n| n.contains("/indicators/")),
        "{added}"
    );
    // The layer's layout is shelved: the new one is active.
    json(
        "POST",
        &format!("/verb/desk/{desk}/layouts/add"),
        &json!({}),
    );

    let recorded = |done: &dyn Fn(&Value) -> bool| -> Value {
        let deadline = Instant::now() + Duration::from_secs(60);
        loop {
            let now = json("GET", "/read/recorder", &Value::Null);
            if done(&now) || Instant::now() > deadline {
                return now;
            }
            std::thread::sleep(Duration::from_millis(250));
        }
    };
    let row = |now: &Value, product: &str| -> Value {
        (now["rows"].as_array().unwrap().iter())
            .find(|row| row["product"] == product && row["symbol"] == "equity:FAKE")
            .cloned()
            .unwrap_or(Value::Null)
    };
    let held = |now: &Value| {
        ["rec.levels", "chains"]
            .iter()
            .all(|p| row(now, p)["rows"].as_u64().is_some_and(|n| n > 0))
    };
    let now = recorded(&held);
    let levels = row(&now, "rec.levels");
    assert_eq!(
        (&levels["provider"], &levels["refused"], &levels["since"]),
        (&json!("rec"), &Value::Null, &json!("2026-11-13")),
        "{now}"
    );
    let chain = row(&now, "chains");
    assert_eq!(
        (&chain["provider"], &chain["since"]),
        (&json!("fake"), &json!("2026-11-13")),
        "{now}"
    );
    assert_eq!(now["off"], false);
    let subscribed = || -> Vec<Value> {
        let text = find(&dir, "subs").map(std::fs::read_to_string);
        let text = text.and_then(Result::ok).unwrap_or_default();
        serde_json::from_str::<Vec<Value>>(&text).unwrap_or_default()
    };
    assert!(
        subscribed()
            .iter()
            .any(|sub| sub["product"] == "rec.levels" && sub["asked"] == "FAKE"),
        "{:?}",
        subscribed()
    );

    json(
        "POST",
        "/verb/ui/settings/set",
        &json!({ "key": "recorder_off", "value": true }),
    );
    let now = recorded(&|now| now["off"] == true);
    let held: Vec<_> = now["rows"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| (&row["product"], row["rows"].as_u64() > Some(0)))
        .collect();
    assert_eq!(
        held,
        [(&json!("chains"), true), (&json!("rec.levels"), true)],
        "off still lists what is held: {now}"
    );
    let deadline = Instant::now() + Duration::from_secs(60);
    while !subscribed().is_empty() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(250));
    }
    assert_eq!(
        subscribed(),
        Vec::<Value>::new(),
        "the switch left a sub open"
    );
}

/// The first file named `name` under `dir`.
fn find(dir: &Path, name: &str) -> Option<PathBuf> {
    for entry in std::fs::read_dir(dir).ok()?.flatten() {
        let path = entry.path();
        if path.is_dir() {
            if let Some(found) = find(&path, name) {
                return Some(found);
            }
        } else if path.file_name().is_some_and(|n| n == name) {
            return Some(path);
        }
    }
    None
}
