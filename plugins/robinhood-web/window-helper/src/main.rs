//! `taji-robinhood-window <profile dir> <port>`: starts the user's Chrome on a fixed DevTools port (a pipe would set
//! `navigator.webdriver` on the page), checks the port's listener is that Chrome, and relays one WebSocket to it:
//! each stdin line is one CDP message to Chrome, each message from Chrome one stdout line. Stdin's end closes Chrome
//! and exits 0; Chrome ending by itself, or its DevTools socket closing, exits 3 (Chrome closed with it); a port that
//! is taken or not Chrome's exits 4.

use std::ffi::OsString;
use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};
use std::process::{ExitCode, Stdio};
use std::time::{Duration, Instant};

use futures_util::{SinkExt, StreamExt};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::process::{Child, Command};
use tokio::sync::mpsc;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::protocol::WebSocketConfig;

/// How long Chrome has to end after `Browser.close`.
const CLOSE: Duration = Duration::from_secs(5);
/// How long Chrome has to open its port.
const READY: Duration = Duration::from_secs(20);
const POLL: Duration = Duration::from_millis(100);

/// An exit code and the line said on stderr.
struct Fail(u8, String);

impl From<std::io::Error> for Fail {
    fn from(e: std::io::Error) -> Self {
        Fail(1, e.to_string())
    }
}

fn main() -> ExitCode {
    let runtime = match tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::FAILURE;
        }
    };
    let code = match runtime.block_on(run()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(Fail(code, line)) => {
            eprintln!("{line}");
            ExitCode::from(code)
        }
    };
    // The stdin reader may still block in its read.
    runtime.shutdown_background();
    code
}

async fn run() -> Result<(), Fail> {
    let usage = || {
        Fail(
            1,
            "usage: taji-robinhood-window <profile dir> <port>".into(),
        )
    };
    let mut args = std::env::args_os().skip(1);
    let profile = PathBuf::from(args.next().ok_or_else(usage)?);
    let port: u16 = args
        .next()
        .and_then(|port| port.to_str()?.parse().ok())
        .filter(|&port| port != 0)
        .ok_or_else(usage)?;
    let home = real_home().map_err(|e| Fail(1, e))?;
    let chrome = find_chrome(home.as_deref())
        .ok_or_else(|| Fail(1, "Google Chrome is not installed".into()))?;

    let active = profile.join("DevToolsActivePort");
    match std::fs::remove_file(&active) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e.into()),
        _ => {}
    }
    drop(
        std::net::TcpListener::bind(("127.0.0.1", port))
            .map_err(|_| Fail(4, format!("port {port} is taken")))?,
    );

    let mut child = start(&chrome, &profile, port, home.as_deref())
        .map_err(|e| Fail(1, format!("{}: {e}", chrome.display())))?;
    let ws = match connect(&mut child, &active, port).await {
        Ok(ws) => ws,
        Err(fail) => {
            let _ = child.kill().await;
            return Err(fail);
        }
    };
    relay(child, ws).await
}

type Ws =
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

/// Waits for Chrome's port, checks its listener is Chrome, and opens the browser's WebSocket.
async fn connect(child: &mut Child, active: &Path, port: u16) -> Result<Ws, Fail> {
    let deadline = Instant::now() + READY;
    let url = loop {
        if let Some(status) = child.try_wait()? {
            return Err(Fail(3, format!("chrome exited: {status}")));
        }
        if let Some(url) = from_file(active, port)? {
            break url;
        }
        if let Some(url) = from_version(port).await? {
            break url;
        }
        if Instant::now() >= deadline {
            return Err(Fail(1, format!("chrome did not open port {port} in 20 s")));
        }
        tokio::time::sleep(POLL).await;
    };
    let chrome = child.id().ok_or_else(|| Fail(3, "chrome exited".into()))?;
    if !chromes(port, chrome)? {
        return Err(Fail(4, format!("port {port} is not chrome's")));
    }
    // Chrome's messages (a page's whole accessibility tree, a response body) are not bounded by tungstenite's defaults.
    let config = WebSocketConfig::default()
        .max_message_size(None)
        .max_frame_size(None);
    let (ws, _) = tokio_tungstenite::connect_async_with_config(url, Some(config), false)
        .await
        .map_err(|e| Fail(1, format!("chrome's websocket: {e}")))?;
    Ok(ws)
}

