//! The reads and refusals left over on a booted kernel: the sim account's
//! reads, the order door's route and its kind's schema, the link node's halves and its in-flight verbs,
//! the root, the Desk summary and the catalogs (by kind, by words, one row), the plugin list, the
//! route list and its OpenAPI document, the Agent panel's adapters and its search, the link forms as flows, the unlinked channels and the unset remote.

use serde_json::{Value, json};
use taji_plugin::voice::Voice;

use super::boot;
use super::kernel::Kernel;

pub const COVERS: &[(&str, fn())] = &[
    (
        "/read/trading/taji_sim/capability",
        a_route_places_nothing_and_a_fresh_sim_declares_itself,
    ),
    (
        "/read/trading/taji_sim/breaks",
        a_route_places_nothing_and_a_fresh_sim_declares_itself,
    ),
    (
        "trading/{account}/breaks/{break_id}/adopt",
        a_route_places_nothing_and_a_fresh_sim_declares_itself,
    ),
    (
        "/describe/trading/book",
        a_route_places_nothing_and_a_fresh_sim_declares_itself,
    ),
    (
        "trading/orders/{class}/route",
        a_route_places_nothing_and_a_fresh_sim_declares_itself,
    ),
    (
        "/describe/trading/orders/equity",
        a_route_places_nothing_and_a_fresh_sim_declares_itself,
    ),
    ("/read/link/accounts", link_halves),
    ("/read/link/data", link_halves),
    ("/read/link/forms", link_halves),
    ("/read/link/last", link_halves),
    ("/read/link/linking", link_halves),
    ("/read/link/vault", link_halves),
    ("/read/link/venues", link_halves),
    ("link/venue/start", link_halves),
    ("link/venue/cancel", link_halves),
    ("/", desk_reads),
    ("/read/desk/{desk}", desk_reads),
    ("/read/desk/{desk}/meta", desk_reads),
    ("/read/desk/{desk}/catalog", desk_reads),
    ("/read/catalog", desk_reads),
    (
        "/read/plugins",
        the_plugins_the_adapters_and_the_routes_are_listed,
    ),
    (
        "/describe/plugins",
        the_plugins_the_adapters_and_the_routes_are_listed,
    ),
    (
        "/read/agent/adapters",
        the_plugins_the_adapters_and_the_routes_are_listed,
    ),
    (
        "/read/agent/search",
        the_plugins_the_adapters_and_the_routes_are_listed,
    ),
    (
        "/read/routes",
        the_plugins_the_adapters_and_the_routes_are_listed,
    ),
    (
        "/read/openapi",
        the_plugins_the_adapters_and_the_routes_are_listed,
    ),
    (
        "/read/channels",
        nothing_linked_is_unset_and_its_verbs_change_nothing,
    ),
    (
        "channels/link",
        nothing_linked_is_unset_and_its_verbs_change_nothing,
    ),
    (
        "channels/unlink",
        nothing_linked_is_unset_and_its_verbs_change_nothing,
    ),
    (
        "channels/send",
        nothing_linked_is_unset_and_its_verbs_change_nothing,
    ),
    (
        "/read/voice",
        nothing_linked_is_unset_and_its_verbs_change_nothing,
    ),
    (
        "voice/link",
        nothing_linked_is_unset_and_its_verbs_change_nothing,
    ),
    (
        "voice/unlink",
        nothing_linked_is_unset_and_its_verbs_change_nothing,
    ),
    (
        "/read/remote",
        nothing_linked_is_unset_and_its_verbs_change_nothing,
    ),
    (
        "remote/stop",
        nothing_linked_is_unset_and_its_verbs_change_nothing,
    ),
    (
        "remote/forget",
        nothing_linked_is_unset_and_its_verbs_change_nothing,
    ),
    (
        "remote/sign_out",
        nothing_linked_is_unset_and_its_verbs_change_nothing,
    ),
    ("/read/flows", flows),
    ("flow/open", flows),
    ("flow/mark", flows),
    ("flow/secret", flows),
    ("flow/hand", flows),
    ("flow/need", flows),
    ("flow/pass", flows),
    ("flow/take", flows),
];

