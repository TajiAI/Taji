//! Vault lifecycle and secret operations.
//!
//! ONE sealing tier: the password `taji-link` mints. The lifecycle is `open` →
//! `unlock` (creating the vault on first run) → `store`/`read`/`delete` →
//! `lock`, plus `seal_with_passphrase` (a re-seal under a new password) and the
//! device slot (`seal`, `enroll_device`, `unlock_device`). The
//! key derivation lives in [`crate::kdf`]. Also here: promptless presence
//! ([`VaultHandle::present`], from the plaintext record index). When a vault
//! locks is the app's policy, not this crate's: [`UnlockedVault::lock`] zeroizes
//! the DEK in place for every holder.
//!
//! No OS keychain. An op with no password does not run
//! and has nothing to fall back to.

use std::collections::HashMap;
use std::fmt;
use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, LazyLock, Mutex, MutexGuard, PoisonError};

use hkdf::Hkdf;
use hmac::{Hmac, KeyInit, Mac};
use sha2::Sha256;
use subtle::ConstantTimeEq;
use zeroize::Zeroizing;

use crate::device;
use crate::envelope;
use crate::error::VaultError;
use crate::format::{
    DEK_LEN, DEVICE_SECRET_LEN, DeviceSlot, Header, KEY_ID_LEN, MAX_VAULT_FILE_LEN, NONCE_LEN,
    SALT_LEN, SealedRecord, TAG_LEN, WRAPPED_DEK_LEN, read_records, write_records,
};
use crate::kdf;
use crate::secret::{ProviderId, SecretBytes};

/// Serializes first-time vault creation **within this process** — the first of
/// two layers guarding the creation critical section. Creating a vault is a
/// two-part critical section — derive `K_wrap`, then wrap a fresh DEK and write
/// the file — that MUST be atomic: two concurrent first-unlocks would otherwise
/// each write a file, the loser's records sealed under a DEK nothing holds.
///
/// This mutex serializes **threads within one process** (cheap — no filesystem
/// or fd churn on the common path). The **cross-process** variant of the same
/// race — any second process on one `state_dir`, since `taji::instance` stops
/// only a second kernel — is closed by the second layer,
/// [`CreateLock`] (a `state_dir`-scoped advisory file lock), acquired *inside*
/// this mutex in [`VaultHandle::create_absent`]. Lock order is always mutex →
/// file lock; nothing else takes the file lock, so no deadlock is possible.
static VAULT_CREATE_LOCK: Mutex<()> = Mutex::new(());

/// Per-vault-path write serialization for `store`/`update`/`delete`.
/// Each mutation acquires its path's lock, re-reads on-disk truth under it, and
/// applies its single-record delta before writing — so two `UnlockedVault`
/// instances over one path MERGE their records rather than last-writer-clobber.
/// In-process only by design: every vault WRITER lives inside the single app
/// process, so writes need no cross-process file lock; only first-creation
/// carries the cross-process [`CreateLock`]. The registry grows one
/// entry per distinct vault path ever written (one, in the single-vault app).
static VAULT_WRITE_LOCKS: LazyLock<Mutex<HashMap<PathBuf, Arc<Mutex<()>>>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

/// The write lock for `path`, creating it on first use. The registry mutex is
/// held only for the lookup — never across the returned per-path lock or any
/// I/O — so distinct paths never serialize against each other.
fn write_lock_for(path: &Path) -> Arc<Mutex<()>> {
    let mut registry = VAULT_WRITE_LOCKS
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    registry
        .entry(path.to_path_buf())
        .or_insert_with(|| Arc::new(Mutex::new(())))
        .clone()
}

/// Monotonic per-writer suffix for temp-file uniqueness (see `atomic_write`).
static TMP_SEQ: AtomicU64 = AtomicU64::new(0);

/// Largest plaintext a single record may hold.
pub const MAX_SECRET_BYTES: usize = crate::format::MAX_RECORD_CIPHERTEXT_LEN - TAG_LEN;

/// A vault opened but not yet unlocked. Holds the parsed header and the sealed
/// (still-encrypted) records — no plaintext, no key material.
pub struct VaultHandle {
    path: PathBuf,
    state: OnDisk,
}

enum OnDisk {
    /// No vault file yet — the first `unlock` will create one.
    Absent,
    /// An existing vault: parsed header + sealed records.
    Existing {
        header: Box<Header>,
        records: Vec<SealedRecord>,
    },
}

impl VaultHandle {
    /// Open (but do not unlock) the vault under `state_dir`. Reads and parses
    /// the header + sealed records if the file exists; otherwise records that
    /// the vault is absent so the first `unlock` can create it. Never decrypts.
    pub fn open(state_dir: impl AsRef<Path>) -> Result<Self, VaultError> {
        let path = state_dir.as_ref().join("secrets").join("vault.taji");
        let state = if path.exists() {
            let (header, records) = load_from_disk(&path)?;
            OnDisk::Existing {
                header: Box::new(header),
                records,
            }
        } else {
            OnDisk::Absent
        };
        Ok(VaultHandle { path, state })
    }

