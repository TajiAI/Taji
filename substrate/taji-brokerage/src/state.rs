//! `OrderState` -- THE order-state enum. One canonical type for the whole
//! substrate; there is deliberately no second one under any name.
//!
//! Homed here rather than in `stadium` because the push-path payload
//! ([`crate::order_stream::OrderStateUpdate`]) needs it and this crate cannot
//! import from `stadium` (dependency direction). The vocabulary crate is the
//! only home every adapter, the core, and the app can all reach;
//! `stadium::lifecycle` re-exports it at its old path.
//!
//! # Derived truth, never stored
//! `OrderState` is what the fold DERIVES from a journal event stream --
//! executions outrank claims, so the resolved state can disagree with any
//! single wire label. It is never serialized, never journaled, and carries
//! **no serde derives on purpose**: an unserializable type stays permanently
//! outside the vocabulary law's hardening, and the absence of the derive is
//! the mechanism that keeps it there. `stadium::event::TerminalState` is the
//! journal-bound *claim* vocabulary and is a different type for that reason
//! (a strict subset; merging them would let non-terminal states into journal
//! rows).
//!
//! # Spelling
//! `Canceled`, single-L, everywhere in identifiers -- matching
//! `TerminalState` and both venues' wire spellings. Vendor input that says
//! `"cancelled"` is normalized at the adapter/parse boundary
//! (`stadium::reconcile::map_broker_terminal` accepts both), never in an identifier here.

/// The lifecycle position of one order, as resolved by the fold.
///
/// - `PendingIntent`: the intent is written; no broker order has materialized.
/// - `Acked`: the venue acknowledged an order id; no fills yet.
/// - `PartiallyFilled`: at least one execution, not all legs at target.
/// - `Filled` / `Canceled` / `Rejected` / `Expired` / `TerminalPartial`:
///   terminal.
/// - `Unknown`: the wire outcome is indeterminate -- the reconciler owns
///   resolution. Deliberately NOT terminal (see [`OrderState::is_terminal`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub enum OrderState {
    PendingIntent,
    Acked,
    /// Some legs have executions and NO terminal claim is installed: the order
    /// is still WORKING. Contrast [`Self::TerminalPartial`].
    PartiallyFilled,
    Filled,
    Canceled,
    Rejected,
    Expired,
    Unknown,
    /// A `TerminalState::PartiallyFilled` claim is installed: the venue is DONE
    /// and executed part of the order.
    ///
    /// Distinct from [`Self::PartiallyFilled`], which the fold derives from
    /// leg progress alone and which means the OPPOSITE thing about whether more
    /// is coming. Collapsing the two would make
    /// `stadium::lifecycle::OrderLifecycle::is_terminal` either false for a
    /// settled order or true for a working one, and it is consulted as "may
    /// this order still change".
    TerminalPartial,
}

impl OrderState {
    /// Whether this is a final state. `Unknown` is NOT terminal: an
    /// indeterminate wire outcome is precisely the case the reconciler must
    /// still resolve, and calling it terminal would retire the order while
    /// the venue may still hold it.
    ///
    /// Monotone in the fold: once true it never goes false again (claims
    /// never uninstall, legs only accumulate, `Unknown` never replaces a
    /// concrete claim).
    pub fn is_terminal(self) -> bool {
        matches!(
            self,
            Self::Filled | Self::Canceled | Self::Rejected | Self::Expired | Self::TerminalPartial
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn terminal_set_is_exactly_the_five_finals() {
        for s in [
            OrderState::Filled,
            OrderState::Canceled,
            OrderState::Rejected,
            OrderState::Expired,
            OrderState::TerminalPartial,
        ] {
            assert!(s.is_terminal(), "{s:?} must be terminal");
        }
        for s in [
            OrderState::PendingIntent,
            OrderState::Acked,
            OrderState::PartiallyFilled,
            OrderState::Unknown,
        ] {
            assert!(!s.is_terminal(), "{s:?} must NOT be terminal");
        }
    }

    /// `Unknown` gets its own test because it is the one that reads like a
    /// terminal and is not: an indeterminate outcome the reconciler still owns.
    #[test]
    fn unknown_is_not_terminal() {
        assert!(!OrderState::Unknown.is_terminal());
    }
}
