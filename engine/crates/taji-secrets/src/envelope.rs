//! AEAD envelope: DEK-wrap (AEAD-as-keywrap) and per-record sealing.
//!
//! All operations are XChaCha20-Poly1305 with caller-supplied 24-byte random
//! nonces. The DEK-wrap binds the authenticated header prefix as AAD, so header
//! tampering breaks the tag. On any
//! authentication failure the `aead` primitive returns an opaque error (no
//! side-channel detail); we surface it as [`VaultError::Decryption`].

use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{XChaCha20Poly1305, XNonce};
use zeroize::Zeroizing;

use crate::error::VaultError;
use crate::format::{DEK_LEN, NONCE_LEN, WRAPPED_DEK_LEN};

/// Fill an `N`-byte array from the OS CSPRNG. Fails only if the OS random
/// source is unavailable (effectively never on a healthy system).
pub fn random_array<const N: usize>() -> Result<[u8; N], VaultError> {
    let mut buf = [0u8; N];
    getrandom::fill(&mut buf).map_err(|_| VaultError::Rng)?;
    Ok(buf)
}

fn cipher(key: &[u8; 32]) -> Result<XChaCha20Poly1305, VaultError> {
    // `new_from_slice` copies the key into the cipher; the transient stack copy
    // in `key` is owned by the caller (a `Zeroizing` DEK or `K_wrap`), so it is wiped
    // when the caller's binding drops.
    XChaCha20Poly1305::new_from_slice(key).map_err(|_| VaultError::Encryption)
}

fn xnonce(nonce: &[u8; NONCE_LEN]) -> XNonce {
    XNonce::from(*nonce)
}

/// Wrap the DEK under `K_wrap`, binding the header prefix as AAD. Returns the
/// 48-byte (32 ciphertext + 16 tag) wrapped DEK.
pub fn wrap_dek(
    k_wrap: &[u8; 32],
    dek: &[u8; DEK_LEN],
    nonce: &[u8; NONCE_LEN],
    aad: &[u8],
) -> Result<[u8; WRAPPED_DEK_LEN], VaultError> {
    let ct = cipher(k_wrap)?
        .encrypt(&xnonce(nonce), Payload { msg: dek, aad })
        .map_err(|_| VaultError::Encryption)?;
    ct.try_into().map_err(|_| VaultError::Encryption)
}

/// Unwrap the DEK. Fails ([`VaultError::Decryption`]) if `K_wrap` is wrong, the
/// header was tampered (AAD mismatch). The returned
/// DEK is held in a `Zeroizing` buffer; the transient decrypt output is likewise
/// zeroized before return.
pub fn unwrap_dek(
    k_wrap: &[u8; 32],
    nonce: &[u8; NONCE_LEN],
    wrapped: &[u8; WRAPPED_DEK_LEN],
    aad: &[u8],
) -> Result<Zeroizing<[u8; DEK_LEN]>, VaultError> {
    let plaintext = Zeroizing::new(
        cipher(k_wrap)?
            .decrypt(&xnonce(nonce), Payload { msg: wrapped, aad })
            .map_err(|_| VaultError::Decryption)?,
    );
    if plaintext.len() != DEK_LEN {
        return Err(VaultError::Decryption);
    }
    let mut dek = Zeroizing::new([0u8; DEK_LEN]);
    dek.copy_from_slice(&plaintext);
    Ok(dek)
}

/// Seal a record's plaintext under the DEK with `aad = record_aad(provider)`.
/// Returns ciphertext‖tag.
pub fn seal(
    dek: &[u8; DEK_LEN],
    nonce: &[u8; NONCE_LEN],
    plaintext: &[u8],
    aad: &[u8],
) -> Result<Vec<u8>, VaultError> {
    cipher(dek)?
        .encrypt(
            &xnonce(nonce),
            Payload {
                msg: plaintext,
                aad,
            },
        )
        .map_err(|_| VaultError::Encryption)
}

/// Open a record's ciphertext under the DEK. The returned plaintext is a bare
/// `Vec` — the caller (`UnlockedVault::read`) wraps it in `SecretBytes`
/// immediately so it is zeroized on drop.
pub fn open(
    dek: &[u8; DEK_LEN],
    nonce: &[u8; NONCE_LEN],
    ciphertext: &[u8],
    aad: &[u8],
) -> Result<Vec<u8>, VaultError> {
    cipher(dek)?
        .decrypt(
            &xnonce(nonce),
            Payload {
                msg: ciphertext,
                aad,
            },
        )
        .map_err(|_| VaultError::Decryption)
}
