//! A process plugin's only way out. A plugin declaring `[grants] net.hosts`
//! runs behind its own listener on `127.0.0.1:0` ([`listen`]), the one port
//! its sandbox reaches, so the port is the plugin's identity. It serves
//! `CONNECT host:port` alone: a target no rule matches is refused unresolved,
//! as is any target on a port Taji listens on ([`never`]); a name is
//! resolved here once, every address must be public and none this
//! machine's own, and the tunnel dials those addresses, never the name
//! again, refused if it still lands on this machine; a literal reaches
//! exactly its address, a public one alone for an installed plugin, and
//! none a compiled-in venue's local order endpoint ([`venue_endpoint`]). Past 64
//! tunnels and 8 answers of `503` a connection is closed unanswered. TLS
//! passes through untouched: the plugin's library checks the vendor's
//! certificate itself. Each refusal is a 403 naming the fix and one line in
//! the plugin's log. A request that is not `CONNECT` is the `relay`'s when the
//! plugin signs in, else `403 https only`. With a relay, a `CONNECT` to the
//! listener itself is answered `200` and its next request served as if it
//! came directly; a second `CONNECT` there is `400`. The first admitted host
//! a `CONNECT` did not reach (its name resolved to nothing it may dial, or no
//! connection) is noted ([`Proxy::unreached`]), answered as any other, so a
//! `registry` run ends its tool there.

use std::collections::{BTreeSet, HashSet};
use std::io;
use std::net::{IpAddr, Ipv4Addr, SocketAddr, ToSocketAddrs};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::Semaphore;
use tokio::task::JoinSet;

use crate::process::lock;
use crate::relay::{self, Relay, Relaying};
use crate::supervise::Log;

const TUNNELS: usize = 64;
/// 503 answers at once, each waiting on a head; past them a connection is
/// closed unanswered, so idle connections cannot take the kernel's descriptors.
const ANSWERS: usize = 8;
const HEAD_MAX: usize = 8 * 1024;
/// Resolutions at once: each holds a blocking thread.
const RESOLVES: usize = 8;
/// For a request head, and for an upstream's connection.
const WAIT: Duration = Duration::from_secs(10);
/// Distinct targets a listener warns of in the kernel's log; its plugin's
/// log keeps every refusal.
const WARNED: usize = 256;

/// The id [`crate::sandbox::gate`] lists its canary's proxy under.
pub(crate) const CANARY: &str = ".canary";

/// One `net.hosts` entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Rule {
    /// A DNS name, on 443 or exactly the port of a `name:port` entry.
    Exact(String, u16),
    /// `*.<suffix>`: any name one level or more under it, on its port as `Exact`.
    Suffix(String, u16),
    /// `ip:port`, the only way to reach loopback or private space, which a
    /// dev plugin's alone may name ([`Hosts::installed`]), and a written
    /// one's loopback in a debug build (`Kind::Written`).
    Literal(SocketAddr),
}

/// A plugin's `net.hosts`, parsed.
#[derive(Debug, Default)]
pub struct Hosts(Vec<Rule>);

static NEVER: Mutex<BTreeSet<u16>> = Mutex::new(BTreeSet::new());

/// A port no CONNECT reaches, whatever a manifest declares: the kernel names
/// the wire's at boot and each sign-in callback's as it binds, `listen` its
/// own. The set never shrinks: a freed port stays barred.
pub fn never(port: u16) {
    lock(&NEVER).insert(port);
}

pub(crate) fn barred(port: u16) -> bool {
    lock(&NEVER).contains(&port)
}

static VENUES: Mutex<Vec<(SocketAddr, String)>> = Mutex::new(Vec::new());

/// Where a compiled-in `venue` takes orders on this machine with no credential
/// of its own: no CONNECT reaches it, whatever a manifest declares. The kernel
/// names each venue's defaults at boot and each Gateway a link sealed once the
/// vault opens; the set never shrinks.
pub fn venue_endpoint(addr: SocketAddr, venue: &str) {
    let mut venues = lock(&VENUES);
    if !venues.iter().any(|(at, id)| *at == addr && id == venue) {
        venues.push((addr, venue.to_string()));
    }
}

/// The venue whose endpoint a dial to `to` lands on.
#[must_use]
pub fn venue_at(to: SocketAddr) -> Option<String> {
    let venues = lock(&VENUES);
    let hit = venues.iter().find(|(endpoint, _)| reaches(to, *endpoint));
    hit.map(|(_, venue)| venue.clone())
}

/// Whether a dial to `to` lands on a listener at `endpoint`: the same port,
/// and the same address (a v4-mapped one as its IPv4) or both loopback or
/// unspecified, any of which reaches a listener on all of this machine's.
#[must_use]
pub fn reaches(to: SocketAddr, endpoint: SocketAddr) -> bool {
    let (a, b) = (to.ip().to_canonical(), endpoint.ip().to_canonical());
    let here = |ip: IpAddr| ip.is_loopback() || ip.is_unspecified();
    to.port() == endpoint.port() && (a == b || here(a) && here(b))
}

/// A DNS name of two labels or more, each of `a-z`, `0-9` and `-`, the last
/// not all digits (so `127.1` and `0x7f000001` are never names).
fn is_name(s: &str) -> bool {
    let labels: Vec<&str> = s.split('.').collect();
    s.len() <= 253
        && labels.len() >= 2
        && labels.iter().all(|l| {
            (1..=63).contains(&l.len())
                && !l.starts_with('-')
                && !l.ends_with('-')
                && l.bytes()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-')
        })
        && !labels
            .last()
            .is_some_and(|l| l.bytes().all(|c| c.is_ascii_digit()))
}

/// A declared port: digits only, no sign or leading zero, 1 to 65535.
fn port_of(text: &str) -> Option<u16> {
    let digits = text.bytes().all(|c| c.is_ascii_digit()) && !text.starts_with('0');
    text.parse().ok().filter(|_| digits)
}

