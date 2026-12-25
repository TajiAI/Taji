//! What the root is told, and the gate config it derives.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::Duration;

use rust_decimal::Decimal;
use stadium::gate::{GateConfig, position_limit_key};
use stadium::projection::source_key;
use taji_brokerage::InstrumentClass;
use taji_brokerage::capabilities::{CapabilityMatrix, ProtectionMatrix};
use taji_brokerage::traits::{ExecutionOps, VenueReads};
use taji_plugin::vendor::Levy;
use taji_plugin::vendor::venue::declaration;
use taji_secrets::UnlockedVault;
use taji_types::Venue;
use tokio::sync::broadcast;

use crate::hub::Hub;

use crate::error::{RowsError, TradingError};

/// Which execution arm an account is bound to. No base-url parameter exists
/// anywhere: each `(venue, env)` pair names its one endpoint in `arms.rs`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Arm {
    Sim,
    Venue { venue: Venue, env: Env },
}

pub use crate::exits::Watch;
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
    /// The gate rows a root boots with, its caller's at every build: no file
    /// beside the root names a row. [`crate::TradingRoot::set_rows`] changes
    /// them on a running root alone. Registering or signing a seat reboots the
    /// root, and that re-seat carries the arms ([`Self::carry`]), so the
    /// rebuild reads no credential.
    pub seat_gates: Vec<SeatGate>,
    /// `(seat, holder, reason)`: holds the root latches as it assembles, after
    /// `holds.json`'s, so a hold `holds.json` lost or never showed is held
    /// still. The kernel's strategies registry states them from the vault.
    pub signed_holds: Vec<(String, stadium::halt::Holder, String)>,
    /// The previous root's hub and arms, carried by a re-seat: the vendor
    /// upstreams, their watermarks and every bound account outlive the root.
    /// `None` boots new ones.
    pub carry: Option<Carry>,
}

/// How far out a row's expiry may stand: a live strategy is armed again at
/// least this often.
pub const LIVE_ROW_DAYS: i64 = 30;

/// One running source's gate row: what it may place on `account`.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SeatGate {
    pub source: taji_brokerage::OrderSource,
    pub account: String,
    pub gate: stadium::gate::SourceConfig,
}

impl SeatGate {
    /// Whether this row may be in force on an account on `arm` at `now`. Every
    /// row lists the underlyings it trades (the instrument rule): it is
    /// `capped_only` with a position limit on its account, so rule 5 refuses
    /// any other underlying, opening or closing. Every allow entry and limit
    /// is on its account: every actor holds the row, so one naming another
    /// account would trade there judged on this arm. Its expiry, when it has one,
    /// is at most [`LIVE_ROW_DAYS`] out; one already past is kept, for rule 1
    /// to refuse. A row on a live account also has positive caps
    /// ([`GateConfig::validate_live_caps`]), hours and an expiry; passing here,
    /// it is still not put in force, by `gate_rows`, for now.
    ///
    /// # Errors
    /// `Config` naming the row and the first bound it fails.
    pub fn bounds(&self, arm: &Arm, now: jiff::Timestamp) -> Result<(), TradingError> {
        self.bounds_on(Some(arm), now).map_err(TradingError::Config)
    }

