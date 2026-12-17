//! On-disk vault format: a header-authenticated container.
//!
//! Layout of `<state_dir>/secrets/vault.taji`:
//!
//! ```text
//! ┌─ Header ──────────────────────────────────────────────────────────────┐
//! │ magic        [8]   b"TAJIVLT1"                                         │
//! │ version      u16   LE, = FORMAT_VERSION                                │
//! │ alg          u8    = ALG_XCHACHA20POLY1305                             │
//! │ ─ password slot ─                                                      │
//! │ salt         [16]  Argon2id salt                                       │
//! │ key_id       [16]  random DEK-generation id (both slots' AAD)          │
//! │ dek_nonce    [24]  XChaCha nonce for the DEK-wrap                      │
//! │ wrapped_dek  [48]  XChaCha20Poly1305(K_wrap, dek_nonce, DEK, aad)      │
//! │ ─ device slot ─                                                        │
//! │ slot_len     u16   LE, 0 = no device slot; else the bytes below        │
//! │ cred_len u16 · credential_id · salt[32] · nonce[24] · wrapped[48]      │
//! ├─ Records ─────────────────────────────────────────────────────────────┤
//! │ count        u32   LE                                                  │
//! │ record*      { plen u16 · provider[plen] · nonce[24] · clen u32 · ct } │
//! └───────────────────────────────────────────────────────────────────────┘
//! ```
//!
//! **Why this shape.** Each slot wraps the same DEK under its own key, with
//! AAD = `magic ‖ version ‖ alg ‖ key_id ‖ slot tag ‖ that slot's public
//! fields`, each field length-prefixed, so a flipped salt, nonce or credential
//! id breaks that slot's tag rather than silently corrupting, and two distinct
//! headers never encode to the same AAD. The slots are not bound to each other:
//! a session unlocked by the device holds no `K_wrap` to rewrap the password
//! slot, and stripping a slot gains nothing (it cannot be forged without the
//! DEK). Records are authenticated independently under the DEK with their own
//! AAD, so their in-the-clear framing (`provider`, `nonce`) is tamper-evident.

use crate::error::VaultError;
use crate::secret::{MAX_PROVIDER_ID_LEN, ProviderId};

/// Magic bytes identifying a Taji vault file.
pub const MAGIC: [u8; 8] = *b"TAJIVLT1";
/// Current on-disk format version. Bump only on an incompatible layout change;
/// any other version is refused (no migration).
pub const FORMAT_VERSION: u16 = 4;
/// Algorithm id for XChaCha20-Poly1305 (the only AEAD).
pub const ALG_XCHACHA20POLY1305: u8 = 1;

/// Argon2id salt length.
pub const SALT_LEN: usize = 16;
/// DEK-generation id length.
pub const KEY_ID_LEN: usize = 16;
/// XChaCha20-Poly1305 nonce length (the reason for XChaCha: a 24-byte random
/// nonce has negligible collision probability, so no nonce counter must be
/// persisted).
pub const NONCE_LEN: usize = 24;
/// Data-encryption-key length.
pub const DEK_LEN: usize = 32;
/// Poly1305 authentication-tag length.
pub const TAG_LEN: usize = 16;
/// Wrapped-DEK length: ciphertext (== `DEK_LEN`) plus the AEAD tag.
pub const WRAPPED_DEK_LEN: usize = DEK_LEN + TAG_LEN;
/// The device slot's salt and secret length.
pub const DEVICE_SECRET_LEN: usize = 32;
/// The ceiling on a device credential id.
pub const MAX_CREDENTIAL_ID_LEN: usize = 1023;

/// Slot tags, bound into each slot's AAD.
const SLOT_PASSWORD: u8 = 1;
const SLOT_DEVICE: u8 = 2;

/// Header bytes through `slot_len`: a header with no device slot.
pub const FIXED_HEADER_LEN: usize =
    MAGIC.len() + 2 + 1 + SALT_LEN + KEY_ID_LEN + NONCE_LEN + WRAPPED_DEK_LEN + 2;

/// Ceiling on `wrapped_dek` + record ciphertexts a single vault file may hold,
/// bounding allocation on a malformed length prefix (defense against a crafted
/// file claiming a multi-gigabyte record).
pub const MAX_RECORD_CIPHERTEXT_LEN: usize = 64 * 1024; // 64 KiB per record

/// Ceiling on the total on-disk vault-file size, checked (against file
/// metadata) *before* the file is read into memory, so a corrupt or hostile
/// multi-gigabyte file cannot OOM the process before the parser's per-field
/// bounds checks ever run. Generous versus any real vault (a handful of
/// provider secrets, each ≤ `MAX_RECORD_CIPHERTEXT_LEN`).
pub const MAX_VAULT_FILE_LEN: u64 = 16 * 1024 * 1024; // 16 MiB

