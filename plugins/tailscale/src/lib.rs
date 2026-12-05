//! Remote Control over Tailscale Funnel: the `taji-tailscale` sidecar (`sidecar/main.go`, whose header is the
//! protocol) joins the user's tailnet over `<state dir>/tailscale/` and serves the kernel's second listener. `link`
//! spawns it and returns once it answers from the internet, leaving it serving for `run`.

#![forbid(unsafe_code)]

use std::ffi::OsString;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::Mutex;
use std::time::Duration;

use serde::Deserialize;
use serde::de::IgnoredAny;
use taji_plugin::remote::{Reached, Remote};
use taji_plugin::report::{Failed, Report};
use taji_plugin::{Build, Manifest, Plugin, async_trait, state_dir};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader, Lines};
use tokio::process::{Child, ChildStdout, Command};

/// The page the sidecar serves while the kernel does not answer.
const OFFLINE: &str = include_str!("../../../ui/public/offline.html");
/// Open Terminal's strip (`open_terminal/tunnel.py:191`): nothing of Taji's or Tailscale's own reaches tsnet.
const STRIPPED: [&str; 3] = ["TAJI_", "TS_", "TAILSCALE_"];
const SIGNED_OUT: &str = "signed_out";
const UNANSWERED: &str = "unanswered";
const STOPPED: &str = "stopped";
/// A respawn's wait doubles from 1 s to this.
const RESPAWN_CAP: Duration = Duration::from_secs(60);
/// A sidecar that ran this long starts the waits over (Kubernetes' CrashLoopBackOff reset).
const RESPAWN_RESET: Duration = Duration::from_secs(600);
/// How long a closing sidecar has to exit before it is killed: tsnet's `Close` bounds its log flush and LocalAPI
/// shutdown at 5 s (`tsnet/tsnet.go:665`, v1.104.7), and closes the control connection beside them.
const GRACE: Duration = Duration::from_secs(10);

pub struct Tailscale {
    sidecar: PathBuf,
    dir: PathBuf,
    /// The sidecar's process, from its spawn until it is closed. Every spawn closes the last first, so no two tsnets
    /// share the state dir.
    live: tokio::sync::Mutex<Option<Child>>,
    /// The events of what `link` left serving, until `run` takes them.
    held: Mutex<Option<Events>>,
    grace: Duration,
}

impl Default for Tailscale {
    /// The sidecar: `TAJI_TAILSCALE_SIDECAR` in dev, else `taji-tailscale` beside the kernel.
    fn default() -> Self {
        let sidecar = std::env::var_os("TAJI_TAILSCALE_SIDECAR")
            .map(PathBuf::from)
            .unwrap_or_else(|| {
                std::env::current_exe()
                    .unwrap_or_default()
                    .with_file_name(format!("taji-tailscale{}", std::env::consts::EXE_SUFFIX))
            });
        Self::at(sidecar, state_dir().join("tailscale"))
    }
}

impl Tailscale {
    pub fn at(sidecar: PathBuf, dir: PathBuf) -> Self {
        Self {
            sidecar,
            dir,
            live: tokio::sync::Mutex::default(),
            held: Mutex::default(),
            grace: GRACE,
        }
    }

    async fn spawn(&self, to: SocketAddr) -> Result<Events, Failed> {
        self.spawn_over(&mut *self.live.lock().await, to).await
    }

    /// `live` closed, then a new sidecar spawned into it.
    async fn spawn_over(&self, live: &mut Option<Child>, to: SocketAddr) -> Result<Events, Failed> {
        self.close(live).await;
        let (child, events) = self.spawn_in(to, std::env::vars_os())?;
        *live = Some(child);
        Ok(events)
    }

    /// Ends `live` as tsnet asks: its stdin's EOF runs `ts.Close()`, which closes the node's control connection.
    /// A sidecar still running after `grace` is killed. Returns once it has exited; a task dropped meanwhile leaves
    /// it in `live` for the next close.
    async fn close(&self, live: &mut Option<Child>) {
        self.held.lock().expect("held").take();
        let Some(child) = live else { return };
        drop(child.stdin.take());
        if tokio::time::timeout(self.grace, child.wait())
            .await
            .is_err()
        {
            // `kill_on_drop` kills it again as `live` lets it go, should this kill fail.
            let _ = child.kill().await;
        }
        *live = None;
    }

