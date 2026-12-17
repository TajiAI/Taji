//! An unconfined start on macOS (decision 8): `posix_spawn` with Taji's
//! own privacy permissions disclaimed, so the program is responsible for
//! itself and asks for its own. `std::process` takes no spawn attribute, so
//! the start is made here: the leader of its own group, on exactly its
//! environment, in its directory, every descriptor but its three pipes
//! closed, `SIGPIPE` at its default and no signal blocked. A low start is
//! made suspended, lowered, then resumed, so it runs no instruction above
//! its nice.

use std::ffi::{CString, c_char, c_int};
use std::fs::File;
use std::io;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use crate::sandbox::{Child, Proc, Status};

unsafe extern "C" {
    /// libSystem's, since macOS 10.14; not in a public header.
    fn responsibility_spawnattrs_setdisclaim(
        attrs: *mut libc::posix_spawnattr_t,
        disclaim: c_int,
    ) -> c_int;
}

/// `argv` started in `cwd` on exactly `env`, disclaimed, at `nice` where
/// it has one.
///
/// # Errors
/// Why it did not start.
pub(super) fn spawn(
    argv: &[String],
    cwd: &Path,
    env: &[(String, String)],
    nice: Option<i32>,
) -> io::Result<Child> {
    let program = found(&argv[0], env)?;
    let c =
        |text: &str| CString::new(text).map_err(|_| io::Error::from(io::ErrorKind::InvalidInput));
    let path = c(&program.to_string_lossy())?;
    let args = (argv.iter())
        .map(|a| c(a))
        .collect::<io::Result<Vec<_>>>()?;
    let vars = (env.iter())
        .map(|(k, v)| c(&format!("{k}={v}")))
        .collect::<io::Result<Vec<_>>>()?;
    let dir = c(&cwd.to_string_lossy())?;
    let null = || std::ptr::null_mut::<c_char>();
    let argp: Vec<*mut c_char> = (args.iter().map(|a| a.as_ptr().cast_mut()))
        .chain([null()])
        .collect();
    let envp: Vec<*mut c_char> = (vars.iter().map(|v| v.as_ptr().cast_mut()))
        .chain([null()])
        .collect();
    let (ours_in, stdin) = pipe()?;
    let (stdout, ours_out) = pipe()?;
    let (stderr, ours_err) = pipe()?;
    let mut flags = libc::POSIX_SPAWN_SETPGROUP
        | libc::POSIX_SPAWN_SETSIGDEF
        | libc::POSIX_SPAWN_SETSIGMASK
        | libc::POSIX_SPAWN_CLOEXEC_DEFAULT;
    if nice.is_some() {
        flags |= libc::POSIX_SPAWN_START_SUSPENDED;
    }
    let flags =
        libc::c_short::try_from(flags).map_err(|_| io::Error::from(io::ErrorKind::InvalidInput))?;
    let mut pid: libc::pid_t = 0;
    // SAFETY: the attributes and actions are initialised before use and
    // destroyed once; every pointer handed over outlives the call: the
    // C strings and their null-ended arrays, the signal sets on this stack,
    // and the pipes' descriptors, which stay open until the child holds them.
    let spawned = unsafe {
        let mut attrs: libc::posix_spawnattr_t = std::ptr::null_mut();
        let mut actions: libc::posix_spawn_file_actions_t = std::ptr::null_mut();
        check(libc::posix_spawnattr_init(&raw mut attrs))?;
        check(libc::posix_spawn_file_actions_init(&raw mut actions)).inspect_err(|_| {
            libc::posix_spawnattr_destroy(&raw mut attrs);
        })?;
        let mut defaulted: libc::sigset_t = std::mem::zeroed();
        let mut blocked: libc::sigset_t = std::mem::zeroed();
        libc::sigemptyset(&raw mut defaulted);
        libc::sigaddset(&raw mut defaulted, libc::SIGPIPE);
        libc::sigemptyset(&raw mut blocked);
        let made = check(libc::posix_spawnattr_setflags(&raw mut attrs, flags))
            .and_then(|()| check(libc::posix_spawnattr_setpgroup(&raw mut attrs, 0)))
            .and_then(|()| {
                check(libc::posix_spawnattr_setsigdefault(
                    &raw mut attrs,
                    &raw const defaulted,
                ))
            })
            .and_then(|()| {
                check(libc::posix_spawnattr_setsigmask(
                    &raw mut attrs,
                    &raw const blocked,
                ))
            })
            .and_then(|()| check(responsibility_spawnattrs_setdisclaim(&raw mut attrs, 1)))
            .and_then(|()| {
                check(libc::posix_spawn_file_actions_addchdir_np(
                    &raw mut actions,
                    dir.as_ptr(),
                ))
            })
            .and_then(|()| {
                for (fd, to) in [(&ours_in, 0), (&ours_out, 1), (&ours_err, 2)] {
                    check(libc::posix_spawn_file_actions_adddup2(
                        &raw mut actions,
                        fd.as_raw_fd(),
                        to,
                    ))?;
                }
                Ok(())
            })
            .and_then(|()| {
                check(libc::posix_spawn(
                    &raw mut pid,
                    path.as_ptr(),
                    &raw const actions,
                    &raw const attrs,
                    argp.as_ptr(),
                    envp.as_ptr(),
                ))
            });
        libc::posix_spawn_file_actions_destroy(&raw mut actions);
        libc::posix_spawnattr_destroy(&raw mut attrs);
        made
    };
    drop((ours_in, ours_out, ours_err));
    spawned?;
    let mut proc = Spawned { pid, done: None };
    if let Some(nice) = nice {
        let id =
            libc::id_t::try_from(pid).map_err(|_| io::Error::from(io::ErrorKind::InvalidData))?;
        // SAFETY: setpriority(2) and kill(2) on the child just started, suspended.
        let lowered = unsafe { libc::setpriority(libc::PRIO_PROCESS, id, nice) };
        if lowered == -1 {
            let error = io::Error::last_os_error();
            proc.end();
            return Err(error);
        }
        // SAFETY: as above: the suspended child resumed.
        unsafe {
            libc::kill(pid, libc::SIGCONT);
        }
    }
    Ok(Child {
        pid: u32::try_from(pid).map_err(|_| io::Error::from(io::ErrorKind::InvalidData))?,
        stdin: Box::new(File::from(stdin)),
        stdout: Box::new(File::from(stdout)),
        stderr: Box::new(File::from(stderr)),
        proc: Box::new(proc),
    })
}

