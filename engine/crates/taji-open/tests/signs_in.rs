//! A plugin that signs in, through the kernel: one by a key linked, read
//! pinned and unlinked; one by OAuth, its sign-in sealed in the vault before
//! the kernel starts, refreshing through its relay against a loopback token
//! url. Its own binary, `harness = false`: re-executed as `child`, it is that
//! plugin's process, which counts in `$HOME/reads` each read that reaches it.

use std::io::{BufRead, Read, Write};
use std::net::TcpListener;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use taji_secrets::oauth::OAuthRecord;
use taji_secrets::{ProviderId, SecretBytes, VaultHandle};

const KERNEL: &str = env!("CARGO_BIN_EXE_taji");

mod kernel;

use kernel::Kernel;

const MANIFEST: &str = r#"
id = "keyed"
name = "Keyed"
version = "0.1.0"
taji = ">=0.4, <0.5"

[process]
run = ["child", "child"]

[[sources]]
id = "keyed"
reads = [{ class = "index", product = "keyed.levels", span = "history" }]

[[products]]
name = "levels"
description = "A toy ladder."
columns = [{ name = "ts_utc", type = "int" }]

[sign_in]
kind = "key"
hosts = ["127.0.0.1:9"]

[[link]]
form = "keyed"
kind = "fields"
group = "Data"
title = "Keyed"
lede = "Paste the key."
next = "Paste the key"
risk = "No money."
act = "Link"
brief = { why = "Why.", reads = "Reads.", never = "Never.", need = "Need." }
fields = [{ name = "key", label = "API key", kind = "secret" }]
"#;

fn main() {
    if std::env::args().nth(1).is_some_and(|a| a == "child") {
        child();
    }
    let tests: [(&str, fn()); 6] = [
        (
            "a_keyed_plugin_links_reads_pinned_and_unlinks",
            a_keyed_plugin_links_reads_pinned_and_unlinks,
        ),
        (
            "a_rotated_refresh_token_reaches_keep",
            a_rotated_refresh_token_reaches_keep,
        ),
        (
            "a_refresh_sealed_while_locked_is_kept_at_unlock",
            a_refresh_sealed_while_locked_is_kept_at_unlock,
        ),
        ("a_refused_refresh_unlinks", a_refused_refresh_unlinks),
        (
            "a_plugins_form_posts_its_sign_in_verb",
            a_plugins_form_posts_its_sign_in_verb,
        ),
        (
            "a_file_gone_since_its_listing_holds_nothing",
            a_file_gone_since_its_listing_holds_nothing,
        ),
    ];
    taji_plugin::harness::run(&tests);
}

/// `taji-plugin/1`'s plugin side: every call answered, a read with no rows;
/// as `child signer <vendor>`, a read only once its refresh through its relay
/// answered 200, else refused 401.
fn child() -> ! {
    let signer = std::env::args().nth(3);
    let reads = Path::new(&std::env::var("HOME").unwrap()).join("reads");
    let mut out = std::io::stdout();
    let id = std::env::var("TAJI_PLUGIN").unwrap();
    writeln!(
        out,
        "{}",
        json!({ "hello": "taji-plugin/1", "id": id, "version": "0.1.0" })
    )
    .unwrap();
    out.flush().unwrap();
    let mut login = Value::Null;
    for line in std::io::stdin().lock().lines() {
        let msg: Value = serde_json::from_str(&line.unwrap()).unwrap();
        let Some(id) = msg["id"].as_u64() else {
            login = msg["login"].clone();
            continue;
        };
        if let Some(vendor) = &signer
            && msg.get("read").is_some()
            && let Err(why) = refresh(vendor, &login)
        {
            let refusal = json!({ "status": 401, "error": "unauthorized", "reason": why });
            writeln!(out, "{}", json!({ "id": id, "refusal": refusal })).unwrap();
            out.flush().unwrap();
            continue;
        }
        let ok = if msg.get("read").is_some() {
            let mut f = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(&reads)
                .unwrap();
            writeln!(f, "read").unwrap();
            json!({ "rows": [] })
        } else {
            json!({})
        };
        writeln!(out, "{}", json!({ "id": id, "ok": ok })).unwrap();
        out.flush().unwrap();
    }
    std::process::exit(0)
}