    /// [`Self::bounds`] on `arm`; with none, as for an account the root does
    /// not bring up, every bound but a live row's.
    pub(crate) fn bounds_on(&self, arm: Option<&Arm>, now: jiff::Timestamp) -> Result<(), String> {
        let key = source_key(&self.source);
        let refused = |why: String| Err(format!("{key} on {}: {why}", self.account));
        let gate = &self.gate;
        let on_account = position_limit_key(&self.account, "");
        if !gate.capped_only || !lists_on(gate, &self.account) {
            return refused(format!(
                "lists no underlying: a row is capped_only with a position limit on {}",
                self.account
            ));
        }
        // Allow entries split from the right, as the gate's own option check
        // does, so an account id holding a slash is still one account.
        let elsewhere = (gate.allow.iter())
            .find(|entry| (entry.rsplit_once('/')).is_none_or(|(on, _)| on != self.account))
            .or_else(|| {
                (gate.position_limits.keys()).find(|limit| !limit.starts_with(&on_account))
            });
        if let Some(other) = elsewhere {
            return refused(format!(
                "{other} is not on {}: a row trades its own account alone",
                self.account
            ));
        }
        let latest = now + jiff::SignedDuration::from_hours(24 * LIVE_ROW_DAYS);
        if let Some(expires) = gate.expires
            && expires > latest
        {
            return refused(format!(
                "expires {expires}, more than {LIVE_ROW_DAYS} days out"
            ));
        }
        if matches!(arm, Some(Arm::Venue { env: Env::Live, .. })) {
            let row = GateConfig {
                sources: BTreeMap::from([(key.clone(), gate.clone())]),
            };
            if let Err(e) = row.validate_live_caps() {
                return refused(e.to_string());
            }
            if gate.hours.is_none() {
                return refused("a live row names no hours".into());
            }
            if gate.expires.is_none() {
                return refused("a live row names no expiry".into());
            }
        }
        Ok(())
    }
}

/// Whether `gate` lists an underlying on `account`: the account a row in
/// force trades, [`SeatGate::bounds`] holding every limit to its own.
pub(crate) fn lists_on(gate: &stadium::gate::SourceConfig, account: &str) -> bool {
    let on_account = position_limit_key(account, "");
    (gate.position_limits.keys()).any(|limit| limit.starts_with(&on_account))
}

/// What a re-seat carries from the root it replaces: the hub and every arm it bound.
/// Arms carry only with their hub (`venue_arm` seats on it; the sim arm marks off it).
pub struct Carry {
    pub hub: Arc<Hub>,
    pub(crate) brokers: BTreeMap<String, Arc<dyn ExecutionOps>>,
    pub(crate) venue_reads: BTreeMap<String, Arc<dyn VenueReads>>,
    pub(crate) wakes: BTreeMap<String, broadcast::Receiver<()>>,
    /// Where each root's exits leave what they watch to the next one's: a hub
    /// booted anew in a running Taji is handed the last one's.
    pub watch: Watch,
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
            watch: Watch::default(),
            #[cfg(feature = "test-support")]
            sims: BTreeMap::new(),
        }
    }

    /// This carry with each POST on `account` waiting for a permit of `places`,
    /// and each cancel's answer, the cancel taken, for one of `cancels`.
    #[cfg(feature = "test-support")]
    #[must_use]
    pub fn held(
        mut self,
        account: &str,
        places: &Arc<tokio::sync::Semaphore>,
        cancels: &Arc<tokio::sync::Semaphore>,
    ) -> Self {
        let venue = self.brokers.remove(account).expect("a carried arm");
        let held = Wrapped {
            venue,
            exercises: false,
            places: Some(places.clone()),
            cancels: Some(cancels.clone()),
        };
        self.brokers.insert(account.to_string(), Arc::new(held));
        self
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

/// Why [`TradingRoot::probe`](crate::TradingRoot::probe) brought no arm up,
/// and whether a later probe could.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProbeFailed {
    pub why: String,
    pub retry: bool,
}

impl std::fmt::Display for ProbeFailed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.why)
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
            cancels: None,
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
            cancels: None,
        };
        (gate, Self((Arc::new(venue), reads, wake)))
    }
}

/// A venue that forwards everything to the one it wraps but what its knobs
/// change: `exercises` accepts every `exercise`, `places` holds each POST for
/// one permit, and `cancels` each cancel's answer, the cancel taken.
#[cfg(any(test, feature = "test-support"))]
struct Wrapped {
    venue: Arc<dyn ExecutionOps>,
    exercises: bool,
    places: Option<Arc<tokio::sync::Semaphore>>,
    cancels: Option<Arc<tokio::sync::Semaphore>>,
}

#[cfg(any(test, feature = "test-support"))]
type Answering<'a, T> =
    std::pin::Pin<Box<dyn Future<Output = Result<T, taji_brokerage::BrokerageError>> + Send + 'a>>;

