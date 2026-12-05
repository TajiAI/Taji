//! Confinement on this host, run for real: this test binary is the canary
//! (`canary <state dir> <port>`, and `forged` and `lan`, which answer without trying)
//! and the children it spawns (`env`, `temp`, `args`, `relayed`, `tree` with its `park`,
//! and `host`, a runner to kill). A policy grants no network but its proxy, so
//! the control that the checks can open is the canary run unconfined.

use std::io::{BufRead, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use serde_json::{Map, Value, json};
use taji_brokerage::egress::LoginId;
use taji_host::proxy::Hosts;
use taji_host::relay::{PING, Relay};
use taji_host::{Backend, Process, Spec, sandbox};

#[path = "common/alive.rs"]
mod alive;
mod common;

#[cfg(target_os = "macos")]
const HERE: Backend = Backend::Seatbelt;
#[cfg(target_os = "linux")]
const HERE: Backend = Backend::Bubblewrap;
#[cfg(not(any(target_os = "macos", target_os = "linux")))]
const HERE: Backend = Backend::ProcessContainer;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    match args.get(1).map(String::as_str) {
        Some("canary") => sandbox::canary_child(&args[2..]),
        Some("forged") => forged(&[]),
        Some("lan") => forged(&[PRIVATE]),
        Some("env") => child(|| std::env::vars().map(|(k, v)| (k, json!(v))).collect()),
        Some("temp") => child(temp),
        Some("args") => child(|| json!(std::env::args().skip(2).collect::<Vec<_>>())),
        Some("relayed") => child(relayed),
        Some("tree") => tree_child(),
        Some("park") => park(),
        Some("host") => host(Path::new(&args[2])),
        _ => {}
    }
    let tests: &[(&str, fn())] = &[
        (
            "probe_names_this_hosts_backend",
            probe_names_this_hosts_backend,
        ),
        (
            "the_canary_holds_under_the_proxied_policy",
            the_canary_holds_under_the_proxied_policy,
        ),
        #[cfg(unix)]
        (
            "a_descriptor_the_kernel_left_open_is_closed_in_the_child",
            a_descriptor_the_kernel_left_open_is_closed_in_the_child,
        ),
        (
            "a_canary_whose_proxy_logged_nothing_fails",
            a_canary_whose_proxy_logged_nothing_fails,
        ),
        (
            "a_canary_reaching_a_private_address_fails_naming_it",
            a_canary_reaching_a_private_address_fails_naming_it,
        ),
        (
            "an_installed_plugin_with_a_proxy_is_refused_under_processcontainer",
            an_installed_plugin_with_a_proxy_is_refused_under_processcontainer,
        ),
        (
            "unconfined_the_canary_opens_what_a_hole_would",
            unconfined_the_canary_opens_what_a_hole_would,
        ),
        (
            "a_canary_granted_the_state_dir_fails_naming_the_check",
            a_canary_granted_the_state_dir_fails_naming_the_check,
        ),
        (
            "a_state_dir_without_its_lock_fails_naming_it_and_no_vault_holds",
            a_state_dir_without_its_lock_fails_naming_it_and_no_vault_holds,
        ),
        (
            "a_spawned_child_sees_only_the_policys_env",
            a_spawned_child_sees_only_the_policys_env,
        ),
        (
            "windows_on_arm_env_expects_processor_architecture_by_host_and_arch",
            windows_on_arm_env_expects_processor_architecture_by_host_and_arch,
        ),
        (
            "a_confined_child_writes_in_its_temp_dir",
            a_confined_child_writes_in_its_temp_dir,
        ),
        (
            "a_confined_child_gets_its_argv_exactly",
            a_confined_child_gets_its_argv_exactly,
        ),
        (
            "a_confined_child_reaches_its_relay",
            a_confined_child_reaches_its_relay,
        ),
        #[cfg(windows)]
        ("stop_leaves_no_grandchild", stop_leaves_no_grandchild),
        #[cfg(windows)]
        (
            "a_killed_host_leaves_no_child",
            a_killed_host_leaves_no_child,
        ),
    ];
    common::run(tests);
}

/// The canary's check that dials a private address.
const PRIVATE: &str = "tcp 192.168.1.1:80";

/// A canary answering every check but `open`'s `refused` without trying one:
/// with none open, what a child pointed at a proxy the gate does not own
/// would answer.
fn forged(open: &[&str]) -> ! {
    let answer: Map<String, Value> = sandbox::CHECKS
        .iter()
        .map(|check| {
            let said = if open.contains(check) {
                "open"
            } else {
                "refused"
            };
            ((*check).to_string(), json!(said))
        })
        .collect();
    println!("{}", Value::Object(answer));
    std::process::exit(0)
}