const LIMIT_BUY: &str = r#"{"Order":{"instrument":{"Equity":{"symbol":"FAKE"}},"side":"Buy","qty":"1","entry":{"Limit":"50"},"tif":"Gtc"}}"#;

fn get(kernel: &Kernel, path: &str) -> Value {
    let (code, said) = kernel.json("GET", path, "");
    assert_eq!(code, 200, "{path}: {said}");
    said
}

/// `path` posted `body`, answered `code` with the refusal word `error`.
fn refused(kernel: &Kernel, path: &str, body: Value, (code, error): (u16, &str)) {
    let (got, said) = kernel.post(path, &body);
    assert_eq!(
        (got, said["error"].as_str()),
        (code, Some(error)),
        "{path}: {said}"
    );
}

/// The door names the row an order would land on and sends nothing: a named
/// account is the `named` rule, none the `auto` one, another class's kind is
/// refused. Its `kind` is described as a JSON Schema whose `Exec` rides in
/// `$defs`. The sim that row is on declares its capability, holds no break and
/// refuses what only a venue's own credential serves.
#[test]
fn a_route_places_nothing_and_a_fresh_sim_declares_itself() {
    let kernel = boot();
    let kind: Value = serde_json::from_str(LIMIT_BUY).unwrap();
    let (code, named) = kernel.post(
        "/verb/trading/orders/equity/route",
        &json!({"kind": kind, "account": "taji_sim"}),
    );
    assert_eq!(code, 200, "{named}");
    assert_eq!(
        (&named["account"], &named["rule"]),
        (&json!("taji_sim"), &json!("named"))
    );
    assert_eq!(named["rows"][0]["verdict"], "chosen", "{named}");

    let (code, auto) = kernel.post("/verb/trading/orders/equity/route", &json!({"kind": kind}));
    assert_eq!(code, 200, "{auto}");
    assert_eq!(
        (&auto["account"], &auto["rule"]),
        (&json!("taji_sim"), &json!("auto"))
    );

    refused(
        &kernel,
        "/verb/trading/orders/future/route",
        json!({"kind": kind}),
        (400, "wrong_class"),
    );
    let orders = get(&kernel, "/read/trading/taji_sim/orders");
    assert_eq!(orders["rows"], json!([]), "route placed an order");
    let schema = get(&kernel, "/describe/trading/orders/equity");
    assert!(schema["$defs"]["Exec"].is_object(), "{schema}");

    let capability = get(&kernel, "/read/trading/taji_sim/capability");
    assert_eq!(capability["capabilities"]["trade"], true, "{capability}");
    let kinds = capability["capabilities"]["orders"]["kinds"].as_array();
    assert!(kinds.is_some_and(|k| k.contains(&json!("limit"))));

    assert_eq!(get(&kernel, "/read/trading/taji_sim/breaks"), json!([]));
    refused(
        &kernel,
        "/verb/trading/taji_sim/breaks/nope/adopt",
        json!({"reason": "x"}),
        (409, "not_open"),
    );

    let line = get(&kernel, "/describe/trading/book");
    assert_eq!(
        line["line"],
        "paper book · 1 accounts · equity unstated · 0 positions"
    );
}

/// Each `/read/link/<half>` is that field of `/read/link`; nothing is in
/// flight, so `venue/cancel` is `idle` and `venue/start` takes no such venue.
#[test]
fn link_halves() {
    let kernel = boot();
    let whole = get(&kernel, "/read/link");
    for half in ["accounts", "data", "last", "linking", "vault", "venues"] {
        assert_eq!(
            get(&kernel, &format!("/read/link/{half}")),
            whole[half],
            "{half}"
        );
    }
    assert_eq!(whole["accounts"][0]["id"], "taji_sim");
    assert_eq!(whole["vault"]["state"], "unsealed");
    assert_eq!(whole["venues"], json!({}));
    assert!(whole["last"]["verb"].is_null() && whole["linking"]["record"].is_null());

    let forms = get(&kernel, "/read/link/forms");
    let forms = forms["forms"].as_array().unwrap();
    assert!(forms.iter().any(|form| form["form"] == "alpaca-paper"));

    refused(&kernel, "/verb/link/venue/cancel", json!({}), (409, "idle"));
    refused(
        &kernel,
        "/verb/link/venue/start",
        json!({"venue": "nope"}),
        (400, "bad_ask"),
    );
    assert!(get(&kernel, "/read/link/last")["verb"].is_null());
}

