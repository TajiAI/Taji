//! Playbooks over the wire, against a headless kernel over the seeded store:
//! `is-this-real` runs with no agent and answers its card and its words; a
//! recipe of one's own reads back as posted and lists what was assumed; a
//! recipe that cannot run is refused with its reason; a symbol with no bars
//! is a gap naming the providers tried. A table recipe stores its table, a
//! rank orders it, and each run opens its view as an answer on the desk and
//! reads back as it answered. A desk made by asking and keeping reads back as
//! its recipe.

use std::time::{Duration, Instant};

use serde_json::{Value, json};

const KERNEL: &str = env!("CARGO_BIN_EXE_taji");

mod kernel;
mod seed;

use kernel::{HANG, Kernel};

/// The kernel over the seeded store, its clock `clock` where given.
fn boot(clock: Option<&str>) -> Kernel {
    let root = tempfile::tempdir().unwrap();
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

/// The playbook run `body` starts at `path`, once every step has ended and its
/// view is open: a busy machine outlasts the run's answer wait, and no frame
/// tells of its end.
fn played(kernel: &Kernel, desk: &str, path: &str, body: &Value) -> Value {
    let (status, mut ran) = ask(
        kernel,
        "POST",
        &format!("/verb/desk/{desk}/playbooks/{path}"),
        &body.to_string(),
    );
    assert_eq!(status, 200, "{ran}");
    let path = format!(
        "/read/desk/{desk}/playbooks/runs/{}",
        ran["id"].as_str().unwrap()
    );
    let deadline = Instant::now() + HANG;
    while ran["text"].is_null() || ran["view"].is_null() {
        assert!(Instant::now() < deadline, "not ended in {HANG:?}: {ran}");
        std::thread::sleep(Duration::from_millis(100));
        ran = send(kernel, "GET", &path, "");
    }
    ran
}

/// `value` with every null member dropped: the wire answers an absent member null.
fn unnulled(value: &Value) -> Value {
    match value {
        Value::Object(members) => Value::Object(
            (members.iter())
                .filter(|(_, member)| !member.is_null())
                .map(|(key, member)| (key.clone(), unnulled(member)))
                .collect(),
        ),
        Value::Array(items) => Value::Array(items.iter().map(unnulled).collect()),
        _ => value.clone(),
    }
}

/// Events on the seeded symbol's daily bars, and one on a symbol with none.
fn events() -> Value {
    let symbol = format!("equity:{}", seed::SYMBOL);
    let mut list: Vec<Value> = (0..12)
        .map(|k| json!({"symbol": symbol, "at_utc": 1_688_169_600 + k * 30 * 86_400}))
        .collect();
    list.push(json!({"symbol": format!("equity:{}", seed::BARLESS), "at_utc": 1_700_000_000}));
    json!({"list": list})
}

#[test]
fn playbooks_run_with_no_agent_and_hold_to_what_was_posted() {
    let kernel = boot(None);
    let desk = send(&kernel, "GET", "/read/desks", "")[0]["id"]
        .as_str()
        .unwrap()
        .to_string();

    let index = send(&kernel, "GET", "/read/playbooks", "");
    let entry = (index.as_array().unwrap().iter())
        .find(|p| p["id"] == "is-this-real")
        .unwrap_or_else(|| panic!("{index}"));
    assert_eq!(entry["params"]["horizons"]["default"], json!([5, 20]));
    assert_eq!(entry["origin"], "taji");
    assert!(
        entry["needs"].is_array() && entry["readiness"].is_array(),
        "{entry}"
    );
    let whole = send(&kernel, "GET", "/read/playbooks/is-this-real", "");
    assert!(
        whole["say"].as_str().is_some_and(|say| !say.is_empty()),
        "{whole}"
    );
    let (status, none) = ask(&kernel, "GET", "/read/playbooks/nope", "");
    assert_eq!((status, none["error"].as_str()), (404, Some("not_found")));

    let ran = played(
        &kernel,
        &desk,
        "is-this-real/run",
        &json!({"params": {"when": events()}}),
    );
    assert_eq!(ran["studies"][0]["state"], "done", "{ran}");
    assert!(ran["card"]["rows"].is_array(), "{ran}");
    let text = ran["text"].as_str().unwrap_or_else(|| panic!("{ran}"));
    assert!(text.contains("Assumed: horizons [5,20]"), "{text}");
    assert!(
        (ran["assumed"].as_array().unwrap().iter())
            .any(|a| a["param"] == "horizons" && a["value"] == json!([5, 20])),
        "{ran}"
    );
    let gap = (ran["gaps"].as_array().unwrap().iter())
        .find(|gap| gap["symbol"] == format!("equity:{}", seed::BARLESS))
        .unwrap_or_else(|| panic!("{ran}"));
    assert!(!gap["tried"].as_array().unwrap().is_empty(), "{gap}");
    assert_eq!(
        (
            &gap["need"]["product"],
            &gap["need"]["class"],
            &gap["need"]["fresh"]
        ),
        (&json!("bars"), &json!("equity"), &json!("close")),
        "{gap}"
    );
    assert!(gap["would"].is_array(), "{gap}");

    let spec = json!({"events": events(), "horizons": [1, 5], "from_utc": 1_685_577_600});
    let recipe = json!({"recipe": {"steps": [{"study": spec}]}});
    let ran = played(&kernel, &desk, "run", &recipe);
    let id = ran["studies"][0]["id"].as_str().unwrap();
    let stored = send(
        &kernel,
        "GET",
        &format!("/read/desk/{desk}/studies/{id}"),
        "",
    );
    assert_eq!(unnulled(&stored["spec"]), spec, "{stored}");
    let assumed: Vec<&str> = (ran["assumed"].as_array().unwrap().iter())
        .filter_map(|a| a["param"].as_str())
        .collect();
    assert!(
        assumed.contains(&"measure") && assumed.contains(&"to_utc"),
        "{ran}"
    );

    for (steps, why) in [
        (json!([{"scan": {}}]), "unknown variant `scan`"),
        (
            json!([{"table": {"columns": []}}]),
            "missing field `universe`",
        ),
        (
            json!([{"read": {"as": "x", "product": "nope"}}]),
            "step 1: no product nope",
        ),
        (
            json!([{"study": {"events": {"product": "nope", "symbols": ["equity:SIMQ"]}}}]),
            "not nope",
        ),
    ] {
        let (status, refused) = ask(
            &kernel,
            "POST",
            &format!("/verb/desk/{desk}/playbooks/run"),
            &json!({"recipe": {"steps": steps}}).to_string(),
        );
        assert_eq!(status, 400, "{refused}");
        let reason = refused["reason"].as_str().unwrap();
        assert!(reason.contains(why), "{reason}");
    }

    // A card layer whose params its layer does not take is refused at run.
    let layers = json!([{"definition": "taji.path_bands", "params": {"nope": 1}}]);
    let (status, refused) = ask(
        &kernel,
        "POST",
        &format!("/verb/desk/{desk}/playbooks/run"),
        &json!({"recipe": {"steps": [{"study": spec}], "card": {"layers": layers}}}).to_string(),
    );
    assert_eq!(status, 400, "{refused}");
    let reason = refused["reason"].as_str().unwrap();
    assert!(reason.starts_with("card layers: 0: nope: "), "{reason}");
}

/// The answers of the desk's layout read, by id.
fn answer(kernel: &Kernel, desk: &str, pane: &Value) -> Value {
    let layout = send(kernel, "GET", &format!("/read/desk/{desk}/layout"), "");
    (layout["answers"].as_array().unwrap().iter())
        .find(|a| a["pane_id"] == *pane)
        .cloned()
        .unwrap_or_else(|| panic!("{pane} in {layout}"))
}

#[test]
fn a_table_and_a_rank_store_their_table_and_each_run_opens_its_view() {
    // On the store's last seeded day, so a table as of now reads its bars.
    let kernel = boot(Some("2025-03-31T22:00:00Z"));
    let desk = send(&kernel, "GET", "/read/desks", "")[0]["id"]
        .as_str()
        .unwrap()
        .to_string();
    let run = |recipe: Value| played(&kernel, &desk, "run", &json!({"recipe": recipe}));
    let universe: Vec<String> = (0..seed::RANKED)
        .map(|k| format!("equity:{}", seed::ranked(k)))
        .collect();

    // A table alone: stored as answered, its view a table pane on it.
    let ran = run(json!({"steps": [
        {"table": {"universe": {"list": universe}, "columns": ["last"]}},
    ]}));
    assert_eq!(ran["tables"][0]["state"], "done", "{ran}");
    assert_eq!(
        (&ran["tables"][0]["done"], &ran["tables"][0]["of"]),
        (&json!(5), &json!(5))
    );
    let table = &ran["table"];
    let tid = table["id"].as_str().unwrap();
    let stored = send(
        &kernel,
        "GET",
        &format!("/read/desk/{desk}/tables/{tid}"),
        "",
    );
    assert_eq!(&stored, table);
    let listed = send(&kernel, "GET", &format!("/read/desk/{desk}/tables"), "");
    assert!(listed.as_array().unwrap().contains(table), "{listed}");
    let view = answer(&kernel, &desk, &ran["view"]["pane"]);
    assert_eq!(view["kind"], "taji.table", "{view}");
    assert_eq!(view["props"]["source"]["table"], tid, "{view}");
    let text = ran["text"].as_str().unwrap_or_else(|| panic!("{ran}"));
    assert!(text.starts_with(table["title"].as_str().unwrap()), "{text}");
    let id = ran["id"].as_str().unwrap();
    let back = send(
        &kernel,
        "GET",
        &format!("/read/desk/{desk}/playbooks/runs/{id}"),
        "",
    );
    assert_eq!(back, ran);

    // A sim symbol read from before the store's first day is answered from
    // its first day, as a vendor's history is: every cell filled, no gap.
    let drifted: Vec<String> = (0..3)
        .map(|k| format!("equity:{}", seed::drifted(k)))
        .collect();
    let ran = run(json!({"steps": [
        {"table": {"universe": {"list": drifted}, "columns": ["last", {"plot": "sma"}]}},
    ]}));
    let table = &ran["table"];
    let filled = (table["rows"].as_array().unwrap().iter())
        .all(|row| (row["cells"].as_array().unwrap().iter()).all(|cell| cell["value"].is_number()));
    assert!(filled, "{table}");
    assert_eq!(table["gaps"], json!([]), "{table}");

    // A rank orders the planted universe by its score, the last close here.
    let ran = run(json!({"steps": [
        {"table": {"as": "t", "universe": {"list": universe}, "columns": ["last"]}},
        {"rank": {"of": "t", "weights": {"last": 1}}},
    ]}));
    let rows = ran["table"]["rows"].as_array().unwrap();
    let ranked: Vec<(&str, f64, f64)> = (rows.iter())
        .map(|row| {
            let cell = |k: usize| row["cells"][k]["value"].as_f64().unwrap_or(f64::NAN);
            (row["symbol"].as_str().unwrap(), cell(0), cell(1))
        })
        .collect();
    let top = |k: usize| format!("equity:{}", seed::ranked(k));
    assert_eq!(
        ranked,
        [
            (top(4).as_str(), 50.0, 1.0),
            (top(3).as_str(), 40.0, 0.8),
            (top(2).as_str(), 30.0, 0.6),
            (top(1).as_str(), 20.0, 0.4),
            (top(0).as_str(), 10.0, 0.2),
        ],
        "{ran}"
    );
    assert_eq!(ran["table"]["columns"][1]["name"], "score");

    // A study's card on its study, the recipe's layer leased on the chart.
    let list: Vec<Value> = (0..12)
        .map(|k| json!({"symbol": top(0), "at_utc": 1_672_531_200 + k * 30 * 86_400}))
        .collect();
    let study = json!({"events": {"list": list}, "horizons": [5], "from_utc": 1_640_995_200});
    let ran = run(json!({
        "steps": [{"study": study}],
        "card": {"layers": [{"definition": "taji.path_bands", "params": {}}]},
    }));
    let sid = ran["studies"][0]["id"].as_str().unwrap();
    let view = answer(&kernel, &desk, &ran["view"]["pane"]);
    assert_eq!(view["kind"], "taji.card", "{view}");
    assert_eq!(
        view["props"],
        json!({"study": sid, "table": null}),
        "{view}"
    );
    let layout = send(&kernel, "GET", &format!("/read/desk/{desk}/layout"), "");
    assert_eq!(view["lease"]["chart"], layout["chart_pane_id"], "{view}");
    assert_eq!(view["lease"]["symbol"], top(0), "{view}");
    assert_eq!(view["lease"]["layers"][0]["params"]["study"], sid, "{view}");
    assert!(ran["text"].as_str().is_some_and(|t| !t.is_empty()), "{ran}");

    // The lease is on the focused chart, not the primary one.
    let (status, added) = ask(
        &kernel,
        "POST",
        &format!("/verb/desk/{desk}/layout/add_pane"),
        &json!({"kind": "chart"}).to_string(),
    );
    assert_eq!(status, 200, "{added}");
    let second = &added["pane_ids"][0];
    assert_ne!(second, &layout["chart_pane_id"], "{added}");
    let (status, focused) = ask(
        &kernel,
        "POST",
        &format!("/verb/desk/{desk}/layout/focus_pane"),
        &json!({"pane_id": second}).to_string(),
    );
    assert_eq!(status, 200, "{focused}");
    let ran = run(json!({
        "steps": [{"study": study}],
        "card": {"layers": [{"definition": "taji.path_bands", "params": {}}]},
    }));
    let view = answer(&kernel, &desk, &ran["view"]["pane"]);
    assert_eq!(&view["lease"]["chart"], second, "{view}");
}

/// Every pane of a recipe's layout tree, in tree order.
fn panes(node: &Value) -> Vec<&Value> {
    if let Some(split) = node.get("split") {
        return [panes(&split["a"]), panes(&split["b"])].concat();
    }
    node["stack"]["panes"].as_array().unwrap().iter().collect()
}

#[test]
fn a_desk_made_by_asking_and_keeping_reads_back_as_its_recipe() {
    let kernel = boot(Some("2025-03-31T22:00:00Z"));
    let desk = send(&kernel, "GET", "/read/desks", "")[0]["id"]
        .as_str()
        .unwrap()
        .to_string();
    let universe: Vec<String> = (0..seed::RANKED)
        .map(|k| format!("equity:{}", seed::ranked(k)))
        .collect();
    let tools = json!([
        {"table": {"as": "t", "universe": {"list": universe}, "columns": ["last"]}},
        {"rank": {"of": "t", "weights": {"last": 1.0}}},
    ]);
    let recipe = json!({"recipe": {"steps": tools}});
    let ran = played(&kernel, &desk, "run", &recipe);
    let (status, kept) = ask(
        &kernel,
        "POST",
        &format!("/verb/desk/{desk}/layout/keep"),
        &json!({"pane": ran["view"]["pane"]}).to_string(),
    );
    assert_eq!(status, 200, "{kept}");

    let (status, read) = ask(&kernel, "GET", &format!("/read/desk/{desk}/recipe"), "");
    assert_eq!(status, 200, "{read}");
    let recipe = &read["recipe"];
    assert_eq!(recipe["tools"], tools, "{read}");
    let layout = &recipe["layouts"][recipe["active"].as_u64().unwrap() as usize];
    assert!(
        panes(&layout["tree"])
            .iter()
            .any(|pane| pane["kind"] == "taji.table"
                && pane["props"]["source"] == json!({"table": "t"})),
        "{read}"
    );
    let (status, none) = ask(
        &kernel,
        "GET",
        "/read/desk/6f1d2c1e-55b0-4c6b-9a43-0d6a3c1f2b7e/recipe",
        "",
    );
    assert_eq!((status, &none["error"]), (404, &json!("desk")), "{none}");
}

#[test]
fn a_run_sent_with_a_chat_opens_an_answer_recording_it() {
    let kernel = boot(Some("2025-03-31T22:00:00Z"));
    let desk = send(&kernel, "GET", "/read/desks", "")[0]["id"]
        .as_str()
        .unwrap()
        .to_string();
    let universe: Vec<String> = (0..seed::RANKED)
        .map(|k| format!("equity:{}", seed::ranked(k)))
        .collect();
    let recipe = json!({"recipe": {"steps": [
        {"table": {"universe": {"list": universe}, "columns": ["last"]}},
    ]}});
    let run = |headers: &str| {
        let (status, body) = kernel
            .ask_with(
                headers,
                "POST",
                &format!("/verb/desk/{desk}/playbooks/run"),
                &recipe.to_string(),
            )
            .unwrap();
        let ran: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(status, 200, "{ran}");
        ran
    };
    let ran = run("x-taji-chat: chat-1\r\n");
    assert_eq!(
        answer(&kernel, &desk, &ran["view"]["pane"])["chat"],
        "chat-1"
    );
    let ran = run("");
    assert_eq!(
        answer(&kernel, &desk, &ran["view"]["pane"])["chat"],
        Value::Null
    );
}
