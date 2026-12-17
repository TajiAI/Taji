//! Answers over the wire, against a headless kernel whose one desk opens on
//! SIMQ 5m: a provisional card floats in no layout, takes new props, outlives
//! a relaunch, and is kept into the layout with its lease's layer bound on the
//! chart, the plugins' grants unmoved; no named layout's copy, pick or shelve
//! carries one; a bad lease word is refused; and the sweep ends one a day
//! after it was last focused, across a relaunch.

use std::time::{Duration, Instant};

use serde_json::{Value, json};

const KERNEL: &str = env!("CARGO_BIN_EXE_taji");

mod kernel;
mod seed;

use kernel::Kernel;

/// The kernel on `root` over the seeded store, its clock `clock` where given.
fn boot_in(root: tempfile::TempDir, clock: Option<String>) -> Kernel {
    seed::lay(&root.path().join("store"));
    Kernel::boot(
        KERNEL.as_ref(),
        root,
        |command| {
            command
                .env("TAJI_SYMBOL", format!("equity:{}", seed::SYMBOL))
                .env("TAJI_TIMEFRAME", "5m");
            if let Some(clock) = clock {
                command.env("TAJI_CLOCK", clock);
            }
        },
        |kernel| ask(kernel, "GET", "/read/desks", "").1[0]["id"].is_string(),
    )
}

/// `ui/quit`, then a kernel on the same dirs.
fn relaunch(mut kernel: Kernel, clock: Option<String>) -> Kernel {
    ask(&kernel, "POST", "/verb/ui/quit", "");
    let deadline = Instant::now() + kernel::HANG;
    while kernel.child.try_wait().unwrap().is_none() {
        assert!(Instant::now() < deadline, "the kernel never quit");
        std::thread::sleep(Duration::from_millis(100));
    }
    let root = std::mem::replace(&mut kernel.root, tempfile::tempdir().unwrap());
    drop(kernel);
    boot_in(root, clock)
}

/// Status and JSON body; status 0 for no answer.
fn ask(kernel: &Kernel, method: &str, path: &str, body: &str) -> (u16, Value) {
    let (status, body) = kernel.ask(method, path, body).unwrap_or_default();
    (status, serde_json::from_slice(&body).unwrap_or(Value::Null))
}

/// `POST /verb/desk/<desk>/<verb>`, held to 200.
fn verb(kernel: &Kernel, desk: &str, verb: &str, body: &Value) -> Value {
    let (status, answer) = ask(
        kernel,
        "POST",
        &format!("/verb/desk/{desk}/{verb}"),
        &body.to_string(),
    );
    assert_eq!(status, 200, "{verb} {body}: {answer}");
    answer
}

fn layout(kernel: &Kernel, desk: &str) -> Value {
    ask(kernel, "GET", &format!("/read/desk/{desk}/layout"), "").1
}

fn desk(kernel: &Kernel) -> String {
    ask(kernel, "GET", "/read/desks", "").1[0]["id"]
        .as_str()
        .unwrap()
        .to_string()
}

/// The layout's panes, its `PaneRecord`s keyed as the store keys them.
fn pane_ids(layout: &Value) -> Vec<u64> {
    (layout["panes"].as_array().unwrap().iter())
        .map(|p| p["paneId"].as_u64().unwrap())
        .collect()
}

fn answer_ids(layout: &Value) -> Vec<u64> {
    (layout["answers"].as_array().unwrap().iter())
        .map(|a| a["pane_id"].as_u64().unwrap())
        .collect()
}

/// A provisional card on study `study`, leasing the session levels on `chart`.
fn card(study: &str, chart: u64, params: Value) -> Value {
    json!({
        "kind": "taji.card",
        "props": {"study": study},
        "provisional": true,
        "lease": {"chart": chart, "layers": [{"definition": "taji.session_levels", "params": params}]},
    })
}

fn add(kernel: &Kernel, desk: &str, body: &Value) -> u64 {
    verb(kernel, desk, "layout/add_pane", body)["pane_ids"][0]
        .as_u64()
        .unwrap()
}

