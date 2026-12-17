//! One log line for each way a `taji` process ends: a panic, a terminating
//! signal, and the reason its own exit path names ([`exiting`]). A detached
//! kernel or window has no stderr anyone reads, so without these an exit
//! leaves no trace in its log.

/// Logs every panic, then runs the default hook, and logs and exits on SIGTERM,
/// SIGHUP and SIGINT (Windows: Ctrl-C, Ctrl-Break, console close and shutdown), unless [`quit_on_signal`] asked the loop to
/// end the process itself. Call once, after the logger is up.
pub fn install(process: &'static str) {
    let default = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let thread = std::thread::current();
        let line = format!(
            "{process} pid={}: panic on thread {}: {info}",
            std::process::id(),
            thread.name().unwrap_or("<unnamed>"),
        );
        log::error!("{}", line.replace('\n', " "));
        default(info);
    }));
    signals(process);
}

/// The one line an exit path writes before it returns or exits; the Agent
/// panel's adapter, in its own process group, would outlive the process otherwise.
pub fn exiting(process: &str, reason: &str) {
    crate::agent::kill_all();
    log::info!("{process} pid={} exiting: {reason}", std::process::id());
}

/// How long a quit waits for the runtime's tasks: dropping a runtime waits for
/// ever on one that never yields, and the state lock is held all the while.
const RUNTIME_WAIT: std::time::Duration = std::time::Duration::from_secs(10);

/// A runtime whose drop waits a bounded time, in its owner's drop order.
pub struct BoundedRuntime(Option<tokio::runtime::Runtime>, std::time::Duration);

impl BoundedRuntime {
    #[must_use]
    pub fn new(runtime: tokio::runtime::Runtime) -> Self {
        Self::with_wait(runtime, RUNTIME_WAIT)
    }

    /// [`Self::new`] with the drop's wait `wait` rather than [`RUNTIME_WAIT`].
    #[must_use]
    pub fn with_wait(runtime: tokio::runtime::Runtime, wait: std::time::Duration) -> Self {
        Self(Some(runtime), wait)
    }

    /// `future` to completion on this runtime; the drop then waits a bounded time.
    ///
    /// # Panics
    /// Never: the runtime is taken only by the drop.
    pub fn block_on<F: std::future::Future>(&self, future: F) -> F::Output {
        self.0
            .as_ref()
            .expect("held until the drop")
            .block_on(future)
    }

    /// # Panics
    /// Never: the runtime is taken only by the drop.
    #[must_use]
    pub fn handle(&self) -> &tokio::runtime::Handle {
        self.0.as_ref().expect("held until the drop").handle()
    }
}

impl Drop for BoundedRuntime {
    fn drop(&mut self) {
        if let Some(runtime) = self.0.take() {
            runtime.shutdown_timeout(self.1);
        }
    }
}

/// Ends the process with `code`, the log flushed, running no `atexit` handler:
/// a C++ library's static destructors beside a DuckDB read still on a worker
/// are a segfault on quit. Everything worth doing at an
/// exit is done by then, the Rust owners having dropped in `app`.
pub fn leave(code: i32) -> ! {
    use std::io::Write as _;
    log::logger().flush();
    let _ = std::io::stdout().flush();
    #[cfg(unix)]
    // SAFETY: `_exit` takes any status and does not return.
    unsafe {
        libc::_exit(code)
    }
    #[cfg(windows)]
    // SAFETY: the pseudo-handle of this process, which the call ends. `ExitProcess`
    // would run the DLL detach and CRT handlers this skips.
    #[allow(clippy::cast_sign_loss)]
    unsafe {
        use windows_sys::Win32::System::Threading::{GetCurrentProcess, TerminateProcess};
        TerminateProcess(GetCurrentProcess(), code as u32);
        std::process::abort()
    }
}

/// What the kernel's loop runs on a first signal, set once it can take one.
static QUIT: std::sync::OnceLock<Box<dyn Fn() + Send + Sync>> = std::sync::OnceLock::new();

/// How long a quit the loop was asked for on a signal may take before the
/// process leaves anyway: the runtimes' bounded drops, and the plugins' stop.
const QUIT_GRACE: std::time::Duration = std::time::Duration::from_secs(30);

