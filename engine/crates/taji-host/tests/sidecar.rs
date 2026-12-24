//! A plugin's `[[sidecars]]` rows. A compiled-in plugin's through
//! `taji_host::sidecar::compiled`, against this test binary copied beside a
//! stand-in kernel's directory as `taji-probe`: `echo` writes back each line
//! it reads until its stdin closes; `crash` exits 3; `show` prints its argv,
//! its environment and its working directory, then `end`, and exits when its
//! stdin closes. `chat <state> <beside>` starts a `runtime = "bun"` row and
//! prints the answer, for a test that sets the `PATH` it runs under. A
//! process plugin's through `taji_host::load`, this binary copied into its
//! package as `child`: `plugin` speaks `taji-plugin/1` as its process, and
//! exits 3 on a `die` call; as a sidecar, `report <state>`, `reach <declared>
//! <other>` and `relayed` write what they saw to `report.json` in their
//! working directory and `hog` holds 100 MB, each then waiting for its stdin
//! to close.

use std::io::{BufRead, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use serde_json::{Value, json};
use taji_host::{Asks, Ceiling, Hosted, Kind, Process, Told};
use taji_plugin::Manifest;
use taji_plugin::launch::{Ended, Refused, Run, Sidecar};
use taji_types::testing::until_async;

#[path = "common/alive.rs"]
mod alive;
#[path = "common/arch.rs"]
mod arch;
mod common;

/// The hang guard.
const HANG: Duration = Duration::from_secs(60);

const EXE: &str = std::env::consts::EXE_SUFFIX;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    match args.get(1).map(String::as_str) {
        Some("echo") => echo(),
        Some("crash") => std::process::exit(3),
        Some("show") => show(&args),
        Some("chat") => chat(Path::new(&args[2]), Path::new(&args[3])),
        Some("plugin") => plugin(),
        Some("rude") => rude(),
        #[cfg(unix)]
        Some("linker") => linker(Path::new(&args[2])),
        Some("report") => report(Path::new(&args[2])),
        Some("reach") => reach(&args[2], &args[3]),
        Some("relayed") => relayed(),
        Some("hog") => hog(),
        _ => {}
    }
    let tests: &[(&str, fn())] = &[
        (
            "a_compiled_in_row_runs_the_program_beside_the_kernel",
            a_compiled_in_row_runs_the_program_beside_the_kernel,
        ),
        (
            "a_stop_ends_the_live_run_of_a_compiled_in_row",
            a_stop_ends_the_live_run_of_a_compiled_in_row,
        ),
        (
            "a_missing_program_answers_its_sentence",
            a_missing_program_answers_its_sentence,
        ),
        (
            "a_process_plugins_rows_never_start_beside_the_kernel",
            a_process_plugins_rows_never_start_beside_the_kernel,
        ),
        (
            "a_sidecar_is_handed_no_token_and_only_its_own_paths",
            a_sidecar_is_handed_no_token_and_only_its_own_paths,
        ),
        (
            "off_after_five_answers_refused_off",
            off_after_five_answers_refused_off,
        ),
        (
            "an_off_sidecar_starts_again_on_the_next_asked_start",
            an_off_sidecar_starts_again_on_the_next_asked_start,
        ),
        (
            "a_second_start_ends_the_live_run_with_its_grace_first",
            a_second_start_ends_the_live_run_with_its_grace_first,
        ),
        (
            "starts_at_once_each_end_the_live_run_with_its_grace_first",
            starts_at_once_each_end_the_live_run_with_its_grace_first,
        ),
        (
            "an_exit_read_out_before_its_run_is_let_go_is_counted",
            an_exit_read_out_before_its_run_is_let_go_is_counted,
        ),
        (
            "an_installed_plugins_sidecar_runs_in_the_sandbox",
            an_installed_plugins_sidecar_runs_in_the_sandbox,
        ),
        (
            "a_bundled_plugins_sidecar_runs_in_the_sandbox",
            a_bundled_plugins_sidecar_runs_in_the_sandbox,
        ),
        (
            "a_sandboxed_sidecar_reaches_only_its_plugins_hosts",
            a_sandboxed_sidecar_reaches_only_its_plugins_hosts,
        ),
        (
            "a_sidecar_program_outside_its_package_is_refused",
            a_sidecar_program_outside_its_package_is_refused,
        ),
        (
            "a_signed_in_plugins_sidecar_gets_no_relay",
            a_signed_in_plugins_sidecar_gets_no_relay,
        ),
        (
            "a_sidecars_exits_do_not_count_against_main",
            a_sidecars_exits_do_not_count_against_main,
        ),
        (
            "a_sidecar_ends_when_its_process_exits_unasked",
            a_sidecar_ends_when_its_process_exits_unasked,
        ),
        (
            "an_installed_plugins_sidecar_past_its_ceiling_is_ended",
            an_installed_plugins_sidecar_past_its_ceiling_is_ended,
        ),
        (
            "no_sidecar_starts_for_a_process_with_no_hello",
            no_sidecar_starts_for_a_process_with_no_hello,
        ),
        (
            "a_stop_told_before_its_start_leaves_no_sidecar",
            a_stop_told_before_its_start_leaves_no_sidecar,
        ),
        #[cfg(unix)]
        (
            "a_sidecar_dir_linked_out_of_its_data_is_refused",
            a_sidecar_dir_linked_out_of_its_data_is_refused,
        ),
        #[cfg(not(debug_assertions))]
        (
            "a_release_build_never_runs_a_checkout_source",
            a_release_build_never_runs_a_checkout_source,
        ),
        #[cfg(not(debug_assertions))]
        (
            "a_release_build_never_runs_bun_from_path",
            a_release_build_never_runs_bun_from_path,
        ),
    ];
    common::run(tests);
}

fn echo() -> ! {
    for line in std::io::stdin().lines() {
        println!("{}", line.unwrap());
    }
    std::process::exit(0)
}

