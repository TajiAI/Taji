//! The supervisor's groups and its boot reap, against this test binary
//! re-executed: `tree <token>` starts `park <token>` and prints both pids,
//! then parks whatever its stdin does; `leader <token>` does the same but
//! exits at its stdin's end, as Tailscale's helper does;
//! `low <token>` is `tree` whose `park` leads a session of its own (`setsid`);
//! `heavy <token>` is `tree` whose child, `hold`, holds 128 MiB resident;
//! `orphan <token>` is `heavy` whose `hold` is started by `abandon`, which
//! exits at once, so `hold`'s parent is gone and it is reparented;
//! `kernel <state> <token> <tree|leader>` stands in for a kernel holding
//! that program under a slot in each of the reap's three pid file places,
//! prints every pid, and parks until it is killed.

use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::time::Duration;

use taji_host::Ceiling;
use taji_host::sandbox::{self, Backend, Policy};
use taji_host::supervise::{Budget, Confine, Held, NotStarted, Running, Slot, Start};

#[path = "common/alive.rs"]
mod alive;
mod common;

/// The hang guard.
const HANG: Duration = Duration::from_secs(60);

fn main() {
    let args: Vec<String> = std::env::args().collect();
    match args.get(1).map(String::as_str) {
        Some("tree") => tree(&args[2]),
        Some("leader") => leader(&args[2]),
        #[cfg(unix)]
        Some("low") => low(&args[2]),
        Some("heavy") => heavy(&args[2]),
        Some("hold") => hold(),
        Some("orphan") => orphan(&args[2]),
        Some("abandon") => abandon(&args[2]),
        Some("park") => park(),
        Some("kernel") => kernel(Path::new(&args[2]), &args[3], &args[4]),
        _ => {}
    }
    let tests: &[(&str, fn())] = &[
        (
            "a_stopped_program_leaves_no_descendant",
            a_stopped_program_leaves_no_descendant,
        ),
        #[cfg(unix)]
        (
            "reap_kills_a_dead_kernels_grandchild",
            reap_kills_a_dead_kernels_grandchild,
        ),
        #[cfg(unix)]
        (
            "reap_kills_the_group_a_leader_ended_at_stdin_eof_left",
            reap_kills_the_group_a_leader_ended_at_stdin_eof_left,
        ),
        #[cfg(unix)]
        (
            "reap_spares_a_dead_leaders_group_from_another_boot",
            reap_spares_a_dead_leaders_group_from_another_boot,
        ),
        (
            "reap_leaves_a_pid_whose_start_time_differs",
            reap_leaves_a_pid_whose_start_time_differs,
        ),
        (
            "reap_leaves_a_pid_from_another_boot",
            reap_leaves_a_pid_from_another_boot,
        ),
        #[cfg(unix)]
        ("a_low_start_runs_at_nice_ten", a_low_start_runs_at_nice_ten),
        #[cfg(unix)]
        (
            "a_low_start_from_the_highest_nice_runs_there",
            a_low_start_from_the_highest_nice_runs_there,
        ),
        (
            "a_low_start_of_no_program_is_refused",
            a_low_start_of_no_program_is_refused,
        ),
        (
            "a_sidecar_past_its_ceiling_is_ended_with_the_sentence",
            a_sidecar_past_its_ceiling_is_ended_with_the_sentence,
        ),
        #[cfg(unix)]
        (
            "a_ceiling_counts_a_descendant_whose_parent_exited",
            a_ceiling_counts_a_descendant_whose_parent_exited,
        ),
    ];
    common::run(tests);
}

fn exe() -> PathBuf {
    std::env::current_exe().unwrap()
}

/// Starts `park <token>` in this program's group, or where `session` in a
/// session of its own, and prints `<own pid> <its pid>`.
fn parked(token: &str, session: bool) -> std::process::Child {
    started("park", token, session)
}

