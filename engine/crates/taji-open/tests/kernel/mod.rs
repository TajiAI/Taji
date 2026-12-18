//! The headless kernel these tests boot, one rule for all: it takes a free
//! port (`TAJI_WIRE=0`) and publishes it in `wire-port` before its token; it is
//! ready at the first answer under that token that satisfies the test; a dead
//! kernel fails the boot at once. [`HANG`] bounds only a hung kernel.

// Each test binary uses its own part of this module.
#![allow(dead_code)]

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::path::Path;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::time::{Duration, Instant};

use tokio_tungstenite::tungstenite::{self, Message, client::IntoClientRequest};

/// Under nextest's 90 s kill (`.config/nextest.toml`), so a hung boot's panic prints the kernel's log.
pub use taji_types::testing::HANG;

/// Kills the kernel however the test ends.
pub struct Kernel {
    pub child: Child,
    pub port: u16,
    pub token: String,
    pub root: tempfile::TempDir,
}

/// The sources the hub seats on no key (`Seat::keyless`), each reading the
/// network; `routes`' `the_harness_switches_off_every_keyless_source` holds it.
pub const KEYLESS: [&str; 7] = [
    "yahoo",
    "edgar",
    "cboe-daily",
    "ssga",
    "coinbase",
    "kraken",
    "bitstamp",
];

/// A settings file switching every [`KEYLESS`] source's data off but `on`'s.
pub fn data_settings(on: &[&str]) -> String {
    let switches: serde_json::Map<String, serde_json::Value> = KEYLESS
        .iter()
        .map(|id| (format!("data.{id}"), on.contains(id).into()))
        .collect();
    serde_json::Value::Object(switches).to_string()
}

/// `exe` headless on `root`'s `state`, `store` and `home`, `TAJI_WIRE=0`, stderr kept in `root/kernel.log`.
/// A fresh state dir gets [`data_settings`] with none on, so no test reads the
/// network; a relaunch keeps the settings it finds.
pub fn command(exe: &Path, root: &Path) -> Command {
    let state = root.join("state");
    let settings = state.join("settings.json");
    if !settings.exists() {
        std::fs::create_dir_all(&state).unwrap();
        std::fs::write(settings, data_settings(&[])).unwrap();
    }
    let mut command = Command::new(exe);
    command
        .current_dir(root)
        .env("HOME", root)
        // What `taji register` reads before HOME on Linux and Windows: a kernel here never sees the person's agent configs.
        .env("XDG_CONFIG_HOME", root.join(".config"))
        .env("APPDATA", root.join("AppData/Roaming"))
        .env("LOCALAPPDATA", root.join("AppData/Local"))
        .env("USERPROFILE", root)
        .env_remove("CLAUDE_CONFIG_DIR")
        .env_remove("GROK_HOME")
        .env_remove("HERMES_HOME")
        .env("TAJI_HOME", root.join("home"))
        .env("TAJI_STATE_DIR", &state)
        .env("TAJI_STORE_DIR", root.join("store"))
        .env("TAJI_HEADLESS", "1")
        .env("TAJI_NO_UPDATE_CHECK", "1")
        .env("TAJI_NO_REPORT", "1")
        .env("TAJI_WIRE", "0")
        .env_remove("TAJI_SNAPSHOT")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(std::fs::File::create(root.join("kernel.log")).unwrap());
    command
}

