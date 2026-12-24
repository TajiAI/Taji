//! The pure, testable half of the *save* side.
//!
//! This module is the write-trigger twin of [`restore_plan`](crate::restore_plan)
//! (the read side). Where `restore_plan` reads the kept globals out of the
//! settings at boot, this module turns live globals into the pairs the kernel
//! keeps there and decides the cadence. The desks themselves are files
//! ([`desks_dir`](crate::desks_dir)).
//!
//! Everything here is a pure function over owned/borrowed data: no loop, no
//! settings, no `&App`. The impure half (reading live `App`/`Desks` state and
//! keeping what changed) lives in `kernel.rs`.
//!
//! **Symmetry contract.** The emit format MUST round-trip with the
//! [`restore_plan`](crate::restore_plan) parsers — the same key constants and
//! the same IANA names. The round-trip test below pins that
//! symmetry; if a parser changes shape, a test here fails first.

use std::time::{Duration, Instant};

use taji_types::DeskId;

use crate::restore_plan::{KV_ACTIVE_DESK, KV_DESK_ORDER, KV_DISPLAY_TZ};

// ─── Cadence ─────────────────────────────────────────────────────────────────

/// The debounce figure, realized as a fixed cadence rather than ~30 scattered
/// dirty-mark sites (the pinned design decision: capture-compare-write beats
/// miss-prone explicit dirty marks).
pub const PERSIST_INTERVAL: Duration = Duration::from_millis(500);

/// Wall clock, not a tick count: `turn` wakes at no fixed rate, so the
/// app keeps the `Instant` of its last pass and asks this each turn.
#[must_use]
pub fn is_persist_due(last: Instant, now: Instant) -> bool {
    now.saturating_duration_since(last) >= PERSIST_INTERVAL
}

/// How often the watches are polled and stale series rebound. Beside the
/// persist cadence because `turn` decides both on one clock.
pub const POLL_INTERVAL: Duration = Duration::from_millis(500);

/// [`is_persist_due`]'s twin for the poll pass.
#[must_use]
pub fn is_poll_due(last: Instant, now: Instant) -> bool {
    now.saturating_duration_since(last) >= POLL_INTERVAL
}

// ─── kv assembly (symmetric with restore_plan kv parsers) ─────────────────────

/// The live globals the kernel keeps — assembled into
/// `Vec<(String, String)>` by [`assemble_kv`]. Mirrors the kept key set.
#[derive(Debug, Clone, PartialEq)]
pub struct KvCapture {
    /// `desks.active` — `None` with no desk, which leaves the key untouched.
    pub active_desk: Option<DeskId>,
    /// `desks.order` — every desk, in the list's order; none leaves the key untouched.
    pub desk_order: Vec<DeskId>,
    /// `ui.display_tz` — emitted as the IANA name.
    pub display_tz: jiff::tz::TimeZone,
}

/// Assemble the kept pairs from a [`KvCapture`], symmetric with the
/// `restore_plan` kv parsers (same key constants + value encodings).
#[must_use]
pub fn assemble_kv(capture: &KvCapture) -> Vec<(String, String)> {
    let mut kv = Vec::with_capacity(3);
    if let Some(id) = capture.active_desk {
        kv.push((KV_ACTIVE_DESK.to_string(), id.to_string()));
    }
    if !capture.desk_order.is_empty() {
        let ids: Vec<String> = capture.desk_order.iter().map(DeskId::to_string).collect();
        kv.push((KV_DESK_ORDER.to_string(), ids.join(",")));
    }
    kv.push((
        KV_DISPLAY_TZ.to_string(),
        capture
            .display_tz
            .iana_name()
            .unwrap_or("America/New_York")
            .to_string(),
    ));
    kv
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::restore_plan;

    // ── cadence ──────────────────────────────────────────────────────────

    #[test]
    fn a_persist_and_a_poll_are_each_due_once_their_interval_has_passed() {
        let t0 = Instant::now();
        for (pass, due, interval) in [
            (
                "persist",
                is_persist_due as fn(Instant, Instant) -> bool,
                PERSIST_INTERVAL,
            ),
            (
                "poll",
                is_poll_due as fn(Instant, Instant) -> bool,
                POLL_INTERVAL,
            ),
        ] {
            assert!(!due(t0, t0), "boot is never a {pass} pass");
            assert!(
                !due(t0, t0 + interval - Duration::from_millis(1)),
                "{pass}: 1 ms early"
            );
            assert!(due(t0, t0 + interval), "{pass}: at the interval");
            assert!(!due(t0 + interval, t0), "{pass}: a clock behind the last");
        }
    }

    // ── kv assembly round-trips through the restore_plan parsers ──────────

    fn sample_capture() -> KvCapture {
        KvCapture {
            active_desk: Some(
                "01890a5d-ac96-774b-bcce-b302099a8057"
                    .parse()
                    .expect("valid uuid"),
            ),
            desk_order: vec![
                "01890a5d-ac96-774b-bcce-b302099a80bb"
                    .parse()
                    .expect("valid uuid"),
                "01890a5d-ac96-774b-bcce-b302099a8057"
                    .parse()
                    .expect("valid uuid"),
            ],
            display_tz: jiff::tz::TimeZone::get("America/New_York").unwrap(),
        }
    }

    #[test]
    fn assemble_kv_values_parse_back_through_restore_plan() {
        // Feed the emitted kv into a RestorePlan and confirm every restore-side
        // parser reads it back to the captured value (the full symmetry loop).
        let cap = sample_capture();
        let kv: std::collections::HashMap<String, String> = assemble_kv(&cap).into_iter().collect();
        let plan = restore_plan::RestorePlan { kv };
        assert_eq!(plan.active_id(), cap.active_desk);
        assert_eq!(plan.display_tz(), Some(cap.display_tz));
        assert_eq!(plan.kv.len(), 3, "one key per capture field");
        assert_eq!(
            plan.kv[KV_DESK_ORDER],
            "01890a5d-ac96-774b-bcce-b302099a80bb,01890a5d-ac96-774b-bcce-b302099a8057"
        );
    }
}
