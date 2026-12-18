//! The window against Robinhood (the contract: `taji-live`'s header):
//! `cargo build -p taji-robinhood-window`, then `TAJI_ROBINHOOD_WINDOW_STATE=<dir> cargo test -p taji-robinhood --lib
//! window::live_tests -- --ignored --test-threads=1`. `<dir>` is a state dir of its own, never your Taji's, whose
//! `robinhood-window/profile` a person signed in to Robinhood once, by hand: a kernel on it
//! (`TAJI_STATE_DIR=<dir>`) with the window option on, or a run of this test, whose window shows while signed out.
//! The test enters no credential and reads none. Without the variable it prints SKIP and passes.
//!
//! The window as the kernel's supervisor runs it, its launcher the helper built beside this test: the window started,
//! BTC/USD's live 1m bars asked once it is ready, one bar within 90 s; the window stopped, then the helper and every
//! Chrome process of the profile gone within 10 s. Reads only.

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use taji_plugin::BoxFuture;
use taji_plugin::launch::{Ended, Launch, Refused, Run, Sidecar};
use taji_plugin::vendor::brokerage::traits::LiveStream;
use taji_plugin::vendor::brokerage::{BarEvent, Subject};
use taji_plugin::vendor::types::Timeframe;
use tokio::sync::{broadcast, oneshot, watch};
use tokio::time::{Instant, sleep, timeout};

use super::Shared;
use super::stream::WindowStream;

const STATE: &str = "TAJI_ROBINHOOD_WINDOW_STATE";
const HELPER: &str = "taji-robinhood-window";
const BAR: Duration = Duration::from_secs(90);
const GONE: Duration = Duration::from_secs(10);
/// The supervisor's own end: stdin closed, then this, then the helper killed.
const GRACE: Duration = Duration::from_secs(10);

fn cell(outcome: &str) {
    taji_live::cell(crate::ID, "crypto", "bars_1m", outcome);
}

/// The helper `cargo build -p taji-robinhood-window` put in the target's profile dir, the nearest of this test's
/// binary's ancestors that holds it.
fn helper() -> PathBuf {
    let exe = std::env::current_exe().expect("the test's path");
    let name = format!("{HELPER}{}", std::env::consts::EXE_SUFFIX);
    exe.ancestors()
        .skip(1)
        .map(|dir| dir.join(&name))
        .find(|helper| helper.is_file())
        .unwrap_or_else(|| panic!("no {name} above {}: cargo build -p {HELPER}", exe.display()))
}

/// The kernel's supervisor, for the one `window` row: each start runs the helper, its end watched in `ends`.
struct Helper {
    program: PathBuf,
    ends: Mutex<Vec<watch::Receiver<Option<Ended>>>>,
}

impl Launch for Helper {
    fn start(&self, sidecar: &str, args: Vec<String>) -> BoxFuture<'static, Result<Run, Refused>> {
        assert_eq!(sidecar, "window");
        let (ended, end) = watch::channel(None);
        self.ends.lock().unwrap().push(end);
        let program = self.program.clone();
        Box::pin(async move {
            let mut child = tokio::process::Command::new(&program)
                .args(&args)
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::inherit())
                .spawn()
                .map_err(|e| Refused::Missing(format!("{}: {e}", program.display())))?;
            let stdin = child.stdin.take().expect("its stdin");
            let stdout = child.stdout.take().expect("its stdout");
            let (exited, exit) = oneshot::channel();
            let (kill, mut asked) = oneshot::channel::<Duration>();
            tokio::spawn(async move {
                let status = tokio::select! {
                    status = child.wait() => status,
                    within = &mut asked => match timeout(within.unwrap_or(GRACE), child.wait()).await {
                        Ok(status) => status,
                        Err(_) => {
                            let _ = child.start_kill();
                            child.wait().await
                        }
                    },
                };
                let end = Ended {
                    status: status.ok().and_then(|status| status.code()),
                    why: None,
                };
                ended.send_replace(Some(end.clone()));
                let _ = exited.send(end);
            });
            Ok(Run::from_parts(stdin, stdout, exit, kill))
        })
    }

    fn anew(&self, sidecar: &str) {
        assert_eq!(sidecar, "window");
    }
}

