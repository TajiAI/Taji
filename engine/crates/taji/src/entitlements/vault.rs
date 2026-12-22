//! The device vault's session: sealed under a password Taji mints once and
//! shows once, unlocked until the absolute TTL locks it.
//!
//! Every credential this app stores is a record in the one `taji-secrets`
//! vault, which the minted password always opens, and this device's sensor too
//! once a slot is enrolled; there is no OS keychain anywhere under this. An unlock puts the open vault (its DEK, never the
//! password) in `SESSION`; every vault op reads through it. A lock zeroizes
//! that DEK in place for every holder, and an op in flight finishes first:
//! both take the vault's own guard.
//!
//! The session ends `ttl_hours` after the unlock, never extended
//! (`<state dir>/vault.json`, `vault/ttl`); it may be off. [`tick`](crate::entitlements::vault::tick) is the
//! re-lock, run by a kernel thread every [`TICK`](crate::entitlements::vault::TICK).
//!
//! The device slot ([`device`](crate::entitlements::device): Touch ID on macOS,
//! Windows Hello on Windows) opens the same session. The kernel asks the device
//! on a derive's blocking thread, and the secret it answers never leaves this
//! process. A vault sealed without a
//! device opens by the password alone until [`Derive::EnrollDevice`](crate::entitlements::vault::Derive::EnrollDevice) adds one.

use crate::wire::Code;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex, PoisonError};
use std::time::{Duration, SystemTime};

use taji_brokerage::egress::{Egress, Keep};
use taji_secrets::{
    ProviderId, SecretBytes, UnlockedVault, VaultError, VaultHandle, mint_passphrase,
};
use taji_types::Venue;
use zeroize::Zeroizing;

use taji_persist::state_dir;

use super::device;

/// Written after the vault is sealed, never before: its presence is what the
/// `link` node reads as "this device has a vault password", without opening
/// anything.
const SEALED_MARKER: &str = "secrets/vault.sealed";
pub(crate) const VAULT_FILE: &str = "secrets/vault.taji";
const MARKER_SUBDIR: &str = "sources";
/// `TAJI_DEV_UNLOCK`'s copy of the device slot's secret: whoever reads the
/// state dir opens the vault, so only a test state's.
const DEV_UNLOCK: &str = "secrets/dev-unlock";
/// The credential id of the slot a dev mint seals in software: no device
/// holds it, so nothing proves the person through it.
const DEV_CREDENTIAL: &[u8] = b"taji-dev-unlock";
/// `{"ttl_hours": 12 | null}`; absent is [`TTL_HOURS`].
const SETTINGS: &str = "vault.json";

/// The absolute TTL from the unlock, unless `vault.json` turns it off.
pub const TTL_HOURS: u64 = 12;
/// How often the re-lock thread reads the clock.
pub const TICK: Duration = Duration::from_secs(30);

struct Session {
    vault: Arc<UnlockedVault>,
    dir: PathBuf,
    unlocked_at: SystemTime,
}

/// The open vault, for this run only. `None` at boot; set by a mint or an
/// unlock; ended by a lock, a forget or [`tick`].
static SESSION: Mutex<Option<Session>> = Mutex::new(None);

/// The process's one table of logins, which every hub admits its data keys
/// and sign-ins into and the link's check admits a key it asks about into; it
/// outlives a fresh hub, so login ids and the budgets keyed on them do too. A
/// refresh token a vendor rotates is written back through [`Kept`].
static EGRESS: LazyLock<Egress> = LazyLock::new(|| Egress::keeping(Arc::new(Kept)));

/// The session's vault, handed a sealed login's fields, writes them into the
/// sign-in sealed under `plugin`, whichever of the login's records (a link's,
/// a check's, a bound row's) the write is for: the OAuth record's
/// `refresh_token` is replaced while it still holds a refresh token this
/// login replaced, and nothing else is written.
struct Kept;

impl Keep for Kept {
    fn keep(
        &self,
        plugin: &str,
        _record: &str,
        fields: &[(String, Zeroizing<String>)],
        was: &[(String, Zeroizing<String>)],
    ) -> bool {
        const REFRESH: &str = "refresh_token";
        // Cloned out, so `SESSION` is not held across the vault's own guard.
        let vault = held().as_ref().map(|s| Arc::clone(&s.vault));
        let Some((_, refresh)) = fields.iter().find(|(name, _)| name == REFRESH) else {
            return true;
        };
        let Ok(id) = ProviderId::new(plugin) else {
            return true;
        };
        let Some(vault) = vault else {
            return false;
        };
        let replaced: Vec<&str> = (was.iter())
            .filter(|(name, _)| name == REFRESH)
            .map(|(_, v)| v.as_str())
            .collect();
        taji_secrets::oauth::keep_refresh(&vault, &id, refresh, &replaced)
    }
}

#[must_use]
pub fn egress() -> Egress {
    EGRESS.clone()
}

/// `SESSION` is process-global, so every test that moves it runs one at a
/// time — the `link` node's own tests included, which is why this lock lives
/// here rather than in a test module.
#[cfg(test)]
pub(crate) static SESSION_LOCK: Mutex<()> = Mutex::new(());

/// Whether this device has a vault and whether this run holds it open.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, schemars::JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum VaultState {
    /// No Taji-sealed vault on this device yet — the surface offers to mint.
    Unsealed,
    /// Sealed, and this run holds no open vault.
    Locked,
    /// Sealed, and this run holds it open.
    Unlocked,
}

impl VaultState {
    /// The state's word, as it serializes; a plugin's refusal may say it.
    #[must_use]
    pub const fn wire(self) -> &'static str {
        match self {
            Self::Unsealed => "unsealed",
            Self::Locked => "locked",
            Self::Unlocked => "unlocked",
        }
    }
}

/// What an unlock or a rekey refuses with. Payload-free, like every error in
/// the vault crate: a wrong password must never carry the password.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnlockError {
    WrongPassword,
    /// Nothing is sealed, so there is nothing to unlock.
    NotSealed,
    /// Sealed, and this run holds no open vault — so there is nothing open to
    /// re-seal under a new password.
    Locked,
    Vault,
    /// Sealed, and the vault's file is gone.
    Missing,
    /// The vault's file does not read as one.
    Damaged,
    /// Sealed with no device slot.
    NoDevice,
    /// The device refused, in its wire word ([`device::DeviceError::wire`]).
    Device(Code),
}

pub fn state() -> VaultState {
    state_at(&dir())
}

#[cfg(test)]
thread_local! {
    static TEST_DIR: std::cell::RefCell<Option<PathBuf>> = const { std::cell::RefCell::new(None) };
}

/// The state dir every vault op here reads: the process's, or a kernel
/// test's own on its thread (`set_test_dir`), so no test's vault verb
/// reaches the developer's.
#[must_use]
pub fn dir() -> PathBuf {
    #[cfg(test)]
    if let Some(dir) = TEST_DIR.with(|dir| dir.borrow().clone()) {
        return dir;
    }
    state_dir()
}

/// [`dir`] on this thread, `None` the process's again.
#[cfg(test)]
pub(crate) fn set_test_dir(dir: Option<&Path>) {
    TEST_DIR.with(|held| *held.borrow_mut() = dir.map(Path::to_path_buf));
}

/// The vault every op reads through, or `None` when this run holds none — in
/// which case the op does not run at all. There is no second way in.
pub fn session() -> Option<Arc<UnlockedVault>> {
    held().as_ref().map(|s| Arc::clone(&s.vault))
}

fn held() -> std::sync::MutexGuard<'static, Option<Session>> {
    SESSION.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The pair this device holds for `venue`, for the reads that are not order
/// flow — bars, the calendar, the tier probe. The venue's own record first and
/// the live one second: a data read is the same either way, so a device that
/// linked only a funded key still paints a chart.
///
/// The same read the trading arms perform at boot, so calling it changes no
/// boot-prompt posture: an absent record is a promptless header check, and a
/// sealed vault opens only through the session this run already holds.
pub fn venue_keys(venue: Venue) -> Option<taji_secrets::pair::KeyPair> {
    let vault = session();
    [taji_trading::Env::Paper, taji_trading::Env::Live]
        .into_iter()
        .find_map(|env| venue_keys_at(&dir(), venue, env, vault.as_deref()))
}

/// Each Gateway a link to one of `venues` sealed, paper and live, as `host:port`
/// with its venue: where that venue takes orders on the user's login.
pub fn sealed_gateways(venues: impl IntoIterator<Item = Venue>) -> Vec<(String, Venue)> {
    let vault = session();
    let gateway = |venue: &Venue| {
        let link = taji_trading::venues::facts(*venue).link;
        link.is_some_and(|link| link.method == taji_plugin::vendor::LinkMethod::Gateway)
    };
    (venues.into_iter().filter(gateway))
        .flat_map(|venue| {
            [taji_trading::Env::Paper, taji_trading::Env::Live]
                .into_iter()
                .filter_map(|env| venue_keys_at(&dir(), venue, env, vault.as_deref()))
                .map(move |pair| (pair.key().to_string(), venue))
                .collect::<Vec<_>>()
        })
        .collect()
}

fn venue_keys_at(
    state_dir: &std::path::Path,
    venue: Venue,
    env: taji_trading::Env,
    vault: Option<&UnlockedVault>,
) -> Option<taji_secrets::pair::KeyPair> {
    taji_secrets::pair::read(
        state_dir,
        taji_trading::config::key_record(env, venue)?,
        taji_trading::config::env_pair(env, venue),
        vault,
    )
}

/// A device credential, the salt it was asked with and the secret it
/// answered: what the second slot is sealed with. No `Debug`: it holds the
/// secret. Derives nothing itself.
pub(crate) struct DeviceSlot {
    pub credential_id: Vec<u8>,
    pub salt: [u8; 32],
    pub secret: Zeroizing<[u8; 32]>,
}

/// A vault verb's Argon2id derive (64 MiB, t 3: seconds in a debug build)
/// with the wrap and the file write it guards: the work the kernel runs on a
/// blocking thread, never its loop. `taji-secrets`' two-part critical section
/// stays whole inside [`Derive::run`]; what it opened is seated on the loop
/// ([`seat_sealed`], [`seat_unlocked`]), where a lock that raced it can
/// still drop it.
pub enum Derive {
    /// Seal this device's vault under `password` (minted when `None`) and,
    /// with `device`, a slot the device enrols first; `existing` is the open
    /// vault a re-wrap needs. With `dev`, the slot is software's instead
    /// ([`DEV_CREDENTIAL`]), its secret kept as [`DEV_UNLOCK`] keeps one.
    Mint {
        existing: Option<Arc<UnlockedVault>>,
        password: Option<Zeroizing<String>>,
        device: bool,
        dev: bool,
    },
    Unlock {
        password: Zeroizing<String>,
    },
    /// Open the vault through its device slot: one prompt, none with `dev`
    /// once [`DEV_UNLOCK`] remembers the secret.
    UnlockDevice {
        dev: bool,
    },
    /// The person at the device before a live link: one prompt, nothing
    /// opened or written.
    ProveDevice,
    /// Replace `open`'s device slot with one the device enrols now: the
    /// backup `password` proven first, then one prompt, then the write.
    EnrollDevice {
        open: Option<Arc<UnlockedVault>>,
        password: Option<Zeroizing<String>>,
    },
    /// Re-seal `open`, this run's vault, under `password`. The records and the
    /// DEK are untouched — only the wrap — so nothing stored has to be
    /// re-linked, the old password stops opening it, and the session stays
    /// open. `current`, the backup password, is proven first.
    Rekey {
        open: Option<Arc<UnlockedVault>>,
        current: Option<Zeroizing<String>>,
        password: Zeroizing<String>,
    },
    /// Whether `password`, the backup password, opens `open`'s password slot:
    /// nothing written, the session and its lock clock untouched.
    Prove {
        open: Option<Arc<UnlockedVault>>,
        password: Option<Zeroizing<String>>,
    },
}

/// What a [`Derive`] answered: the vault it opened and, for a mint, the
/// password for the one screen that shows it.
pub enum Derived {
    Minted(Result<(Arc<UnlockedVault>, Zeroizing<String>), Code>),
    Unlocked(Result<Arc<UnlockedVault>, UnlockError>),
    Enrolled(Result<(), Code>),
    Rekeyed(Result<(), UnlockError>),
    Proven(Result<(), UnlockError>),
    DeviceProven(Result<(), Code>),
}