impl Hosts {
    /// Each entry a DNS name (port 443), `name:port`, `*.suffix` (never bare
    /// `*`) or an `ip:port` literal (`[addr]:port` for IPv6); `localhost` and
    /// a port Taji listens on refused.
    ///
    /// # Errors
    /// `net.hosts under [grants] in taji-plugin.toml: "<entry>" <why>`, for the first that is none of these.
    pub fn parse(decl: &[String]) -> Result<Self, String> {
        Self::under(decl, "net.hosts under [grants]")
    }

    /// [`Hosts::parse`] for an installed plugin: an `ip:port` literal must be
    /// public, so it reaches no listener on this machine or its network (a
    /// broker's local gateway takes orders unauthenticated).
    ///
    /// # Errors
    /// [`Hosts::parse`]'s, and `net.hosts under [grants] in taji-plugin.toml:
    /// "<entry>" is a loopback or private address ...`.
    pub fn installed(decl: &[String]) -> Result<Self, String> {
        public_only(decl, "net.hosts under [grants]")?;
        Self::parse(decl)
    }

    /// [`Hosts::sign_in`] for an installed plugin: no literal at all, as
    /// [`Hosts::installed`] refuses a private one and `sign_in` a public one.
    ///
    /// # Errors
    /// [`Hosts::sign_in`]'s, and `hosts under [sign_in] in taji-plugin.toml:
    /// "<entry>" is a loopback or private address ...`.
    pub fn installed_sign_in(decl: &[String]) -> Result<Self, String> {
        public_only(decl, "hosts under [sign_in]")?;
        Self::sign_in(decl)
    }

    /// `[sign_in] hosts`, held to [`Hosts::parse`]'s rules.
    ///
    /// # Errors
    /// `hosts under [sign_in] in taji-plugin.toml: "<entry>" <why>`. An `ip:port`
    /// literal must not be public: the relay reaches a literal over plain
    /// `http`/`ws`, so a token swapped in would cross the internet in cleartext.
    pub fn sign_in(decl: &[String]) -> Result<Self, String> {
        let table = "hosts under [sign_in]";
        if let Some(d) = decl
            .iter()
            .find(|d| d.parse::<SocketAddr>().is_ok_and(|a| public(a.ip())))
        {
            return Err(format!(
                "{table} in taji-plugin.toml: \"{d}\" is a public IP literal, which the relay would reach without TLS: declare a DNS name"
            ));
        }
        Self::under(decl, table)
    }

    fn under(decl: &[String], table: &str) -> Result<Self, String> {
        let bad = |d: &str, why: &str| Err(format!("{table} in taji-plugin.toml: \"{d}\" {why}"));
        let mut rules = Vec::new();
        for d in decl {
            let literal = d.parse::<SocketAddr>().ok();
            let (name, port) = match d.rsplit_once(':') {
                Some((name, port)) if literal.is_some() || !name.contains(':') => {
                    match port_of(port) {
                        Some(p) => (name.to_ascii_lowercase(), p),
                        None => return bad(d, "has a port that is not 1 to 65535"),
                    }
                }
                _ => (d.to_ascii_lowercase(), 443),
            };
            let rule = if let Some(addr) = literal {
                if barred(addr.port()) {
                    return bad(d, "is a port Taji itself listens on");
                }
                Rule::Literal(addr)
            } else if d.parse::<IpAddr>().is_ok() {
                return bad(d, "is an IP literal without a port: write \"ip:port\"");
            } else if name == "localhost" || name.ends_with(".localhost") {
                return bad(d, "is never a host: declare \"127.0.0.1:<port>\"");
            } else if let Some(suffix) = name.strip_prefix("*.") {
                if !is_name(suffix) {
                    return bad(d, "is not `*.` and a name of two labels or more");
                }
                Rule::Suffix(suffix.to_string(), port)
            } else if is_name(&name) {
                Rule::Exact(name, port)
            } else {
                return bad(
                    d,
                    "is neither a DNS name, `*.` and a name, nor an \"ip:port\" literal",
                );
            };
            rules.push(rule);
        }
        Ok(Self(rules))
    }

    /// The rule a CONNECT target matches: an IP only by a literal to exactly
    /// it, a name by an exact or suffix rule on its port.
    pub(crate) fn allows(&self, host: &str, port: u16) -> Option<&Rule> {
        let bare = host
            .strip_prefix('[')
            .and_then(|h| h.strip_suffix(']'))
            .unwrap_or(host);
        if let Ok(ip) = bare.parse::<IpAddr>() {
            let to = Rule::Literal(SocketAddr::new(ip, port));
            return self.0.iter().find(|r| **r == to);
        }
        let name = host.strip_suffix('.').unwrap_or(host).to_ascii_lowercase();
        if !is_name(&name) {
            return None;
        }
        self.0.iter().find(|r| match r {
            Rule::Exact(n, p) => *n == name && *p == port,
            Rule::Suffix(s, p) => {
                *p == port
                    && name
                        .strip_suffix(s.as_str())
                        .is_some_and(|head| head.ends_with('.'))
            }
            Rule::Literal(_) => false,
        })
    }
}

/// `table`'s first `ip:port` literal that is not public, refused.
fn public_only(decl: &[String], table: &str) -> Result<(), String> {
    match (decl.iter()).find(|d| d.parse::<SocketAddr>().is_ok_and(|a| !public(a.ip()))) {
        Some(d) => Err(format!(
            "{table} in taji-plugin.toml: \"{d}\" is a loopback or private address, which only a plugin under TAJI_PLUGINS reaches"
        )),
        None => Ok(()),
    }
}