/// `DevToolsActivePort`'s URL once Chrome has written both its lines; the port it names must be ours.
fn from_file(active: &Path, port: u16) -> Result<Option<String>, Fail> {
    let text = match std::fs::read_to_string(active) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e.into()),
    };
    let mut lines = text.lines();
    let (Some(named), Some(path)) = (lines.next(), lines.next()) else {
        return Ok(None);
    };
    if named != port.to_string() {
        return Err(Fail(4, format!("chrome opened port {named}, not {port}")));
    }
    Ok(Some(format!("ws://127.0.0.1:{port}{path}")))
}

/// `/json/version`'s `webSocketDebuggerUrl`, for a Chrome that writes no `DevToolsActivePort` for a fixed port (Chrome
/// 159 on macOS and Linux).
async fn from_version(port: u16) -> Result<Option<String>, Fail> {
    let read = async {
        let mut stream = tokio::net::TcpStream::connect(("127.0.0.1", port)).await?;
        stream
            .write_all(
                format!("GET /json/version HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n\r\n").as_bytes(),
            )
            .await?;
        // Chrome keeps the connection open, `Connection: close` or not: the body ends at its `Content-Length`.
        let mut response = Vec::new();
        let mut chunk = [0; 4096];
        loop {
            let n = stream.read(&mut chunk).await?;
            response.extend_from_slice(&chunk[..n]);
            let text = String::from_utf8_lossy(&response);
            if let Some((head, body)) = text.split_once("\r\n\r\n") {
                let length = head.lines().find_map(|line| {
                    let (name, value) = line.split_once(':')?;
                    name.eq_ignore_ascii_case("content-length")
                        .then(|| value.trim().parse::<usize>().ok())?
                });
                if n == 0 || length.is_some_and(|length| body.len() >= length) {
                    return std::io::Result::Ok(
                        head.starts_with("HTTP/1.1 200").then(|| body.to_owned()),
                    );
                }
            }
            if n == 0 {
                return Ok(None);
            }
        }
    };
    let Ok(Ok(Some(body))) = tokio::time::timeout(Duration::from_secs(1), read).await else {
        return Ok(None);
    };
    let Some(url) = serde_json::from_str::<serde_json::Value>(&body)
        .ok()
        .and_then(|version| version["webSocketDebuggerUrl"].as_str().map(str::to_owned))
    else {
        return Ok(None);
    };
    if !url.starts_with(&format!("ws://127.0.0.1:{port}/")) {
        return Err(Fail(
            4,
            format!("chrome's websocket {url} is not on port {port}"),
        ));
    }
    Ok(Some(url))
}

/// Whether every listener on `port` is `chrome` or a process it started, and there is one.
fn chromes(port: u16, chrome: u32) -> Result<bool, Fail> {
    let listeners = listeners(port)?;
    let parents = parents()?;
    let descends = |mut pid: u32| {
        // Bounded: a parent table read mid-change may hold a cycle.
        for _ in 0..parents.len() {
            if pid == chrome {
                return true;
            }
            match parents.get(&pid) {
                Some(&parent) if parent != pid => pid = parent,
                _ => return false,
            }
        }
        false
    };
    Ok(!listeners.is_empty() && listeners.into_iter().all(descends))
}