impl Kernel {
    /// The rule above, running `exe`; panics with `tails` on exit or at `HANG`.
    pub fn boot(
        exe: &Path,
        root: tempfile::TempDir,
        set: impl FnOnce(&mut Command),
        ready: impl Fn(&Kernel) -> bool,
    ) -> Kernel {
        taji_types::stage::heavy("a kernel process");
        let state = root.path().join("state");
        // The last run's: a relaunch must not read them as this one's.
        for published in ["wire-token", "agent-token", "wire-port"] {
            let path = state.join(published);
            if let Err(e) = std::fs::remove_file(&path)
                && e.kind() != std::io::ErrorKind::NotFound
            {
                panic!("{}: {e}", path.display());
            }
        }
        let mut command = command(exe, root.path());
        set(&mut command);
        let mut kernel = Kernel {
            child: command.spawn().unwrap(),
            port: 0,
            token: String::new(),
            root,
        };
        let deadline = Instant::now() + HANG;
        loop {
            if let Some(status) = kernel.child.try_wait().unwrap() {
                panic!(
                    "the kernel exited before its wire answered: {status}\n{}",
                    tails(kernel.root.path())
                );
            }
            if let Ok(token) = std::fs::read_to_string(state.join("wire-token"))
                && !token.is_empty()
            {
                // The port lands before the token.
                let Some(port) = std::fs::read_to_string(state.join("wire-port"))
                    .ok()
                    .and_then(|port| port.trim().parse().ok())
                else {
                    panic!(
                        "the kernel minted a token with no wire-port\n{}",
                        tails(kernel.root.path())
                    );
                };
                kernel.port = port;
                kernel.token = token.trim().to_string();
                if ready(&kernel) {
                    return kernel;
                }
            }
            assert!(
                Instant::now() < deadline,
                "the kernel was not ready in {HANG:?}\n{}",
                tails(kernel.root.path())
            );
            std::thread::sleep(Duration::from_millis(100));
        }
    }

    /// Status and body; `None` for no connection, no answer within `HANG`, or no status line.
    pub fn ask(&self, method: &str, path: &str, body: &str) -> Option<(u16, Vec<u8>)> {
        self.ask_with("", method, path, body)
    }

    /// [`Kernel::ask`] with `headers`, each line ended `\r\n`, sent beside the token.
    pub fn ask_with(
        &self,
        headers: &str,
        method: &str,
        path: &str,
        body: &str,
    ) -> Option<(u16, Vec<u8>)> {
        self.ask_within(HANG, headers, method, path, body)
    }

    /// [`Kernel::ask`] with `bound` in place of [`HANG`]. HTTP/1.0, so the
    /// answer is never chunked and ends at close.
    pub(crate) fn ask_within(
        &self,
        bound: Duration,
        headers: &str,
        method: &str,
        path: &str,
        body: &str,
    ) -> Option<(u16, Vec<u8>)> {
        let mut stream =
            TcpStream::connect_timeout(&SocketAddr::from(([127, 0, 0, 1], self.port)), bound)
                .ok()?;
        stream.set_read_timeout(Some(bound)).ok()?;
        stream.set_write_timeout(Some(bound)).ok()?;
        let request = format!(
            "{method} {path} HTTP/1.0\r\nhost: 127.0.0.1\r\nx-taji-token: {}\r\n{headers}content-type: application/json\r\ncontent-length: {}\r\n\r\n{body}",
            self.token,
            body.len()
        );
        stream.write_all(request.as_bytes()).ok()?;
        let mut answer = Vec::new();
        // A reset after the answer still leaves the answer; a timeout leaves none.
        if let Err(e) = stream.read_to_end(&mut answer)
            && matches!(
                e.kind(),
                std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
            )
        {
            return None;
        }
        if !answer.starts_with(b"HTTP/") {
            return None;
        }
        let status = std::str::from_utf8(answer.get(9..12)?).ok()?.parse().ok()?;
        let body = answer
            .windows(4)
            .position(|w| w == b"\r\n\r\n")
            .map_or_else(Vec::new, |at| answer[at + 4..].to_vec());
        Some((status, body))
    }
}

impl Kernel {
    /// Its exit status once it exits, as after `ui/quit`; panics with its tails at [`HANG`].
    pub fn exited(&mut self) -> ExitStatus {
        let root = self.root.path();
        exit_of(&mut self.child, "the kernel never exited", || tails(root))
    }