/// The root, the Desk's summary and meta, and the catalogs, on the one Desk
/// that opens on `FAKE`.
#[test]
fn desk_reads() {
    let kernel = super::launch(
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
                && kernel
                    .ask("GET", "/read/link", "")
                    .is_some_and(|(code, body)| {
                        code == 200 && String::from_utf8_lossy(&body).contains(r#""bound":true"#)
                    })
        },
    );
    let root = get(&kernel, "/");
    let desk = root["active"].as_str().unwrap().to_string();
    assert_eq!(root["desks"].as_array().map(Vec::len), Some(1), "{root}");
    assert_eq!(root["desks"][0]["id"], desk.as_str());
    assert!(root["trading"]["taji_sim"].is_object());
    // The root's rows are `/read/plugins`' less `details` and each pane kind's `props`.
    let mut plugins = get(&kernel, "/read/plugins");
    for row in plugins.as_array_mut().unwrap() {
        row.as_object_mut().unwrap().remove("details");
        for at in ["/panes", "/ui/panes"] {
            for pane in (row.pointer_mut(at).and_then(Value::as_array_mut))
                .into_iter()
                .flatten()
            {
                pane.as_object_mut().unwrap().remove("props");
            }
        }
    }
    assert_eq!(root["plugins"], plugins);

    let summary = get(&kernel, &format!("/read/desk/{desk}"));
    assert_eq!(summary["id"], desk.as_str(), "{summary}");
    assert_eq!(summary["active"], true);
    assert_eq!(summary["layout"]["symbols"], json!(["equity:FAKE"]));
    let meta = get(&kernel, &format!("/read/desk/{desk}/meta"));
    assert_eq!(meta["id"], desk.as_str(), "{meta}");
    assert_eq!(meta["created_at"], summary["created_at"]);

    // No custom indicator: the Desk's catalog is the built-in one, each
    // indicator badged off the Desk's studies, of which there are none.
    let unbadged = |mut rows: Value| {
        let badges: Vec<Value> = (rows["rows"].as_array_mut().unwrap().iter_mut())
            .filter_map(|row| row.as_object_mut().unwrap().remove("badge"))
            .collect();
        (rows, badges)
    };
    let (catalog, _) = unbadged(get(&kernel, "/read/catalog"));
    assert!(
        catalog["rows"]
            .as_array()
            .is_some_and(|rows| !rows.is_empty())
    );
    let (on_desk, badges) = unbadged(get(&kernel, &format!("/read/desk/{desk}/catalog")));
    assert_eq!(on_desk, catalog);
    assert!(!badges.is_empty());
    for badge in badges.iter().filter(|b| !b.is_null()) {
        assert_eq!(badge["text"], "untested", "{badge}");
    }

    // `news` is a pane and a product: one row each, each read alone.
    for kind in ["pane", "product"] {
        let row = get(&kernel, &format!("/read/catalog/{kind}/news"));
        assert_eq!(
            (&row["kind"], &row["id"]),
            (&json!(kind), &json!("news")),
            "{row}"
        );
        assert!(row["readiness"].is_array(), "{row}");
    }
    let one = get(&kernel, &format!("/read/desk/{desk}/catalog/indicator/rsi"));
    assert_eq!(one["badge"]["text"], "untested", "{one}");
    let found = get(&kernel, "/read/catalog?q=earnings");
    let found = found["rows"].as_array().unwrap();
    assert!(!found.is_empty() && found.len() <= 10, "{found:?}");
    assert!(
        found
            .iter()
            .any(|row| row["kind"] == "product" && row["id"] == "earnings")
    );
    let faces = get(&kernel, "/read/catalog?kind=indicator,layer");
    assert!(
        faces["rows"]
            .as_array()
            .unwrap()
            .iter()
            .all(|row| row["indicator"].is_object())
    );
    let (code, said) = kernel.json("GET", "/read/catalog?kind=widget", "");
    assert_eq!((code, &said["error"]), (400, &json!("bad_ask")), "{said}");
    assert_eq!(kernel.json("GET", "/read/catalog/playbook/news", "").0, 404);
}