/// Starts `<mode> <token>` as [`parked`] starts `park`.
fn started(mode: &str, token: &str, session: bool) -> std::process::Child {
    let null = std::process::Stdio::null;
    let mut command = std::process::Command::new(exe());
    #[cfg(unix)]
    if session {
        // SAFETY: setsid(2) alone runs between fork and exec, and it is async-signal-safe.
        unsafe {
            std::os::unix::process::CommandExt::pre_exec(&mut command, || {
                if libc::setsid() == -1 {
                    return Err(std::io::Error::last_os_error());
                }
                Ok(())
            });
        }
    }
    #[cfg(not(unix))]
    assert!(!session, "a session is Unix's");
    let parked = command
        .args([mode, token])
        .stdin(null())
        .stdout(null())
        .stderr(null())
        .spawn()
        .unwrap();
    println!("{} {}", std::process::id(), parked.id());
    parked
}

/// [`parked`]; never stops.
fn tree(token: &str) -> ! {
    let mut parked = parked(token, false);
    std::thread::spawn(move || parked.wait());
    park()
}

/// [`parked`]; exits at its stdin's end, its child left running.
fn leader(token: &str) -> ! {
    let _parked = parked(token, false);
    std::io::stdin().lines().for_each(drop);
    std::process::exit(0)
}

/// [`parked`] in a session of its own, as a payload escaping a renice of
/// its group would start it; never stops.
#[cfg(unix)]
fn low(token: &str) -> ! {
    let mut parked = parked(token, true);
    std::thread::spawn(move || parked.wait());
    park()
}

/// [`tree`] whose child holds 128 MiB; never stops.
fn heavy(token: &str) -> ! {
    let mut held = started("hold", token, false);
    std::thread::spawn(move || held.wait());
    park()
}

/// Starts `abandon <token>`, waits for it, and prints `<own pid> <hold's
/// pid>`; never stops.
fn orphan(token: &str) -> ! {
    let mut abandon = std::process::Command::new(exe())
        .args(["abandon", token])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .spawn()
        .unwrap();
    let mut line = String::new();
    BufReader::new(abandon.stdout.take().unwrap())
        .read_line(&mut line)
        .unwrap();
    abandon.wait().unwrap();
    let held = line.split_whitespace().nth(1).unwrap();
    println!("{} {held}", std::process::id());
    park()
}

/// Starts `hold <token>`, prints its pid as [`parked`] does, and exits
/// without waiting for it.
fn abandon(token: &str) -> ! {
    let _held = started("hold", token, false);
    std::process::exit(0)
}

/// 128 MiB written, so resident, held; never stops.
fn hold() -> ! {
    let held = std::hint::black_box(vec![1u8; 128 << 20]);
    std::mem::forget(held);
    park()
}

/// Never stops; answers the [`spared`] ask of the directory it runs in.
fn park() -> ! {
    while !Path::new("ask").exists() {
        std::thread::sleep(Duration::from_millis(20));
    }
    let _ = std::fs::write(format!("answer-{}", std::process::id()), "");
    loop {
        std::thread::sleep(Duration::from_secs(60));
    }
}

/// Whether each of `pids`, programs parked in `state`, answers an ask made now:
/// one a reap has killed runs no further, so it never does.
fn spared(state: &Path, pids: &[u32]) -> bool {
    std::fs::write(state.join("ask"), "").unwrap();
    pids.iter().all(|&pid| {
        let answered = || state.join(format!("answer-{pid}")).exists();
        taji_types::testing::until("an answer or an end", || {
            answered() || alive::exits_within(pid, Duration::from_millis(20))
        });
        answered()
    })
}

fn block_on(test: impl Future<Output = ()>) {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(test);
}

/// A policy reading this binary and writing `dir`.
fn policy(dir: &Path) -> Policy {
    Policy {
        read: vec![exe()],
        write: vec![dir.to_path_buf()],
        env: Vec::new(),
        proxy: None,
    }
}

/// `tree <token>` in `dir` under `confine`.
fn tree_in(dir: &Path, confine: Confine, token: &str) -> Start {
    Start {
        argv: vec![
            exe().to_string_lossy().into_owned(),
            "tree".into(),
            token.into(),
        ],
        cwd: dir.to_path_buf(),
        confine,
        ceiling: None,
        low: false,
    }
}