/// The device keyslot: the DEK wrapped under a key derived from the secret
/// the device credential `credential_id` answers for `salt`.
#[derive(Clone, PartialEq, Eq)]
pub struct DeviceSlot {
    pub credential_id: Vec<u8>,
    pub salt: [u8; DEVICE_SECRET_LEN],
    pub nonce: [u8; NONCE_LEN],
    pub wrapped: [u8; WRAPPED_DEK_LEN],
}

/// The parsed, validated vault header.
#[derive(Clone)]
pub struct Header {
    pub salt: [u8; SALT_LEN],
    pub key_id: [u8; KEY_ID_LEN],
    pub dek_nonce: [u8; NONCE_LEN],
    pub wrapped_dek: [u8; WRAPPED_DEK_LEN],
    pub device: Option<DeviceSlot>,
}

impl Header {
    // Writing the crate constants for version/alg is sound only because
    // `parse()` refuses any other on-disk value before a `Header` exists.
    fn slot_aad(&self, tag: u8, fields: &[&[u8]]) -> Vec<u8> {
        let mut aad = Vec::with_capacity(64 + fields.iter().map(|f| 2 + f.len()).sum::<usize>());
        aad.extend_from_slice(&MAGIC);
        aad.extend_from_slice(&FORMAT_VERSION.to_le_bytes());
        aad.push(ALG_XCHACHA20POLY1305);
        aad.extend_from_slice(&self.key_id);
        aad.push(tag);
        for f in fields {
            aad.extend_from_slice(&(f.len() as u16).to_le_bytes());
            aad.extend_from_slice(f);
        }
        aad
    }

    /// The password slot's DEK-wrap AAD.
    #[must_use]
    pub fn password_aad(&self) -> Vec<u8> {
        self.slot_aad(SLOT_PASSWORD, &[&self.salt, &self.dek_nonce])
    }

    /// The device slot's DEK-wrap AAD (`slot.wrapped` is not read).
    #[must_use]
    pub fn device_aad(&self, slot: &DeviceSlot) -> Vec<u8> {
        self.slot_aad(SLOT_DEVICE, &[&slot.credential_id, &slot.salt, &slot.nonce])
    }

    /// Serialize the header (both slots).
    #[must_use]
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(FIXED_HEADER_LEN);
        out.extend_from_slice(&MAGIC);
        out.extend_from_slice(&FORMAT_VERSION.to_le_bytes());
        out.push(ALG_XCHACHA20POLY1305);
        out.extend_from_slice(&self.salt);
        out.extend_from_slice(&self.key_id);
        out.extend_from_slice(&self.dek_nonce);
        out.extend_from_slice(&self.wrapped_dek);
        match &self.device {
            None => out.extend_from_slice(&0u16.to_le_bytes()),
            Some(p) => {
                out.extend_from_slice(&(slot_len(p.credential_id.len()) as u16).to_le_bytes());
                out.extend_from_slice(&(p.credential_id.len() as u16).to_le_bytes());
                out.extend_from_slice(&p.credential_id);
                out.extend_from_slice(&p.salt);
                out.extend_from_slice(&p.nonce);
                out.extend_from_slice(&p.wrapped);
            }
        }
        out
    }

    /// Parse and validate a header from the start of `buf`. Returns the header
    /// and the remaining bytes (the records section). Every field is
    /// bounds-checked; a short or malformed buffer yields an error, never a
    /// panic.
    pub fn parse(buf: &[u8]) -> Result<(Header, &[u8]), VaultError> {
        let mut r = Reader::new(buf);
        let magic = r.take_array::<{ MAGIC.len() }>()?;
        if magic != MAGIC {
            return Err(VaultError::MalformedVault);
        }
        let version = r.take_u16()?;
        if version != FORMAT_VERSION {
            return Err(VaultError::UnsupportedVersion);
        }
        let alg = r.take_u8()?;
        if alg != ALG_XCHACHA20POLY1305 {
            return Err(VaultError::UnrecognizedHeader);
        }
        let salt = r.take_array::<SALT_LEN>()?;
        let key_id = r.take_array::<KEY_ID_LEN>()?;
        let dek_nonce = r.take_array::<NONCE_LEN>()?;
        let wrapped_dek = r.take_array::<WRAPPED_DEK_LEN>()?;
        let device = match r.take_u16()? as usize {
            0 => None,
            len => {
                let mut p = Reader::new(r.take_bytes(len)?);
                let cred_len = p.take_u16()? as usize;
                if !(1..=MAX_CREDENTIAL_ID_LEN).contains(&cred_len) || slot_len(cred_len) != len {
                    return Err(VaultError::MalformedVault);
                }
                Some(DeviceSlot {
                    credential_id: p.take_bytes(cred_len)?.to_vec(),
                    salt: p.take_array::<DEVICE_SECRET_LEN>()?,
                    nonce: p.take_array::<NONCE_LEN>()?,
                    wrapped: p.take_array::<WRAPPED_DEK_LEN>()?,
                })
            }
        };
        let header = Header {
            salt,
            key_id,
            dek_nonce,
            wrapped_dek,
            device,
        };
        Ok((header, r.rest()))
    }
}

