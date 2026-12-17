//! The window's settings and state, the rate limits, reports, the agent
//! registration verbs and the plugin offers, each read back off its own `GET`.
//! The plugin install, enable, disable and uninstall verbs are driven by
//! `plugin_install_gate.sh` (see `coverage::EXCLUDED`).

use std::io::{Read, Write};
use std::net::TcpStream;
use std::process::Command;
use std::time::{Duration, Instant};

use serde_json::json;

use super::*;

pub const COVERS: &[(&str, fn())] = &[
    ("/read/ui/settings", settings),
    ("ui/settings/set", settings),
    ("/read/ui", ui_state),
    ("ui/display_tz", ui_state),
    ("ui/stage", ui_state),
    ("/read/ui/cursor", ui_state),
    ("ui/cursor", ui_state),
    ("/read/ui/point", ui_state),
    ("ui/point", ui_state),
    ("/read/ui/takeaway", ui_state),
    ("ui/takeaway", ui_state),
    ("/read/desk/{desk}/takeaway", ui_state),
    ("/read/ui/sources", ui_state),
    ("ui/sources", ui_state),
    ("ui/gone", ui_state),
    ("/read/ui/sounds", ui_state),
    ("ui/sounds/add", ui_state),
    ("ui/sounds/remove", ui_state),
    ("ui/snapshot", ui_state),
    ("ui/quit", ui_state),
    ("ui/open", pages),
    ("ui/sheet", pages),
    ("/read/ui/clients", pages),
    ("/read/ui/capture", pages),
    ("ui/captured", pages),
    ("report/write", reports),
    ("/read/reports", reports),
    ("report/send", reports),
    ("/read/agent", agent),
    ("agent/detect", agent),
    ("agent/connect", agent),
    ("agent/disconnect", agent),
    ("/read/link/rate_limits", limits_and_offers),
    ("/read/plugins/index", limits_and_offers),
];

/// [`boot`] with `set` applied to the kernel's command.
fn boot_with(set: impl FnOnce(&mut Command)) -> Kernel {
    super::boot_with(tempfile::tempdir().unwrap(), set)
}

/// [`boot_with`] holding a page bundle, its `index.html` alone, so `ui/open` buys a page token.
pub(super) fn bundled(set: impl FnOnce(&mut Command)) -> Kernel {
    let root = tempfile::tempdir().unwrap();
    let ui = root.path().join("ui");
    std::fs::create_dir_all(&ui).unwrap();
    std::fs::write(ui.join("index.html"), "<!doctype html>").unwrap();
    super::boot_with(root, |command| {
        command.env("TAJI_UI_DIR", &ui);
        set(command);
    })
}

impl Kernel {
    fn rest_ok(&self, method: &str, path: &str, body: &str) -> Value {
        let (code, said) = self.json(method, path, body);
        assert_eq!(code, 200, "{method} {path}: {said}");
        said
    }

    fn rest_refused(&self, method: &str, path: &str, body: &str, status: u16, error: &str) {
        let (code, said) = self.json(method, path, body);
        assert_eq!(
            (code, &said["error"]),
            (status, &json!(error)),
            "{path}: {said}"
        );
    }

    /// Runs `f` with `token` in place of the one held.
    pub(super) fn rest_holding<T>(&mut self, token: &str, f: impl FnOnce(&Kernel) -> T) -> T {
        let full = std::mem::replace(&mut self.token, token.to_string());
        let out = f(self);
        self.token = full;
        out
    }

    pub(super) fn rest_agent_token(&self) -> String {
        std::fs::read_to_string(self.root.path().join("state/agent-token"))
            .unwrap()
            .trim()
            .to_string()
    }