/// `login`'s markers posted to `vendor`'s token url through the relay.
fn refresh(vendor: &str, login: &Value) -> Result<(), String> {
    let secrets = &login["secrets"];
    if secrets.is_null() {
        return Err("not linked".into());
    }
    let form = format!(
        "grant_type=refresh_token&refresh_token={}&client_id={}&client_secret={}",
        secrets["refresh_token"].as_str().unwrap(),
        secrets["client_id"].as_str().unwrap(),
        secrets["client_secret"].as_str().unwrap(),
    );
    let relay = std::env::var("HTTP_PROXY").unwrap();
    let relay = relay.trim_start_matches("http://");
    let mut s = std::net::TcpStream::connect(relay).unwrap();
    write!(
        s,
        "POST /http/{vendor}/token HTTP/1.1\r\nHost: {relay}\r\n\
         Content-Type: application/x-www-form-urlencoded\r\n\
         Content-Length: {}\r\nConnection: close\r\n\r\n{form}",
        form.len()
    )
    .unwrap();
    let mut answer = String::new();
    s.read_to_string(&mut answer).unwrap();
    match answer.split(' ').nth(1) {
        Some("200") => Ok(()),
        status => Err(format!(
            "the token url answered {}",
            status.unwrap_or("nothing")
        )),
    }
}