    /// The sidecar under `env`, less [`STRIPPED`], with the offline page written where it reads it; its stdin stays
    /// on the child, held open: EOF is the sidecar's word to exit.
    fn spawn_in(
        &self,
        to: SocketAddr,
        env: impl IntoIterator<Item = (OsString, OsString)>,
    ) -> Result<(Child, Events), Failed> {
        std::fs::create_dir_all(&self.dir).map_err(unreached)?;
        let offline = self.dir.join("offline.html");
        std::fs::write(&offline, OFFLINE).map_err(unreached)?;
        // tsnet's log, the only account of a stuck arm; each spawn starts it anew and keeps the last as `.1`, which
        // holds a respawn's cause. The owner's alone: it holds the sign-in URL, which signs `taji` into whoever opens
        // it first.
        let path = self.dir.join("sidecar.log");
        match std::fs::rename(&path, self.dir.join("sidecar.log.1")) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(unreached(e)),
            _ => {}
        }
        let mut log = std::fs::OpenOptions::new();
        log.write(true).create(true).truncate(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut log, 0o600);
        let log = log.open(path).map_err(unreached)?;
        let env = env.into_iter().filter(|(name, _)| {
            let name = name.to_string_lossy();
            !STRIPPED.iter().any(|prefix| name.starts_with(prefix))
        });
        let mut child = Command::new(&self.sidecar)
            .arg("--dir")
            .arg(&self.dir)
            .arg("--to")
            .arg(to.to_string())
            .arg("--offline")
            .arg(&offline)
            .env_clear()
            .envs(env)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(log)
            .kill_on_drop(true)
            .spawn()
            .map_err(|e| {
                Failed::Unreached(format!(
                    "Taji could not start its Tailscale sidecar ({}): {e}",
                    self.sidecar.display()
                ))
            })?;
        let events = BufReader::new(child.stdout.take().expect("piped stdout")).lines();
        Ok((child, events))
    }

    /// `run`'s loop: serves until a failure ends it, which leaves its sidecar to `run` to close.
    async fn serve(&self, to: SocketAddr, report: &Report) -> Failed {
        let held = self.held.lock().expect("held").take();
        let mut events = match held {
            Some(events) => events,
            None => match self.spawn(to).await {
                Ok(events) => events,
                Err(failed) => return failed,
            },
        };
        let mut wait = Duration::from_secs(1);
        loop {
            let born = tokio::time::Instant::now();
            let why = loop {
                match next(&mut events).await {
                    None => break "Tailscale's sidecar stopped".to_string(),
                    // A sign-in asked at a relaunch: nobody is at the form, so the next `link` asks it.
                    Some(Event::Auth(_)) => return Failed::Word(SIGNED_OUT.into()),
                    // The probe judges a link: the door keeps serving, but only `up` proves the name answers again.
                    Some(Event::Failed { word, say }) if word == UNANSWERED => {
                        report.reconnecting(format!("Tailscale: {say}"));
                    }
                    Some(Event::Up(_)) => report.serving(),
                    Some(event) => match hear(event, report) {
                        Some(Err(Failed::Unreached(why))) => break why,
                        Some(Err(failed)) => return failed,
                        _ => {}
                    },
                }
            };
            report.reconnecting(why);
            // Gone before the wait, so a lost node's control connection is closed, not cut, before the next opens.
            self.stop().await;
            if born.elapsed() >= RESPAWN_RESET {
                wait = Duration::from_secs(1);
            }
            tokio::time::sleep(wait).await;
            wait = (wait * 2).min(RESPAWN_CAP);
            events = match self.spawn(to).await {
                Ok(events) => events,
                Err(failed) => return failed,
            };
        }
    }
}

impl Plugin for Tailscale {
    fn manifest(&self) -> Manifest {
        Manifest::parse(include_str!("../taji-plugin.toml"))
    }

    fn build(&self, b: &mut Build) {
        b.remote(Self::default());
        b.mark(include_bytes!("../ui/mark.svg").as_slice());
    }
}

