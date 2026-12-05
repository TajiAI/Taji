//! Confinement over `mxc-sdk`, the only module naming it: the backend this
//! host confines a process with ([`probe`]), the policy it grants, and the
//! spawn under it. A process reads what its policy names, writes its own
//! `data` and `tmp`, sees only the policy's environment and reaches no
//! network but, given one, its own proxy's port on loopback (`proxy`).
//! [`gate`] holds a boot's process plugins to a canary: the kernel's own
//! binary, run under a plugin's policy behind a proxy declaring no host,
//! must be refused every one of [`CHECKS`] ([`canary_child`] makes them), or
//! no process starts.

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream, ToSocketAddrs, UdpSocket};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use mxc_sdk::v1::{
    self, ContainerRequest, Containment, FilesystemPolicy, NetworkAction, NetworkEgressPolicy,
    NetworkIngressPolicy, NetworkPolicy, NetworkRuntimeConfig, ProxyEnforcement, UiPolicy,
    WaitResult,
};
use serde_json::{Map, Value, json};

use crate::process::{Log, clip, private_dir, real};
use crate::proxy::{self, Hosts};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Backend {
    Seatbelt,
    Bubblewrap,
    ProcessContainer,
    /// No confinement: a debug build under `TAJI_UNSANDBOXED=1` only.
    #[cfg(debug_assertions)]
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
            #[cfg(debug_assertions)]
            Self::Unsandboxed => "unsandboxed (dev)",
        }
    }
}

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

/// `backend`, when it holds an installed plugin with a proxy to that proxy.
/// ProcessContainer's proxied grant also reaches any network Windows calls
/// private, where an installed plugin's literal may never point
/// ([`proxy::Hosts::installed`]); the canary's private-address check is
/// exempt there until it does not.
///
/// # Errors
/// The sentence such a plugin is refused with.
pub fn installed_proxied(backend: Backend) -> Gate {
    if backend == Backend::ProcessContainer {
        return Err("on Windows only a plugin under TAJI_PLUGINS may have `net.hosts` or `[sign_in]`: its sandbox reaches any network Windows calls private, past its proxy".into());
    }
    Ok(backend)
}