    /// `POST /app/token`: the token a nonce buys, sent with no `x-taji-token`.
    pub(super) fn rest_buy(&self, nonce: &str) -> String {
        let mut stream = TcpStream::connect(("127.0.0.1", self.port)).unwrap();
        write!(
            stream,
            "POST /app/token HTTP/1.0\r\nhost: 127.0.0.1\r\nx-taji-nonce: {nonce}\r\ncontent-length: 0\r\n\r\n"
        )
        .unwrap();
        let mut answer = String::new();
        stream.read_to_string(&mut answer).unwrap();
        assert!(answer.starts_with("HTTP/1.1 200"), "{answer}");
        let (_, body) = answer.split_once("\r\n\r\n").unwrap();
        serde_json::from_str::<Value>(body).unwrap()["token"]
            .as_str()
            .unwrap()
            .to_string()
    }
}

/// The nonce a `ui/open` or `ui/sheet` URL carries.
pub(super) fn nonce(opened: &Value) -> String {
    let url = opened["url"].as_str().unwrap();
    url.split_once("?n=")
        .unwrap()
        .1
        .split('&')
        .next()
        .unwrap()
        .to_string()
}

/// A fresh state dir holds the one key the harness writes, beside the Desk
/// keys the kernel keeps from its first persist pass; a set is read back,
/// replaced, and removed by `null`; a bad key, a missing value and a value past
/// 256 KiB are refused and change nothing.
#[test]
fn settings() {
    let kernel = boot();
    // The window's keys: the kernel's own (`Settings::keep`) left out.
    let read = || {
        let mut map = kernel.rest_ok("GET", "/read/ui/settings", "");
        map.as_object_mut()
            .unwrap()
            .retain(|key, _| !key.starts_with("desks.") && key != "ui.display_tz");
        map
    };
    let deadline = Instant::now() + kernel::HANG;
    while kernel.rest_ok("GET", "/read/ui/settings", "")["desks.active"].is_null() {
        assert!(Instant::now() < deadline, "no persist pass");
        std::thread::sleep(Duration::from_millis(50));
    }
    let defaults: Value = serde_json::from_str(&kernel::data_settings(&[])).unwrap();
    assert_eq!(read(), defaults);

    let set = |body: Value| kernel.json("POST", "/verb/ui/settings/set", &body.to_string());
    let (code, said) = set(json!({ "key": "ui.theme", "value": { "dark": true } }));
    assert_eq!(code, 200, "{said}");
    assert_eq!(said["key"], "ui.theme", "{said}");
    assert!(said["seq"].is_u64(), "{said}");
    let mut themed = defaults.clone();
    themed["ui.theme"] = json!({ "dark": true });
    assert_eq!(read(), themed);
    assert_eq!(set(json!({ "key": "ui.theme", "value": "light" })).0, 200);
    assert_eq!(read()["ui.theme"], "light");

    assert_eq!(set(json!({ "key": "ui.theme", "value": null })).0, 200);
    assert_eq!(read(), defaults);

    for bad in [
        json!({ "key": "Bad Key", "value": 1 }),
        json!({ "key": "ui.theme" }),
    ] {
        let (code, said) = set(bad);
        assert_eq!((code, &said["error"]), (400, &json!("bad_ask")), "{said}");
    }
    let (code, said) = set(json!({ "key": "ui.big", "value": "x".repeat(300 * 1024) }));
    assert_eq!((code, &said["error"]), (413, &json!("too_large")), "{said}");
    assert_eq!(read(), defaults);
}

