//! The kernel's own process, closed to the user's other programs. On Linux
//! it is marked non-dumpable, so a process running as the same user can
//! neither attach to it (`ptrace`, `pidfd_getfd`) nor open its
//! `/proc/<pid>/mem`, which is where an unlocked vault's key lives; a tracer
//! attached before the flag keeps its hold, so one is an error. The cost:
//! no core dump of the kernel, and its own `/proc/self/{environ,io,mem}`
//! become unreadable to it. The flag resets at `execve`, so every child the
//! kernel starts is as it was. On macOS a release build denies `ptrace`
//! attach (`PT_DENY_ATTACH`); a debug build stays open to a developer's
//! debugger. [`proven`] says whether this process is closed, as measured.

/// Marks this process non-dumpable, verified by reading the flag back, and
/// refuses a tracer already attached.
///
/// # Errors
/// The sentence naming the call that failed, the flag it reads instead, or the tracer.
#[cfg(target_os = "linux")]
pub fn harden() -> Result<(), String> {
    let off: libc::c_ulong = 0;
    // SAFETY: prctl(2) PR_SET_DUMPABLE takes an integer and writes no memory.
    if unsafe { libc::prctl(libc::PR_SET_DUMPABLE, off, off, off, off) } != 0 {
        return Err(format!(
            "PR_SET_DUMPABLE 0: {}",
            std::io::Error::last_os_error()
        ));
    }
    match dumpable() {
        0 => {}
        flag => {
            return Err(format!(
                "PR_GET_DUMPABLE reads {flag} after PR_SET_DUMPABLE 0"
            ));
        }
    }
    untraced()
}

/// Denies `ptrace` attach to this process in a release build.
///
/// # Errors
/// The sentence naming the failed call.
#[cfg(target_os = "macos")]
pub fn harden() -> Result<(), String> {
    if cfg!(debug_assertions) {
        return Ok(());
    }
    // SAFETY: ptrace(2) PT_DENY_ATTACH reads neither address nor data.
    if unsafe { libc::ptrace(libc::PT_DENY_ATTACH, 0, std::ptr::null_mut(), 0) } != 0 {
        return Err(format!(
            "PT_DENY_ATTACH: {}",
            std::io::Error::last_os_error()
        ));
    }
    Ok(())
}

/// Nothing to do.
///
/// # Errors
/// Never.
#[cfg(not(any(target_os = "linux", target_os = "macos")))]
pub fn harden() -> Result<(), String> {
    // Windows is unprobed: no measurement says which call would close the kernel to a same-user process.
    Ok(())
}

/// Whether this process is closed to a same-user debugger: on Linux,
/// non-dumpable with no tracer; on macOS, signed with the hardened runtime
/// and without `get-task-allow`.
///
/// # Errors
/// The sentence saying what is open, or `unprobed` on another system.
#[cfg(target_os = "linux")]
pub fn proven() -> Result<(), String> {
    match dumpable() {
        0 => untraced(),
        flag => Err(format!(
            "memory open: PR_GET_DUMPABLE reads {flag}, so a process of this user may attach"
        )),
    }
}

/// See the Linux [`proven`].
///
/// # Errors
/// The sentence saying what is open.
#[cfg(target_os = "macos")]
pub fn proven() -> Result<(), String> {
    // <sys/codesign.h>, absent from `libc`.
    const CS_OPS_STATUS: libc::c_uint = 0;
    const CS_GET_TASK_ALLOW: u32 = 0x4;
    const CS_RUNTIME: u32 = 0x1_0000;
    unsafe extern "C" {
        fn csops(
            pid: libc::pid_t,
            ops: libc::c_uint,
            useraddr: *mut libc::c_void,
            usersize: libc::size_t,
        ) -> libc::c_int;
    }
    let mut flags: u32 = 0;
    // SAFETY: CS_OPS_STATUS writes one u32 into `flags`, whose size it is given.
    let status = unsafe {
        csops(
            libc::getpid(),
            CS_OPS_STATUS,
            (&raw mut flags).cast(),
            size_of::<u32>(),
        )
    };
    if status != 0 {
        return Err(format!(
            "memory open: CS_OPS_STATUS: {}",
            std::io::Error::last_os_error()
        ));
    }
    if flags & CS_RUNTIME == 0 {
        return Err(format!(
            "memory open: not signed with the hardened runtime (code-signing flags {flags:#x})"
        ));
    }
    if flags & CS_GET_TASK_ALLOW != 0 {
        return Err(format!(
            "memory open: signed with get-task-allow (code-signing flags {flags:#x})"
        ));
    }
    Ok(())
}

/// See the Linux [`proven`].
///
/// # Errors
/// Always: no measurement says what closes this system's processes.
#[cfg(not(any(target_os = "linux", target_os = "macos")))]
pub fn proven() -> Result<(), String> {
    Err("unprobed".to_owned())
}