#[async_trait]
impl Remote for Tailscale {
    fn id(&self) -> &'static str {
        "tailscale"
    }

    fn name(&self) -> &'static str {
        "Tailscale"
    }

    async fn link(&self, to: SocketAddr, report: &Report) -> Result<Reached, Failed> {
        report.at("account");
        let mut events = self.spawn(to).await?;
        let end = loop {
            // The sidecar exited; why is in `sidecar.log`.
            let Some(event) = next(&mut events).await else {
                break Err(Failed::Word(STOPPED.into()));
            };
            if let Some(end) = hear(event, report) {
                break end;
            }
        };
        match end {
            Ok(_) => *self.held.lock().expect("held") = Some(events),
            Err(_) => self.stop().await,
        }
        end
    }

    async fn run(&self, to: SocketAddr, report: &Report) -> Failed {
        let failed = self.serve(to, report).await;
        self.stop().await;
        failed
    }

    async fn stop(&self) {
        self.close(&mut *self.live.lock().await).await;
    }

    async fn unlink(&self) -> Result<(), Failed> {
        let mut live = self.live.lock().await;
        let held = self.held.lock().expect("held").take();
        let mut events = match held {
            Some(events) => events,
            // Logging out serves nothing, so the sidecar spawned for it forwards nowhere.
            None => (self.spawn_over(&mut live, SocketAddr::from(([127, 0, 0, 1], 0)))).await?,
        };
        let child = live.as_mut().expect("held events are the live sidecar's");
        let stdin = child.stdin.as_mut().expect("a live sidecar's stdin");
        stdin.write_all(b"logout\n").await.map_err(unreached)?;
        while next(&mut events).await.is_some() {}
        let status = child.wait().await.map_err(unreached)?;
        *live = None;
        if !status.success() {
            return Err(Failed::Unreached(format!(
                "Tailscale's sidecar exited ({status}) before signing Taji out."
            )));
        }
        std::fs::remove_dir_all(&self.dir).map_err(unreached)
    }
}

/// A sidecar's stdout, an event a line.
type Events = Lines<BufReader<ChildStdout>>;

/// The next event; `None` once stdout closes. A line that is no event is not the protocol's.
async fn next(lines: &mut Events) -> Option<Event> {
    loop {
        let line = lines.next_line().await.ok()??;
        if let Ok(event) = serde_json::from_str(&line) {
            return Some(event);
        }
    }
}

