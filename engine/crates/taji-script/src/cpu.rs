use std::time::Duration;

/// One thread's CPU clock, readable from any thread while that thread lives: on macOS and Linux a dead
/// thread's port name or clock id may come to name another thread. The lane's thread never ends.
#[cfg(target_os = "macos")]
pub(crate) struct ThreadCpu(libc::mach_port_t);

#[cfg(target_os = "linux")]
pub(crate) struct ThreadCpu(libc::clockid_t);

#[cfg(windows)]
pub(crate) struct ThreadCpu(windows_sys::Win32::Foundation::HANDLE);

#[cfg(target_os = "macos")]
impl ThreadCpu {
    /// The calling thread's clock.
    pub(crate) fn current() -> ThreadCpu {
        // SAFETY: both only read the calling thread's identity; the port name takes no reference, so
        // nothing is released.
        ThreadCpu(unsafe { libc::pthread_mach_thread_np(libc::pthread_self()) })
    }

    /// User plus system time the thread has run since it started.
    pub(crate) fn used(&self) -> Duration {
        let mut info = std::mem::MaybeUninit::<libc::thread_basic_info>::uninit();
        let mut count = libc::THREAD_BASIC_INFO_COUNT;
        // SAFETY: `info` is a THREAD_BASIC_INFO buffer of `count` words; `self.0` names a live
        // thread, as a ThreadCpu is read only while its thread lives.
        let r = unsafe {
            libc::thread_info(
                self.0,
                libc::THREAD_BASIC_INFO as libc::thread_flavor_t,
                info.as_mut_ptr().cast(),
                &mut count,
            )
        };
        if r != 0 {
            panic!("the V8 lane stopped");
        }
        // SAFETY: thread_info answered KERN_SUCCESS, so it filled `info`.
        let info = unsafe { info.assume_init() };
        let t = |v: libc::time_value_t| {
            Duration::from_secs(v.seconds as u64) + Duration::from_micros(v.microseconds as u64)
        };
        t(info.user_time) + t(info.system_time)
    }
}

#[cfg(target_os = "linux")]
impl ThreadCpu {
    /// The calling thread's clock.
    pub(crate) fn current() -> ThreadCpu {
        let mut id = 0;
        // SAFETY: `id` is a valid out-pointer and pthread_self is the calling, live thread.
        if unsafe { libc::pthread_getcpuclockid(libc::pthread_self(), &mut id) } != 0 {
            panic!("the V8 lane stopped");
        }
        ThreadCpu(id)
    }

    /// User plus system time the thread has run since it started.
    pub(crate) fn used(&self) -> Duration {
        let mut t = libc::timespec {
            tv_sec: 0,
            tv_nsec: 0,
        };
        // SAFETY: `t` is a valid out-pointer; `self.0` is a live thread's clock, as a ThreadCpu is
        // read only while its thread lives.
        if unsafe { libc::clock_gettime(self.0, &mut t) } != 0 {
            panic!("the V8 lane stopped");
        }
        Duration::new(t.tv_sec as u64, t.tv_nsec as u32)
    }
}

#[cfg(windows)]
impl ThreadCpu {
    /// The calling thread's clock.
    pub(crate) fn current() -> ThreadCpu {
        use windows_sys::Win32::Foundation::{DUPLICATE_SAME_ACCESS, DuplicateHandle};
        use windows_sys::Win32::System::Threading::{GetCurrentProcess, GetCurrentThread};
        let mut h = std::ptr::null_mut();
        // SAFETY: the pseudo-handles are this process's and thread's; `h` is a valid out-pointer and
        // the duplicate it receives is this value's own, closed once in Drop.
        let ok = unsafe {
            DuplicateHandle(
                GetCurrentProcess(),
                GetCurrentThread(),
                GetCurrentProcess(),
                &mut h,
                0,
                0,
                DUPLICATE_SAME_ACCESS,
            )
        };
        if ok == 0 {
            panic!("the V8 lane stopped");
        }
        ThreadCpu(h)
    }

    /// User plus system time the thread has run since it started.
    pub(crate) fn used(&self) -> Duration {
        use windows_sys::Win32::Foundation::FILETIME;
        use windows_sys::Win32::System::Threading::GetThreadTimes;
        let zero = || FILETIME {
            dwLowDateTime: 0,
            dwHighDateTime: 0,
        };
        let (mut created, mut exited, mut kernel, mut user) = (zero(), zero(), zero(), zero());
        // SAFETY: `self.0` is open until Drop and keeps the thread object alive; the four FILETIMEs
        // are valid out-pointers.
        let ok =
            unsafe { GetThreadTimes(self.0, &mut created, &mut exited, &mut kernel, &mut user) };
        if ok == 0 {
            panic!("the V8 lane stopped");
        }
        let units = |f: FILETIME| u64::from(f.dwHighDateTime) << 32 | u64::from(f.dwLowDateTime);
        Duration::from_nanos((units(kernel) + units(user)) * 100)
    }
}

#[cfg(windows)]
impl Drop for ThreadCpu {
    fn drop(&mut self) {
        // SAFETY: `self.0` is the handle DuplicateHandle gave this value, closed only here.
        unsafe { windows_sys::Win32::Foundation::CloseHandle(self.0) };
    }
}

#[cfg(windows)]
// SAFETY: an owned thread handle, used only for `GetThreadTimes`, which any thread may call on it.
unsafe impl Send for ThreadCpu {}
#[cfg(windows)]
// SAFETY: as Send; `used` only reads through the handle.
unsafe impl Sync for ThreadCpu {}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::mpsc;
    use std::time::{Duration, Instant};

    use super::ThreadCpu;

    #[test]
    fn a_sleeping_thread_spends_no_cpu_and_a_spinning_one_does() {
        let (tx, rx) = mpsc::channel();
        let (asleep_tx, asleep) = mpsc::channel();
        let stop = Arc::new(AtomicBool::new(false));
        let spin = stop.clone();
        let thread = std::thread::spawn(move || {
            tx.send(ThreadCpu::current()).unwrap();
            std::thread::sleep(Duration::from_millis(100));
            asleep_tx.send(()).unwrap();
            while !spin.load(Ordering::Relaxed) {}
        });
        let cpu = rx.recv().unwrap();
        let start = cpu.used();
        asleep.recv().unwrap();
        let slept = cpu.used() - start;
        assert!(slept < Duration::from_millis(50), "{slept:?} asleep");

        let (from, deadline) = (cpu.used(), Instant::now() + Duration::from_secs(30));
        while cpu.used() - from < Duration::from_millis(20) {
            if Instant::now() > deadline {
                stop.store(true, Ordering::Relaxed);
                panic!("30 s of wall without 20 ms of a spinning thread's CPU");
            }
        }
        stop.store(true, Ordering::Relaxed);
        thread.join().unwrap();
    }
}
