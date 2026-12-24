//! The agent routes' answers that need no `taji register` child to run.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex};

use serde_json::{Value, json};
use taji_trading::ModelEvent;
use tokio::sync::broadcast;

use super::{
    ALL_MARKS, Agents, Asker, Platform, Register, intercept, moves, must_move, registration,
    rest_after,
};
use crate::wire::ws::{Stamped, Stamper};
use crate::wire::{Reply, Request, Served};

const EXE: &str = "/opt/taji/resources/bin/taji";

/// Three rows as `list` answers them: one running this kernel, one running
/// the bridge an older install left, one never registered.
fn rows() -> Value {
    json!([
        {"id": "claude-code", "name": "Claude Code", "config": "~/.claude.json", "registered": true, "command": EXE},
        {"id": "cursor", "name": "Cursor", "config": "~/.cursor/mcp.json", "registered": true, "command": "/home/user/.taji/bin/taji-mcp"},
        {"id": "codex", "name": "Codex", "config": "~/.codex/config.toml", "registered": false, "command": null},
    ])
}

/// A packaged kernel's agents over `dir`, installed at `exe`.
fn agents(dir: &Path, register: Option<PathBuf>, exe: &str) -> Agents {
    let register: Option<Register> =
        register.map(|script| Arc::new(move || Ok(Command::new(&script))) as Register);
    Agents {
        state: dir.to_path_buf(),
        register,
        exe: PathBuf::from(exe),
        rewrites: true,
        env: Vec::new(),
        skill: Ok(dir.join("home/.taji/skills/taji")),
        platforms: Mutex::new(None),
        first_at: Mutex::new(super::first_at(dir)),
        busy: Mutex::new(()),
        ..Agents::boot(dir)
    }
}

fn post(verb: &str, body: &str) -> Request {
    Request {
        method: "POST".to_string(),
        path: format!("/verb/agent/{verb}"),
        body: body.as_bytes().to_vec(),
        token: None,
        scope: taji_plugin::Scope::Local,
        hand: false,
        nonce: None,
        origin: None,
        upgrade: None,
        ws_key: None,
        accept_encoding: None,
        chat: None,
        client: None,
        by: None,
        asked: None,
        pane: None,
    }
}

/// `verb` through the route, answered.
fn verb(at: &Agents, changes: &Stamper, name: &str, body: &str) -> Reply {
    intercept(&post(name, body), at, changes).expect("an agent route")
}

fn parsed(reply: &Reply) -> Value {
    serde_json::from_slice(&reply.body).expect("a JSON answer")
}

fn heard(events: &mut broadcast::Receiver<Stamped>) -> Vec<ModelEvent> {
    std::iter::from_fn(|| events.try_recv().ok().map(|Stamped(_, event)| event)).collect()
}

/// [`rows`] as the list's rows.
fn listed() -> Vec<Platform> {
    serde_json::from_value(rows()).expect("platforms")
}

/// Each row as the list answered it, `current` beside it.
fn current(rows: &Value, current: [bool; 3]) -> Value {
    let mut rows = rows.clone();
    for (row, current) in rows.as_array_mut().expect("rows").iter_mut().zip(current) {
        row["current"] = json!(current);
    }
    rows
}

/// With no `taji-register` program there is nothing to ask:
/// `platforms` is `null` and each verb is 501 `no_register`, framing nothing.
#[test]
fn no_register_is_platforms_null_and_501() {
    let dir = tempfile::tempdir().expect("a temp dir");
    let at = agents(dir.path(), None, EXE);
    let changes = Stamper::booted();
    let mut events = changes.subscribe();
    assert_eq!(at.registration().platforms, None);
    for name in ["detect", "connect", "disconnect"] {
        let answered = verb(&at, &changes, name, "");
        assert_eq!(answered.status, 501, "{name}");
        assert_eq!(parsed(&answered)["error"], "no_register", "{name}");
    }
    assert!(heard(&mut events).is_empty());
}