/// Redacted: a minted password rides inside a derived-`Debug` event.
impl std::fmt::Debug for Derived {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Minted(_) => "Derived::Minted(<redacted>)",
            Self::Unlocked(_) => "Derived::Unlocked(<redacted>)",
            Self::Enrolled(_) => "Derived::Enrolled(<redacted>)",
            Self::Rekeyed(_) => "Derived::Rekeyed(<redacted>)",
            Self::Proven(_) => "Derived::Proven(<redacted>)",
            Self::DeviceProven(_) => "Derived::DeviceProven(<redacted>)",
        })
    }
}

impl Derive {
    /// Blocks for the derive: a blocking thread's to call.
    #[must_use]
    pub fn run(self, dir: &Path) -> Derived {
        match self {
            Self::Mint {
                existing,
                password,
                device,
                dev,
            } => {
                let password = password.as_deref().map(String::as_str);
                Derived::Minted(if dev {
                    seal_dev_at(dir, existing, password)
                } else {
                    // A refused ask seals nothing.
                    device
                        .then(device::enroll)
                        .transpose()
                        .map_err(device::DeviceError::wire)
                        .and_then(|slot| seal_vault_at(dir, existing, password, slot))
                })
            }
            Self::Unlock { password } => Derived::Unlocked(unlock_vault_at(dir, &password)),
            Self::UnlockDevice { dev } => Derived::Unlocked(unlock_device_at(dir, dev)),
            Self::ProveDevice => Derived::DeviceProven(prove_device_at(dir)),
            Self::EnrollDevice { open, password } => Derived::Enrolled(enroll_device_at(
                dir,
                open,
                password.as_deref().map(String::as_str),
            )),
            Self::Rekey {
                open,
                current,
                password,
            } => Derived::Rekeyed(rekey_with(
                dir,
                open,
                current.as_deref().map(String::as_str),
                &password,
            )),
            Self::Prove { open, password } => Derived::Proven(
                proven(dir, open, password.as_deref().map(String::as_str)).map(drop),
            ),
        }
    }

    /// What this derive answers when it panicked: the verb's own `vault`
    /// refusal, so its caller is answered and the slot freed.
    #[must_use]
    pub fn failed(&self) -> Derived {
        match self {
            Self::Mint { .. } => Derived::Minted(Err(Code::Vault)),
            Self::Unlock { .. } | Self::UnlockDevice { .. } => {
                Derived::Unlocked(Err(UnlockError::Vault))
            }
            Self::ProveDevice => Derived::DeviceProven(Err(Code::Vault)),
            Self::EnrollDevice { .. } => Derived::Enrolled(Err(Code::Vault)),
            Self::Rekey { .. } => Derived::Rekeyed(Err(UnlockError::Vault)),
            Self::Prove { .. } => Derived::Proven(Err(UnlockError::Vault)),
        }
    }
}

/// Whether a device slot is enrolled: a header read, never a prompt.
pub(crate) fn device_at(dir: &Path) -> bool {
    VaultHandle::open(dir).is_ok_and(|handle| handle.device().is_some())
}

/// The lost-password path: the vault, its seal, and every presence marker go,
/// so the surface can offer a fresh mint.
pub fn forget_everything() -> io::Result<()> {
    forget_at(&dir())
}

/// End the session: its DEK is zeroized for every holder, after any op in
/// flight.
pub fn lock_session() {
    if let Some(session) = held().take() {
        session.vault.lock();
    }
}

fn open_session(dir: &Path, vault: Arc<UnlockedVault>) {
    let now = taji_types::clock::system_now();
    let mut held = held();
    let vault = match held.take() {
        // An unlock while open proves the user again: the clock restarts and
        // every holder keeps the vault it holds.
        Some(open) if open.dir == dir => open.vault,
        Some(other) => {
            other.vault.lock();
            vault
        }
        None => vault,
    };
    *held = Some(Session {
        vault,
        dir: dir.to_path_buf(),
        unlocked_at: now,
    });
}

/// One `vault.json` setting: `default` when the file or the key is absent or
/// unreadable, `None` when the user turned it off.
fn setting_at(dir: &Path, key: &str, default: u64) -> Option<u64> {
    let Ok(text) = std::fs::read_to_string(dir.join(SETTINGS)) else {
        return Some(default);
    };
    match serde_json::from_str::<serde_json::Value>(&text)
        .ok()
        .and_then(|v| v.get(key).cloned())
    {
        Some(serde_json::Value::Null) => None,
        Some(value) => value.as_u64().or(Some(default)),
        None => Some(default),
    }
}

/// Write one `vault.json` setting, keeping the others.
fn set_setting_at(dir: &Path, key: &str, value: Option<u64>) -> io::Result<()> {
    std::fs::create_dir_all(dir)?;
    let mut settings = std::fs::read_to_string(dir.join(SETTINGS))
        .ok()
        .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok())
        .filter(serde_json::Value::is_object)
        .unwrap_or_else(|| serde_json::json!({}));
    settings[key] = serde_json::json!(value);
    std::fs::write(dir.join(SETTINGS), settings.to_string())
}

/// The absolute TTL `vault.json` sets: [`TTL_HOURS`] when absent or unreadable,
/// `None` when the user turned it off.
pub(crate) fn ttl_hours_at(dir: &Path) -> Option<u64> {
    setting_at(dir, "ttl_hours", TTL_HOURS)
}

/// `vault/ttl`: [`TTL_HOURS`] on, or `None` off.
pub fn set_ttl(hours: Option<u64>) -> io::Result<()> {
    set_ttl_at(&dir(), hours)
}

pub(crate) fn set_ttl_at(dir: &Path, hours: Option<u64>) -> io::Result<()> {
    set_setting_at(dir, "ttl_hours", hours)
}

fn deadline(session: &Session) -> Option<SystemTime> {
    ttl_hours_at(&session.dir).map(|hours| session.unlocked_at + Duration::from_secs(hours * 3600))
}

/// When the session locks, in Unix seconds; `None` when locked or when the TTL
/// is off.
pub fn locks_at() -> Option<i64> {
    let dir = held().as_ref()?.dir.clone();
    locks_at_with(ttl_hours_at(&dir))
}

/// [`locks_at`] under a TTL the caller already read.
pub(crate) fn locks_at_with(ttl_hours: Option<u64>) -> Option<i64> {
    let at = held().as_ref()?.unlocked_at + Duration::from_secs(ttl_hours? * 3600);
    at.duration_since(SystemTime::UNIX_EPOCH)
        .ok()
        .and_then(|d| i64::try_from(d.as_secs()).ok())
}

/// The re-lock at `now`. `true` when this call locked the session.
pub fn tick(now: SystemTime) -> bool {
    let mut held = held();
    let Some(session) = held.as_ref() else {
        return false;
    };
    if deadline(session).is_none_or(|at| now < at) {
        return false;
    }
    let ended = held.take();
    drop(held);
    if let Some(ended) = ended {
        ended.vault.lock();
    }
    true
}

fn marker_path(dir: &Path) -> PathBuf {
    dir.join(SEALED_MARKER)
}

pub(crate) fn state_at(dir: &Path) -> VaultState {
    state_of(sealed_at(dir))
}

/// Whether `dir` holds a vault's marker.
pub(crate) fn sealed_at(dir: &Path) -> bool {
    marker_path(dir).exists()
}

/// The state of a vault whose marker is (`sealed`) or is not on disk: this
/// run's session decides the rest.
pub(crate) fn state_of(sealed: bool) -> VaultState {
    if !sealed {
        return VaultState::Unsealed;
    }
    if held().is_some() {
        VaultState::Unlocked
    } else {
        VaultState::Locked
    }
}

/// Seal under `password`, or a minted one: an absent vault is created with
/// the password slot and `device`'s when given, and a vault that already
/// exists is RE-WRAPPED under it, which takes `existing` — that vault open —
/// because nothing else reaches its DEK.
/// No `existing` and a vault on disk is `vault`, never a weaker way in.
#[cfg(test)]
pub(crate) fn seal_at(
    dir: &Path,
    existing: Option<Arc<UnlockedVault>>,
    password: Option<&str>,
    device: Option<DeviceSlot>,
) -> Result<Zeroizing<String>, Code> {
    let (vault, password) = seal_vault_at(dir, existing, password, device)?;
    seat_sealed(dir, vault)?;
    Ok(password)
}

/// [`seal_at`]'s derive and file write, the vault it opened and the password
/// handed back; nothing seated.
fn seal_vault_at(
    dir: &Path,
    existing: Option<Arc<UnlockedVault>>,
    password: Option<&str>,
    device: Option<DeviceSlot>,
) -> Result<(Arc<UnlockedVault>, Zeroizing<String>), Code> {
    let passphrase = match password {
        Some(text) => SecretBytes::from_slice(text.as_bytes()),
        None => mint_passphrase().map_err(|_| Code::Vault)?,
    };
    let slot = device
        .as_ref()
        .map(|d| (d.credential_id.as_slice(), &d.salt, &*d.secret));
    let handle = VaultHandle::open(dir).map_err(|_| Code::Vault)?;
    let vault = if handle.exists() {
        let existing = existing.ok_or(Code::Vault)?;
        // The device slot first: refused, the password slot is still the old
        // one, and no password nobody was given ever opens it.
        if let Some((credential_id, salt, secret)) = slot {
            existing
                .enroll_device(credential_id, salt, secret)
                .map_err(device_word)?;
        }
        existing
            .seal_with_passphrase(&passphrase)
            .map_err(|_| Code::Vault)?;
        existing
    } else {
        let vault = Arc::new(
            match slot {
                Some(slot) => handle.seal(&passphrase, slot),
                None => handle.unlock(&passphrase),
            }
            .map_err(device_word)?,
        );
        // Unsigned, the rows would read approvals on from here.
        if let Err(e) = taji_trading::accounts::sign_all(dir, &vault) {
            log::warn!("accounts: the rows would not be signed ({e}); their approvals read on");
        }
        vault
    };
    // ASCII by construction (`mint_passphrase`'s alphabet, or the window's).
    let text = String::from_utf8(passphrase.expose().to_vec()).map_err(|_| Code::Vault)?;
    Ok((vault, Zeroizing::new(text)))
}

/// [`seal_vault_at`] under dev: the slot is software's, from the OS's RNG,
/// and [`DEV_UNLOCK`] keeps its secret, so no device is ever asked.
fn seal_dev_at(
    dir: &Path,
    existing: Option<Arc<UnlockedVault>>,
    password: Option<&str>,
) -> Result<(Arc<UnlockedVault>, Zeroizing<String>), Code> {
    use rand::TryRng as _;
    let mut salt = [0; 32];
    let mut secret = Zeroizing::new([0; 32]);
    let mut rng = rand::rngs::SysRng;
    (rng.try_fill_bytes(&mut salt))
        .and_then(|()| rng.try_fill_bytes(&mut *secret))
        .map_err(|_| Code::Vault)?;
    // Kept first: a vault whose only way in is a secret nobody kept would
    // need the device a dev mint promised never to ask.
    let kept = dir.join(DEV_UNLOCK);
    taji_persist::write_owner_only(&kept, &*secret).map_err(|e| {
        log::warn!("vault: TAJI_DEV_UNLOCK kept nothing ({e})");
        Code::Vault
    })?;
    let slot = DeviceSlot {
        credential_id: DEV_CREDENTIAL.to_vec(),
        salt,
        secret,
    };
    seal_vault_at(dir, existing, password, Some(slot)).inspect_err(|_| {
        let _ = std::fs::remove_file(&kept);
    })
}

/// A sealed `vault` seated: the marker, then the session.
pub fn seat_sealed(dir: &Path, vault: Arc<UnlockedVault>) -> Result<(), Code> {
    let marker = marker_path(dir);
    if let Some(parent) = marker.parent() {
        std::fs::create_dir_all(parent).map_err(|_| Code::Vault)?;
    }
    std::fs::write(&marker, b"").map_err(|_| Code::Vault)?;
    open_session(dir, vault);
    Ok(())
}

#[cfg(test)]
pub(crate) fn unlock_at(dir: &Path, password: &str) -> Result<(), UnlockError> {
    seat_unlocked(dir, unlock_vault_at(dir, password)?);
    Ok(())
}