/// The first line of `from`, and `from`, or `None` past the hang guard: a
/// program that never prints fails its row rather than hanging the binary.
fn first_line<R: Read + Send + 'static>(from: R) -> Option<(String, R)> {
    let (tell, told) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut from = BufReader::new(from);
        let mut line = String::new();
        let read = from.read_line(&mut line);
        let _ = tell.send(read.map(|_| (line, from.into_inner())));
    });
    told.recv_timeout(HANG).ok().map(Result::unwrap)
}

/// The two pids a `tree` printed.
fn pids(running: &mut Running) -> [u32; 2] {
    let stdout = std::mem::replace(&mut running.stdout, Box::new(std::io::empty()));
    let (line, stdout) = first_line(stdout)
        .unwrap_or_else(|| panic!("pid {} printed no pids within {HANG:?}", running.pid));
    running.stdout = stdout;
    let pids: Vec<u32> = line
        .split_whitespace()
        .map(|p| p.parse().unwrap())
        .collect();
    [pids[0], pids[1]]
}

/// The host's pids of every process whose arguments hold `token` exactly.
#[cfg(target_os = "linux")]
fn holding(token: &str) -> Vec<u32> {
    std::fs::read_dir("/proc")
        .unwrap()
        .flatten()
        .filter_map(|entry| {
            let pid: u32 = entry.file_name().to_str()?.parse().ok()?;
            let line = std::fs::read(entry.path().join("cmdline")).ok()?;
            line.split(|&b| b == 0)
                .any(|arg| arg == token.as_bytes())
                .then_some(pid)
        })
        .collect()
}

/// The backends a test's start runs under: unconfined in its own group on
/// Unix (on Windows an unconfined program leads no group, and its stop and
/// the reap kill it alone, § Deferred), and the host's sandbox where it has one.
fn legs() -> Vec<Backend> {
    let mut legs = Vec::new();
    #[cfg(unix)]
    legs.push(Backend::Unsandboxed);
    match sandbox::probe(false) {
        Ok(Backend::Unsandboxed) => {}
        Ok(backend) => legs.push(backend),
        Err(why) => assert!(why.starts_with("no sandbox: "), "{why}"),
    }
    legs
}

/// A unique token for one test's processes.
fn token(name: &str) -> String {
    format!("taji-supervise-{name}-{}", std::process::id())
}

/// A program that ignores its stdin's close, stopped: it is killed past its
/// grace, and what it started goes with it. Unconfined, its group (Unix);
/// sandboxed, the backend's tree.
fn a_stopped_program_leaves_no_descendant() {
    for backend in legs() {
        let root = tempfile::tempdir().unwrap();
        let dir = common::real(root.path());
        let token = token(&format!("stop-{}", backend.name()).replace(' ', "-"));
        let slot = Slot::new(dir.join("log"), dir.join("pid"), Budget::Counted);
        let confine = Confine::sandboxed(backend, policy(&dir));
        let mut running = slot.start(tree_in(&dir, confine, &token)).unwrap();
        let printed = pids(&mut running);
        // A sandboxed program prints its namespace's pids on Linux.
        #[cfg(target_os = "linux")]
        let tree = holding(&token);
        #[cfg(not(target_os = "linux"))]
        let tree = printed.to_vec();
        assert_eq!(tree.len(), 2, "{backend:?}: {printed:?} {tree:?}");
        block_on(async {
            let end = tokio::time::timeout(HANG, running.stop(Duration::from_millis(200)))
                .await
                .unwrap();
            assert_eq!(end.held, None, "{backend:?}: an asked end");
        });
        alive::until_gone(&tree);
    }
}