/// The display zone, the stage, the cursor and the agent's point, the user's
/// own sounds, a snapshot written to a directory, and a quit that ends the
/// process: each set read back off its `GET`, each refusal changing nothing.
#[test]
fn ui_state() {
    let mut kernel = boot();
    let first = kernel.rest_ok("GET", "/read/ui", "");
    // The host's probe: null off Windows; a Windows without process isolation names what it needs.
    let floor = first["floor"].clone();
    if cfg!(windows) && !floor.is_null() {
        assert!(
            floor["needs"]
                .as_str()
                .is_some_and(|n| n.contains("process isolation")),
            "{floor}"
        );
    } else {
        assert!(floor.is_null(), "{floor}");
    }
    assert_eq!(
        first,
        json!({ "display_tz": "America/New_York", "stage": "paper", "floor": floor })
    );
    let post = |path: &str, body: Value| {
        kernel.json("POST", &format!("/verb/ui/{path}"), &body.to_string())
    };

    let (code, said) = post("display_tz", json!({ "display_tz": "Europe/London" }));
    assert_eq!(
        (code, &said),
        (200, &json!({ "display_tz": "Europe/London" }))
    );
    assert_eq!(
        post("display_tz", json!({ "display_tz": "Nowhere/Land" })).0,
        400
    );
    let (code, said) = post("stage", json!({ "stage": "live" }));
    assert_eq!((code, &said), (200, &json!({ "stage": "live" })));
    assert_eq!(post("stage", json!({ "stage": "demo" })).0, 400);
    assert_eq!(
        kernel.rest_ok("GET", "/read/ui", ""),
        json!({ "display_tz": "Europe/London", "stage": "live", "floor": floor })
    );

    let desk = kernel.rest_ok("GET", "/read/desks", "")[0]["id"]
        .as_str()
        .unwrap()
        .to_string();
    let empty = kernel.rest_ok("GET", "/read/ui/cursor", "");
    assert!(
        empty["desk"].is_null() && empty["at_utc"].is_null(),
        "{empty}"
    );
    let at = json!({ "desk": desk, "pane": 1, "time": 1_794_580_200, "price": 100.5, "selection": ["a"] });
    assert_eq!(post("cursor", at).0, 200);
    let heard = kernel.rest_ok("GET", "/read/ui/cursor", "");
    assert_eq!(
        (
            &heard["desk"],
            &heard["pane"],
            &heard["time"],
            &heard["price"],
            &heard["selection"]
        ),
        (
            &json!(desk),
            &json!(1),
            &json!(1_794_580_200),
            &json!(100.5),
            &json!(["a"])
        )
    );
    assert!(heard["at_utc"].is_u64(), "{heard}");
    assert_eq!(post("cursor", json!({ "desk": desk, "pane": "x" })).0, 400);
    let nowhere = json!({ "desk": "00000000-0000-0000-0000-000000000000", "pane": 1 });
    assert_eq!(post("cursor", nowhere).0, 404);

    let marked = json!({ "desk": desk, "time": 1_794_580_200, "price": 101.5, "label": "here" });
    assert_eq!(post("point", marked).0, 200);
    let point = kernel.rest_ok("GET", "/read/ui/point", "");
    assert_eq!(
        (
            &point["desk"],
            &point["time"],
            &point["price"],
            &point["label"]
        ),
        (
            &json!(desk),
            &json!(1_794_580_200),
            &json!(101.5),
            &json!("here")
        )
    );
    assert_eq!(post("point", json!({ "desk": desk, "time": 1 })).0, 400);
    assert_eq!(post("point", json!({})).0, 200);
    assert!(kernel.rest_ok("GET", "/read/ui/point", "")["desk"].is_null());

    let level = json!({ "pane": 1, "price": 101.5 });
    let fact = json!({ "tone": "up", "label": "Level", "value": "101.50 held", "to": [level] });
    let taken = json!({ "desk": desk, "headline": "**Held**", "facts": [fact], "spotlight": [1] });
    assert_eq!(post("takeaway", taken).0, 200);
    let takeaway = kernel.rest_ok("GET", "/read/ui/takeaway", "");
    assert_eq!(
        (
            &takeaway["desk"],
            &takeaway["headline"],
            &takeaway["facts"][0]["to"][0]
        ),
        (&json!(desk), &json!("**Held**"), &level)
    );
    assert!(takeaway["at_utc"].is_u64(), "{takeaway}");
    let own = kernel.rest_ok("GET", &format!("/read/desk/{desk}/takeaway"), "");
    assert_eq!(own, takeaway, "the newest is its desk's own");
    let nowhere = json!({ "desk": desk, "headline": "h", "spotlight": [9] });
    assert_eq!(post("takeaway", nowhere).0, 404);
    assert_eq!(post("takeaway", json!({})).0, 200);
    assert!(kernel.rest_ok("GET", "/read/ui/takeaway", "")["desk"].is_null());
    let cleared = kernel.rest_ok("GET", &format!("/read/desk/{desk}/takeaway"), "");
    assert!(cleared["desk"].is_null(), "{cleared}");

    let read = json!({ "desk": desk, "items": [{ "name": "TradingView", "image": 0, "parts": ["Chart layout"] }] });
    assert_eq!(post("sources", read).0, 200);
    let sources = kernel.rest_ok("GET", "/read/ui/sources", "");
    assert_eq!(
        (&sources["desk"], &sources["items"][0]["name"]),
        (&json!(desk), &json!("TradingView"))
    );
    assert!(sources["at_utc"].is_u64(), "{sources}");
    let unread = json!({ "desk": desk, "items": [] });
    assert_eq!(post("sources", unread).0, 400);
    assert_eq!(post("sources", json!({})).0, 200);
    assert!(kernel.rest_ok("GET", "/read/ui/sources", "")["desk"].is_null());

    assert_eq!(kernel.rest_ok("GET", "/read/ui/sounds", ""), json!([]));
    let wav = json!({ "name": "Ding Dong", "file": "a.wav", "base64": "AAAA" });
    let (code, said) = post("sounds/add", wav);
    assert_eq!(
        (code, &said),
        (
            200,
            &json!({ "name": "Ding Dong", "file": "ding-dong.wav" })
        )
    );
    assert_eq!(
        kernel.rest_ok("GET", "/read/ui/sounds", ""),
        json!([{ "name": "Ding Dong", "file": "ding-dong.wav" }])
    );
    let text = json!({ "name": "x", "file": "a.txt", "base64": "AAAA" });
    assert_eq!(post("sounds/add", text).0, 400);
    assert_eq!(post("sounds/remove", json!({ "name": "Nothing" })).0, 404);
    assert_eq!(post("sounds/remove", json!({ "name": "Ding Dong" })).0, 200);
    assert_eq!(kernel.rest_ok("GET", "/read/ui/sounds", ""), json!([]));

    // No window is connected, so there is no preview lease to revert.
    let (code, said) = post("gone", json!({ "client": "c1" }));
    assert_eq!((code, &said), (200, &json!({ "reverted": 0 })));
    assert_eq!(post("gone", json!({})).0, 400);

    let dir = kernel.root.path().join("snapshot");
    let (code, said) = post("snapshot", json!({ "dir": dir }));
    assert_eq!(code, 200, "{said}");
    let files = said["files"].as_array().unwrap();
    assert!(files.contains(&json!("desk.json")), "{said}");
    assert!(dir.join("desk.json").is_file());
    assert_eq!(post("snapshot", json!({ "dir": "relative" })).0, 400);

    assert_eq!(post("quit", json!({})).1, json!({ "quit": true }));
    let deadline = Instant::now() + kernel::HANG;
    let status = loop {
        if let Some(status) = kernel.child.try_wait().unwrap() {
            break status;
        }
        assert!(
            Instant::now() < deadline,
            "the kernel did not exit after quit"
        );
        std::thread::sleep(Duration::from_millis(100));
    };
    assert!(status.success(), "{status}");
}

