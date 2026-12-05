//! The Desk verbs on a booted kernel whose one Desk opens on `FAKE` 1m: the
//! Desk's own life (new, switch, rename, notes, files, delete), the import
//! run, the window's pane verbs and the layout strip, each read back off
//! `/read/desks` and the Desk's nodes. A pane or layout id is whatever the
//! verb answered.

use serde_json::{Value, json};

use super::kernel::Kernel;

pub const COVERS: &[(&str, fn())] = &[
    ("desks/new", desk_life),
    ("desks/order", desk_life),
    ("desk/{desk}/switch", desk_life),
    ("desk/{desk}/rename", desk_life),
    ("desk/{desk}/notes/add", desk_life),
    ("desk/{desk}/write", desk_life),
    ("desk/{desk}/delete", desk_life),
    ("/read/desks", desk_life),
    ("/read/desk/{desk}/instructions", desk_life),
    ("/read/desk/{desk}/documents", desk_life),
    ("/read/desk/{desk}/notes", desk_life),
    ("desk/{desk}/layout/set_layout", pane_verbs),
    ("desk/{desk}/layout/add_pane", pane_verbs),
    ("desk/{desk}/layout/focus_pane", pane_verbs),
    ("desk/{desk}/layout/set_kind", pane_verbs),
    ("desk/{desk}/layout/remove_pane", pane_verbs),
    ("desk/{desk}/layout/close_pane", pane_verbs),
    ("desk/{desk}/layout/set_sync", pane_verbs),
    ("desk/{desk}/layout/set_link", pane_verbs),
    ("desk/{desk}/layout/move_pane", pane_verbs),
    ("desk/{desk}/layout/resize", pane_verbs),
    ("desk/{desk}/layout/popup", pane_verbs),
    ("/read/desk/{desk}/layout", pane_verbs),
    ("desk/{desk}/layouts/add", layout_strip),
    ("desk/{desk}/layouts/pick", layout_strip),
    ("desk/{desk}/layouts/rename", layout_strip),
    ("desk/{desk}/layouts/order", layout_strip),
    ("desk/{desk}/layouts/copy", layout_strip),
    ("desk/{desk}/layouts/remove", layout_strip),
    ("/read/desk/{desk}/layouts", layout_strip),
    ("/read/routes", route_catalog),
    ("/read/openapi", route_catalog),
];

/// The one Desk opens on the symbol `FAKE` serves, so its panes load.
fn boot() -> Kernel {
    Kernel::boot(
        &super::example(),
        tempfile::tempdir().unwrap(),
        |command| {
            command
                .env("TAJI_SYMBOL", "equity:FAKE")
                .env("TAJI_TIMEFRAME", "1m");
        },
        |kernel| {
            kernel
                .ask("GET", "/read/desks", "")
                .is_some_and(|(code, body)| code == 200 && body.starts_with(b"[{"))
        },
    )
}

fn get(kernel: &Kernel, path: &str) -> Value {
    let (code, said) = kernel.json("GET", path, "");
    assert_eq!(code, 200, "{path}: {said}");
    said
}

/// `path` posted `body` and answered `code`.
fn post(kernel: &Kernel, path: &str, body: Value, code: u16) -> Value {
    let (got, said) = kernel.json("POST", &format!("/verb/{path}"), &body.to_string());
    assert_eq!(got, code, "{path} {body}: {said}");
    said
}

fn desks(kernel: &Kernel) -> Vec<Value> {
    get(kernel, "/read/desks").as_array().unwrap().clone()
}

/// The Desk row `id` of `/read/desks`.
fn row(kernel: &Kernel, id: &str) -> Value {
    desks(kernel)
        .into_iter()
        .find(|row| row["id"] == id)
        .unwrap()
}

fn first_desk(kernel: &Kernel) -> String {
    desks(kernel)[0]["id"].as_str().unwrap().to_string()
}

/// The first Desk with its Trading layout closed down to the chart.
fn chart_alone(kernel: &Kernel) -> String {
    let desk = first_desk(kernel);
    let node = format!("/read/desk/{desk}/layout");
    let layout = get(kernel, &node);
    for pane in layout["panes"].as_array().unwrap() {
        if pane["paneId"] != layout["chart_pane_id"] {
            let body = json!({"pane_id": pane["paneId"]});
            post(kernel, &format!("desk/{desk}/layout/close_pane"), body, 200);
        }
    }
    desk
}