/// `slot_len` for a device slot whose credential id is `cred_len` bytes.
pub(crate) fn slot_len(cred_len: usize) -> usize {
    2 + cred_len + DEVICE_SECRET_LEN + NONCE_LEN + WRAPPED_DEK_LEN
}

/// The per-record AAD: `u16(provider_len) ‖ provider_utf8 ‖ u16(format_version)`.
///
/// Length-prefixing the provider id makes the AAD unambiguous even though the
/// id is variable length (the same anti-collision discipline as the header).
#[must_use]
pub fn record_aad(provider: &ProviderId) -> Vec<u8> {
    let id = provider.as_str().as_bytes();
    debug_assert!(id.len() <= MAX_PROVIDER_ID_LEN);
    let mut aad = Vec::with_capacity(2 + id.len() + 2);
    aad.extend_from_slice(&(id.len() as u16).to_le_bytes());
    aad.extend_from_slice(id);
    // The crate constant, sound because `parse()` gates on the version.
    aad.extend_from_slice(&FORMAT_VERSION.to_le_bytes());
    aad
}

/// One sealed record as stored in the records section.
#[derive(Clone)]
pub struct SealedRecord {
    pub provider: ProviderId,
    pub nonce: [u8; NONCE_LEN],
    pub ciphertext: Vec<u8>,
}

/// Serialize the records section (`count` then each record) and append to `out`.
pub fn write_records(out: &mut Vec<u8>, records: &[SealedRecord]) {
    out.extend_from_slice(&(records.len() as u32).to_le_bytes());
    for rec in records {
        let id = rec.provider.as_str().as_bytes();
        out.extend_from_slice(&(id.len() as u16).to_le_bytes());
        out.extend_from_slice(id);
        out.extend_from_slice(&rec.nonce);
        out.extend_from_slice(&(rec.ciphertext.len() as u32).to_le_bytes());
        out.extend_from_slice(&rec.ciphertext);
    }
}

/// Parse the records section (the bytes after the header). Bounds-checked;
/// a malformed length prefix or truncated body yields `MalformedVault`.
pub fn read_records(buf: &[u8]) -> Result<Vec<SealedRecord>, VaultError> {
    let mut r = Reader::new(buf);
    let count = r.take_u32()? as usize;
    // Guard against a crafted count that would over-reserve. Each record is at
    // least 2+1+24+4 = 31 bytes, so count can't exceed remaining/ minimal size.
    if count > r.remaining() {
        return Err(VaultError::MalformedVault);
    }
    let mut records = Vec::with_capacity(count.min(64));
    for _ in 0..count {
        let plen = r.take_u16()? as usize;
        if plen == 0 || plen > MAX_PROVIDER_ID_LEN {
            return Err(VaultError::MalformedVault);
        }
        let provider_bytes = r.take_bytes(plen)?;
        let provider_str =
            std::str::from_utf8(provider_bytes).map_err(|_| VaultError::MalformedVault)?;
        let provider = ProviderId::new(provider_str).map_err(|_| VaultError::MalformedVault)?;
        let nonce = r.take_array::<NONCE_LEN>()?;
        let clen = r.take_u32()? as usize;
        if !(TAG_LEN..=MAX_RECORD_CIPHERTEXT_LEN).contains(&clen) {
            return Err(VaultError::MalformedVault);
        }
        let ciphertext = r.take_bytes(clen)?.to_vec();
        records.push(SealedRecord {
            provider,
            nonce,
            ciphertext,
        });
    }
    if r.remaining() != 0 {
        return Err(VaultError::MalformedVault); // trailing garbage
    }
    Ok(records)
}

// ── Bounds-checked little-endian reader ──────────────────────────────────────

/// A forward-only, bounds-checked reader over untrusted input.
struct Reader<'a> {
    buf: &'a [u8],
    pos: usize,
}
impl<'a> Reader<'a> {
    fn new(buf: &'a [u8]) -> Self {
        Reader { buf, pos: 0 }
    }
    fn remaining(&self) -> usize {
        self.buf.len() - self.pos
    }
    fn take_bytes(&mut self, n: usize) -> Result<&'a [u8], VaultError> {
        if self.remaining() < n {
            return Err(VaultError::MalformedVault);
        }
        let out = &self.buf[self.pos..self.pos + n];
        self.pos += n;
        Ok(out)
    }
    fn take_array<const N: usize>(&mut self) -> Result<[u8; N], VaultError> {
        let s = self.take_bytes(N)?;
        let mut out = [0u8; N];
        out.copy_from_slice(s);
        Ok(out)
    }
    fn take_u8(&mut self) -> Result<u8, VaultError> {
        Ok(self.take_array::<1>()?[0])
    }
    fn take_u16(&mut self) -> Result<u16, VaultError> {
        Ok(u16::from_le_bytes(self.take_array::<2>()?))
    }
    fn take_u32(&mut self) -> Result<u32, VaultError> {
        Ok(u32::from_le_bytes(self.take_array::<4>()?))
    }
    fn rest(&self) -> &'a [u8] {
        &self.buf[self.pos..]
    }
}