    /// Whether a vault file already exists on disk (has been created + sealed).
    #[must_use]
    pub fn exists(&self) -> bool {
        matches!(self.state, OnDisk::Existing { .. })
    }

    /// Whether the vault holds a secret for `provider` — the vault's
    /// authoritative, **promptless** presence signal
    /// (presence without unlock). Read from the plaintext record index loaded at
    /// [`open`](Self::open): provider ids are non-secret (they are the record
    /// AAD, never encrypted), so this never decrypts. An absent (never-created)
    /// vault holds no records → always `false`.
    ///
    /// THE gate before any unlock: an unlock on an absent vault CREATES one, so
    /// a read or a delete that skipped this would seal a fresh vault as a side
    /// effect of finding nothing.
    ///
    /// This is the vault's own source of truth for what it stores. The
    /// Sources surface's `sources/<provider>.json` display markers are owned by
    /// `taji::entitlements` (a higher layer) and are a cache/projection
    /// reconciled *against* this — the low-level vault never reads
    /// that entitlements artifact.
    #[must_use]
    pub fn present(&self, provider: &ProviderId) -> bool {
        match &self.state {
            OnDisk::Existing { records, .. } => records.iter().any(|r| r.provider == *provider),
            OnDisk::Absent => false,
        }
    }

    /// Unlock the vault under `password`, deriving `K_wrap` from the header
    /// salt and unwrapping the DEK. On an **absent** vault this CREATES one
    /// sealed under `password` and returns it unlocked — the one bootstrap.
    ///
    /// # Errors
    /// [`VaultError::Decryption`] for a wrong password (opaque by construction),
    /// and the I/O and format errors of a malformed file.
    pub fn unlock(&self, password: &SecretBytes) -> Result<UnlockedVault, VaultError> {
        match &self.state {
            OnDisk::Existing { header, records } => self.unlock_existing(header, records, password),
            OnDisk::Absent => self.create_absent(password, None),
        }
    }

    /// [`unlock`](Self::unlock) with the device slot `(credential_id, salt,
    /// secret)` enrolled too: an absent vault is created with both slots in one
    /// write, so its file never exists without the device slot.
    pub fn seal(
        &self,
        password: &SecretBytes,
        device: (&[u8], &[u8; DEVICE_SECRET_LEN], &[u8; DEVICE_SECRET_LEN]),
    ) -> Result<UnlockedVault, VaultError> {
        match &self.state {
            OnDisk::Existing { header, records } => {
                let vault = self.unlock_existing(header, records, password)?;
                vault.enroll_device(device.0, device.1, device.2)?;
                Ok(vault)
            }
            OnDisk::Absent => self.create_absent(password, Some(device)),
        }
    }

    /// Creation path for a vault that was absent at `open()` time. That `Absent`
    /// snapshot is a TOCTOU — a concurrent caller (this process *or another*) may
    /// have created the vault since. Serialize creation under **both** layers —
    /// the in-process [`VAULT_CREATE_LOCK`] mutex and the cross-process
    /// [`CreateLock`] file lock — then re-read disk truth *under the locks*, so
    /// exactly one caller anywhere creates the vault (key material + file,
    /// atomically) and every other caller loads the vault it just wrote.
    fn create_absent(
        &self,
        password: &SecretBytes,
        device: Option<(&[u8], &[u8; DEVICE_SECRET_LEN], &[u8; DEVICE_SECRET_LEN])>,
    ) -> Result<UnlockedVault, VaultError> {
        // Layer 1: serialize sessions within this process.
        let _proc_guard = VAULT_CREATE_LOCK
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        // Layer 2: serialize creation across processes sharing this `state_dir`.
        // Held (blocking) across the whole derive + file-write critical section
        // below; released on drop, and kernel-released if we die mid-creation so
        // a crash can never leave a stale lock. Always acquired *inside* the
        // mutex (fixed order → deadlock-free).
        let _xproc_guard = CreateLock::acquire(&self.path)?;
        // Re-read disk truth under both locks: whoever won the race may have
        // created the vault since our `open()` snapshot.
        if self.path.exists() {
            let (header, records) = load_from_disk(&self.path)?;
            let vault = self.unlock_existing(&header, &records, password)?;
            if let Some((credential_id, salt, secret)) = device {
                vault.enroll_device(credential_id, salt, secret)?;
            }
            return Ok(vault);
        }
        let salt: [u8; SALT_LEN] = envelope::random_array()?;
        let k_wrap = kdf::argon2id_derive(password.expose(), &salt)?;
        self.create_with_wrap(salt, &k_wrap, device)
    }

    /// The device slot's credential id and salt, for the kernel to ask the
    /// device with. Promptless: reads the header only.
    #[must_use]
    pub fn device(&self) -> Option<(Vec<u8>, [u8; DEVICE_SECRET_LEN])> {
        match &self.state {
            OnDisk::Existing { header, .. } => header
                .device
                .as_ref()
                .map(|slot| (slot.credential_id.clone(), slot.salt)),
            OnDisk::Absent => None,
        }
    }