#[test]
fn an_answer_floats_changes_outlives_a_relaunch_and_is_kept() {
    let kernel = boot_in(tempfile::tempdir().unwrap(), None);
    let desk = desk(&kernel);
    let chart = layout(&kernel, &desk)["chart_pane_id"].as_u64().unwrap();

    for (body, code) in [
        (card("s1", chart, json!({"nope": 1})), "bad_ask"),
        (card("s1", chart, json!({"bar": "2m"})), "bad_ask"),
        (
            json!({"kind": "taji.card", "provisional": true, "lease": {"chart": chart, "layers": [{"definition": "sma"}]}}),
            "bad_ask",
        ),
        (json!({"kind": "chart", "provisional": true}), "bad_ask"),
        (
            json!({"kind": "taji.card", "lease": {"chart": chart, "layers": []}}),
            "bad_ask",
        ),
        (
            json!({"kind": "taji.card", "props": {"study": 7}, "provisional": true}),
            "bad_props",
        ),
        (
            json!({"kind": "watchlist", "props": {"study": "s1"}}),
            "no_props",
        ),
    ] {
        let (status, refused) = ask(
            &kernel,
            "POST",
            &format!("/verb/desk/{desk}/layout/add_pane"),
            &body.to_string(),
        );
        assert_eq!(
            (status, refused["error"].as_str()),
            (400, Some(code)),
            "{body}: {refused}"
        );
    }
    assert_eq!(answer_ids(&layout(&kernel, &desk)), Vec::<u64>::new());

    let answer = add(&kernel, &desk, &card("s1", chart, json!({"bar": "5m"})));
    let read = layout(&kernel, &desk);
    assert!(!pane_ids(&read).contains(&answer), "{read}");
    assert_eq!(read["shown"], answer, "{read}");
    let row = &read["answers"][0];
    assert_eq!(
        (row["pane_id"].as_u64(), &row["kind"]),
        (Some(answer), &json!("taji.card"))
    );
    assert_eq!(
        row["lease"]["layers"][0]["read"],
        json!({"product": "taji.sessions", "query": "bar=5m"}),
        "{row}"
    );
    let (status, refused) = ask(
        &kernel,
        "POST",
        &format!("/verb/desk/{desk}/layout/move_pane"),
        &json!({"pane_id": answer, "position": "left"}).to_string(),
    );
    assert_eq!(status, 404, "a layout verb names no answer: {refused}");

    verb(
        &kernel,
        &desk,
        "layout/set_props",
        &json!({"pane": answer, "props": {"study": "s2"}}),
    );
    let (status, refused) = ask(
        &kernel,
        "POST",
        &format!("/verb/desk/{desk}/layout/set_props"),
        &json!({"pane": answer, "props": {"study": "s2", "extra": 1}}).to_string(),
    );
    assert_eq!(
        (status, refused["error"].as_str()),
        (400, Some("bad_props")),
        "{refused}"
    );
    assert_eq!(
        layout(&kernel, &desk)["answers"][0]["props"],
        json!({"study": "s2"})
    );

    // Copy, pick and shelve: the answer is the desk's, in no layout.
    let copied = verb(&kernel, &desk, "layouts/copy", &json!({}))["id"]
        .as_u64()
        .unwrap();
    verb(&kernel, &desk, "layouts/pick", &json!({"id": 1}));
    verb(&kernel, &desk, "layouts/pick", &json!({"id": copied}));
    verb(&kernel, &desk, "layouts/pick", &json!({"id": 1}));
    let layouts = ask(&kernel, "GET", &format!("/read/desk/{desk}/layouts"), "").1;
    for slot in layouts.as_array().unwrap() {
        let panes: Vec<u64> = (slot["panes"].as_array().unwrap().iter())
            .map(|p| p.as_u64().unwrap())
            .collect();
        assert!(!panes.contains(&answer), "{slot}");
    }
    let read = layout(&kernel, &desk);
    assert_eq!(answer_ids(&read), [answer], "{read}");
    assert!(!pane_ids(&read).contains(&answer), "{read}");

    let kernel = relaunch(kernel, None);
    let read = layout(&kernel, &desk);
    assert_eq!(answer_ids(&read), [answer], "{read}");
    assert_eq!(read["answers"][0]["props"], json!({"study": "s2"}));

    let off = add(&kernel, &desk, &card("s3", 999, json!({})));
    let grants = kernel.ask("GET", "/read/plugins", "").unwrap();
    let kept = verb(&kernel, &desk, "layout/keep", &json!({"pane": answer}));
    assert_eq!(kept["released"], json!([]), "{kept}");
    let kept = verb(
        &kernel,
        &desk,
        "layout/keep",
        &json!({"pane": off, "position": "below"}),
    );
    assert_eq!(kept["released"], json!(["taji.session_levels"]), "{kept}");
    assert_eq!(
        kernel.ask("GET", "/read/plugins", "").unwrap(),
        grants,
        "Keep moves no grant"
    );
    let (status, refused) = ask(
        &kernel,
        "POST",
        &format!("/verb/desk/{desk}/layout/keep"),
        &json!({"pane": answer}).to_string(),
    );
    assert_eq!(
        (status, refused["error"].as_str()),
        (404, Some("pane")),
        "{refused}"
    );
    let bound = ask(
        &kernel,
        "GET",
        &format!("/read/desk/{desk}/chart/{chart}/indicators"),
        "",
    )
    .1;
    assert!(
        (bound.as_array().unwrap().iter()).any(|row| row["definition"]["id"]
            .as_str()
            .is_some_and(|id| id.starts_with("taji.session_levels"))),
        "the lease's layer is bound: {bound}"
    );

    let kernel = relaunch(kernel, None);
    let read = layout(&kernel, &desk);
    assert_eq!(answer_ids(&read), Vec::<u64>::new(), "{read}");
    let docked = (read["panes"].as_array().unwrap().iter())
        .find(|p| p["paneId"] == answer)
        .unwrap_or_else(|| panic!("still docked: {read}"));
    assert_eq!(
        (&docked["kind"], &docked["props"]),
        (&json!("taji.card"), &json!({"study": "s2"}))
    );
    assert!(pane_ids(&read).contains(&off), "{read}");
}

#[test]
fn the_sweep_ends_an_answer_a_day_after_its_last_focus_across_a_relaunch() {
    let kernel = boot_in(tempfile::tempdir().unwrap(), None);
    let desk = desk(&kernel);
    let answer = add(
        &kernel,
        &desk,
        &json!({"kind": "taji.card", "props": {"study": "s1"}, "provisional": true}),
    );
    verb(
        &kernel,
        &desk,
        "layout/focus_pane",
        &json!({"pane_id": answer}),
    );
    assert_eq!(answer_ids(&layout(&kernel, &desk)), [answer]);

    #[allow(clippy::disallowed_methods)]
    let real = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64;
    let day_on = jiff::Timestamp::from_second(real + 86_400 + 60).unwrap();
    let kernel = relaunch(kernel, Some(format!("{day_on}@{real}")));
    let deadline = Instant::now() + kernel::HANG;
    while !answer_ids(&layout(&kernel, &desk)).is_empty() {
        assert!(Instant::now() < deadline, "{}", layout(&kernel, &desk));
        std::thread::sleep(Duration::from_millis(100));
    }
}