/// `data.keyed` in `GET /read/link` goes `null`, `{method: "key", expired:
/// false}`, `null`; a read pinned to `keyed` is refused `not_linked`, reaches
/// the process (the vault locked too), and is refused again; `link/prefer`
/// lists `keyed` for the class its product reads while it holds a key, and
/// refuses it `unlinked` before; the unlink drops it from the list.
fn a_keyed_plugin_links_reads_pinned_and_unlinks() {
    let root = tempfile::tempdir().unwrap();
    install(root.path(), "keyed", MANIFEST);
    let plugins = root.path().join("plugins");
    let kernel = Kernel::boot(
        KERNEL.as_ref(),
        root,
        |command| {
            command
                .env("TAJI_PLUGINS", &plugins)
                .env("TAJI_UNSANDBOXED", "1");
        },
        |kernel| {
            kernel
                .ask("GET", "/read/link", "")
                .is_some_and(|(s, _)| s == 200)
        },
    );
    let ask = |method: &str, path: &str, body: &str| {
        let (status, body) = kernel.ask(method, path, body).unwrap();
        (
            status,
            serde_json::from_slice::<Value>(&body).unwrap_or(Value::Null),
        )
    };
    let linked = || {
        let (status, link) = ask("GET", "/read/link", "");
        assert_eq!(status, 200, "{link}");
        link["data"].get("keyed").cloned()
    };
    let reads = || {
        let heard = kernel.root.path().join("state/plugins/keyed/data/reads");
        std::fs::read_to_string(heard)
            .unwrap_or_default()
            .lines()
            .count()
    };
    // A month of `year`: each read a span the store does not yet hold.
    let pinned = |year: u16| {
        let (status, said) = ask(
            "GET",
            &format!(
                "/get/keyed.levels?symbols=index:$TOY&from={year}-01-01&to={year}-02-01&provider=keyed"
            ),
            "",
        );
        (status, said["error"].clone())
    };
    let preferred = || {
        let choice = r#"{"kind":"data","class":"index","value":["keyed"]}"#;
        let (status, said) = ask("POST", "/verb/link/prefer", choice);
        (status, said["error"].clone())
    };

    let unlinked = (409, json!("unlinked"));
    let refused = (422, json!("not_linked"));
    assert_eq!(linked(), Some(Value::Null));
    assert_eq!(pinned(2024), refused);
    assert_eq!(preferred(), unlinked);

    let password = r#"{"password":"a throwaway"}"#;
    let (status, minted) = ask("POST", "/verb/link/vault/mint", password);
    assert_eq!(status, 200, "{minted}");
    let key = json!({ "provider": "keyed", "key": "made-up-key-5e9d" }).to_string();
    let (status, said) = ask("POST", "/verb/link/data/link", &key);
    assert_eq!(status, 200, "{said}");
    assert_eq!(
        linked(),
        Some(json!({ "enabled": true, "tier": null, "expired": false }))
    );
    assert_eq!(reads(), 0);
    let (status, _) = pinned(2024);
    assert_eq!((status, reads()), (200, 1));
    // Capable off its facts: `keyed.levels` reads `index`, with no bars row.
    assert_eq!(preferred(), (200, Value::Null));
    // Locked, the admitted login keeps reading.
    let (status, said) = ask("POST", "/verb/link/vault/lock", "");
    assert_eq!(status, 200, "{said}");
    assert_eq!((pinned(2023).0, reads()), (200, 2));
    let (status, said) = ask("POST", "/verb/link/vault/unlock", password);
    assert_eq!(status, 200, "{said}");

    let (status, said) = ask("POST", "/verb/link/data/unlink", r#"{"provider":"keyed"}"#);
    assert_eq!(status, 200, "{said}");
    assert_eq!(linked(), Some(Value::Null));
    assert_eq!(pinned(2022), refused);
    let (status, link) = ask("GET", "/read/link", "");
    assert_eq!(status, 200, "{link}");
    assert_eq!(link["prefer"]["data"]["index"], json!([]));
    assert_eq!(preferred(), unlinked);
    assert_eq!(reads(), 2);
    ask("POST", "/verb/ui/quit", "{}");
}

/// A loopback token url: each refresh token `made-up-refresh-<n>` presented
/// is answered `made-up-refresh-<n+1>` and an access token, until `spent`,
/// then 400 `invalid_grant`. Each presented refresh token is kept.
#[derive(Clone, Default)]
struct Vendor {
    at: String,
    spent: Arc<Mutex<bool>>,
    presented: Arc<Mutex<Vec<String>>>,
}

impl Vendor {
    fn start() -> Vendor {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let vendor = Vendor {
            at: listener.local_addr().unwrap().to_string(),
            ..Vendor::default()
        };
        let serving = vendor.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                serving.answer(stream.unwrap());
            }
        });
        vendor
    }

    fn answer(&self, mut s: std::net::TcpStream) {
        let mut got = Vec::new();
        let mut buf = [0u8; 4096];
        let body = loop {
            let n = s.read(&mut buf).unwrap();
            got.extend_from_slice(&buf[..n]);
            let text = String::from_utf8_lossy(&got).into_owned();
            let Some((head, body)) = text.split_once("\r\n\r\n") else {
                assert!(n > 0, "a request with no head");
                continue;
            };
            let length: usize = (head.lines())
                .find_map(|l| {
                    let (k, v) = l.split_once(':')?;
                    k.eq_ignore_ascii_case("content-length")
                        .then(|| v.trim().parse().ok())?
                })
                .unwrap_or(0);
            if body.len() >= length || n == 0 {
                break body.to_string();
            }
        };
        let refresh = (body.split('&'))
            .find_map(|pair| pair.strip_prefix("refresh_token="))
            .unwrap_or_default()
            .to_string();
        self.presented.lock().unwrap().push(refresh.clone());
        let (status, answer) = match refresh.strip_prefix("made-up-refresh-") {
            Some(n) if !*self.spent.lock().unwrap() => {
                let n: u32 = n.parse().unwrap();
                let answer = json!({ "access_token": format!("made-up-access-{n}"),
                    "refresh_token": format!("made-up-refresh-{}", n + 1), "expires_in": 1800 });
                ("200 OK", answer)
            }
            _ => ("400 Bad Request", json!({ "error": "invalid_grant" })),
        };
        let answer = answer.to_string();
        let _ = write!(
            s,
            "HTTP/1.1 {status}\r\nContent-Type: application/json\r\n\
             Content-Length: {}\r\nConnection: close\r\n\r\n{answer}",
            answer.len()
        );
    }

    fn presented(&self) -> Vec<String> {
        self.presented.lock().unwrap().clone()
    }
}

const PASSWORD: &str = "a throwaway";
const CLIENT: &str = "made-up-client-3c8e";
const SECRET: &str = "made-up-secret-d41f";

/// The `signer` plugin's sign-in as the vault file under `root` holds it,
/// opened with the test's own throwaway password, read only.
fn sealed(root: &Path) -> Option<OAuthRecord> {
    let handle = VaultHandle::open(root.join("state")).unwrap();
    let vault = handle
        .unlock(&SecretBytes::from_slice(PASSWORD.as_bytes()))
        .unwrap();
    let id = ProviderId::new("signer").unwrap();
    taji_secrets::oauth::read(&root.join("state"), &id, Some(&vault))
}

