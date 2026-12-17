//! The one way Taji hands a URL to the user's default browser or opens a
//! closed-table target for a guided flow: `taji ui`'s vendor links and a
//! brokerage's consent screen go through [`open`], and `POST /verb/flow/open`
//! goes through [`open_target`]. macOS runs `/usr/bin/open`, Windows calls
//! `ShellExecuteW` (no shell, so the `&` of an OAuth query survives, as it
//! would not through `cmd /c start`), and every other OS runs `xdg-open`.

/// One row of the closed table of targets a flow step may open besides an
/// `https://` URL, matching [`taji_plugin::OPEN_TARGETS`].
struct Target {
    name: &'static str,
    argv: &'static [&'static str],
    label: &'static str,
}

const TARGETS: [Target; 3] = [
    Target {
        name: "app:messages",
        argv: &["/usr/bin/open", "-b", "com.apple.MobileSMS"],
        label: "Open Messages",
    },
    Target {
        name: "settings:full-disk-access",
        argv: &[
            "/usr/bin/open",
            "x-apple.systempreferences:com.apple.preference.security?Privacy_AllFiles",
        ],
        label: "Open System Settings",
    },
    Target {
        name: "settings:automation",
        argv: &[
            "/usr/bin/open",
            "x-apple.systempreferences:com.apple.preference.security?Privacy_Automation",
        ],
        label: "Open System Settings",
    },
];

/// Returned when a closed-table target is asked on an OS other than macOS.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Unsupported;

/// Label for a flow step's `open` target: the table's own, else `Open <host>`.
#[must_use]
pub fn label(to: &str) -> String {
    TARGETS.iter().find(|t| t.name == to).map_or_else(
        || format!("Open {}", crate::install::host_of(to)),
        |t| t.label.to_string(),
    )
}

#[derive(Debug, PartialEq, Eq)]
enum TargetAction<'a> {
    Web(&'a str),
    Argv(&'a [&'static str]),
    Refused,
}

fn resolve<'a>(to: &'a str, os: &str) -> Result<TargetAction<'a>, Unsupported> {
    if to.starts_with("https://") {
        return Ok(TargetAction::Web(to));
    }
    if let Some(target) = TARGETS.iter().find(|t| t.name == to) {
        return if os == "macos" {
            Ok(TargetAction::Argv(target.argv))
        } else {
            Err(Unsupported)
        };
    }
    Ok(TargetAction::Refused)
}

/// The started child's pid; a thread of its own waits it out, so its exit leaves no zombie.
fn spawn(program: &str, args: &[&str]) -> Option<u32> {
    let mut child = std::process::Command::new(program)
        .args(args)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .ok()?;
    let pid = child.id();
    std::thread::spawn(move || child.wait());
    Some(pid)
}

/// Opens a flow step's `open` target: an `https://` URL through [`open`], or
/// a closed-table target through `/usr/bin/open` on macOS (`Err(Unsupported)`
/// on any other OS).
pub fn open_target(to: &str) -> Result<bool, Unsupported> {
    match resolve(to, std::env::consts::OS)? {
        TargetAction::Web(url) => Ok(open(url)),
        TargetAction::Argv(argv) => Ok(spawn(argv[0], &argv[1..]).is_some()),
        TargetAction::Refused => Ok(false),
    }
}