/// Each process's parent, from `ps`.
fn parents() -> Result<std::collections::HashMap<u32, u32>, Fail> {
    let out = std::process::Command::new("ps")
        .args(["-A", "-o", "pid=,ppid="])
        .stderr(Stdio::null())
        .output()?;
    Ok(String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter_map(|line| {
            let mut fields = line.split_whitespace();
            Some((fields.next()?.parse().ok()?, fields.next()?.parse().ok()?))
        })
        .collect())
}

/// The processes listening on TCP `port`.
#[cfg(target_os = "macos")]
fn listeners(port: u16) -> Result<Vec<u32>, Fail> {
    let out = std::process::Command::new("/usr/sbin/lsof")
        .args(["-nP", &format!("-iTCP:{port}"), "-sTCP:LISTEN", "-Fp"])
        .stderr(Stdio::null())
        .output()?;
    Ok(String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter_map(|line| line.strip_prefix('p')?.parse().ok())
        .collect())
}

/// The processes holding a socket listening on IPv4 `port`: an inode of `/proc/net/tcp` found under `/proc/<pid>/fd`.
/// A listener this account cannot see is never found, so it is not Chrome's.
#[cfg(target_os = "linux")]
fn listeners(port: u16) -> Result<Vec<u32>, Fail> {
    let table = std::fs::read_to_string("/proc/net/tcp")?;
    let local = format!(":{port:04X}");
    // Columns: sl, local_address, rem_address, st, tx:rx, tr:when, retrnsmt, uid, timeout, inode.
    let sockets: Vec<String> = table
        .lines()
        .skip(1)
        .filter_map(|line| {
            let fields: Vec<&str> = line.split_whitespace().collect();
            (fields.len() > 9 && fields[1].ends_with(&local) && fields[3] == "0A")
                .then(|| format!("socket:[{}]", fields[9]))
        })
        .collect();
    let mut found = Vec::new();
    let mut held = std::collections::HashSet::new();
    for process in std::fs::read_dir("/proc")?.flatten() {
        let Some(pid) = process
            .file_name()
            .to_str()
            .and_then(|pid| pid.parse::<u32>().ok())
        else {
            continue;
        };
        let Ok(fds) = std::fs::read_dir(process.path().join("fd")) else {
            continue;
        };
        for fd in fds.flatten() {
            if let Ok(target) = std::fs::read_link(fd.path())
                && let Some(socket) = sockets
                    .iter()
                    .find(|socket| target.as_os_str() == socket.as_str())
            {
                held.insert(socket);
                found.push(pid);
            }
        }
    }
    // A socket no visible process holds is a stranger's: one this check refuses, as an unknown pid.
    if held.len() < sockets.len() {
        found.push(0);
    }
    Ok(found)
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
fn listeners(_: u16) -> Result<Vec<u32>, Fail> {
    Err(Fail(
        4,
        "the listener check is not built for this system yet".into(),
    ))
}

/// Relays stdin's lines to Chrome and its text frames to stdout until stdin ends, or Chrome or its socket does.
async fn relay(mut child: Child, ws: Ws) -> Result<(), Fail> {
    let (mut to_chrome, mut from_chrome) = ws.split();
    let (send, mut lines) = mpsc::channel::<String>(64);
    std::thread::spawn(move || {
        for line in std::io::stdin().lock().lines() {
            let Ok(line) = line else { break };
            if send.blocking_send(line).is_err() {
                break;
            }
        }
    });

    // A Chrome that dropped its DevTools socket answers no call: it is ended, as if it had exited.
    let dropped = || Fail(3, "chrome's devtools socket closed".into());
    loop {
        tokio::select! {
            line = lines.recv() => match line {
                Some(line) => {
                    if to_chrome.send(Message::text(line)).await.is_err() {
                        let _ = child.kill().await;
                        return Err(dropped());
                    }
                }
                None => break,
            },
            frame = from_chrome.next() => match frame {
                Some(Ok(Message::Text(text))) => {
                    let mut stdout = std::io::stdout().lock();
                    let _ = stdout
                        .write_all(text.as_bytes())
                        .and_then(|()| stdout.write_all(b"\n"))
                        .and_then(|()| stdout.flush());
                }
                Some(Ok(Message::Close(_)) | Err(_)) | None => {
                    let _ = child.kill().await;
                    return Err(dropped());
                }
                Some(Ok(_)) => {}
            },
            status = child.wait() => return Err(Fail(3, format!("chrome exited: {}", status?))),
        }
    }

    let _ = to_chrome
        .send(Message::text(r#"{"id":0,"method":"Browser.close"}"#))
        .await;
    if tokio::time::timeout(CLOSE, child.wait()).await.is_err() {
        child.kill().await?;
    }
    Ok(())
}

/// `TAJI_ROBINHOOD_CHROME`, else the first installed Chrome.
fn find_chrome(home: Option<&Path>) -> Option<PathBuf> {
    if let Some(path) = std::env::var_os("TAJI_ROBINHOOD_CHROME") {
        return Some(path.into());
    }
    let candidates: Vec<PathBuf> = if cfg!(target_os = "macos") {
        let app = "Applications/Google Chrome.app/Contents/MacOS/Google Chrome";
        [Some(Path::new("/")), home]
            .into_iter()
            .flatten()
            .map(|root| root.join(app))
            .collect()
    } else if cfg!(windows) {
        ["PROGRAMFILES", "PROGRAMFILES(X86)", "LOCALAPPDATA"]
            .into_iter()
            .filter_map(std::env::var_os)
            .map(|root| PathBuf::from(root).join("Google/Chrome/Application/chrome.exe"))
            .collect()
    } else {
        [
            "/usr/bin/google-chrome",
            "/usr/bin/google-chrome-stable",
            "/opt/google/chrome/chrome",
        ]
        .into_iter()
        .map(PathBuf::from)
        .collect()
    };
    candidates.into_iter().find(|path| path.exists())
}

/// The account's home: the supervisor's `HOME` is private, and Chrome reads its cookie key from the login keychain.
#[cfg(unix)]
fn real_home() -> Result<Option<PathBuf>, String> {
    use std::ffi::{CStr, OsStr};
    use std::os::unix::ffi::OsStrExt;

    let mut entry = std::mem::MaybeUninit::<libc::passwd>::uninit();
    let mut buffer = vec![0; 16 * 1024];
    let mut found = std::ptr::null_mut();
    // SAFETY: every pointer is to a live local, and the length is `buffer`'s.
    let code = unsafe {
        libc::getpwuid_r(
            libc::getuid(),
            entry.as_mut_ptr(),
            buffer.as_mut_ptr(),
            buffer.len(),
            &mut found,
        )
    };
    if code != 0 || found.is_null() {
        return Err("the account has no password entry".into());
    }
    // SAFETY: `found` is non-null, so `entry` is filled and `pw_dir` is a C string in `buffer`, which is live.
    let dir = unsafe { CStr::from_ptr((*found).pw_dir) };
    Ok(Some(PathBuf::from(OsStr::from_bytes(dir.to_bytes()))))
}

#[cfg(not(unix))]
fn real_home() -> Result<Option<PathBuf>, String> {
    Ok(None)
}

/// Chrome on `profile`, its DevTools on `127.0.0.1:<port>`.
fn start(chrome: &Path, profile: &Path, port: u16, home: Option<&Path>) -> std::io::Result<Child> {
    let mut data_dir = OsString::from("--user-data-dir=");
    data_dir.push(profile);
    let mut command = Command::new(chrome);
    command
        .arg(data_dir)
        .arg(format!("--remote-debugging-port={port}"))
        .args([
            "--no-first-run",
            "--no-default-browser-check",
            "--disable-backgrounding-occluded-windows",
            "--no-startup-window",
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    if let Some(home) = home {
        command.env("HOME", home);
    }
    command.spawn()
}