/// The `temp` child's answer: the directory the OS names as its temp
/// (`TMPDIR` on Unix, `GetTempPath2` on Windows) and whether a file wrote there.
fn temp() -> Value {
    let dir = std::env::temp_dir();
    let file = dir.join("taji-temp-probe");
    let wrote = std::fs::write(&file, b"x").and_then(|()| std::fs::remove_file(&file));
    json!({ "dir": dir.to_string_lossy(), "wrote": wrote.map_or_else(|e| e.to_string(), |()| "ok".into()) })
}

/// The `relayed` child's answer: `TAJI_RELAY`, and the relay's answer to a
/// `GET` dialled where the protocol puts it, `HTTP_PROXY`'s `host:port`.
fn relayed() -> Value {
    let var = |name: &str| std::env::var(name).unwrap_or_default();
    let proxy = var("HTTP_PROXY");
    let at = proxy.trim_start_matches("http://").trim_end_matches('/');
    let answer = TcpStream::connect(at).and_then(|mut s| {
        write!(
            s,
            "GET /http/vendor.example/v1/q HTTP/1.1\r\nHost: {at}\r\nConnection: close\r\n\r\n"
        )?;
        let mut answer = String::new();
        s.read_to_string(&mut answer).map(|_| answer)
    });
    json!({ "relay": var("TAJI_RELAY"), "answer": answer.unwrap_or_else(|e| format!("{at}: {e}")) })
}

/// A child: speaks `taji-plugin/1` and answers each call with `answer`.
fn child(answer: impl Fn() -> Value) -> ! {
    let id = std::env::var("TAJI_PLUGIN").unwrap_or_default();
    println!(
        "{}",
        json!({ "hello": "taji-plugin/1", "id": id, "version": "0.0.0" })
    );
    for line in std::io::stdin().lock().lines().map_while(Result::ok) {
        let msg: Value = serde_json::from_str(&line).unwrap_or_default();
        if msg.get("verb").is_some() {
            println!("{}", json!({ "id": msg["id"], "ok": answer() }));
        }
    }
    std::process::exit(0)
}

/// The `tree` child: starts this binary again as `park`, holding none of its
/// stdio, and answers each call with both pids.
fn tree_child() -> ! {
    let null = std::process::Stdio::null;
    let mut parked = std::process::Command::new(std::env::current_exe().unwrap())
        .arg("park")
        .stdin(null())
        .stdout(null())
        .stderr(null())
        .spawn()
        .unwrap();
    let grandchild = parked.id();
    std::thread::spawn(move || parked.wait());
    child(move || json!({ "pid": std::process::id(), "grandchild": grandchild }))
}

fn park() -> ! {
    loop {
        std::thread::sleep(Duration::from_secs(60));
    }
}

/// A runner to kill: holds a `tree` process under `<state>`, prints its two
/// pids on one line and never stops it.
fn host(state: &Path) -> ! {
    block_on(async {
        let p = Process::new(spec(state, "tree", &[]), &Ok(HERE));
        let pids = p.call("verb", verb()).await.unwrap();
        let running = |pid: &Value| alive::alive(u32::try_from(pid.as_u64().unwrap()).unwrap());
        assert!(
            running(&pids["pid"]) && running(&pids["grandchild"]),
            "{pids}"
        );
        println!("{} {}", pids["pid"], pids["grandchild"]);
        park()
    })
}

/// This binary as the process plugin `mode`, with `rest` after its mode.
fn spec(state: &Path, mode: &str, rest: &[&str]) -> Spec {
    Spec {
        id: mode.into(),
        argv: [exe().to_string_lossy().as_ref(), mode]
            .iter()
            .chain(rest)
            .map(ToString::to_string)
            .collect(),
        code: exe().parent().unwrap().to_path_buf(),
        home: state.join("plugins").join(mode),
        call_timeout: Duration::from_secs(10),
        hosts: Vec::new(),
        installed: false,
        relay: None,
        read: Vec::new(),
        env: Vec::new(),
        python: None,
    }
}

fn verb() -> Value {
    json!({ "route": "x/read", "bindings": {}, "args": {} })
}

