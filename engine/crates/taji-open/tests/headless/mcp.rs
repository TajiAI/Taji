//! The MCP bridge (`agent/src/mcp/stdio.ts`, run by `bun`) over a booted
//! headless kernel: the nine tools `tools/list` names call the routes of
//! [`ARGS`]; and a bridge with nothing listening boots the kernel itself.
//! Needs `bun` on `PATH` and `pnpm install` in the repo.

use std::io::{BufRead, BufReader, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

use serde_json::json;

use super::*;

/// The bridge on stdio, killed however the test ends.
struct Bridge {
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
    next: u64,
}

impl Bridge {
    /// `bun run agent/src/mcp/stdio.ts` with the env a kernel on `root` gets
    /// (so the bridge's `HOME` and `TAJI_HOME` are the test's, never the
    /// user's), on `port`, with `TAJI_BIN` = `bin`; its stderr in
    /// `root/bridge.log`. Answers once `initialize` (the 2025-era handshake) has.
    fn spawn(root: &Path, port: u16, bin: &Path) -> Bridge {
        let mut command = Command::new("bun");
        for (key, value) in kernel::command(bin, root).get_envs() {
            match value {
                Some(value) => command.env(key, value),
                None => command.env_remove(key),
            };
        }
        command
            .env("TAJI_WIRE", port.to_string())
            .env("TAJI_BIN", bin)
            .args(["run", "agent/src/mcp/stdio.ts"])
            .current_dir(env!("TAJI_CHECKOUT"))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(std::fs::File::create(root.join("bridge.log")).unwrap());
        let mut child = command.spawn().expect("`bun` on PATH");
        let mut bridge = Bridge {
            stdin: child.stdin.take().unwrap(),
            stdout: BufReader::new(child.stdout.take().unwrap()),
            child,
            next: 0,
        };
        bridge.request(
            "initialize",
            json!({"protocolVersion": "2025-06-18", "capabilities": {},
                "clientInfo": {"name": "headless", "version": "0"}}),
        );
        bridge.send(&json!({"jsonrpc": "2.0", "method": "notifications/initialized"}));
        bridge
    }

    fn send(&mut self, message: &Value) {
        writeln!(self.stdin, "{message}").expect("the bridge reads stdin");
    }

    /// The `result` of `method`; panics on a JSON-RPC error or a closed stdout.
    fn request(&mut self, method: &str, params: Value) -> Value {
        self.next += 1;
        let id = self.next;
        self.send(&json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}));
        let mut line = String::new();
        loop {
            line.clear();
            let read = self.stdout.read_line(&mut line).unwrap();
            assert!(
                read > 0,
                "the bridge closed stdout awaiting {method} (bridge.log; `pnpm install`?)"
            );
            let message: Value = serde_json::from_str(&line).unwrap();
            if message["id"] == id {
                assert!(message["error"].is_null(), "{method}: {message}");
                return message["result"].clone();
            }
        }
    }

    /// `tools/call`: the answer's text and whether it is an error.
    fn call(&mut self, name: &str, args: Value) -> (String, bool) {
        let result = self.request("tools/call", json!({"name": name, "arguments": args}));
        let text = result["content"][0]["text"].as_str().unwrap_or_default();
        (text.to_string(), result["isError"] == true)
    }
}