/// The catalog lists `/read/desks` as a `GET` the agent may make, and the
/// OpenAPI document holds its path.
#[test]
fn route_catalog() {
    let kernel = boot();
    let rows = get(&kernel, "/read/routes")["rows"]
        .as_array()
        .unwrap()
        .clone();
    let desks = rows
        .iter()
        .find(|row| row["method"] == "GET" && row["route"] == "/read/desks")
        .expect("a /read/desks row");
    assert!(
        desks["scopes"]
            .as_array()
            .unwrap()
            .contains(&json!("agent")),
        "{desks}"
    );
    assert!(get(&kernel, "/read/openapi")["paths"]["/read/desks"]["get"].is_object());
}

/// A new Desk takes the active one's binding and becomes active; switch and
/// rename move the active flag and the name; a note, `DESK.md` and a document
/// land where their reads find them; delete takes the Desk's nodes with it.
#[test]
fn desk_life() {
    let kernel = boot();
    let first = first_desk(&kernel);
    assert_eq!(row(&kernel, &first)["active"], true);

    let made = post(
        &kernel,
        "desks/new",
        json!({"name": "Scalp", "instructions": "fade the open"}),
        200,
    );
    let desk = made["desk"].as_str().unwrap().to_string();
    assert_eq!(desks(&kernel).len(), 2);
    let new = row(&kernel, &desk);
    assert_eq!(
        (&new["active"], &new["name"]),
        (&json!(true), &json!("Scalp"))
    );
    assert_eq!(row(&kernel, &first)["active"], false);
    let node = format!("/read/desk/{desk}");
    let trading = get(&kernel, &format!("{node}/layout"));
    let chart = trading["chart_pane_id"].as_u64().unwrap();
    let kinds: Vec<Vec<Value>> = stacks(&trading)
        .iter()
        .map(|stack| {
            stack
                .iter()
                .map(|id| pane(&trading, *id)["kind"].clone())
                .collect()
        })
        .collect();
    assert_eq!(
        kinds,
        [
            vec![json!("chart")],
            vec![json!("book")],
            vec![json!("watchlist"), json!("alerts"), json!("notes")]
        ]
    );
    let root = &trading["layout"]["value"]["root"]["split"];
    assert_eq!(
        (&root["at"], &root["a"]["split"]["at"]),
        (&json!(19), &json!(16))
    );
    assert_eq!(focused(&trading), chart);
    assert_eq!(root["b"]["stack"]["active"], stacks(&trading)[2][0]);
    assert_eq!(
        get(&kernel, &format!("{node}/instructions"))["text"],
        "fade the open"
    );

    post(&kernel, &format!("desk/{first}/switch"), json!({}), 200);
    assert_eq!(row(&kernel, &first)["active"], true);
    assert_eq!(row(&kernel, &desk)["active"], false);

    post(
        &kernel,
        &format!("desk/{desk}/rename"),
        json!({"name": "Scalp 2"}),
        200,
    );
    assert_eq!(row(&kernel, &desk)["name"], "Scalp 2");

    let order = |kernel: &Kernel| -> Vec<String> {
        desks(kernel)
            .iter()
            .map(|row| row["id"].as_str().unwrap().to_string())
            .collect()
    };
    assert_eq!(order(&kernel), [first.clone(), desk.clone()]);
    post(&kernel, "desks/order", json!({"ids": [&desk, &first]}), 200);
    assert_eq!(order(&kernel), [desk.clone(), first.clone()]);
    let refused = post(&kernel, "desks/order", json!({"ids": [&desk]}), 400);
    assert_eq!(refused["error"], "bad_ask");
    assert_eq!(order(&kernel), [desk.clone(), first.clone()]);
    post(&kernel, "desks/order", json!({"ids": [&first, &desk]}), 200);
    assert_eq!(order(&kernel), [first.clone(), desk.clone()]);

    let noted = post(
        &kernel,
        &format!("desk/{desk}/notes/add"),
        json!({"text": "watch the gap", "author": "agent"}),
        200,
    );
    assert_eq!(noted["count"], 1);
    assert_eq!(row(&kernel, &desk)["notes"], 1);
    let notes = get(&kernel, &format!("{node}/notes"));
    assert_eq!(
        (&notes[0]["text"], &notes[0]["author"]),
        (&json!("watch the gap"), &json!("agent"))
    );

    let write = format!("desk/{desk}/write");
    post(
        &kernel,
        &write,
        json!({"file": "DESK.md", "body": "fade the close"}),
        200,
    );
    assert_eq!(
        get(&kernel, &format!("{node}/instructions"))["text"],
        "fade the close"
    );
    post(
        &kernel,
        &write,
        json!({"file": "documents/plan.md", "body": "buy dips"}),
        200,
    );
    let documents = get(&kernel, &format!("{node}/documents"));
    assert_eq!(
        (&documents[0]["name"], &documents[0]["bytes"]),
        (&json!("plan.md"), &json!(8))
    );
    let refused = post(&kernel, &write, json!({"file": "../x", "body": "no"}), 400);
    assert_eq!(refused["error"], "bad_ask");

    post(&kernel, &format!("desk/{desk}/delete"), json!({}), 200);
    assert_eq!(desks(&kernel).len(), 1);
    let (code, _) = kernel.json("GET", &format!("{node}/notes"), "");
    assert_eq!(code, 404);
}

