//! Passphrase key derivation: the vault's whole key schedule.
//!
//! **Argon2id** turns the vault password + a 16-byte salt into the 32-byte
//! `K_wrap`. Raw-key output — never a PHC string — via
//! `hash_password_into_with_memory` with a block buffer we own, so we depend on
//! neither `password-hash`'s string API nor `rand`.
//!
//! The derived key lives in a `Zeroizing` buffer wiped on drop (zeroize ALL key material and intermediates).
//!
//! **Working-memory hygiene (verified against `argon2 0.6.0` source):**
//! argon2's own `zeroize` feature wipes only small scratch (`initial_hash`,
//! `blockhash`) — **not** the `m_cost`-sized (64 MiB) working block buffer, which
//! `finalize()` derives the output from and is therefore cryptographically
//! equivalent to the key. `hash_password_into` heap-allocates that buffer and
//! drops it *unwiped*, leaving a key-equivalent region live for a coredump/swap
//! to capture. We instead own the buffer in a `Zeroizing<Vec<Block>>` and
//! drive `hash_password_into_with_memory`, so the full working memory is wiped on
//! every return path.

use argon2::{Algorithm, Argon2, Block, Params, Version};
use zeroize::Zeroizing;

use crate::error::VaultError;
use crate::format::{DEK_LEN, SALT_LEN};

/// Production Argon2id cost parameters: V0x13, m = 64 MiB, t = 3,
/// p = 2 — one lane above the OWASP floor, safe on the macOS-26-minimum
/// multi-core target, still portable. `p` is a documented tunable (raise toward
/// 4 where ≥4 cores are guaranteed; drop to 1 only for a single-core headless
/// target).
///
/// FORWARD-COMPAT: these params are FIXED constants, **not** stored in the
/// header (the header carries the 16-B `salt` but no cost fields). A
/// vault is therefore derivable only by a build using these same params —
/// changing any of them (or the Argon2 version/algorithm) silently makes
/// existing vaults *underivable* (the wrong `K_wrap`, an opaque `Decryption`). When params must change, carry a params triple in the
/// authenticated header + bump `FORMAT_VERSION` (exactly as the salt is carried
/// today); do not just edit these constants.
pub(crate) const PROD_M_COST_KIB: u32 = 64 * 1024;
pub(crate) const PROD_T_COST: u32 = 3;
pub(crate) const PROD_P_COST: u32 = 2;

// The crate's own `#[cfg(test)]` build derives at reduced cost — the Argon2id
// algorithm path is byte-for-byte identical, only the work factor drops — so the
// unit suite stays fast (production Argon2id at 64 MiB is deliberately ~100 ms).
// A test-built vault thus uses a different work factor than a production build;
// that is safe ONLY because test vaults live in throwaway tempdirs and are never
// opened by a production binary. `prod_params_are_valid()` + the pinned-constant
// assertions guard the production values against drift despite this reduction.
#[cfg(not(test))]
const M_COST_KIB: u32 = PROD_M_COST_KIB;
#[cfg(not(test))]
const T_COST: u32 = PROD_T_COST;
#[cfg(not(test))]
const P_COST: u32 = PROD_P_COST;
#[cfg(test)]
const M_COST_KIB: u32 = 64; // KiB — ≥ argon2's 8·p_cost floor
#[cfg(test)]
const T_COST: u32 = 1;
#[cfg(test)]
const P_COST: u32 = 1;

/// `Argon2id(passphrase, salt)` → the vault's `K_wrap`. The output — and
/// the entire `m_cost`-sized working memory — are zeroize-on-drop buffers.
pub(crate) fn argon2id_derive(
    passphrase: &[u8],
    salt: &[u8; SALT_LEN],
) -> Result<Zeroizing<[u8; DEK_LEN]>, VaultError> {
    let params = Params::new(M_COST_KIB, T_COST, P_COST, Some(DEK_LEN))
        .map_err(|_| VaultError::KeyDerivation)?;
    // Own the working memory so we can guarantee it is wiped (see the module doc:
    // argon2's `zeroize` feature does NOT cover this buffer). `Zeroizing` zeroes
    // the whole Vec — every block, full capacity — on drop, on every path; we
    // allocate exactly `block_count()` once and never grow it (no reallocation).
    let mut memory: Zeroizing<Vec<Block>> =
        Zeroizing::new(vec![Block::new(); params.block_count()]);
    let argon2 = Argon2::new(Algorithm::Argon2id, Version::V0x13, params);
    let mut out = Zeroizing::new([0u8; DEK_LEN]);
    argon2
        .hash_password_into_with_memory(passphrase, salt, &mut out[..], memory.as_mut_slice())
        .map_err(|_| VaultError::KeyDerivation)?;
    Ok(out)
}

/// Cheap guard (no hashing) that the **production** Argon2id parameters
/// *construct* — catches a params typo even though the test build derives at
/// reduced cost. This proves only constructibility; the `argon2_prod_params_pinned`
/// test additionally pins the exact values via literal `assert_eq!`.
/// Test-only.
#[cfg(test)]
pub(crate) fn prod_params_are_valid() -> bool {
    Params::new(PROD_M_COST_KIB, PROD_T_COST, PROD_P_COST, Some(DEK_LEN)).is_ok()
}
