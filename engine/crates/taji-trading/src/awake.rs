//! One assertion against sleep, held by the kernel while something it does
//! must not pause: [`crate::Exits`] while it watches a level, the remote
//! door while it serves a phone. The kernel's, so it stands with no window
//! open, and it ends if the kernel dies. A closed lid is beyond each.
//!
//! - macOS: `caffeinate <flag> -w <this process>`, the flag the holder's
//!   (`-i` idle sleep, `-s` system sleep on AC).
//! - Linux: `systemd-inhibit --what=idle:sleep --mode=block tail --pid=<this
//!   process> -f /dev/null`, in its own process group, the group killed on
//!   drop; where `systemd-inhibit` is not on `PATH`, nothing, said once.
//! - Windows: a system-required power request.

#[cfg(not(windows))]
use std::path::PathBuf;

/// The assertion, taken and dropped by [`Awake::set`]; dropped with it.
pub struct Awake {
    /// What holds it, as the log and the OS name it.
    why: &'static str,
    /// The program that holds it, where one does (not Windows).
    #[cfg(not(windows))]
    program: Option<PathBuf>,
    /// Its arguments.
    #[cfg(not(windows))]
    args: Vec<String>,
    /// Whether a power request is taken at all.
    #[cfg(windows)]
    on: bool,
    held: Option<Hold>,
}

/// One that holds nothing ([`Awake::none`]).
impl Default for Awake {
    fn default() -> Self {
        Self::none("Taji", "-i")
    }
}

impl Awake {
    /// This platform's assertion for `why`; `caffeinate` is macOS's flag.
    #[cfg_attr(windows, allow(unused_variables))]
    pub fn new(why: &'static str, caffeinate: &'static str) -> Self {
        #[cfg(target_os = "macos")]
        let program = Some(PathBuf::from("/usr/bin/caffeinate"));
        #[cfg(target_os = "linux")]
        let program = on_path("systemd-inhibit", std::env::var_os("PATH").as_deref());
        #[cfg(target_os = "linux")]
        if program.is_none() {
            static SAID: std::sync::Once = std::sync::Once::new();
            SAID.call_once(|| {
                log::warn!(
                    "keep awake: systemd-inhibit is not on PATH; the computer may sleep while Taji holds an exit or serves your phone"
                );
            });
        }
        #[cfg(not(any(target_os = "macos", target_os = "linux", windows)))]
        let program = None;
        Self {
            why,
            #[cfg(not(windows))]
            program,
            #[cfg(not(windows))]
            args: args(why, caffeinate),
            #[cfg(windows)]
            on: true,
            held: None,
        }
    }

    /// One that holds nothing: a test's kernel, which must not keep the
    /// computer awake.
    #[cfg_attr(windows, allow(unused_variables))]
    pub fn none(why: &'static str, caffeinate: &'static str) -> Self {
        Self {
            why,
            #[cfg(not(windows))]
            program: None,
            #[cfg(not(windows))]
            args: args(why, caffeinate),
            #[cfg(windows)]
            on: false,
            held: None,
        }
    }

    /// `program` in place of this platform's, given its arguments: a test's
    /// stand-in.
    #[cfg(all(unix, any(test, feature = "test-support")))]
    pub fn set_program(&mut self, program: &std::path::Path) {
        self.program = Some(program.into());
    }

    /// Takes or drops the assertion to match `want`; one already so is left.
    pub fn set(&mut self, want: bool) {
        if !want {
            self.held = None;
        } else if self.held.is_none() {
            self.held = self.start();
        }
    }

    #[cfg(not(windows))]
    fn start(&self) -> Option<Hold> {
        let program = self.program.as_ref()?;
        let mut command = std::process::Command::new(program);
        command.args(&self.args).stdin(std::process::Stdio::null());
        // Its own group, so the drop ends `tail` with it.
        #[cfg(target_os = "linux")]
        std::os::unix::process::CommandExt::process_group(&mut command, 0);
        match command.spawn() {
            Ok(child) => Some(Hold(child)),
            Err(e) => {
                log::warn!(
                    "keep awake ({}): {} did not start ({e}); the computer may sleep meanwhile",
                    self.why,
                    program.display()
                );
                None
            }
        }
    }