    /// Unlock through the device slot with the secret the device answered
    /// for its credential and salt.
    ///
    /// # Errors
    /// [`VaultError::NoDevice`] with no vault or no device slot,
    /// [`VaultError::DeviceInvalid`] when `secret` does not unwrap it.
    pub fn unlock_device(
        &self,
        secret: &[u8; DEVICE_SECRET_LEN],
    ) -> Result<UnlockedVault, VaultError> {
        let OnDisk::Existing { header, records } = &self.state else {
            return Err(VaultError::NoDevice);
        };
        let dek = device::open(header, secret)?;
        Ok(self.assemble(Header::clone(header), dek, records.clone()))
    }

    fn unlock_existing(
        &self,
        header: &Header,
        records: &[SealedRecord],
        password: &SecretBytes,
    ) -> Result<UnlockedVault, VaultError> {
        let k_wrap = kdf::argon2id_derive(password.expose(), &header.salt)?;
        let aad = header.password_aad();
        let dek = envelope::unwrap_dek(&k_wrap, &header.dek_nonce, &header.wrapped_dek, &aad)?;
        Ok(self.assemble(header.clone(), dek, records.to_vec()))
    }

    /// Generate a fresh DEK + `key_id` + wrap-nonce, wrap the DEK under
    /// `k_wrap` bound to the `salt` header, persist an empty sealed vault (so a
    /// crash before the first `store` still leaves a valid, unlockable file),
    /// with `device`'s slot when given, and return it unlocked.
    fn create_with_wrap(
        &self,
        salt: [u8; SALT_LEN],
        k_wrap: &[u8; DEK_LEN],
        device: Option<(&[u8], &[u8; DEVICE_SECRET_LEN], &[u8; DEVICE_SECRET_LEN])>,
    ) -> Result<UnlockedVault, VaultError> {
        let dek: Zeroizing<[u8; DEK_LEN]> = Zeroizing::new(envelope::random_array()?);
        let key_id: [u8; KEY_ID_LEN] = envelope::random_array()?;
        let dek_nonce: [u8; NONCE_LEN] = envelope::random_array()?;

        let mut header = Header {
            salt,
            key_id,
            dek_nonce,
            wrapped_dek: [0u8; WRAPPED_DEK_LEN],
            device: None,
        };
        let aad = header.password_aad();
        header.wrapped_dek = envelope::wrap_dek(k_wrap, &dek, &dek_nonce, &aad)?;
        if let Some((credential_id, salt, secret)) = device {
            header.device = Some(device::seal(&header, &dek, credential_id, salt, secret)?);
        }

        write_vault_file(&self.path, &header, &[])?;
        Ok(self.assemble(header, dek, Vec::new()))
    }

    fn assemble(
        &self,
        header: Header,
        dek: Zeroizing<[u8; DEK_LEN]>,
        records: Vec<SealedRecord>,
    ) -> UnlockedVault {
        UnlockedVault {
            path: self.path.clone(),
            inner: Mutex::new(Unlocked {
                header,
                dek: Some(dek),
                records,
            }),
        }
    }
}

/// An unlocked vault. The DEK lives only here (zeroized on `lock`/drop). Secret
/// operations take `&self` — the record set + DEK sit behind a `Mutex`, so an
/// `UnlockedVault` is safely shared across the engine's threads.
///
/// **Concurrency contract.**
/// Every write (`store`/`update`/`delete`, the re-seal, the device slot) is
/// safe across **multiple `UnlockedVault` instances over one
/// path**, from any threads. Each mutation takes that path's process-global write
/// lock ([`write_lock_for`]) and **re-reads on-disk truth under the lock** before
/// applying its single-record delta, so two instances writing concurrently MERGE
/// their records rather than last-writer-clobber (every file write is also
/// internally atomic via a per-writer temp name — no torn file), and `read`
/// re-reads disk too, so a long-lived instance never answers off a stale index.
/// The app holds one instance behind an `Arc` for its unlocked session.
/// The serialization is **in-process by design**: every vault WRITER lives
/// inside the single app process (the headless pipeline stays off-vault), so
/// writes need no cross-process file lock; only first-creation carries the
/// cross-process [`CreateLock`], so racing creators still converge on one
/// vault.
pub struct UnlockedVault {
    path: PathBuf,
    inner: Mutex<Unlocked>,
}

struct Unlocked {
    header: Header,
    /// `None` once [`UnlockedVault::lock`] has zeroized (dropped) the DEK in place.
    dek: Option<Zeroizing<[u8; DEK_LEN]>>,
    records: Vec<SealedRecord>,
}

/// Redacted, lock-free `Debug` — never prints the DEK or record contents, and
/// never takes the inner lock (so it can't deadlock or block on a held guard).
impl fmt::Debug for UnlockedVault {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("UnlockedVault")
            .field("dek", &"<redacted>")
            .finish_non_exhaustive()
    }
}