impl Drop for Bridge {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Bounded: true once nothing answers on `port`.
fn stops(port: u16) -> bool {
    let deadline = Instant::now() + kernel::HANG;
    while Instant::now() < deadline {
        if TcpStream::connect(SocketAddr::from(([127, 0, 0, 1], port))).is_err() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    false
}

/// What a row's call must answer: a read is not an error; a setter is not
/// an error and its `read` read-back holds (`Set`) or lacks (`Gone`) the
/// needle; a route that cannot succeed keylessly answers its refusal; one the
/// agent's token always parks answers its approval at once.
enum Want {
    Read,
    Set(&'static str, &'static str),
    Gone(&'static str, &'static str),
    Refused(&'static str),
    Parked,
}

use Want::*;

/// `(tool, args, want, keep)`, called in this order; every listed tool has a
/// row. `$name` in args, paths and needles is a value kept off an earlier
/// answer: `keep` names it and its JSON pointer, the last `/` segment of what
/// is there.
type Row = (
    &'static str,
    &'static str,
    Want,
    &'static [(&'static str, &'static str)],
);

#[rustfmt::skip]
const ARGS: &[Row] = &[
    ("describe", r#"{"q": "desk"}"#, Read, &[]),
    ("describe", r#"{"route": "verb/desks/new"}"#, Read, &[]),
    ("read", r#"{"route": "/read/desks"}"#, Read, &[("spare", "/0/id")]),
    ("read", r#"{"route": "/"}"#, Read, &[]),
    ("read", r#"{"route": "/read/calendar/equity", "query": {"from": "2026-11-09", "to": "2026-11-14"}}"#, Read, &[]),
    ("read", r#"{"route": "/read/link/rate_limits"}"#, Read, &[]),
    ("read", r#"{"route": "get/bars", "query": {"symbols": "equity:FAKE", "timeframe": "D", "from": "2026-11-09", "to": "2026-11-14", "provider": "fake"}}"#, Read, &[]),
    ("read", r#"{"route": "get/quotes", "query": {"symbols": "equity:FAKE", "provider": "fake"}}"#, Read, &[]),
    ("read", r#"{"route": "get/search", "query": {"search": "FAKE", "exact": true}}"#, Read, &[]),
    ("commit", r#"{"route": "/verb/data/dump", "body": {"dataset": "bars:fake:FAKE:D:split-spinoff"}}"#, Read, &[]),
    ("wait", r#"{"path": "desks", "timeout_ms": 100}"#, Read, &[]),
    ("call", r#"{"route": "/verb/desks/new", "body": {"name": "mcp"}}"#, Set("desks", r#""name":"mcp""#), &[("desk", "/desk")]),
    ("read", r#"{"route": "/read/desk/$desk"}"#, Read, &[]),
    ("call", r#"{"route": "/verb/desk/$desk/rename", "body": {"name": "renamed"}}"#, Set("desks", r#""name":"renamed""#), &[]),
    ("call", r#"{"route": "/verb/desk/$desk/notes/add", "body": {"text": "a finding"}}"#, Set("desk/$desk/notes", "a finding"), &[]),
    ("call", r#"{"route": "/verb/desk/$desk/chart/set_view", "body": {"axis": "left"}}"#, Set("desk/$desk/chart/view", r#""axis":"left""#), &[]),
    ("call", r#"{"route": "/verb/ui/point", "body": {"desk": "$desk", "time": 1794580200, "price": 101, "label": "here"}}"#, Set("ui/point", "here"), &[]),
    ("call", r##"{"route": "/verb/desk/$desk/chart/add_annotation", "body": {"primitive": {"kind": "horizontal", "payload": {"anchor": {"kind": "price_only", "price": 101}}}, "style": {"color": "#3b82f6", "opacity": 0.8, "width": "medium", "line_style": "solid"}, "scope": {"kind": "desk"}}}"##, Set("desk/$desk/chart/objects", "$object"), &[("object", "/node")]),
    ("call", r#"{"route": "/verb/desk/$desk/chart/delete_object", "body": {"id": "$object"}}"#, Gone("desk/$desk/chart/objects", "$object"), &[]),
    ("call", r#"{"route": "/verb/desk/$desk/chart/undo"}"#, Set("desk/$desk/chart/objects", "$object"), &[]),
    ("call", r#"{"route": "/verb/desk/$desk/chart/add_indicator", "body": {"definition": "sma", "params": {"period": 10}}}"#, Set("desk/$desk/chart/indicators", "$indicator"), &[("indicator", "/node")]),
    ("call", r#"{"route": "/verb/desk/$desk/chart/update_indicator", "body": {"id": "$indicator", "params": {"period": 20}}}"#, Set("desk/$desk/chart/indicators", r#""period":20"#), &[]),
    ("call", r#"{"route": "/verb/desk/$desk/chart/remove_indicator", "body": {"id": "$indicator"}}"#, Gone("desk/$desk/chart/indicators", "$indicator"), &[]),
    ("call", r#"{"route": "/verb/desk/$desk/indicators/check", "body": {"source": "$source"}}"#, Read, &[]),
    ("call", r#"{"route": "/verb/desk/$desk/indicators/write", "body": {"name": "close_line", "source": "$source"}}"#, Set("desk/$desk/catalog/indicator/close_line", r#""id":"close_line""#), &[]),
    ("call", r#"{"route": "/verb/desk/$desk/layouts/add", "body": {"name": "second", "preset": "two_col"}}"#, Set("desk/$desk/layouts", "second"), &[("layout", "/id")]),
    ("call", r#"{"route": "/verb/desk/$desk/layouts/rename", "body": {"id": $layout, "name": "third"}}"#, Set("desk/$desk/layouts", "third"), &[]),
    ("call", r#"{"route": "/verb/desk/$desk/layouts/pick", "body": {"id": 1}}"#, Set("desk/$desk/layouts", r#""active":true,"id":1"#), &[]),
    ("commit", r#"{"route": "/verb/desk/$desk/layouts/remove", "body": {"id": $layout}}"#, Gone("desk/$desk/layouts", "third"), &[]),
    ("call", r#"{"route": "/verb/desk/$desk/layouts/add", "body": {"name": "split", "preset": "single"}}"#, Set("desk/$desk/layouts", "split"), &[]),
    ("call", r#"{"route": "/verb/desk/$desk/layout/set_layout", "body": {"preset": "two_col"}}"#, Set("desk/$desk/layout", r#""paneId":$right"#), &[("left", "/pane_ids/0"), ("right", "/pane_ids/1")]),
    ("call", r#"{"route": "/verb/desk/$desk/layout/add_pane", "body": {"anchor_pane_id": $left, "position": "below", "kind": "watchlist"}}"#, Set("desk/$desk/layout", r#""kind":"watchlist""#), &[("pane", "/pane_ids/0")]),
    ("commit", r#"{"route": "/verb/desk/$desk/layout/set_kind", "body": {"pane_id": $pane, "kind": "book"}}"#, Set("desk/$desk/layout", r#""kind":"book""#), &[]),
    ("commit", r#"{"route": "/verb/desk/$desk/layout/close_pane", "body": {"pane_id": $pane}}"#, Gone("desk/$desk/layout", r#""kind":"book""#), &[]),
    ("call", r#"{"route": "/verb/desk/$desk/watches/add", "body": {"symbol": "equity:FAKE", "when": "crosses_up", "price": 150}}"#, Set("desk/$desk/watches", "$watch"), &[("watch", "/id")]),
    ("call", r#"{"route": "/verb/desk/$desk/watches/edit", "body": {"id": "$watch", "price": 160}}"#, Set("desk/$desk/watches", r#""price":160"#), &[]),
    ("commit", r#"{"route": "/verb/desk/$desk/watches/remove", "body": {"id": "$watch"}}"#, Gone("desk/$desk/watches", "$watch"), &[]),
    ("call", r#"{"route": "/verb/desk/$desk/watchlist/add", "body": {"symbol": "equity:FAKE"}}"#, Set("desk/$desk/watchlist", "equity:FAKE"), &[]),
    ("commit", r#"{"route": "/verb/desk/$desk/watchlist/remove", "body": {"symbol": "equity:FAKE"}}"#, Set("desk/$desk/watchlist", r#"{"name":"Watchlist","symbols":0}"#), &[]),
    ("call", r#"{"route": "/verb/ui/settings/set", "body": {"key": "taji.mcp_test", "value": 7}}"#, Set("ui/settings", r#""taji.mcp_test":7"#), &[]),
    // The window is `TAJI_BIN ui`, a binary the bridge here is given none of.
    ("ui_open", "{}", Refused("no Taji binary"), &[]),
    ("link_choose", "{}", Read, &[]),
    // The agent's link, unlink and approve always wait for the user.
    ("commit", r#"{"route": "/verb/link/venue/link", "body": {"venue": "ibkr"}}"#, Parked, &[]),
    ("commit", r#"{"route": "/verb/link/accounts/taji_sim/approve", "body": {"approved": false}}"#, Parked, &[]),
    ("stage", r#"{"route": "/verb/trading/taji_sim/draft/clear"}"#, Read, &[]),
    ("order", r#"{"route": "/verb/trading/taji_sim/orders/cancel_all"}"#, Read, &[]),
    // A route of another effect is refused, naming its tool.
    ("call", r#"{"route": "/verb/desk/$desk/delete"}"#, Refused("use `commit`"), &[]),
    ("call", r#"{"route": "/verb/report/write", "body": {"kind": "issue", "words": "the chart froze"}}"#, Set("reports", "$report"), &[("report", "/id")]),
    // The test kernel runs with `TAJI_NO_REPORT=1`.
    ("commit", r#"{"route": "/verb/report/send", "body": {"id": "$report"}}"#, Refused("reports_off"), &[]),
    ("call", r#"{"route": "/verb/desk/$spare/switch"}"#, Set("", r#""active":"$spare""#), &[]),
    ("commit", r#"{"route": "/verb/desk/$desk/delete"}"#, Gone("desks", "$desk"), &[]),
    ("commit", r#"{"route": "/verb/ui/quit"}"#, Read, &[]),
];

/// `text` with every kept `$name` replaced.
fn fill(text: &str, kept: &[(String, String)]) -> String {
    // Longest name first, so `$desk` never eats part of a longer one.
    let mut kept = kept.to_vec();
    kept.sort_by_key(|(name, _)| std::cmp::Reverse(name.len()));
    kept.iter().fold(text.to_string(), |text, (name, value)| {
        text.replace(&format!("${name}"), value)
    })
}

/// Every [`ARGS`] row called through the tool it names, each listed tool by
/// at least one, the setters read back with `read`; the last, `ui/quit`,
/// stops the kernel.
#[test]
fn catalog() {
    let mut kernel = boot();
    // No window binary: `ui_open` must never put one on the screen.
    let mut bridge = Bridge::spawn(
        kernel.root.path(),
        kernel.port,
        &kernel.root.path().join("no-taji"),
    );
    let listed = bridge.request("tools/list", json!({}));
    let listed: Vec<&str> = listed["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|tool| tool["name"].as_str().unwrap())
        .collect();
    let rowless: Vec<&&str> = listed
        .iter()
        .filter(|name| !ARGS.iter().any(|row| row.0 == **name))
        .collect();
    assert!(
        rowless.is_empty(),
        "listed tools with no ARGS row: {rowless:?}"
    );
    let unlisted: Vec<&str> = ARGS
        .iter()
        .map(|row| row.0)
        .filter(|name| !listed.contains(name))
        .collect();
    assert!(
        unlisted.is_empty(),
        "ARGS rows for tools not listed: {unlisted:?}"
    );

    // JSON-escaped, as they sit inside an args string.
    let escaped = |text: &str| {
        serde_json::to_string(text)
            .unwrap()
            .trim_matches('"')
            .to_string()
    };
    let mut kept = vec![
        ("root".to_string(), kernel.root.path().display().to_string()),
        (
            "source".to_string(),
            escaped(&super::indicators::script("mcp")),
        ),
    ];
    for (tool, args, want, keep) in ARGS {
        let args: Value =
            serde_json::from_str(&fill(args, &kept)).unwrap_or_else(|e| panic!("{tool}: {e}"));
        let (text, error) = bridge.call(tool, args.clone());
        for (name, pointer) in *keep {
            let answer: Value =
                serde_json::from_str(&text).unwrap_or_else(|e| panic!("{tool}: {e}: {text}"));
            let value = match answer.pointer(pointer) {
                Some(Value::String(value)) => value.rsplit('/').next().unwrap().to_string(),
                Some(value) => value.to_string(),
                None => panic!("{tool}: no {pointer}: {text}"),
            };
            kept.push((name.to_string(), value));
        }
        let mut read = |path: &str| {
            let path = fill(path, &kept);
            let route = if path.is_empty() {
                "/".to_string()
            } else {
                format!("/read/{path}")
            };
            let (back, error) = bridge.call("read", json!({ "route": route }));
            assert!(!error, "{tool}: read {route}: {back}");
            back
        };
        match want {
            Refused(word) => assert!(text.contains(word), "{tool} {args}: not `{word}`: {text}"),
            _ if error => panic!("{tool} {args}: {text}"),
            Parked => assert!(
                text.contains(r#""approval":"#) && text.contains("held for the user's approval"),
                "{tool} {args}: not parked: {text}"
            ),
            Read => {}
            Set(path, needle) => {
                let needle = fill(needle, &kept);
                let back = read(path);
                assert!(
                    back.contains(&needle),
                    "{tool}: {path} lacks {needle}: {back}"
                );
            }
            Gone(path, needle) => {
                let needle = fill(needle, &kept);
                let back = read(path);
                assert!(
                    !back.contains(&needle),
                    "{tool}: {path} still holds {needle}: {back}"
                );
            }
        }
    }
    assert!(kernel.exited().success(), "the kernel failed its ui/quit");
}

/// With nothing listening, the bridge's first request boots `TAJI_BIN`
/// headless on its port, answers off it, and `ui/quit` stops it.
/// What a user's words find: each query's route among the first three lines
/// `describe {q}` answers off this kernel's catalog.
#[test]
fn describe_finds_the_route_a_request_names() {
    let kernel = boot();
    let mut bridge = Bridge::spawn(
        kernel.root.path(),
        kernel.port,
        &kernel.root.path().join("no-taji"),
    );
    for (q, route) in [
        ("alert", "/verb/desk/<id>/watches/add"),
        (
            "horizontal line drawing",
            "/verb/desk/<id>/chart/add_annotation",
        ),
        ("split two charts", "/verb/desk/<id>/layout/set_layout"),
        ("watchlist", "/verb/desk/<id>/watchlist/add"),
        ("layout", "/verb/desk/<id>/layout/set_layout"),
        ("note", "/verb/desk/<id>/notes/add"),
        ("indicator", "/verb/desk/<id>/chart/add_indicator"),
        ("reprice", "/verb/trading/<acct>/orders/<order>/reprice"),
        ("calendar", "/read/calendar/<class>"),
    ] {
        let (found, error) = bridge.call("describe", json!({ "q": q }));
        assert!(!error, "{q}: {found}");
        let top: Vec<&str> = (found.lines().take(3))
            .filter_map(|line| line.split(" — ").next()?.split_once(' '))
            .map(|(_, route)| route)
            .collect();
        assert!(top.contains(&route), "{q}: {route} not in\n{found}");
    }
}

#[test]
fn cold_boot() {
    let root = tempfile::tempdir().unwrap();
    let port = TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let mut bridge = Bridge::spawn(root.path(), port, &example());
    let (link, error) = bridge.call("read", json!({"route": "/read/link"}));
    assert!(!error, "{link}");
    assert!(link.contains(r#""id":"taji_sim""#), "{link}");
    let (quit, error) = bridge.call("commit", json!({"route": "/verb/ui/quit"}));
    assert!(!error, "{quit}");
    assert!(stops(port), "the booted kernel still answers after ui/quit");
}

/// The bridge places an order by its own terms, its exits Taji's, and moves it
/// by the `intent_id` the place answered, while the user's ticket stands.
#[test]
fn the_bridge_places_by_terms_and_reprices_beside_the_users_ticket() {
    const DRAFT: &str = "/read/trading/taji_sim/draft";
    let kernel = boot();
    let (code, staged) = kernel.post(
        "/verb/trading/taji_sim/draft/stage",
        &json!({"symbol": "equity:FAKE", "side": "sell", "qty": "2",
            "order_type": "limit", "price": "150", "spot": "101.15"}),
    );
    assert_eq!(code, 200, "{staged}");
    let ticket = kernel.read(DRAFT);
    let mut bridge = Bridge::spawn(
        kernel.root.path(),
        kernel.port,
        &kernel.root.path().join("no-taji"),
    );
    let mut order = |route: &str, body: Value| {
        let (said, error) = bridge.call(
            "order",
            json!({"route": format!("verb/trading/taji_sim/{route}"), "body": body}),
        );
        assert!(!error, "{route}: {said}");
        serde_json::from_str::<Value>(&said).unwrap_or_else(|_| panic!("{route}: {said}"))
    };
    let placed = order(
        "draft/place",
        json!({"draft": {"symbol": "equity:FAKE", "side": "buy", "qty": 10, "order_type": "limit",
            "price": 90, "spot": 101.15, "pairs": [{"take": 95, "stop": 86}]}, "held": true}),
    );
    let id = placed["intent_id"].as_str().expect("an intent_id");
    assert_eq!(placed["node"], format!("trading/taji_sim/orders/{id}"));
    assert_eq!(placed["outcome"]["intent_id"], id, "{placed}");
    assert_eq!(placed["outcome"]["state"], "Acked", "{placed}");
    let moved = order(&format!("orders/{id}/reprice"), json!({"price": 89.5}));
    assert_eq!(moved["outcome"]["price_now"], "89.5", "{moved}");
    assert_eq!(kernel.read(DRAFT), ticket, "the user's ticket stands");
}

/// With the sim row's approvals on, the bridge's place, of a staged draft or
/// by an order's terms, is held for the user and no order is sent; the
/// bridge's `call`, `commit` and `order` are each refused the approve of that
/// hold and the row's approvals verb, the user's alone.
#[test]
fn approvals_hold_the_bridges_place_and_the_bridge_cannot_answer_them() {
    let kernel = boot();
    let (code, row) = kernel.json(
        "POST",
        "/verb/link/accounts/taji_sim/approvals",
        r#"{"on":true}"#,
    );
    assert_eq!(code, 200, "{row}");
    assert_eq!(row["approvals"], true, "{row}");
    let mut bridge = Bridge::spawn(
        kernel.root.path(),
        kernel.port,
        &kernel.root.path().join("no-taji"),
    );

    let (staged, error) = bridge.call(
        "stage",
        json!({"route": "/verb/trading/taji_sim/draft/stage", "body":
            {"symbol": "equity:FAKE", "price": "100.00", "spot": "100.00", "side": "buy"}}),
    );
    assert!(!error, "{staged}");
    let rev = serde_json::from_str::<Value>(&staged).unwrap()["rev"].clone();
    let terms = json!({"symbol": "equity:FAKE", "side": "buy", "qty": 1,
        "order_type": "limit", "price": 100, "spot": 100});
    let mut id = String::new();
    for body in [json!({"rev": rev}), json!({"draft": terms})] {
        let (held, error) = bridge.call(
            "order",
            json!({"route": "/verb/trading/taji_sim/draft/place", "body": body}),
        );
        assert!(!error, "{body}: {held}");
        assert!(
            held.contains("held for the user's approval"),
            "{body}: {held}"
        );
        let first = held.lines().next().unwrap();
        id = serde_json::from_str::<Value>(first).unwrap()["approval"]
            .as_str()
            .unwrap_or_else(|| panic!("{body}: no approval in {held}"))
            .to_string();
    }
    let (code, orders) = kernel.json("GET", "/read/trading/taji_sim/orders", "");
    assert_eq!(code, 200, "{orders}");
    assert_eq!(orders["rows"], json!([]), "a held place sent nothing");

    for route in [
        format!("/verb/approvals/{id}/approve"),
        "/verb/link/accounts/taji_sim/approvals".to_string(),
    ] {
        for tool in ["call", "commit", "order"] {
            let (said, error) = bridge.call(tool, json!({"route": route, "body": {"on": false}}));
            assert!(error, "{tool} {route} was not refused: {said}");
        }
    }
    let (code, held) = kernel.json("GET", &format!("/read/approvals/{id}"), "");
    assert_eq!(code, 200, "{held}");
    assert_eq!(held["state"], "pending", "{held}");
    let (code, link) = kernel.json("GET", "/read/link", "");
    assert_eq!(code, 200, "{link}");
    assert_eq!(link["accounts"][0]["approvals"], true, "{link}");
    let (code, orders) = kernel.json("GET", "/read/trading/taji_sim/orders", "");
    assert_eq!(code, 200, "{orders}");
    assert_eq!(
        orders["rows"],
        json!([]),
        "the refused approve sent nothing"
    );
}