    #[cfg(windows)]
    #[allow(unsafe_code)]
    fn start(&self) -> Option<Hold> {
        use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
        use windows_sys::Win32::System::Power::{
            PowerCreateRequest, PowerRequestSystemRequired, PowerSetRequest,
        };
        use windows_sys::Win32::System::Threading::{
            POWER_REQUEST_CONTEXT_SIMPLE_STRING, REASON_CONTEXT, REASON_CONTEXT_0,
        };
        if !self.on {
            return None;
        }
        let mut why: Vec<u16> = self.why.encode_utf16().chain([0]).collect();
        let context = REASON_CONTEXT {
            Flags: POWER_REQUEST_CONTEXT_SIMPLE_STRING,
            Reason: REASON_CONTEXT_0 {
                SimpleReasonString: why.as_mut_ptr(),
            },
            ..Default::default()
        };
        // SAFETY: `context` and its string outlive the call, which copies both.
        let request = unsafe { PowerCreateRequest(&context) };
        if request == INVALID_HANDLE_VALUE {
            log::warn!(
                "keep awake ({}): PowerCreateRequest failed; the computer may sleep meanwhile",
                self.why
            );
            return None;
        }
        // SAFETY: `request` is the handle just made.
        if unsafe { PowerSetRequest(request, PowerRequestSystemRequired) } == 0 {
            log::warn!(
                "keep awake ({}): PowerSetRequest failed; the computer may sleep meanwhile",
                self.why
            );
            // SAFETY: `request` is the handle just made, closed once here.
            unsafe { CloseHandle(request) };
            return None;
        }
        Some(Hold(request))
    }
}

/// The holding program's arguments on this platform, tied to this process.
#[cfg(not(windows))]
// Linux reads `why`, macOS `caffeinate`.
#[allow(unused_variables)]
fn args(why: &str, caffeinate: &str) -> Vec<String> {
    let pid = std::process::id();
    #[cfg(target_os = "linux")]
    return vec![
        "--what=idle:sleep".into(),
        "--who=Taji".into(),
        format!("--why={why}"),
        "--mode=block".into(),
        "tail".into(),
        format!("--pid={pid}"),
        "-f".into(),
        "/dev/null".into(),
    ];
    #[cfg(not(target_os = "linux"))]
    vec![caffeinate.into(), "-w".into(), pid.to_string()]
}

/// `name`'s file in a directory of `path`.
#[cfg(any(target_os = "linux", all(test, unix)))]
fn on_path(name: &str, path: Option<&std::ffi::OsStr>) -> Option<PathBuf> {
    std::env::split_paths(path?)
        .map(|dir| dir.join(name))
        .find(|file| file.is_file())
}

/// The assertion, ended when dropped.
#[cfg(not(windows))]
struct Hold(std::process::Child);

#[cfg(not(windows))]
impl Drop for Hold {
    fn drop(&mut self) {
        // A kill of one already gone fails; the wait reaps it either way.
        #[cfg(target_os = "linux")]
        if let Some(group) =
            (i32::try_from(self.0.id()).ok()).and_then(rustix::process::Pid::from_raw)
        {
            let _ = rustix::process::kill_process_group(group, rustix::process::Signal::KILL);
        }
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[cfg(windows)]
struct Hold(windows_sys::Win32::Foundation::HANDLE);

#[cfg(windows)]
#[allow(unsafe_code)]
// SAFETY: a power request handle is a plain kernel handle, usable from any thread.
unsafe impl Send for Hold {}

#[cfg(windows)]
#[allow(unsafe_code)]
impl Drop for Hold {
    fn drop(&mut self) {
        use windows_sys::Win32::Foundation::CloseHandle;
        use windows_sys::Win32::System::Power::{PowerClearRequest, PowerRequestSystemRequired};
        // SAFETY: the handle is this hold's own, closed once.
        unsafe {
            PowerClearRequest(self.0, PowerRequestSystemRequired);
            CloseHandle(self.0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The holder is found on `PATH` as a file, else there is none.
    #[cfg(unix)]
    #[test]
    fn awake_finds_its_program_on_path_or_none() {
        let (empty, has) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let program = has.path().join("systemd-inhibit");
        std::fs::write(&program, "").unwrap();
        let path = std::env::join_paths([empty.path(), has.path()]).unwrap();
        assert_eq!(on_path("systemd-inhibit", Some(&path)), Some(program));
        let path = std::env::join_paths([empty.path()]).unwrap();
        assert_eq!(on_path("systemd-inhibit", Some(&path)), None);
        assert_eq!(on_path("systemd-inhibit", None), None);
    }

    /// One that holds nothing takes nothing, however wanted.
    #[test]
    fn awake_none_holds_nothing() {
        let mut awake = Awake::none("test", "-i");
        awake.set(true);
        assert!(awake.held.is_none());
    }
}