fn show(args: &[String]) -> ! {
    for arg in args {
        println!("arg\t{arg}");
    }
    for (name, value) in std::env::vars() {
        println!("env\t{name}={value}");
    }
    println!("cwd\t{}", std::env::current_dir().unwrap().display());
    println!("end");
    std::io::stdin().lines().for_each(drop);
    std::process::exit(0)
}

/// Starts `chat` of the plugin `chat` beside `beside` and prints the answer.
fn chat(state: &Path, beside: &Path) -> ! {
    let launch = taji_host::sidecar::compiled(&manifest(CHAT), state, beside);
    let answer = block_on(async { Sidecar::new("chat", launch).start([]).await.err() });
    println!("{answer:?}");
    std::process::exit(0)
}

const PROBE: &str = r#"[[sidecars]]
name = "probe"
run = ["taji-probe"]
"#;

const CHAT: &str = r#"[[sidecars]]
name = "chat"
run = ["taji-chat.js"]
runtime = "bun"
source = "agent/src/mcp/cli.ts"
"#;

/// The compiled-in plugin `acme` holding `rows`.
fn manifest(rows: &str) -> Manifest {
    Manifest::parse(&format!(
        "id = \"acme\"\nname = \"Acme\"\nversion = \"0.1.0\"\n{rows}"
    ))
}

fn block_on<T>(test: impl Future<Output = T>) -> T {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(test)
}

/// [`block_on`] on a paused clock, which a start's owed delay moves.
fn paused<T>(test: impl Future<Output = T>) -> T {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .start_paused(true)
        .build()
        .unwrap()
        .block_on(test)
}

/// Holds a paused clock still until the answer is dropped, so it moves by
/// [`tokio::time::advance`] alone while a child runs: a blocking task under way
/// keeps tokio from jumping to the next timer. Past [`HANG`] of the wall's time
/// it lets go, and that jump ends each wait.
#[must_use]
fn still() -> std::sync::mpsc::Sender<()> {
    let (hold, held) = std::sync::mpsc::channel();
    tokio::task::spawn_blocking(move || held.recv_timeout(HANG));
    hold
}

/// A stand-in kernel: its state dir, its own directory and `acme`'s launcher.
struct Kernel {
    state: PathBuf,
    beside: PathBuf,
    launch: Arc<taji_host::sidecar::Sidecars>,
    _dirs: [tempfile::TempDir; 2],
}

impl Kernel {
    /// `rows`, this binary beside the kernel as `taji-probe` where `probe`.
    fn new(rows: &str, probe: bool) -> Self {
        let dirs = [tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap()];
        let state = common::real(dirs[0].path());
        let beside = common::real(dirs[1].path());
        if probe {
            let exe = std::env::current_exe().unwrap();
            std::fs::copy(exe, beside.join(format!("taji-probe{EXE}"))).unwrap();
        }
        let launch = taji_host::sidecar::compiled(&manifest(rows), &state, &beside);
        Self {
            state,
            beside,
            launch,
            _dirs: dirs,
        }
    }

    fn probe(&self) -> Sidecar {
        Sidecar::new("probe", self.launch.clone())
    }

    /// `acme`'s `<state>/plugins/acme/run/<file>`.
    fn run(&self, file: &str) -> PathBuf {
        self.state
            .join("plugins")
            .join("acme")
            .join("run")
            .join(file)
    }
}

/// `mode` started on `sidecar`.
async fn start(sidecar: &Sidecar, mode: &str) -> Run {
    sidecar.start([mode.to_string()]).await.unwrap()
}

fn a_compiled_in_row_runs_the_program_beside_the_kernel() {
    let kernel = Kernel::new(PROBE, true);
    block_on(async {
        let mut run = start(&kernel.probe(), "echo").await;
        run.send("hello").await.unwrap();
        assert_eq!(run.line().await.as_deref(), Some("hello"));
        let pid = std::fs::read_to_string(kernel.run("sidecar-probe.pid")).unwrap();
        let pid = pid.split_whitespace().next().unwrap().to_string();
        let log = std::fs::read_to_string(kernel.run("sidecar-probe.log")).unwrap();
        assert!(log.contains(&format!("taji: started pid {pid}")), "{log}");
        let ended = tokio::time::timeout(HANG, run.ending()).await.unwrap();
        assert_eq!(
            ended,
            Ended {
                status: Some(0),
                why: None
            },
            "its stdin closed, it ended itself"
        );
        assert!(!kernel.run("sidecar-probe.pid").exists());
    });
}

fn a_missing_program_answers_its_sentence() {
    let kernel = Kernel::new(PROBE, false);
    let answer = block_on(async { kernel.probe().start([]).await.err() });
    assert_eq!(
        answer,
        Some(Refused::Missing(format!(
            "taji-probe is not beside {}; build it with make sidecar",
            kernel.beside.display()
        )))
    );
}

/// A process plugin's helpers run in its sandbox: a manifest holding
/// `[process]` handed to `compiled` starts nothing unconfined.
fn a_process_plugins_rows_never_start_beside_the_kernel() {
    let kernel = Kernel::new("", true);
    let rows = format!("[process]\nrun = [\"bin/main\"]\n{PROBE}");
    let launch = taji_host::sidecar::compiled(&manifest(&rows), &kernel.state, &kernel.beside);
    let answer = block_on(async { Sidecar::new("probe", launch).start([]).await.err() });
    assert_eq!(
        answer,
        Some(Refused::Missing(
            "acme is a process plugin: its sidecars run in its sandbox, never beside the kernel"
                .into()
        ))
    );
    assert!(!kernel.run("sidecar-probe.pid").exists());
}