/// Why `plugin` may not reach `host:port`: the `net.hosts` line to add.
fn undeclared(plugin: &str, host: &str, port: u16) -> String {
    let bare = host.strip_prefix('[').unwrap_or(host);
    let line = if port == 443 && bare.parse::<IpAddr>().is_err() {
        host.to_string()
    } else {
        format!("{host}:{port}")
    };
    format!("plugin {plugin}: add \"{line}\" to net.hosts under [grants] in taji-plugin.toml")
}

/// Global unicast: IPv4 not loopback, RFC 1918, link-local, CGNAT, multicast,
/// unspecified, documentation, benchmarking (198.18.0.0/15), IETF protocol
/// assignments (192.0.0.0/24) or reserved. IPv6 is an allowlist, `2000::/3`
/// less `2001::/23` (Teredo, benchmarking, ORCHID, protocol assignments),
/// `2001:db8::/32` and `3fff::/20` (documentation); NAT64 (`64:ff9b::/96`) and
/// 6to4 (`2002::/16`) are judged by the IPv4 they embed.
fn public(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            let [a, b, c, _] = v4.octets();
            !(v4.is_loopback()
                || v4.is_private()
                || v4.is_link_local()
                || v4.is_unspecified()
                || v4.is_multicast()
                || v4.is_broadcast()
                || v4.is_documentation()
                || a == 0
                || a >= 240
                || (a == 100 && (64..128).contains(&b))
                || (a == 198 && (b == 18 || b == 19))
                || (a == 192 && b == 0 && c == 0))
        }
        IpAddr::V6(v6) => {
            let s = v6.segments();
            let o = v6.octets();
            let embedded = |at: usize| {
                public(IpAddr::V4(Ipv4Addr::new(
                    o[at],
                    o[at + 1],
                    o[at + 2],
                    o[at + 3],
                )))
            };
            if s[..6] == [0x64, 0xff9b, 0, 0, 0, 0] {
                return embedded(12);
            }
            if s[0] == 0x2002 {
                return embedded(2);
            }
            (s[0] & 0xe000) == 0x2000
                && (s[0] != 0x2001 || s[1] >= 0x0200)
                && !(s[0] == 0x2001 && s[1] == 0x0db8)
                && (s[0] & 0xfff0) != 0x3ff0
        }
    }
}

/// Whether `ip` is this machine's own: it can bind it. A global address of
/// this machine passes `public`.
fn own(ip: IpAddr) -> bool {
    std::net::UdpSocket::bind((ip, 0)).is_ok()
}

/// Every address `host` resolved to must be public and none this machine's
/// own: one that is not refuses all.
fn vet(host: &str, addrs: &[SocketAddr]) -> Result<(), String> {
    if let Some(a) = addrs.iter().find(|a| own(a.ip())) {
        return Err(format!(
            "\"{host}\" resolved to {}, this machine's own address: declare \"ip:port\" to reach a listener here",
            a.ip()
        ));
    }
    match addrs.iter().find(|a| !public(a.ip())) {
        Some(a) => Err(format!(
            "\"{host}\" resolved to {}, which is not public: declare \"ip:port\" to reach it",
            a.ip()
        )),
        None if addrs.is_empty() => Err(format!("\"{host}\" resolved to no address")),
        None => Ok(()),
    }
}

/// The first admitted host a CONNECT did not reach, and the proxy's sentence why.
type Unreached = Arc<OnceLock<(String, String)>>;

/// A running listener; dropping it closes the listener and its tunnels.
pub(crate) struct Proxy {
    pub addr: SocketAddr,
    task: tokio::task::JoinHandle<()>,
    denied: Arc<AtomicU64>,
    unreached: Unreached,
}

impl Drop for Proxy {
    fn drop(&mut self) {
        self.task.abort();
    }
}

impl Proxy {
    /// The CONNECTs and requests it refused with a 403.
    pub(crate) fn denied(&self) -> u64 {
        self.denied.load(Ordering::Relaxed)
    }

    /// The first admitted host it could not resolve, whose addresses it
    /// refused, or which it could not connect to, with its sentence; its
    /// answer to the client is unchanged by the note.
    pub(crate) fn unreached(&self) -> Option<(String, String)> {
        self.unreached.get().cloned()
    }
}

/// A name's addresses: the system's resolver, a fake in tests.
pub type Resolve = fn(&str, u16) -> io::Result<Vec<SocketAddr>>;

/// The system's resolver.
///
/// # Errors
/// Its own, for a name it cannot resolve.
pub fn system(host: &str, port: u16) -> io::Result<Vec<SocketAddr>> {
    (host, port).to_socket_addrs().map(Iterator::collect)
}

pub(crate) struct Ctx {
    pub(crate) plugin: Arc<str>,
    hosts: Hosts,
    log: Arc<Log>,
    denied: Arc<AtomicU64>,
    unreached: Unreached,
    warned: Mutex<HashSet<String>>,
    pub(crate) resolve: Resolve,
    pub(crate) resolves: Arc<Semaphore>,
    /// The listener's own address, which a relay request in absolute form names.
    addr: SocketAddr,
    relay: Option<Relaying>,
}

/// `host`'s addresses, resolved once with at most [`RESOLVES`] at a time,
/// each public.
pub(crate) async fn lookup(
    resolve: Resolve,
    resolves: &Arc<Semaphore>,
    host: &str,
    port: u16,
) -> Result<Vec<SocketAddr>, String> {
    // Moved into the blocking call, so a caller that gives up on a stuck
    // resolve does not free its slot while its thread still waits.
    let resolving = resolves
        .clone()
        .acquire_owned()
        .await
        .map_err(|e| format!("\"{host}\": {e}"))?;
    let name = host.to_string();
    let resolved = tokio::task::spawn_blocking(move || {
        let _resolving = resolving;
        resolve(&name, port)
    })
    .await
    .map_err(|e| format!("\"{host}\": {e}"))?
    .map_err(|e| format!("\"{host}\" did not resolve: {e}"))?;
    vet(host, &resolved)?;
    Ok(resolved)
}