impl UnlockedVault {
    fn guard(&self) -> std::sync::MutexGuard<'_, Unlocked> {
        // A prior panic under the lock poisons it, but the record set is still
        // structurally valid — recover the guard rather than propagate.
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The guard for a **secret** op, held for the op's whole duration: a
    /// [`lock`](Self::lock) waits on the same guard, so an op completes or
    /// never starts. [`VaultError::Locked`] once the DEK is gone.
    fn active_guard(&self) -> Result<MutexGuard<'_, Unlocked>, VaultError> {
        let g = self.guard();
        if g.dek.is_none() {
            return Err(VaultError::Locked);
        }
        Ok(g)
    }

    /// Store (or replace) a provider's secret. **Durable-before-return:** the
    /// record is sealed and atomically persisted before this returns, so
    /// [`VaultHandle::present`] reports it the instant the call succeeds and the
    /// entitlements ceremony can safely flip its `sources/<provider>.json`
    /// "linked" marker *after* (write-before-flip — that marker
    /// ordering lives in `taji::entitlements`, not here).
    pub fn store(&self, provider: &ProviderId, secret: &SecretBytes) -> Result<(), VaultError> {
        let mut g = self.active_guard()?;
        let (nonce, ciphertext) = sealed(&g, provider, secret)?;

        // Serialize the read-modify-write across every
        // in-process `UnlockedVault` over this path, and re-read on-disk truth
        // under the lock, so a concurrent writer's records are MERGED, never
        // clobbered. The instance's own `g.records` snapshot may be stale; disk
        // is authoritative.
        let path_lock = write_lock_for(&self.path);
        let _wguard = path_lock.lock().unwrap_or_else(PoisonError::into_inner);
        match load_from_disk(&self.path) {
            Ok((header, mut records)) => {
                upsert_record(&mut records, provider, nonce, ciphertext);
                write_vault_file(&self.path, &header, &records)?;
                g.records = records;
                g.header = header;
            }
            // The file vanished since unlock: `store` means
            // "make this record exist", so re-establish the file from THIS
            // instance's own header (its DEK) with ONLY the record being stored —
            // records deleted from disk stay deleted (no resurrection). Persist
            // BEFORE touching the instance snapshot (durable-before-return), so a
            // failed write leaves `g.records` unchanged.
            Err(VaultError::Io(e)) if e.kind() == std::io::ErrorKind::NotFound => {
                let mut records = Vec::new();
                upsert_record(&mut records, provider, nonce, ciphertext);
                write_vault_file(&self.path, &g.header, &records)?;
                g.records = records;
            }
            Err(e) => return Err(e),
        }
        Ok(())
    }

    /// Replace a provider's stored secret with what `f` makes of it, `None`
    /// leaving it as is; nothing when none is stored. The read and the write
    /// are one turn of the locks [`store`](Self::store) and
    /// [`delete`](Self::delete) take, so neither lands between them.
    pub fn update(
        &self,
        provider: &ProviderId,
        f: impl FnOnce(&SecretBytes) -> Option<SecretBytes>,
    ) -> Result<(), VaultError> {
        let mut g = self.active_guard()?;
        let path_lock = write_lock_for(&self.path);
        let _wguard = path_lock.lock().unwrap_or_else(PoisonError::into_inner);
        let (header, mut records) = match load_from_disk(&self.path) {
            Ok(loaded) => loaded,
            Err(VaultError::Io(e)) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(e) => return Err(e),
        };
        let Some(rec) = records.iter().find(|r| r.provider == *provider) else {
            return Ok(());
        };
        let aad = crate::format::record_aad(provider);
        let dek = g.dek.as_ref().ok_or(VaultError::Locked)?;
        let held = SecretBytes::new(envelope::open(dek, &rec.nonce, &rec.ciphertext, &aad)?);
        let Some(next) = f(&held) else {
            return Ok(());
        };
        let (nonce, ciphertext) = sealed(&g, provider, &next)?;
        upsert_record(&mut records, provider, nonce, ciphertext);
        write_vault_file(&self.path, &header, &records)?;
        g.records = records;
        g.header = header;
        Ok(())
    }

    /// Read and decrypt a provider's secret, or `None` if not stored. Disk is
    /// the truth, as for `store`: a long-lived handle sees what another wrote.
    pub fn read(&self, provider: &ProviderId) -> Result<Option<SecretBytes>, VaultError> {
        let mut g = self.active_guard()?;
        match load_from_disk(&self.path) {
            Ok((header, records)) => {
                g.header = header;
                g.records = records;
            }
            Err(VaultError::Io(e)) if e.kind() == std::io::ErrorKind::NotFound => {
                g.records.clear();
            }
            Err(e) => return Err(e),
        }
        let Some(rec) = g.records.iter().find(|r| r.provider == *provider) else {
            return Ok(None);
        };
        let aad = crate::format::record_aad(provider);
        let dek = g.dek.as_ref().ok_or(VaultError::Locked)?;
        let plaintext = envelope::open(dek, &rec.nonce, &rec.ciphertext, &aad)?;
        Ok(Some(SecretBytes::new(plaintext)))
    }

    /// Remove a provider's secret. **Durable-before-return:** the vault record
    /// is atomically gone before this returns, so [`VaultHandle::present`] stops
    /// reporting it immediately and the entitlements ceremony clears its
    /// `sources/<provider>.json` marker *after* (remove-before-clear);
    /// a crash between the two leaves at worst a stale marker the next
    /// reconcile against [`VaultHandle::present`] corrects — never a marker
    /// asserting a credential that is gone.
    pub fn delete(&self, provider: &ProviderId) -> Result<(), VaultError> {
        let mut g = self.active_guard()?;
        // Re-read on-disk truth under this path's write lock
        // and apply the removal to it, so a record another instance added after
        // this one unlocked survives rather than being clobbered (see `store`).
        let path_lock = write_lock_for(&self.path);
        let _wguard = path_lock.lock().unwrap_or_else(PoisonError::into_inner);
        match load_from_disk(&self.path) {
            Ok((header, mut records)) => {
                let before = records.len();
                records.retain(|r| r.provider != *provider);
                if records.len() != before {
                    write_vault_file(&self.path, &header, &records)?;
                }
                g.records = records;
                g.header = header;
            }
            // Nothing on disk to remove — idempotent (mirrors the present()-gated
            // Disconnect: an absent file is already "not stored").
            Err(VaultError::Io(e)) if e.kind() == std::io::ErrorKind::NotFound => {
                g.records.clear();
            }
            Err(e) => return Err(e),
        }
        Ok(())
    }

    /// Re-seal the vault under a new `passphrase`: the records, the DEK and the
    /// device slot are unchanged, only the password wrap, so nothing stored has
    /// to be re-linked and the old password stops opening it.
    pub fn seal_with_passphrase(&self, passphrase: &SecretBytes) -> Result<(), VaultError> {
        let mut g = self.active_guard()?;
        let salt: [u8; SALT_LEN] = envelope::random_array()?;
        let pass_key = kdf::argon2id_derive(passphrase.expose(), &salt)?;
        // Re-wrap over on-disk truth under the path's write lock, as `store`
        // does, so records and a device slot another instance wrote survive.
        let path_lock = write_lock_for(&self.path);
        let _wguard = path_lock.lock().unwrap_or_else(PoisonError::into_inner);
        let (mut header, records) = load_from_disk(&self.path)?;
        let dek_nonce: [u8; NONCE_LEN] = envelope::random_array()?;
        header.salt = salt;
        header.dek_nonce = dek_nonce;
        let aad = header.password_aad();
        let dek = g.dek.as_ref().ok_or(VaultError::Locked)?;
        header.wrapped_dek = envelope::wrap_dek(&pass_key, dek, &dek_nonce, &aad)?;
        write_vault_file(&self.path, &header, &records)?;
        g.header = header;
        g.records = records;
        Ok(())
    }

    /// Enroll a device: a slot wrapping this vault's DEK under the secret
    /// `credential_id` answered for `salt`, replacing any. The password slot is
    /// untouched.
    pub fn enroll_device(
        &self,
        credential_id: &[u8],
        salt: &[u8; DEVICE_SECRET_LEN],
        secret: &[u8; DEVICE_SECRET_LEN],
    ) -> Result<(), VaultError> {
        let mut g = self.active_guard()?;
        let dek = g.dek.as_ref().ok_or(VaultError::Locked)?;
        let slot = device::seal(&g.header, dek, credential_id, salt, secret)?;
        self.write_device(&mut g, slot)
    }

    /// Persist `slot` as the device slot over on-disk truth, under the path's
    /// write lock as `store` does, so records another instance wrote survive.
    fn write_device(
        &self,
        g: &mut MutexGuard<'_, Unlocked>,
        slot: DeviceSlot,
    ) -> Result<(), VaultError> {
        let path_lock = write_lock_for(&self.path);
        let _wguard = path_lock.lock().unwrap_or_else(PoisonError::into_inner);
        let (mut header, records) = load_from_disk(&self.path)?;
        header.device = Some(slot);
        write_vault_file(&self.path, &header, &records)?;
        g.header = header;
        g.records = records;
        Ok(())
    }

    /// Zeroize the DEK in place, for every holder of this vault: each later
    /// op answers [`VaultError::Locked`]. Waits for an op in flight.
    pub fn lock(&self) {
        self.guard().dek = None;
    }

    #[must_use]
    pub fn is_locked(&self) -> bool {
        self.guard().dek.is_none()
    }

    /// HMAC-SHA256 of `message` in lowercase hex, under `K = HKDF-SHA256(DEK,
    /// info = label)`: a tag only this vault makes while open, its key never
    /// stored. [`VaultError::Locked`] once locked.
    pub fn mac(&self, label: &str, message: &[u8]) -> Result<String, VaultError> {
        let g = self.active_guard()?;
        let dek = g.dek.as_ref().ok_or(VaultError::Locked)?;
        let mut key = Zeroizing::new([0u8; DEK_LEN]);
        Hkdf::<Sha256>::new(None, dek.as_ref())
            .expand(label.as_bytes(), key.as_mut())
            .map_err(|_| VaultError::KeyDerivation)?;
        let mut mac =
            Hmac::<Sha256>::new_from_slice(key.as_ref()).map_err(|_| VaultError::KeyDerivation)?;
        mac.update(message);
        Ok(mac
            .finalize()
            .into_bytes()
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect())
    }

    /// Whether `tag` is [`mac`](Self::mac)'s for `label` and `message`,
    /// compared in constant time; `false` once locked.
    #[must_use]
    pub fn verifies(&self, label: &str, message: &[u8], tag: &str) -> bool {
        self.mac(label, message)
            .is_ok_and(|made| bool::from(made.as_bytes().ct_eq(tag.as_bytes())))
    }
}