/// The environment an unconfined sidecar whose own directory is `own` is
/// handed: its own `HOME` and `TMPDIR` (Windows' five names), `PATH` on
/// Unix, and of this process's environment Windows' two system names and the
/// proxy names alone.
fn exact(own: &Path) -> Vec<String> {
    let text = |p: PathBuf| p.to_string_lossy().into_owned();
    let (home, tmp) = (text(own.join("home")), text(own.join("tmp")));
    let (mut env, kept): (Vec<(&str, String)>, &[&str]) = if cfg!(windows) {
        (
            vec![
                ("USERPROFILE", home.clone()),
                ("APPDATA", home.clone()),
                ("LOCALAPPDATA", home),
                ("TEMP", tmp.clone()),
                ("TMP", tmp),
            ],
            &["SystemRoot", "SystemDrive"],
        )
    } else {
        (
            vec![
                ("HOME", home),
                ("TMPDIR", tmp),
                ("PATH", "/usr/bin:/bin".into()),
            ],
            &[],
        )
    };
    let proxies = [
        "HTTPS_PROXY",
        "HTTP_PROXY",
        "NO_PROXY",
        "https_proxy",
        "http_proxy",
        "no_proxy",
    ];
    for name in kept.iter().chain(&proxies) {
        if let Ok(value) = std::env::var(name) {
            env.push((name, value));
        }
    }
    let mut env: Vec<String> = env.into_iter().map(|(k, v)| format!("{k}={v}")).collect();
    env.sort();
    env
}

fn a_sidecar_is_handed_no_token_and_only_its_own_paths() {
    let kernel = Kernel::new(PROBE, true);
    std::fs::write(kernel.state.join("wire-token"), "a-wire-token").unwrap();
    let data = kernel.state.join("tailscale");
    let own = kernel.run("sidecar-probe");
    let shown = block_on(async {
        let args = [
            "show".to_string(),
            "--dir".into(),
            data.display().to_string(),
        ];
        let mut run = kernel.probe().start(args).await.unwrap();
        let mut shown = Vec::new();
        while let Some(line) = run.line().await {
            if line == "end" {
                break;
            }
            shown.push(line);
        }
        tokio::time::timeout(HANG, run.ending()).await.unwrap();
        shown
    });
    let of = |kind: &str| -> Vec<String> {
        (shown.iter())
            .filter_map(|line| line.strip_prefix(&format!("{kind}\t")))
            .map(String::from)
            .collect()
    };
    let program = kernel.beside.join(format!("taji-probe{EXE}"));
    assert_eq!(
        of("arg"),
        [
            program.display().to_string(),
            "show".into(),
            "--dir".into(),
            data.display().to_string()
        ],
        "the plugin's arguments alone follow its program"
    );
    // CoreFoundation sets `__CF_USER_TEXT_ENCODING` in a macOS process started without it.
    let mut env: Vec<String> = (of("env").into_iter())
        .filter(|e| !e.starts_with("__CF_USER_TEXT_ENCODING=") || !cfg!(target_os = "macos"))
        .collect();
    env.sort();
    let mut expected = exact(&own);
    // Not the allowlist's: Windows on Arm sets it in every process.
    expected.extend(arch::here().map(|arch| format!("PROCESSOR_ARCHITECTURE={arch}")));
    expected.sort();
    assert_eq!(env, expected);
    assert_eq!(of("cwd"), [own.display().to_string()]);
    let state = kernel.state.display().to_string();
    let allowed = [kernel.state.join("tailscale"), own];
    let values = env.iter().filter_map(|e| e.split_once('=')).map(|(_, v)| v);
    for value in of("arg").iter().map(String::as_str).chain(values) {
        assert!(!value.contains("a-wire-token"), "{value}");
        assert!(
            !value.contains(&state) || allowed.iter().any(|a| Path::new(value).starts_with(a)),
            "{value} names the state dir outside the tailscale and sidecar's own directories"
        );
    }
}

/// A row that exits five times in a row, each start waiting out the delay
/// the last exit owes.
async fn five_exits(probe: &Sidecar) {
    for _ in 0..5 {
        let mut run = start(probe, "crash").await;
        assert_eq!(
            run.exited().await,
            Ended {
                status: Some(3),
                why: None
            }
        );
    }
}

fn off_after_five_answers_refused_off() {
    let kernel = Kernel::new(PROBE, true);
    let told = Arc::new(std::sync::Mutex::new(Vec::new()));
    let kept = told.clone();
    kernel
        .launch
        .on_health(move |t| kept.lock().unwrap().push(t));
    paused(async {
        let probe = kernel.probe();
        let at = tokio::time::Instant::now();
        five_exits(&probe).await;
        assert_eq!(at.elapsed(), Duration::from_secs(1 + 2 + 4 + 8));
        let off = Told::Off("its 5th exit in 10 minutes, until you start it again".into());
        let off = Told::Program {
            name: "sidecar:probe".into(),
            told: Box::new(off),
        };
        assert!(
            told.lock().unwrap().contains(&off),
            "health is told the remedy"
        );
        assert_eq!(
            probe.start(["crash".to_string()]).await.err(),
            Some(Refused::Off(
                "probe is off after its 5th exit in 10 minutes, until you start it again".into()
            ))
        );
        tokio::time::advance(Duration::from_secs(3600)).await;
        assert!(matches!(
            probe.start(["crash".to_string()]).await,
            Err(Refused::Off(_))
        ));
    });
}

fn an_off_sidecar_starts_again_on_the_next_asked_start() {
    let kernel = Kernel::new(PROBE, true);
    paused(async {
        let probe = kernel.probe();
        five_exits(&probe).await;
        probe.anew();
        let at = tokio::time::Instant::now();
        let mut run = start(&probe, "crash").await;
        assert_eq!(at.elapsed(), Duration::ZERO, "no delay is owed either");
        assert_eq!(run.exited().await.status, Some(3));
    });
}