/// The stand-in kernel: `program` (`tree` or `leader`) under a slot at each
/// of `<state>/plugins/p/pid` (a plugin's process),
/// `<state>/plugins/p/run/sidecar-s.pid` (a sidecar) and `<state>/run/lay.pid`
/// (a shared run), every pid printed on one line. Each starts under
/// `Backend::Unsandboxed`, unconfined in its own group: a sandboxed tree dies
/// with its kernel on Linux, reap or none.
fn kernel(state: &Path, token: &str, program: &str) -> ! {
    let unsandboxed = || Confine::sandboxed(Backend::Unsandboxed, policy(state));
    let places = [
        (
            state.join("plugins/p/log"),
            state.join("plugins/p/pid"),
            unsandboxed(),
        ),
        (
            state.join("plugins/p/run/sidecar-s.log"),
            state.join("plugins/p/run/sidecar-s.pid"),
            unsandboxed(),
        ),
        (
            state.join("run/lay.log"),
            state.join("run/lay.pid"),
            unsandboxed(),
        ),
    ];
    let mut held = Vec::new();
    let mut printed = Vec::new();
    for (log, pid, confine) in places {
        std::fs::create_dir_all(log.parent().unwrap()).unwrap();
        let slot = Slot::new(log, pid, Budget::Counted);
        let mut start = tree_in(state, confine, token);
        start.argv[1] = program.into();
        let mut running = slot.start(start).unwrap();
        printed.extend(pids(&mut running));
        held.push((slot, running));
    }
    println!(
        "{}",
        printed
            .iter()
            .map(u32::to_string)
            .collect::<Vec<_>>()
            .join(" ")
    );
    park()
}

/// The reap's three pid file places under `state`.
#[cfg(unix)]
fn pid_files(state: &Path) -> [PathBuf; 3] {
    [
        "plugins/p/pid",
        "plugins/p/run/sidecar-s.pid",
        "run/lay.pid",
    ]
    .map(|file| state.join(file))
}

/// A stand-in kernel holding `program` in each place, SIGKILLed: its state
/// dir and the printed pids, each leader before its child.
#[cfg(unix)]
fn dead_kernel(token: &str, program: &str) -> (tempfile::TempDir, Vec<u32>) {
    let state = tempfile::tempdir().unwrap();
    let mut kernel = std::process::Command::new(exe())
        .arg("kernel")
        .arg(state.path())
        .args([token, program])
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let Some((line, _)) = first_line(kernel.stdout.take().unwrap()) else {
        kernel.kill().unwrap();
        panic!("the stand-in kernel printed no pids within {HANG:?}");
    };
    let pids: Vec<u32> = line
        .split_whitespace()
        .map(|p| p.parse().unwrap())
        .collect();
    assert_eq!(pids.len(), 6, "{line}");
    kernel.kill().unwrap();
    kernel.wait().unwrap();
    let files = pid_files(state.path());
    assert!(files.iter().all(|f| f.exists()), "{files:?}");
    (state, pids)
}

/// A dead kernel's `leader`s, once each has seen its stdin's end and exited:
/// its state dir and the children they left in their groups.
#[cfg(unix)]
fn dead_leaders(token: &str) -> (tempfile::TempDir, Vec<u32>) {
    let (state, pids) = dead_kernel(token, "leader");
    let (leaders, children): (Vec<_>, Vec<_>) = pids.chunks(2).map(|p| (p[0], p[1])).unzip();
    alive::until_gone(&leaders);
    assert!(
        children.iter().all(|&pid| alive::alive(pid)),
        "a leader's child outlives it: {children:?}"
    );
    (state, children)
}

/// A kernel SIGKILLed while it held unconfined programs: each program and
/// its own child outlive it, and the next boot's reap kills each group named
/// by a pid file in any of its three places.
#[cfg(unix)]
fn reap_kills_a_dead_kernels_grandchild() {
    let (state, pids) = dead_kernel(&token("reap"), "tree");
    assert!(
        pids.iter().all(|&pid| alive::alive(pid)),
        "an unconfined program outlives its kernel: {pids:?}"
    );
    taji_host::reap(state.path());
    alive::until_gone(&pids);
    for file in pid_files(state.path()) {
        assert!(!file.exists(), "{}", file.display());
    }
}

