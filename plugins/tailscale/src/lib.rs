//! Remote Control over Tailscale Funnel: the `taji-tailscale` sidecar (`sidecar/main.go`, whose header is the
//! protocol) joins the user's tailnet over `<state dir>/tailscale/` and serves the kernel's second listener. It is the
//! plugin's `[[sidecars]]` row `tailscale`, which the kernel's supervisor starts (`taji_plugin::launch`). `link`
//! starts it and returns once it answers from the internet, leaving it serving for `run`.

#![forbid(unsafe_code)]

use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::Deserialize;
use serde::de::IgnoredAny;
use taji_plugin::launch::{Ended, Refused, Run, Sidecar};
use taji_plugin::remote::{Reached, Remote};
use taji_plugin::report::{Failed, Report};
use taji_plugin::{Build, Manifest, Plugin, async_trait, state_dir};

/// The page the sidecar serves while the kernel does not answer.
const OFFLINE: &str = include_str!("../../../ui/public/offline.html");
const SIGNED_OUT: &str = "signed_out";
const UNANSWERED: &str = "unanswered";
const STOPPED: &str = "stopped";
/// How long `logout` has to sign the node out with Tailscale's control server before its group is killed.
const LOGOUT_WAIT: Duration = Duration::from_secs(90);

/// The plugin: a remote arm on its `[[sidecars]]` row.
#[derive(Default)]
pub struct Tailscale;

impl Plugin for Tailscale {
    fn manifest(&self) -> Manifest {
        Manifest::parse(include_str!("../taji-plugin.toml"))
    }

    fn build(&self, b: &mut Build) {
        let sidecar = b.sidecar("tailscale");
        b.remote(Arm::new(sidecar, state_dir().join("tailscale")));
        b.mark(include_bytes!("../ui/mark.svg").as_slice());
    }
}

struct Arm {
    sidecar: Sidecar,
    dir: PathBuf,
    /// The sidecar's run, from its start until it ends; `link` leaves it here for `run`. Every start ends the last
    /// first, so no two tsnets share the state dir.
    live: tokio::sync::Mutex<Option<Run>>,
}

impl Arm {
    fn new(sidecar: Sidecar, dir: PathBuf) -> Self {
        Self {
            sidecar,
            dir,
            live: tokio::sync::Mutex::default(),
        }
    }

    /// `live` ended, then the sidecar started into it, serving `to`, with the offline page written where it reads it.
    async fn start(&self, live: &mut Option<Run>, to: SocketAddr) -> Result<(), Failed> {
        end(live).await;
        std::fs::create_dir_all(&self.dir).map_err(unreached)?;
        let offline = self.dir.join("offline.html");
        std::fs::write(&offline, OFFLINE).map_err(unreached)?;
        let args = [
            "--dir".into(),
            text(&self.dir)?,
            "--to".into(),
            to.to_string(),
            "--offline".into(),
            text(&offline)?,
        ];
        *live = Some(self.sidecar.start(args).await.map_err(refused)?);
        Ok(())
    }

    /// `run`'s loop: serves until a failure ends it, which leaves its sidecar to `run` to end.
    async fn serve(&self, to: SocketAddr, report: &Report) -> Failed {
        let mut live = self.live.lock().await;
        if live.is_none()
            && let Err(failed) = self.start(&mut live, to).await
        {
            return failed;
        }
        loop {
            let run = live.as_mut().expect("a started sidecar");
            let why = loop {
                match next(run).await {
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
            // Its own end, as after `lost` or `broken`: counted, so the supervisor owes the next start its delay and
            // turns the sidecar off at the fifth in ten minutes.
            run.exited().await;
            if let Err(failed) = self.start(&mut live, to).await {
                return failed;
            }
        }
    }
}

#[async_trait]
impl Remote for Arm {
    fn id(&self) -> &'static str {
        "tailscale"
    }

    fn name(&self) -> &'static str {
        "Tailscale"
    }

    async fn link(&self, to: SocketAddr, report: &Report) -> Result<Reached, Failed> {
        report.at("account");
        // The person's start of the remote: a sidecar off after five exits may start again.
        self.sidecar.anew();
        let mut live = self.live.lock().await;
        self.start(&mut live, to).await?;
        let run = live.as_mut().expect("a started sidecar");
        let end = loop {
            // The sidecar exited; why is in its log under the supervisor.
            let Some(event) = next(run).await else {
                break Err(Failed::Word(STOPPED.into()));
            };
            if let Some(end) = hear(event, report) {
                break end;
            }
        };
        if end.is_err() {
            self::end(&mut live).await;
        }
        end
    }

