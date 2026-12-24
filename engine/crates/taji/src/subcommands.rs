//! The subcommands of the one `taji` binary: the window and the stop.
//!
//! `taji ui [--background] [--gl] [--form <form>] [--target <desk_id>/<name>]` puts the web UI
//! (`/app/`) in a native window, so a user with no terminal seals the vault and
//! pastes keys in Taji itself, never a browser tab. It
//! asks the kernel on `127.0.0.1:$TAJI_WIRE` for its window (`ui/window`),
//! which the kernel starts keyed, first starting a headless kernel, detached,
//! when nothing listens there; it returns once a page has loaded (`ui/clients`
//! rose) or a window already open took the flags. `--gl` forces the page's
//! WebGL2 backend; `--form` opens the page's link sheet on that form,
//! `--target` names what a targeted form acts on, `<desk_id>/<name>`
//! (`<desk_id>/<source>` for an `import` form). `--background`, what a login's
//! launch asks, starts Taji as a window closed to the tray leaves it and
//! returns once the kernel has started it: no page loads, so none is waited for.
//! The window has no
//! reload; a dead page is closed and opened again. A bare `taji` (no argv, no
//! `TAJI_HEADLESS`) is `taji ui`.
//!
//! With `TAJI_WINDOW=<repo>/window` set, `taji ui` instead execs Electron on
//! that directory, which boots or attaches to the kernel itself and is not
//! keyed. The window is Electron (`window/`).
//!
//! `taji quit [--yes]` stops the kernel on `127.0.0.1:$TAJI_WIRE` (`0` or unset: the port in
//! `<state dir>/wire-port` when it exists; unset without it, 7780): `ui/quit` under the
//! state dir's token, then a wait until nothing listens there. Nothing to stop
//! is no failure, so an installer runs it before it writes over a Taji that
//! may or may not be running. While the kernel holds exits it refuses, naming
//! them, and exits [`HOLDS_EXITS`], unless `--yes` stops them too.
//!
//! `taji registry keygen <key file>` and `taji registry pack --registry <dir>
//! --key <key file> --publisher <name> <plugin dir>...` make the key a
//! registry is signed with and pack plugins into it (`crate::install::pack`).
//!
//! `taji plugin new <id> --feature [--dir <parent>]` writes a Rust feature
//! plugin scaffold, `--pane` a window-only one (a `Chart` pane over fixtures,
//! no backend), under `<parent, default cwd>/<id>/`; `taji plugin check
//! <dir>` holds a built plugin to its manifest and fixtures
//! (`crate::plugin_check`), its exit code the FAIL count. `taji plugin dev
//! <dir> [--headless]` runs a throwaway kernel under `<dir>/target/dev/` that
//! plays the plugin's fixtures live on one chart, with the window unless
//! `--headless` (`crate::plugin_dev`); it runs until a signal ends it.
//!
//! `taji mcp`, `taji link <form>`, `taji register …` run Taji's Bun programs
//! (the MCP bridge, the link flow, agent registration) under the shipped
//! `bin/bun`, guarded.
//!
//! `taji --help` (`-h`, `help`) and `taji --version` (`-V`) answer on stdout
//! before anything else runs ([`told`]).

use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

const POLL: Duration = Duration::from_millis(250);
/// How long `taji quit` waits, once `ui/quit` answered, for the kernel's
/// listener to close: the quit flush runs before the process exits.
pub(crate) const QUIT_WAIT: Duration = Duration::from_secs(15);
/// How long `taji ui` waits for a kernel to answer, and for the window's page
/// to load.
pub(crate) const UI_WAIT: Duration = Duration::from_secs(60);
/// The same for a kernel it started, while that lives: a Mac reads a newly
/// downloaded app slowly, and a first start took two minutes there.
const START_WAIT: Duration = Duration::from_secs(300);

const USAGE: &str = "usage: taji [<command>]; alone, taji ui

  taji ui [--background] [--gl] [--form <form>] [--target <desk_id>/<name>]  open Taji's window
  taji quit [--yes]  stop Taji; --yes stops the exits it holds too
  taji mcp [args...]  serve an agent over MCP on stdio
  taji link <form> [args...]  link an account or a source
  taji register ...  register Taji with an agent
  taji registry keygen <key file>  make the key a registry is signed with
  taji registry pack --registry <dir> --key <key file> --publisher <name> <plugin dir>...  pack plugins into a registry
  taji plugin new <id> (--feature | --pane) [--dir <parent>]  write a plugin's scaffold
  taji plugin check <dir>  hold a plugin to its manifest and fixtures
  taji plugin dev <dir> [--headless]  run a throwaway Taji on a plugin
  taji --help  print this
  taji --version  print the version";

/// Run one of Taji's Bun programs (`mcp`, `link`, `register`) under the guarded `bin/bun`.
pub fn bun_verb(verb: &str, args: &[String]) -> ! {
    let (name, source) = match verb {
        "mcp" => ("taji-mcp", "agent/src/mcp/stdio.ts"),
        "link" => ("taji-link", "agent/src/mcp/link.ts"),
        "register" => ("taji-register", "agent/src/register.ts"),
        _ => {
            eprintln!("{USAGE}");
            std::process::exit(2);
        }
    };
    let mut command = taji_bun::program(name, source).unwrap_or_else(|why| {
        eprintln!("cannot start taji {verb}: {why}");
        std::process::exit(1);
    });
    command.args(args);
    if std::env::var_os("TAJI_BIN").is_none() {
        command.env("TAJI_BIN", taji_bun::exe());
    }
    let why = exec_or_wait(command, &format!("taji {verb}"));
    eprintln!("{why}");
    std::process::exit(1);
}

fn exec_or_wait(mut command: std::process::Command, what: &str) -> String {
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        format!("cannot start {what}: {}", command.exec())
    }
    #[cfg(windows)]
    {
        // Ignore Ctrl-C in the parent while waiting so the child handles it first.
        // SAFETY: a null handler with TRUE sets this process's ignore-Ctrl-C flag; no pointer is passed.
        unsafe {
            windows_sys::Win32::System::Console::SetConsoleCtrlHandler(None, 1);
        }
        let status = match command.spawn().and_then(|mut child| child.wait()) {
            Ok(status) => status,
            Err(e) => return format!("cannot start {what}: {e}"),
        };
        std::process::exit(status.code().unwrap_or(1));
    }
}

/// `taji quit`'s exit code when the kernel refused to stop the exits it holds:
/// the Windows installer aborts on it, saying why, so no other end shares it.
const HOLDS_EXITS: i32 = 3;

/// What `verb` prints where all it asks is the commands or the version.
#[must_use]
pub fn told(verb: &str) -> Option<String> {
    match verb {
        "--help" | "-h" | "help" => Some(USAGE.into()),
        "--version" | "-V" => Some(format!("taji {}", crate::VERSION)),
        _ => None,
    }
}

/// The subcommand `verb` with `args` after it; answers the exit code.
pub fn run(verb: &str, args: &[String]) -> i32 {
    let done = match (verb, args) {
        ("ui", args) => ui_args(args)
            .ok_or_else(|| USAGE.to_string())
            .and_then(|parsed| ui(args, parsed)),
        ("quit", []) => quit(false),
        ("quit", [yes]) if yes == "--yes" => quit(true),
        ("registry", args) => registry(args),
        ("plugin", [check, dir]) if check == "check" => {
            let fails = crate::plugin_check::check(Path::new(dir));
            crate::exit_trace::exiting("taji plugin check", &format!("{fails} FAIL"));
            return i32::try_from(fails).unwrap_or(i32::MAX);
        }
        ("plugin", [dev, dir, flags @ ..])
            if dev == "dev" && (flags.is_empty() || flags == ["--headless"]) =>
        {
            // Every line dev says is its own, `dev: ` first, why it failed too.
            let failed = crate::plugin_dev::dev(Path::new(dir), !flags.is_empty()).is_err();
            if failed {
                crate::exit_trace::exiting("taji plugin dev", "exit 1");
            }
            return i32::from(failed);
        }
        ("plugin", args) => plugin(args),
        _ => Err(USAGE.into()),
    };
    match done {
        Ok(()) => {
            crate::exit_trace::exiting(&format!("taji {verb}"), "done");
            0
        }
        Err(e) => {
            let code = if e.ends_with(QUIT_ANYWAY) {
                HOLDS_EXITS
            } else {
                1
            };
            // `ui` logs to `ui.log`; any other's log is stderr, which says `e` once.
            let why = if verb == "ui" {
                e.clone()
            } else {
                format!("exit {code}")
            };
            crate::exit_trace::exiting(&format!("taji {verb}"), &why);
            eprintln!("taji {verb}: {e}");
            code
        }
    }
}

pub(crate) type UiArgs = (bool, bool, Option<String>, Option<String>);

/// No window: the app in its tray, as a closed window leaves it.
const BACKGROUND: &str = "--background";

/// `--background`, `--gl`, `--form <form>` and `--target` in any order, each
/// at most once; a target only beside a form, `<desk_id>/<name>`, no form with
/// `--background`, whose page never shows, and each only well-formed, so neither needs escaping beyond the target's one slash.
pub(crate) fn ui_args(args: &[String]) -> Option<UiArgs> {
    let (mut background, mut gl) = (false, false);
    let (mut form, mut target) = (None::<String>, None::<String>);
    let mut args = args.iter();
    while let Some(flag) = args.next() {
        match flag.as_str() {
            BACKGROUND if !background => background = true,
            "--gl" if !gl => gl = true,
            "--form" if form.is_none() => {
                let word = args.next().filter(|w| is_form(w))?;
                form = Some(word.clone());
            }
            "--target" if target.is_none() => target = Some(args.next()?.clone()),
            _ => return None,
        }
    }
    let well_formed = match (form.as_deref(), target.as_deref()) {
        (_, None) => true,
        (None, Some(_)) => false,
        (Some(_), Some(named)) => is_target(named),
    };
    (well_formed && !(background && form.is_some())).then_some((background, gl, form, target))
}