/// Makes a first stop signal run `quit`, which asks the loop to
/// end as `ui/quit` does, so the quit flush, the final snapshot and the
/// plugins' stop run. A second signal, or [`QUIT_GRACE`] with the loop still
/// up, ends the process at once. Without it (a subcommand, or a signal before
/// the loop is up) the first signal ends it.
pub fn quit_on_signal(quit: impl Fn() + Send + Sync + 'static) {
    let _ = QUIT.set(Box::new(quit));
}

/// What a subcommand runs on the signal that ends it, set once.
static AT_SIGNAL: std::sync::Mutex<Option<Box<dyn FnOnce() + Send>>> = std::sync::Mutex::new(None);

/// Runs `stop` once on the signal that ends the process, before it leaves:
/// `plugin dev` stops the kernel it started, which runs in its own process
/// group and so hears no terminal's Ctrl-C.
pub fn at_signal(stop: impl FnOnce() + Send + 'static) {
    *AT_SIGNAL
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(Box::new(stop));
}

/// The signals that end a process by default, each with its name and the `n`
/// of the shell's `128 + n` it ends the process with.
#[cfg(unix)]
struct Heard {
    term: tokio::signal::unix::Signal,
    hup: tokio::signal::unix::Signal,
    int: tokio::signal::unix::Signal,
}

#[cfg(unix)]
impl Heard {
    fn new() -> std::io::Result<Self> {
        use tokio::signal::unix::{SignalKind, signal};
        Ok(Self {
            term: signal(SignalKind::terminate())?,
            hup: signal(SignalKind::hangup())?,
            int: signal(SignalKind::interrupt())?,
        })
    }

    async fn next(&mut self) -> (&'static str, i32) {
        tokio::select! {
            _ = self.term.recv() => ("SIGTERM", 15),
            _ = self.hup.recv() => ("SIGHUP", 1),
            _ = self.int.recv() => ("SIGINT", 2),
        }
    }
}

/// Windows has no SIGTERM: a console's Ctrl-C and Ctrl-Break, its close and
/// the machine's shutdown are what it sends, numbered as the signals they
/// stand for. `taskkill /F` and Task Manager's End task send nothing.
#[cfg(windows)]
struct Heard {
    c: tokio::signal::windows::CtrlC,
    brk: tokio::signal::windows::CtrlBreak,
    close: tokio::signal::windows::CtrlClose,
    shutdown: tokio::signal::windows::CtrlShutdown,
}

#[cfg(windows)]
impl Heard {
    fn new() -> std::io::Result<Self> {
        use tokio::signal::windows;
        Ok(Self {
            c: windows::ctrl_c()?,
            brk: windows::ctrl_break()?,
            close: windows::ctrl_close()?,
            shutdown: windows::ctrl_shutdown()?,
        })
    }

    async fn next(&mut self) -> (&'static str, i32) {
        tokio::select! {
            _ = self.c.recv() => ("CTRL_C", 2),
            _ = self.brk.recv() => ("CTRL_BREAK", 3),
            _ = self.close.recv() => ("CTRL_CLOSE", 1),
            _ = self.shutdown.recv() => ("CTRL_SHUTDOWN", 15),
        }
    }
}

/// A thread waiting on the signals that end a process by default; the first
/// is logged and ends it with the shell's `128 + n`, after [`quit_on_signal`]'s
/// quit where one was set and [`at_signal`]'s stop.
fn signals(process: &'static str) {
    let spawned = std::thread::Builder::new()
        .name("exit-trace".into())
        .spawn(move || {
            let runtime = match tokio::runtime::Builder::new_current_thread()
                .enable_io()
                .enable_time()
                .build()
            {
                Ok(runtime) => runtime,
                Err(e) => return log::warn!("{process}: no signal trace ({e})"),
            };
            runtime.block_on(async {
                let Ok(mut heard) = Heard::new() else {
                    return log::warn!("{process}: no signal trace (registration failed)");
                };
                let (mut name, mut number) = heard.next().await;
                if let Some(quit) = QUIT.get() {
                    log::info!("{process} pid={}: {name}: quitting", std::process::id());
                    quit();
                    let again = tokio::time::timeout(QUIT_GRACE, heard.next()).await;
                    if let Ok(second) = again {
                        (name, number) = second;
                    }
                }
                let stop = AT_SIGNAL
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .take();
                if let Some(stop) = stop {
                    stop();
                }
                exiting(process, name);
                leave(128 + number);
            });
        });
    if let Err(e) = spawned {
        log::warn!("{process}: no signal trace ({e})");
    }
}