/// The vault `dir`'s marker says is sealed there: `VaultHandle::unlock` on an
/// absent file would create one.
fn sealed_vault(dir: &Path) -> Result<VaultHandle, UnlockError> {
    if !marker_path(dir).exists() {
        return Err(UnlockError::NotSealed);
    }
    let handle = VaultHandle::open(dir).map_err(|err| match err {
        VaultError::MalformedVault | VaultError::UnrecognizedHeader => UnlockError::Damaged,
        _ => UnlockError::Vault,
    })?;
    if !handle.exists() {
        return Err(UnlockError::Missing);
    }
    Ok(handle)
}

/// [`unlock_at`]'s derive: the vault it opened, not yet the session's.
fn unlock_vault_at(dir: &Path, password: &str) -> Result<Arc<UnlockedVault>, UnlockError> {
    let handle = sealed_vault(dir)?;
    match handle.unlock(&SecretBytes::from_slice(password.as_bytes())) {
        Ok(vault) => Ok(Arc::new(vault)),
        Err(VaultError::Decryption) => Err(UnlockError::WrongPassword),
        Err(_) => Err(UnlockError::Vault),
    }
}

/// An unlocked `vault` seated as the session.
pub fn seat_unlocked(dir: &Path, vault: Arc<UnlockedVault>) {
    open_session(dir, vault);
}

/// A re-wrap under a new password: the DEK and every record are untouched, so
/// nothing has to be re-linked. It needs this run's open vault, because that is
/// the only thing that reaches the DEK to re-wrap.
#[cfg(test)]
pub(crate) fn rekey_at(
    dir: &Path,
    current: Option<&str>,
    password: &str,
) -> Result<(), UnlockError> {
    rekey_with(dir, session(), current, password)
}

/// [`rekey_at`] over `open`, the session its caller read.
fn rekey_with(
    dir: &Path,
    open: Option<Arc<UnlockedVault>>,
    current: Option<&str>,
    password: &str,
) -> Result<(), UnlockError> {
    proven(dir, open, current)?
        .seal_with_passphrase(&SecretBytes::from_slice(password.as_bytes()))
        .map_err(|err| match err {
            VaultError::Locked => UnlockError::Locked,
            _ => UnlockError::Vault,
        })
}

/// `open`, this run's vault, once `password` is proven against its password
/// slot: [`Derive::Prove`] whole, and a rekey's first half. Unsealed or
/// locked, before or during the proof, answers that.
fn proven(
    dir: &Path,
    open: Option<Arc<UnlockedVault>>,
    password: Option<&str>,
) -> Result<Arc<UnlockedVault>, UnlockError> {
    if !marker_path(dir).exists() {
        return Err(UnlockError::NotSealed);
    }
    // Before the proof: a locked vault never says whether a guess was right.
    let held = open.ok_or(UnlockError::Locked)?;
    if held.is_locked() {
        return Err(UnlockError::Locked);
    }
    prove(dir, password)?;
    if held.is_locked() {
        return Err(UnlockError::Locked);
    }
    Ok(held)
}

/// The wire's word for a device slot's refusal.
fn device_word(err: VaultError) -> Code {
    match err {
        VaultError::NoDevice => Code::NoDevice,
        VaultError::DeviceInvalid => device::DeviceError::Invalid.wire(),
        VaultError::Locked => Code::Locked,
        _ => Code::Vault,
    }
}

/// [`Derive::UnlockDevice`]: the vault the device's secret opens, not yet the
/// session's. With `dev`, the secret [`DEV_UNLOCK`] keeps stands in for the
/// device's, and one the device answers is kept.
fn unlock_device_at(dir: &Path, dev: bool) -> Result<Arc<UnlockedVault>, UnlockError> {
    let handle = sealed_vault(dir)?;
    let (credential_id, salt) = handle.device().ok_or(UnlockError::NoDevice)?;
    let kept = dev.then(|| kept_secret(dir)).flatten();
    let from_file = kept.is_some();
    let secret = match kept {
        Some(secret) => secret,
        None => {
            device::derive(&credential_id, &salt).map_err(|err| UnlockError::Device(err.wire()))?
        }
    };
    match handle.unlock_device(&secret) {
        Ok(vault) => {
            if from_file {
                log::info!("vault: opened by TAJI_DEV_UNLOCK");
            } else if dev
                && let Err(e) = taji_persist::write_owner_only(&dir.join(DEV_UNLOCK), &*secret)
            {
                log::warn!("vault: TAJI_DEV_UNLOCK kept nothing ({e})");
            }
            Ok(Arc::new(vault))
        }
        Err(VaultError::DeviceInvalid) => {
            if from_file {
                let _ = std::fs::remove_file(dir.join(DEV_UNLOCK));
            }
            Err(UnlockError::Device(device::DeviceError::Invalid.wire()))
        }
        Err(_) => Err(UnlockError::Vault),
    }
}

/// The device secret [`DEV_UNLOCK`] keeps, when it holds one.
fn kept_secret(dir: &Path) -> Option<Zeroizing<[u8; 32]>> {
    let bytes = Zeroizing::new(std::fs::read(dir.join(DEV_UNLOCK)).ok()?);
    if bytes.len() != 32 {
        return None;
    }
    let mut secret = Zeroizing::new([0; 32]);
    secret.copy_from_slice(&bytes);
    Some(secret)
}

/// Whether [`DEV_UNLOCK`] keeps a device secret in `dir`.
pub(crate) fn dev_unlock_kept(dir: &Path) -> bool {
    dir.join(DEV_UNLOCK).exists()
}

/// [`Derive::ProveDevice`]: the device's prompt for its slot, nothing opened;
/// refused while [`DEV_UNLOCK`] keeps a secret.
fn prove_device_at(dir: &Path) -> Result<(), Code> {
    let handle = VaultHandle::open(dir).map_err(|_| Code::Vault)?;
    let (credential_id, salt) = handle.device().ok_or(Code::Vault)?;
    // No device holds a software slot, and Windows' proof asks for consent,
    // not for the slot's key: asked, it could pass. A kept secret opens this
    // vault to anything that reads the state dir, so no one is proven by it.
    if credential_id == DEV_CREDENTIAL || dev_unlock_kept(dir) {
        return Err(Code::NoDevice);
    }
    device::prove(&credential_id, &salt).map_err(device::DeviceError::wire)
}

/// Who may change how the vault opens: the backup password, proven against
/// its slot. An open session is not proof, since the device alone may have
/// opened it.
fn prove(dir: &Path, password: Option<&str>) -> Result<(), UnlockError> {
    let password = password.ok_or(UnlockError::WrongPassword)?;
    let handle = sealed_vault(dir)?;
    match handle.unlock(&SecretBytes::from_slice(password.as_bytes())) {
        Ok(_) => Ok(()),
        Err(VaultError::Decryption) => Err(UnlockError::WrongPassword),
        Err(_) => Err(UnlockError::Vault),
    }
}

/// [`Derive::EnrollDevice`]: the password proven, then the device asked
/// before any write, so a refusal leaves the old slot; a locked vault answers
/// `locked` before the proof, and one that locked during it or the ask too.
fn enroll_device_at(
    dir: &Path,
    open: Option<Arc<UnlockedVault>>,
    password: Option<&str>,
) -> Result<(), Code> {
    if !marker_path(dir).exists() {
        return Err(Code::Unsealed);
    }
    let open = open.ok_or(Code::Locked)?;
    prove(dir, password).map_err(|err| match err {
        UnlockError::WrongPassword => Code::WrongPassword,
        UnlockError::NotSealed => Code::Unsealed,
        _ => Code::Vault,
    })?;
    // No prompt over a vault the proof's seconds saw locked.
    if open.is_locked() {
        return Err(Code::Locked);
    }
    let slot = device::enroll().map_err(device::DeviceError::wire)?;
    open.enroll_device(&slot.credential_id, &slot.salt, &slot.secret)
        .map_err(device_word)?;
    let _ = std::fs::remove_file(dir.join(DEV_UNLOCK));
    Ok(())
}