impl Ctx {
    pub(crate) fn refuse(&self, what: &str, target: &str, why: &str) {
        self.denied.fetch_add(1, Ordering::Relaxed);
        self.log.line(&format!("refused {what}: {why}"));
        let mut warned = lock(&self.warned);
        if warned.len() < WARNED && warned.insert(target.to_string()) {
            // The canary's refusals are its checks passing.
            let level = if &*self.plugin == CANARY {
                log::Level::Debug
            } else {
                log::Level::Warn
            };
            log::log!(level, "plugin {}: refused {what}: {why}", self.plugin);
        }
    }

    fn unreached(&self, host: &str, why: &str) {
        let _ = self.unreached.set((host.to_string(), why.to_string()));
    }

    /// The addresses `host:port` may be dialled at, and whether a name (not a
    /// literal) chose them, or why not; an admitted name that resolves to none
    /// it may dial is noted [`Proxy::unreached`].
    async fn decide(&self, host: &str, port: u16) -> Result<(Vec<SocketAddr>, bool), String> {
        let id = &self.plugin;
        let Some(rule) = self.hosts.allows(host, port) else {
            return Err(undeclared(id, host, port));
        };
        if barred(port) {
            return Err(format!(
                "plugin {id}: port {port} is Taji's own and never reachable from a plugin"
            ));
        }
        if let Rule::Literal(addr) = rule {
            if let Some(venue) = venue_at(*addr) {
                return Err(format!(
                    "plugin {id}: {addr} is where the venue {venue} takes orders, which no plugin reaches"
                ));
            }
            return Ok((vec![*addr], false));
        }
        let addrs = lookup(self.resolve, &self.resolves, host, port).await;
        Ok((addrs.inspect_err(|why| self.unreached(host, why))?, true))
    }

    /// The upstream at `addrs`: `Err((true, why))` a refusal, `Err((false,
    /// why))` one that did not connect. A name whose tunnel lands on this
    /// machine (its peer address its own: a global address of this machine
    /// passes `public`) is refused; a literal is the declared way to a local listener.
    pub(crate) async fn dial(
        &self,
        host: &str,
        port: u16,
        addrs: &[SocketAddr],
        named: bool,
    ) -> Result<TcpStream, (bool, String)> {
        let failed = |e: io::Error| (false, format!("{host}:{port}: {e}"));
        let upstream = TcpStream::connect(addrs).await.map_err(failed)?;
        let peer = upstream.peer_addr().map_err(failed)?.ip();
        if named && peer == upstream.local_addr().map_err(failed)?.ip() {
            return Err((
                true,
                format!(
                    "plugin {}: \"{host}\" reached {peer}, this machine's own address: declare \"ip:port\" to reach a listener here",
                    self.plugin
                ),
            ));
        }
        Ok(upstream)
    }
}

/// `plugin`'s listener on 127.0.0.1:0, its port added to [`never`]: `CONNECT
/// host:port` to `hosts`, the `relay`'s routes when it has one, anything else
/// `403 https only`.
///
/// # Errors
/// When the listener cannot bind.
pub(crate) async fn listen(
    plugin: Arc<str>,
    hosts: Hosts,
    relay: Option<Arc<Relay>>,
    log: Arc<Log>,
) -> io::Result<Proxy> {
    bind(plugin, hosts, relay, log, system).await
}

/// [`listen`] on `resolve`.
pub(crate) async fn bind(
    plugin: Arc<str>,
    hosts: Hosts,
    relay: Option<Arc<Relay>>,
    log: Arc<Log>,
    resolve: Resolve,
) -> io::Result<Proxy> {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await?;
    let addr = listener.local_addr()?;
    never(addr.port());
    let denied = Arc::new(AtomicU64::new(0));
    let unreached = Unreached::default();
    let resolves = Arc::new(Semaphore::new(RESOLVES));
    let relay = relay
        .map(|r| Relaying::new(r, resolve, resolves.clone()))
        .transpose()?;
    let ctx = Arc::new(Ctx {
        plugin,
        hosts,
        log,
        denied: denied.clone(),
        unreached: unreached.clone(),
        warned: Mutex::default(),
        resolve,
        resolves,
        addr,
        relay,
    });
    let task = tokio::spawn(accept(listener, ctx));
    Ok(Proxy {
        addr,
        task,
        denied,
        unreached,
    })
}

async fn accept(listener: TcpListener, ctx: Arc<Ctx>) {
    let permits = Arc::new(Semaphore::new(TUNNELS));
    let answers = Arc::new(Semaphore::new(ANSWERS));
    // Owned by this task, so aborting it drops every tunnel with it.
    let mut tunnels = JoinSet::new();
    loop {
        tokio::select! {
            accepted = listener.accept() => {
                let Ok((mut client, _)) = accepted else {
                    // Out of descriptors, most likely: let some close.
                    tokio::time::sleep(Duration::from_millis(50)).await;
                    continue;
                };
                if let Ok(permit) = permits.clone().try_acquire_owned() {
                    let ctx = ctx.clone();
                    tunnels.spawn(async move {
                        serve(client, &ctx).await;
                        drop(permit);
                    });
                } else if let Ok(permit) = answers.clone().try_acquire_owned() {
                    tunnels.spawn(async move {
                        // Read first: a close on an unread request resets it, losing the answer.
                        let _ = tokio::time::timeout(WAIT, read_head(&mut client, Vec::new())).await;
                        let _ = respond(&mut client, "503 Service Unavailable", "64 tunnels at once").await;
                        drop(permit);
                    });
                }
            }
            Some(_) = tunnels.join_next(), if !tunnels.is_empty() => {}
        }
    }
}

async fn respond(client: &mut TcpStream, status: &str, body: &str) -> io::Result<()> {
    let msg = format!(
        "HTTP/1.1 {status}\r\nContent-Type: text/plain\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}\n",
        body.len() + 1
    );
    client.write_all(msg.as_bytes()).await
}