/// The plugin list holds the compiled-in `fake` beside the vendors, its
/// describe line counts them, and the Agent panel offers its adapters. The
/// route list and the OpenAPI document hold `/read/desks`, the first naming
/// the agent's scope on it.
#[test]
fn the_plugins_the_adapters_and_the_routes_are_listed() {
    let kernel = boot();
    let rows = get(&kernel, "/read/plugins");
    let rows = rows.as_array().unwrap();
    let fake = rows
        .iter()
        .find(|row| row["id"] == "fake")
        .expect("fake is listed");
    assert_eq!(
        (&fake["source"], &fake["enabled"]),
        (&json!("build"), &json!(true))
    );

    let line = get(&kernel, "/describe/plugins");
    let enabled = rows.iter().filter(|row| row["enabled"] == true).count();
    let want = format!("{} plugins, {enabled} enabled", rows.len());
    assert!(line["line"].as_str().unwrap().starts_with(&want), "{line}");

    let agents = get(&kernel, "/read/agent/adapters");
    let ids: Vec<&str> = agents
        .as_array()
        .unwrap()
        .iter()
        .map(|agent| agent["id"].as_str().unwrap())
        .collect();
    assert_eq!(
        ids,
        ["claude", "codex", "antigravity", "grok", "cursor", "muse"]
    );
    assert_eq!(get(&kernel, "/read/agent/search?q=spy"), json!([]));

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

/// Every link form is a flow; over the unsealed vault one that seals stands on
/// `vault`, and a mark never passes it; one flow reads by `?flow=` with its
/// `prompt`; `flow/open`, `flow/secret` and `flow/hand` refuse what they cannot
/// act on; `flow/need`, `flow/pass` and `flow/take` find no hand-off to move.
#[test]
fn flows() {
    let kernel = boot();
    let flows = get(&kernel, "/read/flows");
    let forms = get(&kernel, "/read/link/forms");
    for form in forms["forms"].as_array().unwrap() {
        let id = form["form"].as_str().unwrap();
        assert_eq!(flows[id]["form"], id, "{id}");
    }
    let alpaca = &flows["alpaca-paper"];
    assert_eq!(alpaca["steps"][0]["id"], "vault");
    assert_eq!(alpaca["at"]["step"], "vault");
    assert_eq!(alpaca["done"], false);
    let one = get(&kernel, "/read/flows?flow=alpaca-paper");
    assert!(one["alpaca-paper"]["prompt"].is_string(), "{one}");

    let ask = |path: &str, body: Value, want| refused(&kernel, path, body, want);
    ask(
        "/verb/flow/open",
        json!({"flow": "alpaca-paper"}),
        (400, "bad_ask"),
    );
    ask(
        "/verb/flow/open",
        json!({"flow": "alpaca-paper", "step": "vault"}),
        (404, "step"),
    );
    ask(
        "/verb/flow/open",
        json!({"flow": "nope", "step": "vault"}),
        (404, "step"),
    );
    let (code, said) = kernel.post("/verb/flow/mark", &json!({"flow": "schwab", "step": "app"}));
    assert_eq!((code, &said), (200, &json!({"marked": "app"})));
    assert_eq!(
        get(&kernel, "/read/flows?flow=schwab")["schwab"]["at"]["step"],
        "vault"
    );
    ask(
        "/verb/flow/mark",
        json!({"flow": "schwab", "step": "nope"}),
        (404, "step"),
    );
    ask(
        "/verb/flow/secret",
        json!({"flow": "nope", "field": "x", "value": "y"}),
        (404, "step"),
    );
    ask("/verb/flow/hand", json!({"flow": "nope"}), (404, "flow"));
    ask("/verb/flow/hand", json!({}), (400, "bad_ask"));

    let (code, said) = kernel.post("/verb/flow/need", &json!({"flow": "first", "need": true}));
    assert_eq!((code, &said), (200, &json!({"needs": false})));
    ask(
        "/verb/flow/need",
        json!({"flow": "nope", "need": true}),
        (404, "flow"),
    );
    let (code, said) = kernel.post(
        "/verb/flow/pass",
        &json!({"flow": "first", "to": "alpaca-paper"}),
    );
    assert_eq!((code, &said), (200, &json!({"passed": false})));
    ask(
        "/verb/flow/pass",
        json!({"flow": "first", "to": "nope"}),
        (404, "flow"),
    );
    ask(
        "/verb/flow/pass",
        json!({"flow": "first"}),
        (400, "bad_ask"),
    );
    let (code, said) = kernel.post("/verb/flow/take", &json!({"flow": "first"}));
    assert_eq!((code, &said), (200, &json!({"taken": false})));
    ask("/verb/flow/take", json!({"flow": "nope"}), (404, "flow"));
    ask(
        "/verb/flow/take",
        json!({"flow": "first", "x": 1}),
        (400, "bad_ask"),
    );
}

/// The remote-access arm reads `unset` until a link, with no phone, and a stop
/// there changes nothing. Every compiled-in channel reads `unlinked`; so do
/// this build's voice providers, each with its arm's voices. Each verb refuses
/// a phone, session, channel or provider it does not hold, and a send finds no
/// channel linked.
#[test]
fn nothing_linked_is_unset_and_its_verbs_change_nothing() {
    let kernel = boot();
    let node = get(&kernel, "/read/remote");
    assert_eq!(
        (&node["state"], &node["via"], &node["devices"]),
        (&json!("unset"), &json!("Tailscale"), &json!([])),
        "{node}"
    );
    let (code, stopped) = kernel.json("POST", "/verb/remote/stop", "{}");
    assert_eq!((code, &stopped), (200, &node), "{stopped}");
    for (path, body, error) in [
        ("/verb/remote/forget", json!({"device": "nope"}), "device"),
        (
            "/verb/remote/sign_out",
            json!({"session": "nope"}),
            "unknown",
        ),
    ] {
        refused(&kernel, path, body, (404, error));
    }

    let channels = get(&kernel, "/read/channels");
    let rows = channels.as_array().unwrap();
    let ids: Vec<&str> = rows.iter().map(|row| row["id"].as_str().unwrap()).collect();
    let mut want = vec!["discord", "slack", "webhook"];
    if cfg!(target_os = "macos") {
        want.push("imessage");
    }
    assert_eq!(ids, want);
    assert!(
        rows.iter().all(|row| row["state"] == "unlinked"),
        "{rows:?}"
    );

    let voice = get(&kernel, "/read/voice");
    let mut rows = voice.clone();
    let arms: [&dyn Voice; 2] = [
        &taji_openai::OpenAi::default(),
        &taji_gemini::Gemini::default(),
    ];
    for (row, arm) in rows.as_array_mut().unwrap().iter_mut().zip(arms) {
        let ids: Vec<_> = row["voices"]
            .as_array()
            .unwrap()
            .iter()
            .map(|one| one["id"].clone())
            .collect();
        assert_eq!(
            ids,
            arm.voices()
                .iter()
                .map(|one| json!(one.id))
                .collect::<Vec<_>>()
        );
        row.as_object_mut().unwrap().remove("voices");
    }
    assert_eq!(
        rows,
        json!([
            {"id": "openai", "name": "OpenAI", "fields": ["key"], "state": "unlinked", "error": null},
            {"id": "gemini", "name": "Gemini", "fields": ["key"], "state": "unlinked", "error": null},
        ])
    );

    for (path, body, error) in [
        (
            "/verb/channels/link",
            json!({"channel": "nope"}),
            "no_channel",
        ),
        (
            "/verb/channels/unlink",
            json!({"channel": "nope"}),
            "no_channel",
        ),
        ("/verb/channels/send", json!({"text": "hi"}), "no_channel"),
        ("/verb/voice/link", json!({"provider": "nope"}), "provider"),
        (
            "/verb/voice/unlink",
            json!({"provider": "nope"}),
            "provider",
        ),
    ] {
        refused(&kernel, path, body, (404, error));
    }
    for (path, was) in [
        ("/read/remote", node),
        ("/read/channels", channels),
        ("/read/voice", voice),
    ] {
        assert_eq!(get(&kernel, path), was, "{path}");
    }
}