pub(crate) fn forget_at(dir: &Path) -> io::Result<()> {
    lock_session();
    let _ = std::fs::remove_file(dir.join(VAULT_FILE));
    let _ = std::fs::remove_file(marker_path(dir));
    let _ = std::fs::remove_file(dir.join(DEV_UNLOCK));
    if let Ok(entries) = std::fs::read_dir(dir.join(MARKER_SUBDIR)) {
        for entry in entries.flatten() {
            if entry.path().extension().is_some_and(|e| e == "json") {
                let _ = std::fs::remove_file(entry.path());
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pass(s: &str) -> SecretBytes {
        SecretBytes::from_slice(s.as_bytes())
    }

    #[test]
    fn seal_then_lock_then_unlock_round_trips() {
        let _guard = SESSION_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
        lock_session();
        let dir = tempfile::tempdir().unwrap();

        let password = seal_at(dir.path(), None, None, None).expect("seal");
        assert_eq!(password.len(), 39, "39 chars in 8 dash-joined groups");
        assert_eq!(state_at(dir.path()), VaultState::Unlocked);

        lock_session();
        assert_eq!(state_at(dir.path()), VaultState::Locked);

        assert_eq!(
            unlock_at(dir.path(), "not-the-password"),
            Err(UnlockError::WrongPassword)
        );
        assert_eq!(state_at(dir.path()), VaultState::Locked);

        unlock_at(dir.path(), &password).expect("the minted password unlocks");
        assert_eq!(state_at(dir.path()), VaultState::Unlocked);

        lock_session();
    }

    #[test]
    fn a_typed_password_seal_with_a_slot_returns_the_password_unchanged() {
        let _guard = SESSION_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
        lock_session();
        let dir = tempfile::tempdir().unwrap();
        let dir = dir.path();

        let slot = DeviceSlot {
            credential_id: b"credential".to_vec(),
            salt: [7; 32],
            secret: Zeroizing::new([9; 32]),
        };
        let password = seal_at(dir, None, Some("typed-9f3a"), Some(slot)).expect("seal");
        assert_eq!(&*password, "typed-9f3a");
        assert!(device_at(dir));
        assert_eq!(
            VaultHandle::open(dir).unwrap().device(),
            Some((b"credential".to_vec(), [7; 32]))
        );
        lock_session();
        unlock_at(dir, "typed-9f3a").expect("the password opens it");
        lock_session();
    }

    #[test]
    fn seal_migrates_an_existing_vault_and_keeps_records() {
        let _guard = SESSION_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
        lock_session();
        let dir = tempfile::tempdir().unwrap();
        let alpaca = ProviderId::new("alpaca").unwrap();

        VaultHandle::open(dir.path())
            .unwrap()
            .unlock(&pass("legacy"))
            .unwrap()
            .store(&alpaca, &SecretBytes::from_slice(b"{\"key\":\"k\"}"))
            .unwrap();

        let legacy = VaultHandle::open(dir.path())
            .unwrap()
            .unlock(&pass("legacy"))
            .unwrap();
        let password = seal_at(dir.path(), Some(Arc::new(legacy)), None, None).expect("seal");
        lock_session();
        unlock_at(dir.path(), &password).expect("unlock");

        let record = session()
            .expect("an open session")
            .read(&alpaca)
            .unwrap()
            .expect("the record survived the re-seal");
        assert_eq!(record.expose(), b"{\"key\":\"k\"}");

        lock_session();
    }

    #[test]
    fn rekey_reseals_under_the_new_password_and_keeps_records() {
        let _guard = SESSION_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
        lock_session();
        let dir = tempfile::tempdir().unwrap();
        let alpaca = ProviderId::new("alpaca").unwrap();

        let minted = seal_at(dir.path(), None, None, None).expect("seal");
        session()
            .expect("an open session")
            .store(&alpaca, &SecretBytes::from_slice(b"{\"key\":\"k\"}"))
            .unwrap();

        rekey_at(dir.path(), Some(&minted), "second-9f3a").expect("rekey");
        assert_eq!(state_at(dir.path()), VaultState::Unlocked);

        lock_session();
        assert_eq!(
            unlock_at(dir.path(), &minted),
            Err(UnlockError::WrongPassword),
            "the minted password stops working",
        );
        unlock_at(dir.path(), "second-9f3a").expect("the new password unlocks");

        let record = session()
            .expect("an open session")
            .read(&alpaca)
            .unwrap()
            .expect("the record survived the rekey");
        assert_eq!(record.expose(), b"{\"key\":\"k\"}");

        lock_session();
    }

    /// No password this run and a vault already on disk: the seal refuses
    /// rather than reaching for a weaker way in — there is none.
    #[test]
    fn seal_refuses_an_existing_vault_it_holds_no_password_for() {
        let _guard = SESSION_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
        lock_session();
        let dir = tempfile::tempdir().unwrap();

        VaultHandle::open(dir.path())
            .unwrap()
            .unlock(&pass("someone-elses"))
            .unwrap();
        lock_session();

        assert!(matches!(
            seal_at(dir.path(), None, None, None),
            Err(Code::Vault)
        ));
        assert_eq!(state_at(dir.path()), VaultState::Unsealed);

        lock_session();
    }

    #[test]
    fn rekey_refuses_what_it_cannot_open() {
        let _guard = SESSION_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
        lock_session();
        let dir = tempfile::tempdir().unwrap();

        assert_eq!(
            rekey_at(dir.path(), Some("old"), "new"),
            Err(UnlockError::NotSealed)
        );
        let minted = seal_at(dir.path(), None, None, None).expect("seal");
        lock_session();
        assert_eq!(
            rekey_at(dir.path(), Some(&minted), "new"),
            Err(UnlockError::Locked)
        );

        lock_session();
    }

    /// A locked vault answers `locked` before the password is tried, right or
    /// wrong, for a rekey and an enrol alike.
    #[test]
    fn a_locked_vault_answers_locked_whatever_the_password() {
        let _guard = SESSION_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
        lock_session();
        let dir = tempfile::tempdir().unwrap();
        let dir = dir.path();
        let minted = seal_at(dir, None, None, None).expect("seal");
        lock_session();
        for current in [minted.as_str(), "not-the-password"] {
            assert_eq!(
                rekey_with(dir, None, Some(current), "new-9f3a"),
                Err(UnlockError::Locked)
            );
            assert_eq!(
                enroll_device_at(dir, None, Some(current)),
                Err(Code::Locked)
            );
        }
        unlock_at(dir, &minted).expect("nothing was written");
        lock_session();
    }

    /// A lock that lands while the password is proven: the rekey answers
    /// `locked`, not `vault`, whatever the password, and the old one still opens.
    #[test]
    fn a_rekey_overtaken_by_a_lock_answers_locked() {
        let _guard = SESSION_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
        lock_session();
        let dir = tempfile::tempdir().unwrap();
        let dir = dir.path();
        let minted = seal_at(dir, None, None, None).expect("seal");
        let open = session().expect("an open session");
        lock_session();
        assert_eq!(
            rekey_with(dir, Some(open.clone()), Some("wrong"), "new-9f3a"),
            Err(UnlockError::Locked)
        );
        assert_eq!(
            rekey_with(dir, Some(open), Some(&minted), "new-9f3a"),
            Err(UnlockError::Locked)
        );
        unlock_at(dir, &minted).expect("the old password opens it");
        lock_session();
    }

    fn proof(
        dir: &Path,
        open: Option<Arc<UnlockedVault>>,
        password: &str,
    ) -> Result<(), UnlockError> {
        let derive = Derive::Prove {
            open,
            password: Some(Zeroizing::new(password.to_owned())),
        };
        match derive.run(dir) {
            Derived::Proven(proven) => proven,
            other => panic!("{other:?}"),
        }
    }

    /// A proof reads the password slot and nothing else: the file and the
    /// lock clock as they were, right or wrong. Unsealed or locked, before or
    /// during it, answers that first, whatever the password.
    #[test]
    fn a_proof_writes_nothing_and_answers_locked_or_unsealed_first() {
        let _guard = SESSION_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
        lock_session();
        let dir = tempfile::tempdir().unwrap();
        let dir = dir.path();
        for password in ["any-9f3a", "other-9f3a"] {
            assert_eq!(proof(dir, None, password), Err(UnlockError::NotSealed));
        }
        let minted = seal_at(dir, None, None, None).expect("seal");
        let file = std::fs::read(dir.join(VAULT_FILE)).expect("the vault file");
        let clock = locks_at();
        assert_eq!(
            proof(dir, session(), "not-the-password"),
            Err(UnlockError::WrongPassword)
        );
        assert_eq!(proof(dir, session(), &minted), Ok(()));
        assert!(std::fs::read(dir.join(VAULT_FILE)).expect("the vault file") == file);
        assert_eq!(locks_at(), clock);
        let open = session().expect("still open");
        lock_session();
        for password in [minted.as_str(), "not-the-password"] {
            assert_eq!(proof(dir, None, password), Err(UnlockError::Locked));
            assert_eq!(
                proof(dir, Some(open.clone()), password),
                Err(UnlockError::Locked)
            );
        }
        lock_session();
    }

    /// A mint over an open vault whose device slot is refused writes nothing:
    /// the password that opened it before still does, the new one never.
    #[test]
    fn a_refused_device_slot_leaves_the_old_password() {
        let _guard = SESSION_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
        lock_session();
        let dir = tempfile::tempdir().unwrap();
        let dir = dir.path();
        let before = seal_at(dir, None, None, None).expect("seal");
        let invalid = DeviceSlot {
            credential_id: Vec::new(),
            salt: [7; 32],
            secret: Zeroizing::new([9; 32]),
        };
        assert_eq!(
            seal_at(dir, session(), Some("never-given-9f3a"), Some(invalid)).err(),
            Some(Code::DeviceInvalid)
        );
        lock_session();
        assert_eq!(
            unlock_at(dir, "never-given-9f3a"),
            Err(UnlockError::WrongPassword)
        );
        unlock_at(dir, &before).expect("the old password opens it");
        lock_session();
    }

    #[test]
    fn forget_removes_vault_marker_and_markers() {
        let _guard = SESSION_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
        lock_session();
        let dir = tempfile::tempdir().unwrap();
        seal_at(dir.path(), None, None, None).expect("seal");
        std::fs::create_dir_all(dir.path().join(MARKER_SUBDIR)).unwrap();
        std::fs::write(dir.path().join(MARKER_SUBDIR).join("anthropic.json"), "{}").unwrap();
        std::fs::write(dir.path().join(DEV_UNLOCK), [5; 32]).unwrap();

        forget_at(dir.path()).unwrap();

        assert!(!dir.path().join(VAULT_FILE).exists());
        assert!(!dir.path().join(DEV_UNLOCK).exists());
        assert!(!marker_path(dir.path()).exists());
        assert!(
            !dir.path()
                .join(MARKER_SUBDIR)
                .join("anthropic.json")
                .exists()
        );
        assert_eq!(state_at(dir.path()), VaultState::Unsealed);

        lock_session();
    }

    #[test]
    fn unsealed_when_no_marker() {
        let _guard = SESSION_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
        lock_session();
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(state_at(dir.path()), VaultState::Unsealed);
        assert_eq!(
            unlock_at(dir.path(), "anything"),
            Err(UnlockError::NotSealed)
        );
        lock_session();
    }

    /// A live process reads `alpaca-live` alone and a paper one never does:
    /// neither falls back to the other's record.
    #[test]
    fn each_env_reads_its_own_record_and_no_other() {
        let _vendors = crate::wire::fixture::composed();
        let dir = tempfile::tempdir().unwrap();
        let vault = VaultHandle::open(dir.path())
            .unwrap()
            .unlock(&pass("venue-keys-test"))
            .unwrap();
        vault
            .store(
                &ProviderId::new("alpaca-live").unwrap(),
                &SecretBytes::from_slice(br#"{"key":"AK_FAKE_LIVE","secret":"fake"}"#),
            )
            .unwrap();
        let read = |env| venue_keys_at(dir.path(), taji_alpaca::venue(), env, Some(&vault));

        let live = read(taji_trading::Env::Live).expect("the live env finds the live record");
        assert_eq!(live.key(), "AK_FAKE_LIVE");
        assert!(
            read(taji_trading::Env::Paper).is_none(),
            "a paper env never reads the live record"
        );
    }

    const DEV_SECRET: [u8; 32] = [5; 32];

    /// A vault sealed with a device slot whose secret is [`DEV_SECRET`],
    /// locked, under the session lock and a fake device; the OS's device
    /// again when dropped.
    struct DevSealed {
        dir: tempfile::TempDir,
        _session: std::sync::MutexGuard<'static, ()>,
    }

    impl DevSealed {
        fn new() -> Self {
            let session = SESSION_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
            lock_session();
            let dir = tempfile::tempdir().unwrap();
            let slot = DeviceSlot {
                credential_id: b"dev".to_vec(),
                salt: [7; 32],
                secret: Zeroizing::new(DEV_SECRET),
            };
            seal_at(dir.path(), None, Some("dev-9f3a"), Some(slot)).expect("sealed");
            lock_session();
            let sealed = Self {
                dir,
                _session: session,
            };
            sealed.derives(Ok(DEV_SECRET));
            sealed
        }

        /// The device answers `derived` from now on.
        fn derives(&self, derived: Result<[u8; 32], device::DeviceError>) {
            device::set_fake(Some(Arc::new(device::Fake {
                proved: Ok(()),
                derived,
                proves: 0.into(),
            })));
        }

        fn unlock(&self, dev: bool) -> Result<(), UnlockError> {
            let Derived::Unlocked(unlocked) = (Derive::UnlockDevice { dev }).run(self.dir.path())
            else {
                panic!("a device unlock answers Unlocked");
            };
            seat_unlocked(self.dir.path(), unlocked?);
            Ok(())
        }

        fn kept(&self) -> PathBuf {
            self.dir.path().join(DEV_UNLOCK)
        }
    }

    impl Drop for DevSealed {
        fn drop(&mut self) {
            device::set_fake(None);
            lock_session();
        }
    }

    /// The first dev unlock asks the device and keeps its secret, owner-only;
    /// the next opens from it with the device unavailable.
    #[test]
    fn a_dev_unlock_keeps_the_secret_and_then_opens_without_the_device() {
        let sealed = DevSealed::new();
        sealed.unlock(true).expect("the device opens it");
        assert_eq!(*std::fs::read(sealed.kept()).expect("kept"), DEV_SECRET);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let mode = std::fs::metadata(sealed.kept())
                .unwrap()
                .permissions()
                .mode();
            assert_eq!(mode & 0o777, 0o600);
        }
        lock_session();

        sealed.derives(Err(device::DeviceError::Unavailable));
        sealed.unlock(true).expect("the kept secret opens it");
        assert_eq!(state_at(sealed.dir.path()), VaultState::Unlocked);
    }

    /// Without dev, a device unlock keeps nothing and a kept secret is never
    /// read: the device is asked.
    #[test]
    fn without_dev_the_device_is_asked_and_nothing_kept() {
        let sealed = DevSealed::new();
        sealed.unlock(false).expect("the device opens it");
        assert!(!sealed.kept().exists());
        lock_session();

        std::fs::write(sealed.kept(), DEV_SECRET).unwrap();
        sealed.derives(Err(device::DeviceError::Unavailable));
        assert_eq!(
            sealed.unlock(false),
            Err(UnlockError::Device(Code::DeviceUnavailable))
        );
        assert_eq!(state_at(sealed.dir.path()), VaultState::Locked);
    }

    /// A kept secret the slot refuses is removed and answers
    /// `device_invalid`; the next unlock asks the device.
    #[test]
    fn a_refused_kept_secret_is_removed() {
        let sealed = DevSealed::new();
        std::fs::create_dir_all(sealed.kept().parent().unwrap()).unwrap();
        std::fs::write(sealed.kept(), [1; 32]).unwrap();
        assert_eq!(
            sealed.unlock(true),
            Err(UnlockError::Device(Code::DeviceInvalid))
        );
        assert!(!sealed.kept().exists());
        sealed.unlock(true).expect("the device opens it");
        assert_eq!(*std::fs::read(sealed.kept()).expect("kept"), DEV_SECRET);
    }

    /// A mint under dev seals a software slot and keeps its secret: the next
    /// unlock opens from it with the device failing, and a live link's proof
    /// has no device to ask, even one that would say yes.
    #[test]
    fn a_dev_mint_opens_with_no_device_and_proves_no_one() {
        let _session = SESSION_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
        lock_session();
        let fake = Arc::new(device::Fake {
            proved: Ok(()),
            derived: Err(device::DeviceError::Unavailable),
            proves: 0.into(),
        });
        device::set_fake(Some(Arc::clone(&fake)));
        let dir = tempfile::tempdir().unwrap();
        let dir = dir.path();
        mint(dir, false, true).expect("sealed");
        assert!(dir.join(DEV_UNLOCK).exists());
        lock_session();

        let Derived::Unlocked(unlocked) = (Derive::UnlockDevice { dev: true }).run(dir) else {
            panic!("a device unlock answers Unlocked");
        };
        seat_unlocked(dir, unlocked.expect("the kept secret opens it"));
        let Derived::DeviceProven(proven) = Derive::ProveDevice.run(dir) else {
            panic!("a proof answers DeviceProven");
        };
        assert_eq!(proven, Err(Code::NoDevice));
        assert_eq!(fake.proves.load(std::sync::atomic::Ordering::SeqCst), 0);
        device::set_fake(None);
        lock_session();
    }

    /// A kept secret ends the live-link proof, whatever the slot: the device
    /// would be asked for a vault anything that reads the state dir opens.
    #[test]
    fn a_kept_secret_refuses_the_live_link_proof_of_a_real_slot() {
        let sealed = DevSealed::new();
        sealed.unlock(true).expect("the device opens it");
        assert!(sealed.kept().exists());
        let fake = Arc::new(device::Fake {
            proved: Ok(()),
            derived: Ok(DEV_SECRET),
            proves: 0.into(),
        });
        device::set_fake(Some(Arc::clone(&fake)));

        let Derived::DeviceProven(proven) = Derive::ProveDevice.run(sealed.dir.path()) else {
            panic!("a proof answers DeviceProven");
        };
        assert_eq!(proven, Err(Code::NoDevice));
        assert_eq!(fake.proves.load(std::sync::atomic::Ordering::SeqCst), 0);

        std::fs::remove_file(sealed.kept()).unwrap();
        let Derived::DeviceProven(proven) = Derive::ProveDevice.run(sealed.dir.path()) else {
            panic!("a proof answers DeviceProven");
        };
        assert_eq!(proven, Ok(()));
    }

    /// A dev mint that cannot keep the secret seals nothing: a vault only the
    /// device opens would be sold as one that never asks it.
    #[test]
    fn a_dev_mint_that_cannot_keep_its_secret_fails_and_seals_nothing() {
        let _session = SESSION_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
        lock_session();
        let dir = tempfile::tempdir().unwrap();
        let dir = dir.path();
        std::fs::create_dir_all(dir.join(DEV_UNLOCK)).unwrap();
        let derive = Derive::Mint {
            existing: None,
            password: None,
            device: false,
            dev: true,
        };
        let Derived::Minted(minted) = derive.run(dir) else {
            panic!("a mint answers Minted");
        };
        assert_eq!(minted.err(), Some(Code::Vault));
        assert!(!dir.join(VAULT_FILE).exists());
    }

    /// A dev mint whose seal fails leaves no kept secret behind.
    #[test]
    fn a_dev_mint_whose_seal_fails_keeps_nothing() {
        let sealed = DevSealed::new();
        // A vault is on disk and none is open to re-wrap: the seal refuses.
        assert_eq!(
            seal_dev_at(sealed.dir.path(), None, None).err(),
            Some(Code::Vault)
        );
        assert!(!sealed.kept().exists());
    }

    /// A fixed slot, which [`touches`] answers for.
    #[cfg(target_os = "macos")]
    fn slot() -> DeviceSlot {
        DeviceSlot {
            credential_id: b"id".to_vec(),
            salt: [7; 32],
            secret: Zeroizing::new([9; 32]),
        }
    }

    /// [`slot`] in the helper's hex.
    #[cfg(target_os = "macos")]
    const CREDENTIAL: &str = "6964";
    #[cfg(target_os = "macos")]
    const SALT: &str = "0707070707070707070707070707070707070707070707070707070707070707";
    #[cfg(target_os = "macos")]
    const SECRET: &str = "0909090909090909090909090909090909090909090909090909090909090909";
    #[cfg(target_os = "macos")]
    const OTHER: &str = "0303030303030303030303030303030303030303030303030303030303030303";

    /// A sensor that enrols `credential` answering `secret`, and derives it
    /// back for that credential and [`SALT`] on its stdin alone (3 otherwise).
    #[cfg(target_os = "macos")]
    fn touches(credential: &str, secret: &str) -> String {
        format!(
            r#"case "$1" in
check) exit 0 ;;
enroll) printf '%s\n%s\n%s\n' {credential} {SALT} {secret} ;;
derive) read -r c; read -r s; [ "$c" = {credential} ] && [ "$s" = {SALT} ] || exit 3; printf '%s\n' {secret} ;;
*) exit 1 ;;
esac"#
        )
    }

    /// This test's stub helper, under the session lock; the binary's own
    /// helper again when dropped.
    #[cfg(target_os = "macos")]
    struct Helper {
        dir: tempfile::TempDir,
        _session: std::sync::MutexGuard<'static, ()>,
    }

    #[cfg(target_os = "macos")]
    impl Helper {
        fn new(body: &str) -> Self {
            Self::asking(body, device::ASK)
        }

        fn asking(body: &str, ask: Duration) -> Self {
            let session = SESSION_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
            lock_session();
            let helper = Self {
                dir: tempfile::tempdir().unwrap(),
                _session: session,
            };
            device::set_test_helper(Some(&device::stub_helper(helper.dir.path(), body)), ask);
            helper
        }

        /// The sensor answers `body` from now on.
        fn answers(&self, body: &str) {
            device::stub_helper(self.dir.path(), body);
        }
    }

    #[cfg(target_os = "macos")]
    impl Drop for Helper {
        fn drop(&mut self) {
            device::set_test_helper(None, device::ASK);
            lock_session();
        }
    }

    fn mint(dir: &Path, device: bool, dev: bool) -> Result<Zeroizing<String>, Code> {
        let derive = Derive::Mint {
            existing: None,
            password: None,
            device,
            dev,
        };
        let Derived::Minted(minted) = derive.run(dir) else {
            panic!("a mint answers Minted");
        };
        let (vault, password) = minted?;
        seat_sealed(dir, vault)?;
        Ok(password)
    }

    #[cfg(target_os = "macos")]
    fn unlock_device(dir: &Path) -> Result<(), UnlockError> {
        let Derived::Unlocked(unlocked) = (Derive::UnlockDevice { dev: false }).run(dir) else {
            panic!("a device unlock answers Unlocked");
        };
        seat_unlocked(dir, unlocked?);
        Ok(())
    }

    #[cfg(target_os = "macos")]
    fn enroll(dir: &Path, password: Option<&str>) -> Result<(), Code> {
        let derive = Derive::EnrollDevice {
            open: session(),
            password: password.map(|password| Zeroizing::new(password.to_string())),
        };
        let Derived::Enrolled(enrolled) = derive.run(dir) else {
            panic!("an enrol answers Enrolled");
        };
        enrolled
    }

    /// One touch seals the device slot beside the password slot; both open.
    #[cfg(target_os = "macos")]
    #[test]
    fn a_device_mint_seals_both_slots_and_the_password_still_opens() {
        let _helper = Helper::new(&touches(CREDENTIAL, SECRET));
        let dir = tempfile::tempdir().unwrap();
        let dir = dir.path();
        device::probe();
        assert_eq!(device::kind(), Some(device::Kind::TouchId));

        let password = mint(dir, true, false).expect("sealed by a touch");
        assert!(device_at(dir));
        assert_eq!(
            VaultHandle::open(dir).unwrap().device(),
            Some((b"id".to_vec(), [7; 32]))
        );
        assert_eq!(state_at(dir), VaultState::Unlocked);
        lock_session();
        unlock_at(dir, &password).expect("the password opens it");
        lock_session();
        unlock_device(dir).expect("the touch's secret opens it");
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn a_device_unlock_opens_the_session() {
        let _helper = Helper::new(&touches(CREDENTIAL, SECRET));
        let dir = tempfile::tempdir().unwrap();
        let dir = dir.path();
        assert_eq!(unlock_device(dir), Err(UnlockError::NotSealed));
        seal_at(dir, None, None, None).expect("sealed by password");
        lock_session();
        assert_eq!(unlock_device(dir), Err(UnlockError::NoDevice));

        let bare = tempfile::tempdir().unwrap();
        seal_at(bare.path(), None, None, Some(slot())).expect("sealed with the slot");
        lock_session();
        assert_eq!(state_at(bare.path()), VaultState::Locked);
        unlock_device(bare.path()).expect("the device opens it");
        assert_eq!(state_at(bare.path()), VaultState::Unlocked);
        assert!(locks_at().is_some(), "the TTL starts as an unlock's");
    }

    /// A cancelled enrol answers its word and writes neither the vault nor
    /// its marker.
    #[cfg(target_os = "macos")]
    #[test]
    fn a_cancelled_touch_seals_nothing() {
        let _helper = Helper::new(r#"[ "$1" = check ] && exit 0; exit 2"#);
        let dir = tempfile::tempdir().unwrap();
        let dir = dir.path();
        assert_eq!(mint(dir, true, false), Err(Code::Cancelled));
        assert!(!dir.join(VAULT_FILE).exists());
        assert!(!marker_path(dir).exists());
        assert_eq!(state_at(dir), VaultState::Unsealed);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn a_cancelled_enrol_keeps_the_slot() {
        let helper = Helper::new(&touches(CREDENTIAL, SECRET));
        let dir = tempfile::tempdir().unwrap();
        let dir = dir.path();
        let password = mint(dir, true, false).expect("sealed by a touch");
        let before = VaultHandle::open(dir).unwrap().device();

        helper.answers("exit 2");
        assert_eq!(enroll(dir, Some(&password)), Err(Code::Cancelled));
        assert_eq!(VaultHandle::open(dir).unwrap().device(), before);

        helper.answers(&touches(CREDENTIAL, SECRET));
        lock_session();
        unlock_device(dir).expect("the old slot still opens it");
    }

    /// A handle that will not derive (a changed enrolment, another Mac's
    /// file) or a secret that does not unwrap is `device_invalid`; the
    /// password still opens.
    #[cfg(target_os = "macos")]
    #[test]
    fn a_changed_enrolment_is_device_invalid_and_the_password_opens() {
        let helper = Helper::new(&touches(CREDENTIAL, SECRET));
        let dir = tempfile::tempdir().unwrap();
        let dir = dir.path();
        let password = mint(dir, true, false).expect("sealed by a touch");
        lock_session();

        let invalid = Err(UnlockError::Device(Code::DeviceInvalid));
        helper.answers("exit 3");
        assert_eq!(unlock_device(dir), invalid);
        helper.answers(&touches(CREDENTIAL, OTHER));
        assert_eq!(unlock_device(dir), invalid);
        assert_eq!(state_at(dir), VaultState::Locked);
        unlock_at(dir, &password).expect("the password opens it");
    }

    /// An enrol removes the kept secret: the slot it opened is gone.
    #[cfg(target_os = "macos")]
    #[test]
    fn an_enrol_removes_the_kept_secret() {
        const ANOTHER: &str = "616e6f74686572";
        let helper = Helper::new(&touches(CREDENTIAL, SECRET));
        let dir = tempfile::tempdir().unwrap();
        let dir = dir.path();
        let password = mint(dir, true, false).expect("sealed by a touch");
        lock_session();
        let Derived::Unlocked(unlocked) = (Derive::UnlockDevice { dev: true }).run(dir) else {
            panic!("a device unlock answers Unlocked");
        };
        seat_unlocked(dir, unlocked.expect("the device opens it"));
        assert!(dir.join(DEV_UNLOCK).exists());

        helper.answers(&touches(ANOTHER, OTHER));
        enroll(dir, Some(&password)).expect("enrolled again");
        assert!(!dir.join(DEV_UNLOCK).exists());
    }

    /// A dev mint asks no device, even one asked for, where a plain mint
    /// asks and keeps nothing; an enrol then replaces the software slot with
    /// the device's and removes the kept secret.
    #[cfg(target_os = "macos")]
    #[test]
    fn a_dev_mint_asks_no_device_until_an_enrol() {
        let helper = Helper::new(r#"[ "$1" = check ] && exit 0; exit 2"#);
        let plain = tempfile::tempdir().unwrap();
        assert_eq!(mint(plain.path(), true, false), Err(Code::Cancelled));
        assert!(!plain.path().join(DEV_UNLOCK).exists());

        let dir = tempfile::tempdir().unwrap();
        let dir = dir.path();
        let password = mint(dir, true, true).expect("sealed with no touch");
        assert_eq!(
            VaultHandle::open(dir).unwrap().device().map(|(id, _)| id),
            Some(DEV_CREDENTIAL.to_vec())
        );

        helper.answers(&touches(CREDENTIAL, SECRET));
        enroll(dir, Some(&password)).expect("enrolled");
        assert_eq!(
            VaultHandle::open(dir).unwrap().device(),
            Some((b"id".to_vec(), [7; 32]))
        );
        assert!(!dir.join(DEV_UNLOCK).exists());
        lock_session();
        unlock_device(dir).expect("the device's slot opens it");
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn an_enroll_replaces_the_slot() {
        const ANOTHER: &str = "616e6f74686572";
        let helper = Helper::new(&touches(CREDENTIAL, SECRET));
        let dir = tempfile::tempdir().unwrap();
        let dir = dir.path();
        assert_eq!(enroll(dir, Some("any")), Err(Code::Unsealed));
        let password = mint(dir, true, false).expect("sealed by a touch");

        helper.answers(&touches(ANOTHER, OTHER));
        enroll(dir, Some(&password)).expect("enrolled again");
        assert_eq!(
            VaultHandle::open(dir).unwrap().device(),
            Some((b"another".to_vec(), [7; 32]))
        );
        lock_session();
        assert_eq!(enroll(dir, Some(&password)), Err(Code::Locked));
        unlock_device(dir).expect("the new slot opens it");
        lock_session();

        helper.answers(&touches(CREDENTIAL, SECRET));
        assert_eq!(
            unlock_device(dir),
            Err(UnlockError::Device(Code::DeviceInvalid)),
            "the old credential no longer opens it"
        );
    }

    /// A session the device opened is not proof: a rekey without the backup
    /// password, or with a wrong one, writes nothing and the old one opens.
    #[cfg(target_os = "macos")]
    #[test]
    fn a_device_session_rekeys_only_with_the_password() {
        let _helper = Helper::new(&touches(CREDENTIAL, SECRET));
        let dir = tempfile::tempdir().unwrap();
        let dir = dir.path();
        let password = mint(dir, true, false).expect("sealed by a touch");
        lock_session();
        unlock_device(dir).expect("the device opens it");

        for current in [None, Some("not-the-password")] {
            assert_eq!(
                rekey_at(dir, current, "taken-9f3a"),
                Err(UnlockError::WrongPassword)
            );
        }
        lock_session();
        unlock_at(dir, &password).expect("the old password still opens it");
        lock_session();
        unlock_device(dir).expect("the device opens it");
        rekey_at(dir, Some(&password), "owned-9f3a").expect("rekeyed");
        lock_session();
        unlock_at(dir, "owned-9f3a").expect("the new password opens it");
    }

    /// An enrol without the backup password, or with a wrong one, is
    /// refused before the device is asked: no helper runs, the slot stays.
    #[cfg(target_os = "macos")]
    #[test]
    fn an_enrol_needs_the_password_before_it_asks() {
        let helper = Helper::new(&touches(CREDENTIAL, SECRET));
        let dir = tempfile::tempdir().unwrap();
        let dir = dir.path();
        let password = mint(dir, true, false).expect("sealed by a touch");
        let before = VaultHandle::open(dir).unwrap().device();
        let asked = helper.dir.path().join("asked");
        helper.answers(&format!(
            "echo \"$1\" >> '{}'\n{}",
            asked.display(),
            touches(CREDENTIAL, OTHER)
        ));

        for wrong in [None, Some("not-the-password")] {
            assert_eq!(enroll(dir, wrong), Err(Code::WrongPassword));
        }
        assert!(!asked.exists(), "the device was asked");
        assert_eq!(VaultHandle::open(dir).unwrap().device(), before);

        enroll(dir, Some(&password)).expect("enrolled");
        assert_eq!(std::fs::read_to_string(&asked).unwrap(), "enroll\n");
    }

    /// A lock that lands while the password is proven: the enrol answers
    /// `locked` and the device is never asked.
    #[cfg(target_os = "macos")]
    #[test]
    fn an_enrol_overtaken_by_a_lock_never_asks() {
        let helper = Helper::new(&touches(CREDENTIAL, SECRET));
        let dir = tempfile::tempdir().unwrap();
        let dir = dir.path();
        let password = mint(dir, true, false).expect("sealed by a touch");
        let asked = helper.dir.path().join("asked");
        helper.answers(&format!(
            "echo \"$1\" >> '{}'\n{}",
            asked.display(),
            touches(CREDENTIAL, OTHER)
        ));
        let open = session().expect("an open session");
        lock_session();
        assert_eq!(
            enroll_device_at(dir, Some(open), Some(&password)),
            Err(Code::Locked)
        );
        assert!(!asked.exists(), "the device was asked");
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn no_helper_is_kind_null_and_device_unavailable() {
        let helper = Helper::new("exit 0");
        device::set_test_helper(Some(&helper.dir.path().join("absent")), device::ASK);
        device::probe();
        assert_eq!(device::kind(), None);

        let dir = tempfile::tempdir().unwrap();
        let dir = dir.path();
        assert_eq!(mint(dir, true, false), Err(Code::DeviceUnavailable));
        assert!(!dir.join(VAULT_FILE).exists());

        let password = seal_at(dir, None, None, Some(slot())).expect("sealed with the slot");
        assert_eq!(enroll(dir, Some(&password)), Err(Code::DeviceUnavailable));
        lock_session();
        assert_eq!(
            unlock_device(dir),
            Err(UnlockError::Device(Code::DeviceUnavailable))
        );
    }

    /// The helper runs with an empty environment: nothing the kernel holds
    /// reaches it.
    #[cfg(target_os = "macos")]
    #[test]
    fn the_helper_inherits_no_environment() {
        let _helper = Helper::new(r#"[ -z "$HOME$USER$CARGO" ] || exit 4"#);
        device::probe();
        assert_eq!(device::kind(), Some(device::Kind::TouchId));
    }

    /// An unanswered prompt is killed at the ask's deadline and answers
    /// `cancelled`, so the derive's slot frees.
    #[cfg(target_os = "macos")]
    #[test]
    fn a_silent_helper_is_cancelled_at_the_deadline() {
        let _helper = Helper::asking("exec sleep 30", Duration::from_millis(300));
        let dir = tempfile::tempdir().unwrap();
        let dir = dir.path();
        seal_at(dir, None, None, Some(slot())).expect("sealed with the slot");
        lock_session();

        assert_eq!(
            unlock_device(dir),
            Err(UnlockError::Device(Code::Cancelled))
        );

        let fresh = tempfile::tempdir().unwrap();
        assert_eq!(mint(fresh.path(), true, false), Err(Code::Cancelled));
        assert!(!fresh.path().join(VAULT_FILE).exists());
    }

    const MIN: Duration = Duration::from_secs(60);

    /// TTL on: 12 h from the unlock, and the lock reaches a vault already
    /// handed out.
    #[test]
    fn vault_locks_at_the_ttl() {
        let _guard = SESSION_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
        lock_session();
        let dir = tempfile::tempdir().unwrap();
        let before = taji_types::clock::system_now();
        seal_at(dir.path(), None, None, None).expect("seal");
        let after = taji_types::clock::system_now();
        let holder = session().expect("open");
        let ttl = Duration::from_secs(TTL_HOURS * 3600);
        let deadline = locks_at().expect("the TTL is on");
        assert!(unix(before + ttl).unwrap() <= deadline && deadline <= unix(after + ttl).unwrap());

        let mut at = before;
        while at < before + ttl - MIN {
            assert!(!tick(at), "locked at {at:?}");
            at += 30 * MIN;
        }
        assert!(!tick(before + ttl - MIN));
        assert!(tick(after + ttl));
        assert_eq!(state_at(dir.path()), VaultState::Locked);
        assert_eq!(locks_at(), None);
        assert!(
            matches!(
                holder.read(&taji_secrets::ProviderId::new("alpaca").unwrap()),
                Err(VaultError::Locked)
            ),
            "the lock reaches a vault already handed out",
        );
    }

    /// TTL off: nothing locks the session, and `vault.json` carries the setting.
    #[test]
    fn vault_ttl_off_never_locks() {
        let _guard = SESSION_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
        lock_session();
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(ttl_hours_at(dir.path()), Some(TTL_HOURS), "on by default");
        set_ttl_at(dir.path(), None).unwrap();
        assert_eq!(ttl_hours_at(dir.path()), None);
        seal_at(dir.path(), None, None, None).expect("seal");
        let after = taji_types::clock::system_now();

        assert_eq!(locks_at(), None);
        assert!(!tick(after + Duration::from_secs(30 * 24 * 3600)));
        assert_eq!(state_at(dir.path()), VaultState::Unlocked);

        set_ttl_at(dir.path(), Some(TTL_HOURS)).unwrap();
        assert_eq!(ttl_hours_at(dir.path()), Some(TTL_HOURS));
    }

    fn sign_in(refresh: &str) -> taji_secrets::oauth::OAuthRecord {
        taji_secrets::oauth::OAuthRecord {
            env: "paper".to_string(),
            client_id: "CID-TEST".to_string(),
            client_secret: "CS-TEST".to_string(),
            refresh_token: refresh.to_string(),
            access_token: String::new(),
            expires_at_unix: 0,
            account: "SIM-TEST".to_string(),
            redirect_uri: String::new(),
            issued_at_unix: 0,
        }
    }

    fn refresh_token_at(dir: &Path) -> Option<String> {
        let id = ProviderId::new(taji_tradestation::venue().wire()).unwrap();
        taji_secrets::oauth::read(dir, &id, session().as_deref()).map(|r| r.refresh_token)
    }

    /// The admitted fields `Egress` hands `Keep` for the TradeStation login
    /// minted under `sign_in`, its refresh token rotated.
    fn rotated() -> [(String, Zeroizing<String>); 3] {
        let field = |name: &str, value: &str| (name.to_string(), Zeroizing::new(value.to_string()));
        [
            field("client_id", "CID-TEST"),
            field("client_secret", "CS-TEST"),
            field("refresh_token", "RT-TEST-ROTATED"),
        ]
    }

    /// What `Egress` hands `Keep` beside `rotated`: the refresh token the
    /// rotation replaced.
    fn was() -> [(String, Zeroizing<String>); 1] {
        [(
            "refresh_token".to_string(),
            Zeroizing::new("RT-TEST".to_string()),
        )]
    }

    /// A bind's row record is no vault record: nothing is written for it, and
    /// while locked nothing is written at all.
    #[test]
    fn keep_writes_no_record_the_vault_does_not_hold() {
        let _guard = SESSION_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
        lock_session();
        let dir = tempfile::tempdir().unwrap();
        seal_at(dir.path(), None, None, None).expect("seal");
        let row = ProviderId::new("row-1").unwrap();
        assert!(Kept.keep("tradestation", "row-1", &rotated(), &was()));
        assert!(!VaultHandle::open(dir.path()).unwrap().present(&row));
        lock_session();
        assert!(
            !Kept.keep("tradestation", "row-1", &rotated(), &was()),
            "locked"
        );
        assert!(!VaultHandle::open(dir.path()).unwrap().present(&row));
    }

    /// A relink sealed another app's sign-in under the record: its refresh
    /// token is none the old login's rotation replaced, so nothing is written.
    #[test]
    fn keep_leaves_a_sign_in_of_another_client_id_unchanged() {
        let _guard = SESSION_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
        lock_session();
        let dir = tempfile::tempdir().unwrap();
        seal_at(dir.path(), None, None, None).expect("seal");
        let relinked = taji_secrets::oauth::OAuthRecord {
            client_id: "CID-OTHER".to_string(),
            ..sign_in("RT-OTHER")
        };
        super::super::ceremony::store_venue_oauth(taji_tradestation::venue(), &relinked)
            .expect("sealed");
        assert!(Kept.keep(
            "tradestation",
            taji_tradestation::venue().wire(),
            &rotated(),
            &was()
        ));
        let id = ProviderId::new(taji_tradestation::venue().wire()).unwrap();
        let held = taji_secrets::oauth::read(dir.path(), &id, session().as_deref()).expect("held");
        assert_eq!(
            taji_secrets::oauth::to_json(&held),
            taji_secrets::oauth::to_json(&relinked)
        );
        lock_session();
    }

    /// A vault file that cannot be opened has not taken the write.
    #[test]
    fn keep_answers_false_when_the_vault_file_cannot_be_opened() {
        let _guard = SESSION_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
        lock_session();
        let dir = tempfile::tempdir().unwrap();
        seal_at(dir.path(), None, None, None).expect("seal");
        std::fs::write(dir.path().join(VAULT_FILE), b"not a vault").unwrap();
        assert!(!Kept.keep(
            "tradestation",
            taji_tradestation::venue().wire(),
            &rotated(),
            &was()
        ));
        lock_session();
    }

    /// A relink of the same app sealed a fresh sign-in: the old login's
    /// rotation replaced none of its refresh tokens, so nothing is written.
    #[test]
    fn keep_leaves_a_fresh_sign_in_of_the_same_app_unchanged() {
        let _guard = SESSION_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
        lock_session();
        let dir = tempfile::tempdir().unwrap();
        seal_at(dir.path(), None, None, None).expect("seal");
        super::super::ceremony::store_venue_oauth(taji_tradestation::venue(), &sign_in("RT-FRESH"))
            .expect("sealed");
        assert!(Kept.keep(
            "tradestation",
            taji_tradestation::venue().wire(),
            &rotated(),
            &was()
        ));
        assert_eq!(refresh_token_at(dir.path()).as_deref(), Some("RT-FRESH"));
        lock_session();
    }

    /// The record the link seals a sign-in under is the one the hub admits it
    /// under in either env, so it is the record `Keep` is handed.
    #[test]
    fn the_sign_in_kept_is_the_record_the_link_seals_and_the_hub_admits() {
        let _vendors = crate::wire::fixture::composed();
        let _guard = SESSION_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
        lock_session();
        let dir = tempfile::tempdir().unwrap();
        seal_at(dir.path(), None, None, None).expect("seal");
        super::super::ceremony::store_venue_oauth(taji_tradestation::venue(), &sign_in("RT-TEST"))
            .expect("sealed");
        for env in [taji_trading::Env::Paper, taji_trading::Env::Live] {
            let record = taji_trading::config::key_record(env, taji_tradestation::venue())
                .expect("a record");
            assert!(Kept.keep("tradestation", record, &rotated(), &was()));
        }
        let id = ProviderId::new(taji_tradestation::venue().wire()).unwrap();
        let kept = taji_secrets::oauth::read(dir.path(), &id, session().as_deref()).expect("kept");
        assert_eq!(
            taji_secrets::oauth::to_json(&kept),
            taji_secrets::oauth::to_json(&sign_in("RT-TEST-ROTATED"))
        );
        lock_session();
    }

    /// A bound row's login is admitted under its row id: its rotation is
    /// written into the plugin's sign-in.
    #[test]
    fn a_rotation_for_a_row_record_is_kept_in_the_sign_in() {
        let _guard = SESSION_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
        lock_session();
        let dir = tempfile::tempdir().unwrap();
        seal_at(dir.path(), None, None, None).expect("seal");
        super::super::ceremony::store_venue_oauth(taji_tradestation::venue(), &sign_in("RT-TEST"))
            .expect("sealed");
        assert!(Kept.keep(
            "tradestation",
            "tradestation_paper_0000",
            &rotated(),
            &was()
        ));
        assert_eq!(
            refresh_token_at(dir.path()).as_deref(),
            Some("RT-TEST-ROTATED")
        );
        lock_session();
    }

    /// A mint while locked rotates the refresh token; the unlock's flush
    /// writes it, and only the flush.
    #[test]
    fn a_rotated_refresh_token_is_kept_and_flushed_after_a_lock() {
        use taji_brokerage::egress::Grant;
        use taji_tradestation::auth::{CLIENT_ID, CLIENT_SECRET, REFRESH_TOKEN, TokenStore};
        use wiremock::matchers::{method, path};
        use wiremock::{Mock, MockServer, ResponseTemplate};

        let _guard = SESSION_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
        lock_session();
        let dir = tempfile::tempdir().unwrap();
        let password = seal_at(dir.path(), None, None, None).expect("seal");
        super::super::ceremony::store_venue_oauth(taji_tradestation::venue(), &sign_in("RT-TEST"))
            .expect("sealed");
        lock_session();
        let egress = Egress::keeping(Arc::new(Kept));
        let value = |v: &str| Zeroizing::new(v.to_string());
        let login = egress.admit(Grant {
            plugin: "tradestation",
            record: taji_tradestation::venue().wire(),
            identity: &[CLIENT_ID, REFRESH_TOKEN],
            fields: vec![
                (CLIENT_ID, value("CID-TEST")),
                (CLIENT_SECRET, value("CS-TEST")),
                (REFRESH_TOKEN, value("RT-TEST")),
            ],
            hosts: &["127.0.0.1"],
            reveal: &[],
        });
        tokio::runtime::Runtime::new().unwrap().block_on(async {
            let server = MockServer::start().await;
            Mock::given(method("POST"))
                .and(path("/oauth/token"))
                .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                    "access_token": "AT-TEST-MINTED", "refresh_token": "RT-TEST-ROTATED", "expires_in": 1200,
                })))
                .expect(1)
                .mount(&server)
                .await;
            TokenStore::new(login, reqwest::Client::new())
                .with_signin_base(server.uri())
                .refresh()
                .await
                .expect("minted");
        });
        unlock_at(dir.path(), &password).expect("unlocked");
        assert_eq!(refresh_token_at(dir.path()).as_deref(), Some("RT-TEST"));
        egress.flush();
        assert_eq!(
            refresh_token_at(dir.path()).as_deref(),
            Some("RT-TEST-ROTATED")
        );
        lock_session();
    }

    /// A Schwab mint unlocked writes its rotated refresh token at once into
    /// the record the hub admits the sign-in under, the rest of it unchanged.
    #[test]
    fn a_rotated_schwab_refresh_token_is_kept_in_the_hubs_record() {
        use taji_brokerage::egress::Grant;
        use taji_schwab::auth::{CLIENT_ID, CLIENT_SECRET, REFRESH_TOKEN, TOKEN_PATH};
        use wiremock::matchers::{method, path};
        use wiremock::{Mock, MockServer, ResponseTemplate};

        let _vendors = crate::wire::fixture::composed();
        let _guard = SESSION_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
        lock_session();
        let dir = tempfile::tempdir().unwrap();
        seal_at(dir.path(), None, None, None).expect("seal");
        super::super::ceremony::store_venue_oauth(taji_schwab::venue(), &sign_in("RT-TEST"))
            .expect("sealed");
        let record =
            taji_trading::config::key_record(taji_trading::Env::Live, taji_schwab::venue())
                .expect("a record");
        let value = |v: &str| Zeroizing::new(v.to_string());
        let login = Egress::keeping(Arc::new(Kept)).admit(Grant {
            plugin: "schwab",
            record,
            identity: &[CLIENT_ID, REFRESH_TOKEN],
            fields: vec![
                (CLIENT_ID, value("CID-TEST")),
                (CLIENT_SECRET, value("CS-TEST")),
                (REFRESH_TOKEN, value("RT-TEST")),
            ],
            hosts: &["127.0.0.1"],
            reveal: &[],
        });
        tokio::runtime::Runtime::new().unwrap().block_on(async {
            let server = MockServer::start().await;
            Mock::given(method("POST"))
                .and(path(TOKEN_PATH))
                .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                    "access_token": "AT-TEST-MINTED", "refresh_token": "RT-TEST-ROTATED", "expires_in": 1800,
                })))
                .expect(1)
                .mount(&server)
                .await;
            let tokens = taji_schwab::TokenStore::new(login, &server.uri());
            tokens.token().await.expect("minted");
            assert!(tokens.rotated());
        });
        let id = ProviderId::new(taji_schwab::venue().wire()).unwrap();
        let kept = taji_secrets::oauth::read(dir.path(), &id, session().as_deref()).expect("kept");
        assert_eq!(
            taji_secrets::oauth::to_json(&kept),
            taji_secrets::oauth::to_json(&sign_in("RT-TEST-ROTATED"))
        );
        lock_session();
    }

    /// A fake Robinhood agentic vendor on `server`: a grant rotating to
    /// `rotated`, the handshake, and a listing of one tradable account.
    async fn agentic_vendor(server: &wiremock::MockServer, rotated: &str) {
        let _vendors = crate::wire::fixture::composed();
        use wiremock::matchers::{body_partial_json, method, path};
        use wiremock::{Mock, ResponseTemplate};
        let rpc = |result: serde_json::Value| {
            ResponseTemplate::new(200)
                .set_body_json(serde_json::json!({"jsonrpc": "2.0", "id": 1, "result": result}))
        };
        Mock::given(method("POST"))
            .and(path("/oauth2/token/"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "access_token": "AT-TEST-MINTED", "refresh_token": rotated, "expires_in": 502_819,
            })))
            .expect(1)
            .mount(server)
            .await;
        Mock::given(body_partial_json(
            serde_json::json!({"method": "initialize"}),
        ))
        .respond_with(rpc(serde_json::json!({"protocolVersion": "2025-06-18"})))
        .mount(server)
        .await;
        Mock::given(body_partial_json(
            serde_json::json!({"method": "notifications/initialized"}),
        ))
        .respond_with(ResponseTemplate::new(200))
        .mount(server)
        .await;
        Mock::given(body_partial_json(
            serde_json::json!({"method": "tools/call"}),
        ))
        .respond_with(rpc(
            serde_json::json!({"structuredContent": {"data": {"accounts": [{
                "account_number": "ACCOUNT-TEST", "type": "cash", "agentic_allowed": true,
            }]}}}),
        ))
        .mount(server)
        .await;
    }

    /// A Robinhood agentic sign-in, a public client's.
    fn agentic_sign_in(client_id: &str, refresh: &str) -> taji_secrets::oauth::OAuthRecord {
        taji_secrets::oauth::OAuthRecord {
            env: "live".to_string(),
            client_secret: String::new(),
            client_id: client_id.to_string(),
            account: "ACCOUNT-TEST".to_string(),
            ..sign_in(refresh)
        }
    }

    /// An agentic grant unlocked writes its rotated refresh token at once into
    /// the hub's record, the rest of it unchanged.
    #[test]
    fn a_rotated_agentic_refresh_token_is_kept_in_its_record() {
        use taji_brokerage::egress::Grant;
        use taji_robinhood::mcp::{CLIENT_ID, McpSession, REFRESH_TOKEN};

        let _guard = SESSION_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
        lock_session();
        let dir = tempfile::tempdir().unwrap();
        seal_at(dir.path(), None, None, None).expect("seal");
        let venue = taji_robinhood::venue();
        super::super::ceremony::store_venue_oauth(venue, &agentic_sign_in("CID-KEPT", "RT-TEST"))
            .expect("sealed");
        let value = |v: &str| Zeroizing::new(v.to_string());
        let login = Egress::keeping(Arc::new(Kept)).admit(Grant {
            plugin: venue.wire(),
            record: venue.wire(),
            identity: &[CLIENT_ID, REFRESH_TOKEN],
            fields: vec![
                (CLIENT_ID, value("CID-KEPT")),
                (REFRESH_TOKEN, value("RT-TEST")),
            ],
            hosts: &["127.0.0.1"],
            reveal: &[],
        });
        tokio::runtime::Runtime::new().unwrap().block_on(async {
            let server = wiremock::MockServer::start().await;
            agentic_vendor(&server, "RT-TEST-ROTATED").await;
            let session = McpSession::new(login).at_endpoint(&server.uri());
            session.accounts().await.expect("listed");
        });
        let id = ProviderId::new(venue.wire()).unwrap();
        let kept = taji_secrets::oauth::read(dir.path(), &id, session().as_deref()).expect("kept");
        assert_eq!(
            taji_secrets::oauth::to_json(&kept),
            taji_secrets::oauth::to_json(&agentic_sign_in("CID-KEPT", "RT-TEST-ROTATED"))
        );
        lock_session();
    }

    /// A link's check and the login its seal admits are one login, as
    /// `kernel.rs`'s `Linked` arm commits it: what the check's listing
    /// rotated lands in the record the link seals.
    #[test]
    fn a_checked_agentic_login_and_its_seat_are_one_login() {
        let _guard = SESSION_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
        lock_session();
        let dir = tempfile::tempdir().unwrap();
        seal_at(dir.path(), None, None, None).expect("seal");
        let venue = taji_robinhood::venue();
        let rt = tokio::runtime::Runtime::new().unwrap();
        let server = rt.block_on(wiremock::MockServer::start());
        rt.block_on(agentic_vendor(&server, "RT-CHECK-ROTATED"));
        let outcome = rt.block_on(super::super::ceremony::link(
            venue,
            taji_trading::Env::Live,
            std::sync::Arc::new(taji_robinhood::link::Auth::at(&server.uri())),
            super::super::ceremony::Proving::grant_given(super::super::ceremony::Credentials::new(
                "RT-CHECK".into(),
                "CID-CHECK".into(),
            )),
        ));
        let super::super::ceremony::CeremonyOutcome::Linked(super::super::ceremony::Linked {
            seal: Some(super::super::ceremony::Seal::Oauth(record)),
            checked,
            ..
        }) = outcome
        else {
            panic!("linked: {outcome:?}");
        };
        // The check record `taji_trading::creds::CHECKING` names.
        let check = egress().login(venue.wire(), "check");
        let check = check.expect("the check's login is held").id().clone();
        super::super::ceremony::store_venue_oauth(venue, &record).expect("sealed");
        drop(checked);
        let seat = egress()
            .login(venue.wire(), venue.wire())
            .expect("the seat's login");
        assert_eq!(seat.id(), &check, "one login");
        let id = ProviderId::new(venue.wire()).unwrap();
        let kept = taji_secrets::oauth::read(dir.path(), &id, session().as_deref()).expect("kept");
        assert_eq!(kept.refresh_token, "RT-CHECK-ROTATED");
        lock_session();
    }

    /// `client_id` and `refresh` admitted into `egress` under `record`, as
    /// the hub admits the agentic sign-in.
    fn agentic_admit(
        egress: &Egress,
        record: &str,
        client_id: &str,
        refresh: &str,
    ) -> taji_brokerage::egress::Login {
        use taji_plugin::vendor::oauth::{CLIENT_ID, CLIENT_SECRET, REFRESH_TOKEN};
        let value = |v: &str| Zeroizing::new(v.to_string());
        egress.admit(taji_brokerage::egress::Grant {
            plugin: taji_robinhood::venue().wire(),
            record,
            identity: &[CLIENT_ID, CLIENT_SECRET, REFRESH_TOKEN],
            fields: vec![
                (CLIENT_ID, value(client_id)),
                (CLIENT_SECRET, value("")),
                (REFRESH_TOKEN, value(refresh)),
            ],
            hosts: &["127.0.0.1"],
            reveal: &[],
        })
    }

    /// An unlink while a session holds the login: the grant it then makes
    /// rotates into a login no record names, and once the session drops the
    /// vault, which holds no record, takes nothing and the table holds nothing.
    #[test]
    fn a_rotation_after_an_unlink_leaves_the_table() {
        let _guard = SESSION_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
        lock_session();
        let dir = tempfile::tempdir().unwrap();
        seal_at(dir.path(), None, None, None).expect("seal");
        let venue = taji_robinhood::venue();
        super::super::ceremony::store_venue_oauth(
            venue,
            &agentic_sign_in("CID-UNLINK", "RT-UNLINK"),
        )
        .expect("sealed");
        let egress = Egress::keeping(Arc::new(Kept));
        let login = agentic_admit(&egress, venue.wire(), "CID-UNLINK", "RT-UNLINK");
        let seated = login.id().clone();
        let id = ProviderId::new(venue.wire()).unwrap();
        session().expect("open").delete(&id).expect("unlinked");
        egress.forget(venue.wire(), venue.wire());
        tokio::runtime::Runtime::new().unwrap().block_on(async {
            let server = wiremock::MockServer::start().await;
            agentic_vendor(&server, "RT-UNLINK-ROTATED").await;
            let session = taji_robinhood::mcp::McpSession::new(login).at_endpoint(&server.uri());
            session.accounts().await.expect("listed");
        });
        let again = agentic_admit(&egress, venue.wire(), "CID-UNLINK", "RT-UNLINK");
        assert_ne!(again.id(), &seated, "the rotated login left the table");
        assert!(taji_secrets::oauth::read(dir.path(), &id, session().as_deref()).is_none());
        lock_session();
    }

    /// The vault locks while a link's check runs: the check's rotation waits,
    /// the commit fails, and the first flush the vault can answer finds no
    /// record to keep it in, so the table holds nothing.
    #[test]
    fn a_link_whose_vault_locked_mid_check_leaves_the_table() {
        let _guard = SESSION_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
        lock_session();
        let dir = tempfile::tempdir().unwrap();
        let password = seal_at(dir.path(), None, None, None).expect("seal");
        let venue = taji_robinhood::venue();
        let rt = tokio::runtime::Runtime::new().unwrap();
        let server = rt.block_on(wiremock::MockServer::start());
        rt.block_on(agentic_vendor(&server, "RT-LOCKED-ROTATED"));
        lock_session();
        let outcome = rt.block_on(super::super::ceremony::link(
            venue,
            taji_trading::Env::Live,
            std::sync::Arc::new(taji_robinhood::link::Auth::at(&server.uri())),
            super::super::ceremony::Proving::grant_given(super::super::ceremony::Credentials::new(
                "RT-LOCKED".into(),
                "CID-LOCKED".into(),
            )),
        ));
        let check = egress().login(venue.wire(), "check");
        let check = check.expect("the check's login is held").id().clone();
        let super::super::ceremony::CeremonyOutcome::Linked(super::super::ceremony::Linked {
            seal: Some(super::super::ceremony::Seal::Oauth(record)),
            ..
        }) = &outcome
        else {
            panic!("linked: {outcome:?}");
        };
        assert!(super::super::ceremony::store_venue_oauth(venue, record).is_err());
        drop(outcome);
        unlock_at(dir.path(), &password).expect("unlocked");
        egress().flush();
        let again = agentic_admit(&egress(), "check", "CID-LOCKED", "RT-LOCKED");
        assert_ne!(again.id(), &check, "the check's login left the table");
        drop(again);
        egress().forget(venue.wire(), "check");
        lock_session();
    }

    /// A TradeStation auth whose check and re-detect mint on the candidate's
    /// login at the sign-in base it holds, then accept `SIM-TEST`.
    struct Minting(String);

    impl Minting {
        async fn mint(
            &self,
            candidate: taji_plugin::vendor::Candidate<'_>,
        ) -> taji_plugin::vendor::LinkVerdict {
            let login = candidate.login.expect("a login").clone();
            taji_tradestation::auth::TokenStore::new(login, reqwest::Client::new())
                .with_signin_base(self.0.clone())
                .refresh()
                .await
                .expect("minted");
            taji_plugin::vendor::LinkVerdict::Accepted(taji_plugin::vendor::Accepted {
                accounts: vec![("SIM-TEST".into(), false, "margin".into())],
                named: Some("SIM-TEST".into()),
                ..Default::default()
            })
        }
    }

    #[async_trait::async_trait]
    impl taji_plugin::vendor::Auth for Minting {
        fn id(&self) -> &'static str {
            "tradestation"
        }
        fn hosts(&self, _: taji_trading::Env) -> Vec<String> {
            vec!["127.0.0.1".to_string()]
        }
        async fn check(
            &self,
            candidate: taji_plugin::vendor::Candidate<'_>,
        ) -> taji_plugin::vendor::LinkVerdict {
            self.mint(candidate).await
        }
        async fn again(
            &self,
            candidate: taji_plugin::vendor::Candidate<'_>,
        ) -> Option<taji_plugin::vendor::LinkVerdict> {
            Some(self.mint(candidate).await)
        }
    }

    /// A TradeStation token endpoint that rotates the refresh token to
    /// `rotated`, once.
    async fn rotating(rotated: &str) -> wiremock::MockServer {
        use wiremock::matchers::{method, path};
        use wiremock::{Mock, MockServer, ResponseTemplate};
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/oauth/token"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "access_token": "AT-TEST", "refresh_token": rotated, "expires_in": 1200,
            })))
            .expect(1)
            .mount(&server)
            .await;
        server
    }

    /// A TradeStation sign-in as a link or re-detect proves it, holding no
    /// access token.
    fn ts_tokens(client_id: &str, refresh: &str) -> super::super::oauth::Tokens {
        super::super::oauth::Tokens {
            client_id: client_id.to_string(),
            client_secret: "CS-TEST".to_string(),
            refresh_token: refresh.to_string(),
            access_token: String::new(),
            expires_at_unix: 0,
            issued_at_unix: 0,
            redirect_uri: String::new(),
        }
    }

    /// A link that pastes a refresh token its check rotates seals
    /// the rotated one, committed as `kernel.rs`'s `Seal::Oauth` arm commits it.
    #[test]
    fn a_pasted_refresh_tokens_rotation_is_the_one_sealed() {
        use super::super::ceremony::{CeremonyOutcome, Linked, Proving, Seal};
        let _vendors = crate::wire::fixture::composed();
        let _guard = SESSION_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
        lock_session();
        let dir = tempfile::tempdir().unwrap();
        seal_at(dir.path(), None, None, None).expect("seal");
        let ts = taji_tradestation::venue();
        let rt = tokio::runtime::Runtime::new().unwrap();
        let server = rt.block_on(rotating("RT-ROTATED-102"));
        let outcome = rt.block_on(super::super::ceremony::link_at(
            ts,
            taji_trading::Env::Paper,
            Arc::new(Minting(server.uri())),
            Proving::Tokens(ts_tokens("fake-client", "RT-PASTED-102")),
            dir.path(),
        ));
        let CeremonyOutcome::Linked(Linked {
            seal: Some(Seal::Oauth(record)),
            checked,
            ..
        }) = outcome
        else {
            panic!("linked: {outcome:?}");
        };
        super::super::ceremony::store_venue_oauth(ts, &record).expect("sealed");
        drop(checked);
        assert_eq!(
            refresh_token_at(dir.path()).as_deref(),
            Some("RT-ROTATED-102")
        );
        lock_session();
    }

    /// A re-detect that rotates the seated refresh token keeps the
    /// rotated one in the vault.
    #[test]
    fn a_redetects_rotation_is_kept_in_the_vault() {
        use super::super::ceremony::{CeremonyOutcome, Proving};
        let _vendors = crate::wire::fixture::composed();
        let _guard = SESSION_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
        lock_session();
        let dir = tempfile::tempdir().unwrap();
        seal_at(dir.path(), None, None, None).expect("seal");
        let ts = taji_tradestation::venue();
        let seated = taji_secrets::oauth::OAuthRecord {
            client_id: "fake-client".to_string(),
            ..sign_in("RT-SEATED-103")
        };
        super::super::ceremony::store_venue_oauth(ts, &seated).expect("sealed");
        let rt = tokio::runtime::Runtime::new().unwrap();
        let server = rt.block_on(rotating("RT-ROTATED-103"));
        let outcome = rt.block_on(super::super::ceremony::redetect(
            ts,
            taji_trading::Env::Paper,
            Arc::new(Minting(server.uri())),
            Proving::Tokens(ts_tokens(&seated.client_id, &seated.refresh_token)),
        ));
        assert!(
            matches!(outcome, CeremonyOutcome::Linked(_)),
            "re-detected: {outcome:?}"
        );
        assert_eq!(
            refresh_token_at(dir.path()).as_deref(),
            Some("RT-ROTATED-103")
        );
        lock_session();
    }

    fn unix(at: SystemTime) -> Option<i64> {
        i64::try_from(at.duration_since(SystemTime::UNIX_EPOCH).ok()?.as_secs()).ok()
    }
}