/// `ui/open` and `ui/sheet` mint a nonce each, which buys the page's or the
/// sheet's token; only the page counts as a client. The page token reaches
/// `plugins/index` and `ui/captured`, which the agent's token does not; with
/// no page's socket open a capture is refused at once.
#[test]
fn pages() {
    let mut kernel = bundled(|_| {});
    assert_eq!(
        kernel.rest_ok("GET", "/read/ui/clients", ""),
        json!({ "clients": 0 })
    );

    let opened = kernel.rest_ok("POST", "/verb/ui/open", "{}");
    let url = opened["url"].as_str().unwrap();
    let prefix = format!("http://127.0.0.1:{}/app/?n=", kernel.port);
    assert!(url.starts_with(&prefix), "{url}");
    let gl = kernel.rest_ok("POST", "/verb/ui/open", r#"{"gl":true}"#);
    assert!(gl["url"].as_str().unwrap().ends_with("&gl=1"), "{gl}");
    let sheet = kernel.rest_ok("POST", "/verb/ui/sheet", "");
    assert!(
        sheet["url"].as_str().unwrap().contains("/app/sheet/?n="),
        "{sheet}"
    );

    // The second open replaced the first nonce; the sheet's slot is its own.
    let page = kernel.rest_buy(&nonce(&gl));
    assert_eq!(
        kernel.rest_ok("GET", "/read/ui/clients", ""),
        json!({ "clients": 1 })
    );
    let sheet_token = kernel.rest_buy(&nonce(&sheet));
    assert_eq!(
        kernel.rest_ok("GET", "/read/ui/clients", ""),
        json!({ "clients": 1 })
    );
    assert_ne!(page, sheet_token);

    let agent = kernel.rest_agent_token();
    kernel.rest_holding(&page, |k| {
        k.rest_refused("GET", "/read/plugins/index", "", 503, "no_registry");
    });
    kernel.rest_holding(&agent, |k| {
        k.rest_refused("GET", "/read/plugins/index", "", 403, "scope");
    });

    kernel.rest_refused("GET", "/read/ui/capture", "", 409, "no_window");
    let unheld = json!({ "id": "0190d6c4-0000-7000-8000-000000000000", "png": "" }).to_string();
    kernel.rest_holding(&page, |k| {
        k.rest_refused("POST", "/verb/ui/captured", &unheld, 404, "no_capture");
    });
    kernel.rest_holding(&agent, |k| {
        k.rest_refused("POST", "/verb/ui/captured", &unheld, 403, "scope");
    });
}

/// A report is written with the user's words, listed and read back; a send
/// without a `report_url` setting is 409 and sends nothing.
#[test]
fn reports() {
    let kernel = boot_with(|command| {
        command.env_remove("TAJI_NO_REPORT");
    });
    assert_eq!(kernel.rest_ok("GET", "/read/reports", ""), json!([]));

    for bad in [
        json!({ "kind": "rant", "words": "x" }),
        json!({ "kind": "issue", "words": "  " }),
        json!({ "kind": "issue", "words": "x", "diagnosis": 7 }),
    ] {
        let body = bad.to_string();
        kernel.rest_refused("POST", "/verb/report/write", &body, 400, "bad_ask");
    }
    let written =
        json!({ "kind": "suggestion", "words": "a wider ticket", "diagnosis": "the agent's" });
    let wrote = kernel.rest_ok("POST", "/verb/report/write", &written.to_string());
    let id = wrote["id"].as_str().unwrap().to_string();
    assert_eq!(wrote["files"][0], "report.json", "{wrote}");
    let dir = std::path::Path::new(wrote["path"].as_str().unwrap());
    assert!(dir.join("report.json").is_file());

    let listed = kernel.rest_ok("GET", "/read/reports", "");
    assert_eq!(listed.as_array().unwrap().len(), 1, "{listed}");
    assert_eq!(
        (&listed[0]["id"], &listed[0]["kind"]),
        (&json!(id), &json!("suggestion"))
    );
    let one = kernel.rest_ok("GET", &format!("/read/reports/{id}"), "");
    assert_eq!(
        (&one["words"], &one["diagnosis"]),
        (&json!("a wider ticket"), &json!("the agent's"))
    );
    kernel.rest_refused("GET", "/read/reports/nothing-here", "", 404, "report");
    kernel.rest_refused("GET", "/read/reports/.hidden", "", 404, "report");

    kernel.rest_refused("POST", "/verb/report/send", "{}", 400, "bad_ask");
    let unknown = r#"{"id":"nothing-here"}"#;
    kernel.rest_refused("POST", "/verb/report/send", unknown, 404, "report");
    let send = json!({ "id": id }).to_string();
    kernel.rest_refused("POST", "/verb/report/send", &send, 409, "report_url");
    let listed = kernel.rest_ok("GET", "/read/reports", "");
    assert!(
        listed[0]["sent_at"].is_null() && listed[0]["receipt"].is_null(),
        "{listed}"
    );
}

/// The agent node: `first_at` is null until the agent's token is first heard;
/// `bridge` is this kernel's path; the agent's own `detect` parks for approval
/// (nothing headless can approve it, so only the park is asserted); under a
/// fresh HOME with no apps dir, `detect` and `disconnect` answer 200 with
/// `platforms: []` and `connect` refuses a bad ask and an unknown platform id.
#[test]
fn agent() {
    let root = tempfile::tempdir().unwrap();
    let no_apps = root.path().join("no-apps");
    let mut kernel = super::boot_with(root, |command| {
        command
            .env("BUN_RUNTIME_TRANSPILER_CACHE_PATH", "0")
            .env("TAJI_APPS_DIR", &no_apps);
    });
    let expected_bridge = {
        let exe = example();
        #[cfg(unix)]
        let exe = exe.canonicalize().unwrap();
        exe.to_string_lossy().into_owned()
    };
    let node = kernel.rest_ok("GET", "/read/agent", "");
    assert!(node["first_at"].is_null(), "{node}");
    assert_eq!(node["bridge"], json!(expected_bridge), "{node}");

    let agent = kernel.rest_agent_token();
    let (code, parked) = kernel.rest_holding(&agent, |k| k.json("POST", "/verb/agent/detect", ""));
    assert_eq!(code, 202, "{parked}");
    assert!(parked["approval"].is_string(), "{parked}");
    assert!(kernel.rest_ok("GET", "/read/agent", "")["first_at"].is_string());

    let detected = kernel.rest_ok("POST", "/verb/agent/detect", "");
    assert_eq!(detected["platforms"], json!([]), "{detected}");
    let disconnected = kernel.rest_ok("POST", "/verb/agent/disconnect", "");
    assert_eq!(disconnected["platforms"], json!([]), "{disconnected}");
    let connect = "/verb/agent/connect";
    kernel.rest_refused("POST", connect, r#"{"platforms":"claude"}"#, 400, "bad_ask");
    kernel.rest_refused("POST", connect, r#"{"platforms":[]}"#, 400, "bad_ask");
    // 409 `move_first` where the binary runs on a read-only disk, else 502 `register` for unknown id `claude`.
    let (code, said) = kernel.json("POST", connect, r#"{"platforms":["claude"]}"#);
    assert!(
        matches!(
            (code, said["error"].as_str()),
            (409, Some("move_first")) | (502, Some("register"))
        ),
        "{code} {said}"
    );
    assert_eq!(
        kernel.rest_ok("GET", "/read/agent", "")["platforms"],
        json!([])
    );
}

/// The rate limits hold the fake's login with no scope (a keyless source), and
/// the plugin offers are 503 with no registry setting and 502 when the
/// registry it names holds no signed index.
#[test]
fn limits_and_offers() {
    // The base point: any valid ed25519 key lets the registry be looked at.
    let key = "58".to_string() + &"66".repeat(31);
    let kernel = boot_with(|command| {
        command.env("TAJI_REGISTRY_KEY", &key);
    });
    let limits = kernel.rest_ok("GET", "/read/link/rate_limits", "");
    let fake = (limits["logins"].as_array().unwrap().iter())
        .find(|login| login["provider"] == "fake")
        .unwrap_or_else(|| panic!("{limits}"));
    assert_eq!(fake["limits"], json!([]), "{limits}");

    kernel.rest_refused("GET", "/read/plugins/index", "", 503, "no_registry");
    let registry = kernel.root.path().join("registry");
    std::fs::create_dir(&registry).unwrap();
    let url = format!("file://{}", registry.display());
    let set = json!({ "key": "taji.plugins.registry", "value": url });
    kernel.rest_ok("POST", "/verb/ui/settings/set", &set.to_string());
    kernel.rest_refused("GET", "/read/plugins/index", "", 502, "signature");
}