#[cfg(any(test, feature = "test-support"))]
impl ExecutionOps for Wrapped {
    fn broker_id(&self) -> &'static str {
        self.venue.broker_id()
    }

    fn write_wait(&self) -> std::time::Duration {
        // A test holds these calls: only a hang ends one.
        match self.cancels {
            Some(_) => taji_types::testing::HANG,
            None => self.venue.write_wait(),
        }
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
        let cancel = self.venue.cancel_order(token, order_id);
        let Some(gate) = self.cancels.clone() else {
            return cancel;
        };
        Box::pin(async move {
            cancel.await?;
            gate.acquire()
                .await
                .expect("the gate is never closed")
                .forget();
            Ok(())
        })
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
            watch: self.watch.clone(),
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

    /// [`gate_rows`] over `rows` on this config's accounts the root brings
    /// `up`, each judged on its account's own arm at `now`, as
    /// [`crate::TradingRoot::set_rows`] judges them: a row never in force is
    /// dropped with a warning, and places nothing.
    pub fn gate_config(
        &self,
        rows: &[SeatGate],
        up: impl Fn(&str) -> bool,
        now: jiff::Timestamp,
    ) -> Result<GateConfig, TradingError> {
        if self.accounts.is_empty() {
            return Err(TradingError::Config(
                "no accounts declared; a root that brings up nothing has no gate to configure"
                    .into(),
            ));
        }
        let arm = |account: &str| {
            (self.accounts.iter())
                .find(|a| a.account == account && up(account))
                .map(|a| a.arm)
        };
        let (gate, refused) = gate_rows(rows, arm, now);
        for why in refused {
            log::warn!("gate: {why}; dropped");
        }
        Ok(gate)
    }
}

/// The gate over the rows of `rows` in force at `now`, and why each seat row
/// is not. Seats alone have rows: human, agent and Taji's exit orders pass the
/// gate's validation only. A running seat's row is the gate its plugin wrote.
/// A row failing [`SeatGate::bounds`] on its account's arm, or naming a key
/// another row puts on another account, is never in force: one key trades one
/// account. Nor, yet, is any row on a live account. A row on an account `arm`
/// does not answer is judged on every bound but a live row's and takes its key,
/// but writes no row and therefore places nothing.
pub(crate) fn gate_rows(
    rows: &[SeatGate],
    arm: impl Fn(&str) -> Option<Arm>,
    now: jiff::Timestamp,
) -> (GateConfig, Vec<RowsError>) {
    let mut sources = BTreeMap::new();
    let mut accounts: BTreeMap<String, &str> = BTreeMap::new();
    let mut refused = Vec::new();
    for row in rows {
        // Halts are for seats: a row under any other source would
        // gate, and could kill, a person's own orders.
        if !matches!(row.source, taji_brokerage::OrderSource::Seat(_)) {
            log::warn!(
                "gate: a gate row under {:?} is not a seat's; dropped",
                row.source
            );
            continue;
        }
        let arm = arm(&row.account);
        if let Err(why) = row.bounds_on(arm.as_ref(), now) {
            refused.push(RowsError::Bounds(why));
            continue;
        }
        let key = source_key(&row.source);
        if matches!(arm, Some(Arm::Venue { env: Env::Live, .. })) {
            refused.push(RowsError::Live {
                key,
                account: row.account.clone(),
            });
            continue;
        }
        if let Some(other) = accounts.get(&key)
            && *other != row.account
        {
            refused.push(RowsError::Bounds(format!(
                "{key} on {}: already on {other}, and one source trades one account",
                row.account
            )));
            continue;
        }
        accounts.insert(key.clone(), &row.account);
        if arm.is_some() {
            sources.insert(key, row.gate.clone());
        }
    }
    (GateConfig { sources }, refused)
}

