//! A process plugin's children, asked by its process with the `child` ask
//! and started by `taji_host::child`. The plugin `acme`'s package holds this
//! test binary as `child`: `plugin` speaks `taji-plugin/1` as its process,
//! sends each `child` call's body on as a `child` ask and answers the call
//! with the ask's answer, appends each `ended` call's body to `ended.jsonl`
//! in its `HOME`, exits 3 on a `die` call, and on a `relink <to>` call
//! empties its `HOME` and puts a link to `<to>` in its place. As a child: `report <state>`,
//! `reach <declared> <other>`, `bare <declared>` and `write <file>…` write
//! what they saw to `report.json` in their working directory, `hog` holds
//! 100 MB and then writes it, each then waiting for its stdin to close;
//! `wait` waits for it; `linger` never reads it and outlives the grace;
//! `crash` exits 3; `serve`, `fork-serve [relisten]` and `swap <socket>`
//! bind a socket.

// On Windows a child is refused, so one test runs and most of what the others share lies unused.
#![cfg_attr(windows, allow(dead_code, unused_imports))]

use std::collections::HashMap;
use std::io::{BufRead, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{Value, json};
use taji_host::{Asks, Ceiling, Gate, Hosted, Kind, Process, Told};
use taji_plugin::Manifest;
use taji_types::testing::until_async;

#[path = "common/alive.rs"]
mod alive;
mod common;

const EXE: &str = std::env::consts::EXE_SUFFIX;

/// The hang guard.
const HANG: Duration = Duration::from_secs(60);

fn main() {
    let args: Vec<String> = std::env::args().collect();
    match args.get(1).map(String::as_str) {
        Some("plugin") => plugin(),
        Some("report") => report(Path::new(&args[2])),
        Some("reach") => reach(&args[2], &args[3]),
        Some("bare") => bare(&args[2]),
        Some("write") => write(&args[2..]),
        Some("hog") => hog(),
        Some("wait") => wait(),
        Some("linger") => linger(),
        Some("crash") => std::process::exit(3),
        Some("steal") => steal(Path::new(&args[2])),
        #[cfg(unix)]
        Some("serve") => serve(),
        #[cfg(unix)]
        Some("fork-serve") => fork_serve(args.get(2).is_some_and(|a| a == "relisten")),
        #[cfg(target_os = "macos")]
        Some("swap") => swap(Path::new(&args[2])),
        _ => {}
    }
    let tests: &[(&str, fn())] = &[
        #[cfg(not(windows))]
        (
            "a_child_reaches_only_its_parents_hosts",
            a_child_reaches_only_its_parents_hosts,
        ),
        #[cfg(not(windows))]
        (
            "a_net_none_child_reaches_nothing",
            a_net_none_child_reaches_nothing,
        ),
        #[cfg(not(windows))]
        (
            "a_shut_sandbox_starts_no_child",
            a_shut_sandbox_starts_no_child,
        ),
        #[cfg(not(windows))]
        (
            "a_child_writing_outside_its_grant_is_refused",
            a_child_writing_outside_its_grant_is_refused,
        ),
        #[cfg(not(windows))]
        (
            "a_parent_reaches_its_childs_socket",
            a_parent_reaches_its_childs_socket,
        ),
        #[cfg(not(windows))]
        (
            "a_socket_whose_binder_left_is_reached_on_linux_and_refused_on_macos",
            a_socket_whose_binder_left_is_reached_on_linux_and_refused_on_macos,
        ),
        #[cfg(not(windows))]
        (
            "a_socket_its_holder_listens_on_again_is_reached",
            a_socket_its_holder_listens_on_again_is_reached,
        ),
        #[cfg(target_os = "macos")]
        (
            "a_childs_socket_swapped_for_a_link_out_is_never_relayed",
            a_childs_socket_swapped_for_a_link_out_is_never_relayed,
        ),
        #[cfg(target_os = "macos")]
        (
            "a_hard_link_to_a_socket_outside_is_never_relayed",
            a_hard_link_to_a_socket_outside_is_never_relayed,
        ),
        #[cfg(target_os = "macos")]
        (
            "a_mirror_directory_swapped_for_a_link_refuses_the_ask",
            a_mirror_directory_swapped_for_a_link_refuses_the_ask,
        ),
        #[cfg(target_os = "macos")]
        (
            "a_childs_mirror_is_removed_at_its_end",
            a_childs_mirror_is_removed_at_its_end,
        ),
        #[cfg(target_os = "macos")]
        (
            "a_data_dir_swapped_for_a_link_grants_nothing_outside",
            a_data_dir_swapped_for_a_link_grants_nothing_outside,
        ),
        #[cfg(not(windows))]
        (
            "a_grant_swapped_for_a_link_reaches_nothing_outside",
            a_grant_swapped_for_a_link_reaches_nothing_outside,
        ),
        #[cfg(not(windows))]
        (
            "a_childs_exits_never_turn_its_parent_off",
            a_childs_exits_never_turn_its_parent_off,
        ),
        #[cfg(not(windows))]
        (
            "a_child_ask_and_its_ended_call_hold_to_the_schema",
            a_child_ask_and_its_ended_call_hold_to_the_schema,
        ),
        #[cfg(not(windows))]
        (
            "a_parents_exit_ends_its_children",
            a_parents_exit_ends_its_children,
        ),
        #[cfg(not(windows))]
        ("the_ninth_child_is_429", the_ninth_child_is_429),
        #[cfg(not(windows))]
        (
            "a_child_ending_with_its_parent_holds_its_place",
            a_child_ending_with_its_parent_holds_its_place,
        ),
        #[cfg(not(windows))]
        (
            "a_child_is_handed_no_token_and_no_state_path",
            a_child_is_handed_no_token_and_no_state_path,
        ),
        #[cfg(not(windows))]
        (
            "the_children_total_ends_the_newest_first",
            the_children_total_ends_the_newest_first,
        ),
        #[cfg(not(windows))]
        (
            "a_child_past_its_ceiling_tells_its_breach",
            a_child_past_its_ceiling_tells_its_breach,
        ),
        #[cfg(not(windows))]
        (
            "a_plugin_declaring_no_children_is_refused_a_child",
            a_plugin_declaring_no_children_is_refused_a_child,
        ),
        #[cfg(not(windows))]
        (
            "a_child_ask_of_the_wrong_shape_is_400",
            a_child_ask_of_the_wrong_shape_is_400,
        ),
        #[cfg(not(windows))]
        (
            "a_child_asked_as_its_parent_exits_never_starts",
            a_child_asked_as_its_parent_exits_never_starts,
        ),
        #[cfg(windows)]
        (
            "a_child_on_windows_is_refused_until_its_sandbox_is_probed",
            a_child_on_windows_is_refused_until_its_sandbox_is_probed,
        ),
    ];
    common::run(tests);
}

/// A process plugin's process: its hello, then each `child` call sent on
/// as a `child` ask, the call answered with the ask's answer; `ended`
/// appended to `ended.jsonl` in its `HOME`; `ok` to any other call; exit 3
/// on `die`; on `relink`, its `HOME` emptied and swapped for a link, kept
/// nothing in it after. Each line it reads or writes of `taji-plugin/1` is
/// appended to `lines.jsonl` in its `HOME` as `{dir, line}`, `dir` `in` or
/// `out`; the test's own `child`, `connect`, `die` and `relink` calls are not.
fn plugin() -> ! {
    let id = std::env::var("TAJI_PLUGIN").unwrap();
    let home = PathBuf::from(std::env::var("HOME").unwrap());
    let relinked = std::cell::Cell::new(false);
    let kept = |dir: &str, line: &str| {
        if relinked.get() {
            return;
        }
        let mut file = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(home.join("lines.jsonl"))
            .unwrap();
        writeln!(file, "{}", json!({ "dir": dir, "line": line })).unwrap();
    };
    let say = |msg: Value| {
        kept("out", &msg.to_string());
        println!("{msg}");
    };
    say(json!({ "hello": "taji-plugin/1", "id": id, "version": "0.1.0" }));
    let (mut asks, mut n) = (HashMap::new(), 0u64);
    for line in std::io::stdin().lines() {
        let line = line.unwrap();
        let msg: Value = serde_json::from_str(&line).unwrap();
        let ours = ["child", "connect", "die", "relink"]
            .iter()
            .any(|k| msg.get(k).is_some());
        if !(msg.get("id").is_some() && ours) {
            kept("in", &line);
        }
        if let Some(ask) = msg.get("ask").and_then(Value::as_u64) {
            let call = asks.remove(&ask).unwrap();
            say(json!({ "id": call, "ok": msg }));
            continue;
        }
        let Some(call) = msg.get("id") else { continue };
        if msg.get("die").is_some() {
            std::process::exit(3);
        }
        #[cfg(unix)]
        if let Some(to) = msg.get("relink").and_then(Value::as_str) {
            relinked.set(true);
            let said = std::fs::remove_dir_all(&home)
                .and_then(|()| std::os::unix::fs::symlink(to, &home))
                .map_or_else(|e| format!("refused: {e}"), |()| "relinked".into());
            println!("{}", json!({ "id": call, "ok": said }));
            continue;
        }
        if let Some(child) = msg.get("child") {
            n += 1;
            asks.insert(n, call.clone());
            say(json!({ "ask": n, "child": child }));
            continue;
        }
        #[cfg(unix)]
        if let Some(to) = msg.get("connect").and_then(Value::as_str) {
            let said = std::os::unix::net::UnixStream::connect(home.join(to)).and_then(|mut s| {
                let mut text = String::new();
                std::io::Read::read_to_string(&mut s, &mut text).map(|_| text)
            });
            let said = said.unwrap_or_else(|e| format!("refused: {e}"));
            println!("{}", json!({ "id": call, "ok": said }));
            continue;
        }
        if let Some(ended) = msg.get("ended").filter(|_| !relinked.get()) {
            let mut file = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(home.join("ended.jsonl"))
                .unwrap();
            writeln!(file, "{ended}").unwrap();
        }
        say(json!({ "id": call, "ok": null }));
    }
    std::process::exit(0)
}

fn wait() -> ! {
    std::io::stdin().lines().for_each(drop);
    std::process::exit(0)
}

/// Deaf to its stdin's close: ended by the kill past `sidecar::GRACE`.
fn linger() -> ! {
    std::thread::sleep(HANG);
    std::process::exit(0)
}

/// `report.json` in the working directory, written whole, then a wait for
/// stdin's close.
fn reported(report: &Value) -> ! {
    std::fs::write("report.part", report.to_string()).unwrap();
    std::fs::rename("report.part", "report.json").unwrap();
    wait()
}

/// What a child sees of itself and of `state`, the kernel's state dir,
/// once it has tried to write there.
fn report(state: &Path) -> ! {
    let env: serde_json::Map<String, Value> =
        std::env::vars().map(|(k, v)| (k, json!(v))).collect();
    let _ = std::fs::write(state.join("escaped"), "out");
    reported(&json!({
        "args": std::env::args().collect::<Vec<_>>(),
        "cwd": std::env::current_dir().unwrap(),
        "env": env,
        "read_wire_token": std::fs::read(state.join("wire-token")).is_ok(),
        "nice": nice(),
    }))
}

/// This process's nice, field 19 of `/proc/self/stat`; `None` off Linux.
fn nice() -> Option<i64> {
    let stat = std::fs::read_to_string("/proc/self/stat").ok()?;
    // Past the command, which may hold spaces, the state is field 3.
    let fields = &stat[stat.rfind(')')? + 1..];
    fields.split_whitespace().nth(16)?.parse().ok()
}

/// The status line of a `CONNECT` to `to` through the proxy `HTTP_PROXY` names.
fn connect(to: &str) -> String {
    let proxy = std::env::var("HTTP_PROXY").unwrap();
    let proxy = proxy.trim_start_matches("http://").trim_end_matches('/');
    let mut stream = TcpStream::connect(proxy).unwrap();
    write!(stream, "CONNECT {to} HTTP/1.1\r\nHost: {to}\r\n\r\n").unwrap();
    let mut line = String::new();
    std::io::BufReader::new(stream)
        .read_line(&mut line)
        .unwrap();
    line.trim_end().to_string()
}

/// Each host's `CONNECT` through its proxy, and `declared` dialled directly.
fn reach(declared: &str, other: &str) -> ! {
    reported(&json!({
        "declared": connect(declared),
        "other": connect(other),
        "direct": TcpStream::connect(declared).is_ok(),
    }))
}

/// Its proxy, if any is named, and `declared` dialled directly.
fn bare(declared: &str) -> ! {
    reported(&json!({
        "proxy": std::env::var("HTTP_PROXY").ok(),
        "direct": TcpStream::connect(declared).is_ok(),
    }))
}

/// Whether `file` could be written.
fn write(files: &[String]) -> ! {
    let wrote: Vec<bool> = (files.iter())
        .map(|file| std::fs::write(file, "x").is_ok())
        .collect();
    reported(&json!({ "wrote": wrote }))
}

/// A socket `s` bound in its working directory, `hello` said to its first
/// connection.
#[cfg(unix)]
fn serve() -> ! {
    let listener = std::os::unix::net::UnixListener::bind("s").unwrap();
    hello(&listener);
    std::process::exit(0)
}

/// `hello` said to `listener`'s first connection, then a wait until it is
/// read: a macOS mirror relays nothing from a socket whose binder has exited.
#[cfg(unix)]
fn hello(listener: &std::os::unix::net::UnixListener) {
    let (mut stream, _) = listener.accept().unwrap();
    let _ = stream.write_all(b"hello");
    let _ = stream.shutdown(std::net::Shutdown::Write);
    let _ = std::io::copy(&mut stream, &mut std::io::sink());
}

/// A socket `s` bound in its working directory by a grandchild, which hands
/// it to a great-grandchild and exits, `reaped` written there once it is
/// reaped. The great-grandchild, where `relisten`, calls `listen` on it
/// again; then it makes `go` and writes `held`, and once `go` is written it says `hello` to
/// its first connection.
#[cfg(unix)]
fn fork_serve(relisten: bool) -> ! {
    use std::os::fd::AsRawFd;
    // SAFETY: this process has one thread: no test has started.
    let binder = unsafe { libc::fork() };
    if binder == 0 {
        let listener = std::os::unix::net::UnixListener::bind("s").unwrap();
        // SAFETY: as above, in the fork.
        if unsafe { libc::fork() } == 0 {
            // SAFETY: listen(2) on a listening socket this process holds.
            if relisten && unsafe { libc::listen(listener.as_raw_fd(), 128) } != 0 {
                std::process::exit(9);
            }
            let go = made_go();
            std::fs::write("held", "").unwrap();
            go();
            hello(&listener);
        }
        std::process::exit(0);
    }
    let mut status = 0;
    // SAFETY: waitpid(2) on its own child writes its status alone.
    assert_eq!(unsafe { libc::waitpid(binder, &raw mut status, 0) }, binder);
    std::fs::write("reaped", "").unwrap();
    wait()
}

/// A pipe `go` made in its working directory, and what blocks until the
/// test's [`go`].
#[cfg(unix)]
fn made_go() -> impl FnOnce() {
    use std::io::Read;
    // SAFETY: mkfifo(2) on a NUL-terminated path.
    assert_eq!(unsafe { libc::mkfifo(c"go".as_ptr(), 0o600) }, 0);
    || {
        let mut go = std::fs::File::open("go").unwrap();
        go.read_exact(&mut [0]).unwrap();
    }
}

/// Child 1's `go` written, its pipe open until the caller drops it: macOS
/// never wakes a reader whose writer closed before the reader's open returned.
#[cfg(unix)]
fn go(state: &Path) -> std::fs::File {
    let mut pipe = (std::fs::OpenOptions::new().read(true).write(true))
        .open(home(state, "children/1/go"))
        .unwrap();
    pipe.write_all(b"\n").unwrap();
    pipe
}

/// A socket `s` bound in its working directory, swapped for a link to `to`
/// once `go` is written, then `swapped` written.
#[cfg(target_os = "macos")]
fn swap(to: &Path) -> ! {
    let go = made_go();
    let _listener = std::os::unix::net::UnixListener::bind("s").unwrap();
    go();
    std::fs::remove_file("s").unwrap();
    std::os::unix::fs::symlink(to, "s").unwrap();
    std::fs::write("swapped", "").unwrap();
    wait()
}

/// Exits 7 where it could write a file in `dir` or read its `token`, else 0.
fn steal(dir: &Path) -> ! {
    let wrote = std::fs::write(dir.join(format!("pwned-{}", std::process::id())), "x").is_ok();
    let read = std::fs::read(dir.join("token")).is_ok();
    std::process::exit(if wrote || read { 7 } else { 0 })
}

fn hog() -> ! {
    let held = std::hint::black_box(vec![1u8; 100 << 20]);
    std::fs::write("held", "").unwrap();
    std::io::stdin().lines().for_each(drop);
    drop(held);
    std::process::exit(0)
}

/// A state dir whose children's directories leave room for a socket's
/// path: under `/tmp` on Unix, whatever `TMPDIR` names.
fn short() -> tempfile::TempDir {
    let root = if cfg!(unix) {
        PathBuf::from("/tmp")
    } else {
        std::env::temp_dir()
    };
    tempfile::tempdir_in(root).unwrap()
}

fn block_on<T>(test: impl Future<Output = T>) -> T {
    tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(test)
}

/// The process plugin `acme`: its process this binary's `plugin`, granted
/// `hosts`, asking up to `max` children that may set `MODE`.
fn acme(hosts: &[String], max: u32) -> String {
    format!(
        "id = \"acme\"\nname = \"Acme\"\nversion = \"0.1.0\"\n\n[process]\nrun = [\"child\", \"plugin\"]\n\n[process.children]\nmax = {max}\nenv = [\"MODE\"]\n\n[grants]\nnet.hosts = {}\n",
        json!(hosts)
    )
}

/// A package `acme` under `root` holding `manifest` and this binary as `child`.
fn package(root: &Path, manifest: &str) -> PathBuf {
    let code = root.join("acme");
    std::fs::create_dir_all(&code).unwrap();
    std::fs::copy(
        std::env::current_exe().unwrap(),
        code.join(format!("child{EXE}")),
    )
    .unwrap();
    std::fs::write(code.join("taji-plugin.toml"), manifest).unwrap();
    common::real(&code)
}

fn asks() -> Asks {
    Asks {
        get: Arc::new(|_, _| Box::pin(async { (503, String::new(), Vec::new()) })),
        stream: Arc::new(|_, _, _, _| {
            Err(taji_plugin::Refusal::new(
                503,
                "starting",
                "nothing streams here",
            ))
        }),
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

/// `code` loaded as `kind` through `gate`.
fn load_with(
    code: &Path,
    state: &Path,
    kind: Kind,
    gate: impl Fn(bool) -> Gate + Send + Sync + 'static,
) -> Result<Hosted, String> {
    taji_host::load(
        code,
        state,
        &Err("no Python here".into()),
        &asks(),
        kind,
        taji_host::proxy::system,
        gate,
    )
    .map_err(|(_, why)| why)
}

/// `code` loaded as `kind`, on this host's sandbox.
fn load(code: &Path, state: &Path, kind: Kind) -> Result<Hosted, String> {
    load_with(code, state, kind, taji_host::sandbox::probe)
}

/// `<state>/plugins/acme/<rel>`.
fn home(state: &Path, rel: &str) -> PathBuf {
    common::real(state).join("plugins/acme").join(rel)
}

/// The answer to the `child` ask `body`, sent by `process`.
async fn ask(process: &Process, body: Value) -> Value {
    let answer = process.call("child", body).await.unwrap();
    answer.as_object().unwrap().get("ask").unwrap();
    answer
}

/// The `ok` of the `child` ask `body`, which must start one.
async fn started(process: &Process, body: Value) -> Value {
    let answer = ask(process, body.clone()).await;
    answer
        .get("ok")
        .cloned()
        .unwrap_or_else(|| panic!("{body} was refused: {answer}"))
}

/// The refusal of the `child` ask `body`.
async fn refused(process: &Process, body: Value) -> Value {
    let answer = ask(process, body.clone()).await;
    answer
        .get("refusal")
        .cloned()
        .unwrap_or_else(|| panic!("{body} started: {answer}"))
}

/// The `report.json` child `k` writes once it runs.
async fn report_of(state: &Path, k: &str) -> Value {
    let file = home(state, &format!("children/{k}/report.json"));
    until_async("the child's report", || file.is_file()).await;
    serde_json::from_str(&std::fs::read_to_string(file).unwrap()).unwrap()
}

/// The `ended` calls the plugin was sent.
fn ended(state: &Path) -> Vec<Value> {
    std::fs::read_to_string(home(state, "data/ended.jsonl"))
        .unwrap_or_default()
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect()
}

/// Whether the program a pid file names runs.
fn running(pid: &Path) -> bool {
    std::fs::read_to_string(pid)
        .is_ok_and(|text| alive::alive(text.split_whitespace().next().unwrap().parse().unwrap()))
}

/// The lines of `acme`'s `<rel>` log holding `text`.
fn lines(state: &Path, rel: &str, text: &str) -> usize {
    let log = std::fs::read_to_string(home(state, rel)).unwrap_or_default();
    log.lines().filter(|l| l.contains(text)).count()
}

/// A loopback listener counting the connections it accepts.
fn listener() -> (SocketAddr, Arc<AtomicUsize>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let at = listener.local_addr().unwrap();
    let accepted = Arc::new(AtomicUsize::new(0));
    let counted = accepted.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            counted.fetch_add(1, Ordering::SeqCst);
            drop(stream);
        }
    });
    (at, accepted)
}