/// A form's word: lowercase and dashes, as the page's forms are spelled.
fn is_form(word: &str) -> bool {
    !word.is_empty() && word.bytes().all(|b| matches!(b, b'a'..=b'z' | b'-'))
}

/// `<desk_id>/<name>`: a uuid, then a name's own alphabet.
fn is_target(target: &str) -> bool {
    target.split_once('/').is_some_and(|(desk, name)| {
        uuid::Uuid::parse_str(desk).is_ok()
            && (1..=64).contains(&name.len())
            && name
                .bytes()
                .all(|b| matches!(b, b'a'..=b'z' | b'0'..=b'9' | b'_' | b'-'))
    })
}

fn port() -> Result<u16, String> {
    wire_port(
        std::env::var("TAJI_WIRE").ok().as_deref(),
        &taji_persist::state_dir(),
    )
}

/// `TAJI_WIRE`'s port. Unset or empty: the port the kernel on this state dir
/// wrote to `<state>/wire-port`, else 7780. `0` asks for a free port, which
/// must be in that file.
fn wire_port(value: Option<&str>, state: &Path) -> Result<u16, String> {
    let written = || {
        std::fs::read_to_string(state.join("wire-port"))
            .ok()
            .and_then(|written| written.trim().parse().ok())
    };
    match value.filter(|p| !p.is_empty()) {
        None => Ok(written().unwrap_or(7780)),
        Some(p) => match p.parse().map_err(|_| "TAJI_WIRE is not a port".to_string())? {
            0 => written().ok_or_else(|| "TAJI_WIRE=0 picks a free port: start the kernel first; it writes the port to <state dir>/wire-port".to_string()),
            port => Ok(port),
        },
    }
}

/// `taji registry keygen` and `taji registry pack`, each line it says printed.
fn registry(args: &[String]) -> Result<(), String> {
    let said = match args {
        [verb, file] if verb == "keygen" => {
            vec![crate::install::pack::keygen(Path::new(file))?]
        }
        [verb, rest @ ..] if verb == "pack" => {
            let (mut registry, mut key, mut publisher) = (None, None, None);
            let mut rest = rest.iter();
            let mut dirs = Vec::new();
            while let Some(arg) = rest.next() {
                let slot = match arg.as_str() {
                    "--registry" => &mut registry,
                    "--key" => &mut key,
                    "--publisher" => &mut publisher,
                    _ => {
                        dirs.push(PathBuf::from(arg));
                        continue;
                    }
                };
                *slot = Some(rest.next().ok_or(USAGE)?.clone());
            }
            let (Some(registry), Some(key), Some(publisher), false) =
                (registry, key, publisher, dirs.is_empty())
            else {
                return Err(USAGE.into());
            };
            crate::install::pack::pack(Path::new(&registry), Path::new(&key), &publisher, &dirs)?
        }
        _ => return Err(USAGE.into()),
    };
    for line in said {
        println!("{line}");
    }
    Ok(())
}

const GITIGNORE: (&str, &str) = (".gitignore", include_str!("plugin/scaffold/gitignore.tmpl"));

const FEATURE_FILES: &[(&str, &str)] = &[
    (
        "taji-plugin.toml",
        include_str!("plugin/scaffold/taji-plugin.toml.tmpl"),
    ),
    (
        "Cargo.toml",
        include_str!("plugin/scaffold/Cargo.toml.tmpl"),
    ),
    ("build.rs", include_str!("plugin/scaffold/build.rs.tmpl")),
    ("src/main.rs", include_str!("plugin/scaffold/main.rs.tmpl")),
    (
        "indicators/{{crate}}_ratio.rs",
        include_str!("plugin/scaffold/ratio.rs.tmpl"),
    ),
    (
        "fixtures/chains.jsonl",
        include_str!("plugin/scaffold/chains.jsonl.tmpl"),
    ),
    ("SKILL.md", include_str!("plugin/scaffold/SKILL.md.tmpl")),
    ("AGENTS.md", include_str!("plugin/scaffold/AGENTS.md.tmpl")),
    ("README.md", include_str!("plugin/scaffold/README.md.tmpl")),
    GITIGNORE,
];

const PANE_FILES: &[(&str, &str)] = &[
    (
        "taji-plugin.toml",
        include_str!("plugin/scaffold/pane/taji-plugin.toml.tmpl"),
    ),
    (
        "ui/plugin.tsx",
        include_str!("plugin/scaffold/pane/plugin.tsx.tmpl"),
    ),
    (
        "fixtures/screener.jsonl",
        include_str!("plugin/scaffold/pane/screener.jsonl.tmpl"),
    ),
    (
        "AGENTS.md",
        include_str!("plugin/scaffold/pane/AGENTS.md.tmpl"),
    ),
    (
        "README.md",
        include_str!("plugin/scaffold/pane/README.md.tmpl"),
    ),
    GITIGNORE,
];

/// `taji plugin new <id> (--feature | --pane) [--dir <parent>]`.
fn plugin(args: &[String]) -> Result<(), String> {
    let [verb, id, rest @ ..] = args else {
        return Err(USAGE.into());
    };
    if verb != "new" {
        return Err(USAGE.into());
    }
    let (mut feature, mut pane, mut dir) = (false, false, None::<PathBuf>);
    let mut rest = rest.iter();
    while let Some(flag) = rest.next() {
        match flag.as_str() {
            "--feature" if !feature => feature = true,
            "--pane" if !pane => pane = true,
            "--dir" if dir.is_none() => dir = Some(PathBuf::from(rest.next().ok_or(USAGE)?)),
            _ => return Err(USAGE.into()),
        }
    }
    if feature == pane {
        return Err(USAGE.into());
    }
    let parent = match dir {
        Some(parent) => parent,
        None => std::env::current_dir()
            .map_err(|e| format!("cannot read the current directory: {e}"))?,
    };
    let written = if feature {
        scaffold_feature(id, &parent)?
    } else {
        scaffold(id, &parent, PANE_FILES)?
    };
    println!("{}", written.display());
    Ok(())
}

/// A plugin id: `^[a-z][a-z0-9-]{0,63}$`.
fn is_plugin_id(id: &str) -> bool {
    let bytes = id.as_bytes();
    (1..=64).contains(&bytes.len())
        && bytes[0].is_ascii_lowercase()
        && bytes[1..]
            .iter()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || *b == b'-')
}

/// Writes `files` for `id` under `parent/<id>/`, each path and body with `{{id}}` and `{{crate}}` filled.
fn scaffold(id: &str, parent: &Path, files: &[(&str, &str)]) -> Result<PathBuf, String> {
    if !is_plugin_id(id) {
        return Err(format!(
            "plugin id `{id}` must start with a lowercase letter and hold 1 to 64 lowercase letters, digits or hyphens."
        ));
    }
    let dest = parent.join(id);
    if dest.symlink_metadata().is_ok() {
        return Err(format!(
            "{} already exists; choose another id or remove it first.",
            dest.display()
        ));
    }
    let crate_name = id.replace('-', "_");
    for (rel, template) in files {
        let rel = rel.replace("{{id}}", id).replace("{{crate}}", &crate_name);
        let body = template
            .replace("{{id}}", id)
            .replace("{{crate}}", &crate_name);
        let path = dest.join(&rel);
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        }
        std::fs::write(&path, &body).map_err(|e| format!("{}: {e}", path.display()))?;
    }
    Ok(dest)
}

/// The feature scaffold: its files and the repo's toolchain pin.
fn scaffold_feature(id: &str, parent: &Path) -> Result<PathBuf, String> {
    let dest = scaffold(id, parent, FEATURE_FILES)?;
    let channel = include_str!("../../../../rust-toolchain.toml")
        .lines()
        .find_map(|l| l.strip_prefix("channel = \"")?.strip_suffix('"'))
        .ok_or("the repo's rust-toolchain.toml names no channel")?;
    let pin = dest.join("rust-toolchain.toml");
    std::fs::write(&pin, format!("[toolchain]\nchannel = \"{channel}\"\n"))
        .map_err(|e| format!("{}: {e}", pin.display()))?;
    Ok(dest)
}

fn ui(args: &[String], _: UiArgs) -> Result<(), String> {
    if std::env::var_os("TAJI_WINDOW").is_some_and(|w| !w.is_empty()) {
        println!("taji ui: TAJI_WINDOW is set, so this window is not keyed");
        return electron::exec(args);
    }
    let state = taji_persist::state_dir();
    let port = up(&state)?;
    open(port, &state, args, UI_WAIT)
}

/// The port of the kernel on this state dir. When nothing listens there, this
/// binary started headless and detached, so the kernel outlives `taji ui`;
/// then [`answered`], the port and the token read again each poll as a
/// `TAJI_WIRE=0` kernel writes both at its start.
fn up(state: &Path) -> Result<u16, String> {
    let wire = std::env::var("TAJI_WIRE").ok();
    let listens = wire_port(wire.as_deref(), state).is_ok_and(|port| connect(port, POLL).is_ok());
    let mut started = None;
    if !listens {
        let mut kernel = std::process::Command::new(taji_bun::exe());
        kernel
            .env("TAJI_HEADLESS", "1")
            .env("TAJI_WIRE", wire.as_deref().unwrap_or("7780"))
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(boot_stderr(state));
        #[cfg(unix)]
        std::os::unix::process::CommandExt::process_group(&mut kernel, 0);
        let child = crate::home::no_window(&mut kernel).spawn();
        started = Some(child.map_err(|e| format!("cannot start Taji: {e}"))?);
    }
    let ask = |wait| {
        let port = wire_port(wire.as_deref(), state).ok()?;
        let (status, _) = call(port, state, "GET /read/ui/clients", "", wait).ok()?;
        (status == 200).then_some(port)
    };
    answered(|| limit(started.as_mut(), state), ask).ok_or_else(|| unanswered(state))
}

