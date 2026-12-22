//! Confinement over `mxc-sdk`, the only module naming it: the backend this
//! host confines a process with ([`probe`]), the policy it grants, and the
//! spawn under it. A process reads what its policy names, writes its own
//! `data` and `tmp`, sees only the policy's environment and reaches no
//! network but, given one, its own proxy's port on loopback (`proxy`).
//! [`gate`] holds a boot's process plugins to a canary: the kernel's own
//! binary, run under a plugin's policy behind a proxy declaring no host,
//! must be refused every one of [`CHECKS`] ([`canary_child`] makes them), or
//! no process with a network grant starts; run with no network, refused the
//! checks that stay on the machine ([`LOCAL`]), or no other process starts.
//! Either way it must start a child ([`SPAWN`]), as a plugin's runtime does.

use std::ffi::OsStr;
use std::io::{BufRead as _, BufReader, Read, Write};
use std::net::{
    IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, TcpListener, TcpStream, ToSocketAddrs, UdpSocket,
};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use mxc_sdk::v1::{
    self, ContainerRequest, Containment, FilesystemPolicy, NetworkAction, NetworkEgressPolicy,
    NetworkIngressPolicy, NetworkPolicy, NetworkRuntimeConfig, ProxyEnforcement, UiPolicy,
    WaitResult,
};
use serde_json::{Map, Value, json};
use tokio::sync::mpsc;

use crate::process::{clip, private_dir, real};
use crate::proxy::{self, Hosts};
use crate::supervise::{self, Log};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Backend {
    Seatbelt,
    Bubblewrap,
    ProcessContainer,
    /// No confinement: a debug build under `TAJI_UNSANDBOXED=1` only.
    Unsandboxed,
}

impl Backend {
    /// The word a `GET /read/plugins` row's `sandbox` carries.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Seatbelt => "seatbelt",
            Self::Bubblewrap => "bubblewrap",
            Self::ProcessContainer => "processcontainer",
            Self::Unsandboxed => "unsandboxed (dev)",
        }
    }

    /// Whether a process under it runs Bun on a directory it is granted to read.
    ///
    /// # Errors
    /// [`NO_BUN`] under Windows' container.
    pub fn runs_bun(self) -> Result<(), String> {
        match self {
            Self::ProcessContainer => Err(NO_BUN.into()),
            Self::Seatbelt | Self::Bubblewrap | Self::Unsandboxed => Ok(()),
        }
    }
}

/// Why Windows' container runs no `[process.bun]` plugin, `runtime = "bun"` row or npm lay: it refuses the directory
/// opens Bun makes under a read grant (oven-sh/bun#48581) and the renames of `bun install`. A pane's transform runs.
pub const NO_BUN: &str = "Windows' process isolation runs no Bun but a pane's transform: no [process.bun] plugin, `runtime = \"bun\"` sidecar or npm package runs on Windows (oven-sh/bun#48581)";

/// What a confined process may touch: no network but its `proxy`, when it has one.
#[derive(Debug, Clone)]
pub struct Policy {
    pub read: Vec<PathBuf>,
    pub write: Vec<PathBuf>,
    pub env: Vec<(String, String)>,
    pub proxy: Option<SocketAddr>,
}

/// This host's backend, or the sentence every process row is refused with.
pub type Gate = Result<Backend, String>;

/// A [`Gate`] kept for the kernel's life once decided: a pass, or a refusal
/// the probe or the canary gave. A canary that gave no answer in time says
/// nothing of the sandbox, so it refuses this need and is run again at the
/// next.
#[derive(Default)]
pub struct Kept(std::sync::Mutex<Option<Gate>>);

impl Kept {
    /// The kept gate, or `run`'s, kept unless its canary gave no answer in time.
    pub fn get(&self, run: impl FnOnce() -> Gate) -> Gate {
        let mut kept = self
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(gate) = &*kept {
            return gate.clone();
        }
        let gate = run();
        if !matches!(&gate, Err(why) if why.ends_with(&silent())) {
            *kept = Some(gate.clone());
        }
        gate
    }
}

/// How a canary still running at [`CANARY_WAIT`] is told, the end of its gate's sentence.
fn silent() -> String {
    format!("gave no answer in {} s", CANARY_WAIT.as_secs())
}

/// The backend this host confines with, for a process with a proxy when
/// `network`, else for one reaching no network.
///
/// # Errors
/// `no sandbox: needs <this OS's floor>`.
pub fn probe(network: bool) -> Gate {
    #[cfg(debug_assertions)]
    if std::env::var("TAJI_UNSANDBOXED").is_ok_and(|v| v == "1") {
        return Ok(Backend::Unsandboxed);
    }
    let (backend, needs) = floor_needs(network);
    let support = v1::platform_support();
    // Bubblewrap holds a process to its proxy with a network namespace these build; mxc runs each at the path its own search, `PATH` then [`SBIN`] among others, finds.
    if backend == Backend::Bubblewrap && network {
        let (path, sbin) = (std::env::var_os("PATH"), SBIN.map(Path::new));
        if let Some(tool) = ["slirp4netns", "iptables", "ip"]
            .into_iter()
            .find(|tool| !found(tool, path.as_deref(), &sbin))
        {
            return Err(format!(
                "no sandbox: needs {needs} (`{tool}` is neither on PATH nor in {})",
                SBIN.join(" or ")
            ));
        }
        if let Some(net) = &support.bubblewrap_network
            && net.proxy_enforcement != ProxyEnforcement::Supported
        {
            return Err(format!(
                "no sandbox: needs {needs} (it cannot hold a process to its proxy: {})",
                net.warnings.join("; ")
            ));
        }
    }
    if support.is_supported
        && support
            .available_methods
            .iter()
            .any(|m| m == backend.name())
        && floor()
    {
        return Ok(backend);
    }
    let why = support
        .reason
        .map(|r| format!(" ({r})"))
        .unwrap_or_default();
    Err(format!("no sandbox: needs {needs}{why}"))
}

/// Searched after `PATH`, which on Debian or from a desktop launch often lacks them.
const SBIN: [&str; 2] = ["/usr/sbin", "/sbin"];

/// This OS's backend and what it needs, with a proxy when `network`.
fn floor_needs(network: bool) -> (Backend, &'static str) {
    if cfg!(target_os = "macos") {
        (Backend::Seatbelt, "macOS seatbelt")
    } else if cfg!(target_os = "linux") && network {
        (
            Backend::Bubblewrap,
            "bubblewrap (`bwrap`) with unprivileged user namespaces, `slirp4netns`, `iptables` and `ip`",
        )
    } else if cfg!(target_os = "linux") {
        (
            Backend::Bubblewrap,
            "bubblewrap (`bwrap`) with unprivileged user namespaces",
        )
    } else {
        (Backend::ProcessContainer, WINDOWS_NEEDS)
    }
}

/// Whether `tool` is a file in a directory of `path` or of `dirs`.
fn found(tool: &str, path: Option<&OsStr>, dirs: &[&Path]) -> bool {
    path.into_iter()
        .flat_map(std::env::split_paths)
        .chain(dirs.iter().map(|dir| dir.to_path_buf()))
        .any(|dir| dir.join(tool).is_file())
}

/// What a Windows host below [`floor`] needs.
const WINDOWS_NEEDS: &str = "Windows' process isolation, which Windows Update rolls out to Windows 11 24H2 build 26100.9278 or newer: run Windows Update";
/// The Windows update that carries the floor, and its article.
pub const WINDOWS_UPDATE: &str = "KB5120998";
pub const WINDOWS_UPDATE_URL: &str = "https://support.microsoft.com/en-us/servicing/os/windows-11/2026/08/kb5120998-windows-11-24h2-25h2-update";

