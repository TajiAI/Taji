//! Which venue an arm, a credential and a bar series belong to.
//!
//! The word on the wire is the word in the vault and the word a marker file is
//! named by, so every one of them is `wire()` rather than a literal spelled
//! again at each seam.

use std::fmt;
use std::sync::{PoisonError, RwLock, RwLockReadGuard};

/// A venue Taji can link, trade and read bars from. Several may be linked at
/// once — a device holds one credential record per venue.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Venue(&'static str);

static REGISTERED: RwLock<Vec<&'static str>> = RwLock::new(Vec::new());

fn registered() -> RwLockReadGuard<'static, Vec<&'static str>> {
    REGISTERED.read().unwrap_or_else(PoisonError::into_inner)
}

impl Venue {
    /// Whether `id` may name a venue: [`crate::is_plugin_id`], and not `sim`,
    /// the word a row of the in-process book is stored by.
    ///
    /// # Errors
    /// `not a venue id: <id>`.
    pub fn check_id(id: &str) -> Result<(), String> {
        if crate::is_plugin_id(id) && id != "sim" {
            Ok(())
        } else {
            Err(format!("not a venue id: {id}"))
        }
    }

    /// `id`'s venue, interned once per process.
    ///
    /// # Errors
    /// [`Self::check_id`]'s.
    pub fn register(id: &str) -> Result<Self, String> {
        Self::check_id(id)?;
        let mut table = REGISTERED.write().unwrap_or_else(PoisonError::into_inner);
        let held = match table.iter().find(|held| **held == id) {
            Some(held) => *held,
            None => {
                let leaked: &'static str = Box::leak(id.to_owned().into_boxed_str());
                table.push(leaked);
                leaked
            }
        };
        Ok(Self(held))
    }

    /// The venue's word on the wire, in the vault, and in a marker's filename.
    #[must_use]
    pub const fn wire(self) -> &'static str {
        self.0
    }

    /// The venue a wire word names, or `None` — which is a caller's refusal,
    /// never a default. Registers nothing.
    #[must_use]
    pub fn from_wire(word: &str) -> Option<Self> {
        let held = registered().iter().copied().find(|held| *held == word)?;
        Some(Self(held))
    }

    /// The broker-map key, which must equal what the adapter's `broker_id()`
    /// reports — the arms assert the equality at construction.
    #[must_use]
    pub const fn broker_id(self) -> &'static str {
        self.0
    }
}

impl fmt::Debug for Venue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(self.wire(), f)
    }
}

impl fmt::Display for Venue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.wire())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A venue's word on the wire and in the broker map, its `Display`, its
    /// quoted `Debug`, its order and its `from_wire` round-trip match its id.
    #[test]
    fn a_venue_round_trips_through_its_wire_word() {
        let alpha = Venue::register("alpha").expect("an id");
        let beta = Venue::register("beta").expect("an id");
        for (venue, word) in [(alpha, "alpha"), (beta, "beta")] {
            assert_eq!((venue.wire(), venue.broker_id()), (word, word));
            assert_eq!(Venue::from_wire(word), Some(venue));
            assert_eq!(venue.to_string(), word);
            assert_eq!(format!("{venue:?}"), format!("{word:?}"));
        }
        assert!(alpha < beta);
    }

    #[test]
    fn an_unknown_word_is_no_venue() {
        for word in [
            "",
            "Alpaca",
            "alpaca-paper",
            "TradeStation",
            "Robinhood",
            "robinhood",
            "robinhood_agentic",
            "RobinhoodAgentic",
            "agentic",
            "IBKR",
            "ib",
            "Schwab",
            "Tradovate",
            "nope",
        ] {
            assert_eq!(Venue::from_wire(word), None, "{word:?} must name no venue");
        }
    }

    /// `from_wire` never interns; `register` interns once and refuses invalid ids.
    #[test]
    fn a_registered_id_is_one_venue_and_an_unregistered_word_is_none() {
        assert_eq!(Venue::from_wire("unregistered"), None);
        assert_eq!(Venue::from_wire("unregistered"), None);
        assert!(!registered().contains(&"unregistered"));

        let venue = Venue::register("registered").expect("an id");
        assert_eq!(Venue::register("registered"), Ok(venue));
        assert_eq!(Venue::from_wire("registered"), Some(venue));
        assert_eq!(
            registered()
                .iter()
                .filter(|held| **held == "registered")
                .count(),
            1
        );
        assert_eq!(
            (venue.wire(), venue.broker_id()),
            ("registered", "registered")
        );
        assert_eq!(venue.to_string(), "registered");
        assert_eq!(format!("{venue:?}"), "\"registered\"");

        for bad in ["", "Acme", "acme_live", "-acme", "sim"] {
            assert_eq!(Venue::register(bad), Err(format!("not a venue id: {bad}")));
        }
    }
}
