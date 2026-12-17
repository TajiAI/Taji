//! Secret material wrapper and the provider identifier newtype.

use std::fmt;

use zeroize::{ZeroizeOnDrop, Zeroizing};

use crate::error::VaultError;

/// Owned secret bytes with defense-in-depth in-memory hygiene.
///
/// The inner `Zeroizing<Vec<u8>>` zeroizes the buffer on drop; the explicit
/// `ZeroizeOnDrop` marker below makes that guarantee part of the type's
/// contract (asserted at compile time in the tests). The wrapper
/// deliberately omits:
/// - `Serialize` — a secret must never be reachable by a serializer / logger
///   / network sink (the BYOK no-leak guard test relies on this).
/// - a derived `Debug` — the hand-written impl below redacts the contents.
///
/// `Clone` IS implemented (each clone is its own zeroizing buffer).
///
/// Raw bytes are only reachable through [`SecretBytes::expose`], whose name
/// makes every exposure grep-able and intentional (mirrors `secrecy`'s
/// `expose_secret`).
pub struct SecretBytes(Zeroizing<Vec<u8>>);

// The sole field (`Zeroizing<Vec<u8>>`) zeroizes its buffer on drop, so
// `SecretBytes` genuinely zeroizes on drop — the marker is truthful. Done as a
// manual impl (rather than `#[derive(ZeroizeOnDrop)]`) so the guarantee rests
// on the field's own well-audited `Drop`, not on derive-generated glue.
impl ZeroizeOnDrop for SecretBytes {}

impl SecretBytes {
    /// Wrap an owned byte buffer as a secret. The caller's `Vec` is moved in;
    /// no copy is made.
    #[must_use]
    pub fn new(bytes: Vec<u8>) -> Self {
        SecretBytes(Zeroizing::new(bytes))
    }

    /// Copy a borrowed slice into a fresh secret buffer.
    #[must_use]
    pub fn from_slice(bytes: &[u8]) -> Self {
        SecretBytes(Zeroizing::new(bytes.to_vec()))
    }

    /// Borrow the raw secret bytes. Every call site is an explicit,
    /// grep-able exposure — keep the borrow's lifetime as short as possible.
    #[must_use]
    pub fn expose(&self) -> &[u8] {
        &self.0
    }
}

impl Clone for SecretBytes {
    fn clone(&self) -> Self {
        SecretBytes::from_slice(self.expose())
    }
}

/// Mint the vault's password — the one thing that opens it: 32 characters
/// over `[a-z2-9]` minus the shapes that misread by hand (`0 1 i l o`), in
/// eight dash-joined groups of four (`xxxx-xxxx-…`, 39 bytes).
///
/// The alphabet is 31 characters, not a round 32, so the index is drawn by
/// rejection sampling rather than sliced five bits at a time — a modulo over
/// the full byte range would make the first character of the alphabet
/// likelier than the rest.
pub fn mint_passphrase() -> Result<SecretBytes, VaultError> {
    const ALPHABET: &[u8] = b"abcdefghjkmnpqrstuvwxyz23456789";
    const GROUPS: usize = 8;
    const GROUP_LEN: usize = 4;
    // 8 × 31: bytes at or above this bias the modulo, so they are discarded.
    const LIMIT: u8 = 248;

    let count = GROUPS * GROUP_LEN;
    let mut picked: Zeroizing<Vec<u8>> = Zeroizing::new(Vec::with_capacity(count));
    while picked.len() < count {
        let draw = Zeroizing::new(crate::envelope::random_array::<32>()?);
        for byte in draw.iter().copied().filter(|b| *b < LIMIT) {
            if picked.len() == count {
                break;
            }
            picked.push(ALPHABET[usize::from(byte) % ALPHABET.len()]);
        }
    }

    let mut out = Vec::with_capacity(count + GROUPS - 1);
    for (i, c) in picked.iter().enumerate() {
        if i > 0 && i % GROUP_LEN == 0 {
            out.push(b'-');
        }
        out.push(*c);
    }
    Ok(SecretBytes::new(out))
}

/// Redacted — never prints the secret bytes, only the length (non-secret).
impl fmt::Debug for SecretBytes {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "SecretBytes(<redacted; {} bytes>)", self.0.len())
    }
}

/// Constant-time-ish equality by content. Used by round-trip tests; not on a
/// hot path. Delegates to `subtle` to avoid an early-exit content oracle.
impl PartialEq for SecretBytes {
    fn eq(&self, other: &Self) -> bool {
        use subtle::ConstantTimeEq;
        if self.0.len() != other.0.len() {
            return false;
        }
        self.0.ct_eq(&other.0).into()
    }
}
impl Eq for SecretBytes {}

/// A validated provider identifier — the vault's record key and the basename of
/// the non-secret presence marker (`<state_dir>/sources/<provider>.json`).
///
/// Non-secret by definition (it names *which* provider is linked, not any
/// credential). Deliberately restricted to a filesystem- and AAD-safe charset:
/// `[a-z0-9_-]`, 1..=64 bytes, first byte alphanumeric. Lowercase-only keeps
/// the marker filename deterministic on case-insensitive filesystems.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ProviderId(String);

/// Upper bound on a provider id, in bytes. Bounds the header/AAD length prefix.
pub const MAX_PROVIDER_ID_LEN: usize = 64;

impl ProviderId {
    /// Validate and construct a provider id. Rejects empty, over-long, or
    /// out-of-charset input. The offending value is not echoed (payload-free
    /// error discipline, though provider ids are themselves non-secret).
    pub fn new(id: &str) -> Result<Self, VaultError> {
        let bytes = id.as_bytes();
        if bytes.is_empty() || bytes.len() > MAX_PROVIDER_ID_LEN {
            return Err(VaultError::InvalidProviderId);
        }
        let valid_char =
            |b: u8| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_';
        if !bytes.iter().copied().all(valid_char) {
            return Err(VaultError::InvalidProviderId);
        }
        // First byte must be alphanumeric — no leading separator (keeps ids
        // from colliding with dotfiles / hidden markers).
        let first = bytes[0];
        if !(first.is_ascii_lowercase() || first.is_ascii_digit()) {
            return Err(VaultError::InvalidProviderId);
        }
        Ok(ProviderId(id.to_owned()))
    }

    /// The identifier as a string slice (non-secret).
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for ProviderId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "ProviderId({:?})", self.0)
    }
}

impl fmt::Display for ProviderId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}
