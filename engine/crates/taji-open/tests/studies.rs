//! Studies over the wire, against a headless kernel over a store this test
//! seeds with fifty synthetic symbols carrying a planted post-event drift: a
//! run with a Desk's script recovers the drift, names a symbol with no bars a
//! gap with the providers tried, and refuses a cancel once done.

use std::time::{Duration, Instant};

use serde_json::{Value, json};

const KERNEL: &str = env!("CARGO_BIN_EXE_taji");

mod kernel;
mod seed;

use kernel::Kernel;

fn boot() -> Kernel {
    let root = tempfile::tempdir().unwrap();
    seed::lay(&root.path().join("store"));
    Kernel::boot(
        KERNEL.as_ref(),
        root,
        |command| {
            command
                .env("TAJI_SYMBOL", format!("equity:{}", seed::SYMBOL))
                .env("TAJI_TIMEFRAME", "5m");
        },
        |kernel| send(kernel, "GET", "/read/desks", "")[0]["id"].is_string(),
    )
}

/// Status and JSON body; status 0 for no answer.
fn ask(kernel: &Kernel, method: &str, path: &str, body: &str) -> (u16, Value) {
    let (status, body) = kernel.ask(method, path, body).unwrap_or_default();
    (status, serde_json::from_slice(&body).unwrap_or(Value::Null))
}

fn send(kernel: &Kernel, method: &str, path: &str, body: &str) -> Value {
    ask(kernel, method, path, body).1
}

/// The jump script over [`seed::BARLESS`] and each drifted symbol over the
/// seeded days (the store alone answers a synthetic symbol, so the span is
/// the one it holds).
fn spec() -> String {
    let mut symbols = vec![format!("equity:{}", seed::BARLESS)];
    symbols.extend((0..seed::DRIFTED).map(|k| format!("equity:{}", seed::drifted(k))));
    let jump = json!({"indicator": {"name": "jump", "params": {}, "plot": "pct"}});
    json!({
        "events": {
            "trigger": {"symbol": symbols[1], "when": "crosses_up", "of": jump, "price": 3, "session": "regular"},
            "symbols": symbols,
            "timeframe": "D",
        },
        "horizons": [1, 5],
        "from_utc": 1_685_577_600,
        "to_utc": 1_743_465_600,
    })
    .to_string()
}

/// `POST studies/run`.
fn run(kernel: &Kernel, desk: &str) -> Value {
    let (status, run) = ask(
        kernel,
        "POST",
        &format!("/verb/desk/{desk}/studies/run"),
        &spec(),
    );
    assert_eq!(status, 200, "{run}");
    run
}

/// `id`'s progress read every 100 ms until it ends: each `done` seen, and
/// the run as it ended.
fn follow(kernel: &Kernel, desk: &str, id: &str) -> (Vec<u64>, Value) {
    let deadline = Instant::now() + kernel::HANG;
    let mut seen = Vec::new();
    loop {
        let study = send(
            kernel,
            "GET",
            &format!("/read/desk/{desk}/studies/{id}"),
            "",
        );
        seen.push(study["done"].as_u64().unwrap_or_else(|| panic!("{study}")));
        if study["state"] != "running" {
            return (seen, study);
        }
        assert!(Instant::now() < deadline, "{study}");
        std::thread::sleep(Duration::from_millis(100));
    }
}

#[test]
fn a_study_over_fifty_symbols_runs_and_refuses_a_cancel_once_done() {
    let kernel = boot();
    let desk = send(&kernel, "GET", "/read/desks", "")[0]["id"]
        .as_str()
        .unwrap()
        .to_string();
    let source = include_str!("seed/jump.rs");
    let (status, wrote) = ask(
        &kernel,
        "POST",
        &format!("/verb/desk/{desk}/indicators/write"),
        &json!({"name": "jump", "source": source}).to_string(),
    );
    assert_eq!(status, 200, "{wrote}");

    let first = run(&kernel, &desk);
    assert!(
        matches!(first["state"].as_str(), Some("running" | "done")),
        "{first}"
    );
    assert_eq!(first["of"], seed::DRIFTED + 1);
    let id = first["id"].as_str().unwrap().to_string();
    let (seen, ended) = follow(&kernel, &desk, &id);
    assert_eq!(ended["state"], "done", "{ended}");
    assert!(seen.is_sorted(), "{seen:?}");
    let card = &ended["card"];
    assert_eq!(card["symbols"].as_array().unwrap().len(), seed::DRIFTED);
    let gaps = card["gaps"].as_array().unwrap();
    assert_eq!(gaps.len(), 1, "{card}");
    assert_eq!(gaps[0]["symbol"], format!("equity:{}", seed::BARLESS));
    let tried = gaps[0]["tried"].as_array().unwrap();
    assert!(!tried.is_empty(), "{}", gaps[0]);
    for row in card["rows"].as_array().unwrap() {
        assert_eq!(row["all"]["test"]["verdict"], "more_often", "{row}");
    }
    let listed = send(&kernel, "GET", &format!("/read/desk/{desk}/studies"), "");
    assert_eq!(listed[0]["id"], id.as_str(), "{listed}");

    let (status, again) = ask(
        &kernel,
        "POST",
        &format!("/verb/desk/{desk}/studies/{id}/cancel"),
        "{}",
    );
    assert_eq!(
        (status, again["error"].as_str()),
        (409, Some("not_running"))
    );
}