/// Each verb with a `taji-register` that lists the three rows answers the
/// registration, held to the contract.
#[cfg(unix)]
#[test]
fn each_verb_answers_the_registration_off_the_list_the_register_prints() {
    let dir = tempfile::tempdir().expect("a temp dir");
    let script = dir.path().join("taji-register");
    taji_plugin::script::write_script(
        &script,
        &format!("#!/bin/sh\ncase \"$1\" in list) echo '{}';; esac\n", rows()),
    );
    let at = agents(dir.path(), Some(script), EXE);
    let changes = Stamper::booted();
    for name in ["detect", "connect", "disconnect"] {
        let answered = verb(&at, &changes, name, "");
        assert_eq!(answered.status, 200, "{name}");
        crate::wire::answers::held("POST", &format!("/verb/agent/{name}"), "{}", &answered);
        assert_eq!(
            parsed(&answered)["platforms"].as_array().map(Vec::len),
            Some(3)
        );
    }
}

/// A binary Gatekeeper translocated, or one run off the mounted image, is
/// gone once Taji is in Applications: `connect` is 409 `move_first` before
/// anything runs. `disconnect` removes an entry, which needs no bridge.
#[test]
fn a_connect_off_a_translocated_or_read_only_copy_is_move_first() {
    assert!(must_move(Path::new(
        "/private/var/folders/xy/abc123/T/AppTranslocation/00000000-0000-4000-8000-000000000000/d/Taji.app/Contents/Resources/bin/taji"
    )));
    let image = Path::new("/Volumes/Taji/Taji.app/Contents/Resources/bin/taji");
    assert!(moves(image, |_| true));
    assert!(!moves(image, |_| false));
    assert!(!must_move(Path::new(
        "/Applications/Taji.app/Contents/Resources/bin/taji"
    )));
    assert!(!must_move(Path::new(
        "/private/var/folders/xy/abc123/T/taji/taji"
    )));
    assert!(!must_move(Path::new(EXE)));
    // A source build on a writable external drive, under `/Volumes`, stays put.
    assert!(!must_move(&std::env::current_exe().expect("this binary")));

    let dir = tempfile::tempdir().expect("a temp dir");
    let at = agents(
        dir.path(),
        None,
        "/private/var/folders/xy/abc123/T/AppTranslocation/00000000-0000-4000-8000-000000000000/d/Taji.app/Contents/Resources/bin/taji",
    );
    let changes = Stamper::booted();
    let answered = verb(&at, &changes, "connect", "");
    assert_eq!(answered.status, 409);
    assert_eq!(
        parsed(&answered),
        json!({"error": "move_first", "reason": "drag Taji to Applications, then open it from there"})
    );
    assert_eq!(verb(&at, &changes, "disconnect", "").status, 501);
}

/// `platforms` is a non-empty array of ids or nothing at all; anything else is
/// 400 before a child runs.
#[test]
fn a_body_whose_platforms_is_not_ids_is_400() {
    let dir = tempfile::tempdir().expect("a temp dir");
    let at = agents(dir.path(), None, EXE);
    let changes = Stamper::booted();
    for body in [
        r#"{"platforms": "claude-code"}"#,
        r#"{"platforms": []}"#,
        r#"{"platforms": [1]}"#,
        r#"{"platforms": ["Claude Code"]}"#,
        r#"["claude-code"]"#,
        "not json",
    ] {
        for name in ["connect", "disconnect"] {
            let answered = verb(&at, &changes, name, body);
            assert_eq!(answered.status, 400, "{name} {body}");
        }
    }
    let refused = parsed(&verb(
        &at,
        &changes,
        "connect",
        r#"{"platforms": ["Claude Code"]}"#,
    ));
    assert_eq!(refused["error"], "bad_ask");
    assert!(
        refused["reason"]
            .as_str()
            .is_some_and(|reason| reason.starts_with("platforms"))
    );
}

