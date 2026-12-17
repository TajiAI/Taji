//! Each venue's declared facts by id: what the order root reads of a venue in
//! place of naming it.

use std::sync::{LazyLock, PoisonError, RwLock};

use taji_brokerage::ProviderId;
use taji_plugin::vendor::VenueFacts;
use taji_types::Venue;

#[cfg(test)]
use crate::arms;

/// Each venue's facts by id, one table for the process: in this crate's own
/// tests seeded with the moved plugins' (dev-dependencies), each id
/// registered, a row leaving with its vendor's `M.<id>`; empty otherwise.
static ADMITTED: LazyLock<RwLock<Vec<Row>>> = LazyLock::new(|| {
    let seed: Vec<Row> = vec![
        #[cfg(test)]
        ("alpaca", &taji_alpaca::venue::FACTS),
        #[cfg(test)]
        ("tradestation", &taji_tradestation::venue::FACTS),
        #[cfg(test)]
        ("robinhood-agentic", &taji_robinhood::venue::FACTS),
        #[cfg(test)]
        ("ibkr", &taji_ibkr::venue::FACTS),
        #[cfg(test)]
        ("schwab", &taji_schwab::venue::FACTS),
        #[cfg(test)]
        ("tradovate", &taji_tradovate::venue::FACTS),
    ];
    for (id, _) in &seed {
        Venue::register(id).expect("a venue id");
    }
    RwLock::new(seed)
});

#[cfg(test)]
pub(crate) fn seeded() {
    LazyLock::force(&ADMITTED);
}

type Row = (&'static str, &'static VenueFacts);

/// The rows of `facts` that would join the table: [`admit`]'s refusals with
/// no write, so a caller admitting into another table too refuses before
/// either changes.
///
/// # Errors
/// As [`admit`].
pub(crate) fn admissible(facts: &[Row]) -> Result<Vec<Row>, String> {
    fresh(
        &ADMITTED.read().unwrap_or_else(PoisonError::into_inner),
        facts,
    )
}

/// `facts` join the process's table together or not at all; the same facts
/// again add nothing.
///
/// # Errors
/// A `handle` that is empty, not `[a-z0-9]+`, `taji`, or another id's; a
/// record another id declares; other facts under an admitted id.
pub(crate) fn admit(facts: &[Row]) -> Result<(), String> {
    let mut admitted = ADMITTED.write().unwrap_or_else(PoisonError::into_inner);
    let fresh = fresh(&admitted, facts)?;
    admitted.extend(fresh);
    Ok(())
}

/// The rows of `facts` that `admitted` does not hold, or the first refusal.
fn fresh(admitted: &[Row], facts: &[Row]) -> Result<Vec<Row>, String> {
    let mut fresh: Vec<Row> = Vec::new();
    for &(id, one) in facts {
        let mut held = admitted.iter().chain(&fresh);
        match held.clone().find(|(other, _)| *other == id) {
            Some((_, facts)) if std::ptr::eq(*facts, one) => continue,
            Some(_) => return Err(format!("venue {id}: other facts are admitted")),
            None => {}
        }
        let handle = one.handle;
        if handle.is_empty()
            || !(handle.bytes()).all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
        {
            return Err(format!("venue {id}: handle {handle:?} is not [a-z0-9]+"));
        }
        if handle == crate::Brokerage::Sim.handle_word() {
            return Err(format!("venue {id}: handle {handle} is the sim's"));
        }
        // A record is one venue's: another's would be read at bind and deleted
        // by its unlink.
        for (_, record) in one.records {
            let declares = |(_, facts): &&Row| facts.records.iter().any(|(_, r)| r == record);
            if let Some((other, _)) = held.clone().find(declares) {
                return Err(format!("venue {id}: record {record} is {other}'s"));
            }
        }
        if let Some((other, _)) = held.find(|(_, facts)| facts.handle == handle) {
            return Err(format!("venue {id}: handle {handle} is {other}'s"));
        }
        fresh.push((id, one));
    }
    Ok(fresh)
}

/// The first row `hit` takes.
fn find(hit: impl Fn(&Row) -> bool) -> Option<Row> {
    (ADMITTED
        .read()
        .unwrap_or_else(PoisonError::into_inner)
        .iter())
    .copied()
    .find(hit)
}

/// `venue`'s facts; [`VenueFacts::NONE`] where nothing declares it.
#[must_use]
pub fn facts(venue: Venue) -> &'static VenueFacts {
    let id = venue.wire();
    find(|(held, _)| *held == id).map_or(&VenueFacts::NONE, |(_, facts)| facts)
}

/// The record fields `venue`'s auth and arm read as values.
#[must_use]
pub(crate) fn reveal(venue: Venue) -> &'static [&'static str] {
    facts(venue).link.map_or(&[], |link| link.reveal)
}

