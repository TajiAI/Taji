//! Canonical engine-wide identity newtypes — `DeskId`, `TurnId` — and the
//! plugin id rule ([`is_plugin_id`]). Lives in `taji-types` (workspace leaf) so consumer crates
//! (`taji-pane-layout`, `taji-chart-objects`, …) can
//! share these without forming a cycle.
//!
//! Both are UUID v7 (time-ordered per RFC 9562) so debug listings sort
//! naturally; constructors are bare `new()` mints (no `Default` — engine-only-
//! minter discipline mirroring `ObjectId`).
//!
//! [`mint`] is the one place an id is made. Unpinned it is `Uuid::now_v7()`;
//! under a `TAJI_CLOCK` pin ([`crate::clock::pin`]) it is [`pinned_id`], a
//! counter per kind, so a run repeats its ids.

use std::collections::BTreeMap;
use std::str::FromStr;
use std::sync::Mutex;

use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

static COUNTS: Mutex<BTreeMap<&'static str, u32>> = Mutex::new(BTreeMap::new());

/// A new id of `kind`. Unpinned: `Uuid::now_v7()`. Pinned: `pinned_id(pin, kind, n)`,
/// n counting from 1 per kind in this process.
pub fn mint(kind: &'static str) -> Uuid {
    let Some(pin) = crate::clock::pin() else {
        #[allow(clippy::disallowed_methods)] // the seam's one random id
        let id = Uuid::now_v7();
        return id;
    };
    let mut counts = COUNTS.lock().unwrap_or_else(|e| e.into_inner());
    let n = counts.entry(kind).or_insert(0);
    *n += 1;
    pinned_id(pin, kind, *n)
}

/// Version 7, its time the pin's millisecond, then the first 6 bytes of FNV-1a-64
/// of `kind`, then `n` big-endian.
pub fn pinned_id(pin: Timestamp, kind: &str, n: u32) -> Uuid {
    let kind_bits = kind
        .bytes()
        .fold(0xcbf2_9ce4_8422_2325_u64, |h, b| {
            (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
        })
        .to_be_bytes();
    let mut bytes = [0u8; 10];
    bytes[..6].copy_from_slice(&kind_bits[..6]);
    bytes[6..].copy_from_slice(&n.to_be_bytes());
    let ms = u64::try_from(pin.as_millisecond()).expect("a pin is after 1970");
    uuid::Builder::from_unix_timestamp_millis(ms, &bytes).into_uuid()
}

/// Lowercase ASCII letters, digits and `-`, 1 to 64 bytes, a letter or digit
/// first: a plugin's id, its provider's and its venue's word. Every id is a
/// valid vault record id and path segment, and `_` stays free to join an id to
/// an account tail or a tool name.
#[must_use]
pub fn is_plugin_id(id: &str) -> bool {
    let word = |b: &u8| b.is_ascii_lowercase() || b.is_ascii_digit();
    let bytes = id.as_bytes();
    (1..=64).contains(&bytes.len())
        && word(&bytes[0])
        && bytes.iter().all(|b| word(b) || *b == b'-')
}

// ─── DeskId ─────────────────────────────────────────────────────────────────

/// Identity for one Desk. Minted by `Desks`, never by a `Desk` directly.
/// UUID v7 (time-sortable per RFC 9562, May 2024) so debug listings sort by
/// creation time without an auxiliary field.
///
/// `Copy` because `Uuid` is 16 bytes and the type appears in logging /
/// telemetry hot paths. `#[serde(transparent)]` so JSON emits the bare UUID
/// string (`"01918f7e-6cf1-7a3a-8b5b-..."`). `Default` is **deliberately not**
/// derived — minting an ID is a state mutation and should be explicit at the
/// call site.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct DeskId(pub Uuid);

impl DeskId {
    /// Mint a fresh time-sortable identifier. Use `Desk::new` (added through
    /// `Desks::add`) in production rather than calling this
    /// directly — `Desks` owns desk minting.
    #[must_use]
    #[allow(clippy::new_without_default)] // Default deliberately not derived; see struct rustdoc
    pub fn new() -> Self {
        Self(mint("desk"))
    }
}

impl std::fmt::Display for DeskId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        std::fmt::Display::fmt(&self.0, f)
    }
}