/// `ui/quit`, waited for; its root back.
fn quit(mut kernel: Kernel) -> tempfile::TempDir {
    kernel.ask("POST", "/verb/ui/quit", "{}");
    let deadline = Instant::now() + Duration::from_secs(60);
    while kernel.child.try_wait().unwrap().is_none() {
        assert!(Instant::now() < deadline, "the kernel never quit");
        std::thread::sleep(Duration::from_millis(100));
    }
    std::mem::replace(&mut kernel.root, tempfile::tempdir().unwrap())
}

fn boot(root: tempfile::TempDir) -> Kernel {
    let plugins = root.path().join("plugins");
    Kernel::boot(
        KERNEL.as_ref(),
        root,
        |command| {
            command
                .env("TAJI_PLUGINS", &plugins)
                .env("TAJI_UNSANDBOXED", "1");
        },
        |kernel| {
            kernel
                .ask("GET", "/read/link", "")
                .is_some_and(|(s, _)| s == 200)
        },
    )
}

/// Plugin `id` of `manifest` under `root/plugins`, this binary its process.
fn install(root: &Path, id: &str, manifest: &str) {
    let plugin = root.join("plugins").join(id);
    std::fs::create_dir_all(&plugin).unwrap();
    std::fs::copy(std::env::current_exe().unwrap(), plugin.join("child")).unwrap();
    std::fs::write(plugin.join("taji-plugin.toml"), manifest).unwrap();
}

/// The `signer` plugin's manifest, its token url at `at`.
fn signer(at: &str) -> String {
    format!(
        r#"
id = "signer"
name = "Signer"
version = "0.1.0"
taji = ">=0.4, <0.5"

[process]
run = ["child", "child", "signer", "{at}"]

[[sources]]
id = "signer"
reads = [{{ class = "index", product = "signer.levels", span = "history" }}]

[[products]]
name = "levels"
description = "A toy ladder."
columns = [{{ name = "ts_utc", type = "int" }}]

[sign_in]
kind = "oauth"
hosts = ["{at}"]
authorize = "https://{at}/authorize"
token = "http://{at}/token"
callback = "http://localhost:8765/cb"
client_auth = "form"
seal = [{{ url = "http://{at}/token", fields = ["/access_token", "/refresh_token"] }}]

[[link]]
form = "signer"
kind = "oauth"
group = "Data"
title = "Signer"
lede = "Sign in with your own app."
next = "Sign in"
risk = "No money."
act = "Sign in"
brief = {{ why = "Why.", reads = "Reads.", never = "Never.", need = "Need." }}
fields = [
    {{ name = "client_id", label = "Client id", kind = "text" }},
    {{ name = "client_secret", label = "Client secret", kind = "secret" }},
]
"#
    )
}

/// The `signer` plugin, its token url `vendor`'s, its sign-in
/// `made-up-refresh-1` sealed in a vault minted by a first kernel, and a
/// second kernel on the same dirs with that vault unlocked.
fn signed_in(vendor: &Vendor) -> Kernel {
    let root = tempfile::tempdir().unwrap();
    install(root.path(), "signer", &signer(&vendor.at));
    let kernel = boot(root);
    let password = json!({ "password": PASSWORD }).to_string();
    let (status, _) = kernel
        .ask("POST", "/verb/link/vault/mint", &password)
        .unwrap();
    assert_eq!(status, 200);
    let root = quit(kernel);
    let handle = VaultHandle::open(root.path().join("state")).unwrap();
    let vault = handle
        .unlock(&SecretBytes::from_slice(PASSWORD.as_bytes()))
        .unwrap();
    let record = OAuthRecord {
        env: String::new(),
        client_id: CLIENT.into(),
        client_secret: SECRET.into(),
        refresh_token: "made-up-refresh-1".into(),
        access_token: String::new(),
        expires_at_unix: 0,
        account: String::new(),
        redirect_uri: "http://localhost:8765/cb".into(),
        issued_at_unix: 0,
    };
    let id = ProviderId::new("signer").unwrap();
    assert!(taji_secrets::oauth::store(Some(&vault), &id, &record));
    drop(vault);
    let kernel = boot(root);
    let (status, said) = kernel
        .ask("POST", "/verb/link/vault/unlock", &password)
        .unwrap();
    assert_eq!(status, 200, "{}", String::from_utf8_lossy(&said));
    kernel
}