/// The venue's own commission for this class, or `None` for a figure its
/// published schedule does not state as ONE number — an unmeasured fee ranks
/// after every measured one. A schedule tiered by monthly volume stands at
/// its entry tier: the tier a user has earned is not a fact Taji holds.
///
/// Every figure is the venue's declared fee ([`crate::venues::facts`]),
/// transcribed from the vendor page named in `plugins/<venue>/README.md`'s
/// `## Fees` table; each row's `as_of` is the day it was fetched. Regulatory,
/// exchange and clearing pass-through is not commission and is not there (the
/// levies a venue declares are [`levy`]); neither are data subscriptions, which are
/// not per-order cost.
#[must_use]
pub fn venue_fee(venue: Venue, class: InstrumentClass) -> Option<Fee> {
    (crate::venues::facts(venue).fee)(class)
}

/// `levy`'s dollars per million of covered-sale proceeds, each row from the ET
/// session date it took effect, oldest first; a date before the first row
/// charges nothing.
const fn rates(levy: Levy) -> &'static [(jiff::civil::Date, Decimal)] {
    match levy {
        Levy::Sec31 => SEC31,
    }
}

/// FY2026: $20.60 from 2026-04-04 (sec.gov/rules-regulations/fee-rate-advisories/2026-2,
/// issued 2026-02-27; the advisory states $0.00 through 2026-04-03). It holds
/// until 60 days after the FY2027 appropriation: add the next advisory's row.
const SEC31: &[(jiff::civil::Date, Decimal)] = &[(
    jiff::civil::date(2026, 4, 4),
    Decimal::from_parts(2060, 0, 0, false, 2),
)];

