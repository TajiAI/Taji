//! Whether a process is running, for the test binaries that watch one;
//! each declares it with `#[path]`, so a binary that does not compiles none of it.

/// Whether process `pid` is running.
#[cfg(unix)]
pub fn alive(pid: u32) -> bool {
    std::process::Command::new("kill")
        .args(["-0", &pid.to_string()])
        .stderr(std::process::Stdio::null())
        .status()
        .unwrap()
        .success()
}

#[cfg(windows)]
#[allow(dead_code)]
pub fn alive(pid: u32) -> bool {
    use windows_sys::Win32::Foundation::{CloseHandle, WAIT_TIMEOUT};
    use windows_sys::Win32::System::Threading::{
        OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject,
    };
    // SAFETY: OpenProcess on any pid answers a handle or null; the handle is
    // waited on for no time and closed once.
    unsafe {
        let process = OpenProcess(PROCESS_SYNCHRONIZE, 0, pid);
        if process.is_null() {
            return false;
        }
        let running = WaitForSingleObject(process, 0) == WAIT_TIMEOUT;
        CloseHandle(process);
        running
    }
}

/// Waits until none of `pids` runs, told by the system as each exits, within
/// the hang guard.
#[allow(dead_code)]
pub fn until_gone(pids: &[u32]) {
    const HANG: std::time::Duration = std::time::Duration::from_secs(60);
    for &pid in pids {
        assert!(
            exits_within(pid, HANG),
            "{pid} alive past the hang guard: {pids:?}"
        );
    }
}

/// Whether `pid` has exited, or does within `within`: its `NOTE_EXIT`.
#[cfg(target_os = "macos")]
pub fn exits_within(pid: u32, within: std::time::Duration) -> bool {
    // SAFETY: kqueue(2) and kevent(2) on a queue this call opens and closes,
    // with one change and room for one event, both zeroed structs it owns.
    unsafe {
        let queue = libc::kqueue();
        assert!(queue >= 0, "kqueue: {}", std::io::Error::last_os_error());
        let mut change: libc::kevent = std::mem::zeroed();
        change.ident = pid as usize;
        change.filter = libc::EVFILT_PROC;
        change.flags = libc::EV_ADD | libc::EV_ONESHOT;
        change.fflags = libc::NOTE_EXIT;
        let mut got: libc::kevent = std::mem::zeroed();
        let wait = libc::timespec {
            tv_sec: within.as_secs().try_into().unwrap(),
            tv_nsec: within.subsec_nanos().into(),
        };
        let n = libc::kevent(
            queue,
            &raw const change,
            1,
            &raw mut got,
            1,
            &raw const wait,
        );
        let error = std::io::Error::last_os_error();
        libc::close(queue);
        match n {
            0 => false,
            1 if got.flags & libc::EV_ERROR != 0 => {
                let error = got.data;
                assert_eq!(error, libc::ESRCH as isize, "kevent {pid}");
                true
            }
            1 => true,
            _ => {
                assert_eq!(
                    error.raw_os_error(),
                    Some(libc::ESRCH),
                    "kevent {pid}: {error}"
                );
                true
            }
        }
    }
}

/// Whether `pid` has exited, or does within `within`: its pidfd readable.
#[cfg(target_os = "linux")]
pub fn exits_within(pid: u32, within: std::time::Duration) -> bool {
    // SAFETY: pidfd_open(2) on a pid, and poll(2) on the descriptor it opens,
    // closed here once.
    unsafe {
        let fd = libc::syscall(libc::SYS_pidfd_open, libc::pid_t::try_from(pid).unwrap(), 0);
        if fd < 0 {
            let error = std::io::Error::last_os_error();
            assert_eq!(
                error.raw_os_error(),
                Some(libc::ESRCH),
                "pidfd_open {pid}: {error}"
            );
            return true;
        }
        let fd = i32::try_from(fd).unwrap();
        let mut ready = libc::pollfd {
            fd,
            events: libc::POLLIN,
            revents: 0,
        };
        let n = libc::poll(&raw mut ready, 1, within.as_millis().try_into().unwrap());
        libc::close(fd);
        n == 1
    }
}

/// Whether `pid` has exited, or does within `within`: its handle signalled.
#[cfg(windows)]
pub fn exits_within(pid: u32, within: std::time::Duration) -> bool {
    use windows_sys::Win32::Foundation::{CloseHandle, WAIT_OBJECT_0};
    use windows_sys::Win32::System::Threading::{
        OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject,
    };
    // SAFETY: OpenProcess on any pid answers a handle or null; the handle is
    // waited on and closed once.
    unsafe {
        let process = OpenProcess(PROCESS_SYNCHRONIZE, 0, pid);
        if process.is_null() {
            return true;
        }
        let ms = within.as_millis().try_into().unwrap();
        let exited = WaitForSingleObject(process, ms) == WAIT_OBJECT_0;
        CloseHandle(process);
        exited
    }
}