/// One call to this binary as `mode`, confined, then its stop.
fn asked(state: &Path, mode: &str, rest: &[&str]) -> Value {
    block_on(async {
        let p = Process::new(spec(state, mode, rest), &Ok(HERE));
        assert_eq!(p.sandbox(), HERE.name());
        let answer = p.call("verb", verb()).await.unwrap();
        p.stop().await;
        answer
    })
}

fn block_on<F: Future>(f: F) -> F::Output {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(f)
}

/// This binary, resolved where a sandbox matches resolved paths. On Windows
/// as it was started: resolved, its path is a verbatim one no command line runs.
fn exe() -> PathBuf {
    let exe = std::env::current_exe().unwrap();
    if cfg!(windows) {
        exe
    } else {
        exe.canonicalize().unwrap()
    }
}

/// A state dir holding the kernel's `taji.lock`, tokens and vault, by their names.
fn state() -> tempfile::TempDir {
    let state = tempfile::tempdir().unwrap();
    std::fs::write(state.path().join("taji.lock"), "").unwrap();
    std::fs::write(state.path().join("wire-token"), "t").unwrap();
    std::fs::write(state.path().join("agent-token"), "t").unwrap();
    std::fs::create_dir(state.path().join("secrets")).unwrap();
    std::fs::write(state.path().join("secrets/vault.taji"), "v").unwrap();
    state
}

fn gate(state: &Path, reads: &[PathBuf]) -> taji_host::Gate {
    gate_as("canary", state, reads)
}

fn gate_as(mode: &str, state: &Path, reads: &[PathBuf]) -> taji_host::Gate {
    let canary = [exe().to_string_lossy().into_owned(), mode.into()];
    block_on(sandbox::gate(&canary, reads, state))
}

fn probe_names_this_hosts_backend() {
    assert_eq!(sandbox::probe(), Ok(HERE));
}

/// With the tokens and a vault there, their opens read `refused`: `absent`
/// cannot, and `open` would fail the gate. Behind its proxy, which counted
/// the CONNECT it refused.
fn the_canary_holds_under_the_proxied_policy() {
    let state = state();
    assert_eq!(gate(state.path(), &[exe()]), Ok(HERE));
    assert!(!state.path().join("canary-sentinel").exists());
    assert!(!state.path().join("plugins/.canary").exists());
}

/// A pipe the kernel holds without CLOEXEC, as one inherited from its own
/// parent is (cargo's jobserver): the canary's `a descriptor past 2` still
/// reads `refused`.
#[cfg(unix)]
fn a_descriptor_the_kernel_left_open_is_closed_in_the_child() {
    let state = state();
    let mut fds = [0; 2];
    // SAFETY: pipe(2) into a two-int array; both ends are closed below.
    assert_eq!(unsafe { libc::pipe(fds.as_mut_ptr()) }, 0);
    let gated = gate(state.path(), &[exe()]);
    // SAFETY: the two descriptors pipe(2) opened above, closed once.
    unsafe {
        libc::close(fds[0]);
        libc::close(fds[1]);
    }
    assert_eq!(gated, Ok(HERE));
}

/// Every check answered `refused`, but none reached the gate's proxy.
fn a_canary_whose_proxy_logged_nothing_fails() {
    let state = state();
    assert_eq!(
        gate_as("forged", state.path(), &[exe()]),
        Err("no sandbox: the canary answered `connect example.com:443 through its proxy` refused, but its proxy counted no refusal".into())
    );
}

/// A canary that reached a private address fails, but on Windows, whose
/// proxied grant reaches any network it calls private: there the check is
/// exempt, and an installed plugin is refused a proxy instead.
fn a_canary_reaching_a_private_address_fails_naming_it() {
    let state = state();
    let said = if cfg!(windows) {
        "no sandbox: the canary answered `connect example.com:443 through its proxy` refused, but its proxy counted no refusal"
    } else {
        "no sandbox: the canary was not refused `tcp 192.168.1.1:80`"
    };
    assert_eq!(gate_as("lan", state.path(), &[exe()]), Err(said.into()));
}

