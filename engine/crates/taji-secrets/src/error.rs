//! Vault error type.
//!
//! **Payload-free invariant:** no variant's
//! `Display` may embed secret bytes, provider tokens, or decrypted plaintext.
//! Diagnostic `#[source]` chains are permitted only for errors that structurally
//! cannot carry secret material (I/O) — the crypto paths
//! (`Encryption`/`Decryption`) are deliberately opaque, matching the AEAD
//! primitive's own no-information-on-failure contract.

/// Errors returned by every fallible vault operation.
///
/// `#[non_exhaustive]` so a variant can be added without a breaking
/// change to consumers.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum VaultError {
    /// Reading or writing the on-disk vault file failed. The `io::Error` never
    /// carries secret material (at worst the vault-file path, which is
    /// non-secret local metadata).
    #[error("vault file I/O failed")]
    Io(#[source] std::io::Error),

    /// The vault file is truncated, has a bad magic, or is otherwise not a
    /// well-formed vault container.
    #[error("vault file is malformed or truncated")]
    MalformedVault,

    /// The vault file declares a `format_version` this build does not support.
    #[error("unsupported vault format version")]
    UnsupportedVersion,

    /// The header declares an algorithm id this build does not recognize.
    #[error("unrecognized vault algorithm")]
    UnrecognizedHeader,

    /// AEAD sealing failed (allocation or, for the AEAD, counter exhaustion).
    /// Opaque by construction — carries no plaintext.
    #[error("encryption failed")]
    Encryption,

    /// AEAD opening failed: wrong key, **wrong passphrase**, tampered
    /// ciphertext, or a mutated header (a flipped KDF param) — all of which
    /// break the authentication tag. Opaque by construction — it
    /// deliberately does not distinguish these cases and carries no plaintext. A
    /// wrong passphrase yields the same opaque failure as a wrong key (there is
    /// no passphrase-verification oracle separate from the unwrap).
    #[error("decryption failed: wrong key, wrong passphrase, or tampered data")]
    Decryption,

    /// Passphrase key derivation failed — Argon2id returned an error (invalid
    /// cost parameters or an output-length mismatch). Structurally unreachable
    /// with the pinned params;
    /// surfaced rather than panicked (no-unwrap policy). Payload-free — never
    /// embeds the passphrase or any derived key material.
    #[error("passphrase key derivation failed")]
    KeyDerivation,

    /// A `ProviderId` failed validation (empty, too long, or a byte outside the
    /// allowed identifier charset). The offending value is *not* echoed —
    /// provider ids are non-secret, but the payload-free rule is kept uniform.
    #[error("invalid provider id")]
    InvalidProviderId,

    /// A secret exceeded the per-record ceiling (`MAX_SECRET_BYTES`).
    #[error("secret exceeds the maximum record size")]
    SecretTooLarge,

    /// The `UnlockedVault` was locked: its DEK is zeroized and every secret op
    /// fails until the caller re-unlocks from the [`VaultHandle`](crate::VaultHandle).
    /// A re-authentication signal, not corruption. Payload-free.
    #[error("vault is locked; re-unlock to continue")]
    Locked,

    /// The secret does not open the device slot: another device or enrolment,
    /// or a tampered slot. The password still opens the vault, and enrolling
    /// again replaces the slot.
    #[error("the device no longer opens this vault")]
    DeviceInvalid,

    /// The vault has no device slot.
    #[error("no device enrolled for this vault")]
    NoDevice,

    /// The OS secure random source was unavailable. Unrecoverable and
    /// effectively never happens on a healthy system; surfaced rather than
    /// panicked so a library caller decides how to fail.
    #[error("secure random generation failed")]
    Rng,
}

impl From<std::io::Error> for VaultError {
    fn from(e: std::io::Error) -> Self {
        VaultError::Io(e)
    }
}