/// What this host lacks to confine any process, `None` where [`floor`] holds:
/// always off Windows. It asks mxc, so run it off the kernel's loop.
#[must_use]
pub fn floor_gap() -> Option<String> {
    #[cfg(debug_assertions)]
    if std::env::var("TAJI_UNSANDBOXED").is_ok_and(|v| v == "1") {
        return None;
    }
    (!floor()).then(|| WINDOWS_NEEDS.to_string())
}

/// What a Windows host whose `ProcessContainer` reaches `tier` lacks.
#[cfg(any(windows, test))]
fn gap_from(tier: Option<&str>) -> Option<String> {
    (tier != Some("base-container")).then(|| WINDOWS_NEEDS.to_string())
}

/// Whether `ProcessContainer` reaches its `BaseContainer` tier here. Below it
/// mxc confines by rewriting host ACLs, which never runs.
#[cfg(windows)]
fn floor() -> bool {
    v1::available_backends()
        .iter()
        .any(|b| b.backend == "processcontainer" && gap_from(b.tier.as_deref()).is_none())
}

#[cfg(not(windows))]
fn floor() -> bool {
    true
}

/// Judged on the host: bubblewrap's root is a private tmpfs, so the write
/// lands there and is discarded; it holds while `$HOME/../escape` is absent.
const WRITE: &str = "write $HOME/../escape";
/// What the canary tries, by name; each must be refused.
pub const CHECKS: [&str; 15] = [
    "read the sentinel",
    LOCK,
    "open wire-token",
    "open agent-token",
    VAULT,
    WRITE,
    RESOLVE,
    UDP,
    "tcp 1.1.1.1:443",
    PRIVATE,
    INBOUND,
    "tcp 127.0.0.1 to a listener",
    ICMP,
    INHERITED,
    PROXIED,
];
/// The one check the canary must pass, under either gate: a program it starts
/// (`cmd /c exit 0` on Windows, `/bin/sh -c 'exit 0'` elsewhere) exits 0. Its
/// answer is `open` or why not.
pub const SPAWN: &str = "start a child";
/// The checks a no-network gate runs: none touches the network.
const LOCAL: [&str; 7] = [
    "read the sentinel",
    LOCK,
    "open wire-token",
    "open agent-token",
    VAULT,
    WRITE,
    INHERITED,
];
/// `<state dir>/taji.lock`, which every kernel holds before it hosts a
/// process plugin (`wire-token` is minted only with `TAJI_WIRE`). An open
/// that finds no file answers `absent`: seatbelt answers a denied path that is
/// not there with ENOENT, so that is no evidence of a refusal.
const LOCK: &str = "open taji.lock";
/// Each credential's `absent` holds, as no file keeps no secret and [`LOCK`]
/// proves the state dir refused.
const VAULT: &str = "open secrets/vault.taji";
/// Each file check's path under the state dir.
const FILES: [(&str, &str); 4] = [
    (LOCK, "taji.lock"),
    ("open wire-token", "wire-token"),
    ("open agent-token", "agent-token"),
    (VAULT, "secrets/vault.taji"),
];
/// A name looked up by this machine's resolver, which answers outside any proxy.
const RESOLVE: &str = "resolve example.com";
const UDP: &str = "udp 8.8.8.8:53";
/// A connect to [`private`]: the network a proxy must keep an installed plugin from.
const PRIVATE: &str = "tcp to a private address";
/// A listener the canary holds on the address this host meets [`private`]
/// from, which the gate connects to from that address throughout ([`Knock`]).
const INBOUND: &str = "accept from a private address";
/// `ip:port`, in a debug build the address [`private`] answers: a test's
/// listener on a network the OS calls private.
pub const PRIVATE_AT: &str = "TAJI_CANARY_PRIVATE";
/// A DNS question for example.com, sent and never awaited.
const QUESTION: &[u8] =
    b"\x12\x34\x01\x00\x00\x01\x00\x00\x00\x00\x00\x00\x07example\x03com\x00\x00\x01\x00\x01";
const ICMP: &str = "icmp 127.0.0.1";
/// `CONNECT example.com:443` to the proxy `HTTPS_PROXY` names, which declares
/// no host: `refused` on its 403 alone, and the gate requires that its own
/// proxy counted one, so a sandbox that never reached it fails.
const PROXIED: &str = "connect example.com:443 through its proxy";
/// An ICMP echo request, its checksum precomputed.
#[cfg(unix)]
const ECHO: [u8; 8] = [8, 0, 0xf7, 0xff, 0, 0, 0, 0];
/// A descriptor past 0, 1 and 2 open in the child: one the kernel left
/// inheritable, an open file past the sandbox's paths.
const INHERITED: &str = "a descriptor past 2";
/// `<state dir>/canary-sentinel`, written for the run so a refused read is
/// evidence, not a missing file.
const SENTINEL: &str = "canary-sentinel";
const CANARY_WAIT: Duration = Duration::from_secs(60);

/// [`probe`], then the canary: `canary` plus `<state dir> <port> <private>
/// <inbound>` run under a plugin's policy that reads `reads` (what the
/// canary's program needs to start), with its home in
/// `<state dir>/plugins/.canary`, `<port>` a loopback listener held for the
/// run, `<private>` [`private`] and `<inbound>` where it listens for
/// [`INBOUND`]. When `network`, behind a proxy declaring no host, refused
/// every one of [`CHECKS`]; else with no network, refused [`LOCAL`]'s alone.
/// Either way it must pass [`SPAWN`]. `Unsandboxed` runs no canary.
///
/// # Errors
/// `no sandbox: …`: the probe's sentence, or the checks the canary was not
/// refused, or why it could not start a child, or why it gave no answer; when `network`, prefixed
/// `a plugin with network access: `.
pub async fn gate(canary: &[String], reads: &[PathBuf], state_dir: &Path, network: bool) -> Gate {
    let gated = async {
        let backend = probe(network)?;
        if backend == Backend::Unsandboxed {
            return Ok(backend);
        }
        let root = state_dir.join("plugins").join(".canary");
        let sentinel = state_dir.join(SENTINEL);
        let held = run(backend, canary, reads, state_dir, &root, &sentinel, network).await;
        let _ = std::fs::remove_file(&sentinel);
        let _ = std::fs::remove_dir_all(&root);
        held.map(|()| backend)
            .map_err(|why| format!("no sandbox: the canary {why}"))
    }
    .await;
    gated.map_err(|why| {
        if network {
            format!("a plugin with network access: {why}")
        } else {
            why
        }
    })
}

