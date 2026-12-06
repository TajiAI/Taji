//! What the root is told, and the gate config it derives.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::Duration;

use stadium::gate::GateConfig;
use stadium::projection::source_key;
use taji_brokerage::InstrumentClass;
use taji_brokerage::capabilities::{CapabilityMatrix, ProtectionMatrix};
use taji_brokerage::traits::{ExecutionOps, VenueReads};
use taji_plugin::vendor::venue::declaration;
use taji_secrets::UnlockedVault;
use taji_types::Venue;
use tokio::sync::broadcast;

use crate::hub::Hub;

use crate::error::TradingError;

/// Which execution arm an account is bound to. No base-url parameter exists
/// anywhere: each `(venue, env)` pair names its one endpoint in `arms.rs`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Arm {
    Sim,
    Venue { venue: Venue, env: Env },
}

pub use taji_plugin::vendor::{Env, Fee};

/// The ONE place that decides which vault record holds `venue`'s key pair
/// in `env` — for orders, bars, the calendar and `link` alike: the record the
/// venue declares for `env` ([`crate::venues::facts`]).
/// `None` is a venue with no record in this env, which is a venue with no
/// arm there either.
#[must_use]
pub fn key_record(env: Env, venue: Venue) -> Option<&'static str> {
    (crate::venues::facts(venue).records.iter())
        .find(|(declared, _)| *declared == env)
        .map(|(_, record)| *record)
}

/// The `.env` names that supply [`key_record`]'s pair where the vault holds
/// none: the venue's declared pair for paper, none for live.
#[must_use]
pub fn env_pair(env: Env, venue: Venue) -> Option<(&'static str, &'static str)> {
    (env == Env::Paper)
        .then(|| crate::venues::facts(venue).env_pair)
        .flatten()
}

/// One account brought up by the root: an [`Account`](crate::accounts::Account)
/// row as the root needs it.
#[derive(Debug, Clone)]
pub struct AccountConfig {
    /// The row's id, which is the account's name everywhere above the root.
    pub account: String,
    pub arm: Arm,
    /// The row's hash of the venue's own account number: what the arm matches
    /// the venue's listing against to learn the number, which is never stored.
    /// Empty for sim.
    pub hash: String,
    /// The row's last four, for the refusal a human reads when the credential
    /// does not reach this account. Empty for sim.
    pub tail: String,
}

#[derive(Debug, Clone)]
pub struct TradingConfig {
    /// Where the vault (`<state_dir>/secrets/vault.taji`) and the halt plane
    /// (`<state_dir>/halt`) live.
    pub state_dir: PathBuf,
    /// The app session's unlocked vault, when it holds one. `None` reads no
    /// vault record at all — there is no second way in — so a paper arm
    /// without it falls back to sim.
    pub vault: Option<Arc<UnlockedVault>>,
    /// The process's one table of logins, read only by `Hub::boot`.
    pub egress: taji_brokerage::egress::Egress,
    pub accounts: Vec<AccountConfig>,
    /// How often the reconcile driver runs a pass per account, on top of the
    /// boot pass `fold_and_reconcile` already ran.
    pub reconcile_cadence: Duration,
    /// The gate row of each source of the root's own orders that runs now:
    /// registering or signing one reboots the root, which is why this is boot
    /// config and not a mutable set. That re-seat carries the arms
    /// ([`Self::carry`]), so the rebuild reads no credential.
    pub seat_gates: Vec<SeatGate>,
    /// The previous root's hub and arms, carried by a re-seat: the vendor
    /// upstreams, their watermarks and every bound account outlive the root.
    /// `None` boots new ones.
    pub carry: Option<Carry>,
}

/// One running source's gate row: what it may place on `account`.
#[derive(Debug, Clone)]
pub struct SeatGate {
    pub source: taji_brokerage::OrderSource,
    pub account: String,
    pub gate: stadium::gate::SourceConfig,
}