/// A dead kernel's helpers that exit at their stdin's end, as Tailscale's
/// does: the leaders are gone by the next boot, and its reap
/// still kills what each left running in its group.
#[cfg(unix)]
fn reap_kills_the_group_a_leader_ended_at_stdin_eof_left() {
    let (state, children) = dead_leaders(&token("reap-eof"));
    taji_host::reap(state.path());
    alive::until_gone(&children);
    for file in pid_files(state.path()) {
        assert!(!file.exists(), "{}", file.display());
    }
}

/// A dead leader's group named by a pid file from another boot: its number
/// could be anyone's since, so it is spared; the file goes.
#[cfg(unix)]
fn reap_spares_a_dead_leaders_group_from_another_boot() {
    let (state, children) = dead_leaders(&token("reap-boot"));
    for file in pid_files(state.path()) {
        let text = std::fs::read_to_string(&file).unwrap();
        let words: Vec<&str> = text.split_whitespace().take(2).collect();
        std::fs::write(&file, format!("{} {} another-boot", words[0], words[1])).unwrap();
    }
    taji_host::reap(state.path());
    let spared = spared(state.path(), &children);
    for pid in &children {
        std::process::Command::new("kill")
            .args(["-9", &pid.to_string()])
            .status()
            .unwrap();
    }
    assert!(spared, "a group from another boot is spared: {children:?}");
    for file in pid_files(state.path()) {
        assert!(!file.exists(), "{}", file.display());
    }
}

/// A pid file in each of the reap's places whose pid runs but started at
/// another time than the file says: a recycled pid, spared; the file goes.
fn reap_leaves_a_pid_whose_start_time_differs() {
    reap_spares("spared", |pid, started, rest| {
        format!("{pid} {} {}", started + 1, rest.join(" "))
    });
}

/// A pid file whose pid runs and started at the tick the file says, in
/// another boot: start ticks count from the boot, so it is a stranger, spared.
fn reap_leaves_a_pid_from_another_boot() {
    reap_spares("spared-boot", |pid, started, _| {
        format!("{pid} {started} another-boot")
    });
}

/// A program running under a pid file in each of the reap's places, the file
/// rewritten by `rewrite` from its pid, start and other words: the reap
/// spares it and removes the file.
fn reap_spares(tag: &str, rewrite: fn(&str, u64, &[&str]) -> String) {
    let state = tempfile::tempdir().unwrap();
    let token = token(tag);
    let confine = || Confine::sandboxed(Backend::Unsandboxed, policy(state.path()));
    block_on(async {
        let mut held = Vec::new();
        for file in [
            "plugins/p/pid",
            "plugins/p/run/sidecar-s.pid",
            "run/lay.pid",
        ] {
            let file = state.path().join(file);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            let slot = Slot::new(file.with_extension("log"), file.clone(), Budget::Counted);
            let mut start = tree_in(state.path(), confine(), &token);
            start.argv[1] = "park".into();
            let running = slot.start(start).unwrap();
            let text = std::fs::read_to_string(&file).unwrap();
            let mut words = text.split_whitespace();
            let (pid, started) = (words.next().unwrap(), words.next().unwrap());
            assert_eq!(pid, running.pid.to_string());
            let started: u64 = started.parse().unwrap();
            let rest: Vec<&str> = words.collect();
            std::fs::write(&file, rewrite(pid, started, &rest)).unwrap();
            held.push((slot, running, file));
        }
        taji_host::reap(state.path());
        let pids: Vec<u32> = held.iter().map(|(_, running, _)| running.pid).collect();
        assert!(spared(state.path(), &pids), "a recycled pid is spared");
        for (_slot, running, file) in held {
            assert!(!file.exists(), "{}", file.display());
            tokio::time::timeout(HANG, running.stop(Duration::ZERO))
                .await
                .unwrap();
        }
    });
}

