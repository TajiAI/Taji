//! The device keyslot: the DEK wrapped under a key derived from the 32-byte
//! secret this device's sensor answers for the slot's credential and salt, so
//! the vault opens behind a touch.
//!
//! `K = HKDF-SHA256(secret, salt = key_id, info = INFO ‖ salt)`. The kernel
//! asks the device itself; the secret and the DEK never leave this process.

use hkdf::Hkdf;
use sha2::Sha256;
use zeroize::Zeroizing;

use crate::envelope;
use crate::error::VaultError;
use crate::format::{
    DEK_LEN, DEVICE_SECRET_LEN, DeviceSlot, Header, KEY_ID_LEN, MAX_CREDENTIAL_ID_LEN, NONCE_LEN,
    WRAPPED_DEK_LEN,
};

const INFO: &[u8] = b"taji-vault-passkey-3";

fn key(
    secret: &[u8; DEVICE_SECRET_LEN],
    key_id: &[u8; KEY_ID_LEN],
    salt: &[u8; DEVICE_SECRET_LEN],
) -> Result<Zeroizing<[u8; DEK_LEN]>, VaultError> {
    let mut k = Zeroizing::new([0u8; DEK_LEN]);
    Hkdf::<Sha256>::new(Some(key_id), secret)
        .expand_multi_info(&[INFO, salt], k.as_mut())
        .map_err(|_| VaultError::KeyDerivation)?;
    Ok(k)
}

/// A device slot wrapping `dek` under `secret`, bound to `header`'s `key_id`.
pub(crate) fn seal(
    header: &Header,
    dek: &[u8; DEK_LEN],
    credential_id: &[u8],
    salt: &[u8; DEVICE_SECRET_LEN],
    secret: &[u8; DEVICE_SECRET_LEN],
) -> Result<DeviceSlot, VaultError> {
    if credential_id.is_empty() || credential_id.len() > MAX_CREDENTIAL_ID_LEN {
        return Err(VaultError::DeviceInvalid);
    }
    let k = key(secret, &header.key_id, salt)?;
    let mut slot = DeviceSlot {
        credential_id: credential_id.to_vec(),
        salt: *salt,
        nonce: envelope::random_array::<NONCE_LEN>()?,
        wrapped: [0u8; WRAPPED_DEK_LEN],
    };
    let aad = header.device_aad(&slot);
    slot.wrapped = envelope::wrap_dek(&k, dek, &slot.nonce, &aad)?;
    Ok(slot)
}

/// The DEK `header`'s device slot wraps under `secret`.
pub(crate) fn open(
    header: &Header,
    secret: &[u8; DEVICE_SECRET_LEN],
) -> Result<Zeroizing<[u8; DEK_LEN]>, VaultError> {
    let slot = header.device.as_ref().ok_or(VaultError::NoDevice)?;
    let k = key(secret, &header.key_id, &slot.salt)?;
    envelope::unwrap_dek(&k, &slot.nonce, &slot.wrapped, &header.device_aad(slot))
        .map_err(|_| VaultError::DeviceInvalid)
}