/// What a re-seat carries from the root it replaces: the hub and every arm it bound.
/// Arms carry only with their hub (`venue_arm` seats on it; the sim arm marks off it).
pub struct Carry {
    pub hub: Arc<Hub>,
    pub(crate) brokers: BTreeMap<String, Arc<dyn ExecutionOps>>,
    pub(crate) venue_reads: BTreeMap<String, Arc<dyn VenueReads>>,
    pub(crate) wakes: BTreeMap<String, broadcast::Receiver<()>>,
    /// The sims behind [`Carry::sim_armed`]'s arms, for a seed to stand the
    /// venue's side of what it journals.
    #[cfg(feature = "test-support")]
    pub(crate) sims: BTreeMap<String, Arc<stadium::sim::SimBroker>>,
}

impl Carry {
    /// A hub alone — the quiet/snapshot path and tests.
    #[must_use]
    pub fn hub(hub: Arc<Hub>) -> Self {
        Self {
            hub,
            brokers: BTreeMap::new(),
            venue_reads: BTreeMap::new(),
            wakes: BTreeMap::new(),
            #[cfg(feature = "test-support")]
            sims: BTreeMap::new(),
        }
    }

    /// The accounts whose arm this carries.
    pub fn accounts(&self) -> impl Iterator<Item = &str> {
        self.brokers.keys().map(String::as_str)
    }

    /// This carry with `account` bound on the arm a probe built.
    #[must_use]
    pub fn arm(mut self, account: &str, Armed((ops, reads, wake)): Armed) -> Self {
        self.brokers.insert(account.to_string(), ops);
        self.venue_reads.insert(account.to_string(), reads);
        if let Some(wake) = wake {
            self.wakes.insert(account.to_string(), wake);
        }
        self
    }

    /// This carry less every arm on `record`'s credential, a waiting row's
    /// included: each row of `rows` whose [`Account::record`](crate::Account)
    /// is `record`, and every carried row `rows` no longer holds, which no
    /// boot over `rows` would take. A rotation or an unlink carries the rest.
    #[must_use]
    pub fn without_record(mut self, record: &str, rows: &[crate::Account]) -> Self {
        let kept = |account: &String| {
            rows.iter()
                .any(|row| row.id == *account && row.record != record)
        };
        self.brokers.retain(|account, _| kept(account));
        self.venue_reads.retain(|account, _| kept(account));
        self.wakes.retain(|account, _| kept(account));
        self
    }
}

/// The chase rows a quiesced root left, each with its order's account: what
/// the root that replaces it resumes
/// ([`TradingRoot::resume_chases`](crate::TradingRoot::resume_chases)).
#[derive(Debug, Default)]
pub struct Chased(pub(crate) Vec<(uuid::Uuid, String, crate::chase::ChaseState)>);

/// One row's arm, built and answered by [`TradingRoot::probe`](crate::TradingRoot::probe)
/// apart from any root, for [`Carry::arm`].
pub struct Armed(pub(crate) crate::arms::BoundArm);

impl std::fmt::Debug for Armed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Armed")
    }
}

impl Armed {
    /// A sim arm marking off `hub`, as a probe's answer, for a test.
    #[cfg(any(test, feature = "test-support"))]
    #[must_use]
    pub fn sim(hub: &Arc<Hub>) -> Self {
        Self::sim_declaring(hub, &[])
    }

    /// [`Self::sim`] declaring `words` on every class beside the sim's own.
    #[cfg(any(test, feature = "test-support"))]
    #[must_use]
    pub fn sim_declaring(hub: &Arc<Hub>, words: &[taji_brokerage::ConstraintWord]) -> Self {
        let marks = Arc::new(crate::hub::HubMarks::new(hub.clone()));
        let wake = marks.wakes();
        let sim = stadium::sim::SimBroker::with_marks(stadium::clock::Clock::Wall, marks);
        Self((
            Arc::new(sim.declaring(words)),
            Arc::new(NoReads),
            Some(wake),
        ))
    }