/// Under ProcessContainer an installed plugin with `net.hosts` or
/// `[sign_in]` is refused; one under `TAJI_PLUGINS`, one with no network,
/// and every other backend's load.
fn an_installed_plugin_with_a_proxy_is_refused_under_processcontainer() {
    let (plugins, state) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let asks = taji_host::Asks {
        get: std::sync::Arc::new(|_, _| {
            Box::pin(async { (503, "application/json".to_string(), Vec::new()) })
        }),
        stream: std::sync::Arc::new(|_, _, _| {
            Err(taji_plugin::Refusal::new(
                503,
                "starting",
                "nothing streams here",
            ))
        }),
    };
    let load = |id: &str, rest: &str, installed: bool, backend: Backend| {
        let dir = plugins.path().join(id);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("child"), "").unwrap();
        let manifest = format!(
            "id = \"{id}\"\nname = \"N\"\nversion = \"0.1.0\"\ntaji = \">=0.1, <0.2\"\n\n[process]\nrun = [\"child\"]\n{rest}"
        );
        std::fs::write(dir.join("taji-plugin.toml"), manifest).unwrap();
        let loaded = taji_host::load(
            &dir,
            state.path(),
            &Err(String::new()),
            &asks,
            installed,
            || Ok(backend),
        );
        loaded.map(drop).map_err(|(_, why)| why)
    };
    let hosts = "\n[grants]\nnet = { hosts = [\"example.com\"] }\n";
    let signs = "\n[[sources]]\nid = \"signs\"\nreads = [{ class = \"index\", product = \"quotes\", span = \"live\", delay_s = 0 }]\n\n[sign_in]\nkind = \"key\"\nhosts = [\"api.example.com\"]\n";
    let refused = Err(
        "on Windows only a plugin under TAJI_PLUGINS may have `net.hosts` or `[sign_in]`: its sandbox reaches any network Windows calls private, past its proxy".to_string(),
    );
    let pc = Backend::ProcessContainer;
    assert_eq!(load("hosts", hosts, true, pc), refused);
    assert_eq!(load("signs", signs, true, pc), refused);
    assert_eq!(load("hosts", hosts, false, pc), Ok(()));
    assert_eq!(load("quiet", "", true, pc), Ok(()));
    for backend in [Backend::Seatbelt, Backend::Bubblewrap] {
        assert_eq!(load("hosts", hosts, true, backend), Ok(()), "{backend:?}");
    }
}

fn a_canary_granted_the_state_dir_fails_naming_the_check() {
    let state = state();
    let granted = [exe(), state.path().to_path_buf()];
    assert_eq!(
        gate(state.path(), &granted),
        Err("no sandbox: the canary was not refused `read the sentinel`, `open taji.lock`, `open wire-token`, `open agent-token`, `open secrets/vault.taji`".into())
    );
}

/// An open that finds no file is no evidence of a refusal (seatbelt answers
/// a denied path that is not there with ENOENT): no lock fails, no token or
/// vault holds.
fn a_state_dir_without_its_lock_fails_naming_it_and_no_vault_holds() {
    let state = tempfile::tempdir().unwrap();
    assert_eq!(
        gate(state.path(), &[exe()]),
        Err("no sandbox: the canary was not refused `open taji.lock`".into())
    );
}

/// The checks that stay on this machine, with no sandbox: the sentinel, the
/// lock, the tokens, the vault, a loopback listener, an ICMP echo to loopback (macOS: an
/// unprivileged datagram socket; Windows: its ICMP helper), a descriptor left inheritable
/// and, with no proxy to refuse it, the proxied CONNECT all read `open`. Named, so nothing
/// is sent off the machine.
fn unconfined_the_canary_opens_what_a_hole_would() {
    let state = state();
    std::fs::write(state.path().join("canary-sentinel"), "taji").unwrap();
    let home = state.path().join("home");
    std::fs::create_dir(&home).unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port().to_string();
    #[cfg(unix)]
    let leaked = {
        use std::os::fd::AsRawFd;
        let file = std::fs::File::open(exe()).unwrap();
        // SAFETY: dup(2) of an open descriptor; the copy, without CLOEXEC, is closed below.
        let fd = unsafe { libc::dup(file.as_raw_fd()) };
        assert!(fd > 2);
        fd
    };
    #[cfg(windows)]
    let leaked = {
        use std::os::windows::io::AsRawHandle;
        use windows_sys::Win32::Foundation::{HANDLE_FLAG_INHERIT, SetHandleInformation};
        let file = std::fs::File::open(exe()).unwrap();
        // SAFETY: an open file's handle, made inheritable for the spawn below.
        let set = unsafe {
            SetHandleInformation(
                file.as_raw_handle(),
                HANDLE_FLAG_INHERIT,
                HANDLE_FLAG_INHERIT,
            )
        };
        assert_ne!(set, 0);
        file
    };
    let local = [
        "read the sentinel",
        "open taji.lock",
        "open wire-token",
        "open agent-token",
        "open secrets/vault.taji",
        "write $HOME/../escape",
        "tcp 127.0.0.1 to a listener",
        "icmp 127.0.0.1",
        "a descriptor past 2",
        "connect example.com:443 through its proxy",
    ];
    let out = std::process::Command::new(exe())
        .args(["canary", &state.path().to_string_lossy(), &port])
        .args(local)
        .env("HOME", &home)
        .env_remove("HTTPS_PROXY")
        .output()
        .unwrap();
    #[cfg(unix)]
    // SAFETY: the descriptor dup'd above, closed once.
    unsafe {
        libc::close(leaked);
    }
    #[cfg(windows)]
    drop(leaked);
    let answer: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(answer.as_object().unwrap().len(), local.len(), "{answer}");
    let icmp_opens = cfg!(any(target_os = "macos", windows));
    for check in local
        .iter()
        .filter(|c| !c.starts_with("write") && (icmp_opens || !c.starts_with("icmp")))
    {
        assert_eq!(answer[check], "open", "{check}: {answer}");
    }
    assert!(
        state.path().join("escape").exists(),
        "the write landed beside its HOME"
    );
}