/// Process `pid`'s nice value.
#[cfg(unix)]
fn nice(pid: u32) -> i32 {
    // SAFETY: getpriority(2) on a pid; a nice of -1 is not this test's.
    let nice = unsafe { libc::getpriority(libc::PRIO_PROCESS, pid) };
    assert_ne!(
        nice,
        -1,
        "getpriority {pid}: {}",
        std::io::Error::last_os_error()
    );
    nice
}

/// Its pids SIGKILLed when it drops, a failed assert's unwind included.
#[cfg(unix)]
struct Killed(Vec<u32>);

#[cfg(unix)]
impl Drop for Killed {
    fn drop(&mut self) {
        for pid in &self.0 {
            let _ = std::process::Command::new("kill")
                .args(["-9", &pid.to_string()])
                .status();
        }
    }
}

/// A low start runs its program at nice 10 above the kernel's, and so does
/// a descendant that left the program's group and session; a start not low
/// runs at the kernel's. Unconfined, and under the host's backend. Only the
/// backend's leg tells the lowering from a renice after the spawn: unconfined,
/// the spawned pid is the program, and a renice of it can land before its
/// descendant leaves (P1 Answer 3).
#[cfg(unix)]
fn a_low_start_runs_at_nice_ten() {
    let own = nice(std::process::id());
    for backend in legs() {
        for low in [false, true] {
            let root = tempfile::tempdir().unwrap();
            let dir = common::real(root.path());
            let token = token(&format!("low-{}-{low}", backend.name()).replace(' ', "-"));
            let slot = Slot::new(dir.join("log"), dir.join("pid"), Budget::Once);
            let mut start = tree_in(&dir, Confine::sandboxed(backend, policy(&dir)), &token);
            start.argv[1] = "low".into();
            start.low = low;
            let mut running = slot.start(start).unwrap();
            let printed = pids(&mut running);
            #[cfg(target_os = "linux")]
            let tree = holding(&token);
            #[cfg(not(target_os = "linux"))]
            let tree = printed.to_vec();
            // The descendant has left the group a stop kills unconfined.
            let killed = Killed(tree.clone());
            assert_eq!(tree.len(), 2, "{backend:?}: {printed:?} {tree:?}");
            // SAFETY: getsid(2) on a running pid.
            let sessions: Vec<i32> = (tree.iter())
                .map(|&pid| unsafe { libc::getsid(i32::try_from(pid).unwrap()) })
                .collect();
            assert_ne!(
                sessions[0], sessions[1],
                "{backend:?}: a descendant in its own session"
            );
            let nicest = if cfg!(target_os = "macos") { 20 } else { 19 };
            let want = if low { (own + 10).min(nicest) } else { own };
            for &pid in &tree {
                assert_eq!(nice(pid), want, "{backend:?}, low {low}: pid {pid}");
            }
            drop(killed);
            block_on(async {
                tokio::time::timeout(HANG, running.stop(Duration::ZERO))
                    .await
                    .unwrap();
            });
            alive::until_gone(&tree);
        }
    }
}

/// [`a_low_start_runs_at_nice_ten`] from a kernel at the platform's highest
/// nice, where ten more is no more.
#[cfg(unix)]
fn a_low_start_from_the_highest_nice_runs_there() {
    let ran = std::process::Command::new("/usr/bin/nice")
        .args(["-n", "40"])
        .arg(exe())
        .args(["a_low_start_runs_at_nice_ten", "--exact"])
        .status()
        .unwrap();
    assert!(ran.success(), "{ran}");
}

/// A low start of no program is refused at its spawn, as a start not low
/// is, under each backend: nothing runs to exit for it.
fn a_low_start_of_no_program_is_refused() {
    for backend in legs() {
        let root = tempfile::tempdir().unwrap();
        let dir = common::real(root.path());
        let slot = Slot::new(dir.join("log"), dir.join("pid"), Budget::Counted);
        for low in [false, true] {
            let start = Start {
                argv: Vec::new(),
                low,
                ..tree_in(&dir, Confine::sandboxed(backend, policy(&dir)), "")
            };
            match slot.start(start) {
                Err(why) => assert_eq!(
                    why,
                    NotStarted::Spawn("no program".into()),
                    "{backend:?}, low {low}"
                ),
                Ok(running) => panic!("{backend:?}, low {low}: started pid {}", running.pid),
            }
        }
    }
}

