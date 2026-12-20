//! The device that opens the vault's second slot and asks the person before
//! a live link ([`prove`]): Touch ID through the
//! `taji-unlock` helper beside the kernel binary on macOS; Windows Hello in
//! the kernel itself on Windows 11 24H2 or later, its prompt owned by the
//! foreground window; nothing on Linux. The one place that names an OS. The
//! kernel asks; the 32-byte secret reaches only `vault.rs`, never the wire.

use std::sync::{Mutex, PoisonError};
#[cfg(any(target_os = "macos", target_os = "windows"))]
use std::time::Duration;

use zeroize::Zeroizing;

use super::vault::DeviceSlot;
use crate::wire::Code;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Kind {
    #[cfg(target_os = "macos")]
    TouchId,
    #[cfg(target_os = "windows")]
    Hello,
}

impl Kind {
    pub(crate) const fn wire(self) -> &'static str {
        match self {
            #[cfg(target_os = "macos")]
            Self::TouchId => "touchid",
            #[cfg(target_os = "windows")]
            Self::Hello => "hello",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum DeviceError {
    /// No sensor, no helper, or the OS will not ask now.
    Unavailable,
    /// The user or the system dismissed the prompt, or it went unanswered.
    #[cfg(any(target_os = "macos", target_os = "windows", test))]
    Cancelled,
    /// The slot's credential no longer derives: a changed enrolment or
    /// another device's file.
    Invalid,
    #[cfg(any(target_os = "macos", target_os = "windows"))]
    Failed,
}

impl DeviceError {
    pub(crate) const fn wire(self) -> Code {
        match self {
            Self::Unavailable => Code::DeviceUnavailable,
            #[cfg(any(target_os = "macos", target_os = "windows", test))]
            Self::Cancelled => Code::Cancelled,
            Self::Invalid => Code::DeviceInvalid,
            #[cfg(any(target_os = "macos", target_os = "windows"))]
            Self::Failed => Code::Vault,
        }
    }
}

/// Whether this build's device slot is bound to Taji's signature.
pub(super) const BOUND: bool = false;

/// An unanswered prompt ends as [`DeviceError::Cancelled`], so `vault_busy`
/// never sticks.
#[cfg(any(target_os = "macos", target_os = "windows"))]
pub(crate) const ASK: Duration = Duration::from_secs(60);

/// Probed once per boot ([`probe`]); `None` until then.
static KIND: Mutex<Option<Kind>> = Mutex::new(None);

/// Blocks; sets [`kind`].
pub(crate) fn probe() {
    let kind = os::probe();
    *KIND.lock().unwrap_or_else(PoisonError::into_inner) = kind;
    if let Some(kind) = kind
        && !BOUND
    {
        log::info!(
            "{}: unbound on this build (docs/guide/first-session.md)",
            kind.wire()
        );
    }
}

/// `None` until probed, on an OS with no device here, or with no sensor or
/// no helper.
pub(crate) fn kind() -> Option<Kind> {
    *KIND.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Ends the prompt in flight, if any: its ask then fails, and a link cancel
/// has already let it go. Windows Hello's prompt stays to its own end.
pub(crate) fn dismiss() {
    #[cfg(target_os = "macos")]
    os::dismiss();
}

/// A new credential and its secret: one prompt.
pub(super) fn enroll() -> Result<DeviceSlot, DeviceError> {
    os::enroll()
}

/// The secret `credential_id` answers for `salt`. Windows Hello's key can
/// sign with no prompt shown (I-223), so a derive is no proof anyone is
/// present: [`prove`] is.
pub(super) fn derive(
    credential_id: &[u8],
    salt: &[u8; 32],
) -> Result<Zeroizing<[u8; 32]>, DeviceError> {
    #[cfg(test)]
    if let Some(fake) = fake() {
        return fake.derived.map(Zeroizing::new);
    }
    os::derive(credential_id, salt)
}

/// The person at the device, asked now: one prompt every call. Touch ID
/// derives through `credential_id`, each in a new helper process; Windows
/// asks its consent prompt, not the slot's key.
pub(super) fn prove(credential_id: &[u8], salt: &[u8; 32]) -> Result<(), DeviceError> {
    #[cfg(test)]
    if let Some(fake) = fake() {
        fake.proves
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        return fake.proved;
    }
    os::prove(credential_id, salt)
}

/// A device answered in-process on every OS, each prompt counted.
#[cfg(test)]
pub(crate) struct Fake {
    pub(crate) proved: Result<(), DeviceError>,
    pub(crate) derived: Result<[u8; 32], DeviceError>,
    pub(crate) proves: std::sync::atomic::AtomicUsize,
}

#[cfg(test)]
static FAKE: Mutex<Option<std::sync::Arc<Fake>>> = Mutex::new(None);

/// The device every call asks, `None` the OS's again. Taken under
/// `vault::SESSION_LOCK` and set back to `None` before it is released.
#[cfg(test)]
pub(crate) fn set_fake(fake: Option<std::sync::Arc<Fake>>) {
    *FAKE.lock().unwrap_or_else(PoisonError::into_inner) = fake;
}

#[cfg(test)]
fn fake() -> Option<std::sync::Arc<Fake>> {
    FAKE.lock().unwrap_or_else(PoisonError::into_inner).clone()
}

/// Windows Hello's slot secret: SHA-256 of the key's signature over the salt.
#[cfg(any(target_os = "windows", test))]
fn hello_secret(signature: &[u8]) -> Zeroizing<[u8; 32]> {
    use sha2::Digest as _;
    Zeroizing::new(sha2::Sha256::digest(signature).into())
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
    let path = dir.join("taji-unlock");
    taji_plugin::script::write_script(&path, &format!("#!/bin/sh\n{body}\n"));
    path
}

#[cfg(target_os = "macos")]
mod os {
    use std::io::{Read as _, Write as _};
    use std::path::{Path, PathBuf};
    use std::process::{Command, Stdio};
    use std::sync::{Mutex, PoisonError, mpsc};
    use std::time::Duration;

    use zeroize::Zeroizing;

    use super::{ASK, DeviceError, DeviceSlot, Kind};

    /// The asking helper's pid, cleared before it is reaped: until then the
    /// pid is still the child's, so [`dismiss`] never signals a stranger.
    static ASKING: Mutex<Option<u32>> = Mutex::new(None);

    pub(super) fn dismiss() {
        if let Some(pid) = *ASKING.lock().unwrap_or_else(PoisonError::into_inner) {
            // SAFETY: a plain signal to our own unreaped child.
            unsafe { libc::kill(pid.cast_signed(), libc::SIGKILL) };
        }
    }

    fn reap(child: &mut std::process::Child) -> std::io::Result<std::process::ExitStatus> {
        *ASKING.lock().unwrap_or_else(PoisonError::into_inner) = None;
        child.wait()
    }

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
        *ASKING.lock().unwrap_or_else(PoisonError::into_inner) = Some(child.id());
        let mut stdin = child.stdin.take().ok_or(DeviceError::Failed)?;
        // Far under a pipe's buffer, so this never waits on the helper. A
        // helper that exited unread is answered by its exit code below.
        if let Err(err) = stdin.write_all(input)
            && err.kind() != std::io::ErrorKind::BrokenPipe
        {
            child.kill().map_err(|_| DeviceError::Failed)?;
            reap(&mut child).map_err(|_| DeviceError::Failed)?;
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
            reap(&mut child).map_err(|_| DeviceError::Failed)?;
            return Err(DeviceError::Cancelled);
        };
        let code = reap(&mut child).map_err(|_| DeviceError::Failed)?.code();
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

    pub(super) fn prove(credential_id: &[u8], salt: &[u8; 32]) -> Result<(), DeviceError> {
        derive(credential_id, salt).map(drop)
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

#[cfg(target_os = "windows")]
mod os {
    use std::sync::mpsc;

    use windows_core::{Array, Interface as _, RuntimeType};
    use windows_future::IAsyncOperation;
    use zeroize::{Zeroize as _, Zeroizing};

    use super::super::hello::{
        CryptographicBuffer, IKeyCredentialManagerCreateWithWindowStatics,
        IKeyCredentialWithWindow, IUserConsentVerifierInterop, KeyCredential,
        KeyCredentialCreationOption, KeyCredentialManager, KeyCredentialStatus,
        UserConsentVerificationResult, UserConsentVerifier, WindowId,
    };
    use super::{ASK, DeviceError, DeviceSlot, Kind, hello_secret};

    /// Every key Taji names starts so; a slot naming anything else is another
    /// device's, such as a Mac's Secure Enclave handle.
    const PREFIX: &str = "taji-vault-";

    fn failed(_: windows_core::Error) -> DeviceError {
        DeviceError::Failed
    }

    /// The prompt's owner: the window the user just clicked in, or whatever
    /// is in front of a headless kernel.
    fn foreground() -> Result<*mut core::ffi::c_void, DeviceError> {
        // SAFETY: takes nothing and returns a handle, null when no window is in front.
        let hwnd = unsafe { windows_sys::Win32::UI::WindowsAndMessaging::GetForegroundWindow() };
        if hwnd.is_null() {
            return Err(DeviceError::Unavailable);
        }
        Ok(hwnd)
    }

    fn window() -> Result<WindowId, DeviceError> {
        Ok(WindowId {
            value: foreground()?.addr() as u64,
        })
    }

    /// `op`'s result, the op cancelled once [`ASK`] passes unanswered.
    fn ask<T: RuntimeType + Send + 'static>(op: IAsyncOperation<T>) -> Result<T, DeviceError> {
        let (tx, rx) = mpsc::channel();
        op.when(move |result| {
            let _ = tx.send(result);
        })
        .map_err(failed)?;
        let Ok(result) = rx.recv_timeout(ASK) else {
            let _ = op.Cancel();
            return Err(DeviceError::Cancelled);
        };
        result.map_err(failed)
    }

    fn status(status: KeyCredentialStatus) -> Result<(), DeviceError> {
        match status {
            KeyCredentialStatus::Success => Ok(()),
            KeyCredentialStatus::SecurityDeviceLocked
            | KeyCredentialStatus::AlgorithmNotSupported => Err(DeviceError::Unavailable),
            KeyCredentialStatus::UserCanceled | KeyCredentialStatus::UserPrefersPassword => {
                Err(DeviceError::Cancelled)
            }
            KeyCredentialStatus::NotFound => Err(DeviceError::Invalid),
            _ => Err(DeviceError::Failed),
        }
    }

    fn sign(
        credential: &KeyCredential,
        salt: &[u8; 32],
    ) -> Result<Zeroizing<[u8; 32]>, DeviceError> {
        let credential = credential
            .cast::<IKeyCredentialWithWindow>()
            .map_err(|_| DeviceError::Unavailable)?;
        let salt = CryptographicBuffer::CreateFromByteArray(salt).map_err(failed)?;
        let signed = ask(credential
            .RequestSignForWindowAsync(window()?, &salt)
            .map_err(failed)?)?;
        status(signed.Status().map_err(failed)?)?;
        let mut signature = Array::<u8>::new();
        CryptographicBuffer::CopyToByteArray(&signed.Result().map_err(failed)?, &mut signature)
            .map_err(failed)?;
        if signature.is_empty() {
            return Err(DeviceError::Failed);
        }
        let secret = hello_secret(&signature);
        signature.zeroize();
        Ok(secret)
    }

    pub(super) fn probe() -> Option<Kind> {
        // Never prompts.
        let supported = KeyCredentialManager::IsSupportedAsync()
            .and_then(|op| op.join())
            .unwrap_or(false);
        let parented = windows_core::factory::<
            KeyCredentialManager,
            IKeyCredentialManagerCreateWithWindowStatics,
        >()
        .is_ok();
        (supported && parented).then_some(Kind::Hello)
    }

    pub(super) fn enroll() -> Result<DeviceSlot, DeviceError> {
        let mut key = [0u8; 16];
        rand::fill(&mut key);
        let name = format!(
            "{PREFIX}{}",
            key.iter().map(|b| format!("{b:02x}")).collect::<String>()
        );
        let mut salt = [0u8; 32];
        rand::fill(&mut salt);
        let created = ask(KeyCredentialManager::RequestCreateForWindowAsync(
            window()?,
            &name,
            KeyCredentialCreationOption::FailIfExists,
        )
        .map_err(|_| DeviceError::Unavailable)?)?;
        // At a create, `NotFound` is a machine with no Windows Hello sign-in to make the key under, not a slot.
        match created.Status().map_err(failed)? {
            KeyCredentialStatus::NotFound => return Err(DeviceError::Unavailable),
            created => status(created)?,
        }
        let secret = sign(&created.Credential().map_err(failed)?, &salt)?;
        Ok(DeviceSlot {
            credential_id: name.into_bytes(),
            salt,
            secret,
        })
    }

    /// The consent prompt, not the slot's key, which signed with no prompt
    /// shown minutes after the last Hello approval (I-223).
    /// Each `Unavailable` names its step and HRESULT in the log: the wire's
    /// `device_unavailable` cannot tell them apart (I-274).
    pub(super) fn prove(_credential_id: &[u8], _salt: &[u8; 32]) -> Result<(), DeviceError> {
        let unavailable = |step: &'static str| {
            move |err: windows_core::Error| {
                log::warn!("hello: the device refused at {step} ({})", err.code());
                DeviceError::Unavailable
            }
        };
        let interop = windows_core::factory::<UserConsentVerifier, IUserConsentVerifierInterop>()
            .map_err(unavailable("the verifier's factory"))?;
        let message = windows_core::HSTRING::from("Turn on live trading in Taji");
        let window = foreground().inspect_err(|_| {
            log::warn!("hello: the device refused at the foreground window (none in front)");
        })?;
        // SAFETY: a live window handle and a message that outlives the call.
        let verifying = unsafe {
            interop.RequestVerificationForWindowAsync::<
                IAsyncOperation<UserConsentVerificationResult>,
            >(window.cast(), &message)
        }
        .map_err(unavailable("RequestVerificationForWindowAsync"))?;
        match ask(verifying)? {
            UserConsentVerificationResult::Verified => Ok(()),
            UserConsentVerificationResult::Canceled => Err(DeviceError::Cancelled),
            UserConsentVerificationResult::DeviceNotPresent
            | UserConsentVerificationResult::NotConfiguredForUser
            | UserConsentVerificationResult::DisabledByPolicy
            | UserConsentVerificationResult::DeviceBusy => Err(DeviceError::Unavailable),
            _ => Err(DeviceError::Failed),
        }
    }

    pub(super) fn derive(
        credential_id: &[u8],
        salt: &[u8; 32],
    ) -> Result<Zeroizing<[u8; 32]>, DeviceError> {
        let name = std::str::from_utf8(credential_id)
            .ok()
            .filter(|name| name.starts_with(PREFIX))
            .ok_or(DeviceError::Invalid)?;
        let opened = ask(KeyCredentialManager::OpenAsync(name).map_err(failed)?)?;
        status(opened.Status().map_err(failed)?)?;
        sign(&opened.Credential().map_err(failed)?, salt)
    }
}

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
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

    pub(super) fn prove(_credential_id: &[u8], _salt: &[u8; 32]) -> Result<(), DeviceError> {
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

#[cfg(test)]
mod hello_tests {
    /// Pins the stored format: a changed derivation turns every enrolled
    /// Windows slot into `device_invalid`.
    #[test]
    fn the_hello_secret_is_sha256_of_the_signature() {
        let secret = super::hello_secret(&(0..=255u8).collect::<Vec<_>>());
        assert_eq!(
            secret
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect::<String>(),
            "40aff2e9d2d8922e47afd4648e6967497158785fbd1da870e7110266bf944880"
        );
    }
}