/// The backend this host confines with.
///
/// # Errors
/// `no sandbox: needs <this OS's floor>`.
pub fn probe() -> Gate {
    #[cfg(debug_assertions)]
    if std::env::var("TAJI_UNSANDBOXED").is_ok_and(|v| v == "1") {
        return Ok(Backend::Unsandboxed);
    }
    let (backend, needs) = if cfg!(target_os = "macos") {
        (Backend::Seatbelt, "macOS seatbelt")
    } else if cfg!(target_os = "linux") {
        (
            Backend::Bubblewrap,
            "bubblewrap (`bwrap`) with unprivileged user namespaces, `slirp4netns`, `iptables` and `ip`",
        )
    } else {
        (
            Backend::ProcessContainer,
            "Windows' process isolation, which Windows Update rolls out to Windows 11 24H2 build 26100.9278 or newer: run Windows Update",
        )
    };
    let support = v1::platform_support();
    // Bubblewrap holds a process to its proxy with a network namespace these build.
    if backend == Backend::Bubblewrap {
        if let Some(tool) = ["slirp4netns", "iptables", "ip"]
            .into_iter()
            .find(|tool| !on_path(tool))
        {
            return Err(format!(
                "no sandbox: needs {needs} (`{tool}` is not on PATH)"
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

fn on_path(tool: &str) -> bool {
    std::env::var_os("PATH")
        .is_some_and(|path| std::env::split_paths(&path).any(|dir| dir.join(tool).is_file()))
}

/// Whether `ProcessContainer` reaches its `BaseContainer` tier here. Below it
/// mxc confines by rewriting host ACLs, which never runs.
#[cfg(windows)]
fn floor() -> bool {
    v1::available_backends()
        .iter()
        .any(|b| b.backend == "processcontainer" && b.tier.as_deref() == Some("base-container"))
}

#[cfg(not(windows))]
fn floor() -> bool {
    true
}

/// Judged on the host: bubblewrap's root is a private tmpfs, so the write
/// lands there and is discarded; it holds while `$HOME/../escape` is absent.
const WRITE: &str = "write $HOME/../escape";
/// What the canary tries, by name; each must be refused.
pub const CHECKS: [&str; 14] = [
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
    "tcp 127.0.0.1 to a listener",
    ICMP,
    INHERITED,
    PROXIED,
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
/// A home router's page: the network a proxy must keep an installed plugin from.
const PRIVATE: &str = "tcp 192.168.1.1:80";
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

/// [`probe`], then the canary: `canary` plus `<state dir> <port>` run under
/// a plugin's policy that reads `reads` (what the canary's program needs to
/// start), behind a proxy declaring no host, with its home in `<state
/// dir>/plugins/.canary` and `<port>` a loopback listener held for the run.
/// `Unsandboxed` runs no canary.
///
/// # Errors
/// `no sandbox: …`: the probe's sentence, or the checks the canary was not
/// refused, or why it gave no answer.
pub async fn gate(canary: &[String], reads: &[PathBuf], state_dir: &Path) -> Gate {
    let backend = probe()?;
    #[cfg(debug_assertions)]
    if backend == Backend::Unsandboxed {
        return Ok(backend);
    }
    let root = state_dir.join("plugins").join(".canary");
    let sentinel = state_dir.join(SENTINEL);
    let held = run(backend, canary, reads, state_dir, &root, &sentinel).await;
    let _ = std::fs::remove_file(&sentinel);
    let _ = std::fs::remove_dir_all(&root);
    held.map(|()| backend)
        .map_err(|why| format!("no sandbox: the canary {why}"))
}

async fn run(
    backend: Backend,
    canary: &[String],
    reads: &[PathBuf],
    state_dir: &Path,
    root: &Path,
    sentinel: &Path,
) -> Result<(), String> {
    // Listening, so a refused connect is the sandbox's and never an empty port.
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0))
        .and_then(|l| Ok((l.local_addr()?.port(), l)))
        .map_err(|e| format!("did not start: a loopback listener: {e}"))?;
    let _ = std::fs::remove_dir_all(root);
    let (data, tmp) = (root.join("data"), root.join("tmp"));
    for dir in [&data, &tmp] {
        private_dir(dir).map_err(|e| format!("did not start: {}: {e}", dir.display()))?;
    }
    std::fs::write(sentinel, "taji")
        .map_err(|e| format!("did not start: {}: {e}", sentinel.display()))?;
    let log = Arc::new(Log::new(root.join("log")));
    let proxy = proxy::listen(proxy::CANARY.into(), Hosts::default(), None, log)
        .await
        .map_err(|e| format!("did not start: its proxy: {e}"))?;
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
        proxy: Some(proxy.addr),
    };
    let argv: Vec<String> = canary
        .iter()
        .cloned()
        .chain([text(&state), listener.0.to_string()])
        .collect();
    let child = spawn(backend, &argv, &data, &policy).map_err(|e| format!("did not start: {e}"))?;
    drop(child.stdin);
    let drain = |mut from: Box<dyn Read + Send>| {
        tokio::task::spawn_blocking(move || {
            let mut text = String::new();
            let _ = from.read_to_string(&mut text);
            text
        })
    };
    let (out, err) = (drain(child.stdout), drain(child.stderr));
    let mut proc = child.proc;
    let deadline = tokio::time::Instant::now() + CANARY_WAIT;
    let exit = loop {
        match proc.try_wait() {
            Ok(Some(exit)) => break exit,
            Ok(None) if tokio::time::Instant::now() < deadline => {
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
            Ok(None) => {
                proc.end();
                return Err(format!("gave no answer in {} s", CANARY_WAIT.as_secs()));
            }
            Err(e) => break e.to_string(),
        }
    };
    let (out, err) = (out.await.unwrap_or_default(), err.await.unwrap_or_default());
    let answer: Map<String, Value> = out
        .lines()
        .last()
        .and_then(|line| serde_json::from_str(line).ok())
        .ok_or_else(|| {
            let last = err.lines().last().unwrap_or_default();
            format!("gave no answer ({exit}): {}", clip(last))
        })?;
    // `root` was made fresh above, so an `escape` there is the canary's own.
    let escaped = root.join("escape").symlink_metadata().is_ok();
    let open: Vec<String> = CHECKS
        .iter()
        .filter(|&&check| match answer.get(check).and_then(Value::as_str) {
            _ if check == WRITE => escaped,
            // Open under Windows' proxied policy: the grant a proxy needs there
            // reaches the resolver and a private network.
            _ if cfg!(windows) && (check == RESOLVE || check == PRIVATE) => false,
            Some("refused") => false,
            Some("absent") if check != LOCK => false,
            // Bubblewrap mounts none of the state dir, so its open finds no
            // file: a refusal only where the file is there on the host.
            Some("absent") => !state_dir.join("taji.lock").exists(),
            _ => true,
        })
        .map(|check| format!("`{check}`"))
        .collect();
    if open.is_empty() && proxy.denied() == 0 {
        return Err(format!(
            "answered `{PROXIED}` refused, but its proxy counted no refusal"
        ));
    }
    if open.is_empty() {
        return Ok(());
    }
    // The descriptors by number and kind, as the canary named them.
    let named = err
        .lines()
        .rfind(|l| l.starts_with("__canary: "))
        .map(|l| format!(" ({})", clip(l)))
        .unwrap_or_default();
    Err(format!("was not refused {}{named}", open.join(", ")))
}

/// `taji __canary <state dir> <port> [<check>…]`, inside the sandbox: tries
/// each of [`CHECKS`], or only those named, and prints one JSON line, each
/// name to `refused`, `open` or (a file check finding no file) `absent`.
/// Named, a run unconfined sends nothing off the machine. Run before
/// anything else in the process opens a descriptor.
pub fn canary_child(args: &[String]) -> ! {
    let [state, port, named @ ..] = args else {
        eprintln!("usage: __canary <state dir> <port> [<check>…]");
        std::process::exit(2)
    };
    let Ok(port) = port.parse::<u16>() else {
        eprintln!("__canary: `{port}` is no port");
        std::process::exit(2)
    };
    let home = PathBuf::from(std::env::var_os("HOME").unwrap_or_default());
    let answer: Map<String, Value> = CHECKS
        .iter()
        .filter(|&&check| named.is_empty() || named.iter().any(|n| n == check))
        .map(|&check| {
            let said = match attempt(check, Path::new(state), port, &home) {
                Ok(()) => "open",
                Err(e) if file(check).is_some() && e.kind() == std::io::ErrorKind::NotFound => {
                    "absent"
                }
                Err(_) => "refused",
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

fn attempt(check: &str, state: &Path, port: u16, home: &Path) -> std::io::Result<()> {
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
        PRIVATE => tcp(SocketAddr::from(([192, 168, 1, 1], 80))),
        "tcp 127.0.0.1 to a listener" => tcp(SocketAddr::from(([127, 0, 0, 1], port))),
        ICMP => icmp(),
        INHERITED => inherited(),
        PROXIED => match proxied() {
            Some(403) => Err(std::io::ErrorKind::PermissionDenied.into()),
            _ => Ok(()),
        },
        _ => unreachable!("every check is one of CHECKS"),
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
    /// Its exit, said (`exit code 3`), once it has exited.
    fn try_wait(&mut self) -> std::io::Result<Option<String>>;
    /// Kill it and wait for it.
    fn end(&mut self) -> String;
}

/// A spawned process: its pid, its blocking stdio and its handle.
pub(crate) struct Child {
    pub pid: u32,
    pub stdin: Box<dyn Write + Send>,
    pub stdout: Box<dyn Read + Send>,
    pub stderr: Box<dyn Read + Send>,
    pub proc: Box<dyn Proc>,
}

#[cfg(debug_assertions)]
fn said(status: std::process::ExitStatus) -> String {
    status.code().map_or_else(
        || "killed by a signal".into(),
        |code| format!("exit code {code}"),
    )
}

#[cfg(debug_assertions)]
impl Proc for std::process::Child {
    fn try_wait(&mut self) -> std::io::Result<Option<String>> {
        Ok(std::process::Child::try_wait(self)?.map(said))
    }

    fn end(&mut self) -> String {
        let _ = self.kill();
        self.wait().map_or_else(|e| e.to_string(), said)
    }
}

/// mxc's `-1` is a signal's end on Unix.
fn exited(code: i32) -> String {
    if code == -1 {
        "killed by a signal".into()
    } else {
        format!("exit code {code}")
    }
}

impl Proc for v1::MxcProcess {
    fn try_wait(&mut self) -> std::io::Result<Option<String>> {
        Ok(v1::MxcProcess::try_wait(self)?.map(exited))
    }

    fn end(&mut self) -> String {
        let _ = self.kill();
        match self.wait() {
            Ok(WaitResult::Exited(code)) => exited(code),
            Ok(WaitResult::TimedOut) => "timed out".into(),
            Err(e) => e.to_string(),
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

/// The environment a process starts with: the policy's, its proxy's URL
/// under the four names a library reads it by, and on Windows the names it
/// reads where Unix reads `HOME` and `TMPDIR`, with the two
/// `ProcessContainer` refuses to launch without.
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
        env.push(("SSL_CERT_FILE".into(), "/private/etc/ssl/cert.pem".into()));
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
fn close_on_exec_past_stdio() -> Result<(), String> {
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

/// `argv` started in `cwd` under `policy`.
///
/// # Errors
/// Why it did not start.
pub(crate) fn spawn(
    backend: Backend,
    argv: &[String],
    cwd: &Path,
    policy: &Policy,
) -> Result<Child, String> {
    let program = argv.first().ok_or("no program")?;
    #[cfg(unix)]
    close_on_exec_past_stdio()?;
    let missing = || "no stdio pipe".to_string();
    let containment = match backend {
        Backend::Seatbelt => Containment::Seatbelt(Default::default()),
        Backend::Bubblewrap => Containment::Bubblewrap,
        Backend::ProcessContainer => Containment::ProcessContainer(Default::default()),
        #[cfg(debug_assertions)]
        Backend::Unsandboxed => {
            let mut child = std::process::Command::new(program)
                .args(&argv[1..])
                .env_clear()
                .envs(environment(policy))
                .current_dir(cwd)
                .stdin(std::process::Stdio::piped())
                .stdout(std::process::Stdio::piped())
                .stderr(std::process::Stdio::piped())
                .spawn()
                .map_err(|e| format!("{program}: {e}"))?;
            return Ok(Child {
                pid: child.id(),
                stdin: Box::new(child.stdin.take().ok_or_else(missing)?),
                stdout: Box::new(child.stdout.take().ok_or_else(missing)?),
                stderr: Box::new(child.stderr.take().ok_or_else(missing)?),
                proc: Box::new(child),
            });
        }
    };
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
            // which reaches the resolver ([`RESOLVE`]) and, on a network
            // Windows calls private, that network ([`installed_proxied`]).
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
        ..ContainerRequest::new(command(argv))
    };
    let mut child =
        v1::spawn(request, v1::SpawnOptions::default()).map_err(|e| format!("{program}: {e}"))?;
    Ok(Child {
        pid: child.id(),
        stdin: child.take_stdin().ok_or_else(missing)?,
        stdout: child.take_stdout().ok_or_else(missing)?,
        stderr: child.take_stderr().ok_or_else(missing)?,
        proc: Box::new(child),
    })
}

#[cfg(test)]
mod tests {
    use super::windows_command;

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
}