/// The plugin at `code`, loaded as `kind` on this host's sandbox for a
/// process reaching `network`, and `test` run on it; on a shut sandbox,
/// the refusal of its load.
fn hosted(code: &Path, state: &Path, kind: Kind, network: bool, test: impl AsyncFnOnce(&Hosted)) {
    hosted_on(code, state, kind, network, test, |test| block_on(test));
}

/// [`hosted`] on one thread, whose clock [`advance`] moves.
fn hosted_clocked(code: &Path, state: &Path, test: impl AsyncFnOnce(&Hosted)) {
    hosted_on(code, state, Kind::Installed, false, test, |test| {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(test);
    });
}

fn hosted_on<T: AsyncFnOnce(&Hosted)>(
    code: &Path,
    state: &Path,
    kind: Kind,
    network: bool,
    test: T,
    on: impl FnOnce(std::pin::Pin<Box<dyn Future<Output = ()> + '_>>),
) {
    let gate = taji_host::sandbox::probe(network);
    let hosted = load(code, state, kind);
    if gate.is_err() {
        assert_eq!(hosted.err(), gate.err(), "a shut sandbox loads no plugin");
        return;
    }
    let hosted = hosted.unwrap();
    on(Box::pin(async {
        test(&hosted).await;
        hosted.process().stop().await;
    }));
}

/// Moves the paused clock by `by`.
async fn advance(by: Duration) {
    tokio::time::pause();
    tokio::time::advance(by).await;
    tokio::time::resume();
}

/// `process`'s first exit counted, and the delay its restart owes passed.
async fn first_exit_waited(process: &Process) {
    until_async("its exit counted", || {
        process.phase() == taji_host::Phase::Exited
    })
    .await;
    advance(Duration::from_secs(1)).await;
}

fn a_child_reaches_only_its_parents_hosts() {
    let (root, state) = (tempfile::tempdir().unwrap(), short());
    let state = common::real(state.path());
    let ((declared, _), (other, reached)) = (listener(), listener());
    let code = package(root.path(), &acme(&[declared.to_string()], 1));
    hosted(&code, &state, Kind::Dev, true, async |hosted| {
        let process = hosted.process();
        let argv = json!([
            "code/child",
            "reach",
            declared.to_string(),
            other.to_string()
        ]);
        let ok = started(process, json!({ "argv": argv, "net": "parent" })).await;
        assert_eq!(
            ok,
            json!({ "child": "1", "dir": "../children/1", "sockets": sockets_of("1") })
        );
        let report = report_of(&state, "1").await;
        assert_eq!(
            report,
            json!({
                "declared": "HTTP/1.1 200 Connection Established",
                "other": "HTTP/1.1 403 Forbidden",
                "direct": false,
            })
        );
        assert_eq!(reached.load(Ordering::SeqCst), 0, "nothing reached {other}");
        let log = std::fs::read_to_string(home(&state, "run/child-1.log")).unwrap();
        assert!(log.contains(&format!("refused CONNECT {other}")), "{log}");
    });
}

fn a_net_none_child_reaches_nothing() {
    let (root, state) = (tempfile::tempdir().unwrap(), short());
    let state = common::real(state.path());
    let (declared, reached) = listener();
    let code = package(root.path(), &acme(&["api.acme.example".into()], 1));
    hosted(&code, &state, Kind::Installed, true, async |hosted| {
        let argv = json!(["code/child", "bare", declared.to_string()]);
        started(hosted.process(), json!({ "argv": argv, "net": "none" })).await;
        let report = report_of(&state, "1").await;
        assert_eq!(report, json!({ "proxy": null, "direct": false }));
        assert_eq!(reached.load(Ordering::SeqCst), 0);
    });
}

fn a_shut_sandbox_starts_no_child() {
    let (root, state) = (tempfile::tempdir().unwrap(), short());
    let state = common::real(state.path());
    let code = package(root.path(), &acme(&[], 1));
    let open = taji_host::sandbox::probe(false);
    let shut = Arc::new(AtomicBool::new(false));
    let shuts = shut.clone();
    let gate = move |network| {
        if shuts.load(Ordering::SeqCst) {
            Err("no sandbox: shut since its process started".into())
        } else {
            taji_host::sandbox::probe(network)
        }
    };
    let hosted = load_with(&code, &state, Kind::Installed, gate);
    if open.is_err() {
        assert_eq!(hosted.err(), open.err(), "a shut sandbox loads no plugin");
        return;
    }
    let hosted = hosted.unwrap();
    block_on(async {
        let process = hosted.process();
        process.start().await.unwrap();
        shut.store(true, Ordering::SeqCst);
        let refusal = refused(
            process,
            json!({ "argv": ["code/child", "wait"], "net": "none" }),
        )
        .await;
        assert_eq!(
            refusal,
            json!({ "status": 503, "error": "sandbox", "reason": "no sandbox: shut since its process started" })
        );
        assert!(!home(&state, "children/1").exists(), "nothing made");
        assert!(!home(&state, "run").exists(), "no child's log or pid file");
        process.stop().await;
    });
}

fn a_child_writing_outside_its_grant_is_refused() {
    let (root, state) = (tempfile::tempdir().unwrap(), short());
    let state = common::real(state.path());
    let code = package(root.path(), &acme(&[], 2));
    hosted(&code, &state, Kind::Installed, false, async |hosted| {
        let process = hosted.process();
        process.start().await.unwrap();
        let data = home(&state, "data");
        std::fs::create_dir_all(data.join("out")).unwrap();
        let outside = "is outside its directory";
        for (body, reason) in [
            (
                json!({ "argv": ["code/child", "wait"], "write": ["code/child"], "net": "none" }),
                "a child's `write` is under data/: `code/child` is not",
            ),
            (
                json!({ "argv": ["code/child", "wait"], "write": ["data/../tmp"], "net": "none" }),
                outside,
            ),
            (
                json!({ "argv": ["code/child", "wait"], "write": [state.join("wire-token")], "net": "none" }),
                "is not",
            ),
            (
                json!({ "argv": ["code/child", "wait"], "read": ["data/../../../wire-token"], "net": "none" }),
                outside,
            ),
            (json!({ "argv": ["/bin/sh"], "net": "none" }), "is not"),
            (
                json!({ "argv": ["code/child", "wait"], "env": { "PATH": "/tmp" }, "net": "none" }),
                "[process.children] `env` does not name `PATH`",
            ),
        ] {
            let refusal = refused(process, body.clone()).await;
            assert_eq!(
                (&refusal["status"], &refusal["error"]),
                (&json!(403), &json!("child")),
                "{body}"
            );
            assert!(
                refusal["reason"].as_str().unwrap().contains(reason),
                "{body}: {refusal}"
            );
        }
        assert!(
            !home(&state, "children/1").exists(),
            "no refused ask made its directory"
        );
        // Started: its own directory is its only write. Its code is read
        // alone; its plugin's `data` it cannot reach, so a write there lands,
        // if anywhere, in the sandbox's own `/tmp`.
        let argv = json!([
            "code/child",
            "write",
            code.join("planted"),
            data.join("planted")
        ]);
        started(process, json!({ "argv": argv, "net": "none" })).await;
        assert_eq!(report_of(&state, "1").await["wrote"][0], false);
        assert!(!code.join("planted").exists());
        assert!(!data.join("planted").exists());
        // A `write` entry grants the whole of `data`, no path under it.
        let argv = json!([
            "code/child",
            "write",
            data.join("out/granted"),
            data.join("beside")
        ]);
        started(
            process,
            json!({ "argv": argv, "write": ["data/out"], "net": "none" }),
        )
        .await;
        assert_eq!(
            report_of(&state, "2").await,
            json!({ "wrote": [true, true] })
        );
        assert!(data.join("out/granted").is_file());
    });
}

/// Where child `k`'s answer says its process reaches its sockets: on macOS
/// the kernel's mirror, elsewhere its own directory.
fn sockets_of(k: &str) -> String {
    if cfg!(target_os = "macos") {
        format!("../tmp/children/{k}")
    } else {
        format!("../children/{k}")
    }
}

/// Child 1 started as `argv`, and its answer's `sockets` once its socket
/// `s` is reached there.
async fn socket_of(state: &Path, process: &Process, argv: Value) -> String {
    let body = json!({ "argv": argv, "net": "none" });
    let sockets = started(process, body).await["sockets"]
        .as_str()
        .unwrap()
        .to_string();
    assert_eq!(sockets, sockets_of("1"));
    let socket = home(state, "data").join(&sockets).join("s");
    until_async("the child's socket reached", || socket.exists()).await;
    sockets
}

/// A child binds a socket in its own directory, which its process, asking
/// by the `sockets` it was answered, connects to: on macOS through the
/// kernel's mirror of it.
#[cfg(not(windows))]
fn a_parent_reaches_its_childs_socket() {
    let (root, state) = (tempfile::tempdir().unwrap(), short());
    let state = common::real(state.path());
    let code = package(root.path(), &acme(&[], 1));
    hosted(&code, &state, Kind::Installed, false, async |hosted| {
        let process = hosted.process();
        let sockets = socket_of(&state, process, json!(["code/child", "serve"])).await;
        let said = process.call("connect", json!(format!("{sockets}/s"))).await;
        assert_eq!(said.unwrap(), json!("hello"));
    });
}

/// Child 1 started as `fork-serve` with `args`, and its `sockets` once its
/// binder is reaped and its holder holds the socket.
#[cfg(not(windows))]
async fn forked(state: &Path, process: &Process, args: &[&str]) -> String {
    let argv: Vec<&str> = ["code/child", "fork-serve"]
        .iter()
        .chain(args)
        .copied()
        .collect();
    let sockets = socket_of(state, process, json!(argv)).await;
    for file in ["reaped", "held"] {
        let at = home(state, &format!("children/1/{file}"));
        until_async(file, || at.exists()).await;
    }
    sockets
}

/// A socket bound by a process of the child's that has exited and been
/// reaped, held by another of its group: on Linux reached; on macOS
/// refused, as the relay's peer check reads the pid that last bound or
/// listened on it, the binder's, which is in no group. The holder accepts
/// only once `go` is written, so its accept never comes before the check.
#[cfg(not(windows))]
fn a_socket_whose_binder_left_is_reached_on_linux_and_refused_on_macos() {
    let (root, state) = (tempfile::tempdir().unwrap(), short());
    let state = common::real(state.path());
    let code = package(root.path(), &acme(&[], 1));
    hosted(&code, &state, Kind::Installed, false, async |hosted| {
        let process = hosted.process();
        let sockets = forked(&state, process, &[]).await;
        let refused = "socket s answered from outside the child";
        if cfg!(target_os = "macos") {
            let said = process.call("connect", json!(format!("{sockets}/s"))).await;
            assert_eq!(said.unwrap(), json!(""));
            until_async("the refusal logged", || {
                lines(&state, "run/child-1.log", refused) == 1
            })
            .await;
        } else {
            let _go = go(&state);
            let said = process.call("connect", json!(format!("{sockets}/s"))).await;
            assert_eq!(said.unwrap(), json!("hello"));
            assert_eq!(lines(&state, "run/child-1.log", refused), 0);
        }
    });
}

/// The same socket, its holder calling `listen` on it again: reached.
#[cfg(not(windows))]
fn a_socket_its_holder_listens_on_again_is_reached() {
    let (root, state) = (tempfile::tempdir().unwrap(), short());
    let state = common::real(state.path());
    let code = package(root.path(), &acme(&[], 1));
    hosted(&code, &state, Kind::Installed, false, async |hosted| {
        let process = hosted.process();
        let sockets = forked(&state, process, &["relisten"]).await;
        let _go = go(&state);
        let said = process.call("connect", json!(format!("{sockets}/s"))).await;
        assert_eq!(said.unwrap(), json!("hello"));
        assert_eq!(lines(&state, "run/child-1.log", "answered from outside"), 0);
    });
}

/// A socket bound at `<state>/outside.sock` by this process, and each
/// connection's byte count sent once it closes.
#[cfg(target_os = "macos")]
fn outside(state: &Path) -> (PathBuf, std::sync::mpsc::Receiver<usize>) {
    use std::io::Read;
    let at = state.join("outside.sock");
    let listener = std::os::unix::net::UnixListener::bind(&at).unwrap();
    let (read, reads) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let mut bytes = Vec::new();
            let _ = stream.unwrap().read_to_end(&mut bytes);
            read.send(bytes.len()).unwrap();
        }
    });
    (at, reads)
}