    /// `/ws/live` opened under the token, past its `hello`.
    pub fn changes(&self) -> Changes {
        let ask = format!("ws://127.0.0.1:{}/ws/live", self.port)
            .into_client_request()
            .unwrap();
        let tcp = TcpStream::connect(("127.0.0.1", self.port)).unwrap();
        let (mut socket, _) = tungstenite::client(ask, tcp).unwrap();
        let auth = serde_json::json!({"type": "auth", "token": self.token});
        socket.send(Message::text(auth.to_string())).unwrap();
        let mut changes = Changes {
            socket,
            deadline: Instant::now() + HANG,
        };
        assert_eq!(changes.frame("the live feed's hello")["type"], "hello");
        changes
    }

    /// What `read` answers once it is `Some`, read again after each frame of
    /// the live feed, which opens first so no change slips between.
    pub fn settled<T>(&self, what: &str, mut read: impl FnMut() -> Option<T>) -> T {
        let mut changes = self.changes();
        loop {
            if let Some(said) = read() {
                return said;
            }
            changes.next(what);
        }
    }
}

/// `child`'s exit status once it exits; past [`HANG`] it is killed and the
/// panic names `what` and `tails`.
pub fn exit_of(child: &mut Child, what: &str, tails: impl FnOnce() -> String) -> ExitStatus {
    let pid = child.id();
    let (sent, heard) = std::sync::mpsc::channel();
    std::thread::scope(|scope| {
        scope.spawn(move || sent.send(child.wait().unwrap()));
        heard.recv_timeout(HANG).unwrap_or_else(|_| {
            // Its waiter returns once it dies, so the scope can end.
            #[cfg(unix)]
            let kill = Command::new("kill").args(["-9", &pid.to_string()]).status();
            #[cfg(windows)]
            let kill = Command::new("taskkill")
                .args(["/F", "/PID", &pid.to_string()])
                .status();
            let _ = kill;
            panic!("{what} in {HANG:?}\n{}", tails())
        })
    })
}

/// A kernel's `/ws/live`, read blocking up to [`HANG`] from its opening.
pub struct Changes {
    socket: tungstenite::WebSocket<TcpStream>,
    deadline: Instant,
}

impl Changes {
    /// The next frame's header but a `beat`.
    fn frame(&mut self, what: &str) -> serde_json::Value {
        loop {
            let left = self.deadline.saturating_duration_since(Instant::now());
            assert!(!left.is_zero(), "{what}: not within {HANG:?}");
            self.socket.get_ref().set_read_timeout(Some(left)).unwrap();
            match self.socket.read() {
                Ok(Message::Binary(bytes)) => {
                    let n = u32::from_le_bytes(bytes[..4].try_into().unwrap()) as usize;
                    let header: serde_json::Value =
                        serde_json::from_slice(&bytes[4..4 + n]).unwrap();
                    if header["type"] != "beat" {
                        return header;
                    }
                }
                Ok(_) => {}
                Err(tungstenite::Error::Io(e))
                    if matches!(
                        e.kind(),
                        std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                    ) => {}
                Err(e) => panic!("{what}: the live feed broke: {e}"),
            }
        }
    }

    /// Blocks until the kernel frames a change (`changed`, `lagged` or `failed`).
    pub fn next(&mut self, what: &str) {
        self.frame(what);
    }
}

impl Drop for Kernel {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// The last lines of the kernel's stderr and of its log, which goes to the state dir.
fn tails(root: &Path) -> String {
    ["kernel.log", "state/taji.log"]
        .iter()
        .map(|file| {
            let text = std::fs::read_to_string(root.join(file)).unwrap_or_default();
            let lines: Vec<&str> = text.lines().collect();
            format!(
                "{file}:\n{}",
                lines[lines.len().saturating_sub(20)..].join("\n")
            )
        })
        .collect::<Vec<_>>()
        .join("\n")
}