/// Each verb's body is its type: a valid one is no bad ask, one more member is
/// 400 `bad_ask` naming it.
#[test]
fn an_unknown_member_is_400() {
    let dir = tempfile::tempdir().expect("a temp dir");
    let at = agents(dir.path(), None, EXE);
    let changes = Stamper::booted();
    for (name, valid) in [
        ("detect", "{}"),
        ("connect", r#"{"platforms": ["claude-code"]}"#),
        ("disconnect", "{}"),
    ] {
        assert_ne!(verb(&at, &changes, name, valid).status, 400, "{name}");
        let mut sent: Value = serde_json::from_str(valid).expect("JSON");
        sent["extra"] = json!(1);
        let refused = verb(&at, &changes, name, &sent.to_string());
        assert_eq!(refused.status, 400, "{name}");
        let said = parsed(&refused);
        assert_eq!(said["error"], "bad_ask");
        assert!(
            said["reason"]
                .as_str()
                .is_some_and(|r| r.contains("`extra`")),
            "{name}: {said}"
        );
    }
}

/// Only the three verbs are this module's; a read, another node and another
/// verb pass through to the app.
#[test]
fn the_routes_are_the_three_verbs_alone() {
    let dir = tempfile::tempdir().expect("a temp dir");
    let at = agents(dir.path(), None, EXE);
    let changes = Stamper::booted();
    let other = |method: &str, path: &str| Request {
        method: method.to_string(),
        path: path.to_string(),
        ..post("detect", "")
    };
    assert!(intercept(&other("GET", "/read/agent"), &at, &changes).is_none());
    assert!(intercept(&other("GET", "/verb/agent/detect"), &at, &changes).is_none());
    assert!(intercept(&other("POST", "/verb/agent/register"), &at, &changes).is_none());
    assert!(intercept(&other("POST", "/verb/link/vault/lock"), &at, &changes).is_none());
}

/// The node built from the list's rows: `current` off the command alone.
#[test]
fn a_row_is_current_when_its_command_is_this_bridge() {
    let read = registration(None, Path::new(EXE), Some(&listed()));
    assert_eq!(
        serde_json::to_value(read.platforms).expect("platforms"),
        current(&rows(), [true, false, false])
    );
    assert_eq!(registration(None, Path::new(EXE), None).platforms, None);
}

/// `rest_after` rounds the release up, not now down: 0.9 s plus 0.2 s frees in second 2.
#[test]
fn rest_after_is_never_before_the_release() {
    assert_eq!(rest_after(900, 200), 2);
}

fn hand(session: &str, state: &str) -> crate::agent::Hand {
    serde_json::from_value(json!({ "session": session, "agent": "claude", "name": "Claude Code", "state": state, "why": null, "last": null, "flow": null })).expect("a hand")
}

fn carry() -> crate::wire::carry::Carry {
    let (wake, _) = crate::data::wake_lanes();
    let plugins = std::sync::Arc::new(crate::plugin::Registry::new(&wake, None));
    crate::wire::carry::Carry::new(plugins, Stamper::booted(), PathBuf::new())
}

#[test]
fn read_agent_lists_hands_with_no_flow_and_reads_no_flows() {
    let node = Reply::json(
        200,
        &json!({ "first_at": null, "bridge": EXE, "platforms": null }),
    );
    let read = super::read(
        node,
        vec![hand("s1", "working"), hand("s2", "done")],
        &carry(),
        || panic!("no flow holds a chat"),
    );
    assert_eq!(read.status, 200);
    assert_eq!(
        parsed(&read),
        json!({ "first_at": null, "bridge": EXE, "platforms": null,
            "hands": [hand("s1", "working"), hand("s2", "done")] })
    );
}

#[test]
fn read_agent_serves_a_held_chats_hand_as_its_flow_does_highest_first() {
    let carry = carry();
    let (_tx, rx) = broadcast::channel::<String>(4);
    carry.hand("discord", "s2", rx);
    let lifted = json!({ "session": "s2", "agent": "claude", "name": "Claude Code", "state": "needs_you", "why": "Sign in to Discord", "last": null, "flow": "discord" });
    let served = lifted.clone();
    let node = Reply::json(
        200,
        &json!({ "first_at": null, "bridge": EXE, "platforms": null }),
    );
    let read = super::read(
        node,
        vec![hand("s1", "working"), hand("s2", "working")],
        &carry,
        || json!({ "discord": { "hand": served } }),
    );
    assert_eq!(
        parsed(&read)["hands"],
        json!([lifted, hand("s1", "working")])
    );
}

#[cfg(unix)]
#[test]
fn repair_repoints_stale_rows_only_and_skips_when_translocated() {
    let dir = tempfile::tempdir().expect("a temp dir");
    let log = dir.path().join("calls.log");
    let flag = dir.path().join("repaired");
    let before = json!([
        {"id": "claude-code", "name": "Claude Code", "config": "~/.claude.json", "registered": true, "command": EXE},
        {"id": "cursor", "name": "Cursor", "config": "~/.cursor/mcp.json", "registered": true, "command": "/home/user/.taji/bin/taji-mcp"},
        {"id": "codex", "name": "Codex", "config": "~/.codex/config.toml", "registered": false, "command": null},
    ]);
    let after = json!([
        {"id": "claude-code", "name": "Claude Code", "config": "~/.claude.json", "registered": true, "command": EXE},
        {"id": "cursor", "name": "Cursor", "config": "~/.cursor/mcp.json", "registered": true, "command": EXE},
        {"id": "codex", "name": "Codex", "config": "~/.codex/config.toml", "registered": false, "command": null},
    ]);
    let script = dir.path().join("taji-register");
    taji_plugin::script::write_script(
        &script,
        &format!(
            "#!/bin/sh\necho \"$*\" >> '{}'\ncase \"$1\" in\n  list) if [ -f '{}' ]; then echo '{}'; else echo '{}'; fi ;;\n  mcp) : > '{}' ;;\nesac\n",
            log.display(),
            flag.display(),
            after,
            before,
            flag.display(),
        ),
    );

    let skill = dir.path().join("home/.taji/skills/taji");
    let at = agents(dir.path(), Some(script.clone()), EXE);
    let changes = Stamper::booted();
    assert_eq!(at.detect(&changes).status, 200);
    let mut events = changes.subscribe();
    at.repair(&changes);

    let calls: Vec<String> = std::fs::read_to_string(&log)
        .expect("log")
        .lines()
        .map(String::from)
        .collect();
    assert_eq!(
        calls,
        vec![
            "list".to_string(),
            format!("mcp {EXE} --agent cursor"),
            format!("skills {} --agent cursor", skill.display()),
            "list".to_string(),
        ]
    );
    let platforms = at.registration().platforms.expect("platforms");
    let cursor = platforms.iter().find(|p| p.id == "cursor").expect("cursor");
    assert!(cursor.current);
    assert_eq!(cursor.command.as_deref(), Some(EXE));
    assert!(!heard(&mut events).is_empty());

    // Translocated exe: repair does nothing.
    std::fs::remove_file(&flag).expect("rm flag");
    std::fs::write(&log, b"").expect("clear log");
    let moved = agents(
        dir.path(),
        Some(script),
        "/private/var/folders/xy/abc123/T/AppTranslocation/00000000-0000-4000-8000-000000000000/d/Taji.app/Contents/Resources/bin/taji",
    );
    assert_eq!(moved.detect(&changes).status, 200);
    moved.repair(&changes);
    assert_eq!(std::fs::read_to_string(&log).expect("log"), "list\n");
}

#[cfg(unix)]
#[test]
fn a_checkout_kernels_repair_writes_nothing() {
    let dir = tempfile::tempdir().expect("a temp dir");
    let marker = dir.path().join("wrote");
    let script = dir.path().join("taji-register");
    taji_plugin::script::write_script(
        &script,
        &format!(
            "#!/bin/sh\ncase \"$1\" in\n  list) echo '{}' ;;\n  *) : > '{}' ;;\nesac\n",
            rows(),
            marker.display(),
        ),
    );
    let mut at = agents(dir.path(), Some(script), EXE);
    at.rewrites = super::rewrites(false, |_| None);
    let changes = Stamper::booted();
    assert_eq!(at.detect(&changes).status, 200);
    at.repair(&changes);
    assert!(!marker.exists());
}

/// A packaged kernel started on throwaway folders repointed the person's
/// agents at its scratch binary on boot (I-275).
#[cfg(unix)]
#[test]
fn a_packaged_kernel_on_a_throwaway_state_dir_repairs_nothing() {
    let dir = tempfile::tempdir().expect("a temp dir");
    let marker = dir.path().join("wrote");
    let script = dir.path().join("taji-register");
    taji_plugin::script::write_script(
        &script,
        &format!(
            "#!/bin/sh\ncase \"$1\" in\n  list) echo '{}' ;;\n  *) : > '{}' ;;\nesac\n",
            json!([{"id": "cursor", "name": "Cursor", "config": "~/.cursor/mcp.json", "registered": true, "command": "/scratch/taji"}]),
            marker.display(),
        ),
    );
    let mut at = agents(dir.path(), Some(script), EXE);
    at.rewrites = super::rewrites(true, |name| {
        (name == "TAJI_STATE_DIR").then(|| "/tmp/scratch-state".into())
    });
    let changes = Stamper::booted();
    assert_eq!(at.detect(&changes).status, 200);
    at.repair(&changes);
    assert!(!marker.exists());
    assert!(super::rewrites(true, |_| None));
}

#[cfg(unix)]
#[test]
fn skill_resync_copies_only_to_rows_running_this_bridge() {
    let dir = tempfile::tempdir().expect("a temp dir");
    let log = dir.path().join("calls.log");
    let script = dir.path().join("taji-register");
    taji_plugin::script::write_script(
        &script,
        &format!(
            "#!/bin/sh\necho \"$*\" >> '{}'\ncase \"$1\" in list) echo '{}';; esac\n",
            log.display(),
            rows(),
        ),
    );

    super::resync(
        &|| Ok(Command::new(&script)),
        Path::new(EXE),
        &[],
        dir.path(),
    )
    .expect("resync");
    let calls: Vec<String> = std::fs::read_to_string(&log)
        .expect("log")
        .lines()
        .map(String::from)
        .collect();
    assert_eq!(
        calls,
        vec![
            "list".to_string(),
            format!(
                "skills {} --agent claude-code",
                dir.path().join("skills/taji").display()
            ),
        ]
    );
}

/// An asker's marks are distinct, a repeat moved up to the newest as it last
/// served (a written version's hosts as its latest read said them), a Desk
/// custom and a written version of one name two, its newest eight kept;
/// `take` hands them oldest first and leaves it none. Of all askers' the
/// newest [`ALL_MARKS`] are kept.
#[test]
fn an_askers_marks_are_its_newest_eight_distinct_and_taken_once() {
    let dir = tempfile::tempdir().expect("a temp dir");
    let agents = agents(dir.path(), None, EXE);
    let (a, b) = (
        taji_chart_objects::DeskId(uuid::Uuid::from_u128(1)),
        taji_chart_objects::DeskId(uuid::Uuid::from_u128(2)),
    );
    let desk = |desk, name: &str| Served::Desk(desk, name.into());
    let written = |reach: &str| Served::Written {
        name: "mine@1".into(),
        reach: Some(reach.into()),
    };
    let (me, other) = (Asker::Unnamed, Asker::Client("zed".into()));
    agents.mark(&other, desk(a, "mine@1"));
    agents.mark(&me, desk(a, "mine@1"));
    agents.mark(&me, written("Reaches a.example.com."));
    agents.mark(&me, desk(b, "mine@1"));
    agents.mark(&me, desk(a, "mine@2"));
    agents.mark(&me, desk(a, "mine@1"));
    agents.mark(&me, written("Reaches b.example.com."));
    assert_eq!(
        agents.take(&me),
        [
            desk(b, "mine@1"),
            desk(a, "mine@2"),
            desk(a, "mine@1"),
            written("Reaches b.example.com."),
        ]
    );
    assert_eq!(agents.take(&me), []);

    for n in 0..10 {
        agents.mark(&me, desk(a, &format!("mine@{n}")));
    }
    assert_eq!(
        agents.take(&me),
        (2..10)
            .map(|n| desk(a, &format!("mine@{n}")))
            .collect::<Vec<_>>()
    );
    assert_eq!(
        agents.peek(&other),
        [desk(a, "mine@1")],
        "another's same read, kept through all of these"
    );
    for n in 0..ALL_MARKS {
        agents.mark(&Asker::Client(n.to_string()), desk(a, "mine@1"));
    }
    assert_eq!(agents.peek(&other), [], "the oldest of all is dropped");
    assert_eq!(
        agents.peek(&Asker::Client("0".into())),
        [desk(a, "mine@1")],
        "the newest of all are kept"
    );
}