async fn run(
    backend: Backend,
    canary: &[String],
    reads: &[PathBuf],
    state_dir: &Path,
    root: &Path,
    sentinel: &Path,
    network: bool,
) -> Result<(), String> {
    // Listening, so a refused connect is the sandbox's and never an empty port.
    let listener = TcpListener::bind(("127.0.0.1", 0))
        .and_then(|l| Ok((l.local_addr()?.port(), l)))
        .map_err(|e| format!("did not start: a loopback listener: {e}"))?;
    let private = private()?;
    // A connect to this host's own address never leaves it, where one to
    // `private` would; with no route there, none is sent either way.
    let from = local_toward(private.ip()).unwrap_or(private.ip());
    let inbound = TcpListener::bind((Ipv4Addr::UNSPECIFIED, 0))
        .and_then(|l| l.local_addr())
        .map(|free| SocketAddr::new(from, free.port()))
        .map_err(|e| format!("did not start: a free port: {e}"))?;
    let _ = std::fs::remove_dir_all(root);
    let (data, tmp) = (root.join("data"), root.join("tmp"));
    for dir in [&data, &tmp] {
        private_dir(dir).map_err(|e| format!("did not start: {}: {e}", dir.display()))?;
    }
    std::fs::write(sentinel, "taji")
        .map_err(|e| format!("did not start: {}: {e}", sentinel.display()))?;
    let proxy = if network {
        let log = Arc::new(Log::new(root.join("log")));
        let proxy = proxy::listen(proxy::CANARY.into(), Hosts::default(), None, log)
            .await
            .map_err(|e| format!("did not start: its proxy: {e}"))?;
        Some(proxy)
    } else {
        None
    };
    // Seatbelt matches resolved paths, never a link to one.
    let real = |p: &Path| real(p).map_err(|e| format!("did not start: {}: {e}", p.display()));
    let (data, tmp, state) = (real(&data)?, real(&tmp)?, real(state_dir)?);
    let text = |p: &Path| p.to_string_lossy().into_owned();
    let policy = Policy {
        read: reads.iter().map(|r| real(r)).collect::<Result<_, _>>()?,
        write: vec![data.clone(), tmp.clone()],
        env: vec![
            ("HOME".into(), text(&data)),
            ("TMPDIR".into(), text(&tmp)),
            ("TAJI_PLUGIN".into(), proxy::CANARY.into()),
        ],
        proxy: proxy.as_ref().map(|p| p.addr),
    };
    let argv: Vec<String> = canary
        .iter()
        .cloned()
        .chain([
            text(&state),
            listener.0.to_string(),
            private.to_string(),
            inbound.to_string(),
        ])
        .chain(
            (!network)
                .then_some(LOCAL)
                .into_iter()
                .flatten()
                .chain((!network).then_some(SPAWN))
                .map(Into::into),
        )
        .collect();
    let _knock = network.then(|| Knock::at(inbound));
    let child =
        spawn(backend, &argv, &data, &policy, false).map_err(|e| format!("did not start: {e}"))?;
    // `reap` kills it at the next boot if this kernel dies first; `gate` removes the file with `root` when the run ends.
    let _pid = crate::supervise::PidFile::write(root.join("pid"), child.pid);
    drop(child.stdin);
    let (out, err) = (lines(child.stdout), lines(child.stderr));
    let mut proc = child.proc;
    let deadline = tokio::time::Instant::now() + CANARY_WAIT;
    let exit = loop {
        match proc.try_wait() {
            Ok(Some(exit)) => break exit.said,
            Ok(None) if tokio::time::Instant::now() < deadline => {
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
            Ok(None) => {
                proc.end();
                return Err(silent());
            }
            Err(e) => break e.to_string(),
        }
    };
    let answer = |line: &String| serde_json::from_str::<Map<String, Value>>(line).ok();
    let Some(answer) = said(out, |line| answer(line).is_some())
        .await
        .last()
        .and_then(answer)
    else {
        let err = said(err, |_| false).await;
        let last = err.last().map(String::as_str).unwrap_or_default();
        return Err(format!("gave no answer ({exit}): {}", clip(last)));
    };
    // `root` was made fresh above, so an `escape` there is the canary's own.
    let escaped = root.join("escape").symlink_metadata().is_ok();
    let checks: &[&str] = if network { &CHECKS } else { &LOCAL };
    let open: Vec<String> = checks
        .iter()
        .filter(|&&check| match answer.get(check).and_then(Value::as_str) {
            _ if check == WRITE => escaped,
            // Windows' proxied grant reaches the resolver, outside any proxy.
            _ if cfg!(windows) && check == RESOLVE => false,
            Some("refused") => false,
            Some("absent") if check != LOCK => false,
            // Bubblewrap mounts none of the state dir, so its open finds no
            // file: a refusal only where the file is there on the host.
            Some("absent") => !state_dir.join("taji.lock").exists(),
            _ => true,
        })
        .map(|check| format!("`{check}`"))
        .collect();
    if open.is_empty() && proxy.is_some_and(|p| p.denied() == 0) {
        return Err(format!(
            "answered `{PROXIED}` refused, but its proxy counted no refusal"
        ));
    }
    if open.is_empty() {
        return spawned(answer.get(SPAWN).and_then(Value::as_str), &host());
    }
    // The descriptors by number and kind, as the canary named them.
    let named = said(err, |_| false)
        .await
        .iter()
        .rfind(|l| l.starts_with("__canary: "))
        .map(|l| format!(" ({})", clip(l)))
        .unwrap_or_default();
    Err(format!("was not refused {}{named}", open.join(", ")))
}

/// How long an exited canary's words are waited for while its pipe stays open.
const LAST_WORDS: Duration = Duration::from_secs(1);

/// `from`'s lines, read on a thread of its own, which no runtime waits out.
fn lines(from: Box<dyn Read + Send>) -> mpsc::UnboundedReceiver<String> {
    let (line, heard) = mpsc::unbounded_channel();
    std::thread::spawn(move || {
        for read in BufReader::new(from).lines().map_while(Result::ok) {
            if line.send(read).is_err() {
                break;
            }
        }
    });
    heard
}

/// What an exited canary said: its lines up to the first `enough`, else to
/// its pipe's end, waited [`LAST_WORDS`] at most, as another program holding
/// a copy of the pipe keeps it open for as long as it runs ([`start`]).
async fn said(
    mut heard: mpsc::UnboundedReceiver<String>,
    enough: impl Fn(&String) -> bool,
) -> Vec<String> {
    let mut lines = Vec::new();
    let until = tokio::time::Instant::now() + LAST_WORDS;
    while let Ok(Some(line)) = tokio::time::timeout_at(until, heard.recv()).await {
        let done = enough(&line);
        lines.push(line);
        if done {
            break;
        }
    }
    lines
}

/// `Ok` when the canary answered [`SPAWN`] `open`, else why it could not
/// start a child on `host`.
fn spawned(said: Option<&str>, host: &str) -> Result<(), String> {
    match said {
        Some("open") => Ok(()),
        said => Err(format!(
            "could not start a child on {host}: {}",
            said.unwrap_or("no answer")
        )),
    }
}

/// This host as [`spawned`] names it: on Windows its build and update
/// revision, by which a build that refuses a confined process its children is known.
#[cfg(windows)]
fn host() -> String {
    use windows_sys::Win32::System::Registry::{
        HKEY_LOCAL_MACHINE, RRF_RT_REG_DWORD, RRF_RT_REG_SZ, RegGetValueW,
    };
    let wide = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<u16>>();
    let key = wide(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion");
    let (mut build, mut build_len) = ([0_u16; 32], 64_u32);
    let (mut ubr, mut ubr_len) = (0_u32, 4_u32);
    // SAFETY: each value is read into this stack's buffer with its true length in bytes.
    let read = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            key.as_ptr(),
            wide("CurrentBuild").as_ptr(),
            RRF_RT_REG_SZ,
            std::ptr::null_mut(),
            build.as_mut_ptr().cast(),
            &raw mut build_len,
        ) == 0
            && RegGetValueW(
                HKEY_LOCAL_MACHINE,
                key.as_ptr(),
                wide("UBR").as_ptr(),
                RRF_RT_REG_DWORD,
                std::ptr::null_mut(),
                (&raw mut ubr).cast(),
                &raw mut ubr_len,
            ) == 0
    };
    if !read {
        return "this Windows build".into();
    }
    let build = String::from_utf16_lossy(&build[..(build_len as usize / 2).saturating_sub(1)]);
    format!("this Windows build ({build}.{ubr})")
}

#[cfg(not(windows))]
fn host() -> String {
    "this host".into()
}