    /// A venue adapter's own `ops` and `reads`, built apart from a probe, for a live test.
    #[cfg(any(test, feature = "test-support"))]
    #[must_use]
    pub fn venue(ops: Arc<dyn ExecutionOps>, reads: Arc<dyn VenueReads>) -> Self {
        Self((ops, reads, None))
    }

    /// [`Self::sim`] at a venue that exercises whatever it is asked to, which the sim refuses.
    #[cfg(any(test, feature = "test-support"))]
    #[must_use]
    pub fn sim_exercising(hub: &Arc<Hub>) -> Self {
        let Self((ops, reads, wake)) = Self::sim(hub);
        let venue = Wrapped {
            venue: ops,
            exercises: true,
            places: None,
        };
        Self((Arc::new(venue), reads, wake))
    }

    /// [`Self::sim`] whose every POST waits for a permit of the gate it answers.
    #[cfg(any(test, feature = "test-support"))]
    #[must_use]
    pub fn sim_held(hub: &Arc<Hub>) -> (Arc<tokio::sync::Semaphore>, Self) {
        let Self((ops, reads, wake)) = Self::sim(hub);
        let gate = Arc::new(tokio::sync::Semaphore::new(0));
        let venue = Wrapped {
            venue: ops,
            exercises: false,
            places: Some(gate.clone()),
        };
        (gate, Self((Arc::new(venue), reads, wake)))
    }
}

/// A venue that forwards everything to the one it wraps but what its knobs
/// change: `exercises` accepts every `exercise`, and `places` holds each POST
/// for one permit.
#[cfg(any(test, feature = "test-support"))]
struct Wrapped {
    venue: Arc<dyn ExecutionOps>,
    exercises: bool,
    places: Option<Arc<tokio::sync::Semaphore>>,
}

#[cfg(any(test, feature = "test-support"))]
type Answering<'a, T> =
    std::pin::Pin<Box<dyn Future<Output = Result<T, taji_brokerage::BrokerageError>> + Send + 'a>>;

#[cfg(any(test, feature = "test-support"))]
impl ExecutionOps for Wrapped {
    fn broker_id(&self) -> &'static str {
        self.venue.broker_id()
    }

    fn capabilities(&self) -> CapabilityMatrix {
        self.venue.capabilities()
    }

    fn protection(&self) -> ProtectionMatrix {
        self.venue.protection()
    }

    fn expected_ref(&self, intent: &taji_brokerage::OrderIntent) -> Option<String> {
        self.venue.expected_ref(intent)
    }

    fn lists_every_placed_ref(&self) -> bool {
        self.venue.lists_every_placed_ref()
    }

    fn replaced_order_of(&self, ref_id: &str) -> Option<String> {
        self.venue.replaced_order_of(ref_id)
    }

    fn place_order(
        &self,
        token: &str,
        intent: &taji_brokerage::OrderIntent,
    ) -> Answering<'_, taji_brokerage::OrderSnapshot> {
        let place = self.venue.place_order(token, intent);
        let Some(gate) = self.places.clone() else {
            return place;
        };
        Box::pin(async move {
            gate.acquire()
                .await
                .expect("the gate is never closed")
                .forget();
            place.await
        })
    }

    fn order_status(
        &self,
        token: &str,
        order_id: &str,
    ) -> Answering<'_, taji_brokerage::OrderSnapshot> {
        self.venue.order_status(token, order_id)
    }

    fn orders_since(
        &self,
        token: &str,
        account: &str,
        since: jiff::Timestamp,
    ) -> Answering<'_, Vec<taji_brokerage::OrderSnapshot>> {
        self.venue.orders_since(token, account, since)
    }

    fn positions(
        &self,
        token: &str,
        account: &str,
    ) -> Answering<'_, Vec<taji_brokerage::InstrumentPosition>> {
        self.venue.positions(token, account)
    }

    fn cancel_order(&self, token: &str, order_id: &str) -> Answering<'_, ()> {
        self.venue.cancel_order(token, order_id)
    }

    fn supports_replace(&self, class: InstrumentClass) -> taji_brokerage::capabilities::Tri {
        self.venue.supports_replace(class)
    }

    fn replace_order(
        &self,
        token: &str,
        order_id: &str,
        req: &taji_brokerage::ReplaceRequest,
    ) -> Answering<'_, taji_brokerage::ReplaceAck> {
        self.venue.replace_order(token, order_id, req)
    }

    fn preview_order(
        &self,
        token: &str,
        intent: &taji_brokerage::OrderIntent,
    ) -> Answering<'_, taji_brokerage::OrderPreview> {
        self.venue.preview_order(token, intent)
    }

    fn exercise(&self, token: &str, ask: &taji_brokerage::ExerciseRequest) -> Answering<'_, ()> {
        if self.exercises {
            return Box::pin(async { Ok(()) });
        }
        self.venue.exercise(token, ask)
    }

    fn regroup(&self, token: &str, req: &taji_brokerage::Regroup) -> Answering<'_, Vec<String>> {
        self.venue.regroup(token, req)
    }
}