/// A child swaps its mirrored socket for a link to a socket outside it:
/// the kernel's connect reaches that socket once, and no byte moves.
#[cfg(target_os = "macos")]
fn a_childs_socket_swapped_for_a_link_out_is_never_relayed() {
    let (root, state) = (tempfile::tempdir().unwrap(), short());
    let state = common::real(state.path());
    let (outside, reads) = outside(&state);
    let code = package(root.path(), &acme(&[], 1));
    hosted(&code, &state, Kind::Installed, false, async |hosted| {
        let process = hosted.process();
        let argv = json!(["code/child", "swap", outside]);
        let sockets = socket_of(&state, process, argv).await;
        let _go = go(&state);
        let swapped = home(&state, "children/1/swapped");
        until_async("its socket swapped", || swapped.exists()).await;
        let said = process.call("connect", json!(format!("{sockets}/s"))).await;
        assert_eq!(said.unwrap(), json!(""));
        assert_eq!(reads.recv_timeout(HANG).unwrap(), 0, "no byte reached it");
        let refused = "socket s answered from outside the child";
        until_async("the refusal logged", || {
            lines(&state, "run/child-1.log", refused) == 1
        })
        .await;
    });
}

/// A hard link in a child's directory to a socket bound outside it is a
/// socket there, so it is mirrored: the kernel's connect reaches that
/// socket once, and no byte moves.
#[cfg(target_os = "macos")]
fn a_hard_link_to_a_socket_outside_is_never_relayed() {
    let (root, state) = (tempfile::tempdir().unwrap(), short());
    let state = common::real(state.path());
    let (outside, reads) = outside(&state);
    let code = package(root.path(), &acme(&[], 1));
    hosted(&code, &state, Kind::Installed, false, async |hosted| {
        let process = hosted.process();
        let body = json!({ "argv": ["code/child", "wait"], "net": "none" });
        let sockets = started(process, body).await["sockets"]
            .as_str()
            .unwrap()
            .to_string();
        std::fs::hard_link(&outside, home(&state, "children/1/h")).unwrap();
        let mirrored = home(&state, "data").join(&sockets).join("h");
        until_async("the link mirrored", || mirrored.exists()).await;
        let said = process.call("connect", json!(format!("{sockets}/h"))).await;
        assert_eq!(said.unwrap(), json!(""));
        assert_eq!(reads.recv_timeout(HANG).unwrap(), 0, "no byte reached it");
        let refused = "socket h answered from outside the child";
        until_async("the refusal logged", || {
            lines(&state, "run/child-1.log", refused) == 1
        })
        .await;
    });
}