/// The request head through its blank line, and any bytes read after it;
/// `buf` holds what was read before.
async fn read_head(client: &mut TcpStream, mut buf: Vec<u8>) -> Option<(String, Vec<u8>)> {
    let mut chunk = [0u8; 1024];
    loop {
        if let Some(end) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            if end + 4 > HEAD_MAX {
                return None;
            }
            let rest = buf.split_off(end + 4);
            return String::from_utf8(buf).ok().map(|head| (head, rest));
        }
        if buf.len() > HEAD_MAX {
            return None;
        }
        let n = client.read(&mut chunk).await.ok()?;
        if n == 0 {
            return None;
        }
        buf.extend_from_slice(&chunk[..n]);
    }
}

/// `host:port`, the host bare or a bracketed IPv6.
pub(crate) fn split_target(target: &str) -> Option<(&str, u16)> {
    let (host, port) = target.rsplit_once(':')?;
    let port = port.parse().ok().filter(|p| *p != 0)?;
    (!host.is_empty()).then_some((host, port))
}

/// Whether `authority`, an IP literal and a port, names the `listener`: by
/// the port, since a sandbox names the host's loopback its own way
/// (bubblewrap: `10.0.2.2`).
pub(crate) fn names_listener(authority: &str, listener: SocketAddr) -> bool {
    authority
        .parse::<SocketAddr>()
        .is_ok_and(|a| a.port() == listener.port())
}

/// The next request head, else a `400` answered.
async fn head_of(client: &mut TcpStream, read: Vec<u8>) -> Option<(String, Vec<u8>)> {
    let head = (tokio::time::timeout(WAIT, read_head(client, read)).await).unwrap_or_default();
    if head.is_none() {
        let why = "a request head of at most 8 KiB, sent within 10 s";
        let _ = respond(client, "400 Bad Request", why).await;
    }
    head
}

async fn serve(mut client: TcpStream, ctx: &Ctx) {
    let Some((mut head, mut rest)) = head_of(&mut client, Vec::new()).await else {
        return;
    };
    // A client that sends every request through its proxy reaches the relay so.
    let own = head
        .strip_prefix("CONNECT ")
        .and_then(|h| h.split(' ').next())
        .is_some_and(|target| names_listener(target, ctx.addr));
    if ctx.relay.is_some() && own {
        let established = b"HTTP/1.1 200 Connection Established\r\n\r\n";
        if client.write_all(established).await.is_err() {
            return;
        }
        let Some(next) = head_of(&mut client, rest).await else {
            return;
        };
        (head, rest) = next;
        if head.starts_with("CONNECT ") {
            let why = "one CONNECT, then a relay request";
            let _ = respond(&mut client, "400 Bad Request", why).await;
            return;
        }
    }
    // Escaped once: the target is the plugin's text, and reaches the kernel's log.
    let line: String = head
        .lines()
        .next()
        .unwrap_or_default()
        .escape_debug()
        .collect();
    let mut words = line.split(' ');
    let (method, target) = (
        words.next().unwrap_or_default(),
        words.next().unwrap_or_default(),
    );
    let what = format!("{method} {target}");
    if method != "CONNECT" {
        let raw = head.split(' ').nth(1).unwrap_or_default();
        if let Some(relaying) = &ctx.relay
            && let Some(route) = relay::route(raw, ctx.addr)
        {
            relay::serve(client, &head, rest, route, (&what, target), ctx, relaying).await;
            return;
        }
        let why = format!(
            "https only: plugin {} reaches its hosts through CONNECT; plain HTTP never leaves",
            ctx.plugin
        );
        ctx.refuse(&what, target, &why);
        let _ = respond(&mut client, "403 Forbidden", &why).await;
        return;
    }
    let Some((host, port)) = split_target(target) else {
        let _ = respond(&mut client, "400 Bad Request", "CONNECT host:port").await;
        return;
    };
    // Past `decide`, the host was admitted: a failure is noted as unreached.
    let upstream = tokio::time::timeout(WAIT, async {
        let (addrs, named) = ctx.decide(host, port).await.map_err(|why| (true, why))?;
        let dialled = ctx.dial(host, port, &addrs, named).await;
        dialled.inspect_err(|(_, why)| ctx.unreached(host, why))
    })
    .await
    .unwrap_or_else(|_| {
        let why = format!("{host}:{port}: no connection in 10 s");
        ctx.unreached(host, &why);
        Err((false, why))
    });
    let mut upstream = match upstream {
        Ok(upstream) => upstream,
        Err((true, why)) => {
            ctx.refuse(&what, target, &why);
            let _ = respond(&mut client, "403 Forbidden", &why).await;
            return;
        }
        Err((false, why)) => {
            let _ = respond(&mut client, "502 Bad Gateway", &why).await;
            return;
        }
    };
    if client
        .write_all(b"HTTP/1.1 200 Connection Established\r\n\r\n")
        .await
        .is_err()
        || upstream.write_all(&rest).await.is_err()
    {
        return;
    }
    // No idle cut: a quiet websocket or a pooled connection stays up.
    let _ = tokio::io::copy_bidirectional(&mut client, &mut upstream).await;
}

#[cfg(test)]
pub(crate) mod tests {
    use std::sync::{Condvar, PoisonError};

    use super::*;

    fn hosts(decl: &[&str]) -> Result<Hosts, String> {
        Hosts::parse(&decl.iter().map(|d| (*d).to_string()).collect::<Vec<_>>())
    }

    pub(crate) fn ctx(home: &std::path::Path, decl: &[&str], resolve: Resolve) -> Ctx {
        Ctx {
            plugin: "p".into(),
            hosts: hosts(decl).unwrap(),
            log: Arc::new(Log::new(home.join("log"))),
            denied: Arc::default(),
            unreached: Unreached::default(),
            warned: Mutex::default(),
            resolve,
            resolves: Arc::new(Semaphore::new(RESOLVES)),
            addr: (Ipv4Addr::LOCALHOST, 0).into(),
            relay: None,
        }
    }