/// `GET /read/link`'s `data.signer`.
fn signer_data(kernel: &Kernel) -> Value {
    let (_, link) = kernel.ask("GET", "/read/link", "").unwrap();
    serde_json::from_slice::<Value>(&link).unwrap()["data"]["signer"].clone()
}

/// A month of `year` read pinned to `signer`: status and error word.
fn pinned(kernel: &Kernel, year: u16) -> (u16, Value) {
    let (status, said) = kernel
        .ask(
            "GET",
            &format!(
                "/get/signer.levels?symbols=index:$TOY&from={year}-01-01&to={year}-02-01&provider=signer"
            ),
            "",
        )
        .unwrap();
    let said = serde_json::from_slice::<Value>(&said).unwrap_or(Value::Null);
    (status, said["error"].clone())
}

fn lock(kernel: &Kernel) {
    assert_eq!(
        kernel.ask("POST", "/verb/link/vault/lock", "").unwrap().0,
        200
    );
}

/// `at`'s bytes, or `None` where it is gone since its listing: the kernel
/// still runs, and an atomic write's temp file is renamed away.
fn still_there(at: &Path) -> Option<Vec<u8>> {
    match std::fs::read(at) {
        Ok(bytes) => Some(bytes),
        Err(gone) if gone.kind() == std::io::ErrorKind::NotFound => None,
        Err(other) => panic!("{}: {other}", at.display()),
    }
}

fn a_file_gone_since_its_listing_holds_nothing() {
    let dir = tempfile::tempdir().unwrap();
    assert_eq!(still_there(&dir.path().join("x.tmp")), None);
    std::fs::write(dir.path().join("x"), "a").unwrap();
    assert_eq!(still_there(&dir.path().join("x")), Some(b"a".to_vec()));
}

fn unlock(kernel: &Kernel) {
    let password = json!({ "password": PASSWORD }).to_string();
    let (status, said) = kernel
        .ask("POST", "/verb/link/vault/unlock", &password)
        .unwrap();
    assert_eq!(status, 200, "{}", String::from_utf8_lossy(&said));
}

/// No log line, line the process kept, or answer it was relayed holds a
/// sign-in value: the client's, or any refresh or access token the vendor
/// minted.
fn holds_no_value(root: &Path, vendor: &Vendor) {
    let mut values = vec![CLIENT.to_string(), SECRET.to_string()];
    for n in 1..=vendor.presented().len() + 1 {
        values.push(format!("made-up-refresh-{n}"));
        values.push(format!("made-up-access-{n}"));
    }
    let mut files = vec![root.to_path_buf()];
    let mut read = 0;
    while let Some(at) = files.pop() {
        if at.is_dir() {
            files.extend(std::fs::read_dir(&at).unwrap().map(|e| e.unwrap().path()));
            continue;
        }
        if at.ends_with("secrets/vault.taji") || at.ends_with("child") {
            continue;
        }
        let Some(bytes) = still_there(&at) else {
            continue;
        };
        let text = String::from_utf8_lossy(&bytes).into_owned();
        read += 1;
        for value in &values {
            assert!(
                !text.contains(value.as_str()),
                "{} holds {value}",
                at.display()
            );
        }
    }
    assert!(read > 3, "the logs were read");
}

/// The process refreshes with the sealed sign-in's markers; the token url
/// rotates its refresh token, and the vault holds the new one.
fn a_rotated_refresh_token_reaches_keep() {
    let vendor = Vendor::start();
    let kernel = signed_in(&vendor);
    assert_eq!(
        signer_data(&kernel),
        json!({ "enabled": true, "tier": null, "expired": false })
    );
    assert_eq!(pinned(&kernel, 2024).0, 200);
    assert_eq!(vendor.presented(), ["made-up-refresh-1"]);
    let held = sealed(kernel.root.path()).unwrap();
    assert_eq!(held.refresh_token, "made-up-refresh-2");
    assert_eq!(
        (held.client_id.as_str(), held.client_secret.as_str()),
        (CLIENT, SECRET)
    );
    holds_no_value(quit(kernel).path(), &vendor);
}