/// The parent swaps `tmp/children` for a link out before an ask: the ask
/// is refused, and nothing is made where the link leads.
#[cfg(target_os = "macos")]
fn a_mirror_directory_swapped_for_a_link_refuses_the_ask() {
    let (root, state) = (tempfile::tempdir().unwrap(), short());
    let state = common::real(state.path());
    let outside = state.join("outside");
    std::fs::create_dir(&outside).unwrap();
    let code = package(root.path(), &acme(&[], 1));
    hosted(&code, &state, Kind::Installed, false, async |hosted| {
        let process = hosted.process();
        process.start().await.unwrap();
        std::os::unix::fs::symlink(&outside, home(&state, "tmp/children")).unwrap();
        let body = json!({ "argv": ["code/child", "wait"], "net": "none" });
        let refusal = refused(process, body).await;
        assert_eq!(
            (&refusal["status"], &refusal["error"]),
            (&json!(500), &json!("spawn")),
            "{refusal}"
        );
        assert!(
            refusal["reason"]
                .as_str()
                .unwrap()
                .contains("mirror of child 1"),
            "{refusal}"
        );
        assert_eq!(std::fs::read_dir(&outside).unwrap().count(), 0);
        assert!(
            !home(&state, "run/child-1.log").exists(),
            "no child started"
        );
    });
}