    async fn run(&self, to: SocketAddr, report: &Report) -> Failed {
        let failed = self.serve(to, report).await;
        self.stop().await;
        failed
    }

    async fn stop(&self) {
        end(&mut *self.live.lock().await).await;
    }

    async fn unlink(&self) -> Result<(), Failed> {
        // An unlink clears off too, whoever asks it (its route admits the agent's token): only a started sidecar
        // signs out.
        self.sidecar.anew();
        let mut live = self.live.lock().await;
        if live.is_none() {
            // Logging out serves nothing, so the sidecar started for it forwards nowhere.
            self.start(&mut live, SocketAddr::from(([127, 0, 0, 1], 0)))
                .await?;
        }
        let run = live.take().expect("a started sidecar");
        let ended = run.finish("logout", LOGOUT_WAIT).await.map_err(unreached)?;
        if ended.status != Some(0) {
            return Err(Failed::Unreached(format!(
                "Tailscale's sidecar ended ({}) before signing Taji out.",
                how(&ended)
            )));
        }
        std::fs::remove_dir_all(&self.dir).map_err(unreached)
    }
}

/// Ends `live` as tsnet asks: its stdin's end runs `ts.Close()`, which closes the node's control connection; the
/// supervisor kills it past its grace. Returns once it has ended.
async fn end(live: &mut Option<Run>) {
    if let Some(run) = live.take() {
        run.ending().await;
    }
}