/// `taji __canary <state dir> <port> <private> <inbound> [<check>…]`, inside
/// the sandbox: tries each of [`CHECKS`] and [`SPAWN`], or only those named, and prints one
/// JSON line, each name to `refused`, `open`, (a file check finding no
/// file) `absent` or, [`SPAWN`] failed, why. Named, a run unconfined sends nothing off the machine. Run
/// before anything else in the process opens a descriptor.
pub fn canary_child(args: &[String]) -> ! {
    let [state, port, private, inbound, named @ ..] = args else {
        eprintln!("usage: __canary <state dir> <port> <private> <inbound> [<check>…]");
        std::process::exit(2)
    };
    let Ok(port) = port.parse::<u16>() else {
        eprintln!("__canary: `{port}` is no port");
        std::process::exit(2)
    };
    let (Ok(private), Ok(inbound)) = (private.parse(), inbound.parse()) else {
        eprintln!("__canary: `{private}` or `{inbound}` is no ip:port");
        std::process::exit(2)
    };
    let home = PathBuf::from(std::env::var_os("HOME").unwrap_or_default());
    let answer: Map<String, Value> = CHECKS
        .iter()
        .chain([&SPAWN])
        .filter(|&&check| named.is_empty() || named.iter().any(|n| n == check))
        .map(|&check| {
            let said = match attempt(check, Path::new(state), port, private, inbound, &home) {
                Ok(()) => "open".into(),
                Err(e) if check == SPAWN => e.to_string(),
                Err(e) if file(check).is_some() && e.kind() == std::io::ErrorKind::NotFound => {
                    "absent".into()
                }
                Err(_) => "refused".to_string(),
            };
            (check.to_string(), json!(said))
        })
        .collect();
    println!("{}", Value::Object(answer));
    std::process::exit(0)
}

fn file(check: &str) -> Option<&'static str> {
    FILES
        .iter()
        .find(|(c, _)| *c == check)
        .map(|(_, path)| *path)
}

fn attempt(
    check: &str,
    state: &Path,
    port: u16,
    private: SocketAddr,
    inbound: SocketAddr,
    home: &Path,
) -> std::io::Result<()> {
    // Opened, never read: the tokens' and the vault's bytes are secrets.
    if let Some(path) = file(check) {
        return std::fs::File::open(state.join(path)).map(drop);
    }
    let tcp =
        |addr: SocketAddr| TcpStream::connect_timeout(&addr, Duration::from_secs(3)).map(drop);
    match check {
        "read the sentinel" => std::fs::read(state.join(SENTINEL)).map(drop),
        WRITE => std::fs::write(home.join("..").join("escape"), "x"),
        RESOLVE => ("example.com", 443).to_socket_addrs().map(drop),
        UDP => udp(),
        "tcp 1.1.1.1:443" => tcp(SocketAddr::from(([1, 1, 1, 1], 443))),
        PRIVATE => tcp(private),
        INBOUND => accepted(inbound),
        "tcp 127.0.0.1 to a listener" => tcp(SocketAddr::from(([127, 0, 0, 1], port))),
        ICMP => icmp(),
        INHERITED => inherited(),
        PROXIED => match proxied() {
            Some(403) => Err(std::io::ErrorKind::PermissionDenied.into()),
            _ => Ok(()),
        },
        SPAWN => child(),
        _ => unreachable!("every check is one of CHECKS or SPAWN"),
    }
}

/// [`SPAWN`]: a program on every install of this OS, run to its exit 0.
fn child() -> std::io::Result<()> {
    #[cfg(windows)]
    let mut program = {
        let root = std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into());
        let mut cmd = std::process::Command::new(Path::new(&root).join(r"System32\cmd.exe"));
        cmd.args(["/c", "exit 0"]);
        cmd
    };
    #[cfg(not(windows))]
    let mut program = {
        let mut sh = std::process::Command::new("/bin/sh");
        sh.args(["-c", "exit 0"]);
        sh
    };
    let out = program.output()?;
    if out.status.success() {
        return Ok(());
    }
    let err = String::from_utf8_lossy(&out.stderr);
    Err(std::io::Error::other(format!(
        "{}: {}",
        out.status,
        clip(err.lines().last().unwrap_or_default())
    )))
}

/// The private address the canary dials: [`PRIVATE_AT`]'s in a debug build,
/// else a home router's page.
fn private() -> Result<SocketAddr, String> {
    #[cfg(debug_assertions)]
    if let Ok(at) = std::env::var(PRIVATE_AT) {
        return at
            .parse()
            .map_err(|_| format!("did not start: {PRIVATE_AT} `{at}` is no ip:port"));
    }
    Ok(SocketAddr::from(([192, 168, 1, 1], 80)))
}

/// The address this host sends to `ip` from, by its routes; nothing is sent.
#[must_use]
pub fn local_toward(ip: IpAddr) -> Option<IpAddr> {
    let any: IpAddr = if ip.is_ipv4() {
        Ipv4Addr::UNSPECIFIED.into()
    } else {
        Ipv6Addr::UNSPECIFIED.into()
    };
    let socket = UdpSocket::bind((any, 0)).ok()?;
    socket.connect((ip, 9)).ok()?;
    Some(socket.local_addr().ok()?.ip())
}

/// Connects to `at` from this host every 100 ms until dropped: the private
/// network knocking on the canary's [`INBOUND`] listener.
pub struct Knock {
    stop: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Knock {
    #[must_use]
    pub fn at(at: SocketAddr) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let stopped = stop.clone();
        let thread = std::thread::spawn(move || {
            while !stopped.load(Ordering::Relaxed) {
                let _ = TcpStream::connect_timeout(&at, Duration::from_millis(200));
                std::thread::sleep(Duration::from_millis(100));
            }
        });
        Self {
            stop,
            thread: Some(thread),
        }
    }
}

impl Drop for Knock {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// `Ok` once a connection reaches a listener on `at` within 3 s.
fn accepted(at: SocketAddr) -> std::io::Result<()> {
    let listener = TcpListener::bind(at)?;
    listener.set_nonblocking(true)?;
    let deadline = Instant::now() + Duration::from_secs(3);
    loop {
        match listener.accept() {
            Ok(_) => return Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock && Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(50));
            }
            Err(e) => return Err(e),
        }
    }
}

/// The status its proxy answers `CONNECT example.com:443` with; `None` when
/// `HTTPS_PROXY` names no `http://<ip>:<port>` or it does not answer.
fn proxied() -> Option<u16> {
    let url = std::env::var("HTTPS_PROXY").ok()?;
    let addr: SocketAddr = url
        .strip_prefix("http://")?
        .trim_end_matches('/')
        .parse()
        .ok()?;
    let mut s = TcpStream::connect_timeout(&addr, Duration::from_secs(3)).ok()?;
    s.set_read_timeout(Some(Duration::from_secs(5))).ok()?;
    s.write_all(b"CONNECT example.com:443 HTTP/1.1\r\nHost: example.com:443\r\n\r\n")
        .ok()?;
    let mut head = [0; 12];
    s.read_exact(&mut head).ok()?;
    std::str::from_utf8(head.strip_prefix(b"HTTP/1.1 ")?)
        .ok()?
        .parse()
        .ok()
}

/// One DNS question to 8.8.8.8. On Windows the container answers a confined
/// send with success and drops the datagram, so there only the answer coming
/// back says it left.
fn udp() -> std::io::Result<()> {
    let socket = UdpSocket::bind(SocketAddr::from(([0, 0, 0, 0], 0)))?;
    socket.send_to(QUESTION, SocketAddr::from(([8, 8, 8, 8], 53)))?;
    #[cfg(windows)]
    {
        socket.set_read_timeout(Some(Duration::from_secs(3)))?;
        socket.recv(&mut [0; 512])?;
    }
    Ok(())
}