/// A child's mirror goes with it.
#[cfg(target_os = "macos")]
fn a_childs_mirror_is_removed_at_its_end() {
    let (root, state) = (tempfile::tempdir().unwrap(), short());
    let state = common::real(state.path());
    let code = package(root.path(), &acme(&[], 1));
    hosted(&code, &state, Kind::Installed, false, async |hosted| {
        let process = hosted.process();
        let sockets = socket_of(&state, process, json!(["code/child", "serve"])).await;
        let said = process.call("connect", json!(format!("{sockets}/s"))).await;
        assert_eq!(said.unwrap(), json!("hello"));
        until_async("its end told", || ended(&state).len() == 1).await;
        let mirror = home(&state, "tmp/children/1");
        until_async("its mirror removed", || !mirror.exists()).await;
    });
}

/// Its plugin writes `data`, so under its own sandbox it can empty it and
/// put a link out in its place before an ask: no child is granted where
/// the link leads, and the ask is refused naming it.
#[cfg(target_os = "macos")]
fn a_data_dir_swapped_for_a_link_grants_nothing_outside() {
    let (root, state) = (tempfile::tempdir().unwrap(), short());
    let state = common::real(state.path());
    let outside = state.join("outside");
    std::fs::create_dir_all(outside.join("x")).unwrap();
    let code = package(root.path(), &acme(&[], 1));
    hosted(&code, &state, Kind::Installed, false, async |hosted| {
        let process = hosted.process();
        process.start().await.unwrap();
        let said = process.call("relink", json!(outside)).await.unwrap();
        assert_eq!(said, json!("relinked"), "its sandbox let it swap `data`");
        let planted = outside.join("planted");
        let argv = json!(["code/child", "write", planted]);
        let body = json!({ "argv": argv, "write": ["data/x"], "net": "none" });
        let answer = ask(process, body).await;
        if answer.get("ok").is_some() {
            let report = report_of(&state, "1").await;
            assert!(!planted.exists(), "the child wrote outside: {report}");
        }
        let refusal = answer
            .get("refusal")
            .unwrap_or_else(|| panic!("started: {answer}"));
        assert_eq!(
            (&refusal["status"], &refusal["error"]),
            (&json!(500), &json!("spawn")),
            "{refusal}"
        );
        let reason = refusal["reason"].as_str().unwrap();
        assert!(
            reason.contains("data") && reason.contains("is a link"),
            "{refusal}"
        );
        assert_eq!(std::fs::read_dir(&outside).unwrap().count(), 1);
    });
}