/// How long `taji ui` waits in all, `started` the kernel it started: with no
/// end where that one left the state to another still starting (exit 0), for as
/// long as the state is held.
fn limit(started: Option<&mut std::process::Child>, state: &Path) -> Duration {
    match started.map(std::process::Child::try_wait) {
        Some(Ok(None)) => START_WAIT,
        Some(Ok(Some(left))) if left.success() && crate::instance::held(state) => Duration::MAX,
        _ => UI_WAIT,
    }
}

/// What `ask` finds, polled until `limit`, read again at each poll, has
/// passed. `ask` is given how long it may take.
fn answered(
    mut limit: impl FnMut() -> Duration,
    mut ask: impl FnMut(Duration) -> Option<u16>,
) -> Option<u16> {
    let since = Instant::now();
    loop {
        let left = limit().saturating_sub(since.elapsed());
        if let Some(port) = ask(left.min(UI_WAIT)) {
            return Some(port);
        }
        if left.is_zero() {
            return None;
        }
        std::thread::sleep(POLL);
    }
}

/// Where a kernel `taji ui` started writes its stderr: the reason it left,
/// when it left before it answered (a port another program holds, another Taji
/// on the state dir, a store that would not open).
fn boot_err(state: &Path) -> PathBuf {
    state.join("boot.err")
}

/// A fresh [`boot_err`] for the kernel about to start, or nowhere where the
/// state dir will not take one.
fn boot_stderr(state: &Path) -> std::process::Stdio {
    let _ = std::fs::create_dir_all(state);
    std::fs::File::create(boot_err(state)).map_or_else(|_| std::process::Stdio::null(), Into::into)
}

/// `taji ui`'s failure when no kernel answered in time: the last line the
/// kernel wrote to [`boot_err`], where it wrote one.
fn unanswered(state: &Path) -> String {
    let why = std::fs::read_to_string(boot_err(state)).unwrap_or_default();
    match why.lines().rev().find(|line| !line.trim().is_empty()) {
        Some(line) => format!("Taji did not answer: {}", line.trim()),
        None => "Taji did not answer".into(),
    }
}

/// `ui/window` with `args` to the kernel on `port`; done at once where a
/// window was already open or `args` ask for none (`--background`), else once
/// `ui/clients` rises, else a failure after `wait` naming the window's log.
pub(crate) fn open(port: u16, state: &Path, args: &[String], wait: Duration) -> Result<(), String> {
    let before = clients(port, state, wait)?;
    let body = serde_json::json!({ "args": args }).to_string();
    let (status, answer) = call(port, state, "POST /verb/ui/window", &body, wait)?;
    let answer: serde_json::Value = serde_json::from_str(&answer).unwrap_or_default();
    if status != 200 {
        return Err(answer["reason"]
            .as_str()
            .map_or_else(|| format!("ui/window answered {status}"), str::to_string));
    }
    if answer["keyed"] == false {
        println!("taji ui: TAJI_UI_DIR is set, so this window is not keyed");
    }
    if answer["open"] == true || args.iter().any(|arg| arg == BACKGROUND) {
        return Ok(());
    }
    let deadline = Instant::now() + wait;
    while Instant::now() < deadline {
        std::thread::sleep(POLL);
        if clients(port, state, wait)? > before {
            return Ok(());
        }
    }
    Err(format!(
        "no window loaded within {wait:?}: see {}",
        state.join("window.log").display()
    ))
}

/// `ui/clients`: how many pages bought this run's token.
fn clients(port: u16, state: &Path, wait: Duration) -> Result<u64, String> {
    let (status, answer) = call(port, state, "GET /read/ui/clients", "", wait)?;
    serde_json::from_str::<serde_json::Value>(&answer)
        .ok()
        .and_then(|answer| answer["clients"].as_u64())
        .filter(|_| status == 200)
        .ok_or_else(|| format!("ui/clients answered {status}"))
}

/// [`call_raw`]'s answer, its body as text.
pub(crate) fn call(
    port: u16,
    state: &Path,
    line: &str,
    body: &str,
    wait: Duration,
) -> Result<(u16, String), String> {
    let (status, body) = call_raw(port, state, line, body, wait)?;
    Ok((status, String::from_utf8_lossy(&body).into_owned()))
}

/// `line` (`<method> <path>`) with `body` to the kernel on `port`, under the
/// token in `<state>/wire-token`, and no more than `wait` for it to connect
/// or answer: the status and the bytes of the answer's body.
pub(crate) fn call_raw(
    port: u16,
    state: &Path,
    line: &str,
    body: &str,
    wait: Duration,
) -> Result<(u16, Vec<u8>), String> {
    let token = std::fs::read_to_string(state.join("wire-token"))
        .map_err(|e| format!("{}: {e}", state.join("wire-token").display()))?;
    let mut stream = connect(port, wait).map_err(|e| format!("127.0.0.1:{port}: {e}"))?;
    let answer =
        request(&mut stream, token.trim(), line, body, wait).map_err(|e| format!("{line}: {e}"))?;
    let status = (answer.split(|b| *b == b' ').nth(1))
        .and_then(|code| std::str::from_utf8(code).ok()?.parse().ok())
        .ok_or_else(|| format!("{line}: no HTTP answer"))?;
    let body = (answer.windows(4).position(|w| w == b"\r\n\r\n"))
        .map_or_else(Vec::new, |at| answer[at + 4..].to_vec());
    Ok((status, body))
}

/// `taji quit`, on this process's port and state dir, its outcome one line;
/// `yes` stops the exits Taji holds too.
fn quit(yes: bool) -> Result<(), String> {
    let port = port()?;
    let said = stop(
        port,
        &taji_persist::state_dir().join("wire-token"),
        QUIT_WAIT,
        yes,
    )?;
    println!("taji quit: {said}");
    Ok(())
}

/// How a refusal to stop held exits ends: how to stop them anyway.
const QUIT_ANYWAY: &str = "Run `taji quit --yes` to stop them and quit";