/// A program whose tree holds past its ceiling's memory, its child the
/// holder: ended with the ceiling's sentence, the end counted, and its tree
/// gone. Unconfined, and under the host's backend; small figures.
fn a_sidecar_past_its_ceiling_is_ended_with_the_sentence() {
    let ceiling = Ceiling {
        footprint: 64 << 20,
        ..Ceiling::SIDECAR
    };
    for backend in legs() {
        let root = tempfile::tempdir().unwrap();
        let dir = common::real(root.path());
        let token = token(&format!("heavy-{}", backend.name()).replace(' ', "-"));
        let slot = Slot::new(dir.join("log"), dir.join("pid"), Budget::Counted);
        let mut start = tree_in(&dir, Confine::sandboxed(backend, policy(&dir)), &token);
        start.argv[1] = "heavy".into();
        start.ceiling = Some(ceiling);
        let mut running = slot.start(start).unwrap();
        let printed = pids(&mut running);
        #[cfg(target_os = "linux")]
        let tree = holding(&token);
        #[cfg(not(target_os = "linux"))]
        let tree = printed.to_vec();
        // The ceiling's kill may land before this look, leaving none to find.
        assert!(
            tree.len() == 2 || tree.is_empty(),
            "{backend:?}: {printed:?} {tree:?}"
        );
        block_on(async {
            let Ok(end) = tokio::time::timeout(HANG, running.ended()).await else {
                let _ = tokio::time::timeout(HANG, running.stop(Duration::ZERO)).await;
                panic!("{backend:?}: no end in the hang guard");
            };
            assert_eq!(
                end.breach.as_deref().map(common::unmeasured).as_deref(),
                Some("ceiling: memory past 64 MiB"),
                "{backend:?}: {end:?}"
            );
            assert!(
                matches!(end.held, Some(Held::Owed(_))),
                "{backend:?}: a breach counts: {end:?}"
            );
        });
        alive::until_gone(&tree);
    }
}

/// A program whose holder's parent has exited, so the holder is reparented
/// out of the program's tree but stays in its group: ended with the
/// ceiling's sentence. Unconfined, and under the host's backend (whose
/// reaper is in the tree on Linux); small figures.
#[cfg(unix)]
fn a_ceiling_counts_a_descendant_whose_parent_exited() {
    let ceiling = Ceiling {
        footprint: 64 << 20,
        ..Ceiling::SIDECAR
    };
    for backend in legs() {
        let root = tempfile::tempdir().unwrap();
        let dir = common::real(root.path());
        let token = token(&format!("orphan-{}", backend.name()).replace(' ', "-"));
        let slot = Slot::new(dir.join("log"), dir.join("pid"), Budget::Counted);
        let mut start = tree_in(&dir, Confine::sandboxed(backend, policy(&dir)), &token);
        start.argv[1] = "orphan".into();
        start.ceiling = Some(ceiling);
        let mut running = slot.start(start).unwrap();
        let printed = pids(&mut running);
        #[cfg(target_os = "linux")]
        let tree = holding(&token);
        #[cfg(not(target_os = "linux"))]
        let tree = printed.to_vec();
        // The ceiling's kill may land before this look, leaving none to find.
        assert!(
            tree.len() == 2 || tree.is_empty(),
            "{backend:?}: {printed:?} {tree:?}"
        );
        block_on(async {
            // Past the hang guard the stop's group kill ends the holder too.
            let Ok(end) = tokio::time::timeout(HANG, running.ended()).await else {
                let _ = tokio::time::timeout(HANG, running.stop(Duration::ZERO)).await;
                panic!("{backend:?}: no end in the hang guard");
            };
            assert_eq!(
                end.breach.as_deref().map(common::unmeasured).as_deref(),
                Some("ceiling: memory past 64 MiB"),
                "{backend:?}: {end:?}"
            );
        });
        alive::until_gone(&tree);
    }
}