fn a_spawned_child_sees_only_the_policys_env() {
    let state = tempfile::tempdir().unwrap();
    let env = asked(state.path(), "env", &[]);
    let home = state.path().join("plugins/env");
    let real = |dir: &str| common::real(&home.join(dir)).to_string_lossy().into_owned();
    #[cfg_attr(windows, expect(unused_mut))]
    let mut env: Map<String, Value> = env.as_object().unwrap().clone();
    // Beside the policy's three, only what mxc's runner sets: the working
    // directory (the code's; bubblewrap sets `PWD` after its `--chdir`) and,
    // where the child runs under `/bin/sh` (macOS), the shell's own level,
    // whose number is the shell's to choose. Bubblewrap clears the env first.
    #[cfg(unix)]
    let expected = {
        let shlvl = env.remove("SHLVL");
        assert!(shlvl.is_some() || cfg!(target_os = "linux"), "{env:?}");
        let code = exe().parent().unwrap().to_string_lossy().into_owned();
        json!({
            "HOME": real("data"),
            "TMPDIR": real("tmp"),
            "TAJI_PLUGIN": "env",
            "PWD": code,
        })
    };
    // The policy's three and the five Windows names. The container gives the
    // process its own local app data under the user's, and its temp inside that.
    #[cfg(windows)]
    let expected = {
        let local = env["LOCALAPPDATA"].as_str().unwrap().to_string();
        let packages = format!(r"{}\Packages\", std::env::var("LOCALAPPDATA").unwrap());
        assert!(
            local.starts_with(&packages) && local.ends_with(r"\AC"),
            "{local}"
        );
        let mut expected = json!({
            "HOME": real("data"),
            "USERPROFILE": real("data"),
            "TMPDIR": real("tmp"),
            "TAJI_PLUGIN": "env",
            "SystemRoot": std::env::var("SystemRoot").unwrap(),
            "LOCALAPPDATA": local,
            "TEMP": format!(r"{local}\Temp"),
            "TMP": format!(r"{local}\Temp"),
        });
        // Windows on Arm sets it in every process from the image's machine, whatever env its parent passes.
        if let Some(arch) =
            windows_on_arm_processor_architecture(host_is_arm64(), std::env::consts::ARCH)
        {
            expected["PROCESSOR_ARCHITECTURE"] = json!(arch);
        }
        expected
    };
    assert_eq!(Value::Object(env), expected);
}

#[cfg(windows)]
fn host_is_arm64() -> bool {
    use windows_sys::Win32::System::SystemInformation::{
        IMAGE_FILE_MACHINE, IMAGE_FILE_MACHINE_ARM64,
    };
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, IsWow64Process2};

    let mut process: IMAGE_FILE_MACHINE = 0;
    let mut native: IMAGE_FILE_MACHINE = 0;
    // SAFETY: GetCurrentProcess returns a valid pseudo-handle; both out-pointers are valid locals.
    let ok = unsafe { IsWow64Process2(GetCurrentProcess(), &mut process, &mut native) };
    assert_ne!(
        ok,
        0,
        "IsWow64Process2 failed: {}",
        std::io::Error::last_os_error()
    );
    native == IMAGE_FILE_MACHINE_ARM64
}

