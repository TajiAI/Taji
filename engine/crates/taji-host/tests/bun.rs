//! `[process.bun]` plugins on Taji's Bun through `boot.ts`, confined by this
//! OS's sandbox behind their own proxy (T22): what the script reaches, what it
//! imports, and what its environment holds; and a written one's own
//! environment, resolved and laid by `npm` from the registry.

// Windows' container runs no Bun (`sandbox::NO_BUN`), so most of this file's tests and what they share are off there.
#![cfg_attr(windows, allow(dead_code, unused_imports))]

use std::collections::BTreeMap;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[allow(dead_code, unused_imports)]
mod common;

use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use taji_host::registry::{Fail, Runs};
use taji_host::supervise::Log;
use taji_host::{Asks, Ceiling, CpuWindow, Kind, Process, Spec, Told, npm, proxy};
use taji_plugin::{At, Manifest, Refusal};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

#[path = "common/logs.rs"]
mod logs;

/// One read, `probe`, whose `words.do` says what the script does.
const SCRIPT: &str = r#"
import { plugin, socket } from "@taji/process";

const p = plugin();
p.read("probe", async ({ words }) => {
  if (words.do === "throw") throw new Error("thrown");
  if (words.do === "throw_string") throw "no quotes";
  try {
    switch (words.do) {
      case "env":
        return [{ names: Object.keys(process.env).sort() }];
      case "fetch": {
        const reply = await fetch(words.url, { tls: { ca: words.ca } });
        return [{ status: reply.status, text: await reply.text() }];
      }
      case "socket": {
        const echo = await new Promise((echoed, failed) => {
          const ws = socket(words.url);
          ws.onopen = () => ws.send(words.text);
          ws.onmessage = (m) => {
            echoed(String(m.data));
            ws.close();
          };
          ws.onerror = () => failed(new Error(`no socket to ${words.url}`));
        });
        return [{ echo }];
      }
      case "import":
        return [{ imported: (await import(words.name)).default }];
      case "call":
        return [{ called: (await import(words.name)).default(words.arg) }];
      case "allocate": {
        const held = Array.from({ length: 80 }, () => new Uint8Array(4 << 20).fill(1));
        return await new Promise(() => setInterval(() => held, 1 << 30));
      }
      case "spin":
        for (;;) {}
      default:
        return [{ said: "hello" }];
    }
  } catch (e) {
    return [{ error: String(e) }];
  }
});
p.run();
"#;

/// A `[process.bun]` plugin `bt` in `<root>/plugin`, reaching `hosts`.
fn plugin(root: &Path, hosts: &[String]) -> PathBuf {
    let code = root.join("plugin");
    std::fs::create_dir_all(&code).unwrap();
    let hosts: Vec<String> = hosts.iter().map(|h| format!("\"{h}\"")).collect();
    std::fs::write(
        code.join("taji-plugin.toml"),
        format!(
            "id = \"bt\"\nname = \"Bt\"\nversion = \"0.1.0\"\ntaji = \">=0.4, <0.5\"\n\n[process]\nrun = [\"main.ts\"]\n\n[process.bun]\n\n[grants.net]\nhosts = [{}]\n",
            hosts.join(", ")
        ),
    )
    .unwrap();
    std::fs::write(code.join("main.ts"), SCRIPT).unwrap();
    code
}

/// `code`'s `Spec` as `load` builds it.
fn spec(code: &Path, state: &Path) -> Spec {
    let text = std::fs::read_to_string(code.join("taji-plugin.toml")).unwrap();
    let manifest = Manifest::try_parse(&text).unwrap();
    let program = taji_host::program(code, "main.ts").unwrap();
    let home = state.join("plugins").join("bt");
    let python = Err("no Python here".into());
    taji_host::spec(code, &program, &manifest, &python, Kind::Dev, state, home).unwrap()
}

/// `code`'s process as `load` builds its `Spec`, reading `read` beside it.
fn started(code: &Path, state: &Path, read: Vec<PathBuf>) -> Process {
    let mut spec = spec(code, state);
    spec.read.extend(read);
    let gate = gate(spec.network());
    Process::new(spec, &gate)
}

/// The sandbox gate for a process with a network grant or without (`network`), which must admit it.
fn gate(network: bool) -> taji_host::Gate {
    let gate = taji_host::sandbox::probe(network);
    assert!(gate.is_ok(), "{gate:?}");
    gate
}

/// The read of `probe` for `words`.
fn ask(words: Value) -> Value {
    json!({
        "source": "bt", "product": "probe", "class": "index", "asked": null,
        "from": null, "to": null, "limit": null, "words": words,
    })
}

/// The script's one row for `words`.
async fn probe(p: &Process, words: Value) -> Value {
    let ok = (p.call("read", ask(words)).await)
        .unwrap_or_else(|r| panic!("{r:?}\n{}", named_log(&r.reason)));
    ok["rows"][0].clone()
}

/// The log a refusal's `see <log>` names, read.
fn named_log(reason: &str) -> String {
    reason
        .rsplit_once("; see ")
        .map_or_else(String::new, |(_, at)| {
            std::fs::read_to_string(at).unwrap_or_else(|e| format!("{at}: {e}"))
        })
}