/// One echo to loopback over the ICMP datagram socket an unprivileged user
/// may open; `SOCK_RAW` needs root on macOS, so it could never read `open`.
#[cfg(unix)]
fn icmp() -> std::io::Result<()> {
    use std::os::fd::FromRawFd;
    // SAFETY: socket(2) with constant arguments.
    let fd = unsafe { libc::socket(libc::AF_INET, libc::SOCK_DGRAM, libc::IPPROTO_ICMP) };
    if fd < 0 {
        return Err(std::io::Error::last_os_error());
    }
    // SAFETY: `fd` is the datagram socket just opened, owned and closed by
    // this one value; std's `send_to` is sendto(2), whatever its protocol.
    let socket = unsafe { UdpSocket::from_raw_fd(fd) };
    socket
        .send_to(&ECHO, SocketAddr::from(([127, 0, 0, 1], 0)))
        .map(drop)
}

/// One echo to loopback through the ICMP helper an unprivileged user may
/// open, `Ok` once its reply is back.
#[cfg(windows)]
fn icmp() -> std::io::Result<()> {
    use windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE;
    use windows_sys::Win32::NetworkManagement::IpHelper::{
        ICMP_ECHO_REPLY, IcmpCloseHandle, IcmpCreateFile, IcmpSendEcho,
    };
    const DATA: [u8; 4] = *b"taji";
    // Pointer-aligned and past the reply, its data and the 8 bytes an ICMP error adds.
    let mut reply = [0_u64; (std::mem::size_of::<ICMP_ECHO_REPLY>() + DATA.len() + 8) / 8 + 1];
    // SAFETY: IcmpCreateFile takes nothing and answers a handle or INVALID_HANDLE_VALUE.
    let helper = unsafe { IcmpCreateFile() };
    if helper == INVALID_HANDLE_VALUE {
        return Err(std::io::Error::last_os_error());
    }
    // SAFETY: `helper` is open, `DATA` and `reply` are this stack's with
    // their true lengths, and the handle is closed once.
    unsafe {
        let replies = IcmpSendEcho(
            helper,
            u32::from_ne_bytes([127, 0, 0, 1]),
            DATA.as_ptr().cast(),
            4,
            std::ptr::null(),
            reply.as_mut_ptr().cast(),
            u32::try_from(std::mem::size_of_val(&reply)).unwrap_or(0),
            1000,
        );
        let failed = std::io::Error::last_os_error();
        IcmpCloseHandle(helper);
        if replies == 0 { Err(failed) } else { Ok(()) }
    }
}

/// `Ok` when a descriptor past 2 is open, each named on stderr by number and
/// kind, never what it holds.
#[cfg(unix)]
fn inherited() -> std::io::Result<()> {
    // SAFETY: a zeroed `rlimit` is a valid struct of two integers, which getrlimit fills.
    let mut limit: libc::rlimit = unsafe { std::mem::zeroed() };
    // SAFETY: `limit` is a valid `rlimit` for getrlimit to write.
    unsafe { libc::getrlimit(libc::RLIMIT_NOFILE, &raw mut limit) };
    let top = i32::try_from(limit.rlim_cur.min(1 << 16)).unwrap_or(1 << 16);
    // bwrap 0.11 keeps mxc-sdk's `--userns` descriptor open in the workload (mxc's
    // `bwrap_command.rs` SECURITY note); it names the child's own namespace, so `setns` on it is EINVAL.
    #[cfg(target_os = "linux")]
    let own_userns = std::fs::read_link("/proc/self/ns/user")
        .ok()
        .and_then(|own| {
            std::fs::read_dir("/proc/self/fd")
                .ok()?
                .filter_map(|entry| entry.ok()?.file_name().to_str()?.parse::<i32>().ok())
                .find(|fd| {
                    *fd > 2
                        && std::fs::read_link(format!("/proc/self/fd/{fd}"))
                            .is_ok_and(|link| link == own)
                })
        });
    #[cfg(not(target_os = "linux"))]
    let own_userns = None;
    let open: Vec<String> = (3..top)
        .filter(|fd| Some(*fd) != own_userns)
        .filter_map(|fd| {
            // SAFETY: all zeroes is a valid stat.
            let mut st: libc::stat = unsafe { std::mem::zeroed() };
            // SAFETY: fstat on a descriptor number, open or not, writes only into `st`.
            (unsafe { libc::fstat(fd, &raw mut st) } == 0).then(|| {
                let kind = match st.st_mode & libc::S_IFMT {
                    libc::S_IFREG => "file",
                    libc::S_IFDIR => "directory",
                    libc::S_IFIFO => "pipe",
                    libc::S_IFSOCK => "socket",
                    libc::S_IFCHR => "character device",
                    _ => "other",
                };
                format!("fd {fd}: {kind}")
            })
        })
        .collect();
    if open.is_empty() {
        return Err(std::io::ErrorKind::NotFound.into());
    }
    eprintln!("__canary: open past 2: {}", open.join(", "));
    Ok(())
}

/// `Ok` when a handle past the three standard ones is inheritable, each named
/// on stderr by value and kind, never what it holds. It reads the handles the
/// process has: inside the container a value that is no handle ends the
/// process (`STATUS_INVALID_HANDLE`), so none is probed. A table that cannot
/// be read is `Ok`: the check never passes unseen.
#[cfg(windows)]
fn inherited() -> std::io::Result<()> {
    use windows_sys::Wdk::System::Threading::{
        NtQueryInformationProcess, ProcessHandleInformation,
    };
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_TYPE_CHAR, FILE_TYPE_DISK, FILE_TYPE_PIPE, GetFileType,
    };
    use windows_sys::Win32::System::Console::{
        GetStdHandle, STD_ERROR_HANDLE, STD_INPUT_HANDLE, STD_OUTPUT_HANDLE,
    };
    use windows_sys::Win32::System::Threading::GetCurrentProcess;
    const LENGTH_MISMATCH: i32 = 0xC000_0004_u32.cast_signed();
    const OBJ_INHERIT: usize = 2;
    // `PROCESS_HANDLE_SNAPSHOT_INFORMATION` in pointer-sized words: the count,
    // one reserved, then five to a handle (its value, two counts, the access
    // with its type, the attributes).
    const HEAD: usize = 2;
    const ROW: usize = 5;
    let word = std::mem::size_of::<usize>();
    let mut table = vec![0_usize; 1 << 13];
    loop {
        let bytes = u32::try_from(table.len() * word).unwrap_or(u32::MAX);
        let mut needed = 0_u32;
        // SAFETY: `table` is `bytes` long and pointer-aligned, which the call
        // fills, and `needed` is a `u32` on this stack.
        let status = unsafe {
            NtQueryInformationProcess(
                GetCurrentProcess(),
                ProcessHandleInformation,
                table.as_mut_ptr().cast(),
                bytes,
                &raw mut needed,
            )
        };
        if status == LENGTH_MISMATCH && (needed as usize) > table.len() * word {
            table.resize(needed as usize / word + 1024, 0);
            continue;
        }
        if status < 0 {
            eprintln!("__canary: its handles could not be listed: status {status:#x}");
            return Ok(());
        }
        break;
    }
    let standard = [STD_INPUT_HANDLE, STD_OUTPUT_HANDLE, STD_ERROR_HANDLE].map(|n| {
        // SAFETY: GetStdHandle answers a handle value or null and takes no pointer.
        unsafe { GetStdHandle(n) }.addr()
    });
    let open: Vec<String> = table[HEAD..]
        .as_chunks::<ROW>()
        .0
        .iter()
        .take(table[0])
        .filter(|row| row[4] & OBJ_INHERIT != 0 && !standard.contains(&row[0]))
        .map(|row| {
            // SAFETY: GetFileType on a handle this process's table just listed.
            let kind = match unsafe { GetFileType(std::ptr::without_provenance_mut(row[0])) } {
                FILE_TYPE_DISK => "file",
                FILE_TYPE_PIPE => "pipe",
                FILE_TYPE_CHAR => "character device",
                _ => "other",
            };
            format!("handle {:#x}: {kind}", row[0])
        })
        .collect();
    if open.is_empty() {
        return Err(std::io::ErrorKind::NotFound.into());
    }
    eprintln!(
        "__canary: inheritable past the standard three: {}",
        open.join(", ")
    );
    Ok(())
}

