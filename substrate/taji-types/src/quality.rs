//! `DataQuality` — a declared plan-tier data-access fact per
//! `(provider, plan-tier, asset-class)`, not a measured stream-health
//! state. Lives at the dependency floor (`taji-types`) so every consumer
//! that needs to reason about "what can this linked source actually see"
//! can depend on the leaf crate, the same shape `LivenessState`
//! (`liveness.rs`) already establishes for stream freshness.
//!
//! The declaration tables that populate this type per provider ×
//! tier × class live in `taji::entitlements` (app crate; detection is
//! async/IO, so it stays out of this pure leaf).
//!
//! ## Fences
//!
//! **Not liveness.** [`LivenessState::Delayed`] means feed-health
//! staleness — a stream that started healthy and has fallen behind
//! (`liveness.rs`). [`DataQuality::Delayed`] means a plan-tier fact: "this
//! provider's SIP feed is contractually delayed 15 minutes on this plan,"
//! true the instant the stream connects and every instant after — it does
//! not degrade further with clock time the way `LivenessState` does. The capability model
//! fences capability facts from liveness states explicitly ("lattice rows
//! are static capability facts, not liveness states"); the same fence
//! applies here, one level down, at the data-quality axis.
//!
//! [`LivenessState`]: crate::liveness::LivenessState
//! [`LivenessState::Delayed`]: crate::liveness::LivenessState::Delayed

/// Declared per-`(provider, plan-tier, asset-class)` data-access quality —
/// what the surface's capability lattice and the coverage fold both read.
///
/// Declared **ascending** so the derived [`Ord`] gives the entitlement
/// fold's `None < Limited < Delayed < Realtime` directly: folding a set of
/// linked providers down to one per-class value is `max()` over this
/// ordering.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize,
)]
#[serde(rename_all = "snake_case")]
pub enum DataQuality {
    /// No access at this provider/tier/class — the honest floor. Also the
    /// fold's result when nothing linked contributes to a class.
    None,
    /// Access exists but is meaningfully constrained — e.g. options with
    /// live chains only, no queryable archive.
    Limited,
    /// A real feed, contractually behind real-time — e.g. a free tier's
    /// 15-minute-delayed equities.
    Delayed,
    /// Real-time, unconstrained access.
    Realtime,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ordering_is_ascending_none_through_realtime() {
        assert!(DataQuality::None < DataQuality::Limited);
        assert!(DataQuality::Limited < DataQuality::Delayed);
        assert!(DataQuality::Delayed < DataQuality::Realtime);
        assert!(DataQuality::None < DataQuality::Realtime);
    }

    #[test]
    fn max_over_ordering_matches_fold_semantics() {
        // The fold is `max()` over linked providers per class — spot-check
        // the property the whole entitlement fold leans on.
        let values = [
            DataQuality::Delayed,
            DataQuality::None,
            DataQuality::Realtime,
            DataQuality::Limited,
        ];
        assert_eq!(values.into_iter().max(), Some(DataQuality::Realtime));
    }

    #[test]
    fn serde_round_trip_is_snake_case() {
        for (value, wire) in [
            (DataQuality::None, "\"none\""),
            (DataQuality::Limited, "\"limited\""),
            (DataQuality::Delayed, "\"delayed\""),
            (DataQuality::Realtime, "\"realtime\""),
        ] {
            let json =
                serde_json::to_string(&value).expect("invariant: DataQuality always serializes");
            assert_eq!(json, wire);
            let back: DataQuality =
                serde_json::from_str(&json).expect("invariant: round-trip deserializes");
            assert_eq!(back, value);
        }
    }
}
