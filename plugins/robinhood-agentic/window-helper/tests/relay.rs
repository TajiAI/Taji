//! The helper against a stand-in Chrome: this test binary re-run as `fake_chrome`, serving `/json/version` and a
//! WebSocket that echoes on the port it is given, in mode `file` writing `DevToolsActivePort`, and in mode `drop`
//! closing each WebSocket at once while it runs on.
#![cfg(unix)]

use std::io::{BufRead, BufReader, Write};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio_tungstenite::tungstenite::Message;

/// A temp dir holding a Chrome script, the profile, and a free port.
struct Setup {
    dir: PathBuf,
    chrome: PathBuf,
    port: u16,
}

impl Setup {
    fn new(name: &str, script: impl FnOnce(&Path) -> String) -> Setup {
        let dir = std::env::temp_dir().join(format!(
            "taji-robinhood-window-{name}-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let chrome = dir.join("chrome");
        std::fs::write(&chrome, script(&dir)).unwrap();
        std::fs::set_permissions(&chrome, std::fs::Permissions::from_mode(0o755)).unwrap();
        let port = std::net::TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        Setup { dir, chrome, port }
    }

    fn helper(&self) -> Command {
        let mut helper = Command::new(env!("CARGO_BIN_EXE_taji-robinhood-window"));
        helper
            .arg(self.dir.join("profile"))
            .arg(self.port.to_string())
            .env("TAJI_ROBINHOOD_CHROME", &self.chrome);
        helper
    }

    /// The helper run to its end on an empty stdin, killed past 30 s.
    fn output(&self) -> Output {
        let mut helper = self
            .helper()
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        wait(&mut helper, Duration::from_secs(30));
        helper.wait_with_output().unwrap()
    }
}

impl Drop for Setup {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// A script that runs `fake_chrome` in `mode`, with Chrome's arguments.
fn fake(mode: &str, background: bool) -> String {
    let run = format!(
        "'{}' fake_chrome --exact --nocapture --test-threads=1",
        std::env::current_exe().unwrap().display()
    );
    let run = if background {
        format!("({run} &)\nexec sleep 30")
    } else {
        format!("exec {run}")
    };
    format!("#!/bin/sh\nexport FAKE_CHROME={mode} FAKE_CHROME_ARGS=\"$*\"\n{run}\n")
}

/// `child`'s exit status, waited on a thread; past `limit` it is killed.
fn wait(child: &mut std::process::Child, limit: Duration) -> std::process::ExitStatus {
    let pid = child.id().to_string();
    let (sent, heard) = mpsc::channel();
    thread::scope(|scope| {
        scope.spawn(move || sent.send(child.wait().unwrap()));
        heard.recv_timeout(limit).unwrap_or_else(|_| {
            // Its waiter returns once it dies, so the scope can end.
            let _ = Command::new("kill").args(["-9", &pid]).status();
            panic!("the helper did not exit in {limit:?}")
        })
    })
}

#[test]
fn lines_cross_the_port_and_stdins_end_exits_0() {
    let setup = Setup::new("relay", |_| fake("version", false));
    let mut helper = setup
        .helper()
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdin = helper.stdin.take().unwrap();
    let stdout = BufReader::new(helper.stdout.take().unwrap());
    let (tx, lines) = mpsc::channel();
    thread::spawn(move || {
        for line in stdout.lines() {
            let _ = tx.send(line.unwrap());
        }
    });

    let sent = [
        r#"{"id":1,"method":"Browser.getVersion"}"#,
        r#"{"id":2,"method":"Browser.getVersion"}"#,
    ];
    for line in sent {
        writeln!(stdin, "{line}").unwrap();
    }
    for line in sent {
        assert_eq!(lines.recv_timeout(Duration::from_secs(30)).unwrap(), line);
    }

    drop(stdin);
    let status = wait(&mut helper, Duration::from_secs(7));
    assert!(status.success(), "{status}");
}

#[test]
fn a_new_tab_event_from_chrome_reaches_stdout_unchanged() {
    let setup = Setup::new("newtab", |_| fake("version", false));
    let mut helper = setup
        .helper()
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdin = helper.stdin.take().unwrap();
    let mut stdout = BufReader::new(helper.stdout.take().unwrap());
    let event = r#"{"method":"Target.targetCreated","params":{"targetInfo":{"targetId":"T9","type":"page","url":"https://example.test/"}}}"#;
    writeln!(stdin, "{event}").unwrap();
    let mut line = String::new();
    stdout.read_line(&mut line).unwrap();
    assert_eq!(line.trim_end(), event);

    drop(stdin);
    assert!(wait(&mut helper, Duration::from_secs(7)).success());
}

#[test]
fn a_closed_devtools_socket_exits_3_while_chrome_runs() {
    let setup = Setup::new("dropped", |_| fake("drop", false));
    let mut helper = setup
        .helper()
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let _stdin = helper.stdin.take().unwrap();
    let status = wait(&mut helper, Duration::from_secs(10));
    let out = helper.wait_with_output().unwrap();
    assert_eq!(status.code(), Some(3), "{out:?}");
    assert_eq!(
        String::from_utf8_lossy(&out.stderr).trim(),
        "chrome's devtools socket closed"
    );
}

#[test]
fn a_taken_port_is_refused_before_launch() {
    let setup = Setup::new("taken", |dir| {
        format!("#!/bin/sh\ntouch '{}'\n", dir.join("launched").display())
    });
    let _taken = std::net::TcpListener::bind(("127.0.0.1", setup.port)).unwrap();
    let out = setup.output();
    assert_eq!(out.status.code(), Some(4), "{out:?}");
    assert_eq!(
        String::from_utf8_lossy(&out.stderr).trim(),
        format!("port {} is taken", setup.port)
    );
    assert!(!setup.dir.join("launched").exists());
}

#[test]
fn a_listener_that_is_not_chromes_is_refused() {
    // Chrome sleeps; the port is served by a process its shell let go of, so not Chrome's descendant.
    let setup = Setup::new("stranger", |_| fake("file", true));
    let out = setup.output();
    if let Ok(pid) = std::fs::read_to_string(setup.dir.join("stranger.pid")) {
        // SAFETY: a signal to the stranger this test started.
        unsafe { libc::kill(pid.trim().parse().unwrap(), libc::SIGKILL) };
    }
    assert_eq!(out.status.code(), Some(4), "{out:?}");
    assert_eq!(
        String::from_utf8_lossy(&out.stderr).trim(),
        format!("port {} is not chrome's", setup.port)
    );
}

/// The stand-in Chrome, when a script above runs this binary with `FAKE_CHROME` set; else nothing.
#[test]
fn fake_chrome() {
    if std::env::var_os("FAKE_CHROME").is_none() {
        return;
    }
    let args = std::env::var("FAKE_CHROME_ARGS").unwrap();
    for refused in ["pipe", "automation", "headless", "remote-allow-origins"] {
        assert!(!args.contains(refused), "{args}");
    }
    let flag = |name: &str| {
        args.split(' ')
            .find_map(|arg| arg.strip_prefix(name))
            .unwrap()
            .to_owned()
    };
    let profile = PathBuf::from(flag("--user-data-dir="));
    let port: u16 = flag("--remote-debugging-port=").parse().unwrap();
    std::fs::create_dir_all(&profile).unwrap();
    std::fs::write(
        profile.parent().unwrap().join("stranger.pid"),
        std::process::id().to_string(),
    )
    .unwrap();
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(async {
            let listener = tokio::net::TcpListener::bind(("127.0.0.1", port))
                .await
                .unwrap();
            if std::env::var("FAKE_CHROME").unwrap() == "file" {
                std::fs::write(
                    profile.join("DevToolsActivePort"),
                    format!("{port}\n/devtools/browser/fake\n"),
                )
                .unwrap();
            }
            let _ = tokio::time::timeout(Duration::from_secs(30), serve(listener, port)).await;
        });
    std::process::exit(0);
}

/// `/json/version` on a connection left open, as Chrome does, and an echoing WebSocket (closed at once in mode
/// `drop`); a `Browser.close` exits.
async fn serve(listener: tokio::net::TcpListener, port: u16) {
    loop {
        let (mut socket, _) = listener.accept().await.unwrap();
        tokio::spawn(async move {
            let mut head = [0; 1024];
            let n = socket.peek(&mut head).await.unwrap();
            if !String::from_utf8_lossy(&head[..n])
                .to_ascii_lowercase()
                .contains("upgrade: websocket")
            {
                let mut request = [0; 1024];
                let _ = socket.read(&mut request).await;
                let body = format!(
                    r#"{{"webSocketDebuggerUrl":"ws://127.0.0.1:{port}/devtools/browser/fake"}}"#
                );
                let _ = socket
                    .write_all(
                        format!(
                            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{body}",
                            body.len()
                        )
                        .as_bytes(),
                    )
                    .await;
                std::future::pending::<()>().await;
            }
            let mut ws = tokio_tungstenite::accept_async(socket).await.unwrap();
            if std::env::var("FAKE_CHROME").unwrap() == "drop" {
                let _ = ws.close(None).await;
                std::future::pending::<()>().await;
            }
            while let Some(Ok(message)) = ws.next().await {
                if let Message::Text(text) = &message {
                    if text.contains("Browser.close") {
                        std::process::exit(0);
                    }
                    let _ = ws.send(message).await;
                }
            }
        });
    }
}
