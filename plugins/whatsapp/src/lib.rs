//! WhatsApp as a linked device of the user's own number, both ways: OpenClaw's integration (`extensions/whatsapp`,
//! MIT, read at 9270515d), Baileys in the `taji-whatsapp` sidecar (`sidecar/main.ts`, whose header is the protocol),
//! which `link`, `run` and `unlink` each spawn over `<state dir>/whatsapp/`. `send` goes through `run`'s sidecar: a second
//! socket on the same session would knock the first off. Only a `fromMe` text in the linked number's self-chat whose
//! id no `send` returned is heard.

#![forbid(unsafe_code)]

use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as B64;
use serde::Deserialize;
use serde_json::{Value, json};
use taji_plugin::channel::{Caps, Channel, Inbound, Inbox, Linked, Markup, Outbound, Secret};
use taji_plugin::report::{Failed, Report};
use taji_plugin::{Build, Manifest, Plugin, async_trait, state_dir};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader, Lines};
use tokio::process::{Child, ChildStdin, ChildStdout, Command};
use tokio::sync::{mpsc, oneshot};

/// Taji's own, OpenClaw's WhatsApp text chunk: WhatsApp documents no length for a linked device's text.
const TEXT_LIMIT: usize = 4000;
/// OpenClaw's echo window for an id it sent.
const SENT_TTL: Duration = Duration::from_secs(20 * 60);

/// How long an unlink waits for the session to connect, then for the sidecar to exit after `logout`: the sidecar's
/// own timeouts, its wait for WhatsApp's reply to the logout frame among them, are 60 s.
const LOGOUT_WAIT: Duration = Duration::from_secs(90);

const NOT_RUNNING: &str = "WhatsApp is not connected.";
const CONFLICT: &str =
    "Another WhatsApp Web session replaced Taji's (440): close it, then link WhatsApp again.";

/// A send command and where its reply goes.
type Call = (Value, oneshot::Sender<Result<String, Failed>>);

pub struct WhatsApp {
    sidecar: PathBuf,
    auth: PathBuf,
    /// `run`'s door to its sidecar while it runs.
    live: Arc<Mutex<Option<mpsc::UnboundedSender<Call>>>>,
    /// Each id a send returned, against its echo.
    sent: Arc<Mutex<HashMap<String, Instant>>>,
}

impl Default for WhatsApp {
    /// The sidecar: `TAJI_WHATSAPP_SIDECAR` in dev (a `.ts` runs under `bun`), else `taji-whatsapp` beside the kernel.
    fn default() -> Self {
        let sidecar = std::env::var_os("TAJI_WHATSAPP_SIDECAR")
            .map(PathBuf::from)
            .unwrap_or_else(|| {
                std::env::current_exe()
                    .unwrap_or_default()
                    .with_file_name(format!("taji-whatsapp{}", std::env::consts::EXE_SUFFIX))
            });
        Self::at(sidecar, state_dir().join("whatsapp"))
    }
}

impl WhatsApp {
    pub fn at(sidecar: PathBuf, auth: PathBuf) -> Self {
        Self {
            sidecar,
            auth,
            live: Arc::default(),
            sent: Arc::default(),
        }
    }

    fn spawn(&self) -> Result<Sidecar, Failed> {
        let mut cmd = if self.sidecar.extension().is_some_and(|e| e == "ts") {
            let mut bun = Command::new("bun");
            bun.arg("run").arg(&self.sidecar);
            bun
        } else {
            Command::new(&self.sidecar)
        };
        let mut child = cmd
            .arg(&self.auth)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .kill_on_drop(true)
            .spawn()
            .map_err(|e| {
                Failed::Unreached(format!(
                    "Taji could not start its WhatsApp sidecar ({}): {e}",
                    self.sidecar.display()
                ))
            })?;
        let stdin = child.stdin.take().expect("piped stdin");
        let lines = BufReader::new(child.stdout.take().expect("piped stdout")).lines();
        Ok((child, stdin, lines))
    }