/// The quit's stop ends a compiled-in plugin's live run with its grace, and
/// returns once it has ended.
fn a_stop_ends_the_live_run_of_a_compiled_in_row() {
    let kernel = Kernel::new(PROBE, true);
    block_on(async {
        let mut run = start(&kernel.probe(), "echo").await;
        tokio::time::timeout(HANG, kernel.launch.stop())
            .await
            .unwrap();
        assert!(
            !kernel.run("sidecar-probe.pid").exists(),
            "the stop waited out its run"
        );
        let ended = tokio::time::timeout(HANG, run.exited()).await.unwrap();
        assert_eq!(ended.status, Some(0), "its stdin closed, it ended itself");
    });
}

fn a_second_start_ends_the_live_run_with_its_grace_first() {
    let kernel = Kernel::new(PROBE, true);
    block_on(async {
        let probe = kernel.probe();
        let mut first = start(&probe, "echo").await;
        let mut second = tokio::time::timeout(HANG, start(&probe, "echo"))
            .await
            .unwrap();
        assert_eq!(
            tokio::time::timeout(HANG, first.exited()).await.unwrap(),
            Ended {
                status: Some(0),
                why: None
            },
            "its stdin closed, the first ended itself before the second started"
        );
        second.send("again").await.unwrap();
        assert_eq!(second.line().await.as_deref(), Some("again"));
        let ended = tokio::time::timeout(HANG, second.ending()).await.unwrap();
        assert_eq!(ended.status, Some(0));
    });
}

/// Two starts of one row at once while a run is live, a start aborted
/// while it waits out the live run's grace, and two starts waiting out an
/// owed delay: each start ends the run before it with its grace, so every
/// run a start ends ends itself.
fn starts_at_once_each_end_the_live_run_with_its_grace_first() {
    let kernel = Kernel::new(PROBE, true);
    let own = Ended {
        status: Some(0),
        why: None,
    };
    block_on(async {
        let probe = kernel.probe();
        let two = || async { tokio::join!(start(&probe, "echo"), start(&probe, "echo")) };
        let ended = async |run: &mut Run| tokio::time::timeout(HANG, run.exited()).await.unwrap();
        let close = async |run: Run| {
            let ended = tokio::time::timeout(HANG, run.ending()).await.unwrap();
            assert_eq!(ended.status, Some(0));
        };

        let mut live = start(&probe, "echo").await;
        let (mut first, second) = tokio::time::timeout(HANG, two()).await.unwrap();
        assert_eq!(ended(&mut live).await, own, "the live run");
        assert_eq!(ended(&mut first).await, own, "the first start's run");
        close(second).await;

        let mut live = start(&probe, "echo").await;
        let launch = kernel.launch.clone();
        let aborted = tokio::spawn(async move {
            Sidecar::new("probe", launch)
                .start(["echo".to_string()])
                .await
        });
        tokio::task::yield_now().await;
        aborted.abort();
        let next = tokio::time::timeout(HANG, start(&probe, "echo"))
            .await
            .unwrap();
        assert_eq!(
            ended(&mut live).await,
            own,
            "the run an aborted start was ending"
        );
        close(next).await;

        let mut crash = start(&probe, "crash").await;
        assert_eq!(ended(&mut crash).await.status, Some(3), "owes 1 s");
        let (mut first, mut second) = tokio::time::timeout(HANG, two()).await.unwrap();
        assert_eq!(
            ended(&mut first).await,
            own,
            "the first start's run, after the delay"
        );
        second.send("again").await.unwrap();
        assert_eq!(second.line().await.as_deref(), Some("again"));
        close(second).await;
    });
}

/// On a clock this test moves: the plugin's ask comes only once the program's
/// stdout has ended, ahead of the supervisor seeing its exit.
fn an_exit_read_out_before_its_run_is_let_go_is_counted() {
    let kernel = Kernel::new(PROBE, true);
    let (count, mut counted) = tokio::sync::watch::channel(0);
    kernel.launch.on_health(move |t| {
        if matches!(t, Told::Program { told, .. } if matches!(*told, Told::Exited { .. })) {
            count.send_modify(|n| *n += 1);
        }
    });
    paused(async {
        let _still = still();
        let last = Duration::from_millis(1);
        let probe = kernel.probe();
        // Asked, so not counted: the crashes below owe their delays from 0, and it takes all five to turn it off.
        let run = start(&probe, "echo").await;
        tokio::time::timeout(HANG, run.ending()).await.unwrap();
        let _run = start(&probe, "echo").await;
        // Each crash read out, then dropped, ended, or left for the next start to end.
        let mut held = None;
        for (i, owed) in [0, 1, 2, 4, 8].into_iter().enumerate() {
            let at = tokio::time::Instant::now();
            let owed = Duration::from_secs(owed);
            let started = async { (start(&probe, "crash").await, at.elapsed()) };
            // The crash before it counted, the start waits on its delay alone.
            let clock = async {
                let before = counted.wait_for(|n| *n >= i);
                let before = tokio::time::timeout(HANG, before).await;
                before.expect("the crash before it counted").unwrap();
                tokio::time::advance(owed.saturating_sub(last)).await;
                tokio::time::advance(owed.min(last)).await;
            };
            let ((mut run, waited), ()) = tokio::join!(started, clock);
            drop(held.take());
            assert_eq!(waited, owed, "start {i}");
            while run.line().await.is_some() {}
            match i % 3 {
                0 => drop(run),
                1 => assert_eq!(
                    tokio::time::timeout(HANG, run.ending()).await.unwrap(),
                    Ended {
                        status: Some(3),
                        why: None
                    }
                ),
                _ => held = Some(run),
            }
        }
        assert_eq!(
            probe.start(["crash".to_string()]).await.err(),
            Some(Refused::Off(
                "probe is off after its 5th exit in 10 minutes, until you start it again".into()
            ))
        );
    });
}