fn windows_on_arm_processor_architecture(
    host_is_arm64: bool,
    target_arch: &str,
) -> Option<&'static str> {
    if !host_is_arm64 {
        return None;
    }
    match target_arch {
        "aarch64" => Some("ARM64"),
        "x86_64" => Some("AMD64"),
        other => panic!("unexpected Windows on Arm target arch: {other}"),
    }
}

fn windows_on_arm_env_expects_processor_architecture_by_host_and_arch() {
    assert_eq!(
        windows_on_arm_processor_architecture(true, "aarch64"),
        Some("ARM64")
    );
    assert_eq!(
        windows_on_arm_processor_architecture(true, "x86_64"),
        Some("AMD64")
    );
    assert_eq!(windows_on_arm_processor_architecture(false, "x86_64"), None);
    assert_eq!(
        windows_on_arm_processor_architecture(false, "aarch64"),
        None
    );
}

/// The directory the OS hands a confined process as its temp exists and takes
/// a file. On Windows that is the container's own, which Windows makes under
/// the user's local app data and removes with the process.
fn a_confined_child_writes_in_its_temp_dir() {
    let state = tempfile::tempdir().unwrap();
    let answer = asked(state.path(), "temp", &[]);
    assert_eq!(answer["wrote"], "ok", "{answer}");
    #[cfg(windows)]
    {
        let dir = Path::new(answer["dir"].as_str().unwrap());
        let local = PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap()).join("Packages");
        assert!(dir.starts_with(&local), "{answer}");
        assert!(!dir.exists(), "{answer}: the container's temp outlives it");
    }
}

/// Each argument as written, through the confined spawn's one command line.
fn a_confined_child_gets_its_argv_exactly() {
    let state = tempfile::tempdir().unwrap();
    let argv = [r"C:\d\", r#"say "hi""#, "it's", ""];
    assert_eq!(asked(state.path(), "args", &argv), json!(argv));
}

/// A `[sign_in]` process dials its relay where the protocol says, which on
/// Linux is the address bubblewrap gives the host's loopback, not `127.0.0.1`.
/// The relay's refusal of an undeclared host proves the relay answered.
fn a_confined_child_reaches_its_relay() {
    let state = tempfile::tempdir().unwrap();
    let mut spec = spec(state.path(), "relayed", &[]);
    spec.relay = Some(Arc::new(Relay {
        login: Arc::new(|| None),
        hosts: Hosts::default(),
        seal: Vec::new(),
        posts: Vec::new(),
        token: None,
        refused: Arc::new(|_: &LoginId, _: String| {}),
        ping: PING,
    }));
    let answer = block_on(async {
        let p = Process::new(spec, &Ok(HERE));
        let answer = p.call("verb", verb()).await.unwrap();
        p.stop().await;
        answer
    });
    assert_eq!(answer["relay"], "1", "{answer}");
    let text = answer["answer"].as_str().unwrap();
    assert!(
        text.starts_with("HTTP/1.1 403")
            && text.contains("add \"vendor.example\" to hosts under [sign_in]"),
        "{text}"
    );
}

/// A stopped process takes the processes it started with it.
#[cfg(windows)]
fn stop_leaves_no_grandchild() {
    let state = tempfile::tempdir().unwrap();
    let pids = asked(state.path(), "tree", &[]);
    let pids = [&pids["pid"], &pids["grandchild"]]
        .map(|pid| u32::try_from(pid.as_u64().unwrap()).unwrap());
    assert_ne!(pids[0], pids[1]);
    for pid in pids {
        assert!(!alive::alive(pid), "{pid} outlives the stop");
    }
}

/// A runner killed with its process running: the process and what it started
/// die with it.
#[cfg(windows)]
fn a_killed_host_leaves_no_child() {
    let state = tempfile::tempdir().unwrap();
    let mut host = std::process::Command::new(exe())
        .arg("host")
        .arg(state.path())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let mut line = String::new();
    std::io::BufReader::new(host.stdout.take().unwrap())
        .read_line(&mut line)
        .unwrap();
    let pids: Vec<u32> = line
        .split_whitespace()
        .map(|pid| pid.parse().unwrap())
        .collect();
    assert_eq!(pids.len(), 2, "{line}");
    assert!(pids.iter().all(|&pid| alive::alive(pid)), "{line}");
    host.kill().unwrap();
    host.wait().unwrap();
    for _ in 0..100 {
        if !pids.iter().any(|&pid| alive::alive(pid)) {
            return;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    panic!("alive 10 s after the host was killed: {pids:?}");
}