/// `path` resolved as the host resolves it: on Windows without the verbatim prefix.
fn real(path: &Path) -> PathBuf {
    let real = std::fs::canonicalize(path).unwrap();
    match real.to_str().and_then(|p| p.strip_prefix(r"\\?\")) {
        Some(plain) if cfg!(windows) => plain.into(),
        _ => real,
    }
}

fn block_on<T>(test: impl Future<Output = T>) -> T {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(test)
}

fn no_asks() -> Asks {
    Asks {
        get: Arc::new(|_, _| Box::pin(async { (503, String::new(), Vec::new()) })),
        stream: Arc::new(|_, _, _, _| Err(Refusal::new(503, "starting", "nothing streams here"))),
        scan: Arc::new(|_| {
            Box::pin(async {
                Err(taji_plugin::Refusal::new(
                    503,
                    "starting",
                    "nothing scans here",
                ))
            })
        }),
        held: Arc::new(|_| {
            Box::pin(async {
                Err(taji_plugin::Refusal::new(
                    503,
                    "starting",
                    "nothing is held here",
                ))
            })
        }),
        buy: Arc::new(|_| Box::pin(async { (503, String::new(), Vec::new()) })),
        document: Arc::new(|_, _| Box::pin(async { (503, String::new(), Vec::new()) })),
        desks: Arc::new(Vec::new),
        records: false,
        orders: Arc::new(|_, _, _| {
            Box::pin(async {
                Err(taji_plugin::Refusal::new(
                    503,
                    "starting",
                    "nothing places here",
                ))
            })
        }),
        order_feeds: Arc::new(|_, _, _| {
            Err(taji_plugin::Refusal::new(
                503,
                "starting",
                "nothing feeds here",
            ))
        }),
    }
}

/// A loopback TLS host answering every request `hello over tls`, its CA's
/// PEM, and how many connections it accepted.
async fn tls_host() -> (SocketAddr, String, Arc<AtomicUsize>) {
    let cert = rcgen::generate_simple_self_signed(vec!["127.0.0.1".to_owned()]).unwrap();
    let key = rustls::pki_types::PrivateKeyDer::Pkcs8(rustls::pki_types::PrivatePkcs8KeyDer::from(
        cert.signing_key.serialize_der(),
    ));
    let config = rustls::ServerConfig::builder_with_provider(Arc::new(
        rustls::crypto::aws_lc_rs::default_provider(),
    ))
    .with_safe_default_protocol_versions()
    .unwrap()
    .with_no_client_auth()
    .with_single_cert(vec![cert.cert.der().clone()], key)
    .unwrap();
    let acceptor = tokio_rustls::TlsAcceptor::from(Arc::new(config));
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let (at, accepted) = (
        listener.local_addr().unwrap(),
        Arc::new(AtomicUsize::new(0)),
    );
    let counted = accepted.clone();
    tokio::spawn(async move {
        while let Ok((tcp, _)) = listener.accept().await {
            counted.fetch_add(1, Ordering::SeqCst);
            let acceptor = acceptor.clone();
            tokio::spawn(async move {
                let Ok(mut tls) = acceptor.accept(tcp).await else {
                    return;
                };
                let (mut head, mut buf) = (Vec::new(), [0_u8; 1024]);
                while !head.windows(4).any(|w| w == b"\r\n\r\n") {
                    match tls.read(&mut buf).await {
                        Ok(0) | Err(_) => return,
                        Ok(n) => head.extend_from_slice(&buf[..n]),
                    }
                }
                let body = "hello over tls";
                let reply = format!(
                    "HTTP/1.1 200 OK\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = tls.write_all(reply.as_bytes()).await;
                let _ = tls.shutdown().await;
            });
        }
    });
    (at, pem(cert.cert.der()), accepted)
}

fn pem(der: &[u8]) -> String {
    use base64::Engine as _;
    let text = base64::engine::general_purpose::STANDARD.encode(der);
    let lines: Vec<&str> = (text.as_bytes().chunks(64))
        .map(|line| std::str::from_utf8(line).unwrap())
        .collect();
    format!(
        "-----BEGIN CERTIFICATE-----\n{}\n-----END CERTIFICATE-----\n",
        lines.join("\n")
    )
}

/// A loopback websocket host echoing each message.
async fn echo_host() -> SocketAddr {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let at = listener.local_addr().unwrap();
    tokio::spawn(async move {
        while let Ok((tcp, _)) = listener.accept().await {
            tokio::spawn(async move {
                let Ok(mut ws) = tokio_tungstenite::accept_async(tcp).await else {
                    return;
                };
                while let Some(Ok(message)) = ws.next().await {
                    if message.is_text() && ws.send(message).await.is_err() {
                        return;
                    }
                }
            });
        }
    });
    at
}

/// A package `name` in `<dir>/node_modules/`, its default export `name`.
fn package(dir: &Path, name: &str) {
    let at = dir.join("node_modules").join(name);
    std::fs::create_dir_all(&at).unwrap();
    std::fs::write(
        at.join("package.json"),
        format!("{{\"name\": \"{name}\", \"type\": \"module\", \"main\": \"index.js\"}}"),
    )
    .unwrap();
    std::fs::write(at.join("index.js"), format!("export default \"{name}\";\n")).unwrap();
}

/// `dir/node_modules` naming `env/node_modules`, as a start makes it: a junction on Windows.
fn link(dir: &Path, env: &Path) {
    npm::link(dir, env).unwrap();
}

#[cfg(not(windows))]
#[test]
fn a_typescript_plugin_says_hello_and_answers_a_read() {
    let (plugins, state) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    plugin(plugins.path(), &[]);
    let found = taji_host::load(
        &plugins.path().join("plugin"),
        state.path(),
        &Err("no Python here".into()),
        &no_asks(),
        Kind::Dev,
        taji_host::proxy::system,
        gate,
    );
    let hosted = found.map_err(|(_, why)| why).unwrap();
    block_on(async {
        let p = hosted.process();
        assert_eq!(probe(p, json!({})).await, json!({ "said": "hello" }));
        assert!(p.up());
        p.stop().await;
    });
}

/// A package's `bin/` in `root`: Taji's Bun beside `taji-process.js` bundled as `stage.sh` bundles it.
/// Windows' container starts no `[process.bun]` plugin, and says why.
#[cfg(windows)]
#[test]
fn windows_container_starts_no_typescript_plugin() {
    let (root, state) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let code = plugin(root.path(), &[]);
    let started = block_on(started(&code, state.path(), Vec::new()).start());
    let why = taji_host::sandbox::NO_BUN;
    assert_eq!(started, Err(format!("not started: {why}")));
}

/// Windows' container resolves and lays no npm package, and runs nothing to say so.
#[cfg(windows)]
#[test]
fn windows_container_resolves_and_lays_no_npm_package() {
    let scratch = tempfile::tempdir().unwrap();
    let runs = Runs::new(
        Arc::new(Log::new(scratch.path().join("log"))),
        scratch.path().join("run"),
    );
    let refused = Err(Fail::Gate(taji_host::sandbox::NO_BUN.into()));
    let resolved = block_on(npm::resolve(
        &slugify(),
        scratch.path(),
        offline,
        backend(),
        &runs,
    ));
    assert_eq!(resolved, refused);
    let lock = scratch.path().join("bun.lock");
    std::fs::write(&lock, taji_host::lint::TYPESCRIPT_CHECKERS).unwrap();
    let state = scratch.path().join("state");
    let laid = block_on(npm::environment(
        &lock,
        &state,
        offline,
        || Ok(backend()),
        &runs,
    ));
    assert_eq!(laid.map(drop), refused.map(drop));
    assert_eq!(OFFLINE.load(Ordering::SeqCst), 0, "nothing ran");
    assert!(!state.join("bun").exists());
}

fn staged_bin(root: &Path) -> taji_host::Bun {
    let bin = root.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    let mut bun = taji_host::Bun::taji().unwrap();
    let exe = bin.join(bun.exe.file_name().unwrap());
    std::fs::copy(&bun.exe, &exe).unwrap();
    let program = bin.join("taji-process.js");
    let checkout = Path::new(env!("TAJI_CHECKOUT"));
    let built = std::process::Command::new(&bun.exe)
        .current_dir(checkout)
        .arg(checkout.join("engine/crates/taji/scripts/bundle.ts"))
        .arg("packages/taji-ts/boot.ts")
        .arg(&program)
        .arg("TAJI_VERSION=0")
        .output()
        .unwrap();
    assert!(built.status.success(), "{built:?}");
    std::fs::remove_file(bin.join("taji-process.js.meta.json")).unwrap();
    (bun.exe, bun.program) = (real(&exe), real(&program));
    bun
}

/// The packaged layout, which a checkout's `boot.ts` never meets: Bun lists its program's directory, which seatbelt
/// refuses to a grant of the program alone.
#[cfg(not(windows))]
#[test]
fn a_typescript_plugin_on_a_packages_bin_says_hello_and_answers_a_read() {
    let (root, state) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let code = plugin(root.path(), &[]);
    let bun = staged_bin(root.path());
    let mut spec = spec(&code, state.path());
    spec.argv = bun.argv(&taji_host::program(&code, "main.ts").unwrap());
    spec.bun = Some(bun);
    let gate = gate(spec.network());
    let p = Process::new(spec, &gate);
    block_on(async {
        assert_eq!(probe(&p, json!({})).await, json!({ "said": "hello" }));
        p.stop().await;
    });
}

#[cfg(not(windows))]
#[test]
fn a_throw_reaches_the_caller_with_its_place() {
    let (plugins, state) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let p = started(&plugin(plugins.path(), &[]), state.path(), Vec::new());
    block_on(async {
        let r = p
            .call("read", ask(json!({ "do": "throw" })))
            .await
            .unwrap_err();
        // Bun's frame points at the constructor, `Error`, past `new `.
        let at = At {
            file: "main.ts".into(),
            line: 6,
            column: 39,
        };
        assert_eq!(
            (r.status, r.error.as_str(), r.at),
            (500, "typescript", Some(at)),
            "{}",
            r.reason
        );
        p.stop().await;
    });
}

/// A thrown string has no stack to place: the refusal carries no `at`,
/// and the throw is still told to its health (Fault1).
#[cfg(not(windows))]
#[test]
fn a_thrown_string_is_told_as_a_throw_with_no_place() {
    let (plugins, state) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let p = started(&plugin(plugins.path(), &[]), state.path(), Vec::new());
    let heard = Arc::new(Mutex::new(Vec::new()));
    let kept = heard.clone();
    p.on_health(move |told| kept.lock().unwrap().push(told));
    block_on(async {
        let r = p
            .call("read", ask(json!({ "do": "throw_string" })))
            .await
            .unwrap_err();
        assert_eq!(
            (r.status, r.error.as_str(), r.reason.as_str(), &r.at),
            (500, "typescript", "no quotes", &None)
        );
        let threw = (heard.lock().unwrap().iter())
            .any(|told| matches!(told, Told::Threw(t, Some(_)) if t.reason == "no quotes"));
        assert!(threw, "{:?}", heard.lock().unwrap());
        p.stop().await;
    });
}

#[test]
fn a_plugins_argv_is_taji_bun_programs_with_the_script_appended() {
    let (root, state) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let code = plugin(root.path(), &[]);
    let spec = spec(&code, state.path());
    let script = taji_host::program(&code, "main.ts").unwrap();
    let cmd = taji_bun::program("taji-process", "packages/taji-ts/boot.ts").unwrap();
    let args: Vec<&std::ffi::OsStr> = cmd.get_args().collect();
    let (program, flags) = args.split_last().unwrap();
    let flags: Vec<String> = flags.iter().map(|f| f.to_string_lossy().into()).collect();
    let same = |a: &str, b: &std::ffi::OsStr| {
        std::fs::canonicalize(a).unwrap() == std::fs::canonicalize(b).unwrap()
    };
    let (last, rest) = spec.argv.split_last().unwrap();
    assert_eq!(Path::new(last), script, "{:?}", spec.argv);
    let (exe, between) = rest.split_first().unwrap();
    let (started, between) = between.split_last().unwrap();
    assert!(same(exe, cmd.get_program()), "{:?}", spec.argv);
    assert!(same(started, program), "{:?}", spec.argv);
    assert_eq!(between, flags.as_slice(), "{:?}", spec.argv);
}

#[cfg(not(windows))]
#[test]
fn fetch_reaches_a_declared_host_and_the_proxy_refuses_another() {
    let (root, state) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    block_on(async {
        let ((declared, ca, _), (other, _, reached)) = (tls_host().await, tls_host().await);
        let code = plugin(root.path(), &[declared.to_string()]);
        let p = started(&code, state.path(), Vec::new());
        let fetched =
            |at: SocketAddr| json!({ "do": "fetch", "url": format!("https://{at}/"), "ca": ca });
        assert_eq!(
            probe(&p, fetched(declared)).await,
            json!({ "status": 200, "text": "hello over tls" })
        );
        let refused = probe(&p, fetched(other)).await;
        let error = refused["error"].as_str().unwrap_or_default();
        assert!(error.contains("403"), "{refused}");
        assert_eq!(reached.load(Ordering::SeqCst), 0, "nothing reached {other}");
        let log = std::fs::read_to_string(state.path().join("plugins/bt/log")).unwrap();
        assert!(log.contains(&format!("refused CONNECT {other}")), "{log}");
        p.stop().await;
    });
}

#[cfg(not(windows))]
#[test]
fn a_socket_to_a_declared_host_echoes() {
    let (root, state) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    block_on(async {
        let at = echo_host().await;
        let code = plugin(root.path(), &[at.to_string()]);
        let p = started(&code, state.path(), Vec::new());
        let words = json!({ "do": "socket", "url": format!("ws://{at}/"), "text": "ping" });
        assert_eq!(probe(&p, words).await, json!({ "echo": "ping" }));
        p.stop().await;
    });
}

/// P8: the link beside the script resolves only where the read grant holds
/// what it names.
#[cfg(not(windows))]
#[test]
fn a_node_modules_link_imports_its_package_only_inside_the_read_grant() {
    let (root, state) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let env = tempfile::tempdir().unwrap();
    package(env.path(), "greet");
    let code = plugin(root.path(), &[]);
    link(&code, env.path());
    let import = json!({ "do": "import", "name": "greet" });
    block_on(async {
        let granted = started(&code, state.path(), vec![env.path().to_path_buf()]);
        assert_eq!(
            probe(&granted, import.clone()).await,
            json!({ "imported": "greet" })
        );
        granted.stop().await;
        let outside = started(&code, state.path(), Vec::new());
        let refused = probe(&outside, import).await;
        let error = refused["error"].as_str().unwrap_or_default();
        assert!(error.contains("Cannot find package"), "{refused}");
        outside.stop().await;
    });
}

#[cfg(not(windows))]
#[test]
fn a_node_modules_above_the_plugin_is_not_importable() {
    let (root, state) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    package(root.path(), "planted");
    let code = plugin(root.path(), &[]);
    block_on(async {
        let p = started(&code, state.path(), Vec::new());
        let refused = probe(&p, json!({ "do": "import", "name": "planted" })).await;
        let error = refused["error"].as_str().unwrap_or_default();
        assert!(error.contains("Cannot find package"), "{refused}");
        p.stop().await;
    });
}

#[cfg(not(windows))]
#[test]
fn the_childs_environment_holds_no_path() {
    let (root, state) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let code = plugin(root.path(), &[]);
    block_on(async {
        let p = started(&code, state.path(), Vec::new());
        let env = probe(&p, json!({ "do": "env" })).await;
        let names: Vec<&str> = (env["names"].as_array().unwrap().iter())
            .filter_map(Value::as_str)
            .collect();
        assert!(names.contains(&"HOME"), "{env}");
        assert!(
            !names.iter().any(|n| n.eq_ignore_ascii_case("PATH")),
            "{env}"
        );
        p.stop().await;
    });
}

/// Small figures: the suite allocates no 2 GiB, and a spin trips it in seconds.
const SMALL: Ceiling = Ceiling {
    footprint: 256 << 20,
    cpu: Some(CpuWindow {
        s: 2,
        window: Duration::from_secs(30),
    }),
};

/// What `words` makes a process under [`SMALL`] answer, beside a quiet one
/// under the same ceiling, which still answers after; and its log.
fn ceiled(words: Value) -> (Refusal, String) {
    let (a, b) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let ceiled = |root: &Path| {
        let state = root.join("state");
        let mut spec = spec(&plugin(root, &[]), &state);
        spec.ceiling = Some(SMALL);
        Process::new(spec, &gate(false))
    };
    let (noisy, quiet) = (ceiled(a.path()), ceiled(b.path()));
    let refused = block_on(async {
        let hello = json!({ "said": "hello" });
        assert_eq!(probe(&quiet, json!({})).await, hello);
        let refused = noisy.call("read", ask(words)).await.unwrap_err();
        assert!(quiet.up(), "the quiet one runs on");
        assert_eq!(probe(&quiet, json!({})).await, hello);
        quiet.stop().await;
        refused
    });
    let log = std::fs::read_to_string(a.path().join("state/plugins/bt/log")).unwrap();
    (refused, log)
}

#[cfg(not(windows))]
#[test]
fn a_process_allocating_without_end_is_killed_at_its_ceiling() {
    let (r, log) = ceiled(json!({ "do": "allocate" }));
    let said = "exited (ceiling: memory past 256 MiB)";
    assert_eq!(
        (r.status, r.error.as_str(), common::unmeasured(&r.reason)),
        (502, "plugin_exited", format!("bt {said}"))
    );
    assert!(common::unmeasured(&log).contains(said), "{log}");
}

#[cfg(not(windows))]
#[test]
fn a_spinning_process_is_killed_at_its_ceiling() {
    let (r, log) = ceiled(json!({ "do": "spin" }));
    let said = "exited (ceiling: 2 s of CPU in 30 s)";
    assert_eq!(
        (r.status, r.error.as_str(), r.reason),
        (502, "plugin_exited", format!("bt {said}"))
    );
    assert!(log.contains(said), "{log}");
}

#[cfg(not(windows))]
#[test]
fn a_process_breaching_before_its_hello_is_not_started_for_its_ceiling() {
    let root = tempfile::tempdir().unwrap();
    let code = plugin(root.path(), &[]);
    std::fs::write(
        code.join("main.ts"),
        r#"
import { plugin } from "@taji/process";

const held = Array.from({ length: 80 }, () => new Uint8Array(4 << 20).fill(1));
// Held past 256 MiB, never to say hello: the interval only keeps it running.
await new Promise(() => setInterval(() => held, 1 << 30));
plugin().run();
"#,
    )
    .unwrap();
    let mut spec = spec(&code, &root.path().join("state"));
    spec.ceiling = Some(SMALL);
    let p = Process::new(spec, &gate(false));
    let r = block_on(p.call("read", ask(json!({})))).unwrap_err();
    let said = "not started: ceiling: memory past 256 MiB";
    assert_eq!(
        (
            r.status,
            r.error.as_str(),
            common::unmeasured(&r.reason).as_str()
        ),
        (403, "plugin_disabled", said)
    );
    let log = std::fs::read_to_string(root.path().join("state/plugins/bt/log")).unwrap();
    assert!(common::unmeasured(&log).contains(said), "{log}");
}

/// What the written plugins here declare: ESM with its own types, and two
/// dependencies of its own, one of them `escape-string-regexp` (P8).
fn slugify() -> BTreeMap<String, String> {
    BTreeMap::from([("@sindresorhus/slugify".into(), "3.0.0".into())])
}

/// A registry run's backend: it runs behind a proxy.
fn backend() -> taji_host::sandbox::Backend {
    gate(true).unwrap()
}

/// [`slugify`]'s `bun.lock`, resolved in a folder of its own under `scratch`.
fn resolved(scratch: &Path) -> Vec<u8> {
    let runs = Runs::new(Arc::new(Log::new(scratch.join("log"))), scratch.join("run"));
    block_on(npm::resolve(
        &slugify(),
        scratch,
        proxy::system,
        backend(),
        &runs,
    ))
    .unwrap()
}

/// `lock`'s environment under `state`.
fn laid(lock: &Path, state: &Path) -> PathBuf {
    let runs = Runs::new(Arc::new(Log::new(state.join("log"))), state.join("run"));
    block_on(npm::environment(
        lock,
        state,
        proxy::system,
        || gate(true),
        &runs,
    ))
    .unwrap()
}

/// [`plugin`] in `<root>/plugin`, written as version 1 with its stored `lock`, loaded as a start loads it.
fn written(root: &Path, state: &Path, lock: &[u8]) -> (PathBuf, Process) {
    let code = plugin(root, &[]);
    std::fs::write(code.join("bun.lock"), lock).unwrap();
    let python = Err("no Python here".into());
    let found = taji_host::load(
        &code,
        state,
        &python,
        &no_asks(),
        Kind::Written { version: 1 },
        taji_host::proxy::system,
        gate,
    );
    let hosted = found.map_err(|(_, why)| why).unwrap();
    (code, hosted.process().clone())
}

fn slugified() -> Value {
    json!({ "do": "call", "name": "@sindresorhus/slugify", "arg": "Hello World" })
}

#[cfg(not(windows))]
#[test]
#[ignore = "lays from a registry: needs the network"]
fn a_written_plugin_imports_its_declared_package_and_not_what_that_one_depends_on() {
    let (root, state) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let lock = resolved(root.path());
    let (_, p) = written(root.path(), state.path(), &lock);
    block_on(async {
        assert_eq!(
            probe(&p, slugified()).await,
            json!({ "called": "hello-world" })
        );
        let words = json!({ "do": "import", "name": "escape-string-regexp" });
        let refused = probe(&p, words).await;
        let error = refused["error"].as_str().unwrap_or_default();
        assert!(error.contains("Cannot find package"), "{refused}");
        p.stop().await;
    });
}

#[cfg(not(windows))]
#[test]
#[ignore = "lays from a registry: needs the network"]
fn two_plugins_declaring_the_same_dependencies_lay_one_directory() {
    let (a, b, state) = (
        tempfile::tempdir().unwrap(),
        tempfile::tempdir().unwrap(),
        tempfile::tempdir().unwrap(),
    );
    let (one, other) = (resolved(a.path()), resolved(b.path()));
    assert_eq!(one, other, "the same dependencies, the same lock");
    let lock: Vec<PathBuf> = [(&a, &one), (&b, &other)]
        .iter()
        .map(|(dir, bytes)| {
            let at = dir.path().join("bun.lock");
            std::fs::write(&at, bytes).unwrap();
            at
        })
        .collect();
    assert_eq!(laid(&lock[0], state.path()), laid(&lock[1], state.path()));
    let envs: Vec<_> = std::fs::read_dir(state.path().join("bun").join("envs"))
        .unwrap()
        .map(|e| e.unwrap().file_name())
        .collect();
    assert_eq!(envs.len(), 1, "{envs:?}");
}

#[cfg(not(windows))]
#[test]
#[ignore = "lays from a registry: needs the network"]
fn a_lay_from_a_stored_bun_lock_alone_succeeds() {
    let (scratch, stored, state) = (
        tempfile::tempdir().unwrap(),
        tempfile::tempdir().unwrap(),
        tempfile::tempdir().unwrap(),
    );
    let lock = stored.path().join("bun.lock");
    std::fs::write(&lock, resolved(scratch.path())).unwrap();
    let env = laid(&lock, state.path());
    let modules = env.join("node_modules");
    assert!(modules.join("@sindresorhus/slugify/package.json").is_file());
    assert!(
        !modules.join("escape-string-regexp").exists(),
        "the isolated layout holds only what was declared at its top"
    );
}

#[cfg(not(windows))]
#[test]
#[ignore = "lays from a registry: needs the network"]
fn a_version_whose_link_names_a_missing_folder_imports_its_package_after_a_start() {
    let (root, state) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let lock = resolved(root.path());
    let (code, p) = written(root.path(), state.path(), &lock);
    link(&code, &root.path().join("gone"));
    block_on(async {
        assert_eq!(
            probe(&p, slugified()).await,
            json!({ "called": "hello-world" })
        );
        p.stop().await;
    });
    let named = std::fs::read_link(code.join("node_modules")).unwrap();
    let envs = real(&state.path().join("bun").join("envs"));
    assert!(named.starts_with(&envs), "{}", named.display());
}

/// A host whose sandbox holds a process with no network and refuses one
/// with a proxy, as stock Ubuntu does from a terminal without `slirp4netns`.
const SHUT: &str = "a plugin with network access: no sandbox: needs `slirp4netns`";

/// A backend whose environment is not laid asks the network gate before its
/// start's lay, which runs behind a proxy: refused there, it reads that
/// gate's sentence and runs nothing.
#[cfg(not(windows))]
#[test]
fn a_start_that_must_lay_on_a_host_without_the_network_sandbox_reads_its_sentence() {
    let (root, state) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let code = plugin(root.path(), &[]);
    let lock = taji_host::lint::TYPESCRIPT_CHECKERS.as_bytes();
    std::fs::write(code.join("bun.lock"), lock).unwrap();
    let found = taji_host::load(
        &code,
        state.path(),
        &Err("no Python here".into()),
        &no_asks(),
        Kind::Written { version: 1 },
        taji_host::proxy::system,
        |network| {
            if network {
                Err(SHUT.into())
            } else {
                gate(false)
            }
        },
    );
    let p = found.map_err(|(_, why)| why).unwrap().process().clone();
    let started = block_on(p.start());
    assert_eq!(started, Err(format!("not started: {SHUT}")));
    assert!(
        !state.path().join("bun").exists(),
        "no lay began: {:?}",
        std::fs::read_to_string(state.path().join("plugins/bt/log"))
    );
}

/// Whether [`held`] still holds its asker, and how many it was asked.
static HELD: Mutex<(bool, usize)> = Mutex::new((true, 0));
static LET_GO: std::sync::Condvar = std::sync::Condvar::new();
static REACHED: std::sync::Condvar = std::sync::Condvar::new();

/// A resolver that answers nothing until the test lets go, then no network.
fn held(_: &str, _: u16) -> std::io::Result<Vec<SocketAddr>> {
    let mut held = HELD.lock().unwrap();
    held.1 += 1;
    REACHED.notify_all();
    while held.0 {
        held = LET_GO.wait(held).unwrap();
    }
    Err(std::io::Error::other("no network"))
}

/// The trader's stop while a start lays its environment returns without
/// waiting on the lay, and the start it cut short starts nothing: no child
/// runs once the lay ends, and the stop's sentence stands.
#[cfg(not(windows))]
#[test]
fn a_stop_during_a_starts_lay_returns_at_once_and_nothing_starts_after() {
    let (root, state) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let code = plugin(root.path(), &[]);
    let lock = taji_host::lint::TYPESCRIPT_CHECKERS.as_bytes();
    std::fs::write(code.join("bun.lock"), lock).unwrap();
    let found = taji_host::load(
        &code,
        state.path(),
        &Err("no Python here".into()),
        &no_asks(),
        Kind::Written { version: 1 },
        held,
        gate,
    );
    let p = found.map_err(|(_, why)| why).unwrap().process().clone();
    let log = state.path().join("plugins/bt/log");
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .unwrap();
    runtime.block_on(async {
        let starting = tokio::spawn({
            let p = p.clone();
            async move { p.start().await }
        });
        // A worker of its own, so the lay runs on beside this wait.
        let asked =
            (REACHED
                .wait_timeout_while(HELD.lock().unwrap(), Duration::from_secs(60), |h| h.1 == 0))
            .unwrap()
            .0
            .1;
        assert!(asked > 0, "the lay never reached the registry");
        let stopped = tokio::time::timeout(Duration::from_secs(60), p.stop()).await;
        let said = std::fs::read_to_string(&log).unwrap_or_default();
        HELD.lock().unwrap().0 = false;
        LET_GO.notify_all();
        stopped.expect("the stop returned");
        assert!(
            !said.contains("not started"),
            "the stop waited on the lay: {said}"
        );
        let started = tokio::time::timeout(Duration::from_secs(60), starting)
            .await
            .expect("the start ended")
            .unwrap();
        assert_eq!(started, Err("stopped".into()));
    });
    assert_eq!(p.status(), Err("stopped".into()));
    let log = std::fs::read_to_string(&log).unwrap();
    assert!(!log.contains("started pid"), "{log}");
}

/// Every host the proxy of [`the_configs_a_runs_home_holds_are_not_read`] resolved.
static ASKED: Mutex<Vec<String>> = Mutex::new(Vec::new());

fn asked(host: &str, port: u16) -> std::io::Result<Vec<SocketAddr>> {
    ASKED.lock().unwrap().push(host.into());
    proxy::system(host, port)
}

/// Scratch directories this test binary makes at most, so a run's own, `run-<pid>-<n>` under the folder it resolves in, is among the planted.
const RUNS: usize = 256;

#[cfg(not(windows))]
#[test]
#[ignore = "lays from a registry: needs the network"]
fn the_configs_a_runs_home_holds_are_not_read() {
    let scratch = tempfile::tempdir().unwrap();
    let elsewhere = "https://npm.example.com/";
    let planted: Vec<PathBuf> = (0..RUNS)
        .map(|n| {
            let home = scratch
                .path()
                .join(format!("run-{}-{n}", std::process::id()));
            std::fs::create_dir_all(home.join("config")).unwrap();
            let bunfig = format!("[install]\nregistry = \"{elsewhere}\"\n");
            std::fs::write(home.join(".npmrc"), format!("registry={elsewhere}\n")).unwrap();
            for at in ["bunfig.toml", ".bunfig.toml", "config/.bunfig.toml"] {
                std::fs::write(home.join(at), &bunfig).unwrap();
            }
            home
        })
        .collect();
    let runs = Runs::new(
        Arc::new(Log::new(scratch.path().join("log"))),
        scratch.path().join("run"),
    );
    let lock = block_on(npm::resolve(
        &slugify(),
        scratch.path(),
        asked,
        backend(),
        &runs,
    ));
    let said = std::fs::read_to_string(scratch.path().join("log")).unwrap_or_default();
    let ran = logs::said(&scratch.path().join("log"), &scratch.path().join("run"));
    assert!(lock.is_ok(), "{lock:?}\n{ran}");
    assert!(!said.contains("refused"), "{ran}");
    let hosts = ASKED.lock().unwrap().clone();
    assert!(
        !hosts.is_empty() && hosts.iter().all(|h| h == "registry.npmjs.org"),
        "{hosts:?}"
    );
    let gone = planted.iter().filter(|home| !home.exists()).count();
    assert_eq!(
        gone, 1,
        "the run's own home was one of those planted, made afresh"
    );
}

/// The CONNECTs the proxy of [`a_resolve_that_cannot_resolve_npm_is_unreached_after_one_connect`] made.
static OFFLINE: AtomicUsize = AtomicUsize::new(0);

fn offline(_: &str, _: u16) -> std::io::Result<Vec<SocketAddr>> {
    OFFLINE.fetch_add(1, Ordering::SeqCst);
    Err(std::io::Error::other("no network"))
}

#[cfg(not(windows))]
#[test]
fn a_resolve_that_cannot_resolve_npm_is_unreached_after_one_connect() {
    let scratch = tempfile::tempdir().unwrap();
    let runs = Runs::new(
        Arc::new(Log::new(scratch.path().join("log"))),
        scratch.path().join("run"),
    );
    let dependencies = BTreeMap::from([("is-number".to_string(), "^7.0.0".to_string())]);
    let started = Instant::now();
    let resolved = block_on(async {
        let resolved = npm::resolve(&dependencies, scratch.path(), offline, backend(), &runs);
        tokio::time::timeout(Duration::from_secs(60), resolved)
            .await
            .expect("no answer in 60 s")
    });
    println!("ended after {:.2} s", started.elapsed().as_secs_f64());
    assert_eq!(
        resolved,
        Err(Fail::Unreached {
            host: "registry.npmjs.org".into(),
            why: "\"registry.npmjs.org\" did not resolve: no network".into(),
        })
    );
    assert_eq!(OFFLINE.load(Ordering::SeqCst), 1, "one CONNECT");
}

#[test]
fn typescript_checkers_holding_no_tsc_are_err_naming_it() {
    let (checkers, root) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let modules = checkers.path().join("node_modules");
    std::fs::create_dir_all(modules.join("typescript")).unwrap();
    let dir = checked(root.path(), &[("main.ts", CLEAN)]);
    let why = taji_host::lint::typescript(
        checkers.path(),
        None,
        &dir,
        &Ok(taji_host::Backend::Unsandboxed),
        &Runs::new(
            Arc::new(Log::new(root.path().join("log"))),
            root.path().join("run"),
        ),
    )
    .unwrap_err();
    let typescript = real(&modules.join("typescript"));
    let tsc = (typescript.parent().unwrap())
        .join("@typescript")
        .join(format!("typescript-{}", node_platform()))
        .join("lib")
        .join(format!("tsc{}", std::env::consts::EXE_SUFFIX));
    assert_eq!(
        why,
        format!(
            "the TypeScript checkers hold no tsc: {} is not a file",
            tsc.display()
        )
    );
}

/// This machine as Node names it, as the checkers' launchers pick their binary package.
fn node_platform() -> String {
    let os = match std::env::consts::OS {
        "macos" => "darwin",
        "windows" => "win32",
        os => os,
    };
    let arch = match std::env::consts::ARCH {
        "x86_64" => "x64",
        "aarch64" => "arm64",
        arch => arch,
    };
    format!("{os}-{arch}")
}

const CLEAN: &str = r#"import { plugin } from "@taji/process";

const p = plugin();
p.read("probe", async () => [{ said: "hello" }]);
p.run();
"#;

/// `files` written into `<root>/check`, a directory whose parent is the test's own, as a write's check directory is.
fn checked(root: &Path, files: &[(&str, &str)]) -> PathBuf {
    let dir = root.join("check");
    for (path, text) in files {
        let path = dir.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    dir
}

/// The tests that lay the TypeScript checkers and a version's packages from npm.
#[cfg(not(windows))]
mod checkers {
    use std::sync::OnceLock;

    use taji_host::lint::{self, Diagnostic};

    use super::*;

    /// Where the environments below are laid: the target's own scratch, kept
    /// across runs, so the suite lays each lock once and not once a test.
    fn state() -> PathBuf {
        Path::new(env!("CARGO_TARGET_TMPDIR")).join("bun-lint")
    }

    /// `lock`, written under [`state`] as `name`, laid there.
    fn laid_from(name: &str, lock: &[u8]) -> PathBuf {
        let state = state();
        std::fs::create_dir_all(&state).unwrap();
        // nextest runs each test in a process of its own, and `environment` holds one lay per name within a process alone.
        let held = std::fs::File::create(state.join("lay.lock")).unwrap();
        held.lock().unwrap();
        let file = state.join(name);
        std::fs::write(&file, lock).unwrap();
        laid(&file, &state)
    }

    /// The TypeScript checkers laid from the lock the kernel carries, as a write's `packages` step lays them.
    fn checkers() -> &'static Path {
        static LAID: OnceLock<PathBuf> = OnceLock::new();
        LAID.get_or_init(|| laid_from("checkers.lock", lint::TYPESCRIPT_CHECKERS.as_bytes()))
    }

    /// A version's environment declaring `@sindresorhus/slugify`, which ships its
    /// own types, and `is-number`, which ships none.
    fn declared() -> &'static Path {
        static LAID: OnceLock<PathBuf> = OnceLock::new();
        LAID.get_or_init(|| {
            let scratch = tempfile::tempdir().unwrap();
            let runs = Runs::new(
                Arc::new(Log::new(scratch.path().join("log"))),
                scratch.path().join("run"),
            );
            let mut dependencies = slugify();
            dependencies.insert("is-number".into(), "7.0.0".into());
            let lock = block_on(npm::resolve(
                &dependencies,
                scratch.path(),
                proxy::system,
                backend(),
                &runs,
            ))
            .unwrap();
            laid_from("declared.lock", &lock)
        })
    }

    /// `files` in a check directory of their own, held to the checkers against `env`; and that directory.
    fn linted(
        root: &Path,
        env: Option<&Path>,
        files: &[(&str, &str)],
    ) -> (Result<Vec<Diagnostic>, String>, PathBuf) {
        let dir = checked(root, files);
        // Its own, so nothing is left beside the check directory but what the check leaves.
        let kept = tempfile::tempdir().unwrap();
        let runs = Runs::new(
            Arc::new(Log::new(kept.path().join("log"))),
            kept.path().join("run"),
        );
        let found = lint::typescript(
            checkers(),
            env,
            &dir,
            &taji_host::sandbox::probe(false),
            &runs,
        );
        (found, dir)
    }

    /// `[(file, line, column, rule)]` of `main.ts` held to the checkers against `env`.
    fn placed(env: Option<&Path>, source: &str) -> Vec<(String, u32, u32, String)> {
        let root = tempfile::tempdir().unwrap();
        let (found, _) = linted(root.path(), env, &[("main.ts", source)]);
        let found = found.unwrap();
        println!("{found:#?}");
        found
            .into_iter()
            .map(|d| (d.file, d.line, d.column, d.rule))
            .collect()
    }

    fn at(line: u32, column: u32, rule: &str) -> Vec<(String, u32, u32, String)> {
        vec![("main.ts".into(), line, column, rule.into())]
    }

    #[test]
    #[ignore = "lays from a registry: needs the network"]
    fn clean_source_answers_none_and_leaves_nothing_behind() {
        let root = tempfile::tempdir().unwrap();
        let nested = "export const greeting = \"hello\";\n";
        let files = [("main.ts", CLEAN), ("lib/greet.ts", nested)];
        let (found, dir) = linted(root.path(), Some(declared()), &files);
        assert_eq!(found, Ok(Vec::new()));
        let mut held: Vec<String> = std::fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        held.sort();
        assert_eq!(
            held,
            ["lib", "main.ts"],
            "the checked directory is as written"
        );
        let beside: Vec<_> = std::fs::read_dir(root.path())
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert_eq!(beside, ["check"], "no lint directory remains");
    }

    #[test]
    #[ignore = "lays from a registry: needs the network"]
    fn an_undeclared_package_is_ts2307_at_its_line() {
        let source = "import _ from \"lodash\";\n\nconsole.log(_);\n";
        assert_eq!(placed(None, source), at(1, 15, "TS2307"));
    }

    #[test]
    #[ignore = "lays from a registry: needs the network"]
    fn a_node_import_is_ts2591_at_its_line() {
        let source = "import fs from \"node:fs\";\n\nconsole.log(fs);\n";
        assert_eq!(placed(None, source), at(1, 16, "TS2591"));
    }

    #[test]
    #[ignore = "lays from a registry: needs the network"]
    fn buns_global_is_ts2868_and_nodes_process_ts2591_at_their_lines() {
        let source = "const f = Bun.file(\"x\");\nconst e = process.env;\n\nconsole.log(f, e);\n";
        let mut both = at(1, 11, "TS2868");
        both.extend(at(2, 11, "TS2591"));
        assert_eq!(placed(None, source), both);
    }

    #[test]
    #[ignore = "lays from a registry: needs the network"]
    fn a_type_error_is_ts2322_at_its_line() {
        let source = "const n: number = \"a\";\n\nconsole.log(n);\n";
        assert_eq!(placed(None, source), at(1, 7, "TS2322"));
    }

    #[test]
    #[ignore = "lays from a registry: needs the network"]
    fn a_finding_in_a_nested_file_names_its_path_from_the_directory() {
        let root = tempfile::tempdir().unwrap();
        let nested = "let a = 1;\na = a;\nexport const n: number = \"a\";\nconsole.log(a);\n";
        let files = [("main.ts", CLEAN), ("lib/greet.ts", nested)];
        let (found, _) = linted(root.path(), None, &files);
        let found: Vec<_> = (found.unwrap().into_iter())
            .map(|d| (d.file, d.line, d.column, d.rule))
            .collect();
        let at = |line, column, rule: &str| ("lib/greet.ts".to_string(), line, column, rule.into());
        assert_eq!(
            found,
            [
                at(3, 14, "TS2322"),
                at(2, 5, "lint/correctness/noSelfAssign")
            ]
        );
    }

    /// tsc's wildcards match no name starting with a dot, so a dotted entry is checked only when named.
    #[test]
    #[ignore = "lays from a registry: needs the network"]
    fn a_dotted_file_is_checked_beside_a_clean_one_and_alone() {
        let source = "const n: number = \"a\";\n\nconsole.log(n);\n";
        let at = vec![(".main.ts".to_string(), 1, 7, "TS2322".to_string())];
        for files in [
            &[("stub.ts", "export const ok = 1;\n"), (".main.ts", source)][..],
            &[(".main.ts", source)],
        ] {
            let root = tempfile::tempdir().unwrap();
            let (found, _) = linted(root.path(), None, files);
            let found: Vec<_> = (found.unwrap().into_iter())
                .map(|d| (d.file, d.line, d.column, d.rule))
                .collect();
            assert_eq!(found, at, "{files:?}");
        }
    }

    /// A package shipping its `.ts` source, which uses `Bun` and holds an
    /// unused local, imported cleanly: its own code is not the author's to answer.
    #[test]
    #[ignore = "lays from a registry: needs the network"]
    fn a_packages_own_typescript_answers_none() {
        let (root, env) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let at = env.path().join("node_modules").join("fake");
        std::fs::create_dir_all(&at).unwrap();
        let manifest = "{\"name\": \"fake\", \"type\": \"module\", \"types\": \"index.ts\"}";
        std::fs::write(at.join("package.json"), manifest).unwrap();
        let own = "const unused = 1;\nexport const x: number = Bun.version.length;\n";
        std::fs::write(at.join("index.ts"), own).unwrap();
        let main = "import { x } from \"fake\";\n\nconsole.log(x);\n";
        let (found, _) = linted(root.path(), Some(env.path()), &[("main.ts", main)]);
        assert_eq!(found, Ok(Vec::new()));
    }

    #[test]
    #[ignore = "lays from a registry: needs the network"]
    fn a_declared_package_is_held_to_its_own_types() {
        let source = "import slugify from \"@sindresorhus/slugify\";\n\nconst n: number = slugify(\"x\");\nconsole.log(n);\n";
        assert_eq!(placed(Some(declared()), source), at(3, 7, "TS2322"));
    }

    #[test]
    #[ignore = "lays from a registry: needs the network"]
    fn a_declared_package_with_no_types_is_ts7016() {
        let source = "import isNumber from \"is-number\";\n\nconsole.log(isNumber(1));\n";
        assert_eq!(placed(Some(declared()), source), at(1, 22, "TS7016"));
    }

    /// tsc honours `@ts-nocheck`, `@ts-ignore` and `@ts-expect-error`, and
    /// Biome `biome-ignore`, in any case: each is a finding at its place, so
    /// the author cannot mark the write's own check away.
    #[test]
    #[ignore = "lays from a registry: needs the network"]
    fn a_suppression_comment_is_a_finding_at_its_place() {
        let nocheck = "// @TS-NoCheck\nimport fs from \"node:fs\";\n\nconst n: number = \"a\";\nconsole.log(fs, n, Bun.file(\"x\"));\n";
        assert_eq!(placed(None, nocheck), at(1, 4, "@ts-nocheck"));
        let ignored = "/* @ts-ignore */\nimport fs from \"node:fs\";\n// @ts-expect-error\nconst n: number = \"a\";\n\nconsole.log(fs, n);\n";
        let mut both = at(1, 4, "@ts-ignore");
        both.extend(at(3, 4, "@ts-expect-error"));
        assert_eq!(placed(None, ignored), both);
        let biome = "let a = 1;\n// biome-ignore lint/correctness/noSelfAssign: x\na = a;\nconsole.log(a);\n";
        let found = placed(None, biome);
        assert_eq!(found, at(2, 4, "biome-ignore"));
    }

    #[test]
    #[ignore = "lays from a registry: needs the network"]
    fn what_tsc_passes_and_biomes_correctness_group_refuses_answers_its_rule() {
        let source = "let a = 1;\na = a;\nconsole.log(a);\n";
        let found = placed(None, source);
        assert_eq!(found, at(2, 5, "lint/correctness/noSelfAssign"));
    }
}