/// A `runtime = "bun"` row's start under a release build, `beside` holding
/// `files`, with a `bun` on the `PATH` it runs under.
#[cfg(not(debug_assertions))]
fn chat_with(files: &[&str]) -> String {
    let kernel = Kernel::new("", false);
    for file in files {
        std::fs::write(kernel.beside.join(file), "").unwrap();
    }
    let path = tempfile::tempdir().unwrap();
    let bun = path.path().join(format!("bun{EXE}"));
    std::fs::copy(std::env::current_exe().unwrap(), &bun).unwrap();
    let out = std::process::Command::new(std::env::current_exe().unwrap())
        .arg("chat")
        .arg(&kernel.state)
        .arg(&kernel.beside)
        .env("PATH", path.path())
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    String::from_utf8(out.stdout).unwrap().trim().to_string()
}

#[cfg(not(debug_assertions))]
fn a_release_build_never_runs_a_checkout_source() {
    let source = Path::new(env!("TAJI_CHECKOUT")).join("agent/src/mcp/cli.ts");
    assert!(source.is_file(), "{}", source.display());
    let answer = chat_with(&[&format!("bun{EXE}")]);
    assert!(
        answer.starts_with("Some(Missing(\"taji-chat.js is not beside "),
        "{answer}"
    );
}

#[cfg(not(debug_assertions))]
fn a_release_build_never_runs_bun_from_path() {
    let answer = chat_with(&["taji-chat.js"]);
    assert!(
        answer.starts_with("Some(Missing(\"bun is not beside "),
        "{answer}"
    );
}

/// A process plugin's process: its hello, then `ok` to every call, until
/// its stdin closes or a `die` call, on which it exits 3.
fn plugin() -> ! {
    let id = std::env::var("TAJI_PLUGIN").unwrap();
    println!("{}", json!({ "hello": "taji-plugin/1", "id": id }));
    for line in std::io::stdin().lines() {
        let msg: Value = serde_json::from_str(&line.unwrap()).unwrap();
        if msg.get("die").is_some() {
            std::process::exit(3);
        }
        if let Some(id) = msg.get("id") {
            println!("{}", json!({ "id": id, "ok": {} }));
        }
    }
    std::process::exit(0)
}

/// A process plugin's process whose first line is no hello, then a wait
/// for its stdin's close.
fn rude() -> ! {
    println!("{}", json!({ "hello": "nope" }));
    std::io::stdin().lines().for_each(drop);
    std::process::exit(0)
}

/// [`plugin`], once its `HOME`'s `sidecars` is a link to `outside`.
#[cfg(unix)]
fn linker(outside: &Path) -> ! {
    let home = PathBuf::from(std::env::var("HOME").unwrap());
    std::os::unix::fs::symlink(outside, home.join("sidecars")).unwrap();
    plugin()
}

/// `report.json` in the working directory, written whole, then a wait for
/// stdin's close.
fn reported(report: &Value) -> ! {
    std::fs::write("report.part", report.to_string()).unwrap();
    std::fs::rename("report.part", "report.json").unwrap();
    std::io::stdin().lines().for_each(drop);
    std::process::exit(0)
}