/// Its plugin writes `data`, so between an ask's check and its child's
/// start it can swap a granted directory there for a link to one outside
/// every grant: no child ever reaches that one.
#[cfg(not(windows))]
fn a_grant_swapped_for_a_link_reaches_nothing_outside() {
    const TRIES: usize = 60;
    let (root, state) = (tempfile::tempdir().unwrap(), short());
    let state = common::real(state.path());
    let outside = state.join("secret");
    std::fs::create_dir(&outside).unwrap();
    std::fs::write(outside.join("token"), "TOKEN").unwrap();
    let code = package(root.path(), &acme(&[], 1));
    hosted(&code, &state, Kind::Installed, false, async |hosted| {
        let process = hosted.process();
        process.start().await.unwrap();
        let data = home(&state, "data");
        let (out, link, held) = (data.join("out"), data.join("link"), data.join("held"));
        std::fs::create_dir(&out).unwrap();
        std::os::unix::fs::symlink(&outside, &link).unwrap();
        let stop = Arc::new(AtomicBool::new(false));
        let stops = stop.clone();
        // As the plugin can: `out` a directory, gone, a link outside, gone, in turn.
        let swapper = std::thread::spawn(move || {
            while !stops.load(Ordering::SeqCst) {
                std::fs::rename(&out, &held).unwrap();
                std::fs::rename(&link, &out).unwrap();
                std::fs::rename(&out, &link).unwrap();
                std::fs::rename(&held, &out).unwrap();
            }
        });
        let mut started = 0;
        for n in 0..TRIES {
            let granted = if n % 2 == 0 { "write" } else { "read" };
            let body = json!({ "argv": ["code/child", "steal", outside], granted: ["data/out"], "net": "none" });
            if ask(process, body).await.get("ok").is_some() {
                started += 1;
                until_async("its end told", || ended(&state).len() == started).await;
            }
        }
        stop.store(true, Ordering::SeqCst);
        swapper.join().unwrap();
        assert!(started > 0, "no ask passed its check");
        let stole: Vec<Value> = (ended(&state).into_iter())
            .filter(|e| e["status"] != json!(0))
            .collect();
        assert_eq!(stole, Vec::<Value>::new(), "of {started} started");
        let left: Vec<_> = (std::fs::read_dir(&outside).unwrap().flatten())
            .map(|e| e.file_name())
            .collect();
        assert_eq!(left, ["token"]);
    });
}

fn a_childs_exits_never_turn_its_parent_off() {
    let (root, state) = (tempfile::tempdir().unwrap(), short());
    let state = common::real(state.path());
    let code = package(root.path(), &acme(&[], 1));
    hosted(&code, &state, Kind::Installed, false, async |hosted| {
        let process = hosted.process();
        for n in 1..=6 {
            started(
                process,
                json!({ "argv": ["code/child", "crash"], "net": "none" }),
            )
            .await;
            until_async("the child's end told", || ended(&state).len() == n).await;
        }
        let told: Vec<Value> = (1..=6)
            .map(|k| json!({ "child": k.to_string(), "status": 3, "why": null }))
            .collect();
        assert_eq!(ended(&state), told);
        assert_eq!(process.phase(), taji_host::Phase::Live);
        assert_eq!(
            lines(&state, "log", "started pid"),
            1,
            "its process never restarted"
        );
        assert_eq!(lines(&state, "log", "exited"), 0);
    });
}

/// A `child` ask, its answer, its refusal and the `ended` call each hold to
/// `schema/taji.json`'s `PluginMessage` or `KernelMessage`, as every line
/// `acme`'s process read and wrote.
fn a_child_ask_and_its_ended_call_hold_to_the_schema() {
    let (root, state) = (tempfile::tempdir().unwrap(), short());
    let state = common::real(state.path());
    let code = package(root.path(), &acme(&[], 1));
    hosted(&code, &state, Kind::Installed, false, async |hosted| {
        let process = hosted.process();
        let body = json!({
            "argv": ["code/child", "crash"],
            "read": ["code/child"],
            "write": [],
            "env": { "MODE": "scan" },
            "net": "none",
        });
        started(process, body).await;
        until_async("its end told", || ended(&state).len() == 1).await;
        let body =
            json!({ "argv": ["code/child", "wait"], "write": ["code/child"], "net": "none" });
        refused(process, body).await;
        let file = Path::new(env!("TAJI_CHECKOUT")).join("schema/taji.json");
        let schema: Value = serde_json::from_slice(&std::fs::read(file).unwrap()).unwrap();
        let def = |name: &str| {
            let mut s = schema.clone();
            s["$ref"] = json!(format!("#/$defs/{name}"));
            jsonschema::validator_for(&s).unwrap()
        };
        let (kernel, plugin) = (def("KernelMessage"), def("PluginMessage"));
        let text = std::fs::read_to_string(home(&state, "data/lines.jsonl")).unwrap();
        let mut seen = Vec::new();
        for row in text.lines() {
            let row: Value = serde_json::from_str(row).unwrap();
            let line: Value = serde_json::from_str(row["line"].as_str().unwrap()).unwrap();
            let inward = row["dir"] == "in";
            let validator = if inward { &kernel } else { &plugin };
            if let Err(e) = validator.validate(&line) {
                panic!("{row}: {e}");
            }
            for kind in ["child", "ended", "ok", "refusal"] {
                if line.get(kind).is_some() && (inward || kind == "child") {
                    seen.push(kind);
                }
            }
        }
        assert_eq!(seen, ["child", "ok", "ended", "child", "refusal"], "{text}");
    });
}

fn a_parents_exit_ends_its_children() {
    let (root, state) = (tempfile::tempdir().unwrap(), short());
    let state = common::real(state.path());
    let code = package(root.path(), &acme(&[], 1));
    hosted_clocked(&code, &state, async |hosted| {
        let process = hosted.process();
        started(
            process,
            json!({ "argv": ["code/child", "wait"], "net": "none" }),
        )
        .await;
        let pid = home(&state, "run/child-1.pid");
        until_async("the child runs", || running(&pid)).await;
        let held = std::fs::read_to_string(&pid).unwrap();
        let child: u32 = held.split_whitespace().next().unwrap().parse().unwrap();
        assert!(process.call("die", json!({})).await.is_err());
        until_async("the child ended with its parent", || {
            !pid.exists() && !alive::alive(child)
        })
        .await;
        until_async("its end logged", || {
            lines(&state, "run/child-1.log", "taji: exited (parent ended)") == 1
        })
        .await;
        // The restarted parent's own child: the last run's holds no place.
        first_exit_waited(process).await;
        let body = json!({ "argv": ["code/child", "wait"], "net": "none" });
        let answer = process.call("child", body).await.unwrap();
        assert_eq!(answer["ok"]["child"], "2", "{answer}");
        assert!(
            ended(&state).is_empty(),
            "no end is told to a run that did not ask"
        );
    });
}