#[cfg(target_os = "linux")]
fn dumpable() -> libc::c_int {
    let off: libc::c_ulong = 0;
    // SAFETY: PR_GET_DUMPABLE answers the flag and writes no memory.
    unsafe { libc::prctl(libc::PR_GET_DUMPABLE, off, off, off, off) }
}

/// `TracerPid` of `/proc/self/status` is 0.
#[cfg(target_os = "linux")]
fn untraced() -> Result<(), String> {
    let status = std::fs::read_to_string("/proc/self/status")
        .map_err(|e| format!("/proc/self/status: {e}"))?;
    let tracer = status
        .lines()
        .find_map(|line| line.strip_prefix("TracerPid:"))
        .map(str::trim)
        .ok_or("/proc/self/status names no TracerPid")?;
    match tracer {
        "0" => Ok(()),
        pid => Err(format!(
            "memory open: traced by process {pid}, attached before PR_SET_DUMPABLE 0"
        )),
    }
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    /// A source build is unsigned or ad-hoc signed: no hardened runtime.
    #[test]
    fn an_unsigned_build_is_not_proven() {
        let why = super::proven().unwrap_err();
        assert!(why.starts_with("memory open"), "{why}");
    }
}

#[cfg(all(test, target_os = "linux"))]
mod heavy_tests {
    use std::io::{BufRead, BufReader, Write};
    use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
    use std::process::{Command, Stdio};

    /// Set on the re-exec of [`a_process_that_hardens`].
    const CHILD: &str = "TAJI_HARDEN_CHILD";

    /// Reached only by re-exec from [`harden_makes_this_process_non_dumpable`];
    /// bare, it does nothing. Says `ready`, hardens on its parent's line, says
    /// `hardened`, then reads of itself what the kernel reads and says `checked`.
    #[test]
    #[ignore = "spawned by harden_makes_this_process_non_dumpable"]
    fn a_process_that_hardens() {
        if std::env::var_os(CHILD).is_none() {
            return;
        }
        let mut line = String::new();
        println!("harden-test: ready");
        std::io::stdin().read_line(&mut line).unwrap();
        super::harden().unwrap();
        println!("harden-test: hardened");
        super::proven().unwrap();

        // `resources`, `paths` and the kernel's sandbox read `current_exe`.
        assert!(std::env::current_exe().is_ok());
        // `install::unlocked` chmods through an `O_PATH` handle's `/proc/self/fd` entry.
        let dir = tempfile::tempdir().unwrap();
        let handle = std::fs::OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_PATH | libc::O_DIRECTORY | libc::O_NOFOLLOW)
            .open(dir.path())
            .unwrap();
        let entry = format!("/proc/self/fd/{}", std::os::fd::AsRawFd::as_raw_fd(&handle));
        std::fs::set_permissions(&entry, std::fs::Permissions::from_mode(0o700)).unwrap();
        let mode = std::fs::metadata(dir.path()).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o700);
        // `ceiling` samples trees' memory through `sysinfo`, this process's own too.
        assert!(crate::ceiling::Trees::new().footprint([std::process::id()]) > 0);
        assert!(std::fs::read_to_string("/proc/self/stat").is_ok());
        assert!(std::fs::read_dir("/proc/self/fd").is_ok());
        // The cost, as measured: its own environment and IO counters are closed to it.
        assert!(std::fs::read("/proc/self/environ").is_err());
        assert!(std::fs::read("/proc/self/io").is_err());
        println!("harden-test: checked");
    }

    /// The parent, a process of the same user, opens the child's memory
    /// before it hardens and is refused after; the test binary stays dumpable.
    #[test]
    fn harden_makes_this_process_non_dumpable() {
        taji_types::stage::heavy("a hardened process");
        let mut child = Command::new(std::env::current_exe().unwrap())
            .args([
                "harden::heavy_tests::a_process_that_hardens",
                "--exact",
                "--ignored",
                "--nocapture",
            ])
            .env(CHILD, "1")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut stdin = child.stdin.take().unwrap();
        let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
        let mut said = |word: &str| {
            let marker = format!("harden-test: {word}");
            assert!(
                lines.any(|line| line.is_ok_and(|line| line.contains(&marker))),
                "the child never said {word}"
            );
        };
        let mem = format!("/proc/{}/mem", child.id());

        said("ready");
        if let Err(e) = std::fs::File::open(&mem) {
            panic!("{mem} of a dumpable child: {e}");
        }
        writeln!(stdin, "harden").unwrap();
        said("hardened");
        match std::fs::File::open(&mem) {
            Ok(_) => panic!("{mem} opened after harden: the child is dumpable"),
            Err(e) => assert!(
                matches!(e.raw_os_error(), Some(libc::EACCES | libc::EPERM)),
                "{mem}: {e}"
            ),
        }
        said("checked");
        drop(stdin);
        assert!(child.wait().unwrap().success());
    }
}