/// Whether a process runs with `profile` in its arguments: Chrome's, each on `--user-data-dir=<profile>`.
fn chrome_on(profile: &Path) -> bool {
    let found = std::process::Command::new("pgrep")
        .arg("-f")
        .arg(profile)
        .stdout(Stdio::null())
        .status()
        .expect("pgrep");
    found.success()
}

/// The first live bar of `rx`, until `deadline`; `None` once the window lapses its subscription.
async fn first_bar(rx: &mut broadcast::Receiver<BarEvent>, deadline: Instant) -> Option<BarEvent> {
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        match timeout(left, rx.recv()).await {
            Ok(Ok(event @ BarEvent::Live(_))) => return Some(event),
            Ok(Ok(_) | Err(broadcast::error::RecvError::Lagged(_))) => {}
            Ok(Err(broadcast::error::RecvError::Closed)) | Err(_) => return None,
        }
    }
}

#[tokio::test]
#[ignore = "opens Chrome on a profile signed in to Robinhood: needs TAJI_ROBINHOOD_WINDOW_STATE"]
async fn crypto_bars_1m() {
    let Some(state) = std::env::var_os(STATE).filter(|dir| !dir.is_empty()) else {
        taji_live::note("SKIP: TAJI_ROBINHOOD_WINDOW_STATE unset");
        cell("SKIP TAJI_ROBINHOOD_WINDOW_STATE unset");
        return;
    };
    let state = PathBuf::from(state);
    assert!(state.is_dir(), "{STATE} names no directory");
    let launch = Arc::new(Helper {
        program: helper(),
        ends: Mutex::default(),
    });
    let sidecar = Sidecar::new("window", launch.clone());
    let shared = Arc::new(Shared::new(sidecar, state.join("robinhood-window")));
    let stream = Arc::new(WindowStream::window(shared.end()));
    shared.seat(&stream);
    let btc: Subject = "crypto:BTC/USD".parse().expect("a subject");

    shared.start(|task| tokio::spawn(task).abort_handle(), || {}, |_| {});
    let deadline = Instant::now() + BAR;
    let mut why = None;
    let bar = loop {
        if Instant::now() >= deadline {
            break None;
        }
        // A subscription before ready lapses with each state the window passes, so one is asked once it is ready.
        if let Some(down) = shared.down() {
            why = Some(down.reason);
            sleep(Duration::from_millis(250)).await;
            continue;
        }
        let mut rx = (stream
            .subscribe_bars(&btc, Timeframe::OneMinute, None)
            .await)
            .expect("BTC/USD's 1m bars");
        if let Some(bar) = first_bar(&mut rx, deadline).await {
            break Some(bar);
        }
    };
    let down = shared.down().map(|down| down.reason);
    shared.stop();

    let profile = state.join("robinhood-window/profile");
    let off = Instant::now();
    let mut ends: Vec<_> = launch.ends.lock().unwrap().clone();
    for end in &mut ends {
        let ended = timeout(GONE, end.wait_for(Option::is_some)).await;
        assert!(
            ended.is_ok(),
            "the helper still runs 10 s after the window stops"
        );
    }
    while chrome_on(&profile) {
        assert!(
            off.elapsed() < GONE,
            "Chrome on {} still runs 10 s after the window stops",
            profile.display()
        );
        sleep(Duration::from_millis(250)).await;
    }

    let Some(BarEvent::Live(bar)) = bar else {
        let why = down
            .or(why)
            .unwrap_or_else(|| "ready, but no bar came".into());
        cell("FAIL no_bar");
        panic!("no BTC/USD 1m bar within 90 s of the start: {why}");
    };
    assert_eq!(
        (bar.symbol, bar.timeframe),
        (btc.key(), Timeframe::OneMinute)
    );
    assert!(bar.bar.close > rust_decimal::Decimal::ZERO, "{:?}", bar.bar);
    cell("PASS");
}