/// `ui/quit` to the kernel on `port` under the token in `token`, with
/// `stop_exits` when `yes`, then up to `wait` for its listener to close;
/// answers what happened. No token file, or no listener, is nothing to stop
/// and no failure; a refusal (for held exits, the kernel's words, then
/// [`QUIT_ANYWAY`]), or a listener still open at `wait`, is one.
pub(crate) fn stop(port: u16, token: &Path, wait: Duration, yes: bool) -> Result<String, String> {
    let Ok(held) = std::fs::read_to_string(token) else {
        return Ok(format!("nothing to stop: {} is absent", token.display()));
    };
    let mut stream = match connect(port, wait) {
        Ok(stream) => stream,
        Err(e) if unheard(&e) => {
            return Ok(format!(
                "nothing to stop: nothing listens on 127.0.0.1:{port}"
            ));
        }
        Err(e) => return Err(format!("127.0.0.1:{port}: {e}")),
    };
    let body = if yes { r#"{"stop_exits":true}"# } else { "{}" };
    let answer = request(&mut stream, held.trim(), "POST /verb/ui/quit", body, wait)
        .map_err(|e| format!("ui/quit: {e}"))?;
    let answer = String::from_utf8_lossy(&answer);
    let said: serde_json::Value = answer
        .split_once("\r\n\r\n")
        .and_then(|(_, body)| serde_json::from_str(body).ok())
        .unwrap_or_default();
    if said["error"] == "holds_exits" {
        let reason = said["reason"].as_str().unwrap_or_default();
        return Err(format!("{reason}. {QUIT_ANYWAY}"));
    }
    if !answer.starts_with("HTTP/1.1 200") {
        return Err(format!(
            "ui/quit refused: {}",
            answer.lines().next().unwrap_or_default().trim()
        ));
    }
    let deadline = Instant::now() + wait;
    loop {
        match connect(port, POLL) {
            Err(e) if unheard(&e) => return Ok(format!("stopped Taji on 127.0.0.1:{port}")),
            _ if Instant::now() > deadline => {
                return Err(format!(
                    "Taji still listens on 127.0.0.1:{port} {wait:?} after ui/quit"
                ));
            }
            _ => std::thread::sleep(POLL),
        }
    }
}

/// Whether a connect's failure says nothing listens: only a completed connect
/// proves a listener, as Windows refuses one to a closed loopback port only
/// after retrying its SYN for about 2 s, so a shorter connect times out instead.
fn unheard(e: &std::io::Error) -> bool {
    matches!(
        e.kind(),
        std::io::ErrorKind::ConnectionRefused | std::io::ErrorKind::TimedOut
    )
}

/// A connection to the kernel on `port`, given up after `wait`: a kernel still
/// booting accepts into its backlog and answers nothing.
fn connect(port: u16, wait: Duration) -> std::io::Result<TcpStream> {
    let addr = std::net::SocketAddr::from(([127, 0, 0, 1], port));
    TcpStream::connect_timeout(&addr, wait.max(POLL))
}

/// `line` (`<method> <path>`) with `body` on `stream` under `token`: the
/// whole answer's bytes, read to the close the wire makes after each reply, `wait` at
/// most between one read and the next. One write: a `write!` straight onto the
/// socket sends each piece of the format as its own segment.
fn request(
    stream: &mut TcpStream,
    token: &str,
    line: &str,
    body: &str,
    wait: Duration,
) -> std::io::Result<Vec<u8>> {
    let wait = wait.max(POLL);
    stream.set_read_timeout(Some(wait))?;
    stream.set_write_timeout(Some(wait))?;
    let timed_out = |e: std::io::Error| match e.kind() {
        std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut => std::io::Error::new(
            std::io::ErrorKind::TimedOut,
            format!("no answer within {wait:?}"),
        ),
        _ => e,
    };
    let head = format!(
        "{line} HTTP/1.1\r\nHost: 127.0.0.1\r\nx-taji-token: {token}\r\n\
         Content-Length: {}\r\n\r\n{body}",
        body.len(),
    );
    stream.write_all(head.as_bytes()).map_err(timed_out)?;
    let mut answer = Vec::new();
    stream.read_to_end(&mut answer).map_err(timed_out)?;
    Ok(answer)
}

/// The variables the kernel's own window inherits, by name; it sets the rest.
#[cfg(not(windows))]
const INHERITED: &[&str] = &[
    "HOME",
    "USER",
    "LOGNAME",
    "PATH",
    "TMPDIR",
    "LANG",
    "LC_ALL",
    "LC_CTYPE",
    "DISPLAY",
    "WAYLAND_DISPLAY",
    "XDG_RUNTIME_DIR",
    "XDG_SESSION_TYPE",
    "XDG_CURRENT_DESKTOP",
    "XAUTHORITY",
    "XDG_CONFIG_HOME",
    "DBUS_SESSION_BUS_ADDRESS",
];
#[cfg(windows)]
const INHERITED: &[&str] = WINDOWS_ENV;

/// What a Windows child needs of the kernel's environment, a `.cmd` too
/// (`ComSpec`, `PATHEXT`): the window's inheritance there and the agent
/// adapter's ([`crate::agent`]).
#[cfg(any(windows, test))]
pub(crate) const WINDOWS_ENV: &[&str] = &[
    "SystemRoot",
    "SystemDrive",
    "windir",
    "USERPROFILE",
    "USERNAME",
    "APPDATA",
    "LOCALAPPDATA",
    "ProgramData",
    "TEMP",
    "TMP",
    "PATH",
    "ComSpec",
    "PATHEXT",
];

#[cfg(test)]
static TEST_WINDOW: std::sync::Mutex<Option<PathBuf>> = std::sync::Mutex::new(None);

/// The program [`spawn_window`] starts in place of the window; `None` restores it.
#[cfg(all(test, unix))]
pub(crate) fn set_test_window(program: Option<&Path>) {
    *TEST_WINDOW
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = program.map(Path::to_path_buf);
}

/// The kernel's own window, `args` after `--keyed` when there is a `key`,
/// on `port` and `state`: this build's window (`<repo>/window` on a debug
/// build, else the package's) on an environment of [`INHERITED`] and what the
/// kernel sets, never the kernel's whole one (`ELECTRON_RUN_AS_NODE` would
/// make it a Node shell); `TAJI_SPAWNED` among them, so a packaged window
/// started unkeyed never hands off to `taji ui` again, and `TAJI_THROWAWAY`
/// on throwaway folders ([`crate::home::throwaway`]), so it leaves the
/// person's Start Menu shortcut alone. The key goes to its standard input alone
/// ([`keyed_stdin`]); its standard error appends to `<state>/window.log`
/// itself, not through the kernel, so the window's last words survive the
/// kernel's death; the file rolls to `window.log.1` at each spawn once it
/// reaches [`crate::kernel::LOG_CAP`]; a thread waits it out. On macOS it is spawned as its own responsible process
/// (`spawn_disclaimed`), else a terminal-started kernel's microphone and
/// Apple-events prompts would name the terminal, not Taji.
pub fn spawn_window(
    args: &[String],
    key: Option<&str>,
    port: u16,
    state: &Path,
) -> Result<(), String> {
    #[cfg(test)]
    let stub = TEST_WINDOW
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clone();
    #[cfg(not(test))]
    let stub: Option<PathBuf> = None;
    let mut command = match stub {
        Some(stub) => std::process::Command::new(stub),
        None => {
            // Only a debug build names the checkout: a release binary carries no build path.
            #[cfg(debug_assertions)]
            let dev = Some(Path::new(env!("TAJI_CHECKOUT")).join("window"));
            #[cfg(not(debug_assertions))]
            let dev: Option<PathBuf> = None;
            electron::command(dev.as_deref())?
        }
    };
    command.env_clear();
    for name in INHERITED {
        if let Some(value) = std::env::var_os(name) {
            command.env(name, value);
        }
    }
    command
        .env("TAJI_BIN", taji_bun::exe())
        .env("TAJI_WIRE", port.to_string())
        .env("TAJI_STATE_DIR", state)
        .env("TAJI_SPAWNED", "1");
    if crate::home::throwaway() {
        command.env("TAJI_THROWAWAY", "1");
    }
    if key.is_some() {
        command.arg("--keyed");
    }
    command.args(args);
    let log = crate::kernel::open_append_capped(&state.join("window.log"), crate::kernel::LOG_CAP)
        .map_err(|e| format!("{}: {e}", state.join("window.log").display()))?;
    let stdin = key
        .map(keyed_stdin)
        .transpose()
        .map_err(|e| format!("cannot hand the window its key: {e}"))?;
    #[cfg(target_os = "macos")]
    {
        spawn_disclaimed(&command, stdin, &log).map_err(|e| format!("cannot start the window: {e}"))
    }
    #[cfg(not(target_os = "macos"))]
    {
        command
            .stdin(stdin.map_or_else(std::process::Stdio::null, Into::into))
            .stdout(std::process::Stdio::null())
            .stderr(log);
        let mut child = taji_host::sandbox::start(&mut command)
            .map_err(|e| format!("cannot start the window: {e}"))?;
        std::thread::spawn(move || child.wait());
        Ok(())
    }
}

#[cfg(unix)]
type KeyEnd = std::os::fd::OwnedFd;
#[cfg(windows)]
type KeyEnd = std::io::PipeReader;

/// A standard input holding `key`'s line with its writer already closed, so
/// the window reads it to the end. On unix one end of a socket pair: a
/// same-user process can open a pipe through `/proc/<pid>/fd/0` and read the
/// key first, a socket it cannot. Windows keeps a pipe, a stated limit.
fn keyed_stdin(key: &str) -> std::io::Result<KeyEnd> {
    #[cfg(unix)]
    let (mut writer, reader) = std::os::unix::net::UnixStream::pair()?;
    #[cfg(windows)]
    let (reader, mut writer) = std::io::pipe()?;
    writer.write_all(format!("{key}\n").as_bytes())?;
    #[cfg(unix)]
    let reader = std::os::fd::OwnedFd::from(reader);
    Ok(reader)
}

/// `command` started with `posix_spawn` and the disclaim attribute, which
/// makes the child its own responsible process for macOS's privacy prompts
/// (Chromium's way): the key stays on a socket no other process can reach,
/// where a path (fifo, socket) is open to any same-user process. `command`
/// is as `spawn_window` built it, so its environment is exactly its
/// explicit one. A thread waits the child out.
#[cfg(target_os = "macos")]
fn spawn_disclaimed(
    command: &std::process::Command,
    stdin: Option<KeyEnd>,
    log: &std::fs::File,
) -> std::io::Result<()> {
    use std::ffi::{CString, OsStr};
    use std::os::fd::AsRawFd as _;
    use std::os::unix::ffi::OsStrExt as _;

    unsafe extern "C" {
        // libquarantine, in libSystem; Chromium and VS Code call it.
        fn responsibility_spawnattrs_setdisclaim(
            attr: *mut libc::posix_spawnattr_t,
            disclaim: libc::c_int,
        ) -> libc::c_int;
    }
    fn check(rc: libc::c_int) -> std::io::Result<()> {
        match rc {
            0 => Ok(()),
            errno => Err(std::io::Error::from_raw_os_error(errno)),
        }
    }
    let c = |s: &OsStr| CString::new(s.as_bytes()).map_err(std::io::Error::other);
    let program = c(command.get_program())?;
    let argv = std::iter::once(command.get_program())
        .chain(command.get_args())
        .map(c)
        .collect::<Result<Vec<_>, _>>()?;
    let envp = command
        .get_envs()
        .filter_map(|(k, v)| Some((k, v?)))
        .map(|(k, v)| {
            let mut pair = k.as_bytes().to_vec();
            pair.push(b'=');
            pair.extend(v.as_bytes());
            CString::new(pair).map_err(std::io::Error::other)
        })
        .collect::<Result<Vec<_>, _>>()?;
    let pointers = |list: &[CString]| {
        list.iter()
            .map(|s| s.as_ptr())
            .chain([std::ptr::null()])
            .collect::<Vec<_>>()
    };
    let (argv, envp) = (pointers(&argv), pointers(&envp));
    let null = c(OsStr::new("/dev/null"))?;

    let mut attr = std::mem::MaybeUninit::<libc::posix_spawnattr_t>::uninit();
    let mut actions = std::mem::MaybeUninit::<libc::posix_spawn_file_actions_t>::uninit();
    // SAFETY: `attr` and `actions` are initialised by their `init` before any other
    // use and destroyed once below; every pointer passed outlives the call, and
    // `argv` and `envp` are NULL-terminated.
    let pid = unsafe {
        check(libc::posix_spawnattr_init(attr.as_mut_ptr()))?;
        if let Err(e) = check(libc::posix_spawn_file_actions_init(actions.as_mut_ptr())) {
            libc::posix_spawnattr_destroy(attr.as_mut_ptr());
            return Err(e);
        }
        let mut pid: libc::pid_t = 0;
        let spawned = (|| {
            // Rust ignores SIGPIPE; the window gets the default back.
            let mut default = std::mem::MaybeUninit::<libc::sigset_t>::uninit();
            libc::sigemptyset(default.as_mut_ptr());
            libc::sigaddset(default.as_mut_ptr(), libc::SIGPIPE);
            check(libc::posix_spawnattr_setsigdefault(
                attr.as_mut_ptr(),
                default.as_ptr(),
            ))?;
            check(libc::posix_spawnattr_setflags(
                attr.as_mut_ptr(),
                libc::POSIX_SPAWN_SETSIGDEF as libc::c_short,
            ))?;
            check(responsibility_spawnattrs_setdisclaim(attr.as_mut_ptr(), 1))?;
            match &stdin {
                Some(key) => check(libc::posix_spawn_file_actions_adddup2(
                    actions.as_mut_ptr(),
                    key.as_raw_fd(),
                    0,
                ))?,
                None => check(libc::posix_spawn_file_actions_addopen(
                    actions.as_mut_ptr(),
                    0,
                    null.as_ptr(),
                    libc::O_RDONLY,
                    0,
                ))?,
            }
            check(libc::posix_spawn_file_actions_addopen(
                actions.as_mut_ptr(),
                1,
                null.as_ptr(),
                libc::O_WRONLY,
                0,
            ))?;
            check(libc::posix_spawn_file_actions_adddup2(
                actions.as_mut_ptr(),
                log.as_raw_fd(),
                2,
            ))?;
            check(libc::posix_spawn(
                &mut pid,
                program.as_ptr(),
                actions.as_ptr(),
                attr.as_ptr(),
                argv.as_ptr().cast(),
                envp.as_ptr().cast(),
            ))
        })();
        libc::posix_spawn_file_actions_destroy(actions.as_mut_ptr());
        libc::posix_spawnattr_destroy(attr.as_mut_ptr());
        spawned?;
        pid
    };
    std::thread::spawn(move || {
        let mut status = 0;
        // SAFETY: `pid` is this function's own child, reaped here alone.
        unsafe { libc::waitpid(pid, &mut status, 0) }
    });
    Ok(())
}

/// The Electron window: `<repo>/window` (`TAJI_WINDOW` on `taji ui`, the
/// debug kernel's own checkout for [`spawn_window`]), else the package's
/// window binary, found from `resources/bin/taji` by [`window_of`]. With
/// `TAJI_WINDOW`, `taji ui` execs it on unix, so the bridge's detached spawn
/// and a shell's `taji ui` wait on one process; on Windows a child this
/// process waits out.
pub(crate) mod electron {
    use std::path::{Path, PathBuf};
    use std::process::Command;

    /// The window binary relative to the package root, three levels above the kernel.
    #[cfg(target_os = "macos")]
    const WINDOW: &str = "MacOS/Taji";
    #[cfg(windows)]
    const WINDOW: &str = "Taji.exe";
    #[cfg(not(any(target_os = "macos", windows)))]
    const WINDOW: &str = "Taji";

    /// `<root>/resources/bin/taji` → `<root>/<window>`: `Contents/` on macOS, the
    /// install dir on Windows, `/opt/taji` on Linux. Path arithmetic, no `..`: a
    /// `\\?\` path does not resolve one.
    pub fn window_of(exe: &Path, window: &str) -> Option<PathBuf> {
        Some(exe.ancestors().nth(3)?.join(window))
    }

    /// The window's program: Electron on `window`, a `<repo>/window`, else
    /// the package's window binary. No argument or environment of its own.
    pub fn command(window: Option<&Path>) -> Result<Command, String> {
        match window {
            Some(window) => {
                // The binary itself, not `.bin/electron`: that is a Node shim, and a
                // LaunchServices launch has no `node` on its PATH. `path.txt` is the
                // rule Electron's own `index.js` follows.
                let electron = window.join("node_modules/electron");
                let path = std::fs::read_to_string(electron.join("path.txt")).map_err(|_| {
                    format!("no Electron under {}: run make setup", window.display())
                })?;
                let mut command = Command::new(electron.join("dist").join(path.trim()));
                command.arg(window);
                Ok(command)
            }
            None => {
                let bundled = window_of(&taji_bun::exe(), WINDOW).filter(|w| w.exists());
                let Some(bundled) = bundled else {
                    return Err(
                        "no Taji window: run from the Taji package or set TAJI_WINDOW=<repo>/window"
                            .into(),
                    );
                };
                Ok(Command::new(bundled))
            }
        }
    }

    pub fn exec(args: &[String]) -> Result<(), String> {
        let window = std::env::var_os("TAJI_WINDOW").filter(|w| !w.is_empty());
        let mut command = command(window.as_deref().map(Path::new))?;
        command.args(args);
        if std::env::var_os("TAJI_BIN").is_none() {
            command.env("TAJI_BIN", taji_bun::exe());
        }
        Err(super::exec_or_wait(command, "the window"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DESK: &str = "019a1f3c-0000-7000-8000-000000000001";

    fn words(args: &[&str]) -> Vec<String> {
        args.iter().map(ToString::to_string).collect()
    }

    #[test]
    fn ui_refuses_what_it_cannot_put_in_the_url() {
        for bad in [
            vec!["--target".to_string(), format!("{DESK}/breakout")],
            words(&["--form", "chart", "--target", "not-a-uuid/breakout"]),
            vec![
                "--form".into(),
                "chart".into(),
                "--target".into(),
                format!("{DESK}/Breakout"),
            ],
            vec![
                "--form".into(),
                "chart".into(),
                "--target".into(),
                format!("{DESK}/breakout/x"),
            ],
            words(&["--form", "a&b=c"]),
            words(&["--form"]),
            words(&["--gl", "--gl"]),
            words(&["--background", "--background"]),
            words(&["--background", "--form", "vault"]),
            words(&["--setup"]),
        ] {
            assert_eq!(ui_args(&bad), None, "{bad:?}");
        }
        assert_eq!(
            ui_args(&words(&["--background"])),
            Some((true, false, None, None))
        );
        assert_eq!(run("setup", &words(&["--form", "vault"])), 1);
    }

    #[test]
    fn help_lists_one_command_a_line_and_version_names_this_taji() {
        for ask in ["--help", "-h", "help"] {
            let said = told(ask).expect(ask);
            for command in [
                "ui",
                "quit",
                "mcp",
                "link",
                "register",
                "registry keygen",
                "registry pack",
                "plugin new",
                "plugin check",
                "plugin dev",
            ] {
                let lines = (said.lines())
                    .filter(|line| line.trim_start().starts_with(&format!("taji {command} ")));
                assert_eq!(lines.count(), 1, "taji {command}: {said}");
            }
        }
        for ask in ["--version", "-V"] {
            assert_eq!(told(ask), Some(format!("taji {}", crate::VERSION)));
        }
        assert_eq!(told("ui"), None);
    }

    /// The installer stops on the code a quit refused over held exits answers,
    /// which no other end of `taji` shares.
    #[test]
    fn held_exits_have_an_exit_code_of_their_own_and_the_installer_reads_it() {
        assert!(![0, 1, 2].contains(&HOLDS_EXITS), "{HOLDS_EXITS}");
        let installer = include_str!("../../../../window/taji.nsi");
        assert!(
            installer.contains(&format!("${{If}} $0 == {HOLDS_EXITS}\n")),
            "taji.nsi reads another code"
        );
    }

    #[test]
    fn the_window_is_three_levels_above_the_kernel_in_each_package() {
        for (exe, window, at) in [
            (
                "/Applications/Taji.app/Contents/Resources/bin/taji",
                "MacOS/Taji",
                "/Applications/Taji.app/Contents/MacOS/Taji",
            ),
            (
                r"C:\Apps\Taji\resources\bin\taji.exe",
                "Taji.exe",
                r"C:\Apps\Taji\Taji.exe",
            ),
            ("/opt/taji/resources/bin/taji", "Taji", "/opt/taji/Taji"),
        ] {
            // This host's separator, so the Windows layout runs on every OS.
            let exe = exe.replace('\\', std::path::MAIN_SEPARATOR_STR);
            let at = at.replace('\\', std::path::MAIN_SEPARATOR_STR);
            assert_eq!(
                electron::window_of(Path::new(&exe), window),
                Some(std::path::PathBuf::from(at)),
                "{exe}"
            );
        }
        assert_eq!(electron::window_of(Path::new("bin/taji"), "Taji"), None);
    }

    #[test]
    fn the_port_is_taji_wire_or_7780() {
        let state = Path::new("/nonexistent");
        assert_eq!(wire_port(None, state), Ok(7780));
        assert_eq!(wire_port(Some(""), state), Ok(7780));
        assert_eq!(wire_port(Some("7792"), state), Ok(7792));
        for bad in ["x", "70000", "-1", " 7792"] {
            assert!(wire_port(Some(bad), state).is_err(), "{bad}");
        }
    }

    #[test]
    fn an_unset_wire_is_the_port_the_state_dir_wrote_else_7780() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(wire_port(None, dir.path()), Ok(7780));
        std::fs::write(dir.path().join("wire-port"), "54321\n").unwrap();
        assert_eq!(wire_port(None, dir.path()), Ok(54321));
        assert_eq!(wire_port(Some(""), dir.path()), Ok(54321));
        assert_eq!(wire_port(Some("7792"), dir.path()), Ok(7792));
    }

    #[test]
    fn wire_zero_is_the_port_the_kernel_wrote() {
        let dir = tempfile::tempdir().unwrap();
        let refused = wire_port(Some("0"), dir.path()).unwrap_err();
        assert!(refused.contains("start the kernel first"), "{refused}");
        std::fs::write(dir.path().join("wire-port"), "54321\n").unwrap();
        assert_eq!(wire_port(Some("0"), dir.path()), Ok(54321));
        assert_eq!(wire_port(Some("7792"), dir.path()), Ok(7792));
    }

    /// `quit` takes `--yes` alone; refused before it reaches any port.
    #[test]
    fn quit_takes_nothing_after_it_but_yes() {
        assert_eq!(run("quit", &words(&["--now"])), 1);
        assert_eq!(run("quit", &words(&["7780"])), 1);
        assert_eq!(run("quit", &words(&["--yes", "--yes"])), 1);
    }

    fn token_in(dir: &Path) -> std::path::PathBuf {
        let token = dir.join("wire-token");
        std::fs::write(&token, "test-token\n").unwrap();
        token
    }

    use taji_types::testing::HANG;

    /// `f`'s answer, `None` when it had not returned in [`HANG`]: a call that waits
    /// for ever fails its test rather than hanging it.
    fn returns_soon<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> Option<T> {
        let (done, answered) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let _ = done.send(f());
        });
        answered.recv_timeout(HANG).ok()
    }

    /// A kernel that is listening and answers nothing, as one still booting
    /// or wedged: a connect lands in its backlog and a read waits.
    fn silent() -> (u16, std::net::TcpListener) {
        let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        (listener.local_addr().unwrap().port(), listener)
    }

    /// `taji quit` against a kernel that never answers fails after its wait,
    /// naming it, rather than blocking in the read.
    #[test]
    fn quit_gives_up_on_a_kernel_that_never_answers() {
        let dir = tempfile::tempdir().unwrap();
        let token = token_in(dir.path());
        let (port, _kernel) = silent();
        let said = returns_soon(move || stop(port, &token, Duration::from_millis(300), false))
            .expect("stop waited for ever");
        let refused = said.unwrap_err();
        assert!(refused.contains("no answer within"), "{refused}");
    }

    /// So does `taji ui`'s ask for a window.
    #[test]
    fn ui_gives_up_on_a_kernel_that_never_answers() {
        let dir = tempfile::tempdir().unwrap();
        token_in(dir.path());
        let state = dir.path().to_path_buf();
        let (port, _kernel) = silent();
        let said = returns_soon(move || open(port, &state, &[], Duration::from_millis(300)))
            .expect("open waited for ever");
        let refused = said.unwrap_err();
        assert!(refused.contains("no answer within"), "{refused}");
    }

    /// A kernel is asked until it answers, or until the limit as it is by then.
    #[test]
    fn a_kernel_is_waited_for_until_it_answers_or_the_limit() {
        let mut asked = 0;
        let ask = |_| {
            asked += 1;
            (asked == 3).then_some(7780)
        };
        assert_eq!(answered(|| Duration::MAX, ask), Some(7780));
        let mut limits = [Duration::MAX, Duration::ZERO].into_iter();
        let left = || limits.next().expect("the wait ended");
        assert_eq!(answered(left, |_| None), None);
    }

    /// The window said "Taji did not open" over a kernel that answered a
    /// minute later, one `taji ui` had started, or one whose state that one
    /// left to it (exit 0). One that failed, or left a state no kernel holds,
    /// is waited for no longer.
    #[test]
    fn a_kernel_still_starting_is_waited_for_past_the_wait() {
        let dir = tempfile::tempdir().unwrap();
        // This test program, which leaves with 0 on `--help` and not on an unknown flag.
        let start = |flag: &str| {
            std::process::Command::new(std::env::current_exe().unwrap())
                .arg(flag)
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .spawn()
                .unwrap()
        };
        let (mut left, mut failed) = (start("--help"), start("--no-such-flag"));
        assert!(left.wait().unwrap().success());
        assert!(!failed.wait().unwrap().success());
        let another = crate::instance::acquire(dir.path()).unwrap();
        assert!(another.is_some());
        assert_eq!(limit(Some(&mut left), dir.path()), Duration::MAX);
        assert_eq!(limit(Some(&mut failed), dir.path()), UI_WAIT);
        drop(another);
        assert_eq!(limit(Some(&mut left), dir.path()), UI_WAIT);
    }

    /// The wait's failure says why the kernel it started left, in the last
    /// line it wrote to stderr, which no one else reads.
    #[test]
    fn the_unanswered_wait_names_the_kernels_last_stderr_line() {
        let dir = tempfile::tempdir().unwrap();
        assert!(!unanswered(dir.path()).contains(": "), "nothing said yet");
        std::fs::write(
            boot_err(dir.path()),
            "taji: wire: 127.0.0.1:7780: Address already in use\n\n",
        )
        .unwrap();
        let said = unanswered(dir.path());
        assert!(
            said.ends_with(": taji: wire: 127.0.0.1:7780: Address already in use"),
            "{said}"
        );
    }

    /// A fake kernel's listener held open; dropped, it lets go, waking the
    /// fake's blocking accept with a connection of its own.
    struct Hold {
        port: u16,
        let_go: std::sync::Arc<std::sync::atomic::AtomicBool>,
    }

    impl Hold {
        fn new(port: u16) -> Self {
            Self {
                port,
                let_go: std::sync::Arc::default(),
            }
        }

        /// Whether the connection just taken is the one [`Drop`] made.
        fn gone(flag: &std::sync::atomic::AtomicBool) -> bool {
            flag.load(std::sync::atomic::Ordering::SeqCst)
        }
    }

    impl Drop for Hold {
        fn drop(&mut self) {
            self.let_go.store(true, std::sync::atomic::Ordering::SeqCst);
            // Refused when the fake already returned: nothing left to wake.
            let _ = TcpStream::connect(("127.0.0.1", self.port));
        }
    }

    /// A kernel that reads one request, answers `status` with `{"quit":true}`,
    /// and keeps listening until `hold` is dropped; the request it read, or
    /// nothing when `hold` went before a request came. `polled` hears the first
    /// connection taken once it has answered.
    fn kernel(
        status: &'static str,
    ) -> (
        u16,
        Hold,
        std::sync::mpsc::Receiver<()>,
        std::thread::JoinHandle<String>,
    ) {
        let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let hold = Hold::new(port);
        let let_go = hold.let_go.clone();
        let (poll, polled) = std::sync::mpsc::channel::<()>();
        let served = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            if Hold::gone(&let_go) {
                return String::new();
            }
            // The whole request, headers and the body Content-Length names:
            // a close with bytes still unread resets the peer instead of
            // ending its read of the answer.
            let mut head = Vec::new();
            let mut chunk = [0u8; 1024];
            loop {
                let n = stream.read(&mut chunk).unwrap();
                if n == 0 {
                    break;
                }
                head.extend_from_slice(&chunk[..n]);
                let text = String::from_utf8_lossy(&head);
                if let Some(end) = text.find("\r\n\r\n") {
                    let length = text
                        .lines()
                        .find_map(|line| line.strip_prefix("Content-Length: "))
                        .and_then(|n| n.trim().parse::<usize>().ok())
                        .unwrap_or(0);
                    if head.len() >= end + 4 + length {
                        break;
                    }
                }
            }
            let body = r#"{"quit":true}"#;
            write!(
                stream,
                "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            )
            .unwrap();
            drop(stream);
            // The listener stays open until the test lets it go.
            for taken in listener.incoming() {
                if Hold::gone(&let_go) {
                    break;
                }
                if taken.is_ok() {
                    let _ = poll.send(());
                }
            }
            String::from_utf8_lossy(&head).into_owned()
        });
        (port, hold, polled, served)
    }

    #[test]
    fn quit_with_no_token_or_no_listener_has_nothing_to_stop() {
        let tmp = tempfile::tempdir().unwrap();
        // No token: nothing of this state dir's runs, whatever listens on the
        // port, and nothing is asked of it.
        let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        listener.set_nonblocking(true).unwrap();
        let port = listener.local_addr().unwrap().port();
        let said = stop(port, &tmp.path().join("wire-token"), HANG, false);
        assert!(said.is_ok(), "{said:?}");
        assert!(
            listener
                .accept()
                .is_err_and(|e| e.kind() == std::io::ErrorKind::WouldBlock)
        );
        // A token and no listener, as on port 1: the kernel that wrote it is gone.
        let said = stop(1, &token_in(tmp.path()), HANG, false);
        assert!(said.is_ok(), "{said:?}");
    }

    #[test]
    fn quit_posts_ui_quit_under_the_token_and_waits_for_the_listener_to_close() {
        let tmp = tempfile::tempdir().unwrap();
        let (port, hold, polled, served) = kernel("200 OK");
        // The kernel's listener closes once `stop` has found it open after the
        // answer, as the quit flush runs before the process exits.
        let closer = std::thread::spawn(move || {
            polled.recv_timeout(HANG).expect("stop polled the listener");
            drop(hold);
        });
        let said = stop(port, &token_in(tmp.path()), HANG, false);
        closer.join().unwrap();
        let request = served.join().unwrap();
        assert!(said.is_ok(), "{said:?}");
        assert!(
            request.starts_with("POST /verb/ui/quit HTTP/1.1\r\n"),
            "{request}"
        );
        assert!(
            request.contains("x-taji-token: test-token\r\n"),
            "{request}"
        );
    }

    /// A kernel that answers each request by `answer(<request line>)` with a
    /// status and a body, until `hold` is dropped; the request lines it read.
    fn scripted(
        answer: impl Fn(&str) -> (&'static str, String) + Send + 'static,
    ) -> (u16, Hold, std::thread::JoinHandle<Vec<String>>) {
        let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let hold = Hold::new(port);
        let let_go = hold.let_go.clone();
        let served = std::thread::spawn(move || {
            let mut asked = Vec::new();
            for stream in listener.incoming() {
                let mut stream = stream.unwrap();
                if Hold::gone(&let_go) {
                    break;
                }
                let mut read = Vec::new();
                let mut chunk = [0u8; 1024];
                let request = loop {
                    let n = stream.read(&mut chunk).unwrap();
                    read.extend_from_slice(&chunk[..n]);
                    let text = String::from_utf8_lossy(&read).into_owned();
                    let length = text
                        .lines()
                        .find_map(|line| line.strip_prefix("Content-Length: "))
                        .and_then(|n| n.trim().parse::<usize>().ok())
                        .unwrap_or(0);
                    if n == 0
                        || text
                            .find("\r\n\r\n")
                            .is_some_and(|end| read.len() >= end + 4 + length)
                    {
                        break text;
                    }
                };
                let line = request.lines().next().unwrap_or_default().to_string();
                let (status, body) = answer(&line);
                write!(
                    stream,
                    "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                )
                .unwrap();
                asked.push(format!(
                    "{line} {}",
                    request.rsplit("\r\n\r\n").next().unwrap_or_default()
                ));
            }
            asked
        });
        (port, hold, served)
    }

    #[test]
    fn ui_asks_the_kernel_for_its_window_and_waits_for_its_page() {
        let tmp = tempfile::tempdir().unwrap();
        token_in(tmp.path());
        let args = words(&["--form", "vault"]);
        // A first window: done once `ui/clients` rises past its count before.
        let loaded = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let page = loaded.clone();
        let (port, hold, served) = scripted(move |line| match line {
            "GET /read/ui/clients HTTP/1.1" => {
                let n = u8::from(page.load(std::sync::atomic::Ordering::SeqCst));
                ("200 OK", format!(r#"{{"clients":{n}}}"#))
            }
            _ => {
                page.store(true, std::sync::atomic::Ordering::SeqCst);
                ("200 OK", r#"{"keyed":true,"open":false}"#.into())
            }
        });
        assert_eq!(open(port, tmp.path(), &args, HANG), Ok(()));
        drop(hold);
        let asked = served.join().unwrap();
        assert!(loaded.load(std::sync::atomic::Ordering::SeqCst));
        assert!(
            asked.contains(
                &r#"POST /verb/ui/window HTTP/1.1 {"args":["--form","vault"]}"#.to_string()
            ),
            "{asked:?}"
        );

        // A window already open took the flags: done at once.
        let (port, hold, served) = scripted(|line| match line {
            "GET /read/ui/clients HTTP/1.1" => ("200 OK", r#"{"clients":1}"#.into()),
            _ => ("200 OK", r#"{"keyed":true,"open":true}"#.into()),
        });
        assert_eq!(open(port, tmp.path(), &args, HANG), Ok(()));
        drop(hold);
        assert_eq!(served.join().unwrap().len(), 2);

        // A login's start asks for no window, so no page is waited for.
        let (port, hold, served) = scripted(|line| match line {
            "GET /read/ui/clients HTTP/1.1" => ("200 OK", r#"{"clients":0}"#.into()),
            _ => ("200 OK", r#"{"keyed":true,"open":false}"#.into()),
        });
        let login = words(&["--background"]);
        let said = open(port, tmp.path(), &login, Duration::from_millis(600));
        drop(hold);
        assert_eq!(said, Ok(()));
        assert_eq!(served.join().unwrap().len(), 2);

        // No page loads: the failure names the window's log.
        let (port, hold, served) = scripted(|line| match line {
            "GET /read/ui/clients HTTP/1.1" => ("200 OK", r#"{"clients":0}"#.into()),
            _ => ("200 OK", r#"{"keyed":true,"open":false}"#.into()),
        });
        let said = open(port, tmp.path(), &args, Duration::from_millis(600));
        drop(hold);
        served.join().unwrap();
        assert!(
            said.as_ref().is_err_and(|e| e.contains("window.log")),
            "{said:?}"
        );

        // A refusal is its reason.
        let (port, hold, served) = scripted(|line| match line {
            "GET /read/ui/clients HTTP/1.1" => ("200 OK", r#"{"clients":0}"#.into()),
            _ => (
                "500 Internal Server Error",
                r#"{"error":"no_window","reason":"no Electron under w: run make setup"}"#.into(),
            ),
        });
        let said = open(port, tmp.path(), &args, HANG);
        drop(hold);
        served.join().unwrap();
        assert_eq!(said, Err("no Electron under w: run make setup".into()));
    }

    /// A kernel holding exits refuses a quit that does not stop them: `taji
    /// quit` says what it holds and how to stop them anyway; `--yes` asks it to.
    #[test]
    fn quit_refuses_held_exits_unless_yes() {
        let tmp = tempfile::tempdir().unwrap();
        let reason = "Taji holds 1 exit: AMD stop 95 on taji_sim. It is not sent while Taji is closed; positions stay open";
        let (port, hold, served) = scripted(move |_| {
            let body = serde_json::json!({"error": "holds_exits", "reason": reason, "held": ["AMD stop 95 on taji_sim"]});
            ("409 Conflict", body.to_string())
        });
        let said = stop(port, &token_in(tmp.path()), HANG, false);
        drop(hold);
        assert_eq!(served.join().unwrap(), ["POST /verb/ui/quit HTTP/1.1 {}"]);
        assert_eq!(
            said,
            Err(format!(
                "{reason}. Run `taji quit --yes` to stop them and quit"
            ))
        );

        let (port, hold, polled, served) = kernel("200 OK");
        let closer = std::thread::spawn(move || {
            polled.recv_timeout(HANG).expect("stop polled the listener");
            drop(hold);
        });
        let said = stop(port, &token_in(tmp.path()), HANG, true);
        closer.join().unwrap();
        assert!(said.is_ok(), "{said:?}");
        assert!(
            served.join().unwrap().ends_with(r#"{"stop_exits":true}"#),
            "the quit stops the exits"
        );
    }

    #[test]
    fn quit_fails_on_a_refusal_or_a_listener_that_stays() {
        let tmp = tempfile::tempdir().unwrap();
        let (port, hold, _, served) = kernel("401 Unauthorized");
        let said = stop(port, &token_in(tmp.path()), HANG, false);
        drop(hold);
        served.join().unwrap();
        assert!(said.as_ref().is_err_and(|e| e.contains("401")), "{said:?}");

        let (port, hold, _, served) = kernel("200 OK");
        let said = stop(
            port,
            &token_in(tmp.path()),
            Duration::from_millis(600),
            false,
        );
        drop(hold);
        served.join().unwrap();
        assert!(
            said.as_ref().is_err_and(|e| e.contains("still listens")),
            "{said:?}"
        );
    }

    #[cfg(unix)]
    #[test]
    fn spawn_window_rotates_oversized_window_log() {
        let tmp = tempfile::tempdir().unwrap();
        let log_path = tmp.path().join("window.log");
        let existing = std::fs::File::create(&log_path).unwrap();
        existing.set_len(10 * 1024 * 1024).unwrap();
        drop(existing);

        let stub = tmp.path().join("stub.sh");
        taji_plugin::script::write_script(
            &stub,
            "#!/bin/sh\n[ -f /dev/stderr ] && echo 'window stderr line' >&2\n",
        );

        set_test_window(Some(&stub));
        let res = spawn_window(&[], None, 12345, tmp.path());
        set_test_window(None);
        assert!(res.is_ok(), "{res:?}");

        let rotated = tmp.path().join("window.log.1");
        taji_types::testing::until("the log rotated with the line", || {
            rotated.is_file()
                && std::fs::read_to_string(&log_path)
                    .is_ok_and(|s| s.contains("window stderr line"))
        });
        assert!(
            rotated.is_file(),
            "oversized window.log should have rotated to window.log.1"
        );
        let current = std::fs::read_to_string(&log_path).unwrap();
        assert!(
            current.contains("window stderr line"),
            "new stderr should land in fresh window.log: {current:?}"
        );
    }

    #[test]
    fn heavy_plugin_new_feature_writes_whole_feature_and_refuses_bad_id_or_existing_dir() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().to_str().unwrap();

        assert_eq!(
            plugin(&words(&["new", "toy-one", "--feature", "--dir", dir])),
            Ok(())
        );
        let root = tmp.path().join("toy-one");
        let expected = [
            "taji-plugin.toml",
            "Cargo.toml",
            "rust-toolchain.toml",
            "build.rs",
            "src/main.rs",
            "indicators/toy_one_ratio.rs",
            "fixtures/chains.jsonl",
            "SKILL.md",
            "AGENTS.md",
            "README.md",
            ".gitignore",
        ];
        for rel in expected {
            let text = std::fs::read_to_string(root.join(rel)).expect(rel);
            assert!(!text.contains("{{"), "{rel} still holds a placeholder");
        }
        let manifest_text = std::fs::read_to_string(root.join("taji-plugin.toml")).unwrap();
        let manifest = taji_plugin::Manifest::try_parse(&manifest_text)
            .unwrap_or_else(|e| panic!("generated manifest failed to parse: {e}\n{manifest_text}"));
        assert_eq!(manifest.id, "toy-one");
        assert_eq!(manifest.skill, vec!["SKILL.md"]);
        assert!(manifest.reads("chains"));
        let reads: Vec<(&str, &str, &str)> = manifest
            .sources
            .iter()
            .flat_map(|s| s.reads.iter().flatten())
            .map(|r| (r.class.as_str(), r.product.as_str(), r.span.as_str()))
            .collect();
        assert_eq!(
            reads,
            vec![
                ("index", "toy-one.levels", "live"),
                ("equity", "toy-one.levels", "live"),
            ]
        );
        let prod = &manifest.products[0];
        assert_eq!(prod.name, "levels");
        assert!(prod.store);
        assert!(prod.model.is_some());
        assert_eq!(
            prod.words
                .iter()
                .map(|w| w.name.as_str())
                .collect::<Vec<_>>(),
            vec!["min_oi"]
        );
        assert_eq!(
            prod.columns
                .iter()
                .map(|c| c.name.as_str())
                .collect::<Vec<_>>(),
            vec!["ts_utc", "spot", "call_peak", "put_peak", "put_call"]
        );
        let layers = &manifest.ui.as_ref().unwrap().layers;
        assert_eq!(layers.len(), 1);
        assert_eq!(layers[0].id, "toy-one.peaks");
        assert_eq!(layers[0].renderer, "taji.levels");
        assert_eq!(layers[0].slot, taji_plugin::LayerSlot::Above);
        assert_eq!(manifest.indicators.len(), 1);
        assert_eq!(manifest.indicators[0].name, "toy_one_ratio");
        assert_eq!(
            manifest.indicators[0].source.as_deref(),
            Some("indicators/toy_one_ratio.rs")
        );
        taji_host::register_products(&manifest).expect("registers");
        crate::plugin::set_product_words(&manifest.id, Some(&manifest));
        let script = std::fs::read_to_string(root.join("indicators/toy_one_ratio.rs")).unwrap();
        let checked = crate::customs::check(&script);
        assert!(checked.errors.is_empty(), "{:?}", checked.errors);
        assert_eq!(
            checked.report.as_ref().and_then(crate::customs::failed),
            None
        );
        let main_rs = std::fs::read_to_string(root.join("src/main.rs")).unwrap();
        assert!(main_rs.contains("Chains::of(sub.item()).every(Duration::from_secs(60))"));
        assert!(!main_rs.contains(".history("));
        let cargo = std::fs::read_to_string(root.join("Cargo.toml")).unwrap();
        assert!(cargo.contains("name = \"toy-one\""));
        assert!(!cargo.contains("path ="));
        let repo: toml::Table = include_str!("../../../../rust-toolchain.toml")
            .parse()
            .unwrap();
        let toolchain: toml::Table = std::fs::read_to_string(root.join("rust-toolchain.toml"))
            .unwrap()
            .parse()
            .unwrap();
        assert_eq!(
            toolchain["toolchain"]["channel"], repo["toolchain"]["channel"],
            "the scaffold pins the repo's channel"
        );
        assert_eq!(toolchain["toolchain"].as_table().unwrap().len(), 1);
        let skill = std::fs::read_to_string(root.join("SKILL.md")).unwrap();
        assert_eq!(crate::install::skilled("toy-one", &skill), Ok(()));
        assert!(skill.contains("toy-one.levels"));
        assert!(skill.contains("name: \"toy_one_ratio\""));
        let readme = std::fs::read_to_string(root.join("README.md")).unwrap();
        assert_eq!(
            readme.lines().next(),
            Some(format!("# {}", manifest.name).as_str())
        );
        assert!(readme.contains("\n## Use\n") && readme.contains("toy-one.levels"));
        let agents = std::fs::read_to_string(root.join("AGENTS.md")).unwrap();
        assert!(agents.contains("toy-one.levels"));
        assert!(agents.contains("taji plugin check ."));
        assert!(
            agents.split_whitespace().count() <= 250,
            "AGENTS.md exceeds 250 words: {}",
            agents.split_whitespace().count()
        );

        let existing = plugin(&words(&["new", "toy-one", "--feature", "--dir", dir])).unwrap_err();
        assert!(existing.contains("already exists"), "{existing}");

        for bad in ["", "Toy", "1toy", "-toy", "toy_one", &"a".repeat(65)] {
            let err = plugin(&words(&["new", bad, "--feature", "--dir", dir])).unwrap_err();
            assert!(
                err.contains("lowercase letter") && !err.starts_with("usage:"),
                "{bad}: {err}"
            );
        }

        let no_flag = plugin(&words(&["new", "other", "--dir", dir])).unwrap_err();
        assert_eq!(no_flag, USAGE);
    }

    /// The kernel holds a chain read at now only where a row quotes a bid or
    /// an ask, so every row of the scaffold's fixture quotes both: else no
    /// chain it replays under `plugin dev` is held, and a history read finds none.
    #[test]
    fn plugin_new_feature_fixture_quotes_every_chain_it_replays() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().to_str().unwrap();
        plugin(&words(&["new", "toy-one", "--feature", "--dir", dir])).unwrap();
        let root = tmp.path().join("toy-one");
        let manifest = crate::plugin_check::manifest(&root).unwrap();
        let fixtures = crate::plugin_check::fixtures(&root, &manifest).unwrap();
        let batches = &fixtures.0["chains"].batches;
        assert!(!batches.is_empty());
        for batch in batches {
            let quoted = (batch.rows.iter())
                .filter(|row| row["bid"].is_string() && row["ask"].is_string())
                .count();
            assert_eq!(quoted, batch.rows.len(), "{}", batch.knowable_utc);
        }
    }

    #[test]
    fn plugin_new_pane_writes_a_window_only_plugin_and_refuses_feature_beside_it() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().to_str().unwrap();

        assert_eq!(
            plugin(&words(&["new", "toy-pane", "--pane", "--dir", dir])),
            Ok(())
        );
        let root = tmp.path().join("toy-pane");
        let expected = [
            "taji-plugin.toml",
            "ui/plugin.tsx",
            "fixtures/screener.jsonl",
            "AGENTS.md",
            "README.md",
            ".gitignore",
        ];
        for rel in expected {
            let text = std::fs::read_to_string(root.join(rel)).expect(rel);
            assert!(!text.contains("{{"), "{rel} still holds a placeholder");
        }
        for absent in [
            "Cargo.toml",
            "build.rs",
            "src",
            "indicators",
            "rust-toolchain.toml",
        ] {
            assert!(!root.join(absent).exists(), "{absent} is a feature file");
        }

        let manifest_text = std::fs::read_to_string(root.join("taji-plugin.toml")).unwrap();
        let manifest = taji_plugin::Manifest::try_parse(&manifest_text)
            .unwrap_or_else(|e| panic!("generated manifest failed to parse: {e}\n{manifest_text}"));
        assert_eq!(manifest.id, "toy-pane");
        assert!(manifest.process.is_none());
        assert_eq!(manifest.grants.reads, vec!["screener"]);
        let panes = &manifest.ui.as_ref().unwrap().panes;
        assert_eq!(panes.len(), 1);
        assert_eq!(panes[0].kind, "toy-pane.map");
        assert_eq!(panes[0].reads, vec!["/get/screener"]);

        let tsx = std::fs::read_to_string(root.join("ui/plugin.tsx")).unwrap();
        for want in [
            "@taji/plugin/chart",
            "treemap(",
            "size: \"volume\"",
            "colour: \"change_pct\"",
            "labels: [\"symbol\", \"change_pct\"]",
            "change_pct: { unit: \"percent\", signed: true }",
            "id: \"toy-pane\"",
            "kind: \"toy-pane.map\"",
        ] {
            assert!(tsx.contains(want), "plugin.tsx lacks {want}");
        }

        let fixture = std::fs::read_to_string(root.join("fixtures/screener.jsonl")).unwrap();
        let parsed = crate::plugin_check::parse("screener", &fixture).unwrap();
        let rows = &parsed.batches.last().unwrap().rows;
        assert!(rows.len() >= 10, "{} rows", rows.len());
        let pct = |row: &serde_json::Value| -> f64 {
            row["change_pct"].as_str().unwrap().parse().unwrap()
        };
        assert!(rows.iter().any(|r| pct(r) > 0.0) && rows.iter().any(|r| pct(r) < 0.0));
        assert!(
            rows.iter()
                .all(|r| r["volume"].as_str().unwrap().parse::<f64>().unwrap() > 0.0)
        );

        let readme = std::fs::read_to_string(root.join("README.md")).unwrap();
        assert_eq!(
            readme.lines().next(),
            Some(format!("# {}", manifest.name).as_str())
        );
        assert!(readme.contains("toy-pane.map") && readme.contains("@taji/plugin/chart"));
        let agents = std::fs::read_to_string(root.join("AGENTS.md")).unwrap();
        assert!(agents.contains("taji plugin check ."));
        assert!(agents.contains("@taji/plugin/chart") && agents.contains("docs/plugins/pane.md"));
        assert!(agents.contains("No backend"));
        assert!(
            agents.split_whitespace().count() <= 250,
            "AGENTS.md exceeds 250 words: {}",
            agents.split_whitespace().count()
        );

        let existing = plugin(&words(&["new", "toy-pane", "--pane", "--dir", dir])).unwrap_err();
        assert!(existing.contains("already exists"), "{existing}");
        let bad = plugin(&words(&["new", "Toy", "--pane", "--dir", dir])).unwrap_err();
        assert!(bad.contains("lowercase letter"), "{bad}");
        for flags in [&["--pane", "--feature"][..], &["--feature", "--pane"][..]] {
            let mut args = vec!["new", "both"];
            args.extend_from_slice(flags);
            args.extend(["--dir", dir]);
            assert_eq!(plugin(&words(&args)), Err(USAGE.to_string()));
        }
        assert!(!tmp.path().join("both").exists());
    }
}