/// `event` told to `report`; `Some` once it ends a link.
fn hear(event: Event, report: &Report) -> Option<Result<Reached, Failed>> {
    match event {
        Event::Auth(url) => {
            report.at("account");
            report.open(url);
        }
        Event::Consent(url) => {
            report.at("public");
            report.open(url);
        }
        Event::Resolving(_) => report.at("address"),
        Event::Up(up) => {
            return Some(Ok(Reached {
                host: up.host,
                owner: up.login,
                expires_utc: up.expires_utc,
            }));
        }
        Event::Failed { word, say } => {
            // A named word stands on the manifest step whose `fails` names it, with the manifest's sentence.
            return Some(Err(match word.as_str() {
                SIGNED_OUT | "not_allowed" | "unapproved" | UNANSWERED => Failed::Word(word),
                _ => Failed::Unreached(format!("Tailscale: {say}")),
            }));
        }
    }
    None
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum Event {
    Auth(String),
    Consent(String),
    Resolving(IgnoredAny),
    Up(Up),
    Failed { word: String, say: String },
}

#[derive(Deserialize)]
struct Up {
    host: String,
    login: String,
    expires_utc: Option<i64>,
}

fn unreached(e: impl std::fmt::Display) -> Failed {
    Failed::Unreached(format!("Tailscale's sidecar: {e}"))
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;
    use std::sync::Arc;
    use taji_plugin::report::Said;

    const AUTH: &str = "https://login.tailscale.com/a/3f9c2b17e40d5a";
    const FUNNEL: &str = "https://login.tailscale.com/f/funnel?node=nT7kq2CNTRL";
    const UP: &str = r#"{"up":{"host":"taji.tail-test.ts.net","login":"alex@example.com","expires_utc":1800000000}}"#;

    fn to() -> SocketAddr {
        SocketAddr::from(([127, 0, 0, 1], 4321))
    }

    /// A fake sidecar: `sh` logging its args and env, running `events`, then logging each command line until
    /// `logout` or `quit`.
    struct Fake {
        dir: tempfile::TempDir,
    }

    impl Fake {
        fn new(events: &[&str]) -> Self {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("taji-tailscale");
            let events: String = events.iter().map(|e| format!("{e}\n")).collect();
            std::fs::write(
                &path,
                format!(
                    "#!/bin/sh\nprintf '1\\n' >> \"$0.spawns\"\nprintf '%s\\n' \"$@\" > \"$0.args\"\nenv > \"$0.env\"\n{events}while IFS= read -r line; do\n  printf '%s\\n' \"$line\" >> \"$0.commands\"\n  case \"$line\" in logout|quit) exit 0;; esac\ndone\n"
                ),
            )
            .unwrap();
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
            Self { dir }
        }

        fn arm(&self) -> Tailscale {
            Tailscale::at(self.dir.path().join("taji-tailscale"), self.state())
        }

        fn state(&self) -> PathBuf {
            self.dir.path().join("state").join("tailscale")
        }

        fn log(&self, what: &str) -> Vec<String> {
            std::fs::read_to_string(self.dir.path().join(format!("taji-tailscale.{what}")))
                .unwrap_or_default()
                .lines()
                .map(String::from)
                .collect()
        }
    }

    /// The fake's `ts.Close()`: a moment's work after stdin's EOF, then `closed` logged and exit 0.
    const CLOSES: &str = r#"cat > /dev/null; sleep 0.2; echo closed >> "$0.order"; exit 0"#;

    fn say(line: &str) -> String {
        format!("echo '{line}'")
    }

    fn recording() -> (Report, Arc<Mutex<Vec<Said>>>) {
        let heard = Arc::new(Mutex::new(Vec::new()));
        let sink = heard.clone();
        (
            Report::new(move |said| sink.lock().unwrap().push(said)),
            heard,
        )
    }

    #[tokio::test]
    async fn link_reports_each_step_and_url_then_reaches_and_keeps_serving() {
        let fake = Fake::new(&[
            &say(&format!(r#"{{"auth":"{AUTH}"}}"#)),
            "echo 'not an event'",
            &say(&format!(r#"{{"consent":"{FUNNEL}"}}"#)),
            &say(r#"{"resolving":"taji.tail-test.ts.net"}"#),
            &say(UP),
        ]);
        let arm = fake.arm();
        let (report, heard) = recording();
        let reached = arm.link(to(), &report).await.unwrap();
        assert_eq!(
            (
                reached.host.as_str(),
                reached.owner.as_str(),
                reached.expires_utc
            ),
            (
                "taji.tail-test.ts.net",
                "alex@example.com",
                Some(1_800_000_000)
            )
        );
        assert_eq!(
            *heard.lock().unwrap(),
            [
                Said::At("account".into()),
                Said::At("account".into()),
                Said::Open(AUTH.into()),
                Said::At("public".into()),
                Said::Open(FUNNEL.into()),
                Said::At("address".into()),
            ]
        );
        let state = fake.state();
        let offline = state.join("offline.html");
        assert_eq!(
            fake.log("args"),
            [
                "--dir",
                state.to_str().unwrap(),
                "--to",
                "127.0.0.1:4321",
                "--offline",
                offline.to_str().unwrap(),
            ]
        );
        assert_eq!(std::fs::read_to_string(offline).unwrap(), OFFLINE);
        assert!(arm.held.lock().unwrap().is_some(), "link keeps its sidecar");
    }

    #[tokio::test]
    async fn link_fails_with_the_sidecars_word() {
        for (event, want) in [
            (
                r#"{"failed":{"word":"signed_out","say":"logged out"}}"#,
                "signed_out",
            ),
            (
                r#"{"failed":{"word":"not_allowed","say":"Ask your admin."}}"#,
                "not_allowed",
            ),
            (
                r#"{"failed":{"word":"unapproved","say":"needs approval"}}"#,
                "unapproved",
            ),
            (
                r#"{"failed":{"word":"unanswered","say":"no answer"}}"#,
                "unanswered",
            ),
            (
                r#"{"failed":{"word":"broken","say":"no tun"}}"#,
                "unreached",
            ),
            ("exit 3", STOPPED),
        ] {
            let line = if event.starts_with('{') {
                say(event)
            } else {
                event.into()
            };
            let fake = Fake::new(&[&line]);
            let arm = fake.arm();
            let failed = arm.link(to(), &Report::new(|_| {})).await.unwrap_err();
            let ok = match want {
                "unreached" => matches!(failed, Failed::Unreached(_)),
                word => matches!(&failed, Failed::Word(w) if w == word),
            };
            assert!(ok, "{event}: {failed:?}");
            assert!(arm.held.lock().unwrap().is_none());
        }
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn the_sidecars_log_is_the_owners_alone() {
        use std::os::unix::fs::PermissionsExt;
        let fake = Fake::new(&[&say(UP)]);
        let (_child, mut lines) = fake.arm().spawn_in(to(), std::env::vars_os()).unwrap();
        assert!(matches!(next(&mut lines).await, Some(Event::Up(_))));
        let mode = std::fs::metadata(fake.state().join("sidecar.log"))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o600);
    }

    #[tokio::test]
    async fn the_sidecars_env_holds_nothing_of_tajis_or_tailscales() {
        let fake = Fake::new(&[&say(UP)]);
        let env = [
            ("PATH", std::env::var("PATH").unwrap()),
            ("HOME", "/home/user".into()),
            ("TAJI_STATE_DIR", "/state".into()),
            ("TAJI_TAILSCALE_SIDECAR", "/bin/x".into()),
            ("TS_AUTHKEY", "tskey-auth-x".into()),
            ("TAILSCALE_USE_WIP_CODE", "1".into()),
            ("MY_TS_THING", "kept".into()),
        ]
        .map(|(k, v)| (OsString::from(k), OsString::from(v)));
        let (_child, mut lines) = fake.arm().spawn_in(to(), env).unwrap();
        assert!(matches!(next(&mut lines).await, Some(Event::Up(_))));
        let names: Vec<String> = (fake.log("env").into_iter())
            .filter_map(|line| Some(line.split_once('=')?.0.to_string()))
            .collect();
        assert!(names.contains(&"HOME".into()) && names.contains(&"MY_TS_THING".into()));
        let leaked: Vec<&String> = (names.iter())
            .filter(|n| STRIPPED.iter().any(|p| n.starts_with(p)))
            .collect();
        assert!(leaked.is_empty(), "{leaked:?}");
    }

    #[tokio::test]
    async fn unlink_sends_logout_and_removes_the_state_dir() {
        let fake = Fake::new(&[&say(UP)]);
        let arm = fake.arm();
        arm.link(to(), &Report::new(|_| {})).await.unwrap();
        assert!(fake.state().is_dir());
        arm.unlink().await.unwrap();
        assert_eq!(fake.log("commands"), ["logout"]);
        assert!(!fake.state().exists());

        let unheld = Fake::new(&[]);
        unheld.arm().unlink().await.unwrap();
        assert_eq!(unheld.log("commands"), ["logout"]);
        assert!(!unheld.state().exists());
    }

    #[tokio::test(start_paused = true)]
    async fn run_respawns_when_the_sidecar_exits_and_keeps_serving() {
        let fake = Fake::new(&[
            &say(UP),
            r#"if [ "$(wc -l < "$0.spawns")" -eq 1 ]; then exit 0; fi"#,
            &say(r#"{"resolving":"taji.tail-test.ts.net"}"#),
        ]);
        let arm = fake.arm();
        arm.link(to(), &Report::new(|_| {})).await.unwrap();
        let ready = Arc::new(tokio::sync::Notify::new());
        let notify = ready.clone();
        let report = Report::new(move |said| {
            if matches!(said, Said::At(s) if s == "address") {
                notify.notify_one();
            }
        });
        let mut task = tokio::spawn(async move { arm.run(to(), &report).await });
        tokio::select! {
            failed = &mut task => panic!("run returned {failed:?}"),
            () = ready.notified() => {}
        }
        assert!(!task.is_finished());
        assert_eq!(fake.log("spawns").len(), 2);
        task.abort();
        let _ = task.await;
    }

    /// `run` on `fake`, and a wait for the `n`th "address" it reports. No grace: paused time would leap it while a
    /// real exit is on its way.
    fn running(fake: &Fake) -> (tokio::task::JoinHandle<Failed>, Arc<tokio::sync::Semaphore>) {
        let arm = Tailscale {
            grace: Duration::ZERO,
            ..fake.arm()
        };
        let heard = Arc::new(tokio::sync::Semaphore::new(0));
        let add = heard.clone();
        let report = Report::new(move |said| {
            if matches!(said, Said::At(s) if s == "address") {
                add.add_permits(1);
            }
        });
        (
            tokio::spawn(async move { arm.run(to(), &report).await }),
            heard,
        )
    }

    async fn heard(task: &mut tokio::task::JoinHandle<Failed>, heard: &tokio::sync::Semaphore) {
        tokio::select! {
            failed = task => panic!("run returned {failed:?}"),
            permit = heard.acquire() => permit.unwrap().forget(),
        }
    }

    #[tokio::test(start_paused = true)]
    async fn run_respawns_forever_its_wait_doubling_to_a_minute() {
        let fake = Fake::new(&[
            r#"if [ "$(wc -l < "$0.spawns")" -le 8 ]; then exit 0; fi"#,
            &say(r#"{"resolving":"taji.tail-test.ts.net"}"#),
        ]);
        let start = tokio::time::Instant::now();
        let (mut task, address) = running(&fake);
        heard(&mut task, &address).await;
        assert_eq!(fake.log("spawns").len(), 9);
        assert_eq!(
            start.elapsed(),
            Duration::from_secs(1 + 2 + 4 + 8 + 16 + 32 + 60 + 60)
        );
        task.abort();
        let _ = task.await;
    }

    #[tokio::test(start_paused = true)]
    async fn a_sidecar_that_served_ten_minutes_starts_the_waits_over() {
        let fake = Fake::new(&[
            r#"n=$(wc -l < "$0.spawns")"#,
            r#"if [ "$n" -le 2 ]; then exit 0; fi"#,
            &say(r#"{"resolving":"taji.tail-test.ts.net"}"#),
            r#"if [ "$n" -eq 3 ]; then while [ ! -e "$0.go" ]; do sleep 0.01; done; exit 0; fi"#,
        ]);
        let start = tokio::time::Instant::now();
        let (mut task, address) = running(&fake);
        heard(&mut task, &address).await;
        assert_eq!(start.elapsed(), Duration::from_secs(1 + 2));
        tokio::time::advance(RESPAWN_RESET).await;
        std::fs::write(fake.dir.path().join("taji-tailscale.go"), "").unwrap();
        heard(&mut task, &address).await;
        assert_eq!(fake.log("spawns").len(), 4);
        assert_eq!(
            start.elapsed(),
            Duration::from_secs(1 + 2) + RESPAWN_RESET + Duration::from_secs(1)
        );
        task.abort();
        let _ = task.await;
    }

    #[tokio::test(start_paused = true)]
    async fn run_keeps_serving_while_the_public_name_does_not_answer() {
        // A respawn probes the name again; a network that blocks the probe must not end a working door.
        let fake = Fake::new(&[
            &say(r#"{"failed":{"word":"unanswered","say":"no answer"}}"#),
            r#"if [ "$(wc -l < "$0.spawns")" -eq 1 ]; then exit 0; fi"#,
            &say(r#"{"resolving":"taji.tail-test.ts.net"}"#),
        ]);
        let (mut task, address) = running(&fake);
        heard(&mut task, &address).await;
        assert_eq!(fake.log("spawns").len(), 2);
        task.abort();
        let _ = task.await;
    }

    #[tokio::test(start_paused = true)]
    async fn run_respawns_on_broken() {
        let fake = Fake::new(&[
            &format!(
                r#"if [ "$(wc -l < "$0.spawns")" -eq 1 ]; then {}; sleep 10; fi"#,
                say(r#"{"failed":{"word":"broken","say":"status poll failed"}}"#)
            ),
            &say(r#"{"resolving":"taji.tail-test.ts.net"}"#),
        ]);
        let (mut task, address) = running(&fake);
        heard(&mut task, &address).await;
        assert_eq!(fake.log("spawns").len(), 2);
        task.abort();
        let _ = task.await;
    }

    #[tokio::test]
    async fn a_lost_name_says_reconnecting_until_the_next_sidecar_is_up() {
        let fake = Fake::new(&[
            &format!(
                r#"if [ "$(wc -l < "$0.spawns")" -eq 1 ]; then {}; {CLOSES}; fi"#,
                say(
                    r#"{"failed":{"word":"lost","say":"taji.tail-test.ts.net stopped answering from the internet"}}"#
                )
            ),
            r#"echo spawned >> "$0.order""#,
            &say(UP),
        ]);
        let arm = fake.arm();
        let (says, mut said) = tokio::sync::mpsc::unbounded_channel();
        let report = Report::new(move |one| {
            if matches!(one, Said::Reconnecting(_) | Said::Serving) {
                let _ = says.send(one);
            }
        });
        let task = tokio::spawn(async move { arm.run(to(), &report).await });
        let mut next = async || {
            tokio::time::timeout(Duration::from_secs(10), said.recv())
                .await
                .ok()
                .flatten()
        };
        assert_eq!(
            next().await,
            Some(Said::Reconnecting(
                "Tailscale: taji.tail-test.ts.net stopped answering from the internet".into()
            ))
        );
        assert_eq!(next().await, Some(Said::Serving));
        assert_eq!(fake.log("spawns").len(), 2);
        assert_eq!(
            fake.log("order"),
            ["closed", "spawned"],
            "the lost sidecar closes before the next spawns"
        );
        task.abort();
        let _ = task.await;
    }

    #[tokio::test]
    async fn stop_closes_the_sidecar_and_returns_once_it_has_exited() {
        let fake = Fake::new(&[&say(UP), CLOSES]);
        let arm = fake.arm();
        arm.link(to(), &Report::new(|_| {})).await.unwrap();
        arm.stop().await;
        assert_eq!(fake.log("order"), ["closed"]);
    }

    #[tokio::test]
    async fn stop_kills_a_sidecar_still_running_after_the_grace() {
        let fake = Fake::new(&[&say(UP), "exec sleep 600"]);
        let arm = Tailscale {
            grace: Duration::from_millis(200),
            ..fake.arm()
        };
        arm.link(to(), &Report::new(|_| {})).await.unwrap();
        let pid = (arm.live.lock().await.as_ref().and_then(Child::id)).unwrap();
        arm.stop().await;
        let alive = std::process::Command::new("kill")
            .args(["-0", &pid.to_string()])
            .stderr(Stdio::null())
            .status()
            .unwrap();
        assert!(!alive.success(), "the sidecar outlived its grace");
        assert!(arm.live.lock().await.is_none());
    }

    #[tokio::test]
    async fn a_name_still_unanswered_after_a_respawn_stays_reconnecting() {
        let fake = Fake::new(&[
            &format!(
                r#"if [ "$(wc -l < "$0.spawns")" -eq 1 ]; then {}; {CLOSES}; fi"#,
                say(
                    r#"{"failed":{"word":"lost","say":"taji.tail-test.ts.net stopped answering from the internet"}}"#
                )
            ),
            &say(
                r#"{"failed":{"word":"unanswered","say":"taji.tail-test.ts.net did not answer from the internet"}}"#,
            ),
        ]);
        let arm = fake.arm();
        let (says, mut said) = tokio::sync::mpsc::unbounded_channel();
        let report = Report::new(move |one| {
            if matches!(one, Said::Reconnecting(_) | Said::Serving) {
                let _ = says.send(one);
            }
        });
        let task = tokio::spawn(async move { arm.run(to(), &report).await });
        let mut next = async || {
            tokio::time::timeout(Duration::from_secs(10), said.recv())
                .await
                .ok()
                .flatten()
        };
        assert!(matches!(next().await, Some(Said::Reconnecting(_))));
        assert_eq!(
            next().await,
            Some(Said::Reconnecting(
                "Tailscale: taji.tail-test.ts.net did not answer from the internet".into()
            )),
            "unproven is not serving"
        );
        task.abort();
        let _ = task.await;
    }

    #[tokio::test]
    async fn a_respawn_keeps_the_last_sidecars_log() {
        let fake = Fake::new(&[r#"echo "spawn $(($(wc -l < "$0.spawns")))" >&2"#, &say(UP)]);
        for _ in 0..2 {
            let (mut child, mut lines) = fake.arm().spawn_in(to(), std::env::vars_os()).unwrap();
            assert!(matches!(next(&mut lines).await, Some(Event::Up(_))));
            drop(child.stdin.take());
            child.wait().await.unwrap();
        }
        let read = |name: &str| std::fs::read_to_string(fake.state().join(name)).unwrap();
        assert_eq!(
            (read("sidecar.log.1"), read("sidecar.log")),
            ("spawn 1\n".into(), "spawn 2\n".into())
        );
    }

    #[tokio::test(start_paused = true)]
    async fn run_ends_at_once_on_signed_out_or_auth() {
        for event in [
            r#"{"failed":{"word":"signed_out","say":"the key expired"}}"#.to_string(),
            format!(r#"{{"auth":"{AUTH}"}}"#),
        ] {
            let fake = Fake::new(&[&say(UP), &say(&event)]);
            let failed = fake.arm().run(to(), &Report::new(|_| {})).await;
            assert!(
                matches!(&failed, Failed::Word(w) if w == SIGNED_OUT),
                "{event}: {failed:?}"
            );
            assert_eq!(fake.log("spawns").len(), 1);
            assert_eq!(fake.log("args")[3], "127.0.0.1:4321", "run spawns anew");
        }
    }
}