/// `levy` on a sale of `proceeds` dollars traded at `at`, at the rate of its ET
/// session date, to the cent, half away from zero; `None` where this machine's
/// zone table has no New York.
#[must_use]
pub fn levy(levy: Levy, proceeds: Decimal, at: jiff::Timestamp) -> Option<Decimal> {
    let on = at.in_tz("America/New_York").ok()?.date();
    let per_million = rates(levy)
        .iter()
        .take_while(|(from, _)| *from <= on)
        .last()
        .map_or(Decimal::ZERO, |(_, rate)| *rate);
    Some(
        (proceeds * per_million / Decimal::from(1_000_000))
            .round_dp_with_strategy(2, rust_decimal::RoundingStrategy::MidpointAwayFromZero),
    )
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

    use stadium::gate::{SourceConfig, allow_entry, position_limit_key};
    use stadium::hours::Hours;
    use taji_brokerage::OrderSource;

    /// 2026-04-04T02:00Z is 22:00 ET on 2026-04-03, the last day of the $0.00
    /// rate: a sale then owes nothing though its UTC date is the new rate's.
    #[test]
    fn a_levy_takes_the_rate_of_the_et_session_date() {
        let proceeds = Decimal::from(1_000_000);
        let at = |t: &str| t.parse::<jiff::Timestamp>().unwrap();
        assert_eq!(
            levy(Levy::Sec31, proceeds, at("2026-04-04T02:00:00Z")),
            Some(Decimal::ZERO)
        );
        assert_eq!(
            levy(Levy::Sec31, proceeds, at("2026-04-04T14:00:00Z")),
            Some(Decimal::new(2060, 2))
        );
    }

    const SIM: &str = "taji_sim";
    const LIVE: &str = "live_xxxx";

    /// The instant every bound here is judged at.
    fn now() -> jiff::Timestamp {
        "2026-07-06T14:30:00Z".parse().unwrap()
    }

    fn live() -> Arm {
        Arm::Venue {
            venue: taji_alpaca::venue(),
            env: Env::Live,
        }
    }

    /// `desk/breakout`'s row on `account` listing F, its caps positive, with
    /// hours and an expiry a day out: in force on any arm.
    fn listed(account: &str) -> SeatGate {
        SeatGate {
            source: OrderSource::Seat("desk/breakout".into()),
            account: account.to_string(),
            gate: SourceConfig {
                kill: false,
                expires: Some(now() + jiff::SignedDuration::from_hours(24)),
                max_intents_per_minute: 30,
                notional_cap: Decimal::new(1_000, 0),
                allow: vec![allow_entry(account, InstrumentClass::Equity)],
                position_limits: [(position_limit_key(account, "F"), Decimal::TEN)].into(),
                max_contracts: Decimal::ONE,
                max_future_contracts: Decimal::ONE,
                max_ref_price_age_ms: 5_000,
                capped_only: true,
                hours: Some(Hours::Rth),
            },
        }
    }

    /// A config bringing up `accounts`, each on its arm.
    fn config_on(accounts: &[(&str, Arm)]) -> TradingConfig {
        TradingConfig {
            carry: None,
            state_dir: PathBuf::new(),
            vault: None,
            egress: taji_brokerage::egress::Egress::new(),
            accounts: (accounts.iter())
                .map(|(account, arm)| AccountConfig {
                    account: account.to_string(),
                    arm: *arm,
                    hash: String::new(),
                    tail: String::new(),
                })
                .collect(),
            reconcile_cadence: Duration::from_secs(3600),
            seat_gates: Vec::new(),
            signed_holds: Vec::new(),
        }
    }

    /// A row with no position limit on its own account lists no underlying, and
    /// without `capped_only` rule 5 lets an unlisted one through uncapped, so
    /// nothing would bound what it trades. Every actor holds every row, keyed by
    /// its source alone, so an allow entry or a limit on another account would
    /// trade that account judged on this one's arm.
    #[test]
    fn bounds_refuses_a_row_by_the_bound_it_fails() {
        fn expires(days: i64, secs: i64) -> Option<jiff::Timestamp> {
            Some(
                now()
                    + jiff::SignedDuration::from_hours(24 * days)
                    + jiff::SignedDuration::from_secs(secs),
            )
        }
        const UNLISTED: Option<&str> = Some("lists no underlying");
        const ELSEWHERE: Option<&str> = Some("is not on taji_sim");
        type Change = fn(&mut SourceConfig);
        let rows: [(&str, &str, Arm, Change, Option<&str>); 16] = [
            ("a sim row", SIM, Arm::Sim, |_| {}, None),
            ("a live row", LIVE, live(), |_| {}, None),
            (
                "a sim row with no hours or expiry",
                SIM,
                Arm::Sim,
                |g| (g.hours, g.expires) = (None, None),
                None,
            ),
            (
                "no limit",
                SIM,
                Arm::Sim,
                |g| g.position_limits.clear(),
                UNLISTED,
            ),
            (
                "a limit on another account alone",
                SIM,
                Arm::Sim,
                |g| g.position_limits = listed(LIVE).gate.position_limits,
                UNLISTED,
            ),
            (
                "not capped_only",
                SIM,
                Arm::Sim,
                |g| g.capped_only = false,
                UNLISTED,
            ),
            (
                "not capped_only, on a live arm",
                SIM,
                live(),
                |g| g.capped_only = false,
                UNLISTED,
            ),
            (
                "an allow entry on another account",
                SIM,
                Arm::Sim,
                |g| g.allow.push(allow_entry(LIVE, InstrumentClass::Equity)),
                ELSEWHERE,
            ),
            (
                "a limit on another account too",
                SIM,
                Arm::Sim,
                |g| g.position_limits.extend(listed(LIVE).gate.position_limits),
                ELSEWHERE,
            ),
            (
                "a live row with no hours",
                LIVE,
                live(),
                |g| g.hours = None,
                Some("a live row names no hours"),
            ),
            (
                "a live row with no expiry",
                LIVE,
                live(),
                |g| g.expires = None,
                Some("a live row names no expiry"),
            ),
            (
                "30 days out",
                LIVE,
                live(),
                |g| g.expires = expires(LIVE_ROW_DAYS, 0),
                None,
            ),
            (
                "a second past 30 days",
                LIVE,
                live(),
                |g| g.expires = expires(LIVE_ROW_DAYS, 1),
                Some("more than 30 days out"),
            ),
            // Kept, for rule 1 to refuse and the expiry to cancel its entries.
            (
                "expired",
                LIVE,
                live(),
                |g| g.expires = expires(0, -1),
                None,
            ),
            (
                "a live row with no notional",
                LIVE,
                live(),
                |g| g.notional_cap = Decimal::ZERO,
                Some("notional_cap must be > 0"),
            ),
            (
                "a live row with no contracts",
                LIVE,
                live(),
                |g| g.max_contracts = Decimal::ZERO,
                Some("max_contracts must be > 0"),
            ),
        ];
        for (case, account, arm, change, refused) in rows {
            let mut row = listed(account);
            change(&mut row.gate);
            let judged = row.bounds(&arm, now()).map_err(|e| e.to_string());
            match refused {
                None => assert_eq!(judged, Ok(()), "{case}"),
                Some(why) => assert!(
                    judged.as_ref().is_err_and(|e| e.contains(why)),
                    "{case}: {judged:?}"
                ),
            }
        }
    }

    /// The gate keys a row by its source alone, so a second account's row for
    /// one key would replace the first's on every account.
    #[test]
    fn the_gate_holds_a_seats_row_alone_in_bounds_and_on_one_account() {
        const OTHER: &str = "other_sim";
        let config = config_on(&[(SIM, Arm::Sim), (OTHER, Arm::Sim), (LIVE, live())]);
        let seat = OrderSource::Seat("desk/breakout".into());
        let killed = |source: OrderSource| SeatGate {
            source,
            account: SIM.to_string(),
            gate: SourceConfig {
                kill: true,
                ..listed(SIM).gate
            },
        };
        let unexpiring = |account: &str| {
            let mut row = listed(account);
            row.gate.expires = None;
            row
        };
        let mut both = unexpiring(SIM);
        (both.gate.allow).push(allow_entry(LIVE, InstrumentClass::Equity));
        (both.gate.position_limits).extend(listed(LIVE).gate.position_limits);
        for (case, rows, held) in [
            (
                "a person's, an agent's and a seat's",
                vec![
                    killed(OrderSource::Human),
                    killed(OrderSource::Agent("agent".into())),
                    killed(seat.clone()),
                ],
                Some(SIM),
            ),
            ("one naming a live account too", vec![both], None),
            ("a sim row with no expiry", vec![unexpiring(SIM)], Some(SIM)),
            ("a live row", vec![listed(LIVE)], None),
            (
                "one key on two accounts",
                vec![listed(SIM), listed(OTHER)],
                Some(SIM),
            ),
            (
                "one account named twice",
                vec![listed(SIM), listed(SIM)],
                Some(SIM),
            ),
        ] {
            let sources = (config.gate_config(&rows, |_| true, now()))
                .expect("a gate")
                .sources;
            let held: Vec<_> = (held.into_iter())
                .map(|on| (source_key(&seat), listed(on).gate.position_limits))
                .collect();
            let got: Vec<_> = (sources.into_iter())
                .map(|(key, row)| (key, row.position_limits))
                .collect();
            assert_eq!(got, held, "{case}");
        }
    }

    /// No row on a live account is in force yet, whatever it bounds, and one
    /// failing a live row's bounds is refused for that; the same row on a sim is
    /// in force.
    #[test]
    fn a_row_on_a_live_account_is_not_in_force() {
        let (gate, refused) = gate_rows(&[listed(LIVE)], |_| Some(live()), now());
        assert!(gate.sources.is_empty());
        assert!(
            matches!(refused.as_slice(), [RowsError::Live { account, .. }] if account == LIVE),
            "{refused:?}"
        );
        let mut unexpiring = listed(LIVE);
        unexpiring.gate.expires = None;
        let (gate, refused) = gate_rows(&[unexpiring], |_| Some(live()), now());
        assert!(gate.sources.is_empty());
        assert!(
            matches!(refused.as_slice(), [RowsError::Bounds(why)] if why.contains("names no expiry")),
            "{refused:?}"
        );
        let (gate, refused) = gate_rows(&[listed(SIM)], |_| Some(Arm::Sim), now());
        assert_eq!(gate.sources.len(), 1);
        assert!(refused.is_empty());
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
        // The equity cell is the equity adapter's own: a bracket on an entry and
        // a resting stop, measured on SIM.
        let equity = *ts.protection.get(InstrumentClass::Equity);
        assert_eq!(equity.native_bracket, NativeBracket::BracketNative);
        assert_eq!(equity.bracket_depth, Some(1));
        assert!(equity.oco);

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