/// The layout node's stacks depth-first (reading order), each its panes.
fn stacks(layout: &Value) -> Vec<Vec<u64>> {
    fn walk(node: &Value, out: &mut Vec<Vec<u64>>) {
        if let Some(split) = node.get("split") {
            walk(&split["a"], out);
            walk(&split["b"], out);
        } else {
            let panes = node["stack"]["panes"].as_array().unwrap();
            out.push(panes.iter().map(|id| id.as_u64().unwrap()).collect());
        }
    }
    let mut out = Vec::new();
    walk(&layout["layout"]["value"]["root"], &mut out);
    out
}

fn focused(layout: &Value) -> u64 {
    layout["layout"]["value"]["focused"].as_u64().unwrap()
}

fn pane(layout: &Value, id: u64) -> Value {
    layout["panes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|pane| pane["paneId"] == id)
        .cloned()
        .unwrap_or(Value::Null)
}

/// The window's pane verbs on the active layout: a preset applied, panes
/// added beside and as tabs, moved, a split resized under its panes' least
/// sizes, focused, rekinded, a popup opened, answered, refused and placed,
/// the user's panes refused removal and closed, and the sync toggles.
#[test]
fn pane_verbs() {
    let kernel = boot();
    let desk = chart_alone(&kernel);
    let node = format!("/read/desk/{desk}/layout");
    let verb = |name: &str, body: Value, code: u16| {
        post(&kernel, &format!("desk/{desk}/layout/{name}"), body, code)
    };
    let layout = || get(&kernel, &node);
    let new = |said: Value| said["pane_ids"][0].as_u64().unwrap();

    let one = layout();
    let first = one["chart_pane_id"].as_u64().unwrap();
    assert_eq!(stacks(&one), [[first]]);

    let said = verb(
        "set_layout",
        json!({"preset": "two_col", "panes": [{"slot": 1, "symbol": "equity:FAKE", "timeframe": "5m"}]}),
        200,
    );
    let second = said["pane_ids"][1].as_u64().unwrap();
    assert_eq!(said["pane_ids"][0], first);
    let now = layout();
    assert_eq!(stacks(&now), [[first], [second]]);
    assert_eq!(pane(&now, second)["timeframe"], "5m");

    let third = new(verb(
        "add_pane",
        json!({"anchor_pane_id": first, "position": "below", "symbol": "equity:FAKE", "timeframe": "D"}),
        200,
    ));
    let now = layout();
    assert_eq!(stacks(&now), [[first], [third], [second]]);
    assert_eq!(pane(&now, third)["timeframe"], "D");
    assert_eq!(focused(&now), third);

    verb("focus_pane", json!({"pane_id": second}), 200);
    assert_eq!(focused(&layout()), second);

    verb(
        "set_kind",
        json!({"pane_id": second, "kind": "ladder"}),
        200,
    );
    assert_eq!(pane(&layout(), second)["kind"], "ladder");

    // A pane this token made is the user's, and `remove_pane` takes only the agent's.
    for user in [first, third] {
        let refused = verb("remove_pane", json!({"pane_id": user}), 409);
        assert_eq!(refused["error"], "declined");
    }
    verb("close_pane", json!({"pane_id": third}), 200);
    assert_eq!(stacks(&layout()), [[first], [second]]);

    // No anchor is the focused pane; a tab joins its stack, drawn and focused.
    let book = new(verb(
        "add_pane",
        json!({"kind": "book", "position": "tab"}),
        200,
    ));
    let now = layout();
    assert_eq!(stacks(&now), [vec![first], vec![second, book]]);
    assert_eq!(focused(&now), book);

    // Below `first` (a chart, 6x6 in lines) in the 12-wide left half: each
    // keeps 12 rows, `book` (7x4) fits its 12 columns.
    verb(
        "move_pane",
        json!({"pane_id": book, "anchor_pane_id": first, "position": "below"}),
        200,
    );
    let now = layout();
    assert_eq!(stacks(&now), [[first], [book], [second]]);
    let root = &now["layout"]["value"]["root"]["split"];
    assert_eq!((&root["dir"], &root["at"]), (&json!("row"), &json!(12)));

    // The line clamps at 7, where `book` keeps its 7 columns (`first` would
    // stop at 6); at 23, at 19, where `second`, a ladder, keeps its 5.
    verb("resize", json!({"split": root["id"], "at": 23}), 200);
    assert_eq!(layout()["layout"]["value"]["root"]["split"]["at"], 19);
    verb("resize", json!({"split": root["id"], "at": 1}), 200);
    assert_eq!(layout()["layout"]["value"]["root"]["split"]["at"], 7);
    // Right of `first`, now 7 wide, `first` would keep 3 of its 6 columns.
    let refused = verb(
        "add_pane",
        json!({"anchor_pane_id": first, "position": "right", "kind": "watchlist"}),
        409,
    );
    assert_eq!(refused["error"], "no_room");
    let refused = verb("resize", json!({"split": 999, "at": 4}), 404);
    assert_eq!(refused["error"], "unknown_split");

    let list = new(verb("popup", json!({"kind": "watchlist"}), 200));
    assert_eq!(layout()["popup"], list);
    verb("set_link", json!({"pane_id": list, "link": "rhomb"}), 200);
    let linked = (layout()["panes"].as_array().unwrap().iter())
        .find(|pane| pane["paneId"] == list)
        .map(|pane| pane["link"].clone());
    assert_eq!(linked, Some(json!("rhomb")));
    assert_eq!(new(verb("popup", json!({"kind": "watchlist"}), 200)), list);
    verb("close_pane", json!({"pane_id": book}), 200);
    assert_eq!(stacks(&layout()), [[first], [second]]);
    let refused = verb("popup", json!({"kind": "book"}), 409);
    assert_eq!(refused["error"], "popup_open");
    assert_eq!(new(verb("popup", json!({"kind": "ladder"}), 200)), second);
    assert_eq!(focused(&layout()), second);

    verb(
        "move_pane",
        json!({"pane_id": list, "anchor_pane_id": second, "position": "tab"}),
        200,
    );
    let now = layout();
    assert_eq!(now["popup"], Value::Null);
    assert_eq!(stacks(&now), [vec![first], vec![second, list]]);

    verb("close_pane", json!({"pane_id": list}), 200);
    verb("close_pane", json!({"pane_id": second}), 200);
    assert_eq!(stacks(&layout()), [[first]]);
    verb("close_pane", json!({"pane_id": first}), 200);
    let empty = layout();
    assert_eq!(empty["layout"], json!({"kind": "empty"}));
    assert_eq!(empty["chart_pane_id"], Value::Null);

    assert_eq!(layout()["sync"]["symbol"], false);
    verb("set_sync", json!({"symbol": true, "crosshair": false}), 200);
    let sync = layout()["sync"].clone();
    assert_eq!(
        (&sync["symbol"], &sync["crosshair"]),
        (&json!(true), &json!(false))
    );
}

#[test]
fn closing_the_only_pane_leaves_empty() {
    let kernel = boot();
    let desk = chart_alone(&kernel);
    let node = format!("/read/desk/{desk}/layout");
    let first = get(&kernel, &node)["chart_pane_id"].as_u64().unwrap();
    post(
        &kernel,
        &format!("desk/{desk}/layout/close_pane"),
        json!({"pane_id": first}),
        200,
    );
    let now = get(&kernel, &node);
    assert_eq!(now["layout"], json!({"kind": "empty"}));
    assert_eq!(now["chart_pane_id"], Value::Null);
}

#[test]
fn rekinding_the_only_chart_to_ladder_clears_chart_pane_id() {
    let kernel = boot();
    let desk = first_desk(&kernel);
    let node = format!("/read/desk/{desk}/layout");
    let first = get(&kernel, &node)["chart_pane_id"].as_u64().unwrap();
    post(
        &kernel,
        &format!("desk/{desk}/layout/set_kind"),
        json!({"pane_id": first, "kind": "ladder"}),
        200,
    );
    let now = get(&kernel, &node);
    assert_eq!(now["chart_pane_id"], Value::Null);
    assert_eq!(pane(&now, first)["kind"], "ladder");
}

/// A desk whose layout holds no chart still makes new desks (they open on its fallback binding).
#[test]
fn a_desk_with_no_chart_still_makes_new_desks() {
    let kernel = boot();
    let desk = first_desk(&kernel);
    let node = format!("/read/desk/{desk}/layout");
    let first = get(&kernel, &node)["chart_pane_id"].as_u64().unwrap();
    post(
        &kernel,
        &format!("desk/{desk}/layout/set_kind"),
        json!({"pane_id": first, "kind": "ladder"}),
        200,
    );
    assert_eq!(get(&kernel, &node)["chart_pane_id"], Value::Null);
    post(&kernel, "desks/new", json!({"name": "after"}), 200);
}

/// A chart added with no symbol or timeframe, on a desk with no chart, opens on the desk's last binding.
#[test]
fn a_chart_added_bare_to_a_desk_with_no_chart_opens() {
    let kernel = boot();
    let desk = first_desk(&kernel);
    let node = format!("/read/desk/{desk}/layout");
    let first = get(&kernel, &node)["chart_pane_id"].as_u64().unwrap();
    let verb =
        |name: &str, body: Value| post(&kernel, &format!("desk/{desk}/layout/{name}"), body, 200);
    verb("set_kind", json!({"pane_id": first, "kind": "ladder"}));
    let added = verb("add_pane", json!({"kind": "chart"}))["pane_ids"][0].clone();
    let read = get(&kernel, &node);
    assert_eq!(read["chart_pane_id"], added, "{read}");
    let pane = read["panes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["paneId"] == added)
        .cloned();
    assert!(
        pane.is_some_and(|p| p["symbol"].is_string() && p["timeframe"].is_string()),
        "{read}"
    );
}

/// The strip as `(id, name, active)`.
fn strip(kernel: &Kernel, desk: &str) -> Vec<(u64, String, bool)> {
    get(kernel, &format!("/read/desk/{desk}/layouts"))
        .as_array()
        .unwrap()
        .iter()
        .map(|row| {
            (
                row["id"].as_u64().unwrap(),
                row["name"].as_str().unwrap().to_string(),
                row["active"].as_bool().unwrap(),
            )
        })
        .collect()
}

/// The named layouts: one is added over a preset (and is active), another
/// picked back, renamed, copied and removed, the active one handing over to
/// its left neighbour.
#[test]
fn layout_strip() {
    let kernel = boot();
    let desk = chart_alone(&kernel);
    let verb = |name: &str, body: Value, code: u16| {
        post(&kernel, &format!("desk/{desk}/layouts/{name}"), body, code)
    };
    let panes = || {
        get(&kernel, &format!("/read/desk/{desk}/layout"))["panes"]
            .as_array()
            .unwrap()
            .len()
    };

    let first = strip(&kernel, &desk)[0].0;
    assert_eq!(strip(&kernel, &desk), [(first, "Layout 1".into(), true)]);

    let added = verb("add", json!({"name": "Options", "preset": "two_col"}), 200);
    let options = added["id"].as_u64().unwrap();
    assert_eq!(
        strip(&kernel, &desk),
        [
            (first, "Layout 1".into(), false),
            (options, "Options".into(), true)
        ]
    );
    assert_eq!(panes(), 2);

    verb("pick", json!({"id": first}), 200);
    assert!(strip(&kernel, &desk)[0].2);
    assert_eq!(panes(), 1);

    verb("rename", json!({"id": options, "name": "Swing"}), 200);
    assert_eq!(strip(&kernel, &desk)[1].1, "Swing");

    let copied = verb("copy", json!({"name": "Swing 2"}), 200);
    let copy = copied["id"].as_u64().unwrap();
    assert_eq!(
        strip(&kernel, &desk)[2],
        (copy, "Swing 2".to_string(), true)
    );

    verb("remove", json!({"id": copy}), 200);
    assert_eq!(
        strip(&kernel, &desk),
        [
            (first, "Layout 1".into(), false),
            (options, "Swing".into(), true)
        ]
    );
    verb("order", json!({"ids": [options, first]}), 200);
    assert_eq!(
        strip(&kernel, &desk),
        [
            (options, "Swing".into(), true),
            (first, "Layout 1".into(), false)
        ]
    );
    let refused = verb("order", json!({"ids": [first, first]}), 400);
    assert_eq!(refused["error"], "bad_ask");
    assert_eq!(strip(&kernel, &desk)[0].0, options);

    let refused = verb("remove", json!({"id": 99}), 404);
    assert_eq!(refused["error"], "layout");
}