/// Whether `word` is a data provider's that names no venue, by declared facts:
/// a source's and no venue's. It never becomes a venue, or the provider's own
/// key would stop being admitted as its.
pub(crate) fn provider_only(word: &str) -> bool {
    // The source first: `Vendors::add` admits a venue before its source, so
    // a source read as admitted finds its venue admitted too.
    ProviderId::from_wire(word)
        .and_then(crate::hub::plugin::facts)
        .is_some()
        && find(|(id, _)| *id == word).is_none()
}

/// The bars provider a linked venue is, or `None` where `venue` declares
/// `unprovided` or no provider is registered under its id.
#[must_use]
pub fn provider(venue: Venue) -> Option<ProviderId> {
    if facts(venue).unprovided {
        None
    } else {
        ProviderId::from_wire(venue.wire())
    }
}

/// The venue whose handle is `word`.
#[must_use]
pub fn of_handle(word: &str) -> Option<Venue> {
    find(|(_, facts)| facts.handle == word).and_then(|(id, _)| Venue::from_wire(id))
}

/// Venues no vendor is, for the kernel's tests and its dependents' (feature
/// `test-support`). Ids are role words, the data stand-ins' too.
#[cfg(any(test, feature = "test-support"))]
pub mod standin {
    use rust_decimal::Decimal;
    use taji_brokerage::InstrumentClass;
    use taji_brokerage::egress::Login;
    use taji_plugin::Cx;
    use taji_plugin::vendor::{
        Admission, Bind, BindError, Bound, Env, Fee, Levy, VendorError, VenueArm, VenueFacts,
    };
    use taji_types::Venue;

    type Admits = Box<dyn Fn(&Login) -> bool + Send + Sync>;
    type Binds = Box<dyn Fn(&Bind<'_>) -> Result<Bound, BindError> + Send + Sync>;

    /// A venue no vendor is: it declares what the test says and binds what the
    /// test hands it.
    pub struct StandinArm {
        id: &'static str,
        facts: &'static VenueFacts,
        admission: Admission,
        admits: Admits,
        binds: Binds,
    }

    impl StandinArm {
        /// `id`'s arm declaring `facts`, admitted by its pair, binding nothing
        /// until [`Self::binds`]: a `Later` naming `id`.
        #[must_use]
        pub fn of(id: &'static str, facts: &'static VenueFacts) -> Self {
            Self {
                id,
                facts,
                admission: Admission::Pair,
                admits: Box::new(|_| true),
                binds: Box::new(move |_| {
                    Err(BindError::Later(VendorError::NoSource(format!(
                        "{id} binds nothing"
                    ))))
                }),
            }
        }

        #[must_use]
        pub fn admission(self, admission: Admission) -> Self {
            Self { admission, ..self }
        }

        #[must_use]
        pub fn admits(self, admits: impl Fn(&Login) -> bool + Send + Sync + 'static) -> Self {
            Self {
                admits: Box::new(admits),
                ..self
            }
        }

        #[must_use]
        pub fn binds(
            self,
            bind: impl Fn(&Bind<'_>) -> Result<Bound, BindError> + Send + Sync + 'static,
        ) -> Self {
            Self {
                binds: Box::new(bind),
                ..self
            }
        }
    }

    #[async_trait::async_trait]
    impl VenueArm for StandinArm {
        fn id(&self) -> &'static str {
            self.id
        }

        async fn bind(&self, _: &Cx, row: Bind<'_>) -> Result<Bound, BindError> {
            (self.binds)(&row)
        }

        fn admission(&self) -> Admission {
            self.admission
        }

        fn admits(&self, login: &Login) -> bool {
            (self.admits)(login)
        }

        fn facts(&self) -> &'static VenueFacts {
            self.facts
        }
    }

    /// `per_contract` a contract (`per_micro` a micro future), nothing an
    /// order or a share.
    fn fee(per_contract: Decimal, per_micro: Option<Decimal>) -> Fee {
        Fee {
            per_order: Decimal::ZERO,
            per_share: Decimal::ZERO,
            per_contract,
            per_micro,
            source: "a stand-in",
            as_of: "",
        }
    }

    /// Both envs; equities free, options $0.50 a contract; passes the SEC fee through.
    pub static FIRST: VenueFacts = VenueFacts {
        name: "First",
        handle: "first",
        records: &[(Env::Paper, "first"), (Env::Live, "first-live")],
        fee: |class| match class {
            InstrumentClass::Equity => Some(fee(Decimal::ZERO, None)),
            InstrumentClass::Option => Some(fee(Decimal::new(50, 2), None)),
            _ => None,
        },
        levies: &[Levy::Sec31],
        ..VenueFacts::NONE
    };