/// Ends the process if it is dropped while a panic unwinds: held by the thread
/// a kernel cannot run without, so its panic ends the process with a line in
/// the log rather than leaving a loop that serves frozen data.
pub struct EndsOnPanic(pub &'static str, pub &'static str);

impl Drop for EndsOnPanic {
    fn drop(&mut self) {
        if std::thread::panicking() {
            exiting(self.0, &format!("{} panicked", self.1));
            leave(1);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;
    use taji_types::testing::HANG;

    /// Returns once the signal thread has taken over SIGTERM: a signal sent
    /// before then ends the process with no line.
    #[cfg(unix)]
    fn heard() {
        taji_types::testing::until("SIGTERM taken over", || {
            let mut current: libc::sigaction;
            // SAFETY: a zeroed `sigaction` is a valid out-parameter; a null new action only reads.
            let read = unsafe {
                current = std::mem::zeroed();
                libc::sigaction(libc::SIGTERM, std::ptr::null(), &mut current)
            };
            assert_eq!(read, 0);
            current.sa_sigaction != libc::SIG_DFL
        });
    }

    /// Runs [`child`] in a fresh test process with `induce`, logging to a file,
    /// and answers that file once the child is gone.
    fn induced(induce: &str) -> String {
        let dir = tempfile::tempdir().unwrap();
        let log = dir.path().join("taji.log");
        let status = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "exit_trace::tests::child",
                "--exact",
                "--ignored",
                "--nocapture",
            ])
            .env("TAJI_EXIT_TRACE_INDUCE", induce)
            .env("TAJI_EXIT_TRACE_LOG", &log)
            .status()
            .unwrap();
        assert!(!status.success(), "{induce}: the child must not exit clean");
        std::fs::read_to_string(&log).unwrap()
    }

    #[test]
    fn a_panic_leaves_its_line() {
        let log = induced("panic");
        assert!(
            log.contains("taji-test pid=")
                && log.contains("panic on thread doomed: panicked at")
                && log.contains("the induced panic"),
            "{log}"
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_sigterm_leaves_its_line() {
        let log = induced("sigterm");
        assert!(log.contains("exiting: SIGTERM"), "{log}");
    }

    /// A first signal runs the loop's quit and leaves the process up; a second
    /// ends it with the shell's `128 + n`.
    #[cfg(unix)]
    #[test]
    fn a_first_signal_asks_the_loop_to_quit_and_a_second_ends_the_process() {
        let dir = tempfile::tempdir().unwrap();
        let log = dir.path().join("taji.log");
        let status = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "exit_trace::tests::child",
                "--exact",
                "--ignored",
                "--nocapture",
            ])
            .env("TAJI_EXIT_TRACE_INDUCE", "quits")
            .env("TAJI_EXIT_TRACE_LOG", &log)
            .status()
            .unwrap();
        assert_eq!(status.code(), Some(128 + 15), "the second signal's code");
        let log = std::fs::read_to_string(&log).unwrap();
        assert!(log.contains("the loop was asked to quit"), "{log}");
        assert!(
            log.contains("still up after the first"),
            "the process outlived the first signal: {log}"
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_signal_runs_the_stop_at_signal_set_before_it_leaves() {
        let log = induced("at_signal");
        let stopped = log.find("the stop ran");
        assert!(
            stopped.is_some_and(|at| log[at..].contains("exiting: SIGTERM")),
            "{log}"
        );
    }

    /// A panic on a thread that holds [`super::EndsOnPanic`] ends the process.
    #[test]
    fn a_panic_on_a_thread_the_kernel_needs_ends_the_process() {
        let log = induced("needed");
        assert!(log.contains("exiting: the pipeline panicked"), "{log}");
    }

    /// A task that never yields does not hold a quit: the runtime's drop returns.
    #[test]
    fn a_runtime_with_a_stuck_task_still_drops() {
        use std::sync::Arc;
        use std::sync::atomic::{AtomicBool, Ordering};
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let (stop, spinning) = (
            Arc::new(AtomicBool::new(false)),
            Arc::new(AtomicBool::new(false)),
        );
        let (stops, spins) = (stop.clone(), spinning.clone());
        runtime.spawn(async move {
            spins.store(true, Ordering::SeqCst);
            while !stops.load(Ordering::SeqCst) {
                std::hint::spin_loop();
            }
        });
        while !spinning.load(Ordering::SeqCst) {
            std::thread::yield_now();
        }
        let (done, dropped) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            drop(super::BoundedRuntime::with_wait(
                runtime,
                Duration::from_millis(100),
            ));
            let _ = done.send(());
        });
        let answered = dropped.recv_timeout(HANG);
        stop.store(true, Ordering::SeqCst);
        assert!(answered.is_ok(), "the drop hung behind a stuck task");
    }