/// `secret` sealed under `g`'s DEK as `provider`'s record: its nonce and ciphertext.
fn sealed(
    g: &Unlocked,
    provider: &ProviderId,
    secret: &SecretBytes,
) -> Result<([u8; NONCE_LEN], Vec<u8>), VaultError> {
    if secret.expose().len() > MAX_SECRET_BYTES {
        return Err(VaultError::SecretTooLarge);
    }
    let nonce: [u8; NONCE_LEN] = envelope::random_array()?;
    let aad = crate::format::record_aad(provider);
    let dek = g.dek.as_ref().ok_or(VaultError::Locked)?;
    Ok((nonce, envelope::seal(dek, &nonce, secret.expose(), &aad)?))
}

/// Read + parse an on-disk vault (header ‖ sealed records). Bounds the read
/// against file metadata *before* pulling bytes into memory, so a corrupt or
/// hostile oversized file yields `MalformedVault` rather than OOMing ahead of
/// the parser's per-field checks.
fn load_from_disk(path: &Path) -> Result<(Header, Vec<SealedRecord>), VaultError> {
    let meta = fs::metadata(path)?;
    if meta.len() > MAX_VAULT_FILE_LEN {
        return Err(VaultError::MalformedVault);
    }
    let bytes = fs::read(path)?;
    let (header, rest) = Header::parse(&bytes)?;
    let records = read_records(rest)?;
    Ok((header, records))
}