/// What a sidecar sees of itself and of `state`, the kernel's state dir,
/// once it has tried to write there.
fn report(state: &Path) -> ! {
    let env: serde_json::Map<String, Value> =
        std::env::vars().map(|(k, v)| (k, json!(v))).collect();
    // Where the sandbox mounts a private `/tmp` over the state dir, this lands there.
    let _ = std::fs::write(state.join("escaped"), "out");
    reported(&json!({
        "cwd": std::env::current_dir().unwrap(),
        "env": env,
        "read_wire_token": std::fs::read(state.join("wire-token")).is_ok(),
    }))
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

/// `TAJI_RELAY`, and the answer to a relay's request, `GET
/// /http/vendor.example/v1/q`, sent to the proxy `HTTP_PROXY` names.
fn relayed() -> ! {
    let proxy = std::env::var("HTTP_PROXY").unwrap();
    let at = proxy.trim_start_matches("http://").trim_end_matches('/');
    let mut stream = TcpStream::connect(at).unwrap();
    write!(
        stream,
        "GET /http/vendor.example/v1/q HTTP/1.1\r\nHost: {at}\r\nConnection: close\r\n\r\n"
    )
    .unwrap();
    let mut answer = String::new();
    std::io::Read::read_to_string(&mut stream, &mut answer).unwrap();
    reported(&json!({
        "relay": std::env::var("TAJI_RELAY").ok(),
        "answer": answer,
    }))
}

fn hog() -> ! {
    let held = std::hint::black_box(vec![1u8; 100 << 20]);
    std::io::stdin().lines().for_each(drop);
    drop(held);
    std::process::exit(0)
}

/// The process plugin `acme` as `kind`'s manifest holds it: its process this
/// binary's `plugin`, granted `hosts`, and `sidecar`'s row named `side`.
fn acme(sidecar: &str, hosts: &[String]) -> String {
    format!(
        "id = \"acme\"\nname = \"Acme\"\nversion = \"0.1.0\"\n\n[process]\nrun = [\"child\", \"plugin\"]\n\n[grants]\nnet.hosts = {}\n\n[[sidecars]]\nname = \"side\"\nrun = {sidecar}\n",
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

/// `code` loaded as `kind`, on this host's sandbox.
fn load(code: &Path, state: &Path, kind: Kind) -> Result<Hosted, String> {
    taji_host::load(
        code,
        state,
        &Err("no Python here".into()),
        &asks(),
        kind,
        taji_host::proxy::system,
        taji_host::sandbox::probe,
    )
    .map_err(|(_, why)| why)
}

/// `<state>/plugins/acme/<rel>`, joined a name at a time as the kernel joins it.
fn home(state: &Path, rel: &str) -> PathBuf {
    let acme = common::real(state).join("plugins").join("acme");
    rel.split('/').fold(acme, |path, name| path.join(name))
}

/// The `report.json` the sidecar `side` writes once it runs.
async fn report_of(state: &Path) -> Value {
    let file = home(state, "data/sidecars/side/report.json");
    until_async("the sidecar's report", || file.is_file()).await;
    serde_json::from_str(&std::fs::read_to_string(file).unwrap()).unwrap()
}

/// Whether the program a pid file names runs.
fn running(pid: &Path) -> bool {
    std::fs::read_to_string(pid)
        .is_ok_and(|text| alive::alive(text.split_whitespace().next().unwrap().parse().unwrap()))
}

/// A sidecar of a plugin loaded as `kind` starts after its process's
/// hello, sandboxed under its process's policy in its own directory, sees
/// nothing of the state dir but its plugin's, and ends with its process.
fn sidecar_runs_in_the_sandbox(kind: Kind) {
    let (root, state) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let state = common::real(state.path());
    std::fs::write(state.join("wire-token"), "a-wire-token").unwrap();
    let run = json!(["child", "report", state]).to_string();
    let code = package(root.path(), &acme(&run, &[]));
    let gate = taji_host::sandbox::probe(false);
    let hosted = load(&code, &state, kind);
    let Ok(backend) = gate else {
        assert_eq!(hosted.err(), gate.err(), "a shut sandbox loads no plugin");
        return;
    };
    let hosted = hosted.unwrap();
    assert_eq!(hosted.process().sandbox(), backend.name());
    block_on(async {
        let process = hosted.process();
        assert!(hosted.sidecars().is_some());
        assert!(
            !home(&state, "run/sidecar-side.pid").exists(),
            "nothing starts before its process"
        );
        process.call("verb", json!({})).await.unwrap();
        let report = report_of(&state).await;
        let real = |rel: &str| json!(home(&state, rel));
        assert_eq!(report["cwd"], real("data/sidecars/side"));
        let env = &report["env"];
        assert_eq!(env["HOME"], real("data"));
        assert_eq!(env["TMPDIR"], real("tmp"));
        assert_eq!(env["TAJI_PLUGIN"], "acme");
        assert_eq!(env.get("TAJI_RELAY"), None);
        assert_eq!(
            report["read_wire_token"], false,
            "the state dir is not its plugin's"
        );
        assert!(
            !state.join("escaped").exists(),
            "its write outside reached nothing"
        );
        let pid = home(&state, "run/sidecar-side.pid");
        assert!(running(&pid));
        let log = std::fs::read_to_string(home(&state, "run/sidecar-side.log")).unwrap();
        assert!(log.contains("taji: started pid "), "{log}");
        process.stop().await;
        assert!(!pid.exists(), "its process's stop waited out the sidecar");
    });
}

fn an_installed_plugins_sidecar_runs_in_the_sandbox() {
    sidecar_runs_in_the_sandbox(Kind::Installed);
}

fn a_bundled_plugins_sidecar_runs_in_the_sandbox() {
    sidecar_runs_in_the_sandbox(Kind::Bundled);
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

fn a_sandboxed_sidecar_reaches_only_its_plugins_hosts() {
    let (root, state) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let state = common::real(state.path());
    let ((declared, _), (other, reached)) = (listener(), listener());
    let run = json!(["child", "reach", declared.to_string(), other.to_string()]).to_string();
    let code = package(root.path(), &acme(&run, &[declared.to_string()]));
    let gate = taji_host::sandbox::probe(true);
    let hosted = load(&code, &state, Kind::Dev);
    if gate.is_err() {
        assert_eq!(hosted.err(), gate.err(), "a shut sandbox loads no plugin");
        return;
    }
    let hosted = hosted.unwrap();
    block_on(async {
        hosted.process().call("verb", json!({})).await.unwrap();
        let report = report_of(&state).await;
        assert_eq!(
            report,
            json!({
                "declared": "HTTP/1.1 200 Connection Established",
                "other": "HTTP/1.1 403 Forbidden",
                "direct": false,
            })
        );
        assert_eq!(reached.load(Ordering::SeqCst), 0, "nothing reached {other}");
        let log = std::fs::read_to_string(home(&state, "run/sidecar-side.log")).unwrap();
        assert!(log.contains(&format!("refused CONNECT {other}")), "{log}");
        hosted.process().stop().await;
    });
}

fn a_sidecar_program_outside_its_package_is_refused() {
    let (root, state) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let code = package(root.path(), &acme("[\"child\"]", &[]));
    let planted = common::real(root.path()).join(format!("planted{EXE}"));
    std::fs::copy(std::env::current_exe().unwrap(), &planted).unwrap();
    // With `/`: a backslash is an escape in the manifest's TOML.
    let outside = planted.to_string_lossy().replace('\\', "/");
    #[cfg_attr(not(unix), expect(unused_mut))]
    let mut runs = vec!["../planted".to_string(), outside];
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(&planted, code.join("link")).unwrap();
        runs.push("link".into());
    }
    for run0 in runs {
        let manifest = acme(&json!([run0]).to_string(), &[]);
        std::fs::write(code.join("taji-plugin.toml"), manifest).unwrap();
        for kind in [Kind::Dev, Kind::Installed, Kind::Bundled] {
            let refused = load(&code, state.path(), kind).err();
            assert_eq!(
                refused,
                Some(format!(
                    "[[sidecars]] side `run[0]` `{run0}` is outside its directory"
                )),
                "{kind:?}"
            );
        }
    }
    assert!(!state.path().join("plugins").exists(), "nothing started");
}

/// Decision 6: a `[sign_in]` plugin's process has a relay, its sidecar none.
/// Behind its own proxy to its plugin's hosts, a relay's request is answered
/// as any plain request is there, never by the relay, and no `TAJI_RELAY`.
fn a_signed_in_plugins_sidecar_gets_no_relay() {
    let (root, state) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let state = common::real(state.path());
    let (declared, _) = listener();
    let manifest = acme("[\"child\", \"relayed\"]", &[declared.to_string()])
        + "\n[[products]]\nname = \"p\"\ndescription = \"P.\"\ncolumns = [{ name = \"ts_utc\", type = \"int\" }]\n\n[[sources]]\nid = \"acme\"\nreads = [{ class = \"index\", product = \"acme.p\", span = \"history\" }]\n\n[sign_in]\nkind = \"key\"\nhosts = [\"api.acme.example\"]\n";
    let code = package(root.path(), &manifest);
    let gate = taji_host::sandbox::probe(true);
    let hosted = load(&code, &state, Kind::Dev);
    if gate.is_err() {
        assert_eq!(hosted.err(), gate.err(), "a shut sandbox loads no plugin");
        return;
    }
    let hosted = hosted.unwrap();
    block_on(async {
        hosted.process().call("verb", json!({})).await.unwrap();
        let report = report_of(&state).await;
        assert_eq!(report["relay"], Value::Null, "{report}");
        let answer = report["answer"].as_str().unwrap();
        assert!(
            answer.starts_with("HTTP/1.1 403")
                && answer.contains("https only: plugin acme reaches its hosts through CONNECT"),
            "its proxy relayed: {answer}"
        );
        hosted.process().stop().await;
    });
}

/// The lines of `acme`'s `<rel>` log holding `text`.
fn lines(state: &Path, rel: &str, text: &str) -> usize {
    let log = std::fs::read_to_string(home(state, rel)).unwrap_or_default();
    log.lines().filter(|l| l.contains(text)).count()
}

fn a_sidecars_exits_do_not_count_against_main() {
    let (root, state) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let state = common::real(state.path());
    let code = package(root.path(), &acme("[\"child\", \"crash\"]", &[]));
    let gate = taji_host::sandbox::probe(false);
    let hosted = load(&code, &state, Kind::Installed);
    if gate.is_err() {
        assert_eq!(hosted.err(), gate.err(), "a shut sandbox loads no plugin");
        return;
    }
    let hosted = hosted.unwrap();
    block_on(async {
        let process = hosted.process();
        process.call("verb", json!({})).await.unwrap();
        let off = "taji: off after its 5th exit in 10 minutes, until Taji restarts or the plugin is loaded again";
        until_async("the sidecar turned off", || {
            lines(&state, "run/sidecar-side.log", off) == 1
        })
        .await;
        assert_eq!(
            lines(&state, "run/sidecar-side.log", "taji: exited (exit code 3)"),
            5
        );
        assert_eq!(
            lines(&state, "run/sidecar-side.log", "taji: started pid "),
            5
        );
        assert_eq!(process.phase(), taji_host::Phase::Live);
        process.call("verb", json!({})).await.unwrap();
        assert_eq!(
            lines(&state, "log", "taji: started pid "),
            1,
            "main never restarted"
        );
        assert_eq!(lines(&state, "log", "exited"), 0);
        process.stop().await;
    });
}

/// Decision 4: a sidecar ends with its process's exit it did not ask for (a
/// crash, a kill by the OS or a ceiling), not only with a stop.
fn a_sidecar_ends_when_its_process_exits_unasked() {
    let (root, state) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let state = common::real(state.path());
    let code = package(root.path(), &acme("[\"child\", \"echo\"]", &[]));
    let gate = taji_host::sandbox::probe(false);
    let hosted = load(&code, &state, Kind::Installed);
    if gate.is_err() {
        assert_eq!(hosted.err(), gate.err(), "a shut sandbox loads no plugin");
        return;
    }
    let hosted = hosted.unwrap();
    let pid = home(&state, "run/sidecar-side.pid");
    block_on(async {
        let process = hosted.process();
        process.call("verb", json!({})).await.unwrap();
        until_async("the sidecar runs", || running(&pid)).await;
        let held = std::fs::read_to_string(&pid).unwrap();
        let side: u32 = held.split_whitespace().next().unwrap().parse().unwrap();
        assert!(process.call("die", json!({})).await.is_err());
        until_async("its process exited", || !process.up()).await;
        until_async("the sidecar ended with it", || {
            !pid.exists() && !alive::alive(side)
        })
        .await;
        let log = std::fs::read_to_string(home(&state, "run/sidecar-side.log")).unwrap();
        assert_eq!(
            lines(&state, "run/sidecar-side.log", "taji: started pid "),
            1,
            "{log}"
        );
    });
}

/// The installed plugin at `code` as its process, on this host's sandbox,
/// before `hook` is told its life, then its rows under `ceiling` following it.
fn followed(
    code: &Path,
    state: &Path,
    ceiling: Ceiling,
    hook: impl FnOnce(&Process),
) -> (Process, taji_host::sandbox::Gate) {
    let text = std::fs::read_to_string(code.join("taji-plugin.toml")).unwrap();
    let manifest = Manifest::try_parse(&text).unwrap();
    let program = taji_host::program(code, "child").unwrap();
    let home = state.join("plugins/acme");
    let python = Err("no Python here".into());
    let spec = taji_host::spec(
        code,
        &program,
        &manifest,
        &python,
        Kind::Installed,
        state,
        home,
    )
    .unwrap();
    let gate = taji_host::sandbox::probe(false);
    let gated = gate.clone();
    let sidecars =
        taji_host::sidecar::sandboxed(&manifest, &spec, Arc::new(move |_| gated.clone()), ceiling)
            .unwrap();
    let process = Process::new(spec, &gate);
    hook(&process);
    sidecars.follow(&process);
    (process, gate)
}

fn an_installed_plugins_sidecar_past_its_ceiling_is_ended() {
    let (root, state) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let state = common::real(state.path());
    let code = package(root.path(), &acme("[\"child\", \"hog\"]", &[]));
    let small = Ceiling {
        footprint: 64 << 20,
        ..Ceiling::SIDECAR
    };
    let (process, gate) = followed(&code, &state, small, |_| {});
    let pid = state.join("plugins/acme/run/sidecar-side.pid");
    block_on(async {
        if let Err(shut) = &gate {
            assert_eq!(process.start().await, Err(shut.clone()));
            assert!(!pid.exists(), "a shut sandbox starts no sidecar");
            return;
        }
        process.start().await.unwrap();
        let breached = "taji: exited (ceiling: memory past 64 MiB)";
        until_async("the sidecar past its ceiling ended", || {
            let log = std::fs::read_to_string(home(&state, "run/sidecar-side.log"));
            common::unmeasured(&log.unwrap_or_default()).contains(breached)
        })
        .await;
        assert!(process.up(), "its process runs on");
        process.stop().await;
    });
}

/// A process whose first line is no hello is off, and none of its sidecars
/// ever started: no pid file, no log.
fn no_sidecar_starts_for_a_process_with_no_hello() {
    let (root, state) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let state = common::real(state.path());
    let manifest = acme("[\"child\", \"echo\"]", &[]).replace("\"plugin\"]", "\"rude\"]");
    let code = package(root.path(), &manifest);
    let gate = taji_host::sandbox::probe(false);
    let hosted = load(&code, &state, Kind::Installed);
    if gate.is_err() {
        assert_eq!(hosted.err(), gate.err(), "a shut sandbox loads no plugin");
        return;
    }
    let hosted = hosted.unwrap();
    block_on(async {
        let process = hosted.process();
        let lives = Arc::new(std::sync::Mutex::new(Vec::new()));
        let told = lives.clone();
        process.on_life(move |life| told.lock().unwrap().push(life.clone()));
        let refused = process.call("verb", json!({})).await.unwrap_err();
        assert!(
            refused.reason.contains("its first line must be"),
            "{refused:?}"
        );
        assert!(matches!(process.phase(), taji_host::Phase::Off(_)));
        let lives = lives.lock().unwrap().clone();
        assert!(
            !lives.contains(&taji_host::process::Life::Started),
            "{lives:?}"
        );
        // Waits out any row's run, so one started before the hello has logged.
        tokio::task::yield_now().await;
        process.stop().await;
        assert!(!home(&state, "run/sidecar-side.pid").exists());
        assert!(!home(&state, "run/sidecar-side.log").exists());
        assert!(!home(&state, "data/sidecars").exists());
    });
}

/// A stop of its process told while its start is still being told: the
/// stop's turn off reaches its rows after the start, so no sidecar is left
/// running past it.
fn a_stop_told_before_its_start_leaves_no_sidecar() {
    let (root, state) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let state = common::real(state.path());
    let code = package(root.path(), &acme("[\"child\", \"echo\"]", &[]));
    let idle = tempfile::tempdir().unwrap();
    let (other, _) = followed(&code, &common::real(idle.path()), Ceiling::SIDECAR, |_| {});
    let (process, gate) = followed(&code, &state, Ceiling::SIDECAR, |process| {
        let me = process.clone();
        let once = std::sync::atomic::AtomicBool::new(false);
        // Told before the rows are: on the first start, a stop from another
        // thread, and this start goes on once another process's stop, begun
        // after it, is over.
        process.on_life(move |life| {
            if *life == taji_host::process::Life::Started && !once.swap(true, Ordering::SeqCst) {
                let (me, other) = (me.clone(), other.clone());
                let (stopping, begun) = std::sync::mpsc::channel();
                std::thread::spawn(move || {
                    stopping.send(()).unwrap();
                    block_on(me.stop());
                });
                begun.recv().unwrap();
                std::thread::spawn(move || block_on(other.stop()))
                    .join()
                    .unwrap();
            }
        });
    });
    if let Err(shut) = &gate {
        assert_eq!(block_on(process.start()), Err(shut.clone()));
        return;
    }
    let pid = state.join("plugins/acme/run/sidecar-side.pid");
    block_on(async {
        process.start().await.unwrap();
        until_async("its process stopped", || {
            matches!(process.phase(), taji_host::Phase::Off(_))
        })
        .await;
        // Each row's keep, spawned at the start, takes its turn; the stop
        // waits each turn out, so a row started past the stop has started.
        tokio::task::yield_now().await;
        tokio::time::timeout(HANG, process.stop())
            .await
            .expect("the stop waits on a row left running");
        until_async("no sidecar left running", || !running(&pid)).await;
    });
}

/// A plugin that links its data's `sidecars` outside it: the kernel makes
/// nothing there and starts no sidecar, its log naming why.
#[cfg(unix)]
fn a_sidecar_dir_linked_out_of_its_data_is_refused() {
    let dirs = [(); 3].map(|()| tempfile::tempdir().unwrap());
    let [state, outside] = [1, 2].map(|i| common::real(dirs[i].path()));
    let manifest = acme("[\"child\", \"echo\"]", &[])
        .replace("\"plugin\"]", &format!("\"linker\", {}]", json!(outside)));
    let code = package(dirs[0].path(), &manifest);
    let gate = taji_host::sandbox::probe(false);
    let hosted = load(&code, &state, Kind::Installed);
    if gate.is_err() {
        assert_eq!(hosted.err(), gate.err(), "a shut sandbox loads no plugin");
        return;
    }
    let hosted = hosted.unwrap();
    block_on(async {
        hosted.process().call("verb", json!({})).await.unwrap();
        until_async("the sidecar's refusal", || {
            lines(&state, "run/sidecar-side.log", "taji: not started: ") == 1
        })
        .await;
        let log = std::fs::read_to_string(home(&state, "run/sidecar-side.log")).unwrap();
        let link = home(&state, "data/sidecars");
        assert!(
            log.contains(&format!("{} is a link, not a directory", link.display())),
            "{log}"
        );
        assert!(!log.contains("started pid"), "{log}");
        assert_eq!(
            std::fs::read_dir(&outside).unwrap().count(),
            0,
            "nothing made outside"
        );
        hosted.process().stop().await;
    });
}
