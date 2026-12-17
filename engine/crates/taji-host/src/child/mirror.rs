//! A child's sockets on macOS, where Seatbelt denies its process's connect
//! under the read-only grant of `children`: the kernel mirrors each socket
//! the child binds in its own directory into `<home>/tmp/children/<k>`,
//! which its process writes, and relays each connection made there to the
//! child's socket once the peer it reached is in the child's process group.
//! Each step names one entry through a directory held open since the ask,
//! never through a link. The child can swap its socket, or its emptied
//! directory, for a link to any socket you can reach, or hard-link one
//! there: the kernel connects through it once and relays no byte. The
//! check reads `LOCAL_PEERPID`, the pid that last bound or listened on the
//! listener (an accept does not count), so a socket whose binder exited is
//! refused too, unless its holder calls `listen` on it again. A descriptor
//! passed over a socket
//! (`SCM_RIGHTS`) does not cross the relay, and each side's peer
//! credentials name the kernel.

use std::collections::BTreeSet;
use std::io;
use std::os::fd::AsRawFd;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use cap_std::ambient_authority;
use cap_std::fs::{Dir, DirBuilder, DirBuilderExt, FileTypeExt};
use tokio::net::{UnixListener, UnixStream};
use tokio::task::{JoinHandle, JoinSet};

use super::ROOM;
use crate::supervise::Log;

/// How often the child's directory is listed.
const EVERY: Duration = Duration::from_millis(100);

/// The sockets a child has mirrored.
const SOCKETS: usize = 8;

/// The connections relayed at once for a child.
const CONNECTIONS: usize = 16;

/// Child `k`'s mirror: `tmp/children/<k>`, removed when this drops.
pub(super) struct Mirror {
    /// `<home>/tmp/children`.
    room: Dir,
    k: String,
    /// What the watch reads until it is started.
    watched: Option<Watched>,
    watch: Option<JoinHandle<()>>,
}

struct Watched {
    k: String,
    /// `<home>/children/<k>`, its path and its directory.
    child: (PathBuf, Dir),
    /// `<home>/tmp/children/<k>`.
    mirror: Dir,
    /// `<home>/run`, its path and its directory: where a mirror is bound.
    run: (PathBuf, Dir),
}

impl Mirror {
    /// Child `k`'s mirror made under `home`, its own directory `children/<k>`
    /// already made.
    ///
    /// # Errors
    /// Where `tmp`, `tmp/children`, `run`, `children` or `children/<k>` is a
    /// link or not opened, or `tmp/children/<k>` is already there.
    pub(super) fn made(home: &Path, k: &str) -> Result<Self, String> {
        let made = || -> io::Result<Self> {
            let top = Dir::open_ambient_dir(home, ambient_authority())?;
            let room = within(&within(&top, "tmp")?, ROOM)?;
            room.create_dir_with(k, &private())?;
            let watched = Watched {
                k: k.to_string(),
                child: (
                    home.join(ROOM).join(k),
                    nofollow(&nofollow(&top, ROOM)?, k)?,
                ),
                mirror: nofollow(&room, k)?,
                run: (home.join("run"), within(&top, "run")?),
            };
            Ok(Self {
                room,
                k: k.to_string(),
                watched: Some(watched),
                watch: None,
            })
        };
        made().map_err(|e| format!("{}'s mirror of child {k}: {e}", home.display()))
    }

    /// Its watch started: each socket the child binds mirrored, each
    /// connection relayed where the child, of process group `group`,
    /// answers; what it skips or refuses a line of `log`.
    pub(super) fn watch(&mut self, group: i32, log: Arc<Log>) {
        if let Some(watched) = self.watched.take() {
            self.watch = Some(tokio::spawn(watched.run(group, log)));
        }
    }
}

impl Drop for Mirror {
    fn drop(&mut self) {
        if let Some(watch) = &self.watch {
            watch.abort();
        }
        let _ = self.room.remove_dir_all(&self.k);
    }
}

impl Watched {
    async fn run(self, group: i32, log: Arc<Log>) {
        let mut seen = Seen::default();
        let mut served = JoinSet::new();
        loop {
            for name in sockets(&self.child.1) {
                match seen.seen(&name) {
                    Saw::New(n) => match self.mirrored(&name, n) {
                        Ok(listener) => {
                            let at = self.child.0.join(&name);
                            served.spawn(serve(listener, at, name, group, log.clone()));
                        }
                        Err(e) => log.line(&format!("socket {name} not mirrored: {e}")),
                    },
                    Saw::Full => log.line(&format!(
                        "socket {name} not mirrored: a child's first {SOCKETS} sockets are"
                    )),
                    Saw::Known | Saw::Skipped => {}
                }
            }
            tokio::time::sleep(EVERY).await;
        }
    }

    /// A listener bound at `run/m-<k>-<n>`, where its process cannot reach,
    /// then moved to `name` in the mirror: a bound socket answers where it
    /// is moved.
    fn mirrored(&self, name: &str, n: usize) -> io::Result<UnixListener> {
        let (run, held) = &self.run;
        let bound = format!("m-{}-{n}", self.k);
        let _ = held.remove_file(&bound);
        let listener = std::os::unix::net::UnixListener::bind(run.join(&bound))?;
        held.rename(&bound, &self.mirror, name)?;
        listener.set_nonblocking(true)?;
        UnixListener::from_std(listener)
    }
}

