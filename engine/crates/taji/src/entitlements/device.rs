//! The device that opens the vault's second slot: Touch ID through the
//! `taji-unlock` helper beside the kernel binary on macOS; nothing elsewhere
//! yet. The one place that names an OS. The kernel asks; the 32-byte secret
//! reaches only `vault.rs`, never the wire.

use std::sync::{Mutex, PoisonError};
#[cfg(target_os = "macos")]
use std::time::Duration;

use zeroize::Zeroizing;

use super::vault::DeviceSlot;
use crate::wire::Code;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Kind {
    #[cfg(target_os = "macos")]
    TouchId,
}

impl Kind {
    pub(crate) const fn wire(self) -> &'static str {
        match self {
            #[cfg(target_os = "macos")]
            Self::TouchId => "touchid",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum DeviceError {
    /// No sensor, no helper, or the OS will not ask now.
    Unavailable,
    /// The user or the system dismissed the prompt, or it went unanswered.
    #[cfg(target_os = "macos")]
    Cancelled,
    /// The slot's credential no longer derives: a changed enrolment or
    /// another device's file.
    Invalid,
    #[cfg(target_os = "macos")]
    Failed,
}

impl DeviceError {
    pub(crate) const fn wire(self) -> Code {
        match self {
            Self::Unavailable => Code::DeviceUnavailable,
            #[cfg(target_os = "macos")]
            Self::Cancelled => Code::Cancelled,
            Self::Invalid => Code::DeviceInvalid,
            #[cfg(target_os = "macos")]
            Self::Failed => Code::Vault,
        }
    }
}

/// Whether this build's device slot is bound to Taji's signature.
pub(super) const BOUND: bool = false;

/// An unanswered prompt ends as [`DeviceError::Cancelled`], so `vault_busy`
/// never sticks.
#[cfg(target_os = "macos")]
pub(crate) const ASK: Duration = Duration::from_secs(60);

/// Probed once per boot ([`probe`]); `None` until then.
static KIND: Mutex<Option<Kind>> = Mutex::new(None);

/// Blocks; sets [`kind`].
pub(crate) fn probe() {
    let kind = os::probe();
    *KIND.lock().unwrap_or_else(PoisonError::into_inner) = kind;
    if kind.is_some() && !BOUND {
        log::info!("touch id: unbound on this build (docs/guide/first-session.md)");
    }
}

/// `None` until probed, on an OS with no device here, or with no sensor or
/// no helper.
pub(crate) fn kind() -> Option<Kind> {
    *KIND.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A new credential and its secret: one prompt.
pub(super) fn enroll() -> Result<DeviceSlot, DeviceError> {
    os::enroll()
}

/// The secret `credential_id` answers for `salt`: one prompt.
pub(super) fn derive(
    credential_id: &[u8],
    salt: &[u8; 32],
) -> Result<Zeroizing<[u8; 32]>, DeviceError> {
    os::derive(credential_id, salt)
}

#[cfg(all(test, target_os = "macos"))]
static TEST_HELPER: Mutex<Option<(std::path::PathBuf, Duration)>> = Mutex::new(None);

/// The helper and the ask's deadline every device call uses, `None` the
/// binary's own again; clears [`kind`]. Taken under `vault::SESSION_LOCK` and
/// set back to `None` before it is released.
#[cfg(all(test, target_os = "macos"))]
pub(crate) fn set_test_helper(helper: Option<&std::path::Path>, ask: Duration) {
    *TEST_HELPER.lock().unwrap_or_else(PoisonError::into_inner) =
        helper.map(|helper| (helper.to_path_buf(), ask));
    *KIND.lock().unwrap_or_else(PoisonError::into_inner) = None;
}

/// A shell script at `dir/taji-unlock` running `body` with the helper's
/// arguments, for [`set_test_helper`].
#[cfg(all(test, target_os = "macos"))]
pub(crate) fn stub_helper(dir: &std::path::Path, body: &str) -> std::path::PathBuf {
    use std::os::unix::fs::PermissionsExt as _;
    let path = dir.join("taji-unlock");
    std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).expect("the stub writes");
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).expect("the stub runs");
    path
}

#[cfg(target_os = "macos")]
mod os {
    use std::io::{Read as _, Write as _};
    use std::path::{Path, PathBuf};
    use std::process::{Command, Stdio};
    use std::sync::mpsc;
    use std::time::Duration;

    use zeroize::Zeroizing;

    use super::{ASK, DeviceError, DeviceSlot, Kind};

    fn helper() -> (Option<PathBuf>, Duration) {
        #[cfg(test)]
        if let Some((helper, ask)) = super::TEST_HELPER
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
        {
            return (Some(helper), ask);
        }
        (
            std::env::current_exe().ok().and_then(|exe| beside(&exe)),
            ASK,
        )
    }

    /// The helper beside the real binary, not beside a symlink to it;
    /// absolute, so never a `PATH` search.
    pub(super) fn beside(exe: &Path) -> Option<PathBuf> {
        Some(
            std::fs::canonicalize(exe)
                .ok()?
                .parent()?
                .join("taji-unlock"),
        )
    }