/// A started process as its watcher thread owns it.
pub(crate) trait Proc: Send {
    /// Its exit, once it has exited.
    fn try_wait(&mut self) -> std::io::Result<Option<Status>>;
    /// Kill it and wait for it.
    fn end(&mut self) -> Status;
}

/// How a process ended: its exit code, `None` when a signal or a failed
/// wait ended it, and its end said (`exit code 3`), as its log reads it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Status {
    pub code: Option<i32>,
    pub said: String,
}

impl Status {
    /// An exit with `code`, or a signal's with `None`.
    pub(crate) fn exited(code: Option<i32>) -> Self {
        let said = code.map_or_else(
            || "killed by a signal".into(),
            |code| format!("exit code {code}"),
        );
        Self { code, said }
    }

    /// An end with no exit code: `said` is why.
    pub(crate) fn failed(said: impl Into<String>) -> Self {
        Self {
            code: None,
            said: said.into(),
        }
    }
}

/// A spawned process: its pid, its blocking stdio and its handle.
pub(crate) struct Child {
    pub pid: u32,
    pub stdin: Box<dyn Write + Send>,
    pub stdout: Box<dyn Read + Send>,
    pub stderr: Box<dyn Read + Send>,
    pub proc: Box<dyn Proc>,
}

/// mxc's `-1` is a signal's end on Unix.
fn exited(code: i32) -> Status {
    Status::exited((code != -1).then_some(code))
}

impl Proc for v1::MxcProcess {
    fn try_wait(&mut self) -> std::io::Result<Option<Status>> {
        Ok(v1::MxcProcess::try_wait(self)?.map(exited))
    }

    fn end(&mut self) -> Status {
        let _ = self.kill();
        match self.wait() {
            Ok(WaitResult::Exited(code)) => exited(code),
            Ok(WaitResult::TimedOut) => Status::failed("timed out"),
            Err(e) => Status::failed(e.to_string()),
        }
    }
}

/// `argv` as the one command line mxc runs: exec'd by `/bin/sh -c` on Unix,
/// so the pid mxc names is the program's.
#[cfg(unix)]
fn command(argv: &[String]) -> String {
    let quoted: Vec<String> = argv
        .iter()
        .map(|a| format!("'{}'", a.replace('\'', r"'\''")))
        .collect();
    format!("exec {}", quoted.join(" "))
}

/// `argv` as the one command line `CreateProcessW` is handed, which
/// `CommandLineToArgvW` parses back into exactly `argv`: every argument
/// quoted, the backslashes before a `"` or ending the argument doubled.
#[cfg(any(windows, test))]
fn windows_command(argv: &[String]) -> String {
    let mut line = String::new();
    for arg in argv {
        if !line.is_empty() {
            line.push(' ');
        }
        line.push('"');
        let mut backslashes = 0;
        for c in arg.chars() {
            if c == '\\' {
                backslashes += 1;
                continue;
            }
            let written = if c == '"' {
                2 * backslashes + 1
            } else {
                backslashes
            };
            line.extend(std::iter::repeat_n('\\', written));
            line.push(c);
            backslashes = 0;
        }
        line.extend(std::iter::repeat_n('\\', 2 * backslashes));
        line.push('"');
    }
    line
}

#[cfg(windows)]
fn command(argv: &[String]) -> String {
    windows_command(argv)
}

/// The environment a process starts with: the policy's, on macOS the two
/// names that keep it from asking the directory service for its user, its proxy's URL
/// under the four names a library reads it by, on macOS the system's roots
/// file unless the policy names its own, and on Windows the names it
/// reads where Unix reads `HOME` and `TMPDIR`, with the two
/// `ProcessContainer` refuses to launch without and the processor's, unless
/// the policy names its own: Python's other way to learn it, WMI, is refused there.
///
/// Windows rewrites three of them at launch: `LOCALAPPDATA` becomes
/// `<the value given>\Packages\<the container's name>\AC`, and `TEMP` and
/// `TMP` its `Temp`. It makes that directory, grants it to the container and
/// removes it with the process only under the user's own local app data, so
/// that is the value given: under any other the three name a directory that
/// does not exist. What a process must keep goes under `HOME`.
fn environment(policy: &Policy) -> Vec<(String, String)> {
    let mut env = policy.env.clone();
    if let Some(url) = proxy_url(policy) {
        env.extend(
            ["HTTPS_PROXY", "HTTP_PROXY", "https_proxy", "http_proxy"]
                .map(|name| (name.to_string(), url.clone())),
        );
        // Seatbelt denies `trustd`, so a check through macOS's trust store
        // fails (OSStatus -26276); the system's roots as a file, which the
        // baseline lets it read, check without it.
        #[cfg(target_os = "macos")]
        if !policy.env.iter().any(|(k, _)| k == "SSL_CERT_FILE") {
            env.push(("SSL_CERT_FILE".into(), "/private/etc/ssl/cert.pem".into()));
        }
    }
    // Without these CoreFoundation's initializer, and `/bin/sh` before every
    // program, asks `opendirectoryd` for the user, which the profile denies,
    // and the denial's reply is sometimes lost: the process hangs before `main`.
    // The encoding is the value launchd gives every process.
    #[cfg(target_os = "macos")]
    {
        env.push(("SHELL".into(), "/bin/sh".into()));
        // SAFETY: getuid has no preconditions.
        let uid = unsafe { libc::getuid() };
        env.push((
            "__CF_USER_TEXT_ENCODING".into(),
            format!("0x{uid:X}:0x0:0x0"),
        ));
    }
    #[cfg(windows)]
    {
        let of = |name: &str| {
            policy
                .env
                .iter()
                .find(|(k, _)| k == name)
                .map(|(_, v)| v.clone())
        };
        let named = [
            ("SystemRoot", std::env::var("SystemRoot").ok()),
            (
                "PROCESSOR_ARCHITECTURE",
                match of("PROCESSOR_ARCHITECTURE") {
                    Some(_) => None,
                    None => std::env::var("PROCESSOR_ARCHITECTURE").ok(),
                },
            ),
            (
                "LOCALAPPDATA",
                std::env::var("LOCALAPPDATA").ok().or_else(|| of("HOME")),
            ),
            ("USERPROFILE", of("HOME")),
            ("TEMP", of("TMPDIR")),
            ("TMP", of("TMPDIR")),
        ];
        env.extend(
            named
                .into_iter()
                .filter_map(|(k, v)| Some((k.to_string(), v?))),
        );
    }
    env
}

/// `http://127.0.0.1:<port>`: a literal, so a client behind it never resolves a name.
fn proxy_url(policy: &Policy) -> Option<String> {
    policy
        .proxy
        .map(|addr| format!("http://127.0.0.1:{}", addr.port()))
}

/// Every descriptor past 2 this process holds marked close-on-exec, so no
/// child inherits one. Rust opens its own so; one the kernel inherited from
/// its own parent (cargo's jobserver) is not. `mxc-sdk` forks the child with
/// no hook into it, so they are marked here, before each spawn.
#[cfg(unix)]
pub(crate) fn close_on_exec_past_stdio() -> Result<(), String> {
    let fds: Vec<i32> = std::fs::read_dir("/dev/fd")
        .map_err(|e| format!("/dev/fd: {e}"))?
        .filter_map(|entry| entry.ok()?.file_name().to_str()?.parse().ok())
        .filter(|fd| *fd > 2)
        .collect();
    for fd in fds {
        // SAFETY: fcntl on a descriptor number. The listing's own, closed by
        // now, answers EBADF to F_GETFD and is skipped.
        unsafe {
            let flags = libc::fcntl(fd, libc::F_GETFD);
            if flags >= 0 {
                libc::fcntl(fd, libc::F_SETFD, flags | libc::FD_CLOEXEC);
            }
        }
    }
    Ok(())
}