    /// Both envs; equities free, futures $1.75 a contract and $0.50 a micro; declares no levy.
    pub static SECOND: VenueFacts = VenueFacts {
        name: "Second",
        handle: "second",
        records: &[(Env::Paper, "second"), (Env::Live, "second-live")],
        fee: |class| match class {
            InstrumentClass::Equity => Some(fee(Decimal::ZERO, None)),
            InstrumentClass::Future => Some(fee(Decimal::new(175, 2), Some(Decimal::new(50, 2)))),
            _ => None,
        },
        ..VenueFacts::NONE
    };

    /// Live only; equities free.
    pub static PAPERLESS: VenueFacts = VenueFacts {
        name: "Paperless",
        handle: "paperless",
        records: &[(Env::Live, "paperless")],
        fee: |class| (class == InstrumentClass::Equity).then(|| fee(Decimal::ZERO, None)),
        ..VenueFacts::NONE
    };

    #[must_use]
    pub fn first() -> Venue {
        venue("first", &FIRST)
    }

    #[must_use]
    pub fn second() -> Venue {
        venue("second", &SECOND)
    }

    #[must_use]
    pub fn paperless() -> Venue {
        venue("paperless", &PAPERLESS)
    }

    /// `id`'s venue declaring `facts`, as a registered arm's is: the facts
    /// admitted, then the id registered. Again is the same venue.
    ///
    /// # Panics
    /// Facts the table refuses, or other facts under `id`.
    #[must_use]
    pub fn venue(id: &'static str, facts: &'static VenueFacts) -> Venue {
        super::admit(&[(id, facts)]).unwrap_or_else(|why| panic!("{why}"));
        Venue::register(id).unwrap_or_else(|why| panic!("{why}"))
    }

    #[cfg(test)]
    mod tests {
        use std::sync::{Arc, Mutex};

        use super::*;

        /// Each stand-in is its facts under its role word, and naming it again
        /// is the same venue.
        #[test]
        fn each_standin_is_its_facts_under_its_role_word() {
            for (venue, id, facts) in [
                (first(), "first", &FIRST),
                (second(), "second", &SECOND),
                (paperless(), "paperless", &PAPERLESS),
            ] {
                assert_eq!(venue.wire(), id);
                assert!(std::ptr::eq(crate::venues::facts(venue), facts), "{id}");
                assert_eq!(crate::venues::of_handle(facts.handle), Some(venue));
            }
            assert_eq!(first(), first());
            assert_eq!(crate::config::key_record(Env::Paper, paperless()), None);
        }