    fn remember(&self, id: &str) {
        let mut sent = self.sent.lock().expect("sent");
        let now = Instant::now();
        sent.retain(|_, at| now.duration_since(*at) < SENT_TTL);
        sent.insert(id.to_string(), now);
    }

    /// The owner rule's half the arm keeps: a text the account itself wrote in its own self-chat, never one we sent.
    fn heard(&self, me: Option<&str>, m: &Message) -> bool {
        let ours = self
            .sent
            .lock()
            .expect("sent")
            .get(&m.id)
            .is_some_and(|at| at.elapsed() < SENT_TTL);
        m.from_me && me == Some(m.chat.as_str()) && m.sender == m.chat && !ours
    }

    async fn call(&self, cmd: Value) -> Result<String, Failed> {
        let live = self.live.lock().expect("live").clone();
        let (reply, answer) = oneshot::channel();
        live.ok_or_else(|| Failed::Unreached(NOT_RUNNING.into()))?
            .send((cmd, reply))
            .map_err(|_| Failed::Unreached(NOT_RUNNING.into()))?;
        answer.await.map_err(|_| {
            Failed::Unreached("WhatsApp's connection ended before the send was answered.".into())
        })?
    }
}

impl Plugin for WhatsApp {
    fn manifest(&self) -> Manifest {
        Manifest::parse(include_str!("../taji-plugin.toml"))
    }

    fn build(&self, b: &mut Build) {
        b.channel(Self::default());
        b.mark(include_bytes!("../ui/mark.svg").as_slice());
    }
}