/// A refresh rotated while the vault is locked is written at the unlock.
fn a_refresh_sealed_while_locked_is_kept_at_unlock() {
    let vendor = Vendor::start();
    let kernel = signed_in(&vendor);
    assert_eq!(pinned(&kernel, 2024).0, 200);
    lock(&kernel);
    assert_eq!(pinned(&kernel, 2023).0, 200, "locked, the login reads");
    assert_eq!(
        vendor.presented(),
        ["made-up-refresh-1", "made-up-refresh-2"]
    );
    let held = || sealed(kernel.root.path()).unwrap().refresh_token;
    assert_eq!(held(), "made-up-refresh-2", "nothing written while locked");
    unlock(&kernel);
    assert_eq!(held(), "made-up-refresh-3");
    holds_no_value(quit(kernel).path(), &vendor);
}

/// The token url refuses the refresh: `data.signer` reads expired and reads
/// are refused, an unlock's re-admit of the same sign-in included, with no
/// second refresh; an unlink deletes the sealed sign-in.
fn a_refused_refresh_unlinks() {
    let vendor = Vendor::start();
    let kernel = signed_in(&vendor);
    *vendor.spent.lock().unwrap() = true;
    assert_ne!(pinned(&kernel, 2024).0, 200);
    let expired = json!({ "enabled": true, "tier": null, "expired": true });
    assert_eq!(signer_data(&kernel), expired);
    let refused = (422, json!("not_linked"));
    assert_eq!(pinned(&kernel, 2023), refused);
    lock(&kernel);
    unlock(&kernel);
    assert_eq!(signer_data(&kernel), expired);
    assert_eq!(pinned(&kernel, 2022), refused);
    assert_eq!(
        vendor.presented(),
        ["made-up-refresh-1"],
        "no second refresh"
    );
    let (status, said) = kernel
        .ask("POST", "/verb/link/data/unlink", r#"{"provider":"signer"}"#)
        .unwrap();
    assert_eq!(status, 200, "{}", String::from_utf8_lossy(&said));
    assert_eq!(signer_data(&kernel), Value::Null);
    assert_eq!(pinned(&kernel, 2021), refused);
    let root = quit(kernel);
    assert!(sealed(root.path()).is_none(), "the sign-in left the vault");
    holds_no_value(root.path(), &vendor);
}

/// Each plugin's `[[link]]` form posts the verb its `[sign_in]` links by: a
/// key's `link/data/link`, an OAuth sign-in's `link/plugin/oauth`, which is
/// refused before any page opens while the vault is not open.
fn a_plugins_form_posts_its_sign_in_verb() {
    let root = tempfile::tempdir().unwrap();
    install(root.path(), "keyed", MANIFEST);
    install(root.path(), "signer", &signer("127.0.0.1:9"));
    let kernel = boot(root);
    let (status, forms) = kernel.ask("GET", "/read/link/forms", "").unwrap();
    assert_eq!(status, 200);
    let forms: Value = serde_json::from_slice(&forms).unwrap();
    let form = |plugin: &str| {
        let form = (forms["forms"].as_array().unwrap().iter())
            .find(|f| f["plugin"] == plugin)
            .unwrap_or_else(|| panic!("no form for {plugin}"));
        (form["post"].clone(), form["record"].clone())
    };
    assert_eq!(
        form("keyed"),
        (
            json!({ "route": "link/data/link", "body": { "provider": "keyed" } }),
            Value::Null
        )
    );
    assert_eq!(
        form("signer"),
        (
            json!({ "route": "link/plugin/oauth", "body": { "plugin": "signer" } }),
            json!("signer")
        )
    );
    let posted = |body: Value| {
        let (status, said) =
            (kernel.ask("POST", "/verb/link/plugin/oauth", &body.to_string())).unwrap();
        let said = serde_json::from_slice::<Value>(&said).unwrap_or(Value::Null);
        (status, said["error"].clone())
    };
    let app = json!({ "plugin": "signer", "client_id": CLIENT, "client_secret": SECRET });
    assert_eq!(posted(app), (409, json!("vault")));
    let keyed = json!({ "plugin": "keyed", "client_id": CLIENT, "client_secret": SECRET });
    assert_eq!(posted(keyed), (400, json!("bad_ask")));
    assert_eq!(
        posted(json!({ "plugin": "signer", "client_id": CLIENT })),
        (400, json!("bad_ask"))
    );
    holds_no_value(quit(kernel).path(), &Vendor::default());
}