/// Insert or replace a provider's sealed record in `records` — the find-or-push
/// shared by every `store` write path.
fn upsert_record(
    records: &mut Vec<SealedRecord>,
    provider: &ProviderId,
    nonce: [u8; NONCE_LEN],
    ciphertext: Vec<u8>,
) {
    match records.iter_mut().find(|r| r.provider == *provider) {
        Some(existing) => {
            existing.nonce = nonce;
            existing.ciphertext = ciphertext;
        }
        None => records.push(SealedRecord {
            provider: provider.clone(),
            nonce,
            ciphertext,
        }),
    }
}

/// Serialize header + records and write them atomically with restrictive
/// permissions (write to a sibling temp file, fsync, rename).
fn write_vault_file(
    path: &Path,
    header: &Header,
    records: &[SealedRecord],
) -> Result<(), VaultError> {
    let mut buf = header.to_bytes();
    write_records(&mut buf, records);
    atomic_write(path, &buf)
}

/// Cross-process creation lock — the second layer of the creation guard (the
/// first is the in-process [`VAULT_CREATE_LOCK`] mutex; see it and
/// [`VaultHandle::create_absent`]). A **blocking exclusive advisory lock**
/// (`std::fs::File::lock`, stable since Rust 1.89 — **safe std, no `unsafe`, no
/// dependency**) on a `state_dir`-scoped lockfile, held for this value's lifetime.
///
/// The lock releases when this drops, and the **kernel releases it if the holder
/// process dies** mid-creation — so a crashed creator can never leave a stale
/// lock (the reason for an OS advisory lock over a hand-rolled marker file). The
/// lockfile is created on demand and **never removed**: unlinking it would race
/// unlink-vs-open across processes; its mere existence means nothing, only the
/// held lock does.
struct CreateLock {
    /// Owns the lock for its lifetime; the advisory lock releases when the last
    /// handle to this open file description closes (i.e. when this field drops).
    _file: File,
}

impl CreateLock {
    /// The lockfile path for the vault at `vault_path` (a sibling in the same
    /// `secrets/` directory). One lockfile per vault directory.
    fn lock_path(vault_path: &Path) -> Result<PathBuf, VaultError> {
        let dir = vault_path.parent().ok_or(VaultError::MalformedVault)?;
        fs::create_dir_all(dir)?;
        restrict_dir(dir);
        Ok(dir.join("vault.create.lock"))
    }