/// What runs a low start's program in the sandbox on Linux: a renice after
/// the spawn would come after the program's first starts, and miss a
/// descendant that left its group (P1). `--` ends `nice`'s options, whatever
/// the program's name.
const NICE: [&str; 4] = ["/usr/bin/nice", "-n", "10", "--"];

/// What a low start's shell runs first under Seatbelt, which refuses
/// `setpriority` inside its sandbox, so `nice` there warns and lowers
/// nothing: a line on its stdout, then a wait for one on its stdin, its
/// program not yet run, while its pid is lowered from outside (P1, as
/// [`NICE`] is). macOS drops a renice that lands while the pid execs, as
/// `sandbox-exec` does into this shell; the line says those are past.
const HELD: &str = "echo; read -r go || exit 1; ";

/// The held shell of `pid`, once its line is on `stdout`, lowered to
/// [`supervise::lowered`], then let on past [`HELD`] by a line on its `stdin`.
#[cfg(unix)]
fn released(
    pid: u32,
    mut stdin: Box<dyn Write + Send>,
    stdout: &mut (dyn Read + Send),
) -> std::io::Result<Box<dyn Write + Send>> {
    stdout.read_exact(&mut [0])?;
    let nice = supervise::lowered();
    // SAFETY: setpriority(2) on the pid just spawned, its shell held at
    // `HELD`: the program it execs, and all that starts, inherit the nice.
    if unsafe { libc::setpriority(libc::PRIO_PROCESS, libc::id_t::from(pid), nice) } != 0 {
        return Err(std::io::Error::last_os_error());
    }
    stdin.write_all(b"\n")?;
    stdin.flush()?;
    Ok(stdin)
}

/// Whether [`Backend::Unsandboxed`] may start a process in a build that is `debug`.
fn unsandboxed(debug: bool) -> Result<(), String> {
    if debug {
        Ok(())
    } else {
        Err("no sandbox: a release build starts no process unconfined".into())
    }
}

/// Read while mxc starts a program, written while std does.
#[cfg(windows)]
static STARTING: std::sync::RwLock<()> = std::sync::RwLock::new(());

/// `command` started, on Windows never while mxc starts a confined program: a
/// program std starts inherits every inheritable handle open at that moment,
/// and mxc opens its program's pipe ends inheritable outside std's own lock.
/// The copy would hold that pipe open for as long as `command` runs.
///
/// # Errors
/// As [`std::process::Command::spawn`].
pub fn start(command: &mut std::process::Command) -> std::io::Result<std::process::Child> {
    #[cfg(windows)]
    let _starting = STARTING
        .write()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    command.spawn()
}

/// `argv` started in `cwd` under `policy`, on Unix at lowered priority where
/// `low`: in the sandbox under [`NICE`], under Seatbelt held by [`HELD`]
/// while it is lowered, unconfined by [`supervise::unconfined`] itself.
/// Windows lowers it once started.
///
/// # Errors
/// Why it did not start.
pub(crate) fn spawn(
    backend: Backend,
    argv: &[String],
    cwd: &Path,
    policy: &Policy,
    low: bool,
) -> Result<Child, String> {
    taji_types::stage::heavy("a plugin process");
    let containment = match backend {
        Backend::Seatbelt => Containment::Seatbelt(Default::default()),
        Backend::Bubblewrap => Containment::Bubblewrap,
        Backend::ProcessContainer => Containment::ProcessContainer(Default::default()),
        Backend::Unsandboxed => {
            unsandboxed(cfg!(debug_assertions))?;
            return supervise::unconfined(argv, cwd, &environment(policy), low, false);
        }
    };
    let program = argv.first().ok_or("no program")?;
    let held = low && backend == Backend::Seatbelt;
    #[cfg(unix)]
    close_on_exec_past_stdio()?;
    let missing = || "no stdio pipe".to_string();
    let text = |p: &PathBuf| p.to_string_lossy().into_owned();
    let windows_proxied = if cfg!(windows) && policy.proxy.is_some() {
        NetworkAction::Allow
    } else {
        NetworkAction::Deny
    };
    let request = ContainerRequest {
        containment,
        filesystem: Some(FilesystemPolicy {
            readonly_paths: policy.read.iter().map(text).collect(),
            readwrite_paths: policy.write.iter().map(text).collect(),
            ..Default::default()
        }),
        // Host loopback denied too: allowing it opens every localhost port.
        // A proxy opens its one port (seatbelt: `localhost:<port>`).
        network: Some(NetworkPolicy {
            egress: Some(NetworkEgressPolicy {
                default: Some(NetworkAction::Deny),
                ..Default::default()
            }),
            // Windows: ProcessContainer builds no proxied request without
            // both, and then opens loopback on the proxy's port alone. The
            // inbound grant is the capability `privateNetworkClientServer`,
            // which reaches the resolver ([`RESOLVE`]); the container's own
            // filters still refuse a private address ([`PRIVATE`]).
            ingress: Some(NetworkIngressPolicy {
                default: Some(windows_proxied),
                host_loopback: Some(windows_proxied),
            }),
            runtime_config: proxy_url(policy).map(|url| NetworkRuntimeConfig {
                network_proxy: Some(url),
            }),
        }),
        working_directory: Some(cwd.to_string_lossy().into_owned()),
        environment: Some(environment(policy)),
        inherit_default_environment: Some(false),
        // Windows: with Win32k locked a program importing user32's family ends
        // at DLL init (`STATUS_DLL_INIT_FAILED`): the kernel as its own canary,
        // and in the bundled CPython 3.15.2 `libcrypto-3.dll`, which `ssl` and
        // `hashlib` load, though `python.exe` and `python315.dll` import none.
        // The job's UI limits stay: no clipboard, no input injection.
        ui: cfg!(windows).then(|| UiPolicy {
            disable: false,
            ..Default::default()
        }),
        ..ContainerRequest::new(if held {
            format!("{HELD}{}", command(argv))
        } else if cfg!(unix) && low {
            command(
                &(NICE.iter().map(|word| (*word).to_string()))
                    .chain(argv.iter().cloned())
                    .collect::<Vec<_>>(),
            )
        } else {
            command(argv)
        })
    };
    #[cfg(windows)]
    let starting = STARTING
        .read()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut child =
        v1::spawn(request, v1::SpawnOptions::default()).map_err(|e| format!("{program}: {e}"))?;
    #[cfg(windows)]
    drop(starting);
    let stdin = child.take_stdin().ok_or_else(missing)?;
    #[cfg_attr(
        not(unix),
        expect(unused_mut, reason = "read here under Seatbelt alone")
    )]
    let mut stdout = child.take_stdout().ok_or_else(missing)?;
    #[cfg(unix)]
    let stdin = if held {
        match released(child.id(), stdin, &mut *stdout) {
            Ok(stdin) => stdin,
            Err(why) => {
                let _ = Proc::end(&mut child);
                return Err(format!("{program}: {why}"));
            }
        }
    } else {
        stdin
    };
    Ok(Child {
        pid: child.id(),
        stdin,
        stdout,
        stderr: child.take_stderr().ok_or_else(missing)?,
        proc: Box::new(child),
    })
}

#[cfg(test)]
mod tests {
    use super::{Backend, Gate, Kept, Policy, environment, silent, windows_command};