#[async_trait]
impl Channel for WhatsApp {
    fn id(&self) -> &'static str {
        "whatsapp"
    }

    fn name(&self) -> &'static str {
        "WhatsApp"
    }

    fn fields(&self) -> &'static [&'static str] {
        &[]
    }

    fn caps(&self) -> Caps {
        Caps {
            inbound: true,
            images: true,
            text_limit: TEXT_LIMIT,
        }
    }

    fn markup(&self) -> Markup {
        Markup::WhatsApp
    }

    /// The owner is the linked number's self-chat: what `send` addresses and what `run` names as each text's sender.
    async fn link(&self, mut secret: Secret, report: &Report) -> Result<Linked, Failed> {
        report.at("scan");
        let phone: String = secret
            .remove("phone")
            .map(|p| p.chars().filter(char::is_ascii_digit).collect())
            .unwrap_or_default();
        let (mut child, mut stdin, mut lines) = self.spawn()?;
        let mut login = json!({"cmd": "login"});
        if !phone.is_empty() {
            login["phone"] = json!(phone);
        }
        write(&mut stdin, &login).await?;
        let mut shown = false;
        loop {
            match next(&mut lines).await {
                Some(Event::Linked { jid }) => {
                    // `quit` lets the sidecar flush the session's creds before it exits.
                    write(&mut stdin, &json!({"cmd": "quit"})).await?;
                    child.wait().await.map_err(unreached)?;
                    return Ok(Linked {
                        secret,
                        owner: Some(jid),
                    });
                }
                Some(Event::Qr { data }) => {
                    shown = true;
                    report.scan(data);
                }
                Some(Event::Code { data }) => {
                    shown = true;
                    report.code(data);
                }
                Some(Event::Status { state }) if state == "logged_out" => {
                    return Err(Failed::Word("logged_out".into()));
                }
                Some(_) => {}
                None if shown => return Err(Failed::Word("no_scan".into())),
                None => return Err(ended(child).await),
            }
        }
    }

    async fn send(&self, _secret: &Secret, owner: &str, msg: &Outbound) -> Result<String, Failed> {
        let mut cmd = json!({"cmd": "send", "to": owner, "text": msg.text});
        if let Some(png) = &msg.image {
            cmd["image_b64"] = json!(B64.encode(png));
        }
        self.call(cmd).await
    }

    async fn run(&self, _secret: Secret, inbox: Inbox) -> Failed {
        let (child, mut stdin, mut lines) = match self.spawn() {
            Ok(sidecar) => sidecar,
            Err(failed) => return failed,
        };
        if let Err(failed) = write(&mut stdin, &json!({"cmd": "login"})).await {
            return failed;
        }
        // Writes leave the loop so stdout drains while a picture goes in: the sidecar blocks on a full stdout.
        let (queue, mut queued) = mpsc::unbounded_channel::<Value>();
        tokio::spawn(async move {
            while let Some(cmd) = queued.recv().await {
                if write(&mut stdin, &cmd).await.is_err() {
                    return;
                }
            }
        });
        let (door, mut calls) = mpsc::unbounded_channel::<Call>();
        *self.live.lock().expect("live") = Some(door);
        let mut waiting = VecDeque::new();
        let mut me = None;
        loop {
            tokio::select! {
                Some((cmd, reply)) = calls.recv() => {
                    let _ = queue.send(cmd);
                    waiting.push_back(reply);
                }
                event = next(&mut lines) => match event {
                    None => return ended(child).await,
                    // A QR means the session is gone: nobody is there to scan it.
                    Some(Event::Qr { .. }) => return Failed::Word("logged_out".into()),
                    Some(Event::Code { .. }) => {}
                    Some(Event::Linked { jid }) => me = Some(jid),
                    Some(Event::Status { state }) => match state.as_str() {
                        "logged_out" => return Failed::Word("logged_out".into()),
                        "conflict" => return Failed::Refused(CONFLICT.into()),
                        _ => {}
                    },
                    Some(Event::Sent { id, error, refused }) => {
                        let answer = match id {
                            Some(id) => {
                                // Here, not in `send`: the echo can be the very next line.
                                self.remember(&id);
                                Ok(id)
                            }
                            None if refused => Err(Failed::Refused(error.unwrap_or_default())),
                            None => Err(Failed::Unreached(error.unwrap_or_default())),
                        };
                        if let Some(reply) = waiting.pop_front() {
                            let _ = reply.send(answer);
                        }
                    }
                    Some(Event::Message(m)) => {
                        if self.heard(me.as_deref(), &m) {
                            inbox.heard(Inbound { id: m.id, sender: m.sender, at_utc: m.ts, text: m.text });
                        }
                    }
                },
            }
        }
    }

    /// Logs the linked device out, so the phone's Linked devices entry and `<auth>` both go. `run` is already
    /// dropped, so this connects its own sidecar: only a connected session can log out. A session the phone already
    /// dropped (a QR, `logged_out`) has no entry left to remove, so only the disk is cleared.
    async fn unlink(&self) -> Result<(), Failed> {
        if !self.auth.exists() {
            return Ok(());
        }
        let (mut child, mut stdin, mut lines) = self.spawn()?;
        write(&mut stdin, &json!({"cmd": "login"})).await?;
        // A QR or `logged_out` says the phone already dropped the device; a
        // sidecar that ends first says nothing, so the session is kept.
        let connected = tokio::time::timeout(LOGOUT_WAIT, async {
            loop {
                match next(&mut lines).await {
                    Some(Event::Linked { .. }) => return Some(true),
                    Some(Event::Qr { .. }) => return Some(false),
                    Some(Event::Status { state }) if state == "logged_out" => return Some(false),
                    Some(_) => {}
                    None => return None,
                }
            }
        })
        .await
        .ok()
        .flatten()
        .ok_or_else(|| {
            Failed::Unreached("WhatsApp did not connect to be logged out; unlink again.".into())
        })?;
        if !connected {
            let _ = child.kill().await;
            return std::fs::remove_dir_all(&self.auth).map_err(unreached);
        }
        // The sidecar deletes `auth` and exits 0 once WhatsApp confirms the logout; otherwise it exits 1 and keeps
        // `auth`. Past the wait, `kill_on_drop` ends the sidecar as `child` drops.
        write(&mut stdin, &json!({"cmd": "logout"})).await?;
        let exited = tokio::time::timeout(LOGOUT_WAIT, async {
            while next(&mut lines).await.is_some() {}
            child.wait().await
        })
        .await
        .map_err(|_| {
            Failed::Unreached(format!(
                "WhatsApp's sidecar did not exit within {} s of logging out; unlink again.",
                LOGOUT_WAIT.as_secs()
            ))
        })?;
        let status = exited.map_err(unreached)?;
        if status.success() {
            Ok(())
        } else {
            Err(Failed::Unreached(format!(
                "WhatsApp's sidecar exited ({status}) before logging out."
            )))
        }
    }
}