/// The sim's venue reads: it holds no money but its book.
#[cfg(any(test, feature = "test-support"))]
struct NoReads;

#[cfg(any(test, feature = "test-support"))]
impl VenueReads for NoReads {
    fn money(
        &self,
        _: &str,
    ) -> std::pin::Pin<
        Box<
            dyn Future<Output = Result<taji_brokerage::Money, taji_brokerage::BrokerageError>>
                + Send
                + '_,
        >,
    > {
        Box::pin(async {
            Err(taji_brokerage::BrokerageError::Network(
                "the sim reads no money".into(),
            ))
        })
    }

    fn clock(
        &self,
    ) -> std::pin::Pin<
        Box<
            dyn Future<
                    Output = Result<
                        Option<taji_brokerage::VenueClock>,
                        taji_brokerage::BrokerageError,
                    >,
                > + Send
                + '_,
        >,
    > {
        Box::pin(async { Ok(None) })
    }
}

// `broadcast::Receiver` is not `Clone`; a clone is a resubscribe.
impl Clone for Carry {
    fn clone(&self) -> Self {
        Self {
            hub: self.hub.clone(),
            brokers: self.brokers.clone(),
            venue_reads: self.venue_reads.clone(),
            wakes: self
                .wakes
                .iter()
                .map(|(account, wake)| (account.clone(), wake.resubscribe()))
                .collect(),
            #[cfg(feature = "test-support")]
            sims: self.sims.clone(),
        }
    }
}

impl std::fmt::Debug for Carry {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Carry")
            .field("accounts", &self.brokers.keys().collect::<Vec<_>>())
            .finish_non_exhaustive()
    }
}

impl TradingConfig {
    pub(crate) fn halt_dir(&self) -> PathBuf {
        self.state_dir.join("halt")
    }

    /// Where `account`'s durable journal lives, beside the halt plane. Per
    /// ACCOUNT because a journal stream IS an account: two accounts sharing one
    /// file would replay each other's ledger.
    pub(crate) fn journal_path(&self, account: &str) -> PathBuf {
        self.state_dir
            .join("journal")
            .join(format!("{account}.jsonl"))
    }