impl FromStr for DeskId {
    type Err = uuid::Error;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Ok(Self(Uuid::parse_str(s)?))
    }
}

// ─── TurnId ─────────────────────────────────────────────────────────────────

/// Identity for one agent turn. UUID v7 so debug
/// listings sort by creation time without an auxiliary field. Minted at the
/// agent-message boundary; carried on `ChartObjectSource` for provenance when
/// `ObjectOwner::Agent` emits an annotation.
#[derive(Copy, Clone, Debug, Hash, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct TurnId(pub Uuid);

impl TurnId {
    /// Mint a fresh time-sortable turn identifier.
    #[must_use]
    #[allow(clippy::new_without_default)] // Default deliberately not derived; see DeskId rationale
    pub fn new() -> Self {
        Self(mint("turn"))
    }
}

impl std::fmt::Display for TurnId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        std::fmt::Display::fmt(&self.0, f)
    }
}

impl FromStr for TurnId {
    type Err = uuid::Error;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Ok(Self(Uuid::parse_str(s)?))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PIN: &str = "2026-12-04T15:30:00Z";

    fn pin() -> Timestamp {
        PIN.parse().unwrap()
    }

    #[test]
    fn a_pinned_id_is_version_7_at_the_pins_millisecond() {
        let id = pinned_id(pin(), "desk", 1);
        assert_eq!(id.get_version_num(), 7);
        let (secs, nanos) = id.get_timestamp().unwrap().to_unix();
        assert_eq!(
            secs * 1000 + u64::from(nanos) / 1_000_000,
            pin().as_millisecond() as u64
        );
    }

    #[test]
    fn a_pinned_id_increases_with_n() {
        let ids: Vec<_> = (1..=3).map(|n| pinned_id(pin(), "desk", n)).collect();
        assert!(ids[0] < ids[1] && ids[1] < ids[2]);
        assert!(pinned_id(pin(), "desk", 255) < pinned_id(pin(), "desk", 256));
    }

    #[test]
    fn two_kinds_differ_at_the_same_n() {
        assert_ne!(pinned_id(pin(), "desk", 1), pinned_id(pin(), "turn", 1));
    }

    #[test]
    fn a_pinned_id_has_one_value() {
        assert_eq!(
            pinned_id(pin(), "desk", 1).to_string(),
            "01a241ad-34c0-75ea-b767-427c00000001"
        );
    }

    // B.1.5 fix-up: lock the v7 time-ordering contract at the canonical home.
    // Mirrors the discipline in `taji-chart-objects::tests::id_source` for
    // `ObjectId`. Catches any future accidental regression to `new_v4()`.

    #[test]
    fn desk_id_new_is_time_ordered() {
        let a = DeskId::new();
        let b = DeskId::new();
        assert!(a.0 < b.0, "UUID v7 must be time-ordered: {a:?} < {b:?}");
    }

    #[test]
    fn turn_id_new_is_time_ordered() {
        let a = TurnId::new();
        let b = TurnId::new();
        assert!(a.0 < b.0, "UUID v7 must be time-ordered: {a:?} < {b:?}");
    }

    #[test]
    fn desk_id_display_fromstr_round_trip() {
        let a = DeskId::new();
        let s = a.to_string();
        let b: DeskId = s.parse().expect("parse round-trip");
        assert_eq!(a, b);
    }

    #[test]
    fn turn_id_display_fromstr_round_trip() {
        let a = TurnId::new();
        let s = a.to_string();
        let b: TurnId = s.parse().expect("parse round-trip");
        assert_eq!(a, b);
    }
}