/// The next event; `None` once stdout closes. A line that is no event is not the protocol's.
async fn next(run: &mut Run) -> Option<Event> {
    loop {
        if let Ok(event) = serde_json::from_str(&run.line().await?) {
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

/// A path as the sidecar's argument.
fn text(path: &Path) -> Result<String, Failed> {
    (path.to_str().map(String::from))
        .ok_or_else(|| unreached(format!("{} is not UTF-8", path.display())))
}

/// How a run ended, as a sentence's clause.
fn how(ended: &Ended) -> String {
    match (&ended.why, ended.status) {
        (Some(why), _) => why.clone(),
        (None, Some(code)) => format!("exit {code}"),
        (None, None) => "a signal".into(),
    }
}

/// The supervisor's refusal of a start, its sentence kept.
fn refused(refused: Refused) -> Failed {
    match refused {
        // Off until the person's next link: the kernel shows its sentence and starts nothing.
        Refused::Off(why) => Failed::Refused(why),
        Refused::Missing(why) => Failed::Unreached(why),
    }
}

fn unreached(e: impl std::fmt::Display) -> Failed {
    Failed::Unreached(format!("Tailscale's sidecar: {e}"))
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use taji_plugin::BoxFuture;
    use taji_plugin::launch::Launch;
    use taji_plugin::report::Said;
    use tokio::io::{
        AsyncBufRead, AsyncBufReadExt, AsyncWriteExt, BufReader, DuplexStream, duplex,
    };
    use tokio::sync::oneshot;
    use tokio::sync::oneshot::error::TryRecvError;

    use super::*;

    const AUTH: &str = "https://login.tailscale.com/a/3f9c2b17e40d5a";
    const FUNNEL: &str = "https://login.tailscale.com/f/funnel?node=nT7kq2CNTRL";
    const UP: &str = r#"{"up":{"host":"taji.tail-test.ts.net","login":"alex@example.com","expires_utc":1800000000}}"#;
    const RESOLVING: &str = r#"{"resolving":"taji.tail-test.ts.net"}"#;
    const LOST: &str = r#"{"failed":{"word":"lost","say":"taji.tail-test.ts.net stopped answering from the internet"}}"#;
    /// The delay the fake supervisor owes a start after a counted exit.
    const OWED: Duration = Duration::from_secs(1);
    const OFF: &str = "tailscale is off after its 5th exit in 10 minutes, until you start it again";

    fn to() -> SocketAddr {
        SocketAddr::from(([127, 0, 0, 1], 4321))
    }

    /// What a fake sidecar does once started, in order. Past its steps it notes each stdin line as `command <line>`,
    /// ending 0 on `logout` or `quit`, and its stdin's end as `closed`, ending 0.
    #[derive(Clone)]
    enum Step {
        /// A line on its stdout.
        Say(String),
        /// Its end, with this code.
        Exit(i32),
        /// This long with its stdout open: the real one closes its node, up to 5 s, before it exits after `lost`.
        Wait(Duration),
        /// Noted in the log.
        Note(&'static str),
    }

    fn say(line: &str) -> Step {
        Step::Say(line.into())
    }

    /// What the fake supervisor holds across starts.
    #[derive(Default)]
    struct Held {
        args: Vec<Vec<String>>,
        /// A counted exit owes the next start [`OWED`].
        owed: bool,
        off: Option<String>,
    }

    type Log = Arc<Mutex<Vec<String>>>;

    /// The kernel's supervisor, faked over in-memory pipes: each start runs the script's steps for its number, the
    /// first being 1, and notes `start <n>`; each end is noted `exit <code> counted` where its stdout ended before any
    /// ask (and owes the next start [`OWED`], noted `owed`), else `exit <code> asked`, with the wait `finish` gave.
    struct Fake {
        script: Box<dyn Fn(usize) -> Vec<Step> + Send + Sync>,
        log: Log,
        held: Arc<Mutex<Held>>,
    }

    impl Launch for Fake {
        fn start(
            &self,
            sidecar: &str,
            args: Vec<String>,
        ) -> BoxFuture<'static, Result<Run, Refused>> {
            assert_eq!(sidecar, "tailscale");
            let (log, held) = (self.log.clone(), self.held.clone());
            let steps = {
                let mut held = held.lock().unwrap();
                if let Some(why) = held.off.clone() {
                    return Box::pin(async move { Err(Refused::Off(why)) });
                }
                held.args.push(args);
                (self.script)(held.args.len())
            };
            Box::pin(async move {
                let (owed, n) = {
                    let mut held = held.lock().unwrap();
                    (std::mem::take(&mut held.owed), held.args.len())
                };
                if owed {
                    tokio::time::sleep(OWED).await;
                    log.lock().unwrap().push("owed".into());
                }
                log.lock().unwrap().push(format!("start {n}"));
                let (stdin, program_in) = duplex(4096);
                let (program_out, stdout) = duplex(4096);
                let (exited, exit) = oneshot::channel();
                let (kill, killed) = oneshot::channel();
                tokio::spawn(program(
                    steps,
                    program_in,
                    program_out,
                    exited,
                    killed,
                    log,
                    held,
                ));
                Ok(Run::from_parts(stdin, stdout, exit, kill))
            })
        }

        fn anew(&self, sidecar: &str) {
            assert_eq!(sidecar, "tailscale");
            self.log.lock().unwrap().push("anew".into());
            self.held.lock().unwrap().off = None;
        }
    }

    /// A fake sidecar's life: `steps`, then its stdin's commands, then its end, booked as [`Fake`] says.
    async fn program(
        steps: Vec<Step>,
        program_in: DuplexStream,
        mut program_out: DuplexStream,
        exited: oneshot::Sender<Ended>,
        mut killed: oneshot::Receiver<Duration>,
        log: Log,
        held: Arc<Mutex<Held>>,
    ) {
        let note = |line: String| log.lock().unwrap().push(line);
        let mut code = None;
        for step in steps {
            match step {
                Step::Say(line) => {
                    let _ = program_out.write_all(format!("{line}\n").as_bytes()).await;
                }
                Step::Exit(c) => {
                    code = Some(c);
                    break;
                }
                Step::Note(what) => note(what.into()),
                Step::Wait(wait) => tokio::time::sleep(wait).await,
            }
        }
        let code = match code {
            Some(code) => code,
            None => {
                let mut stdin = BufReader::new(program_in);
                let mut line = String::new();
                loop {
                    line.clear();
                    match stdin.read_line(&mut line).await {
                        Ok(1..) => {
                            let command = line.trim_end().to_string();
                            note(format!("command {command}"));
                            if command == "logout" {
                                note(format!(
                                    "stdin {}",
                                    if open(&mut stdin).await {
                                        "open"
                                    } else {
                                        "closed"
                                    }
                                ));
                            }
                            if matches!(command.as_str(), "logout" | "quit") {
                                break 0;
                            }
                        }
                        _ => {
                            note("closed".into());
                            break 0;
                        }
                    }
                }
            }
        };
        drop(program_out);
        let how = match killed.try_recv() {
            Err(TryRecvError::Empty) => {
                held.lock().unwrap().owed = true;
                "counted".into()
            }
            Ok(wait) => format!("asked within {} s", wait.as_secs()),
            Err(TryRecvError::Closed) => "asked".into(),
        };
        note(format!("exit {code} {how}"));
        let _ = exited.send(Ended {
            status: Some(code),
            why: None,
        });
    }

    /// Whether `stdin` is still open, once its plugin has had its turns to close it.
    async fn open(stdin: &mut BufReader<DuplexStream>) -> bool {
        for _ in 0..10 {
            tokio::task::yield_now().await;
        }
        let mut stdin = std::pin::Pin::new(stdin);
        std::future::poll_fn(|cx| {
            std::task::Poll::Ready(match stdin.as_mut().poll_fill_buf(cx) {
                std::task::Poll::Pending => true,
                std::task::Poll::Ready(read) => read.is_ok_and(|bytes| !bytes.is_empty()),
            })
        })
        .await
    }

    /// An arm on a [`Fake`] running `script`, with the fake's log and what it holds.
    struct Harness {
        arm: Arc<Arm>,
        log: Log,
        held: Arc<Mutex<Held>>,
        dir: tempfile::TempDir,
    }

    fn harness(script: impl Fn(usize) -> Vec<Step> + Send + Sync + 'static) -> Harness {
        let dir = tempfile::tempdir().unwrap();
        let log = Log::default();
        let held = Arc::new(Mutex::new(Held::default()));
        let fake = Fake {
            script: Box::new(script),
            log: log.clone(),
            held: held.clone(),
        };
        let sidecar = Sidecar::new("tailscale", Arc::new(fake));
        let arm = Arc::new(Arm::new(
            sidecar,
            dir.path().join("state").join("tailscale"),
        ));
        Harness {
            arm,
            log,
            held,
            dir,
        }
    }

    impl Harness {
        fn state(&self) -> PathBuf {
            self.dir.path().join("state").join("tailscale")
        }

        fn log(&self) -> Vec<String> {
            self.log.lock().unwrap().clone()
        }

        fn starts(&self) -> usize {
            self.held.lock().unwrap().args.len()
        }

        fn args(&self, n: usize) -> Vec<String> {
            self.held.lock().unwrap().args[n - 1].clone()
        }

        /// `run` spawned, and a wait for each "address" it reports.
        fn running(&self) -> (tokio::task::JoinHandle<Failed>, Arc<tokio::sync::Semaphore>) {
            let arm = self.arm.clone();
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

        /// `run` spawned, and its reconnecting and serving reports in order.
        fn watched(
            &self,
        ) -> (
            tokio::task::JoinHandle<Failed>,
            tokio::sync::mpsc::UnboundedReceiver<Said>,
        ) {
            let arm = self.arm.clone();
            let (says, said) = tokio::sync::mpsc::unbounded_channel();
            let report = Report::new(move |one| {
                if matches!(one, Said::Reconnecting(_) | Said::Serving) {
                    let _ = says.send(one);
                }
            });
            (
                tokio::spawn(async move { arm.run(to(), &report).await }),
                said,
            )
        }
    }

    async fn heard(task: &mut tokio::task::JoinHandle<Failed>, heard: &tokio::sync::Semaphore) {
        tokio::select! {
            failed = task => panic!("run returned {failed:?}"),
            permit = heard.acquire() => permit.unwrap().forget(),
        }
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
        let h = harness(|_| {
            vec![
                say(&format!(r#"{{"auth":"{AUTH}"}}"#)),
                say("not an event"),
                say(&format!(r#"{{"consent":"{FUNNEL}"}}"#)),
                say(RESOLVING),
                say(UP),
            ]
        });
        let (report, heard) = recording();
        let reached = h.arm.link(to(), &report).await.unwrap();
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
        let state = h.state();
        let offline = state.join("offline.html");
        assert_eq!(
            h.args(1),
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
        assert!(h.arm.live.lock().await.is_some(), "link keeps its sidecar");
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
            let step = if event.starts_with('{') {
                say(event)
            } else {
                Step::Exit(3)
            };
            let h = harness(move |_| vec![step.clone()]);
            let failed = h.arm.link(to(), &Report::new(|_| {})).await.unwrap_err();
            let ok = match want {
                "unreached" => matches!(failed, Failed::Unreached(_)),
                word => matches!(&failed, Failed::Word(w) if w == word),
            };
            assert!(ok, "{event}: {failed:?}");
            assert!(h.arm.live.lock().await.is_none());
        }
    }

    #[tokio::test]
    async fn unlink_sends_logout_and_removes_the_state_dir() {
        let h = harness(|_| vec![say(UP)]);
        h.arm.link(to(), &Report::new(|_| {})).await.unwrap();
        assert!(h.state().is_dir());
        h.arm.unlink().await.unwrap();
        assert!(h.log().contains(&"command logout".into()));
        assert_eq!(h.starts(), 1, "the linked sidecar logs out");
        assert!(!h.state().exists());

        // Off after five exits: an unlink still signs out.
        let unheld = harness(|_| vec![]);
        unheld.held.lock().unwrap().off = Some(OFF.into());
        unheld.arm.unlink().await.unwrap();
        assert!(unheld.log().contains(&"command logout".into()));
        assert_eq!(unheld.args(1)[3], "127.0.0.1:0", "forwards nowhere");
        assert!(!unheld.state().exists());
    }

    #[tokio::test]
    async fn unlink_waits_for_logout_with_stdin_open() {
        let h = harness(|_| vec![]);
        h.arm.unlink().await.unwrap();
        let log = h.log();
        let at = |line: &str| log.iter().position(|l| l == line);
        assert!(
            at("stdin open").is_some(),
            "stdin closed while logging out: {log:?}"
        );
        assert_eq!(
            log.last().map(String::as_str),
            Some("exit 0 asked within 90 s"),
            "logout's end is asked, not counted, and bounded: {log:?}"
        );

        let failing = harness(|_| vec![Step::Exit(1)]);
        let failed = failing.arm.unlink().await.unwrap_err();
        assert!(
            matches!(&failed, Failed::Unreached(why) if why == "Tailscale's sidecar ended (exit 1) before signing Taji out."),
            "{failed:?}"
        );
        assert!(failing.state().exists(), "a failed sign-out keeps the node");
    }

    #[tokio::test(start_paused = true)]
    async fn run_ends_refused_when_its_sidecar_is_off() {
        let h = harness(|_| vec![say(UP)]);
        h.held.lock().unwrap().off = Some(OFF.into());
        let failed = h.arm.run(to(), &Report::new(|_| {})).await;
        assert!(
            matches!(&failed, Failed::Refused(why) if why == OFF),
            "{failed:?}"
        );
        assert_eq!(h.starts(), 0);

        // The person's next link is their start of the remote: the sidecar starts again.
        h.arm.link(to(), &Report::new(|_| {})).await.unwrap();
        assert_eq!(h.log(), ["anew", "start 1"]);
    }

    /// How long the fake sidecar's node takes to close after `lost` or `broken`, its stdout open.
    const CLOSE: Duration = Duration::from_secs(2);

    #[tokio::test(start_paused = true)]
    async fn a_lost_node_counts_an_exit_and_waits_the_core_delay() {
        // The sidecar closes its node and exits 1 after `lost`; the arm waits for that exit, asking for no end, so the
        // supervisor counts it and owes the next start its delay.
        let h = harness(|n| match n {
            1 => vec![say(UP), say(LOST), Step::Wait(CLOSE), Step::Exit(1)],
            _ => vec![say(RESOLVING)],
        });
        h.arm.link(to(), &Report::new(|_| {})).await.unwrap();
        let start = tokio::time::Instant::now();
        let (mut task, address) = h.running();
        heard(&mut task, &address).await;
        assert_eq!(
            h.log(),
            ["anew", "start 1", "exit 1 counted", "owed", "start 2"],
            "the lost node's exit was asked"
        );
        assert_eq!(
            start.elapsed(),
            CLOSE + OWED,
            "the arm waited for the close, then beside the supervisor's delay"
        );
        task.abort();
        let _ = task.await;
    }

    #[tokio::test(start_paused = true)]
    async fn run_respawns_when_the_sidecar_exits_and_keeps_serving() {
        let h = harness(|n| match n {
            1 => vec![say(UP), Step::Exit(0)],
            _ => vec![say(RESOLVING)],
        });
        h.arm.link(to(), &Report::new(|_| {})).await.unwrap();
        let (mut task, address) = h.running();
        heard(&mut task, &address).await;
        assert!(!task.is_finished());
        assert_eq!(h.starts(), 2);
        task.abort();
        let _ = task.await;
    }

    #[tokio::test(start_paused = true)]
    async fn run_keeps_serving_while_the_public_name_does_not_answer() {
        // A respawn probes the name again; a network that blocks the probe must not end a working door.
        let h = harness(|n| match n {
            1 => vec![
                say(r#"{"failed":{"word":"unanswered","say":"no answer"}}"#),
                Step::Exit(0),
            ],
            _ => vec![say(RESOLVING)],
        });
        let (mut task, address) = h.running();
        heard(&mut task, &address).await;
        assert_eq!(h.starts(), 2);
        task.abort();
        let _ = task.await;
    }

    #[tokio::test(start_paused = true)]
    async fn run_respawns_on_broken() {
        let h = harness(|n| match n {
            1 => vec![
                say(r#"{"failed":{"word":"broken","say":"status poll failed"}}"#),
                Step::Wait(CLOSE),
                Step::Exit(1),
            ],
            _ => vec![say(RESOLVING)],
        });
        let (mut task, address) = h.running();
        heard(&mut task, &address).await;
        assert_eq!(
            h.log(),
            ["start 1", "exit 1 counted", "owed", "start 2"],
            "the broken node's exit was asked"
        );
        task.abort();
        let _ = task.await;
    }

    #[tokio::test(start_paused = true)]
    async fn a_lost_name_says_reconnecting_until_the_next_sidecar_is_up() {
        let h = harness(|n| match n {
            1 => vec![say(LOST), Step::Note("lost one ends"), Step::Exit(1)],
            _ => vec![Step::Note("next one starts"), say(UP)],
        });
        let (task, mut said) = h.watched();
        assert_eq!(
            said.recv().await,
            Some(Said::Reconnecting(
                "Tailscale: taji.tail-test.ts.net stopped answering from the internet".into()
            ))
        );
        assert_eq!(said.recv().await, Some(Said::Serving));
        assert_eq!(h.starts(), 2);
        let log = h.log();
        let at = |line: &str| log.iter().position(|l| l == line).unwrap();
        assert!(
            at("lost one ends") < at("next one starts"),
            "the lost sidecar ends before the next starts: {log:?}"
        );
        task.abort();
        let _ = task.await;
    }

    #[tokio::test(start_paused = true)]
    async fn a_name_still_unanswered_after_a_respawn_stays_reconnecting() {
        let h = harness(|n| match n {
            1 => vec![say(LOST), Step::Exit(1)],
            _ => vec![say(
                r#"{"failed":{"word":"unanswered","say":"taji.tail-test.ts.net did not answer from the internet"}}"#,
            )],
        });
        let (task, mut said) = h.watched();
        assert!(matches!(said.recv().await, Some(Said::Reconnecting(_))));
        assert_eq!(
            said.recv().await,
            Some(Said::Reconnecting(
                "Tailscale: taji.tail-test.ts.net did not answer from the internet".into()
            )),
            "unproven is not serving"
        );
        task.abort();
        let _ = task.await;
    }

    #[tokio::test]
    async fn stop_ends_the_sidecar_uncounted_and_returns_once_it_has_exited() {
        let h = harness(|_| vec![say(UP)]);
        h.arm.link(to(), &Report::new(|_| {})).await.unwrap();
        h.arm.stop().await;
        assert_eq!(h.log(), ["anew", "start 1", "closed", "exit 0 asked"]);
        assert!(h.arm.live.lock().await.is_none());
    }

    #[tokio::test(start_paused = true)]
    async fn run_ends_at_once_on_signed_out_or_auth() {
        for event in [
            r#"{"failed":{"word":"signed_out","say":"the key expired"}}"#.to_string(),
            format!(r#"{{"auth":"{AUTH}"}}"#),
        ] {
            let line = event.clone();
            let h = harness(move |_| vec![say(UP), say(&line)]);
            let failed = h.arm.run(to(), &Report::new(|_| {})).await;
            assert!(
                matches!(&failed, Failed::Word(w) if w == SIGNED_OUT),
                "{event}: {failed:?}"
            );
            assert_eq!(h.starts(), 1);
            assert_eq!(h.args(1)[3], "127.0.0.1:4321", "run starts anew");
        }
    }
}