/// A spawned sidecar: the process, its stdin, its stdout's lines.
type Sidecar = (Child, ChildStdin, Lines<BufReader<ChildStdout>>);

async fn write(stdin: &mut ChildStdin, cmd: &Value) -> Result<(), Failed> {
    stdin
        .write_all(format!("{cmd}\n").as_bytes())
        .await
        .map_err(unreached)
}

/// The next event; `None` once stdout closes. A line that is no event is not the protocol's.
async fn next(lines: &mut Lines<BufReader<ChildStdout>>) -> Option<Event> {
    loop {
        let line = lines.next_line().await.ok()??;
        if let Ok(event) = serde_json::from_str(&line) {
            return Some(event);
        }
    }
}

async fn ended(mut child: Child) -> Failed {
    match child.wait().await {
        Ok(status) => Failed::Unreached(format!("WhatsApp's sidecar exited ({status}).")),
        Err(e) => unreached(e),
    }
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum Event {
    Qr {
        data: String,
    },
    Code {
        data: String,
    },
    Linked {
        jid: String,
    },
    Status {
        state: String,
    },
    Message(Message),
    Sent {
        id: Option<String>,
        error: Option<String>,
        #[serde(default)]
        refused: bool,
    },
}

#[derive(Deserialize)]
struct Message {
    id: String,
    chat: String,
    sender: String,
    #[serde(rename = "fromMe")]
    from_me: bool,
    text: String,
    ts: i64,
}

fn unreached(e: impl std::fmt::Display) -> Failed {
    Failed::Unreached(format!("WhatsApp's sidecar: {e}"))
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::path::Path;
    use taji_plugin::report::Said;

    const ME: &str = "15550001111@s.whatsapp.net";
    const STRANGER: &str = "15559990000@s.whatsapp.net";

    /// A fake sidecar: `sh` answering each command line per `script`, a `case` body over `$line`, logging each
    /// command it reads to `commands`.
    struct Fake {
        dir: tempfile::TempDir,
    }

    impl Fake {
        fn new(script: &str) -> Self {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("taji-whatsapp");
            let body = format!(
                "#!/bin/sh\nn=0\nwhile IFS= read -r line; do\n  printf '%s\\n' \"$line\" >> \"$0.commands\"\n  case \"$line\" in\n{script}\n  esac\ndone\n"
            );
            taji_plugin::script::write_script(&path, &body);
            Self { dir }
        }

        fn arm(&self) -> WhatsApp {
            WhatsApp::at(self.path(), self.dir.path().join("auth"))
        }

        fn path(&self) -> PathBuf {
            self.dir.path().join("taji-whatsapp")
        }

        fn commands(&self) -> Vec<Value> {
            std::fs::read_to_string(self.dir.path().join("taji-whatsapp.commands"))
                .unwrap_or_default()
                .lines()
                .map(|l| serde_json::from_str(l).unwrap())
                .collect()
        }
    }

    fn linked() -> String {
        format!(r#"{{"type":"linked","jid":"{ME}","e164":"+15550001111"}}"#)
    }

    fn message(id: &str, chat: &str, sender: &str, from_me: bool, text: &str) -> String {
        format!(
            r#"{{"type":"message","id":"{id}","chat":"{chat}","sender":"{sender}","fromMe":{from_me},"text":"{text}","ts":1800000000}}"#
        )
    }

    /// `echo` each line, single-quoted for `sh`.
    fn say(lines: &[String]) -> String {
        lines.iter().map(|l| format!("echo '{l}'; ")).collect()
    }

    fn collect() -> (Inbox, mpsc::UnboundedReceiver<Inbound>) {
        let (into, heard) = mpsc::unbounded_channel();
        (Inbox::new(move |i| drop(into.send(i))), heard)
    }

    /// What the inbox heard, in order, through the first `text`; 60 s is a hang guard.
    async fn until(heard: &mut mpsc::UnboundedReceiver<Inbound>, text: &str) -> Vec<Inbound> {
        let mut got: Vec<Inbound> = Vec::new();
        while got.last().is_none_or(|i| i.text != text) {
            let next = tokio::time::timeout(Duration::from_secs(60), heard.recv()).await;
            got.push(
                next.ok()
                    .flatten()
                    .unwrap_or_else(|| panic!("never heard {text}")),
            );
        }
        got
    }

    /// `run` spawned, once its door to the sidecar is open.
    async fn running(arm: &Arc<WhatsApp>, inbox: Inbox) -> tokio::task::JoinHandle<Failed> {
        let runner = arm.clone();
        let run = tokio::spawn(async move { runner.run(Secret::new(), inbox).await });
        while arm.live.lock().unwrap().is_none() {
            if run.is_finished() {
                panic!("run ended before its door opened: {:?}", run.await);
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        run
    }

    fn texts(heard: &[Inbound]) -> Vec<&str> {
        heard.iter().map(|i| i.text.as_str()).collect()
    }

    #[tokio::test]
    async fn link_names_the_self_chat_and_quits_the_sidecar() {
        let fake = Fake::new(&format!(
            r#"*'"login"'*) {}echo '{{"type":"status","state":"open"}}';;
    *'"quit"'*) exit 0;;"#,
            say(&[linked()])
        ));
        let linked = fake
            .arm()
            .link(Secret::new(), &Report::new(|_| {}))
            .await
            .unwrap();
        assert_eq!(linked.owner.as_deref(), Some(ME));
        assert!(linked.secret.is_empty());
        let commands = fake.commands();
        assert_eq!(
            commands,
            vec![json!({"cmd": "login"}), json!({"cmd": "quit"})]
        );
    }

    #[tokio::test]
    async fn unlink_logs_the_session_out_before_the_sidecar_stops() {
        let fake = Fake::new(&format!(
            r#"*'"login"'*) {};;
    *'"logout"'*) echo '{{"type":"status","state":"logged_out"}}'; exit 0;;"#,
            say(&[linked()])
        ));
        let arm = fake.arm();
        std::fs::create_dir(&arm.auth).unwrap();
        arm.unlink().await.unwrap();
        assert_eq!(
            fake.commands(),
            vec![json!({"cmd": "login"}), json!({"cmd": "logout"})]
        );
    }

    #[tokio::test]
    async fn unlink_of_a_logout_that_fails_or_never_ends_is_unreached_and_keeps_the_session() {
        let fails = Fake::new(&format!(
            r#"*'"login"'*) {};;
    *'"logout"'*) exit 1;;"#,
            say(&[linked()])
        ));
        let arm = fails.arm();
        std::fs::create_dir(&arm.auth).unwrap();
        assert!(matches!(arm.unlink().await, Err(Failed::Unreached(_))));
        assert!(arm.auth.exists());

        let hangs = Fake::new(&format!(r#"*'"login"'*) {};;"#, say(&[linked()])));
        let arm = Arc::new(hangs.arm());
        std::fs::create_dir(&arm.auth).unwrap();
        let unlinking = tokio::spawn({
            let arm = arm.clone();
            async move { arm.unlink().await }
        });
        while hangs.commands().len() < 2 {
            if unlinking.is_finished() {
                panic!("unlink ended before its logout: {:?}", unlinking.await);
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        // Paused, the clock jumps to the next timer once the sidecar is silent: the arm's, else this hour's.
        tokio::time::pause();
        let unlinked = tokio::time::timeout(Duration::from_secs(3600), unlinking)
            .await
            .expect("unlink waited past an hour for the sidecar to exit");
        assert!(matches!(unlinked.unwrap(), Err(Failed::Unreached(_))));
        assert!(arm.auth.exists());
    }

    #[tokio::test]
    async fn unlink_of_a_session_the_phone_already_dropped_only_clears_the_disk() {
        let fake = Fake::new(r#"*'"login"'*) echo '{"type":"qr","data":"2@abc"}';;"#);
        let arm = fake.arm();
        std::fs::create_dir(&arm.auth).unwrap();
        arm.unlink().await.unwrap();
        assert_eq!(fake.commands(), vec![json!({"cmd": "login"})]);
        assert!(!arm.auth.exists());

        let never = Fake::new(r#"*'"login"'*) exit 1;;"#);
        never.arm().unlink().await.unwrap();
        assert!(never.commands().is_empty());
    }

    #[tokio::test]
    async fn unlink_while_whatsapp_is_unreached_keeps_the_session_to_log_out_later() {
        let fake = Fake::new(r#"*'"login"'*) exit 1;;"#);
        let arm = fake.arm();
        std::fs::create_dir(&arm.auth).unwrap();
        assert!(matches!(arm.unlink().await, Err(Failed::Unreached(_))));
        assert!(arm.auth.exists());
    }

    #[tokio::test]
    async fn link_stands_at_scan_and_reports_each_qr_in_order() {
        let fake = Fake::new(&format!(
            r#"*'"login"'*) {}{};;
    *'"quit"'*) exit 0;;"#,
            say(&[
                r#"{"type":"qr","data":"2@a"}"#.into(),
                r#"{"type":"qr","data":"2@b"}"#.into(),
            ]),
            say(&[linked()])
        ));
        let heard = Arc::new(Mutex::new(Vec::new()));
        let sink = heard.clone();
        let report = Report::new(move |said| sink.lock().unwrap().push(said));
        fake.arm().link(Secret::new(), &report).await.unwrap();
        assert_eq!(
            *heard.lock().unwrap(),
            [
                Said::At("scan".into()),
                Said::Scan("2@a".into()),
                Said::Scan("2@b".into()),
            ]
        );
    }

    #[tokio::test]
    async fn link_sends_digits_of_phone_and_reports_code_without_returning_phone() {
        let fake = Fake::new(&format!(
            r#"*'"login"'*) {}{};;
    *'"quit"'*) exit 0;;"#,
            say(&[
                r#"{"type":"qr","data":"2@a"}"#.into(),
                r#"{"type":"code","data":"ABCD-1234"}"#.into(),
            ]),
            say(&[linked()])
        ));
        let heard = Arc::new(Mutex::new(Vec::new()));
        let sink = heard.clone();
        let report = Report::new(move |said| sink.lock().unwrap().push(said));
        let mut secret = Secret::new();
        secret.insert("phone".into(), "+1 (555) 000-0123".into());
        let outcome = fake.arm().link(secret, &report).await.unwrap();
        assert!(outcome.secret.is_empty());
        assert_eq!(
            fake.commands(),
            vec![
                json!({"cmd": "login", "phone": "15550000123"}),
                json!({"cmd": "quit"}),
            ]
        );
        assert_eq!(
            *heard.lock().unwrap(),
            [
                Said::At("scan".into()),
                Said::Scan("2@a".into()),
                Said::Code("ABCD-1234".into()),
            ]
        );

        let blank_fake = Fake::new(&format!(
            r#"*'"login"'*) {};;
    *'"quit"'*) exit 0;;"#,
            say(&[linked()])
        ));
        let mut blank = Secret::new();
        blank.insert("phone".into(), "---".into());
        blank_fake
            .arm()
            .link(blank, &Report::new(|_| {}))
            .await
            .unwrap();
        assert_eq!(
            blank_fake.commands(),
            vec![json!({"cmd": "login"}), json!({"cmd": "quit"})]
        );
    }

    #[tokio::test]
    async fn link_refuses_an_unscanned_qr_and_a_logged_out_session() {
        let qr = Fake::new(r#"*'"login"'*) echo '{"type":"qr","data":"2@abc"}'; exit 0;;"#);
        assert!(matches!(
            qr.arm().link(Secret::new(), &Report::new(|_| {})).await,
            Err(Failed::Word(w)) if w == "no_scan"
        ));
        let out = Fake::new(r#"*'"login"'*) echo '{"type":"status","state":"logged_out"}';;"#);
        assert!(matches!(
            out.arm().link(Secret::new(), &Report::new(|_| {})).await,
            Err(Failed::Word(w)) if w == "logged_out"
        ));
        let dies = Fake::new(r#"*'"login"'*) echo 'stray library output'; exit 3;;"#);
        assert!(matches!(
            dies.arm().link(Secret::new(), &Report::new(|_| {})).await,
            Err(Failed::Unreached(_))
        ));
        let none = WhatsApp::at(
            Path::new("/nonexistent/taji-whatsapp").into(),
            "auth".into(),
        );
        let said = Arc::new(Mutex::new(Vec::new()));
        let sink = said.clone();
        let report = Report::new(move |s| sink.lock().unwrap().push(s));
        assert!(matches!(
            none.link(Secret::new(), &report).await,
            Err(Failed::Unreached(_))
        ));
        assert_eq!(*said.lock().unwrap(), [Said::At("scan".into())]);
    }

    #[tokio::test]
    async fn only_the_accounts_own_self_chat_texts_are_heard() {
        let fake = Fake::new(&format!(
            r#"*'"login"'*) {};;"#,
            say(&[
                message("BEFORE", ME, ME, true, "before linked"),
                linked(),
                message("A", ME, ME, true, "mine"),
                message("B", STRANGER, STRANGER, false, "a stranger"),
                message("C", ME, STRANGER, false, "spoofed into my chat"),
                message("D", STRANGER, ME, true, "mine to someone else"),
                message("E", ME, ME, false, "not from me"),
                message("F", ME, ME, true, "last"),
            ])
        ));
        let arm = fake.arm();
        let (inbox, mut heard) = collect();
        let run = tokio::spawn(async move { arm.run(Secret::new(), inbox).await });
        let heard = until(&mut heard, "last").await;
        run.abort();
        assert_eq!(texts(&heard), ["mine", "last"]);
        let first = heard[0].clone();
        assert_eq!(
            (first.id.as_str(), first.sender.as_str(), first.at_utc),
            ("A", ME, 1_800_000_000)
        );
    }

    #[tokio::test]
    async fn a_send_goes_through_runs_sidecar_and_its_echo_is_never_heard() {
        let fake = Fake::new(&format!(
            r#"*'"login"'*) {};;
    *'"send"'*) n=$((n+1)); echo "{{\"type\":\"sent\",\"id\":\"S$n\"}}"; echo '{}'; echo '{}';;"#,
            say(&[linked()]),
            message("S1", ME, ME, true, "echo of my send"),
            message("M9", ME, ME, true, "after"),
        ));
        let arm = Arc::new(fake.arm());
        let outbound = Outbound {
            text: "**Up** 2%".into(),
            image: None,
        };
        assert!(matches!(
            arm.send(&Secret::new(), ME, &outbound).await,
            Err(Failed::Unreached(_))
        ));
        let (inbox, mut heard) = collect();
        let run = running(&arm, inbox).await;
        assert_eq!(arm.send(&Secret::new(), ME, &outbound).await.unwrap(), "S1");
        let heard = until(&mut heard, "after").await;
        run.abort();
        assert_eq!(texts(&heard), ["after"]);
        assert_eq!(
            fake.commands()[1],
            json!({"cmd": "send", "to": ME, "text": "**Up** 2%"})
        );
    }

    #[tokio::test]
    async fn a_picture_goes_with_its_text_in_one_send() {
        let fake = Fake::new(&format!(
            r#"*'"login"'*) {};;
    *'"send"'*) n=$((n+1)); echo "{{\"type\":\"sent\",\"id\":\"S$n\"}}";;"#,
            say(&[linked()]),
        ));
        let arm = Arc::new(fake.arm());
        let (inbox, _) = collect();
        let run = running(&arm, inbox).await;
        let msg = Outbound {
            text: "caption".into(),
            image: Some(vec![0x89, b'P', b'N', b'G']),
        };
        let id = arm.send(&Secret::new(), ME, &msg).await;
        run.abort();
        assert_eq!(id.unwrap(), "S1");
        let sends: Vec<Value> = fake.commands().into_iter().skip(1).collect();
        assert_eq!(sends.len(), 1);
        assert_eq!(sends[0]["text"], "caption");
        assert_eq!(sends[0]["image_b64"], B64.encode([0x89, b'P', b'N', b'G']));
    }

    #[tokio::test]
    async fn a_refused_send_is_refused_and_a_dropped_one_unreached() {
        let fake = Fake::new(&format!(
            r#"*'"login"'*) {};;
    *'"refuse"'*) echo '{{"type":"sent","error":"timelock","refused":true}}';;
    *'"send"'*) echo '{{"type":"sent","error":"WhatsApp is not connected"}}';;"#,
            say(&[linked()]),
        ));
        let arm = Arc::new(fake.arm());
        let (inbox, _) = collect();
        let run = running(&arm, inbox).await;
        let answer = arm
            .send(
                &Secret::new(),
                ME,
                &Outbound {
                    text: "x".into(),
                    image: None,
                },
            )
            .await;
        assert!(
            matches!(&answer, Err(Failed::Unreached(why)) if why == "WhatsApp is not connected")
        );
        let refused = arm.call(json!({"cmd": "refuse"})).await;
        run.abort();
        assert!(matches!(refused, Err(Failed::Refused(why)) if why == "timelock"));
    }

    #[tokio::test]
    async fn run_ends_with_word_or_refused_on_a_lost_session_and_unreached_when_the_sidecar_dies() {
        for (answer, word, refused) in [
            (
                r#"echo '{"type":"qr","data":"2@abc"}'"#,
                Some("logged_out"),
                false,
            ),
            (
                r#"echo '{"type":"status","state":"logged_out"}'"#,
                Some("logged_out"),
                false,
            ),
            (r#"echo '{"type":"status","state":"conflict"}'"#, None, true),
            (
                r#"echo '{"type":"status","state":"reconnecting"}'; exit 1"#,
                None,
                false,
            ),
        ] {
            let fake = Fake::new(&format!(r#"*'"login"'*) {answer};;"#));
            let (inbox, _) = collect();
            let failed = fake.arm().run(Secret::new(), inbox).await;
            match word {
                Some(expected) => assert!(
                    matches!(&failed, Failed::Word(w) if w == expected),
                    "{answer}: {failed:?}"
                ),
                None if refused => assert!(matches!(failed, Failed::Refused(_)), "{answer}"),
                None => assert!(matches!(failed, Failed::Unreached(_)), "{answer}"),
            }
        }
    }
}