/// How this OS hands a URL to the default browser.
#[derive(Debug, PartialEq, Eq)]
enum Opener {
    /// A launcher program that takes the URL as its one argument.
    Program(&'static str),
    /// `ShellExecuteW` with the `open` verb.
    ShellExecute,
}

/// The opener for `os`, as `std::env::consts::OS` spells it.
fn opener(os: &str) -> Opener {
    match os {
        "macos" => Opener::Program("/usr/bin/open"),
        "windows" => Opener::ShellExecute,
        _ => Opener::Program("xdg-open"),
    }
}

/// Only a web page: `ShellExecuteW` and `xdg-open` would as readily run a
/// local program or open a file named by anything else.
fn is_web(url: &str) -> bool {
    url.starts_with("https://") || url.starts_with("http://")
}

/// Hands `url` to the default browser; answers whether the platform took it.
/// Best effort: nothing waits on the browser.
pub fn open(url: &str) -> bool {
    if !is_web(url) {
        return false;
    }
    match opener(std::env::consts::OS) {
        Opener::Program(program) => spawn(program, &[url]).is_some(),
        Opener::ShellExecute => shell_execute(url),
    }
}

/// `ShellExecuteW(NULL, "open", url, NULL, NULL, SW_SHOWNORMAL)`, which answers
/// more than 32 on success (learn.microsoft.com, "ShellExecuteW function",
/// read 2026-09-22). The page asks for COM initialised STA with OLE1 DDE off
/// first, since the verb may run through a COM shell extension; a thread of its
/// own gets that without disturbing the caller's apartment (the caller may
/// already have one).
#[cfg(windows)]
fn shell_execute(url: &str) -> bool {
    use windows_sys::Win32::System::Com::{
        COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoInitializeEx, CoUninitialize,
    };
    use windows_sys::Win32::UI::Shell::ShellExecuteW;
    use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    let wide = |s: &str| s.encode_utf16().chain(Some(0)).collect::<Vec<u16>>();
    let (verb, file) = (wide("open"), wide(url));
    std::thread::spawn(move || {
        // SAFETY: both strings are NUL-terminated UTF-16 that outlive the call;
        // every other pointer is the documented NULL; COM is uninitialised on
        // this same thread only when its initialisation succeeded.
        unsafe {
            let com = CoInitializeEx(
                std::ptr::null(),
                (COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) as u32,
            );
            let answer = ShellExecuteW(
                std::ptr::null_mut(),
                verb.as_ptr(),
                file.as_ptr(),
                std::ptr::null(),
                std::ptr::null(),
                SW_SHOWNORMAL,
            );
            if com >= 0 {
                CoUninitialize();
            }
            answer as isize > 32
        }
    })
    .join()
    .unwrap_or(false)
}

#[cfg(not(windows))]
fn shell_execute(_url: &str) -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A sign-in's page opens through the platform's own opener; `/usr/bin/open` is macOS alone.
    #[test]
    fn each_os_has_its_own_opener() {
        assert_eq!(opener("macos"), Opener::Program("/usr/bin/open"));
        assert_eq!(opener("linux"), Opener::Program("xdg-open"));
        assert_eq!(opener("freebsd"), Opener::Program("xdg-open"));
        assert_eq!(opener("windows"), Opener::ShellExecute);
    }

    #[cfg(unix)]
    #[test]
    fn a_spawned_opener_leaves_no_zombie() {
        let pid = spawn("/bin/sh", &["-c", "exit 0"]).expect("sh starts") as libc::pid_t;
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        // SAFETY: signal 0 sends nothing; it only asks whether `pid` names a process, a zombie included.
        while unsafe { libc::kill(pid, 0) } == 0 {
            assert!(
                std::time::Instant::now() < deadline,
                "pid {pid} is a zombie"
            );
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    }

    #[test]
    fn only_a_web_page_is_opened() {
        assert!(is_web("https://robinhood.com/oauth?a=1&b=2"));
        assert!(is_web("http://127.0.0.1:7780/app/"));
        for url in [
            "file:///etc/passwd",
            r"C:\Windows\System32\calc.exe",
            "calc",
            "javascript:alert(1)",
            "",
        ] {
            assert!(!is_web(url), "{url}");
            assert!(!open(url), "{url}");
        }
    }

    #[test]
    fn closed_table_matches_open_targets_and_refuses_off_macos() {
        assert_eq!(TARGETS.len(), taji_plugin::OPEN_TARGETS.len());
        for name in taji_plugin::OPEN_TARGETS {
            assert!(TARGETS.iter().any(|t| t.name == name), "missing {name}");
        }
        assert_eq!(
            resolve("app:messages", "macos"),
            Ok(TargetAction::Argv(&[
                "/usr/bin/open",
                "-b",
                "com.apple.MobileSMS"
            ]))
        );
        assert_eq!(
            resolve("settings:full-disk-access", "macos"),
            Ok(TargetAction::Argv(&[
                "/usr/bin/open",
                "x-apple.systempreferences:com.apple.preference.security?Privacy_AllFiles"
            ]))
        );
        assert_eq!(
            resolve("settings:automation", "macos"),
            Ok(TargetAction::Argv(&[
                "/usr/bin/open",
                "x-apple.systempreferences:com.apple.preference.security?Privacy_Automation"
            ]))
        );
        assert_eq!(label("app:messages"), "Open Messages");
        assert_eq!(label("settings:full-disk-access"), "Open System Settings");
        assert_eq!(label("settings:automation"), "Open System Settings");
        assert_eq!(label("https://example.com/signup"), "Open example.com");

        for name in taji_plugin::OPEN_TARGETS {
            for os in ["linux", "windows"] {
                assert_eq!(resolve(name, os), Err(Unsupported), "{name} on {os}");
            }
        }
        for os in ["macos", "linux", "windows"] {
            assert_eq!(
                resolve("https://example.com/signup", os),
                Ok(TargetAction::Web("https://example.com/signup"))
            );
        }
        assert_eq!(
            resolve("http://example.com", "macos"),
            Ok(TargetAction::Refused)
        );
        assert_eq!(
            resolve("file:///etc/passwd", "macos"),
            Ok(TargetAction::Refused)
        );
    }
}