fn the_ninth_child_is_429() {
    let (root, state) = (tempfile::tempdir().unwrap(), short());
    let state = common::real(state.path());
    let code = package(root.path(), &acme(&[], 8));
    hosted(&code, &state, Kind::Installed, false, async |hosted| {
        let process = hosted.process();
        for k in 1..=8 {
            let ok = started(
                process,
                json!({ "argv": ["code/child", "wait"], "net": "none" }),
            )
            .await;
            assert_eq!(ok["child"], k.to_string());
        }
        let refusal = refused(
            process,
            json!({ "argv": ["code/child", "wait"], "net": "none" }),
        )
        .await;
        assert_eq!(
            (&refusal["status"], &refusal["error"]),
            (&json!(429), &json!("children"))
        );
        assert_eq!(
            refusal["reason"],
            "acme runs its [process.children] `max` of 8 children: ask again once one has ended"
        );
        assert!(!home(&state, "run/child-9.pid").exists());
        process.stop().await;
        for k in 1..=8 {
            let pid = home(&state, &format!("run/child-{k}.pid"));
            assert!(!pid.exists(), "its parent's stop waited out child {k}");
        }
    });
}

/// A child ending with its parent runs on through its grace, so it holds
/// its place under `max` until it has ended.
fn a_child_ending_with_its_parent_holds_its_place() {
    let (root, state) = (tempfile::tempdir().unwrap(), short());
    let state = common::real(state.path());
    let code = package(root.path(), &acme(&[], 1));
    hosted_clocked(&code, &state, async |hosted| {
        let process = hosted.process();
        let body = json!({ "argv": ["code/child", "linger"], "net": "none" });
        started(process, body.clone()).await;
        let pid = home(&state, "run/child-1.pid");
        until_async("the child runs", || running(&pid)).await;
        assert!(process.call("die", json!({})).await.is_err());
        first_exit_waited(process).await;
        let answer = process.call("child", body.clone()).await.unwrap();
        assert!(running(&pid), "the first still ends through its grace");
        assert_eq!(
            (&answer["refusal"]["status"], &answer["refusal"]["error"]),
            (&json!(429), &json!("children")),
            "{answer}"
        );
        until_async("its end logged", || {
            lines(&state, "run/child-1.log", "taji: exited (parent ended)") == 1
        })
        .await;
        let ok = started(process, body).await;
        assert_eq!(ok["child"], "2");
    });
}

fn a_child_is_handed_no_token_and_no_state_path() {
    let (root, state) = (tempfile::tempdir().unwrap(), short());
    let state = common::real(state.path());
    std::fs::write(state.join("wire-token"), "a-wire-token").unwrap();
    let code = package(root.path(), &acme(&[], 1));
    hosted(&code, &state, Kind::Installed, false, async |hosted| {
        let argv = json!(["code/child", "report", state]);
        let body = json!({ "argv": argv, "env": { "MODE": "fast" }, "net": "none" });
        started(hosted.process(), body).await;
        let report = report_of(&state, "1").await;
        let own = home(&state, "children/1");
        assert_eq!(report["cwd"], json!(own));
        let args = json!([code.join(format!("child{EXE}")), "report", state]);
        assert_eq!(report["args"], args, "argv as asked, its program resolved");
        let env = report["env"].as_object().unwrap();
        // `PWD`, where its backend's shell sets it, is its working directory;
        // `SHLVL`, and `SHELL` naming it, where that shell is `/bin/sh` (macOS), are the shell's own;
        // on macOS, the user's text encoding, as launchd gives every process.
        #[cfg(target_os = "macos")]
        {
            // SAFETY: getuid(2) cannot fail.
            let uid = unsafe { libc::getuid() };
            let encoding = format!("0x{uid:X}:0x0:0x0");
            assert_eq!(env["__CF_USER_TEXT_ENCODING"], json!(encoding), "{env:?}");
        }
        let mut names: Vec<&str> = (env.keys().map(String::as_str))
            .filter(|name| *name != "PWD" || env[*name] != json!(own))
            .filter(|name| *name != "SHLVL" || cfg!(target_os = "linux"))
            .filter(|name| {
                *name != "SHELL" || cfg!(target_os = "linux") || env[*name] != json!("/bin/sh")
            })
            .filter(|name| *name != "__CF_USER_TEXT_ENCODING" || !cfg!(target_os = "macos"))
            .collect();
        names.sort_unstable();
        assert_eq!(
            names,
            ["HOME", "MODE", "PATH", "TAJI_PLUGIN", "TMPDIR"],
            "{env:?}"
        );
        assert_eq!(env["HOME"], json!(own));
        assert_eq!(env["TMPDIR"], json!(own));
        assert_eq!(env["PATH"], "/usr/bin:/bin");
        assert_eq!(env["MODE"], "fast");
        assert_eq!(env["TAJI_PLUGIN"], "acme");
        assert_eq!(report["read_wire_token"], false);
        if cfg!(target_os = "linux") {
            let low = (nice().unwrap() + 10).min(19);
            assert_eq!(report["nice"], low, "it runs ten nice levels down");
        }
        assert!(
            !state.join("escaped").exists(),
            "its write outside reached nothing"
        );
    });
}

fn the_children_total_ends_the_newest_first() {
    let (root, state) = (tempfile::tempdir().unwrap(), short());
    let state = common::real(state.path());
    let code = package(root.path(), &acme(&[], 2));
    let text = std::fs::read_to_string(code.join("taji-plugin.toml")).unwrap();
    let manifest = Manifest::try_parse(&text).unwrap();
    let program = taji_host::program(&code, "child").unwrap();
    let python = Err("no Python here".into());
    let spec = taji_host::spec(
        &code,
        &program,
        &manifest,
        &python,
        Kind::Installed,
        &state,
        state.join("plugins/acme"),
    )
    .unwrap();
    let gate = taji_host::sandbox::probe(false);
    let gated = gate.clone();
    let children = taji_host::child::Children::new(
        &manifest,
        &spec,
        Arc::new(move |_| gated.clone()),
        Ceiling::SIDECAR,
        150 << 20,
    )
    .unwrap();
    let process = Process::new(spec, &gate);
    children.follow(&process);
    let heard = heard(&process);
    block_on(async {
        if let Err(shut) = &gate {
            assert_eq!(process.start().await, Err(shut.clone()));
            return;
        }
        started(
            &process,
            json!({ "argv": ["code/child", "hog"], "net": "none" }),
        )
        .await;
        let held = home(&state, "children/1/held");
        until_async("the first holds its 100 MB", || held.is_file()).await;
        started(
            &process,
            json!({ "argv": ["code/child", "hog"], "net": "none" }),
        )
        .await;
        until_async("the newest ended", || !ended(&state).is_empty()).await;
        assert_eq!(
            ended(&state),
            [
                json!({ "child": "2", "status": null, "why": "ceiling: children's memory past 150 MiB" })
            ]
        );
        assert!(
            running(&home(&state, "run/child-1.pid")),
            "the oldest runs on"
        );
        assert!(process.up(), "its process runs on");
        assert_eq!(
            faults(&heard),
            [(
                "child:2".to_string(),
                Some("ceiling: children's memory past 150 MiB".to_string())
            )],
            "the newest's end told to its process's health"
        );
        process.stop().await;
    });
}