    fn block_on<T>(test: impl Future<Output = T>) -> T {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(test)
    }

    pub(crate) fn asked(_: &str, _: u16) -> io::Result<Vec<SocketAddr>> {
        Err(io::Error::other("the resolver was asked"))
    }

    /// Every record logged in this process while a test holds it: `log` has no scoped sink.
    fn logged() -> &'static Mutex<Vec<(log::Level, String)>> {
        struct Capture;
        static LINES: Mutex<Vec<(log::Level, String)>> = Mutex::new(Vec::new());
        impl log::Log for Capture {
            fn enabled(&self, _: &log::Metadata) -> bool {
                true
            }
            fn log(&self, record: &log::Record) {
                lock(&LINES).push((record.level(), record.args().to_string()));
            }
            fn flush(&self) {}
        }
        if log::set_logger(&Capture).is_ok() {
            log::set_max_level(log::LevelFilter::Debug);
        }
        &LINES
    }

    /// The sandbox canary's refusals are its checks passing, so a boot does not warn of them.
    #[test]
    fn the_canarys_refusal_is_not_a_warning() {
        let lines = logged();
        let home = tempfile::tempdir().unwrap();
        let mut canary = ctx(home.path(), &[], asked);
        canary.plugin = CANARY.into();
        canary.refuse("dial", "canary.example.com:443", "the canary's check");
        let plugin = ctx(home.path(), &[], asked);
        plugin.refuse("dial", "plugin.example.com:443", "a plugin's dial");
        let lines = lock(lines).clone();
        let level = |text: &str| {
            lines
                .iter()
                .find(|(_, l)| l.contains(text))
                .map(|(l, _)| *l)
        };
        assert_eq!(level("the canary's check"), Some(log::Level::Debug));
        assert_eq!(level("a plugin's dial"), Some(log::Level::Warn));
    }

    #[test]
    fn a_name_reaches_neither_a_taji_port_nor_this_machine() {
        let home = tempfile::tempdir().unwrap();
        // Bound and never closed, so no other test's listener takes the barred port.
        let taji = std::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = taji.local_addr().unwrap().port();
        std::mem::forget(taji);
        never(port);
        let named = format!("feed.example.com:{port}");
        let ctx = ctx(home.path(), &[&named], asked);
        assert_eq!(
            block_on(ctx.decide("feed.example.com", port)),
            Err(format!(
                "plugin p: port {port} is Taji's own and never reachable from a plugin"
            )),
            "refused before the name is resolved"
        );
        let local = std::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let addr = local.local_addr().unwrap();
        block_on(async {
            let refused = ctx
                .dial("feed.example.com", addr.port(), &[addr], true)
                .await;
            assert_eq!(
                refused.err(),
                Some((
                    true,
                    "plugin p: \"feed.example.com\" reached 127.0.0.1, this machine's own address: declare \"ip:port\" to reach a listener here".to_string()
                ))
            );
            let literal = ctx.dial("127.0.0.1", addr.port(), &[addr], false).await;
            assert!(
                literal.is_ok(),
                "a declared literal reaches it: {:?}",
                literal.err()
            );
        });
    }

    #[test]
    fn a_loopback_or_private_literal_is_a_dev_plugins_alone() {
        for d in [
            "127.0.0.1:4002",
            "10.0.0.5:4002",
            "[::1]:4002",
            "192.168.1.2:7497",
            "[fd00::1]:4002",
            "169.254.0.1:80",
        ] {
            let decl = [d.to_string()];
            assert!(Hosts::parse(&decl).is_ok(), "{d}: a dev plugin's");
            assert_eq!(
                Hosts::installed(&decl).err(),
                Some(format!(
                    "net.hosts under [grants] in taji-plugin.toml: \"{d}\" is a loopback or private address, which only a plugin under TAJI_PLUGINS reaches"
                )),
            );
        }
        let public = ["8.8.8.8:443".to_string(), "api.example.com".to_string()];
        assert!(Hosts::installed(&public).is_ok());
        let localhost = ["localhost:4002".to_string()];
        assert!(Hosts::parse(&localhost).is_err() && Hosts::installed(&localhost).is_err());
    }

    #[test]
    fn a_venue_endpoint_is_refused_on_its_port_by_any_local_address() {
        let home = tempfile::tempdir().unwrap();
        venue_endpoint((Ipv4Addr::LOCALHOST, 4001).into(), "ibkr");
        let refused = [
            ("127.0.0.1", "127.0.0.1:4001"),
            ("[::1]", "[::1]:4001"),
            ("[::ffff:127.0.0.1]", "[::ffff:127.0.0.1]:4001"),
            ("0.0.0.0", "0.0.0.0:4001"),
        ];
        let decl: Vec<&str> = (refused.iter().map(|(_, d)| *d))
            .chain(["127.0.0.1:4003", "10.0.0.5:4001"])
            .collect();
        let ctx = ctx(home.path(), &decl, asked);
        for (host, at) in refused {
            assert_eq!(
                block_on(ctx.decide(host, 4001)),
                Err(format!(
                    "plugin p: {at} is where the venue ibkr takes orders, which no plugin reaches"
                )),
            );
        }
        let to = |at: &str| Ok((vec![at.parse().unwrap()], false));
        assert_eq!(
            block_on(ctx.decide("127.0.0.1", 4003)),
            to("127.0.0.1:4003")
        );
        assert_eq!(block_on(ctx.decide("10.0.0.5", 4001)), to("10.0.0.5:4001"));
    }

    static STARTED: (Mutex<u64>, Condvar) = (Mutex::new(0), Condvar::new());
    static OPEN: (Mutex<bool>, Condvar) = (Mutex::new(false), Condvar::new());

    /// A name whose server never answers, until [`OPEN`].
    fn stuck(_: &str, _: u16) -> io::Result<Vec<SocketAddr>> {
        *lock(&STARTED.0) += 1;
        STARTED.1.notify_all();
        let (open, wake) = &OPEN;
        let mut open = lock(open);
        while !*open {
            open = wake.wait(open).unwrap_or_else(PoisonError::into_inner);
        }
        Ok(Vec::new())
    }

    #[test]
    fn a_resolve_its_caller_gave_up_on_still_holds_its_slot() {
        let home = tempfile::tempdir().unwrap();
        let ctx = ctx(home.path(), &["slow.example.com"], stuck);
        const HANG: Duration = Duration::from_secs(60);
        let cap = u64::try_from(RESOLVES).unwrap();
        block_on(async {
            for _ in 0..RESOLVES {
                let decided = tokio::time::timeout(
                    Duration::from_millis(50),
                    ctx.decide("slow.example.com", 443),
                );
                assert!(decided.await.is_err(), "the resolver is stuck");
            }
            // The resolves run on blocking threads, so this one may wait.
            let (all, _) = STARTED
                .1
                .wait_timeout_while(lock(&STARTED.0), HANG, |n| *n < cap)
                .unwrap_or_else(PoisonError::into_inner);
            drop(all);
            let ninth = tokio::time::timeout(
                Duration::from_millis(300),
                ctx.decide("slow.example.com", 443),
            )
            .await;
            let started = *lock(&STARTED.0);
            // Freed before any assertion, so a failure ends rather than waits on stuck threads.
            *lock(&OPEN.0) = true;
            OPEN.1.notify_all();
            assert!(ninth.is_err(), "the ninth waits for a slot");
            assert_eq!(started, cap, "no ninth blocking call");
            assert_eq!(
                ctx.decide("slow.example.com", 443).await,
                Err("\"slow.example.com\" resolved to no address".into())
            );
        });
    }

    #[test]
    fn names_suffixes_and_literals_parse_and_everything_else_is_refused_naming_the_line() {
        never(7790);
        let h = hosts(&[
            "Query1.Finance.example.com",
            "*.vendor.example",
            "127.0.0.1:4001",
            "[::1]:4002",
        ])
        .unwrap();
        assert_eq!(
            h.allows("query1.finance.example.com", 443),
            Some(&Rule::Exact("query1.finance.example.com".into(), 443))
        );
        assert_eq!(
            h.allows("data.vendor.example", 443),
            Some(&Rule::Suffix("vendor.example".into(), 443))
        );
        assert_eq!(
            h.allows("127.0.0.1", 4001),
            Some(&Rule::Literal("127.0.0.1:4001".parse().unwrap()))
        );
        assert!(h.allows("[::1]", 4002).is_some());
        for (decl, why) in [
            ("*", "neither a DNS name"),
            ("*.com", "two labels or more"),
            ("localhost", "never a host"),
            ("api.localhost", "never a host"),
            ("localhost:9000", "never a host"),
            ("127.0.0.1", "without a port"),
            ("::1", "without a port"),
            ("127.0.0.1:7790", "Taji itself listens on"),
            ("127.0.0.1:0", "not 1 to 65535"),
            ("1.2.3.4:+443", "not 1 to 65535"),
            ("1.2.3.4:0443", "not 1 to 65535"),
            ("127.1", "neither a DNS name"),
            ("0x7f000001", "neither a DNS name"),
            ("exa mple.com", "neither a DNS name"),
            ("feed.example.com:0", "not 1 to 65535"),
            ("feed.example.com:http", "not 1 to 65535"),
            ("feed.example.com:65536", "not 1 to 65535"),
            ("feed.example.com:", "not 1 to 65535"),
        ] {
            let e = hosts(&["data.example.com", decl]).unwrap_err();
            assert!(
                e.starts_with(&format!(
                    "net.hosts under [grants] in taji-plugin.toml: \"{decl}\""
                )) && e.contains(why),
                "{decl}: {e}"
            );
        }
        assert_eq!(hosts(&[]).unwrap().0, []);
    }

    #[test]
    fn a_sign_in_host_may_not_be_a_public_ip_literal() {
        let sign_in =
            |d: &[&str]| Hosts::sign_in(&d.iter().map(|d| (*d).to_string()).collect::<Vec<_>>());
        for d in ["1.1.1.1:8080", "[2606:4700::1111]:8080"] {
            let e = sign_in(&["auth.vendor.example", d]).unwrap_err();
            assert!(
                e.starts_with(&format!(
                    "hosts under [sign_in] in taji-plugin.toml: \"{d}\" is a public IP literal"
                )),
                "{d}: {e}"
            );
        }
        assert!(
            sign_in(&[
                "auth.vendor.example",
                "127.0.0.1:8080",
                "[::1]:8081",
                "10.0.0.5:9"
            ])
            .is_ok()
        );
        assert!(
            hosts(&["1.1.1.1:8080"]).is_ok(),
            "net.hosts still takes a public literal"
        );
    }

    #[test]
    fn a_target_matches_only_its_rule_and_port() {
        let h = hosts(&[
            "feed.vendor.example:9000",
            "*.ws.vendor.example:8443",
            "api.vendor.example",
            "127.0.0.1:8080",
        ])
        .unwrap();
        assert!(h.allows("feed.vendor.example", 9000).is_some());
        assert!(
            h.allows("feed.vendor.example", 443).is_none(),
            "not 443 too"
        );
        assert!(h.allows("a.ws.vendor.example", 8443).is_some());
        assert!(h.allows("a.b.ws.vendor.example", 8443).is_some());
        assert!(
            h.allows("ws.vendor.example", 8443).is_none(),
            "a suffix is one level or more"
        );
        assert!(h.allows("evilws.vendor.example", 8443).is_none());
        assert!(h.allows("API.vendor.example.", 443).is_some());
        assert!(
            h.allows("api.vendor.example", 9000).is_none(),
            "a bare name is 443 only"
        );
        for host in [
            "127.1",
            "0x7f000001",
            "2130706433",
            "[::ffff:127.0.0.1]",
            "0.0.0.0",
            "[::1]",
            "localhost",
        ] {
            assert_eq!(h.allows(host, 8080), None, "{host}");
        }
        assert!(h.allows("127.0.0.1", 8080).is_some());
        assert_eq!(
            undeclared("p", "api.vendor.example", 9000),
            "plugin p: add \"api.vendor.example:9000\" to net.hosts under [grants] in taji-plugin.toml"
        );
        assert!(undeclared("p", "example.com", 443).contains("add \"example.com\" to"));
        assert!(undeclared("p", "1.1.1.1", 443).contains("\"1.1.1.1:443\""));
    }

    #[test]
    fn private_loopback_and_mapped_addresses_are_not_public() {
        for ip in [
            "127.0.0.1",
            "10.0.0.1",
            "172.16.0.1",
            "192.168.1.1",
            "169.254.169.254",
            "100.64.0.1",
            "0.1.2.3",
            "224.0.0.1",
            "255.255.255.255",
            "192.0.2.1",
            "192.0.0.1",
            "198.18.0.1",
            "198.19.255.254",
            "240.0.0.1",
            "::1",
            "::",
            "fe80::1",
            "fd00::1",
            "ff02::1",
            "2001:db8::1",
            "::ffff:1.1.1.1",
            "64:ff9b::7f00:1",
            "64:ff9b::a9fe:a9fe",
            "64:ff9b:1::101:101",
            "::ffff:127.0.0.1",
            "2002:7f00:1::1",
            "2002:0a00:1::1",
            "2002:a9fe:a9fe::1",
            "2002:6440:1::1",
            "2001:0:4136:e378:8000:63bf:3fff:fdd2",
            "2001:2::1",
            "2001:20::1",
            "2001:10::1",
            "100::1",
            "5f00::1",
            "3fff::1",
        ] {
            assert!(!public(ip.parse().unwrap()), "{ip}");
        }
        for ip in [
            "1.1.1.1",
            "198.20.0.1",
            "192.0.1.1",
            "2606:4700::1111",
            "64:ff9b::101:101",
            "2002:0101:0101::1",
            "2606:4700:4700::1111",
            "2a00:1450:4001::200e",
        ] {
            assert!(public(ip.parse().unwrap()), "{ip}");
        }
    }

    /// The status line `CONNECT target` is answered with.
    async fn connect(proxy: &Proxy, target: &str) -> String {
        let mut client = TcpStream::connect(proxy.addr).await.unwrap();
        let head = format!("CONNECT {target} HTTP/1.1\r\nHost: {target}\r\n\r\n");
        client.write_all(head.as_bytes()).await.unwrap();
        let mut answer = String::new();
        let _ = client.read_to_string(&mut answer).await;
        answer.lines().next().unwrap_or_default().to_string()
    }

    #[test]
    fn an_admitted_host_it_could_not_reach_is_noted_and_answered_as_before() {
        let home = tempfile::tempdir().unwrap();
        let closed = std::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
            .unwrap()
            .local_addr()
            .unwrap();
        block_on(async {
            let log = Arc::new(Log::new(home.path().join("log")));
            let decl = hosts(&["pypi.org"]).unwrap();
            let proxy = bind("p".into(), decl, None, log.clone(), asked)
                .await
                .unwrap();
            assert_eq!(
                connect(&proxy, "example.com:443").await,
                "HTTP/1.1 403 Forbidden"
            );
            assert_eq!(
                proxy.unreached(),
                None,
                "an undeclared host is refused, not unreached"
            );
            assert_eq!(
                connect(&proxy, "pypi.org:443").await,
                "HTTP/1.1 403 Forbidden"
            );
            assert_eq!(
                proxy.unreached(),
                Some((
                    "pypi.org".into(),
                    "\"pypi.org\" did not resolve: the resolver was asked".into()
                ))
            );
            let decl = hosts(&[&closed.to_string()]).unwrap();
            let proxy = bind("p".into(), decl, None, log, asked).await.unwrap();
            assert_eq!(
                connect(&proxy, &closed.to_string()).await,
                "HTTP/1.1 502 Bad Gateway"
            );
            let noted = proxy.unreached().map(|(host, _)| host);
            assert_eq!(noted.as_deref(), Some("127.0.0.1"));
        });
    }

    #[test]
    fn a_name_that_resolves_to_a_private_address_is_refused() {
        let addr = |a: &str| a.parse::<SocketAddr>().unwrap();
        assert_eq!(vet("one.example.com", &[addr("1.1.1.1:443")]), Ok(()));
        assert_eq!(
            vet("rebind.example.com", &[addr("1.1.1.1:443"), addr("10.0.0.1:443")]),
            Err("\"rebind.example.com\" resolved to 10.0.0.1, which is not public: declare \"ip:port\" to reach it".into()),
            "one private answer refuses all, naming it"
        );
        assert!(vet("metadata.example.com", &[addr("169.254.169.254:80")]).is_err());
        assert_eq!(
            vet("loop.example.com", &[addr("1.1.1.1:443"), addr("127.0.0.1:443")]),
            Err("\"loop.example.com\" resolved to 127.0.0.1, this machine's own address: declare \"ip:port\" to reach a listener here".into()),
            "this machine's own address refuses all, naming it"
        );
        assert!(vet("six.example.com", &[addr("[::ffff:127.0.0.1]:443")]).is_err());
        assert_eq!(
            vet("none.example.com", &[]),
            Err("\"none.example.com\" resolved to no address".into())
        );
    }
}