/// `program`, or where it is a bare name, the first executable file of
/// that name on `env`'s `PATH`, as `std::process` finds it.
fn found(program: &str, env: &[(String, String)]) -> io::Result<PathBuf> {
    if program.contains('/') {
        return Ok(PathBuf::from(program));
    }
    let path = env
        .iter()
        .find(|(k, _)| k == "PATH")
        .map_or("", |(_, v)| v.as_str());
    (path.split(':'))
        .map(|dir| Path::new(dir).join(program))
        .find(|file| {
            file.metadata()
                .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
        })
        .ok_or_else(|| io::Error::from_raw_os_error(libc::ENOENT))
}

/// A pipe, each end close-on-exec here: its read end, then its write end.
fn pipe() -> io::Result<(OwnedFd, OwnedFd)> {
    let mut fds = [0; 2];
    // SAFETY: pipe(2) fills two descriptors, each then owned once; fcntl(2)
    // marks each close-on-exec.
    unsafe {
        if libc::pipe(fds.as_mut_ptr()) == -1 {
            return Err(io::Error::last_os_error());
        }
        let ends = (OwnedFd::from_raw_fd(fds[0]), OwnedFd::from_raw_fd(fds[1]));
        for fd in fds {
            if libc::fcntl(fd, libc::F_SETFD, libc::FD_CLOEXEC) == -1 {
                return Err(io::Error::last_os_error());
            }
        }
        Ok(ends)
    }
}

/// A `posix_spawn` error number as a result.
fn check(code: c_int) -> io::Result<()> {
    if code == 0 {
        Ok(())
    } else {
        Err(io::Error::from_raw_os_error(code))
    }
}

/// A disclaimed program, the leader of its own group.
struct Spawned {
    pid: libc::pid_t,
    /// Its exit, once waited for.
    done: Option<Status>,
}

impl Spawned {
    fn status(raw: c_int) -> Status {
        Status::exited(libc::WIFEXITED(raw).then(|| libc::WEXITSTATUS(raw)))
    }
}

impl Proc for Spawned {
    fn try_wait(&mut self) -> io::Result<Option<Status>> {
        if let Some(done) = &self.done {
            return Ok(Some(done.clone()));
        }
        let mut raw = 0;
        // SAFETY: waitpid(2) on this program's pid, not yet waited for.
        match unsafe { libc::waitpid(self.pid, &raw mut raw, libc::WNOHANG) } {
            0 => Ok(None),
            -1 => Err(io::Error::last_os_error()),
            _ => {
                let done = Self::status(raw);
                self.done = Some(done.clone());
                Ok(Some(done))
            }
        }
    }

    /// Kills its group, then it, as the other Unixes' unconfined start does.
    fn end(&mut self) -> Status {
        // SAFETY: kill(2) on the group this program leads; its number is no
        // other process's while any of the group lives.
        unsafe {
            libc::kill(-self.pid, libc::SIGKILL);
        }
        if let Some(done) = &self.done {
            return done.clone();
        }
        // SAFETY: kill(2) and waitpid(2) on this program's pid, not yet waited for.
        unsafe {
            libc::kill(self.pid, libc::SIGKILL);
            let mut raw = 0;
            loop {
                if libc::waitpid(self.pid, &raw mut raw, 0) != -1 {
                    let done = Self::status(raw);
                    self.done = Some(done.clone());
                    return done;
                }
                let error = io::Error::last_os_error();
                if error.kind() != io::ErrorKind::Interrupted {
                    return Status::failed(error.to_string());
                }
            }
        }
    }
}