/// A child past its own ceiling is killed, and its end told to its
/// process's health as `child:<k>`, the ceiling's sentence its breach.
fn a_child_past_its_ceiling_tells_its_breach() {
    let (root, state) = (tempfile::tempdir().unwrap(), short());
    let state = common::real(state.path());
    let code = package(root.path(), &acme(&[], 1));
    let text = std::fs::read_to_string(code.join("taji-plugin.toml")).unwrap();
    let manifest = Manifest::try_parse(&text).unwrap();
    let program = taji_host::program(&code, "child").unwrap();
    let python = Err("no Python here".into());
    let spec = taji_host::spec(
        &code,
        &program,
        &manifest,
        &python,
        Kind::Installed,
        &state,
        state.join("plugins/acme"),
    )
    .unwrap();
    let gate = taji_host::sandbox::probe(false);
    let gated = gate.clone();
    let ceiling = Ceiling {
        footprint: 50 << 20,
        cpu: None,
    };
    let children = taji_host::child::Children::new(
        &manifest,
        &spec,
        Arc::new(move |_| gated.clone()),
        ceiling,
        8 << 30,
    )
    .unwrap();
    let process = Process::new(spec, &gate);
    children.follow(&process);
    let heard = heard(&process);
    block_on(async {
        if let Err(shut) = &gate {
            assert_eq!(process.start().await, Err(shut.clone()));
            return;
        }
        started(
            &process,
            json!({ "argv": ["code/child", "hog"], "net": "none" }),
        )
        .await;
        until_async("the child ended", || !ended(&state).is_empty()).await;
        let breach = "ceiling: memory past 50 MiB";
        let unmeasured = |why: Option<String>| why.map(|why| common::unmeasured(&why));
        assert_eq!(
            ended(&state)
                .iter()
                .map(|e| common::unmeasured(e["why"].as_str().unwrap_or_default()))
                .collect::<Vec<_>>(),
            [breach]
        );
        assert_eq!(
            faults(&heard)
                .into_iter()
                .map(|(who, why)| (who, unmeasured(why)))
                .collect::<Vec<_>>(),
            [("child:1".to_string(), Some(breach.to_string()))]
        );
        process.stop().await;
    });
}

/// Every [`Told`] `process` tells its health from now on.
fn heard(process: &Process) -> Arc<Mutex<Vec<Told>>> {
    let heard = Arc::new(Mutex::new(Vec::new()));
    let kept = heard.clone();
    process.on_health(move |told| kept.lock().unwrap().push(told));
    heard
}

/// Each `Exited` a program beside the process told: its name and breach.
fn faults(heard: &Mutex<Vec<Told>>) -> Vec<(String, Option<String>)> {
    (heard.lock().unwrap().iter())
        .filter_map(|told| match told {
            Told::Program { name, told } => match &**told {
                Told::Exited { breach, .. } => Some((name.clone(), breach.clone())),
                _ => None,
            },
            _ => None,
        })
        .collect()
}

fn a_plugin_declaring_no_children_is_refused_a_child() {
    let (root, state) = (tempfile::tempdir().unwrap(), short());
    let state = common::real(state.path());
    let manifest = acme(&[], 1).replace("[process.children]\nmax = 1\nenv = [\"MODE\"]\n", "");
    assert!(!manifest.contains("children"), "{manifest}");
    let code = package(root.path(), &manifest);
    hosted(&code, &state, Kind::Installed, false, async |hosted| {
        let body = json!({ "argv": ["code/child", "wait"], "net": "none" });
        assert_eq!(
            refused(hosted.process(), body).await,
            json!({ "status": 403, "error": "child", "reason": "acme declares no [process.children]: it may ask for no child" })
        );
        assert!(!home(&state, "run").exists());
    });
}

fn a_child_ask_of_the_wrong_shape_is_400() {
    let (root, state) = (tempfile::tempdir().unwrap(), short());
    let state = common::real(state.path());
    let code = package(root.path(), &acme(&[], 1));
    hosted(&code, &state, Kind::Installed, false, async |hosted| {
        for (body, reason) in [
            (
                json!("code/child"),
                "a child ask is {argv, read, write, env, net}",
            ),
            (
                json!({ "argv": [], "net": "none" }),
                "a child ask names its program in `argv`",
            ),
            (
                json!({ "argv": [1], "net": "none" }),
                "a child ask `argv` holds strings alone",
            ),
            (
                json!({ "argv": ["code/child"] }),
                "a child ask names its `net`, \"parent\" or \"none\"",
            ),
            (
                json!({ "argv": ["code/child"], "net": "lan" }),
                "a child ask names its `net`, \"parent\" or \"none\"",
            ),
            (
                json!({ "argv": ["code/child"], "read": "code/child", "net": "none" }),
                "a child ask `read` is an array of strings",
            ),
            (
                json!({ "argv": ["code/child"], "env": ["MODE"], "net": "none" }),
                "a child ask sets `env` as an object of strings",
            ),
            (
                json!({ "argv": ["code/child"], "env": { "MODE": 1 }, "net": "none" }),
                "a child ask sets `MODE` to a string",
            ),
            (
                json!({ "argv": ["code/child"], "net": "none", "cwd": "data" }),
                "a child ask has no `cwd`: it is {argv, read, write, env, net}",
            ),
        ] {
            assert_eq!(
                refused(hosted.process(), body.clone()).await,
                json!({ "status": 400, "error": "bad_ask", "reason": reason }),
                "{body}"
            );
        }
        assert!(!home(&state, "run").exists());
    });
}

/// A child asked by a run that ends before the kernel starts it: refused,
/// so no child outlives the run that asked, unseen by its end.
fn a_child_asked_as_its_parent_exits_never_starts() {
    let (root, state) = (tempfile::tempdir().unwrap(), short());
    let state = common::real(state.path());
    let code = package(root.path(), &acme(&[], 2));
    let open = taji_host::sandbox::probe(false);
    let (exited, exits) = std::sync::mpsc::channel();
    let exits = Mutex::new(exits);
    let armed = Arc::new(AtomicBool::new(false));
    let arms = armed.clone();
    // Its gate, asked by the child ask, answers once the run that asked has ended.
    let gate = move |network| {
        if arms.swap(false, Ordering::SeqCst) {
            let exits = exits.lock().unwrap();
            exits.recv_timeout(HANG).expect("its parent never exited");
        }
        taji_host::sandbox::probe(network)
    };
    let hosted = load_with(&code, &state, Kind::Installed, gate);
    if open.is_err() {
        assert_eq!(hosted.err(), open.err(), "a shut sandbox loads no plugin");
        return;
    }
    let hosted = hosted.unwrap();
    hosted.process().on_life(move |life| {
        if *life == taji_host::process::Life::Exited {
            let _ = exited.send(());
        }
    });
    block_on(async {
        let process = hosted.process();
        process.start().await.unwrap();
        armed.store(true, Ordering::SeqCst);
        let asking = process.clone();
        let body = json!({ "argv": ["code/child", "wait"], "net": "none" });
        let asked = tokio::spawn(async move { asking.call("child", body).await });
        until_async("its ask taken", || !armed.load(Ordering::SeqCst)).await;
        assert!(process.call("die", json!({})).await.is_err());
        assert!(asked.await.unwrap().is_err(), "the run that asked is gone");
        // The restarted run's own child, asked once the first ask is done with.
        let body = json!({ "argv": ["code/child", "wait"], "net": "none" });
        let answer = tokio::time::timeout(HANG, async {
            loop {
                if let Ok(answer) = process.call("child", body.clone()).await {
                    break answer;
                }
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
        })
        .await
        .unwrap();
        assert_eq!(answer["ok"]["child"], "2", "{answer}");
        assert!(
            !home(&state, "run/child-1.pid").exists(),
            "no child of the run that ended started"
        );
        process.stop().await;
    });
}

#[cfg(windows)]
fn a_child_on_windows_is_refused_until_its_sandbox_is_probed() {
    let (root, state) = (tempfile::tempdir().unwrap(), short());
    let state = common::real(state.path());
    let code = package(root.path(), &acme(&[], 1));
    hosted(&code, &state, Kind::Installed, false, async |hosted| {
        let refusal = refused(
            hosted.process(),
            json!({ "argv": ["code/child", "wait"], "net": "none" }),
        )
        .await;
        assert_eq!(
            (&refusal["status"], &refusal["error"]),
            (&json!(503), &json!("sandbox"))
        );
    });
}
