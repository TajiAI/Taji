//! `taji-secrets` — a device-local, at-rest-encrypted, cross-provider secrets vault.
//!
//! # What this is
//!
//! One sealed key-value store for every provider secret, brokerages and data
//! vendors alike. Secrets are BYOK and never leave the device.
//!
//! # The key
//!
//! A random per-vault **DEK** (32 B) AEAD-seals each record. The DEK is wrapped
//! by `K_wrap = Argon2id(password, salt)` — the password `taji-link` mints,
//! shown once. No OS keychain. An absent vault is created by
//! unlocking it with a password; [`UnlockedVault::seal_with_passphrase`]
//! re-seals it under a new one with the records and DEK preserved. A second,
//! optional slot wraps the same DEK under a secret this device's sensor (Touch
//! ID) answers; the password always still opens the vault.
//!
//! [`UnlockedVault::mac`] tags what the app keeps outside the vault under a
//! key HKDF-SHA256 derives from the DEK per label: a file edit cannot forge
//! one, and nothing stores the key.
//!
//! A vault op with no unlocked vault does not run. There is no fallback: a
//! caller without one answers "no credential", never a weaker key. The one
//! exception is the `pair` module's `<state_dir>/.env` read of a venue's paper
//! key pair, in plaintext and only when the record is absent from the vault;
//! `oauth` holds the sign-in record beside it.
//!
//! See the `kdf` module for the Argon2id params.
//!
//! # Cryptographic construction
//!
//! XChaCha20-Poly1305 throughout (24-B random nonces → no nonce state to
//! persist). The DEK-wrap is **AEAD-as-keywrap with an AAD-bound header**: the
//! algorithm, format version, key id, and each slot's public fields are
//! authenticated, so a flipped KDF parameter fails to decrypt rather than
//! corrupting silently. See the `format` module.
//!
//! # In-memory hygiene
//!
//! All key material and intermediates — DEK, `K_wrap`, the raw password, and
//! the Argon2id working memory — live only in `zeroize`-on-drop buffers, wiped
//! the moment they are consumed.
//! An [`UnlockedVault`] holds its DEK until [`UnlockedVault::lock`] zeroizes it
//! in place; when that happens is the app's policy. While unlocked the DEK is
//! resident memory, and nothing here keeps it out of swap or a core dump.
//!
//! **Process-global hardening is left to the application.** Swap suppression
//! (`mlockall`) and core-dump suppression (`RLIMIT_CORE`) would keep the DEK off
//! disk, but they are process-wide policy a library must not impose silently,
//! and `#![forbid(unsafe_code)]` here precludes the raw syscalls regardless. No
//! code in this repository applies them. Neither would defeat same-user
//! malware while the app is unlocked.
//! On Linux the kernel is non-dumpable instead (`taji_host::harden`), a
//! different switch: it writes no core dump and refuses a same-user read of
//! its memory, and leaves swap as it was.
//!
//! # Dev
//!
//! The crate compiles and every vault operation functions with **no network**.
//! Nothing it does can prompt: a unit test seals a vault under its own password
//! in a `tempfile::tempdir()`.

#![forbid(unsafe_code)]

pub mod oauth;
pub mod pair;

mod device;
mod envelope;
mod error;
mod format;
mod kdf;
mod secret;
mod vault;

#[cfg(test)]
mod tests;

pub use error::VaultError;
pub use secret::{ProviderId, SecretBytes, mint_passphrase};
pub use vault::{UnlockedVault, VaultHandle};