        /// A stand-in arm registers as any arm does, its facts its venue's, and
        /// binds a row through what the test handed it, or refuses naming its id.
        #[tokio::test]
        async fn a_standin_arm_declares_and_binds_what_the_test_hands_it() {
            static HANDED: VenueFacts = VenueFacts {
                name: "Handed",
                handle: "handed",
                records: &[(Env::Paper, "handed")],
                ..VenueFacts::NONE
            };
            let hub = crate::hub::Hub::new(Vec::new(), tokio::runtime::Handle::current());
            let armed = Mutex::new(Some(crate::config::Armed::sim(&hub).0));
            let asked = Arc::new(Mutex::new(Vec::new()));
            let heard = asked.clone();
            let arm = StandinArm::of("handed", &HANDED)
                .admission(Admission::OAuth)
                .binds(move |row| {
                    heard
                        .lock()
                        .unwrap()
                        .push((row.env, row.account.to_string()));
                    let arm = armed.lock().unwrap().take().expect("one bind");
                    let login = "handed-login".to_string();
                    Ok(Bound { arm, login })
                });
            let mut vendors = crate::hub::Vendors::default();
            vendors
                .add(Vec::new(), vec![Arc::new(arm)], Vec::new())
                .unwrap();
            let venue = Venue::from_wire("handed").expect("registered with its arm");
            assert!(std::ptr::eq(crate::venues::facts(venue), &HANDED));
            let arm = vendors.venue("handed").expect("its arm");
            assert_eq!(arm.admission(), Admission::OAuth);

            let egress = taji_brokerage::egress::Egress::new();
            let cx = Cx::hub(
                std::sync::Weak::<crate::hub::plugin::Door>::new(),
                tokio::runtime::Handle::current(),
                "handed",
            );
            let row = |account| Bind {
                env: Env::Paper,
                account,
                owns: &|_| false,
                tail: "TEST",
                login: crate::creds::admit_pair(
                    &egress,
                    "handed",
                    account,
                    Env::Paper,
                    "a-key",
                    "not-a-secret",
                    &[],
                    &[],
                ),
            };
            let bound = (arm.bind(&cx, row("a-row")).await).unwrap_or_else(|e| panic!("{e:?}"));
            assert_eq!(bound.login, "handed-login");
            assert_eq!(*asked.lock().unwrap(), [(Env::Paper, "a-row".to_string())]);

            let refused = StandinArm::of("unhanded", &HANDED)
                .bind(&cx, row("b-row"))
                .await;
            assert!(
                matches!(&refused, Err(BindError::Later(VendorError::NoSource(why))) if why == "unhanded binds nothing"),
                "{:?}",
                refused.err()
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Env;

    #[test]
    fn every_venue_declares_its_facts() {
        type Row = (
            Venue,
            &'static str,
            &'static str,
            &'static [(Env, &'static str)],
        );
        let table: [Row; 6] = [
            (
                taji_alpaca::venue(),
                "Alpaca",
                "alpaca",
                &[(Env::Paper, "alpaca"), (Env::Live, "alpaca-live")],
            ),
            (
                taji_tradestation::venue(),
                "TradeStation",
                "tradestation",
                &[(Env::Paper, "tradestation"), (Env::Live, "tradestation")],
            ),
            (
                taji_robinhood::venue(),
                "Robinhood",
                "robinhood",
                &[(Env::Live, "robinhood-agentic")],
            ),
            (
                taji_ibkr::venue(),
                "IBKR",
                "ibkr",
                &[(Env::Paper, "ibkr"), (Env::Live, "ibkr-live")],
            ),
            (
                taji_schwab::venue(),
                "Schwab",
                "schwab",
                &[(Env::Live, "schwab")],
            ),
            (
                taji_tradovate::venue(),
                "Tradovate",
                "tradovate",
                &[(Env::Paper, "tradovate"), (Env::Live, "tradovate-live")],
            ),
        ];
        for (venue, name, handle, records) in table {
            let facts = facts(venue);
            assert_eq!(
                (facts.name, facts.handle, facts.records),
                (name, handle, records),
                "{venue}"
            );
            assert_eq!(of_handle(handle), Some(venue));
        }
    }

    /// A vault record is one venue's: facts declaring an in-tree venue's or
    /// an admitted venue's record are refused, and a venue may name its own
    /// record for both envs.
    #[test]
    fn a_record_another_venue_declares_is_refused() {
        static OWN: VenueFacts = VenueFacts {
            name: "Owner",
            handle: "owner",
            records: &[(Env::Paper, "owned"), (Env::Live, "owned")],
            ..VenueFacts::NONE
        };
        static TAKER: VenueFacts = VenueFacts {
            name: "Taker",
            handle: "taker",
            records: &[(Env::Paper, "owned")],
            ..VenueFacts::NONE
        };
        let (in_tree, seeded) = ADMITTED.read().unwrap_or_else(PoisonError::into_inner)[0];
        let held = seeded.records[0].1;
        let borrowed: &'static VenueFacts = Box::leak(Box::new(VenueFacts {
            name: "Borrower",
            handle: "borrower",
            records: seeded.records,
            ..VenueFacts::NONE
        }));
        assert_eq!(
            admit(&[("borrower", borrowed)]),
            Err(format!("venue borrower: record {held} is {in_tree}'s"))
        );
        assert_eq!(admit(&[("owner", &OWN)]), Ok(()));
        assert_eq!(
            admit(&[("taker", &TAKER)]),
            Err("venue taker: record owned is owner's".to_string())
        );
    }

    /// Schwab declares no paper record, so a paper row of it is refused for
    /// good before any arm is reached, and reads unbound.
    #[tokio::test]
    async fn a_venue_without_an_env_never_binds_there() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(
            crate::config::key_record(Env::Paper, taji_schwab::venue()),
            None
        );
        let hub = crate::hub::Hub::new(Vec::new(), tokio::runtime::Handle::current());
        let refused = arms::venue_arm(
            &hub,
            taji_schwab::venue(),
            Env::Paper,
            dir.path(),
            None,
            "a-row",
            "a-hash",
            "TEST",
        )
        .await
        .err()
        .expect("paper is refused");
        assert!(
            matches!(&refused, crate::hub::plugin::BindError::Never(taji_plugin::vendor::VendorError::Config(why)) if why == "schwab has no paper"),
            "{refused:?}"
        );
        let row = crate::accounts::mint(
            dir.path(),
            None,
            crate::Brokerage::of(taji_schwab::venue()),
            false,
            "SW1EXAMPLE01",
            "",
            "schwab",
        )
        .unwrap();
        assert!(!crate::accounts::bound(
            &row,
            dir.path(),
            None,
            Some(&taji_schwab::venue::Arm)
        ));
    }
}