    /// Open the lockfile (create if absent) with restrictive perms. The file
    /// carries no content — it is purely a lock token.
    fn open_lockfile(vault_path: &Path) -> Result<File, VaultError> {
        let lock_path = Self::lock_path(vault_path)?;
        let mut opts = OpenOptions::new();
        opts.read(true).write(true).create(true).truncate(false);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }
        Ok(opts.open(&lock_path)?)
    }

    /// Acquire the cross-process creation lock, **blocking** until any other
    /// process finishing creation releases it. On return, this process has
    /// exclusive right to create/inspect the vault at `vault_path` until the
    /// returned guard drops.
    fn acquire(vault_path: &Path) -> Result<Self, VaultError> {
        let file = Self::open_lockfile(vault_path)?;
        // Blocking exclusive advisory lock (safe std, 1.89+). Bounded wait: the
        // holder only performs local key derivation + file I/O under it,
        // and dies-release means a crashed holder can't wedge us.
        file.lock().map_err(VaultError::Io)?;
        Ok(CreateLock { _file: file })
    }

    /// Non-blocking acquire: `Some` if the lock was free, `None` if another
    /// holder has it. Test-only seam for asserting mutual exclusion without
    /// hanging on a held lock (the blocking `acquire` would deadlock a
    /// single-threaded assertion).
    #[cfg(test)]
    fn try_acquire(vault_path: &Path) -> Result<Option<Self>, VaultError> {
        let file = Self::open_lockfile(vault_path)?;
        match file.try_lock() {
            Ok(()) => Ok(Some(CreateLock { _file: file })),
            Err(std::fs::TryLockError::WouldBlock) => Ok(None),
            Err(std::fs::TryLockError::Error(e)) => Err(VaultError::Io(e)),
        }
    }
}

fn atomic_write(path: &Path, bytes: &[u8]) -> Result<(), VaultError> {
    let dir = path.parent().ok_or(VaultError::MalformedVault)?;
    fs::create_dir_all(dir)?;
    restrict_dir(dir);

    // Per-writer unique temp name: pid distinguishes processes, the monotonic
    // counter distinguishes concurrent writers within a process, and a random
    // suffix guards against pid reuse colliding with a temp leaked by a prior
    // run. A fixed temp name would let two concurrent writers share one file and
    // rename a half-written-by-the-other buffer into place.
    let rand: [u8; 4] = envelope::random_array()?;
    let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp = dir.join(format!(
        "vault.taji.tmp.{}.{}.{:08x}",
        std::process::id(),
        seq,
        u32::from_le_bytes(rand),
    ));

    if let Err(e) = write_tmp_file(&tmp, bytes) {
        let _ = fs::remove_file(&tmp);
        return Err(e);
    }
    if let Err(e) = fs::rename(&tmp, path) {
        let _ = fs::remove_file(&tmp);
        return Err(e.into());
    }
    // Best-effort directory fsync so the rename is durable.
    if let Ok(d) = File::open(dir) {
        let _ = d.sync_all();
    }
    Ok(())
}

/// Write `bytes` to a fresh temp file with 0600 perms and fsync it.
fn write_tmp_file(tmp: &Path, bytes: &[u8]) -> Result<(), VaultError> {
    let mut opts = OpenOptions::new();
    opts.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let mut f = opts.open(tmp)?;
    f.write_all(bytes)?;
    f.sync_all()?;
    Ok(())
}

#[cfg(unix)]
fn restrict_dir(dir: &Path) {
    use std::os::unix::fs::PermissionsExt;
    if let Ok(meta) = fs::metadata(dir) {
        let mut perms = meta.permissions();
        perms.set_mode(0o700);
        let _ = fs::set_permissions(dir, perms);
    }
}

#[cfg(not(unix))]
fn restrict_dir(_dir: &Path) {}

#[cfg(test)]
mod create_lock_tests {
    use super::CreateLock;

    #[test]
    fn create_lock_is_mutually_exclusive() {
        // Two acquisitions on the same vault path contend exactly like two
        // processes would: `File::lock` is a per-open-file-description advisory
        // lock, so a second holder is refused while the first is held and
        // admitted once it drops. This is the in-process shadow of the
        // cross-process guarantee the multi-process race test exercises
        // end-to-end (`cross_process_creation_race_converges`).
        let dir = tempfile::tempdir().expect("tempdir");
        let vault_path = dir.path().join("secrets").join("vault.taji");

        let first = CreateLock::acquire(&vault_path).expect("first acquire");
        assert!(
            CreateLock::try_acquire(&vault_path)
                .expect("try_acquire while held")
                .is_none(),
            "a second creation lock must be refused while the first is held",
        );
        drop(first);
        // A sibling test's `Command::spawn` can hold a duplicate of `first`'s
        // descriptor (same open file description, so the lock) until the child
        // execs and CLOEXEC closes it: block until then.
        CreateLock::acquire(&vault_path).expect("the creation lock is re-acquirable once released");
    }
}

#[cfg(test)]
mod update_tests {
    use super::write_lock_for;
    use crate::oauth::{OAuthRecord, keep_refresh, read, store};
    use crate::{ProviderId, SecretBytes, VaultHandle};

    const HANG: std::time::Duration = std::time::Duration::from_secs(60);