    /// A leave runs no `atexit` handler, where a C++ library's destructors live:
    /// a DuckDB read still running beside them is the segfault this prevents.
    #[cfg(unix)]
    #[test]
    fn a_leave_runs_no_destructors() {
        let dir = tempfile::tempdir().unwrap();
        let log = dir.path().join("taji.log");
        let status = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "exit_trace::tests::child",
                "--exact",
                "--ignored",
                "--nocapture",
            ])
            .env("TAJI_EXIT_TRACE_INDUCE", "leave")
            .env("TAJI_EXIT_TRACE_LOG", &log)
            .status()
            .unwrap();
        assert_eq!(status.code(), Some(7), "the code it was given");
        let log = std::fs::read_to_string(&log).unwrap();
        assert!(log.contains("before the leave"), "the log flushed: {log}");
        assert!(!log.contains("a destructor ran"), "{log}");
    }

    /// Reached only by re-exec from [`induced`]; bare, it does nothing.
    #[test]
    #[ignore = "spawned by the exit_trace tests"]
    fn child() {
        let (Ok(induce), Ok(log)) = (
            std::env::var("TAJI_EXIT_TRACE_INDUCE"),
            std::env::var("TAJI_EXIT_TRACE_LOG"),
        ) else {
            return;
        };
        let file = std::fs::File::create(log).unwrap();
        env_logger::Builder::new()
            .filter_level(log::LevelFilter::Info)
            .target(env_logger::Target::Pipe(Box::new(file)))
            .init();
        super::install("taji-test");
        match induce.as_str() {
            "panic" => {
                let doomed = std::thread::Builder::new()
                    .name("doomed".into())
                    .spawn(|| panic!("the induced panic"))
                    .unwrap();
                assert!(doomed.join().is_err());
                std::process::exit(1);
            }
            #[cfg(unix)]
            "sigterm" => {
                heard();
                std::process::Command::new("kill")
                    .args(["-TERM", &std::process::id().to_string()])
                    .status()
                    .unwrap();
                std::thread::sleep(HANG);
            }
            #[cfg(unix)]
            "at_signal" => {
                super::at_signal(|| log::info!("the stop ran"));
                heard();
                std::process::Command::new("kill")
                    .args(["-TERM", &std::process::id().to_string()])
                    .status()
                    .unwrap();
                std::thread::sleep(HANG);
            }
            "needed" => {
                let doomed = std::thread::Builder::new()
                    .name("doomed".into())
                    .spawn(|| {
                        let _ends = super::EndsOnPanic("taji-test", "the pipeline");
                        panic!("the induced panic");
                    })
                    .unwrap();
                assert!(doomed.join().is_err());
                std::process::exit(1);
            }
            #[cfg(unix)]
            "quits" => {
                let (quit, asked) = std::sync::mpsc::channel();
                super::quit_on_signal(move || {
                    log::info!("the loop was asked to quit");
                    let _ = quit.send(());
                });
                let kill = || {
                    std::process::Command::new("kill")
                        .args(["-TERM", &std::process::id().to_string()])
                        .status()
                        .unwrap();
                };
                heard();
                kill();
                asked.recv_timeout(HANG).unwrap();
                log::info!("still up after the first");
                log::logger().flush();
                kill();
                std::thread::sleep(HANG);
            }
            #[cfg(unix)]
            "leave" => {
                extern "C" fn destructor() {
                    log::error!("a destructor ran");
                }
                // SAFETY: registers a plain function that outlives the process.
                assert_eq!(unsafe { libc::atexit(destructor) }, 0);
                log::info!("before the leave");
                super::leave(7);
            }
            other => panic!("no induce {other}"),
        }
    }
}