    /// Seats alone have rows: human, agent and Taji's exit orders pass
    /// the gate's validation only. A running seat's row is
    /// the gate its plugin wrote; a seat whose account this root did
    /// not bring up writes no row and therefore places nothing.
    pub fn gate_config(&self) -> Result<GateConfig, TradingError> {
        if self.accounts.is_empty() {
            return Err(TradingError::Config(
                "no accounts declared; a root that brings up nothing has no gate to configure"
                    .into(),
            ));
        }
        let mut sources = BTreeMap::new();
        for row in &self.seat_gates {
            // Halts are for seats: a row under any other source would
            // gate, and could kill, a person's own orders.
            if !matches!(row.source, taji_brokerage::OrderSource::Seat(_)) {
                log::warn!(
                    "gate: a gate row under {:?} is not a seat's; dropped",
                    row.source
                );
                continue;
            }
            if self.accounts.iter().any(|a| a.account == row.account) {
                sources.insert(source_key(&row.source), row.gate.clone());
            }
        }
        Ok(GateConfig { sources })
    }
}

/// The venue's own commission for this class, or `None` for a figure its
/// published schedule does not state as ONE number — an unmeasured fee ranks
/// after every measured one. A schedule tiered by monthly volume stands at
/// its entry tier: the tier a user has earned is not a fact Taji holds.
///
/// Every figure is the venue's declared fee ([`crate::venues::facts`]),
/// transcribed from the vendor page named in `plugins/<venue>/README.md`'s
/// `## Fees` table; each row's `as_of` is the day it was fetched. Regulatory,
/// exchange and clearing pass-through is not commission and is not there;
/// neither are data subscriptions, which are not per-order cost.
#[must_use]
pub fn venue_fee(venue: Venue, class: InstrumentClass) -> Option<Fee> {
    (crate::venues::facts(venue).fee)(class)
}

/// One venue's whole declaration, class by class — the coverage map's
/// execution half (`taji::wire::coverage`).
pub struct VenueDeclaration {
    pub capabilities: CapabilityMatrix,
    pub protection: ProtectionMatrix,
}

/// Every adapter's declaration for `venue`, merged: the same
/// `capabilities()`/`protection()` an arm's `capability` node reads
/// ([`crate::arms::Declared`]), but folded over every adapter the venue has
/// rather than the one this device bound, so an UNLINKED venue answers too. A
/// class nobody declares stays the all-false / `Unverified` default.
///
/// Here beside [`key_record`] rather than in a module of its own: this is
/// per-venue configuration a caller reads, and the root's upward surface is
/// exactly three exposures plus construction input
/// (`tests/dependency_audit.rs`). Nothing here constructs a client or reaches a
/// venue (declared, never probed).
#[must_use]
pub fn venue_declaration(venue: Venue) -> VenueDeclaration {
    let (capabilities, protection) = declaration(crate::venues::facts(venue));
    VenueDeclaration {
        capabilities,
        protection,
    }
}

/// The in-process sim's declaration: what the sim row routes by, since it has
/// no venue to declare for it.
#[must_use]
pub fn sim_declaration() -> VenueDeclaration {
    use taji_brokerage::ExecutionOps as _;
    let sim = stadium::sim::SimBroker::new();
    VenueDeclaration {
        capabilities: sim.capabilities(),
        protection: sim.protection(),
    }
}

/// Set, every `Arm::Sim` row this process boots prices nothing; only a test
/// binary sets it ([`unprice_sims`]).
pub(crate) static UNPRICED_SIMS: AtomicBool = AtomicBool::new(false);

/// Every `Arm::Sim` row this process boots from now on prices nothing: a
/// Market fills at its `ref_price`, at the placing instant. For a test binary
/// whose sources cannot be fresh and in session at every hour.
#[cfg(feature = "test-support")]
pub fn unprice_sims() {
    UNPRICED_SIMS.store(true, std::sync::atomic::Ordering::Relaxed);
}

#[cfg(test)]
mod tests {
    use rust_decimal::Decimal;
    use taji_brokerage::capabilities::NativeBracket;

    use super::*;