    fn sign_in(client_id: &str, refresh: &str) -> OAuthRecord {
        OAuthRecord {
            env: "live".to_string(),
            client_id: client_id.to_string(),
            client_secret: String::new(),
            refresh_token: refresh.to_string(),
            access_token: String::new(),
            expires_at_unix: 0,
            account: String::new(),
            redirect_uri: String::new(),
            issued_at_unix: 0,
        }
    }

    /// Only an absent file is no vault: one that cannot be read, here a
    /// directory in its place, is an error, never "not stored".
    #[test]
    fn a_vault_file_that_cannot_be_read_is_an_error_and_an_absent_one_holds_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let handle = VaultHandle::open(dir.path()).unwrap();
        let vault = handle.unlock(&SecretBytes::from_slice(b"pw")).unwrap();
        let id = ProviderId::new("unreadable").unwrap();
        vault.store(&id, &SecretBytes::from_slice(b"k")).unwrap();
        let path = dir.path().join("secrets").join("vault.taji");
        std::fs::remove_file(&path).unwrap();
        assert!(matches!(vault.read(&id), Ok(None)), "absent");
        std::fs::create_dir(&path).unwrap();
        assert!(
            matches!(vault.read(&id), Err(crate::VaultError::Io(_))),
            "unreadable"
        );
    }

    /// A relink another handle stores while a rotation is kept lands wholly
    /// before or after it, so the vault ends holding the relink's client and
    /// token, never the rotation written over them. The test holds the
    /// path's write lock while `keep_refresh` waits on it, and lands the
    /// relink as the second handle's `store` wrote it.
    #[test]
    fn a_relink_during_a_kept_rotation_is_not_written_over() {
        let dir = tempfile::tempdir().unwrap();
        let pass = SecretBytes::new(b"a-test-passphrase".to_vec());
        let first = std::sync::Arc::new(
            VaultHandle::open(dir.path())
                .unwrap()
                .unlock(&pass)
                .unwrap(),
        );
        let second = VaultHandle::open(dir.path())
            .unwrap()
            .unlock(&pass)
            .unwrap();
        let id = ProviderId::new("venue").unwrap();
        let path = dir.path().join("secrets").join("vault.taji");
        assert!(store(
            Some(&second),
            &id,
            &sign_in("CLIENT-RELINK", "REFRESH-RELINK")
        ));
        let relinked = std::fs::read(&path).unwrap();
        assert!(store(
            Some(&first),
            &id,
            &sign_in("CLIENT-FIRST", "REFRESH-FIRST")
        ));
        let lock = write_lock_for(&path);
        let held = lock.lock().unwrap();
        let kept = {
            let (first, id) = (first.clone(), id.clone());
            std::thread::spawn(move || {
                keep_refresh(&first, &id, "REFRESH-ROTATED", &["REFRESH-FIRST"])
            })
        };
        // `update` clones the path's lock just before it waits on it: with the registry's and the test's, three.
        let deadline = std::time::Instant::now() + HANG;
        while std::sync::Arc::strong_count(&lock) < 3 {
            assert!(
                std::time::Instant::now() < deadline,
                "keep_refresh never reached the lock"
            );
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        std::fs::write(&path, relinked).unwrap();
        drop(held);
        assert!(kept.join().unwrap(), "nothing owed");
        let back = read(dir.path(), &id, Some(&second)).expect("a record");
        assert_eq!(
            (back.client_id.as_str(), back.refresh_token.as_str()),
            ("CLIENT-RELINK", "REFRESH-RELINK")
        );
    }

    /// A store from another instance, begun while `update`'s closure runs, lands
    /// after the update: the record ends as the store's, not the update's.
    #[test]
    fn an_update_holds_the_vault_against_a_store_until_it_lands() {
        let dir = tempfile::tempdir().unwrap();
        let pass = |s: &str| SecretBytes::from_slice(s.as_bytes());
        let unlock = || {
            (VaultHandle::open(dir.path()).unwrap())
                .unlock(&pass("a-test-passphrase"))
                .unwrap()
        };
        let id = ProviderId::new("fourth").unwrap();
        let a = unlock();
        a.store(&id, &pass("A")).unwrap();
        let b = unlock();
        let lock = write_lock_for(&dir.path().join("secrets").join("vault.taji"));
        std::thread::scope(|scope| {
            a.update(&id, |held| {
                assert_eq!(held.expose(), b"A");
                let storer = scope.spawn(|| b.store(&id, &pass("B")).unwrap());
                // `store` clones the path's lock just before it waits on it: with the registry's, the test's and `update`'s, four.
                let deadline = std::time::Instant::now() + HANG;
                while !storer.is_finished() && std::sync::Arc::strong_count(&lock) < 4 {
                    assert!(
                        std::time::Instant::now() < deadline,
                        "the store never reached the lock"
                    );
                    std::thread::sleep(std::time::Duration::from_millis(1));
                }
                Some(pass("A-prime"))
            })
            .unwrap();
        });
        assert_eq!(a.read(&id).unwrap().unwrap().expose(), b"B");
    }
}