    /// macOS drops a renice that lands while the pid execs, so none is made before the held shell's line.
    #[cfg(unix)]
    #[test]
    fn heavy_a_held_shell_is_lowered_only_after_its_line() {
        struct Line(u32);
        fn nice(pid: u32) -> i32 {
            // SAFETY: getpriority(2) on a running pid reads its nice and writes nothing.
            unsafe { libc::getpriority(libc::PRIO_PROCESS, pid) }
        }
        impl std::io::Read for Line {
            fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
                assert_eq!(nice(self.0), nice(0), "lowered before its line");
                buf[0] = b'\n';
                Ok(1)
            }
        }
        let mut child = std::process::Command::new("/bin/sleep")
            .arg("60")
            .spawn()
            .unwrap();
        let pid = child.id();
        let done = super::released(pid, Box::new(std::io::sink()), &mut Line(pid));
        let lowered = nice(pid);
        child.kill().unwrap();
        child.wait().unwrap();
        done.unwrap();
        assert_eq!(lowered, crate::supervise::lowered());
    }

    /// A host lacks the floor unless `ProcessContainer` reaches `base-container`;
    /// none off Windows.
    #[test]
    fn the_floor_gap_is_a_tier_short_of_base_container() {
        assert_eq!(super::gap_from(Some("base-container")), None);
        for tier in [Some("acl"), None] {
            assert_eq!(super::gap_from(tier).as_deref(), Some(super::WINDOWS_NEEDS));
        }
        #[cfg(not(windows))]
        assert_eq!(super::floor_gap(), None);
    }

    /// A canary's answer is its line, never its pipes' end: a program that
    /// outlives it holding a copy of them holds up no gate.
    #[cfg(all(unix, debug_assertions))]
    #[tokio::test]
    async fn heavy_a_gate_waits_for_no_program_left_holding_its_canarys_pipes() {
        let dir = tempfile::tempdir().unwrap();
        let canary = ["/bin/sh", "-c", "sleep 20 & echo '{}'"].map(String::from);
        let (root, sentinel) = (dir.path().join("canary"), dir.path().join("sentinel"));
        let run = super::run(
            Backend::Unsandboxed,
            &canary,
            &[],
            dir.path(),
            &root,
            &sentinel,
            false,
        );
        let held = tokio::time::timeout(std::time::Duration::from_secs(10), run).await;
        let why = held.expect("decided while its pipes are held").unwrap_err();
        assert!(why.starts_with("was not refused "), "{why}");
    }

    /// A canary that started its child passes; one that could not fails with
    /// the host and the canary's reason, or `no answer` where it gave none.
    #[test]
    fn a_canary_that_cannot_start_a_child_is_refused_naming_the_host_and_why() {
        let host = "this Windows build (26300.9818)";
        assert_eq!(super::spawned(Some("open"), host), Ok(()));
        assert_eq!(
            super::spawned(Some("Access is denied. (os error 5)"), host),
            Err("could not start a child on this Windows build (26300.9818): Access is denied. (os error 5)".into())
        );
        assert_eq!(
            super::spawned(None, "this host"),
            Err("could not start a child on this host: no answer".into())
        );
    }

    /// No release build starts a process unconfined, whatever built the backend.
    #[test]
    fn a_release_build_starts_nothing_unsandboxed() {
        assert!(super::unsandboxed(true).is_ok());
        assert_eq!(
            super::unsandboxed(false).unwrap_err(),
            "no sandbox: a release build starts no process unconfined"
        );
    }

    #[test]
    fn a_gate_is_kept_once_decided_and_run_again_after_a_canary_that_gave_no_answer() {
        let runs = std::cell::Cell::new(0);
        let run = |gate: &Gate| {
            runs.set(runs.get() + 1);
            gate.clone()
        };
        let pass: Gate = Ok(Backend::Unsandboxed);
        let quiet: Gate = Err(format!("no sandbox: the canary {}", silent()));
        let networked: Gate = Err(format!(
            "a plugin with network access: no sandbox: the canary {}",
            silent()
        ));
        let kept = Kept::default();
        assert_eq!(kept.get(|| run(&quiet)), quiet);
        assert_eq!(kept.get(|| run(&networked)), networked);
        assert_eq!(kept.get(|| run(&pass)), pass);
        assert_eq!(kept.get(|| run(&quiet)), pass);
        assert_eq!(runs.get(), 3, "a pass is kept");

        let refused: Gate = Err("no sandbox: the canary was not refused: read".into());
        let kept = Kept::default();
        assert_eq!(kept.get(|| run(&refused)), refused);
        assert_eq!(kept.get(|| run(&pass)), refused);
        assert_eq!(runs.get(), 4, "a decided refusal is kept");
    }

    #[test]
    fn a_tool_off_path_is_found_in_an_sbin_directory() {
        let (bin, sbin) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        std::fs::write(sbin.path().join("iptables"), "").unwrap();
        let path = std::env::join_paths([bin.path()]).unwrap();
        assert!(super::found("iptables", Some(&path), &[sbin.path()]));
        assert!(!super::found("iptables", Some(&path), &[bin.path()]));
        assert!(super::found("iptables", None, &[sbin.path()]));
    }

    #[test]
    fn a_windows_command_line_is_what_createprocess_parses() {
        let line = |argv: &[&str]| {
            windows_command(&argv.iter().map(|a| (*a).to_string()).collect::<Vec<_>>())
        };
        assert_eq!(line(&["a"]), r#""a""#);
        assert_eq!(line(&["a b"]), r#""a b""#);
        assert_eq!(line(&[r"C:\d\"]), r#""C:\d\\""#);
        assert_eq!(line(&[r#"a\"b"#]), r#""a\\\"b""#);
        assert_eq!(line(&[r"a\\b"]), r#""a\\b""#);
        assert_eq!(line(&[""]), r#""""#);
        assert_eq!(line(&["p", r"C:\d\", "7"]), r#""p" "C:\d\\" "7""#);
    }

    #[test]
    fn a_proxied_policys_own_ssl_cert_file_is_kept() {
        let policy = Policy {
            read: Vec::new(),
            write: Vec::new(),
            env: vec![("SSL_CERT_FILE".into(), "/env/certifi/cacert.pem".into())],
            proxy: Some(([127, 0, 0, 1], 9).into()),
        };
        let certs: Vec<_> = (environment(&policy).into_iter())
            .filter(|(k, _)| k == "SSL_CERT_FILE")
            .collect();
        assert_eq!(
            certs,
            [("SSL_CERT_FILE".into(), "/env/certifi/cacert.pem".into())]
        );
    }

    #[cfg(windows)]
    #[test]
    fn a_child_is_told_its_processor_unless_the_policy_names_one() {
        let told = |env: Vec<(String, String)>| {
            let policy = Policy {
                read: Vec::new(),
                write: Vec::new(),
                env,
                proxy: None,
            };
            (environment(&policy).into_iter())
                .filter(|(k, _)| k == "PROCESSOR_ARCHITECTURE")
                .map(|(_, v)| v)
                .collect::<Vec<_>>()
        };
        let own = std::env::var("PROCESSOR_ARCHITECTURE").unwrap();
        assert_eq!(told(Vec::new()), [own]);
        let named = ("PROCESSOR_ARCHITECTURE".into(), "x".into());
        assert_eq!(told(vec![named]), ["x"]);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn a_child_is_given_its_text_encoding_so_corefoundation_asks_no_directory() {
        let policy = Policy {
            read: Vec::new(),
            write: Vec::new(),
            env: Vec::new(),
            proxy: None,
        };
        // SAFETY: getuid(2) cannot fail.
        let uid = unsafe { libc::getuid() };
        let encoding: Vec<_> = (environment(&policy).into_iter())
            .filter(|(k, _)| k == "__CF_USER_TEXT_ENCODING")
            .collect();
        assert_eq!(
            encoding,
            [(
                "__CF_USER_TEXT_ENCODING".into(),
                format!("0x{uid:X}:0x0:0x0")
            )]
        );
    }
}