    #[test]
    fn a_gate_row_gates_only_a_seat() {
        use stadium::gate::SourceConfig;
        use taji_brokerage::OrderSource;
        let gate = SourceConfig {
            kill: true,
            max_intents_per_minute: 30,
            notional_cap: Decimal::new(1_000, 0),
            allow: Vec::new(),
            position_limits: BTreeMap::new(),
            max_contracts: Decimal::ONE,
            max_future_contracts: Decimal::ONE,
            max_ref_price_age_ms: 5_000,
            capped_only: false,
            hours: None,
        };
        let row = |source: OrderSource| SeatGate {
            source,
            account: "taji_sim".to_string(),
            gate: gate.clone(),
        };
        let config = TradingConfig {
            carry: None,
            state_dir: PathBuf::new(),
            vault: None,
            egress: taji_brokerage::egress::Egress::new(),
            accounts: vec![AccountConfig {
                account: "taji_sim".to_string(),
                arm: Arm::Sim,
                hash: String::new(),
                tail: String::new(),
            }],
            reconcile_cadence: Duration::from_secs(3600),
            seat_gates: vec![
                row(OrderSource::Human),
                row(OrderSource::Agent("agent".into())),
                row(OrderSource::Seat("desk/breakout".into())),
            ],
        };
        let sources = config.gate_config().expect("a gate").sources;
        assert_eq!(
            sources.keys().cloned().collect::<Vec<_>>(),
            [source_key(&OrderSource::Seat("desk/breakout".into()))]
        );
    }

    /// A venue's declaration is every constructed adapter's, not the bound
    /// one's: the TradeStation row states options and futures beside equities,
    /// and no credential was read to say so.
    #[test]
    fn a_venue_declares_what_all_its_adapters_route() {
        let ts = venue_declaration(taji_tradestation::venue());
        assert!(ts.capabilities.get(InstrumentClass::Equity).trade);
        assert!(ts.capabilities.get(InstrumentClass::Future).trade);
        assert!(ts.capabilities.get(InstrumentClass::Option).multi_leg);
        assert!(!ts.capabilities.get(InstrumentClass::Crypto).trade);
        assert_eq!(
            ts.protection.get(InstrumentClass::Option).native_bracket,
            NativeBracket::BracketNative
        );
        assert_eq!(
            ts.protection.get(InstrumentClass::Future).native_bracket,
            NativeBracket::BracketNative
        );

        // The Agentic credential trades and serves bars, and pairs its exits on a held position.
        let agentic = venue_declaration(taji_robinhood::venue());
        assert!(agentic.capabilities.get(InstrumentClass::Equity).trade);
        assert!(agentic.capabilities.get(InstrumentClass::Equity).data);
        assert_eq!(
            agentic
                .protection
                .get(InstrumentClass::Equity)
                .native_bracket,
            NativeBracket::PairOnPosition
        );
        assert_eq!(
            agentic
                .protection
                .get(InstrumentClass::Option)
                .native_bracket,
            NativeBracket::None
        );
    }

    /// The equity cell is the equity adapter's own: a bracket on an entry and
    /// a resting stop, measured on SIM.
    #[test]
    fn tradestation_equity_declares_the_measured_bracket() {
        let equity = *venue_declaration(taji_tradestation::venue())
            .protection
            .get(InstrumentClass::Equity);
        assert_eq!(equity.native_bracket, NativeBracket::BracketNative);
        assert_eq!(equity.bracket_depth, Some(1));
        assert!(equity.oco);
    }

    /// The coverage map's `paper`/`live` columns are this: which env this build
    /// holds a credential record for.
    #[test]
    fn the_envs_are_the_records_this_build_holds() {
        for (venue, paper, live) in [
            (taji_alpaca::venue(), true, true),
            (taji_tradestation::venue(), true, true),
            (taji_robinhood::venue(), false, true),
            (taji_ibkr::venue(), true, true),
            (taji_tradovate::venue(), true, true),
        ] {
            assert_eq!(key_record(Env::Paper, venue).is_some(), paper, "{venue:?}");
            assert_eq!(key_record(Env::Live, venue).is_some(), live, "{venue:?}");
        }
    }
}