/// The names of the sockets in `dir`, none through a link.
fn sockets(dir: &Dir) -> Vec<String> {
    let Ok(entries) = dir.entries() else {
        return Vec::new();
    };
    (entries.flatten())
        .filter_map(|entry| entry.file_name().into_string().ok())
        .filter(|name| {
            dir.symlink_metadata(name)
                .is_ok_and(|m| m.file_type().is_socket())
        })
        .collect()
}

/// Each connection to `listener` relayed to the socket at `at`, at most
/// [`CONNECTIONS`] at once; past that, one is closed unanswered.
async fn serve(listener: UnixListener, at: PathBuf, name: String, group: i32, log: Arc<Log>) {
    let mut relays = JoinSet::new();
    loop {
        tokio::select! {
            accepted = listener.accept() => match accepted {
                Ok((outer, _)) if relays.len() < CONNECTIONS => {
                    relays.spawn(relay(outer, at.clone(), name.clone(), group, log.clone()));
                }
                Ok(_) => {}
                Err(_) => tokio::time::sleep(EVERY).await,
            },
            Some(_) = relays.join_next(), if !relays.is_empty() => {}
        }
    }
}

/// `outer` relayed to the socket at `at` where its peer is in `group`;
/// otherwise both closed, no byte moved.
async fn relay(mut outer: UnixStream, at: PathBuf, name: String, group: i32, log: Arc<Log>) {
    let Ok(mut inner) = UnixStream::connect(&at).await else {
        return;
    };
    if peer_group(&inner) != Some(group) {
        log.line(&format!("socket {name} answered from outside the child"));
        return;
    }
    let _ = tokio::io::copy_bidirectional(&mut outer, &mut inner).await;
}

/// The process group of the process at `stream`'s other end.
fn peer_group(stream: &UnixStream) -> Option<i32> {
    let mut pid: libc::pid_t = 0;
    let mut len = libc::socklen_t::try_from(size_of::<libc::pid_t>()).ok()?;
    // SAFETY: getsockopt(2) writes at most `len` bytes into `pid`, which holds them, and `len` its own.
    let got = unsafe {
        libc::getsockopt(
            stream.as_raw_fd(),
            libc::SOL_LOCAL,
            libc::LOCAL_PEERPID,
            (&raw mut pid).cast(),
            &raw mut len,
        )
    };
    if got != 0 {
        return None;
    }
    crate::ceiling::group(sysinfo::Pid::from_u32(u32::try_from(pid).ok()?))
}

/// `name` in `dir`, made owner-only where it is not there, then opened.
fn within(dir: &Dir, name: &str) -> io::Result<Dir> {
    match dir.create_dir_with(name, &private()) {
        Err(e) if e.kind() != io::ErrorKind::AlreadyExists => return Err(e),
        _ => {}
    }
    nofollow(dir, name)
}

/// The directory `name` in `dir` opened, refused where it is a link.
fn nofollow(dir: &Dir, name: &str) -> io::Result<Dir> {
    let file = dir.try_clone()?.into_std_file();
    cap_primitives::fs::open_dir_nofollow(&file, Path::new(name)).map(Dir::from_std_file)
}

fn private() -> DirBuilder {
    let mut builder = DirBuilder::new();
    builder.mode(0o700);
    builder
}

/// What the listings have met of a child's names.
#[derive(Default)]
struct Seen {
    mirrored: BTreeSet<String>,
    skipped: BTreeSet<String>,
}

/// A name, as a listing meets it.
#[derive(Debug, PartialEq, Eq)]
enum Saw {
    /// Met before.
    Known,
    /// Not a name a socket is mirrored by.
    Skipped,
    /// Past [`SOCKETS`].
    Full,
    /// Mirrored as its child's `n`th.
    New(usize),
}

impl Seen {
    fn seen(&mut self, name: &str) -> Saw {
        if self.mirrored.contains(name) || self.skipped.contains(name) {
            return Saw::Known;
        }
        if !named(name) {
            self.skipped.insert(name.to_string());
            return Saw::Skipped;
        }
        if self.mirrored.len() == SOCKETS {
            self.skipped.insert(name.to_string());
            return Saw::Full;
        }
        self.mirrored.insert(name.to_string());
        Saw::New(self.mirrored.len() - 1)
    }
}

/// Whether a socket named `name` is mirrored: `^[A-Za-z0-9_-][A-Za-z0-9._-]{0,31}$`.
fn named(name: &str) -> bool {
    let ok = |c: u8| c.is_ascii_alphanumeric() || c == b'_' || c == b'-';
    match name.as_bytes() {
        [first, rest @ ..] => {
            ok(*first) && rest.len() < 32 && rest.iter().all(|&c| ok(c) || c == b'.')
        }
        [] => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_socket_is_mirrored_by_a_plain_name() {
        let long = "a".repeat(33);
        for name in ["s", "tally.sock", "_x-1", &long[..32]] {
            assert!(named(name), "{name}");
        }
        for name in ["", ".s", "..", "a/b", "s p", "é", &long] {
            assert!(!named(name), "{name}");
        }
    }

    #[test]
    fn a_childs_ninth_socket_is_skipped_once() {
        let mut seen = Seen::default();
        for n in 0..SOCKETS {
            assert_eq!(seen.seen(&format!("s{n}")), Saw::New(n));
        }
        assert_eq!(seen.seen("s0"), Saw::Known);
        assert_eq!(seen.seen(".hidden"), Saw::Skipped);
        assert_eq!(seen.seen(".hidden"), Saw::Known);
        assert_eq!(seen.seen("ninth"), Saw::Full);
        assert_eq!(seen.seen("ninth"), Saw::Known);
    }
}