    /// The helper run as `verb` with `input` on its stdin (never argv, which
    /// `ps` shows): its stdout, by its exit's class; killed at the ask's
    /// deadline. Its environment is empty: nothing the kernel holds reaches it.
    fn run(verb: &str, input: &[u8]) -> Result<Zeroizing<Vec<u8>>, DeviceError> {
        let (Some(helper), ask) = helper() else {
            return Err(DeviceError::Unavailable);
        };
        let mut child = Command::new(helper)
            .arg(verb)
            .env_clear()
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|_| DeviceError::Unavailable)?;
        let mut stdin = child.stdin.take().ok_or(DeviceError::Failed)?;
        // Far under a pipe's buffer, so this never waits on the helper. A
        // helper that exited unread is answered by its exit code below.
        if let Err(err) = stdin.write_all(input)
            && err.kind() != std::io::ErrorKind::BrokenPipe
        {
            child.kill().map_err(|_| DeviceError::Failed)?;
            child.wait().map_err(|_| DeviceError::Failed)?;
            return Err(DeviceError::Failed);
        }
        drop(stdin);
        let stdout = child.stdout.take().ok_or(DeviceError::Failed)?;
        let (read, out) = mpsc::channel();
        std::thread::spawn(move || {
            // Room for an enrolment's three lines and read no further, so the
            // secret is never left behind in a buffer a reallocation freed.
            let mut bytes = Zeroizing::new(Vec::with_capacity(4096));
            let _ = read.send(stdout.take(4096).read_to_end(&mut bytes).map(|_| bytes));
        });
        let Ok(read) = out.recv_timeout(ask) else {
            child.kill().map_err(|_| DeviceError::Failed)?;
            child.wait().map_err(|_| DeviceError::Failed)?;
            return Err(DeviceError::Cancelled);
        };
        let code = child.wait().map_err(|_| DeviceError::Failed)?.code();
        let bytes = read.map_err(|_| DeviceError::Failed)?;
        match code {
            Some(0) => Ok(bytes),
            Some(2) => Err(DeviceError::Cancelled),
            Some(3) => Err(DeviceError::Invalid),
            Some(4) => Err(DeviceError::Unavailable),
            _ => Err(DeviceError::Failed),
        }
    }

    pub(super) fn probe() -> Option<Kind> {
        run("check", b"").ok().map(|_| Kind::TouchId)
    }

    pub(super) fn enroll() -> Result<DeviceSlot, DeviceError> {
        let out = run("enroll", b"")?;
        let mut lines = out.split(|b| *b == b'\n');
        let mut line = || lines.next().ok_or(DeviceError::Failed);
        let credential_id = unhex(line()?)?;
        let salt = unhex_32(line()?)?;
        let secret = unhex_32(line()?)?;
        if credential_id.is_empty() {
            return Err(DeviceError::Failed);
        }
        Ok(DeviceSlot {
            credential_id: credential_id.to_vec(),
            salt: *salt,
            secret,
        })
    }

    pub(super) fn derive(
        credential_id: &[u8],
        salt: &[u8; 32],
    ) -> Result<Zeroizing<[u8; 32]>, DeviceError> {
        let input = format!("{}\n{}\n", hex(credential_id), hex(salt));
        let out = run("derive", input.as_bytes())?;
        unhex_32(out.split(|b| *b == b'\n').next().unwrap_or_default())
    }

    fn hex(bytes: &[u8]) -> String {
        bytes.iter().map(|b| format!("{b:02x}")).collect()
    }

    fn unhex(line: &[u8]) -> Result<Zeroizing<Vec<u8>>, DeviceError> {
        let (pairs, odd) = line.as_chunks::<2>();
        if !odd.is_empty() {
            return Err(DeviceError::Failed);
        }
        let mut out = Zeroizing::new(Vec::with_capacity(pairs.len()));
        for pair in pairs {
            let nibble = |c: u8| (c as char).to_digit(16).ok_or(DeviceError::Failed);
            out.push(
                u8::try_from(nibble(pair[0])? << 4 | nibble(pair[1])?)
                    .map_err(|_| DeviceError::Failed)?,
            );
        }
        Ok(out)
    }

    fn unhex_32(line: &[u8]) -> Result<Zeroizing<[u8; 32]>, DeviceError> {
        let bytes = unhex(line)?;
        let mut out = Zeroizing::new([0u8; 32]);
        if bytes.len() != out.len() {
            return Err(DeviceError::Failed);
        }
        out.copy_from_slice(&bytes);
        Ok(out)
    }
}

#[cfg(not(target_os = "macos"))]
mod os {
    use zeroize::Zeroizing;

    use super::{DeviceError, DeviceSlot, Kind};

    pub(super) fn probe() -> Option<Kind> {
        None
    }

    pub(super) fn enroll() -> Result<DeviceSlot, DeviceError> {
        Err(DeviceError::Unavailable)
    }

    pub(super) fn derive(
        _credential_id: &[u8],
        _salt: &[u8; 32],
    ) -> Result<Zeroizing<[u8; 32]>, DeviceError> {
        Err(DeviceError::Unavailable)
    }
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    #[test]
    fn a_symlinked_binary_finds_the_helper_beside_the_real_one() {
        let dir = tempfile::tempdir().unwrap();
        let real = dir.path().join("package");
        std::fs::create_dir(&real).unwrap();
        std::fs::write(real.join("taji"), "").unwrap();
        std::os::unix::fs::symlink(real.join("taji"), dir.path().join("taji")).unwrap();
        assert_eq!(
            super::os::beside(&dir.path().join("taji")),
            Some(std::fs::canonicalize(&real).unwrap().join("taji-unlock"))
        );
    }
}
