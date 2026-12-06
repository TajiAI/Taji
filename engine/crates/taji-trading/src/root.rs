//! Block 1: the composition root.
//!
//! The funnel this wires into is the substrate's and every step of it is
//! harvested, not reimplemented: `StadiumHandle::submit` -> the per-account
//! actor mailbox -> admission halt -> replay guard -> `RiskGate::evaluate` ->
//! journal `IntentReceived` (intent-before-wire) -> pre-dispatch halt re-check
//! -> `ops.place_order` -> `expected_ref` echo assert -> journal `OrderAcked`;
//! the refresh pass that answer triggers books the fills. The root's whole job
//! is to construct the pieces and hand them over in the one order
//! `fold_and_reconcile` + `spawn_actors` enforce.

use crate::Word;
use std::collections::{BTreeMap, HashSet};
use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::Arc;

use rust_decimal::Decimal;
use stadium::actor::{AccountSignals, Filed, StadiumHandle, reused};
use stadium::boot::{
    AccountBindings, AccountSources, fold_and_reconcile, halt_confirmed, lift_cleared, spawn_actors,
};
use stadium::clock::Clock;
use stadium::discrepancy::SplitRatio;
use stadium::gate::RiskGate;
use stadium::halt::{HaltController, HaltRecord, HaltScope, HaltTaxonomy};
use stadium::journal::Journal;
use stadium::projection::source_key;
use stadium::reconcile::{PassFindings, SplitSource, reconcile_pass};
use stadium::reconcile_ops::ReconcileOps;
use stadium::settlement::{SettlementOutcome, SettlementSession, settlement_pass};
use taji_brokerage::execution::{LegRole, OrderSnapshot};
use taji_brokerage::intent::Instrument;
use taji_brokerage::intent::OrderIntent;
use taji_brokerage::intent::OrderSource;
use taji_brokerage::intent::Side;
use taji_brokerage::traits::{ExecutionOps, VenueReads};
use taji_brokerage::{
    AssetCapability, BrokerageError, CapabilityMatrix, ExerciseRequest, Holder, InstrumentClass,
    OrderKind, OrderPreview, Regroup, Subject,
};
use tokio::sync::{Notify, broadcast};
use tokio::task::AbortHandle;

use crate::arms;
use crate::config::{Arm, Carry, TradingConfig};
use crate::error::{TradingError, core};
use crate::exits::Exits;
use crate::hub::plugin::BindError;
use crate::hub::{Hub, HubMarks};
use crate::journal::{JournalAppend, NotifyingJournal};
use crate::marks::Marks;
use crate::read_model::{ReadModel, VenueHeld, VenuePosition};
use taji_plugin::vendor::VendorError;

/// The per-call session token the `ExecutionOps` surface carries. Every arm
/// authenticates through its own construction and ignores it.
const SESSION_TOKEN: &str = "taji";

/// Taji's composition root for the order path.
///
/// Reaches upward through one [`StadiumHandle`] per account, the read model's
/// query interface and the journal-append notification. The
/// journal, the brokers, the gate, the halt controller and the reconcile driver
/// are held privately and are not reachable from above.
pub struct TradingRoot {
    handles: BTreeMap<String, StadiumHandle>,
    /// Which arm each account came up on — the word the chip draws, and nothing
    /// more.
    arms: BTreeMap<String, Arm>,
    /// What each account's adapter declared, taken from the bound broker at
    /// boot. It answers, above the root, what a venue can do.
    declared: BTreeMap<String, arms::Declared>,
    /// The bound brokers, by ACCOUNT. Retained for the acts that have no intent
    /// behind them: cancelling a venue order that cannot adopt, a preview, an
    /// exercise. Crate-private, and the dependency audit keeps it so.
    brokers: BTreeMap<String, Arc<dyn ExecutionOps>>,
    /// Each venue account's read handle, for the point value an order on a
    /// contract the reconcile pass has not yet priced asks for at once.
    venue_reads: BTreeMap<String, Arc<dyn VenueReads>>,
    /// A receiver on each arm's wake, held for [`Self::carry`]: the venue's
    /// push task ends when its last receiver drops, so the next root's carried
    /// one keeps the socket up and no second one is dialed.
    wakes: BTreeMap<String, broadcast::Receiver<()>>,
    read_model: Arc<ReadModel>,
    /// One vendor upstream per (provider, symbol, timeframe), fanned out to
    /// every consumer. Built here because this is where the vault's records
    /// are read, and held here because a new root is a new set of clients.
    hub: Arc<Hub>,
    /// Every order Taji works itself, across every account.
    exits: Arc<Exits>,
    /// The book's display price per held non-option symbol.
    marks: Arc<Marks>,
    journal: Arc<NotifyingJournal>,
    /// The halt plane the actors admit through, which an exercise, sent
    /// around them, asks itself.
    halt: Arc<HaltController<NotifyingJournal>>,
    /// Where the per-account files the tree owns live — the plans a relaunch
    /// resumes ([`Self::plans_dir`]) beside the journal and the halt plane.
    state_dir: std::path::PathBuf,
    /// The ADVISORY gate: a second `RiskGate` over the SAME `GateConfig` the
    /// actors were spawned with. `spawn_actors` builds each actor's own gate
    /// internally, so there is no instance to share -- but `RiskGate::evaluate`
    /// is pure in the config, so one config is one set of rules.
    advisory_gate: RiskGate,
    clock: Clock,
    /// Each account's actor signals: an adopt notifies `refresh` so the pass
    /// runs now and the seat halt the break latched lifts at once.
    signals: BTreeMap<String, AccountSignals>,
    /// Serializes adoption's journal read and append, so two acts on one venue
    /// row mint one intent.
    adopting: tokio::sync::Mutex<()>,
    /// The carry's sims ([`Carry::sim_armed`]).
    #[cfg(feature = "test-support")]
    sims: BTreeMap<String, Arc<stadium::sim::SimBroker>>,
    tasks: Vec<AbortHandle>,
    /// Every chase this root walks.
    chases: Arc<crate::chase::Chases>,
    /// Rows this root did not bring up, with why: `bind: …` when the arm would
    /// not construct, `journal: …` when its file would not replay,
    /// `reconcile: …` when the boot pass could not run.
    unbound: BTreeMap<String, String>,
    /// The rows the venue rate limited at boot: each arm, carried so the next
    /// root reconciles it again, and the wait the venue named.
    waiting: BTreeMap<String, (Arc<dyn ExecutionOps>, std::time::Duration)>,
    /// The venue rows whose arm would not bind or whose boot reconcile failed
    /// for any reason but a rate limit: a probe ([`Self::probe`]) may retry
    /// each alone.
    retryable: std::collections::BTreeSet<String>,
    /// How long each stage of this root's boot took, in the order they ran.
    stages: Vec<(&'static str, u128)>,
    /// Set by [`Self::quiesce`]: no handle, no broker, no task.
    quiet: std::sync::atomic::AtomicBool,
    /// The sender-minted intent ids whose place is under way, across every account.
    claims: Arc<std::sync::Mutex<HashSet<uuid::Uuid>>>,
}

/// A sender's `intent_id` held for one place: no second place under it starts
/// until this drops.
pub struct Claim {
    claims: Arc<std::sync::Mutex<HashSet<uuid::Uuid>>>,
    id: uuid::Uuid,
}

impl Drop for Claim {
    fn drop(&mut self) {
        self.claims.lock().unwrap().remove(&self.id);
    }
}

/// Why an `intent_id` is not placed again.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Known {
    /// A place under it is under way.
    InFlight,
    /// The journal of `account` holds it: the order stands there.
    Placed { account: String },
    /// It names another order: why.
    Reused(String),
}

/// A boot's stages, each logged as it ends: `boot stage {name} in {ms} ms`.
struct Stages {
    lap: std::time::Instant,
    done: Vec<(&'static str, u128)>,
}

impl Stages {
    fn new() -> Self {
        Self {
            lap: std::time::Instant::now(),
            done: Vec::new(),
        }
    }

    /// `name` ends now; the next stage starts.
    fn end(&mut self, name: &'static str) {
        let ms = self.lap.elapsed().as_millis();
        log::info!("boot stage {name} in {ms} ms");
        self.done.push((name, ms));
        self.lap = std::time::Instant::now();
    }
}

impl TradingRoot {
    /// Construct every component and bring the accounts up.
    ///
    /// A boot that HALTS returns `Ok`: halt is a state, not a failure, and the
    /// actors still spawn so that admission is what enforces it. `Err` is a real
    /// refusal — a broker that would not construct, an account nothing
    /// attributes. An account whose journal will not replay is unbound, not a
    /// refusal.
    pub async fn boot(config: &TradingConfig) -> Result<Arc<Self>, TradingError> {
        Self::boot_on(config, Clock::Wall).await
    }

    /// [`Self::boot`] with the actors on `clock`: a test pins the instant the risk gate judges at.
    pub(crate) async fn boot_on(
        config: &TradingConfig,
        clock: Clock,
    ) -> Result<Arc<Self>, TradingError> {
        let mut stages = Stages::new();
        // Before the arms: the sim prices its resting orders off this hub's
        // store, and the root holds the same one.
        let hub = config
            .carry
            .as_ref()
            .map(|c| c.hub.clone())
            .unwrap_or_else(|| {
                Hub::boot(
                    config,
                    tokio::runtime::Handle::current(),
                    &crate::hub::Vendors::builtin(),
                )
            });
        let config = &TradingConfig {
            carry: Some(
                config
                    .carry
                    .clone()
                    .unwrap_or_else(|| Carry::hub(hub.clone())),
            ),
            ..config.clone()
        };
        stages.end("hub");
        let (mut brokers, mut venue_reads, mut wakes, unbound, retryable) =
            build_brokers(config, &hub).await?;
        stages.end("brokers");
        // One file per bound account: a relaunch must meet the orders the venue
        // still holds, and only a replayed ledger names them. The sim's venue
        // keeps its own book on disk beside it (`build_brokers`).
        let journals: BTreeMap<String, std::path::PathBuf> = config
            .accounts
            .iter()
            .filter(|a| brokers.contains_key(&a.account))
            .map(|a| (a.account.clone(), config.journal_path(&a.account)))
            .collect();
        let (journal, unreadable) = NotifyingJournal::on_disk(&journals).await;
        stages.end("journal");
        for account in unreadable.keys() {
            brokers.remove(account);
            venue_reads.remove(account);
            wakes.remove(account);
        }
        let mut root = Self::assemble(
            config,
            brokers,
            venue_reads,
            wakes,
            Arc::new(journal),
            clock,
            stages,
        )
        .await?;
        root.retryable.extend(retryable);
        root.unbound.extend(
            unbound
                .into_iter()
                .map(|(a, why)| (a, format!("bind: {why}")))
                .chain(
                    unreadable
                        .into_iter()
                        .map(|(a, why)| (a, format!("journal: {why}"))),
                ),
        );
        Ok(root.shared())
    }

    /// `boot` with the broker map and the journal already built. Split out so a
    /// test can bring a root up over a venue whose truth it seeded, and over a
    /// journal file a previous root wrote; the arms are the only difference
    /// between the two paths.
    ///
    /// `venue_reads` is empty for the sim arm, and an empty map is a root that
    /// polls no money; `wakes` is empty wherever no venue pushes order events.
    #[cfg(test)]
    pub(crate) async fn boot_with(
        config: &TradingConfig,
        brokers: BTreeMap<String, Arc<dyn ExecutionOps>>,
        venue_reads: BTreeMap<String, Arc<dyn VenueReads>>,
        wakes: BTreeMap<String, broadcast::Receiver<()>>,
        journal: Arc<NotifyingJournal>,
    ) -> Result<Arc<Self>, TradingError> {
        Self::boot_clocked(config, brokers, venue_reads, wakes, journal, Clock::Wall).await
    }

    /// `boot_with` on `clock`: a test's virtual one, shared with its venue.
    #[cfg(test)]
    pub(crate) async fn boot_clocked(
        config: &TradingConfig,
        brokers: BTreeMap<String, Arc<dyn ExecutionOps>>,
        venue_reads: BTreeMap<String, Arc<dyn VenueReads>>,
        wakes: BTreeMap<String, broadcast::Receiver<()>>,
        journal: Arc<NotifyingJournal>,
        clock: Clock,
    ) -> Result<Arc<Self>, TradingError> {
        Ok(Self::assemble(
            config,
            brokers,
            venue_reads,
            wakes,
            journal,
            clock,
            Stages::new(),
        )
        .await?
        .shared())
    }

    /// `boot_clocked` over an in-memory journal, no venue reads, no wakes: a
    /// dependent's tests script the venue and the clock. The handles cross in
    /// and are never handed back.
    #[cfg(any(test, feature = "test-support"))]
    pub async fn boot_scripted(
        config: &TradingConfig,
        brokers: BTreeMap<String, Arc<dyn ExecutionOps>>,
        clock: Clock,
    ) -> Result<Arc<Self>, TradingError> {
        Ok(Self::assemble(
            config,
            brokers,
            BTreeMap::new(),
            BTreeMap::new(),
            Arc::new(NotifyingJournal::in_memory()),
            clock,
            Stages::new(),
        )
        .await?
        .shared())
    }

    /// Plant `events` in the journal as the venue's own rows: a test's fill,
    /// break or adoption.
    #[cfg(any(test, feature = "test-support"))]
    pub async fn seed(
        &self,
        events: &[stadium::event::NewEvent],
    ) -> Result<Vec<stadium::event::EventId>, stadium::JournalError> {
        self.journal.append_money(events).await
    }

    /// The root behind its `Arc`, which [`Exits`] reaches back through to place.
    fn shared(self) -> Arc<Self> {
        let root = Arc::new(self);
        root.exits.bind(Arc::downgrade(&root));
        root
    }

    async fn assemble(
        config: &TradingConfig,
        brokers: BTreeMap<String, Arc<dyn ExecutionOps>>,
        venue_reads: BTreeMap<String, Arc<dyn VenueReads>>,
        mut wakes: BTreeMap<String, broadcast::Receiver<()>>,
        journal: Arc<NotifyingJournal>,
        clock: Clock,
        mut stages: Stages,
    ) -> Result<Self, TradingError> {
        let gate_cfg = config.gate_config()?;
        let halt_dir = config.halt_dir();
        std::fs::create_dir_all(&halt_dir)
            .map_err(|_| TradingError::HaltDir(halt_dir.display().to_string()))?;

        let halt = Arc::new(HaltController::new(
            journal.clone(),
            halt_dir,
            clock.clone(),
        ));

        // The rows this root actually brought up: `build_brokers` drops one
        // whose credential does not reach its account, and a row with no broker
        // is no account of this root at all.
        let rows: Vec<&crate::config::AccountConfig> = config
            .accounts
            .iter()
            .filter(|a| brokers.contains_key(&a.account))
            .collect();
        // Keyed by account rather than by arm: one broker per ROW, so two
        // accounts on one venue are two adapters, each scoped to its own
        // number.
        let accounts: AccountBindings = rows
            .iter()
            .map(|a| (a.account.clone(), a.account.clone()))
            .collect();
        // Every source that trades each account. A break halts only a
        // seat's (`stadium::boot::break_scope`); an `Exit` is keyed as
        // its owner.
        let sources = AccountSources::from_pairs(rows.iter().flat_map(|a| {
            [
                (a.account.clone(), source_key(&OrderSource::Human)),
                (
                    a.account.clone(),
                    source_key(&OrderSource::Agent(crate::AGENT_SOURCE.into())),
                ),
            ]
            .into_iter()
            .chain(
                config
                    .seat_gates
                    .iter()
                    .filter(|row| row.account == a.account)
                    .map(|row| (a.account.clone(), source_key(&row.source))),
            )
        }));

        // Subscribed BEFORE the boot appends so the ring holds anything the boot
        // reconcile writes between the first fold and the notification loop.
        let notifications = journal.subscribe();

        // The human and the agent also trade at the venue, so their book is the
        // venue's: their break adopts rather than halting. Declared once per
        // account.
        let people = [
            source_key(&OrderSource::Human),
            source_key(&OrderSource::Agent(crate::AGENT_SOURCE.into())),
        ];
        for a in &rows {
            let events = journal.events_since(&a.account, None).await.map_err(core)?;
            let declared = stadium::discrepancy::declared_policies(&events);
            let missing: Vec<_> = people
                .iter()
                .filter(|s| !declared.contains_key(*s))
                .map(|s| {
                    stadium::event::NewEvent::new(
                        &a.account,
                        clock.now(),
                        stadium::event::EventKind::PolicyDeclared {
                            source: s.clone(),
                            policy: stadium::discrepancy::HUMAN_POLICY,
                        },
                    )
                })
                .collect();
            if !missing.is_empty() {
                journal.append_money(&missing).await.map_err(core)?;
            }
        }

        stages.end("assemble_pre");
        let mut boot_halt_reason: Option<String> = None;
        let reconciling = std::time::Instant::now();
        let prepared = fold_and_reconcile(
            &accounts,
            &sources,
            &journal,
            &brokers,
            // No declared-leg resolver: a partial spread classifies from the
            // OCC ids its fills name (the reconcile pre-pass). No `SimBroker`
            // reseed: the reseed exists to put a replayed ledger back into a
            // venue that forgot it, and every venue here, the sim included,
            // remembers its own book.
            &BTreeMap::new(),
            &BTreeMap::new(),
            SESSION_TOKEN,
            &clock,
            &halt,
            &mut boot_halt_reason,
        )
        .await
        .map_err(core)?;
        stages.end("reconcile");

        // A row whose boot reconcile could not run is no account of this root.
        let rows: Vec<_> = rows
            .into_iter()
            .filter(|a| !prepared.dropped.contains_key(&a.account))
            .collect();
        let mut brokers = brokers;
        let waiting: BTreeMap<_, _> = prepared
            .waits
            .iter()
            .filter_map(|(account, ms)| {
                let ops = brokers.get(account)?.clone();
                Some((
                    account.clone(),
                    (ops, std::time::Duration::from_millis(*ms)),
                ))
            })
            .collect();
        // A dropped row keeps no part of its arm unless the venue named a wait:
        // the next root carries the whole of a waiting arm, and nothing of any
        // other, so a probe's arm is the only one on that key.
        let gone = |account: &String| {
            prepared.dropped.contains_key(account) && !prepared.waits.contains_key(account)
        };
        brokers.retain(|account, _| !prepared.dropped.contains_key(account));
        let mut venue_reads = venue_reads;
        venue_reads.retain(|account, _| !gone(account));
        wakes.retain(|account, _| !gone(account));
        let retryable = config
            .accounts
            .iter()
            .filter(|a| matches!(a.arm, Arm::Venue { .. }) && gone(&a.account))
            .map(|a| a.account.clone())
            .collect();

        for (account, outcome) in &prepared.outcomes {
            log::info!("boot reconcile {account}: {outcome}");
        }
        log::info!(
            "boot reconcile over {} account(s) in {} ms",
            prepared.outcomes.len(),
            reconciling.elapsed().as_millis()
        );
        if let Some(reason) = &boot_halt_reason {
            log::warn!("booted HALTED: {reason}");
        }

        let signals: BTreeMap<String, AccountSignals> = prepared
            .account_ops
            .keys()
            .map(|a| (a.clone(), AccountSignals::new()))
            .collect();
        let handles = spawn_actors(
            &prepared,
            &journal,
            &gate_cfg,
            SESSION_TOKEN,
            &clock,
            &halt,
            &signals,
        );
        stages.end("actors");

        let account_names: Vec<String> = rows.iter().map(|a| a.account.clone()).collect();
        let venue_held = Arc::new(VenueHeld::default());
        let read_model = Arc::new(ReadModel::new(
            crate::journal::reads(&journal),
            halt.clone(),
            account_names,
            venue_held.clone(),
        ));
        for row in &rows {
            let path = groups_path(&config.state_dir, &row.account);
            (read_model.money()).keep_groups(&row.account, crate::groups::Store::load(path));
        }
        read_model.refresh_all().await.map_err(core)?;
        stages.end("refresh_all");
        // Before the first cadence elapses, so a relaunch meets the venue's own
        // orders on the boot frame rather than one pass later.
        futures_util::future::join_all(
            prepared.reconcile.iter().map(|(account, ops)| {
                list_venue_orders(account, ops.as_ref(), &read_model, &journal)
            }),
        )
        .await;
        stages.end("list_venue_orders");

        let mut tasks = vec![
            supervised(
                "the read model's refold loop".to_string(),
                halt.clone(),
                read_model.clone().run(notifications),
                || {},
            ),
            supervised(
                "the journal's change forwarder".to_string(),
                halt.clone(),
                forward_changes(journal.subscribe(), signals.clone()),
                || {},
            ),
        ];
        let hub = config
            .carry
            .as_ref()
            .map(|c| c.hub.clone())
            .unwrap_or_else(|| {
                Hub::boot(
                    config,
                    tokio::runtime::Handle::current(),
                    &crate::hub::Vendors::builtin(),
                )
            });
        let sources = Arc::new(prepared.sources.clone());
        let carried_wakes = wakes
            .iter()
            .map(|(account, wake)| (account.clone(), wake.resubscribe()))
            .collect();
        for (account, ops) in &prepared.reconcile {
            let refresh = signals
                .get(account)
                .map_or_else(|| Arc::new(Notify::new()), |s| s.refresh.clone());
            tasks.push(spawn_reconcile_driver(
                account.clone(),
                journal.clone(),
                ops.clone(),
                // On the wall even under a test's frozen clock: `sighted` waits
                // for a newer listing stamp, which a frozen clock never makes.
                Clock::Wall,
                halt.clone(),
                sources.clone(),
                config.reconcile_cadence,
                read_model.clone(),
                venue_reads.get(account).cloned(),
                Some(Arc::new(HubSplits(hub.clone()))),
                wakes.remove(account),
                refresh,
            ));
        }

        // The bound accounts: a level of another stays held, unworked.
        let exits = Exits::boot(
            handles.keys().cloned().collect(),
            read_model.clone(),
            hub.clone(),
            halt.clone(),
            &config.state_dir,
        );
        // A relaunch holding exits asks the venue's positions and fills now,
        // not a cadence later, and once its fills back to the earliest
        // binding: each is bound to the position it was held over.
        for account in exits.held_accounts() {
            if let Some(s) = signals.get(&account) {
                s.refresh.notify_one();
            }
            if let Some(reads) = venue_reads.get(&account).cloned() {
                exits.read_back_soon(account, reads);
            }
        }
        let marks = Marks::boot(
            handles.keys().cloned().collect(),
            read_model.clone(),
            hub.clone(),
        );
        let now = clock.now();
        let chases = Arc::new(crate::chase::Chases::on(clock.clone()));
        stages.end("assemble_post");
        Ok(Self {
            stages: stages.done,
            handles,
            arms: rows.iter().map(|a| (a.account.clone(), a.arm)).collect(),
            declared: rows
                .iter()
                .filter_map(|a| {
                    let ops = brokers.get(&a.account)?;
                    Some((a.account.clone(), arms::Declared::of(ops.as_ref())))
                })
                .collect(),
            brokers,
            venue_reads,
            wakes: carried_wakes,
            read_model,
            hub,
            exits,
            marks,
            journal,
            halt,
            state_dir: config.state_dir.clone(),
            advisory_gate: RiskGate::new(gate_cfg),
            clock,
            signals,
            adopting: tokio::sync::Mutex::new(()),
            #[cfg(feature = "test-support")]
            sims: config
                .carry
                .as_ref()
                .map(|c| c.sims.clone())
                .unwrap_or_default(),
            tasks,
            chases,
            unbound: prepared
                .dropped
                .iter()
                .map(|(a, why)| {
                    let why = match prepared.waits.get(a) {
                        Some(ms) => format!(
                            "rate limited; rebinds after {:.0}",
                            now + jiff::SignedDuration::from_millis(*ms as i64)
                        ),
                        None => why.clone(),
                    };
                    (a.clone(), format!("reconcile: {why}"))
                })
                .collect(),
            waiting,
            retryable,
            quiet: std::sync::atomic::AtomicBool::new(false),
            claims: Arc::default(),
        })
    }

    /// Each stage of this root's boot and its milliseconds, in the order they
    /// ran: one carried in from a test's `boot_with` starts at `assemble_pre`.
    pub fn boot_stages(&self) -> &[(&'static str, u128)] {
        &self.stages
    }

    /// Rows this root did not bring up, each with why.
    pub fn unbound(&self) -> &BTreeMap<String, String> {
        &self.unbound
    }

    /// The longest wait the venue named on a row it rate limited at boot: a
    /// root booted over [`Self::carry`] after it reconciles that row again.
    pub fn rate_limited(&self) -> Option<std::time::Duration> {
        self.waiting.values().map(|(_, wait)| *wait).max()
    }

    /// The rows a rate limit left unbound, each waiting out the venue's wait.
    pub fn waiting(&self) -> impl Iterator<Item = &str> {
        self.waiting.keys().map(String::as_str)
    }

    /// The venue rows a probe may bring up: an arm that would not bind, or a
    /// boot reconcile that failed for any reason but a rate limit.
    pub fn retryable(&self) -> &std::collections::BTreeSet<String> {
        &self.retryable
    }

    /// Build `account`'s arm and ask the venue the two reads the boot
    /// reconcile asks (`stadium::reconcile::listed_pass`), apart from any root
    /// and with no journal: a failed row is retried on this, so only a probe
    /// that answers boots the root again. `Err` words it as the boot does,
    /// `bind: …` or `reconcile: …`.
    ///
    /// Safe off the root: every venue arm lives on
    /// process-wide statics a reboot reuses, so a probe reuses them too and a
    /// dropped failed probe leaves what a dropped root does — a
    /// gateway arm's `SESSIONS` (one session per host:port:client
    /// id, never dropped; the arm dials `session(0)`), a login arm's
    /// `Session::shared` (one state per base and login, its token kept while
    /// no arm holds it), the token state of the OAuth arms (one per login) and
    /// a streamer, and every arm's `WRITE_SLOTS` (`arms.rs`).
    /// The tier probe is idempotent; the wakes task ends on
    /// `tx.closed()`, so a dropped probe's receiver ends it. The gateway arm
    /// keeps a failed probe's reason under the row, read only for a bound row
    /// or one `unbound` has no entry for, which a failed row always has; the
    /// next gateway start overwrites it. The key arms are plain
    /// HTTP.
    pub async fn probe(
        config: &TradingConfig,
        account: &str,
    ) -> Result<crate::config::Armed, String> {
        let hub = config
            .carry
            .as_ref()
            .map(|carry| carry.hub.clone())
            .ok_or("bind: no hub to probe on")?;
        let row = config
            .accounts
            .iter()
            .find(|a| a.account == account)
            .ok_or_else(|| format!("bind: no row {account}"))?;
        let Arm::Venue { venue, env } = row.arm else {
            return Err("bind: a sim row is not probed".to_string());
        };
        // An adapter with no request timeout would otherwise hold the probe,
        // and every boot asked behind it, for ever.
        let deadline = tokio::time::Instant::now() + PROBE_WAIT;
        let late = |step: &str| {
            format!(
                "{step}: {} did not answer in {} s",
                venue.wire(),
                PROBE_WAIT.as_secs()
            )
        };
        let (ops, reads, wake) = tokio::time::timeout_at(
            deadline,
            arms::venue_arm(
                &hub,
                venue,
                env,
                &config.state_dir,
                config.vault.as_ref(),
                account,
                &row.hash,
                &row.tail,
            ),
        )
        .await
        .map_err(|_| late("bind"))?
        .map_err(|e| format!("bind: {}", bind_reason(e.error())))?;
        let refused = |e| format!("reconcile: {}", stadium::StadiumError::from_venue(e));
        let reads_answered = async {
            ops.orders_since(SESSION_TOKEN, account, jiff::Timestamp::UNIX_EPOCH)
                .await
                .map_err(refused)?;
            ops.positions(SESSION_TOKEN, account).await.map_err(refused)
        };
        tokio::time::timeout_at(deadline, reads_answered)
            .await
            .map_err(|_| late("reconcile"))??;
        Ok(crate::config::Armed((ops, reads, wake)))
    }

    /// This account's submit surface, or `None` for an account the root did not
    /// bring up.
    pub fn handle(&self, account: &str) -> Option<&StadiumHandle> {
        self.handles.get(account).filter(|_| !self.is_quiet())
    }

    /// Hold `id` for one place by `by`, or say why nothing is placed under it:
    /// a place under it under way, an order every account's journal holds, or
    /// an activation Taji holds, sends or ended unsent ([`Exits::activation`]).
    /// `account` and `legs`, when named, must be that order's.
    ///
    /// # Errors
    /// [`Known`]. A journal that cannot be read answers `Placed`: nothing is
    /// placed, and the order's node says what stands.
    pub async fn claim(
        &self,
        id: uuid::Uuid,
        by: &OrderSource,
        account: Option<&str>,
        legs: Option<&[(&Instrument, Side)]>,
    ) -> Result<Claim, Known> {
        if !self.claims.lock().unwrap().insert(id) {
            return Err(Known::InFlight);
        }
        let claim = Claim {
            claims: self.claims.clone(),
            id,
        };
        let known = |acct: &str, filed: Filed| match filed {
            Filed::Received(_) if account.is_some_and(|a| a != acct) => {
                Known::Reused(format!("{id} is {acct}'s order"))
            }
            Filed::Received(intent) => match reused(&intent, by, legs) {
                Some(r) => Known::Reused(r.to_string()),
                None => Known::Placed {
                    account: acct.to_string(),
                },
            },
            Filed::Rejected => Known::Placed {
                account: acct.to_string(),
            },
        };
        for (acct, handle) in &self.handles {
            match handle.filed(id).await {
                Ok(None) => {}
                Ok(Some(filed)) => return Err(known(acct, filed)),
                Err(e) => {
                    log::warn!("claim of {id}: {acct}'s journal unread: {e}");
                    return Err(Known::Placed {
                        account: acct.clone(),
                    });
                }
            }
        }
        match self.exits.activation(id) {
            Some(intent) => Err(known(
                &intent.account.clone(),
                Filed::Received(Box::new(intent)),
            )),
            None => Ok(claim),
        }
    }

    /// Close this root for good while something still holds it: no handle or
    /// broker answers again, its reconcile drivers, read loop and chases stop
    /// as [`Drop`] stops them, its exits go quiet, each account's command at
    /// its venue is waited out ([`StadiumHandle::pause`]), its journal answers
    /// the append in flight and refuses the rest, and its read model is refolded
    /// once more so it holds every event the journal took. What a replaced
    /// root does before the next one replays the files it wrote.
    pub async fn quiesce(&self) {
        self.quiet.store(true, std::sync::atomic::Ordering::SeqCst);
        for task in &self.tasks {
            task.abort();
        }
        self.chases.abort_all();
        self.exits.quiesce();
        // A POST out now journals its ack before the drain: the next root
        // replays it, where a venue that echoes no ref would leave it lost.
        let paused = futures_util::future::join_all(
            self.handles
                .iter()
                .map(|(account, handle)| async move { (account, handle.pause().await) }),
        )
        .await;
        for (account, _) in paused.iter().filter(|(_, held)| held.is_none()) {
            log::warn!("quiesce: {account}'s command outlasted the venue call bound");
        }
        self.journal.drain().await;
        drop(paused);
        // The read loop is aborted above: an append it had not refolded is only in the journal.
        if let Err(e) = self.read_model.refresh_all().await {
            log::warn!("read model refold at quiesce failed: {e}");
        }
    }

    /// Whether [`Self::quiesce`] closed this root.
    #[must_use]
    pub fn is_quiet(&self) -> bool {
        self.quiet.load(std::sync::atomic::Ordering::SeqCst)
    }

    /// Which arm `account` came up on, or `None` for an account the root did not
    /// bring up.
    pub fn arm(&self, account: &str) -> Option<Arm> {
        self.arms.get(account).copied()
    }

    /// What `account`'s bound adapter declared at boot, or `None` for an account
    /// the root did not bring up.
    /// `id`'s chase as this root walks it; `None` for one it never started.
    pub(crate) fn chase(&self, id: uuid::Uuid) -> Option<crate::chase::ChaseState> {
        self.chases.get(id)
    }

    /// Every chase row this root holds, for the root that replaces it once
    /// [`Self::quiesce`] stopped each walk ([`Self::resume_chases`]).
    pub fn chased(&self) -> crate::config::Chased {
        self.chases.chased()
    }

    /// The chases a replaced root left walk on here where this root reads
    /// their orders still working on their accounts, each from where it stood.
    pub fn resume_chases(&self, chased: crate::config::Chased) {
        let handle = |account: &str| self.handle(account).cloned();
        (self.chases).resume(chased, handle, &self.read_model, &self.exits);
    }

    /// What stops when Taji does, one line each, `alias` naming each account:
    /// [`Exits::holding`]'s, then each chase still walking,
    /// `<symbol> chase on <account>: walk stops; order rests at <price>`.
    pub fn holding(&self, alias: &dyn Fn(&str) -> String) -> Vec<String> {
        let mut lines = self.exits.holding(alias);
        for (id, account, state) in self.chases.chased().0 {
            let Some(view) = self.read_model.order(&account, id) else {
                continue;
            };
            if state.state == crate::chase::ChaseStage::Chasing && view.terminal.is_none() {
                lines.push(format!(
                    "{} chase on {}: walk stops; order rests at {}",
                    view.intent.kind.instrument().id(),
                    alias(&account),
                    state.price
                ));
            }
        }
        lines
    }

    pub(crate) fn chases(&self) -> &Arc<crate::chase::Chases> {
        &self.chases
    }

    pub(crate) fn declared(&self, account: &str) -> Option<&arms::Declared> {
        self.declared.get(account)
    }

    pub fn read_model(&self) -> &Arc<ReadModel> {
        &self.read_model
    }

    /// The one door every live bar comes through.
    pub fn hub(&self) -> &Arc<Hub> {
        &self.hub
    }

    /// `task` spawned on the current runtime, a panic in it halting trading
    /// as one in the root's own loops does.
    pub fn supervise(
        &self,
        what: String,
        task: impl Future<Output = ()> + Send + 'static,
    ) -> AbortHandle {
        supervised(what, self.halt.clone(), task, || {})
    }

    /// The hub and every bound arm, for the next root to boot over without
    /// reading a credential.
    #[must_use]
    pub fn carry(&self) -> Carry {
        Carry {
            hub: self.hub.clone(),
            brokers: self
                .brokers
                .iter()
                .chain(self.waiting.iter().map(|(a, (ops, _))| (a, ops)))
                .map(|(a, ops)| (a.clone(), ops.clone()))
                .collect(),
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

    /// The sim `account` is armed on by [`Carry::sim_armed`].
    #[cfg(feature = "test-support")]
    pub(crate) fn sim(&self, account: &str) -> Option<&Arc<stadium::sim::SimBroker>> {
        self.sims.get(account)
    }

    /// The one manager of every order Taji works itself.
    pub fn exits(&self) -> &Arc<Exits> {
        &self.exits
    }

    pub fn marks(&self) -> &Arc<Marks> {
        &self.marks
    }

    /// Where `account`'s written plans are kept across a relaunch, one file
    /// per management named by its item's escaped key. A plan is a DECISION,
    /// not a journal fact, so it persists as its own inputs rather than as
    /// events.
    pub(crate) fn plans_dir(&self, account: &str) -> std::path::PathBuf {
        self.state_dir.join("plans").join(account)
    }

    /// Where `account`'s staged draft is kept across a relaunch — beside the
    /// written plan, and for the same reason: an unapproved proposal is a
    /// decision nobody has answered yet.
    pub(crate) fn draft_path(&self, account: &str) -> std::path::PathBuf {
        self.state_dir.join("draft").join(format!("{account}.json"))
    }

    /// The append seam, crate-internal. It is NOT a fourth upward surface: the
    /// only holder above the root is the rules driver, which lives in this
    /// crate; two public commands write through it, [`Self::declare_policy`]
    /// and [`Self::journal_decision`], one fixed row each for a seat its
    /// `SeatGate` row seats on the account; and `tests/dependency_audit.rs`
    /// still refuses `NotifyingJournal` on any plain-`pub` item.
    pub(crate) fn journal(&self) -> &Arc<NotifyingJournal> {
        &self.journal
    }

    /// Wake on every committed append. A subscriber refolds through the read
    /// model; the notification carries no event payload.
    pub fn subscribe(&self) -> broadcast::Receiver<JournalAppend> {
        self.journal.subscribe()
    }

    pub(crate) fn advisory_gate(&self) -> &RiskGate {
        &self.advisory_gate
    }

    /// The root's clock -- the one the actors and the halt controller read, so
    /// an advisory evaluation is timed by the same hand that enforces.
    pub fn now(&self) -> jiff::Timestamp {
        self.clock.now()
    }

    /// Cancel an order the VENUE holds by its own id, without adopting it: the
    /// fallback for a row [`Self::adopt_venue_order`] refuses (an mleg parent, a
    /// group). No gate and no journal row — a cancel only reduces exposure, and
    /// no intent names the order.
    pub(crate) async fn cancel_venue_order(
        &self,
        account: &str,
        order_id: &str,
    ) -> Result<(), TradingError> {
        self.broker(account)?
            .cancel_order(SESSION_TOKEN, order_id)
            .await
            .map_err(|e| TradingError::VenueCancel(order_id.to_string(), e.to_string()))
    }

    /// Mint the venue's own working order `order_id` into the journal as a
    /// Human intent acked under that id, so it reprices and cancels as Taji's
    /// own; a venue-held position on its symbol is adopted in the same append,
    /// since reconcile compares the whole instrument. An id an ack of ours
    /// already names answers that intent.
    ///
    /// # Errors
    /// `Break` `not_working` when the last pass did not list it working,
    /// `not_adoptable` ([`adoption`]), `no_basis` for a position the venue
    /// prices at nothing.
    pub(crate) async fn adopt_venue_order(
        &self,
        account: &str,
        order_id: &str,
        reason: &str,
    ) -> Result<uuid::Uuid, TradingError> {
        let _adopting = self.adopting.lock().await;
        let events = self
            .journal
            .events_since(account, None)
            .await
            .map_err(core)?;
        let broker = self.broker(account)?;
        let owner = journaled_owner(&events, |intent| broker.expected_ref(intent));
        let listed = self.venue_order(account, order_id);
        // Never a second intent for an order Taji placed: by its id, or by its
        // ref while its ack has not folded.
        let ref_id = listed.as_ref().ok().and_then(|o| o.ref_id.as_deref());
        if let Some(intent_id) = owner(order_id, ref_id) {
            return Ok(intent_id);
        }
        let snapshot = listed?;
        let (kind, ref_price) = adoption(&snapshot)?;
        let symbol = snapshot.asked.as_ref().map(|a| a.symbol.clone());
        let mut rows = match symbol {
            Some(symbol) => self.position_rows(account, &symbol, reason, &events)?,
            None => Vec::new(),
        };
        let intent = OrderIntent {
            intent_id: uuid::Uuid::now_v7(),
            account: account.to_string(),
            source: OrderSource::Human,
            ref_price,
            ref_price_asof: self.clock.now(),
            kind,
            hedge_ref: None,
        };
        let intent_id = intent.intent_id;
        let (now, broker) = (self.clock.now(), broker.broker_id());
        rows.extend(
            [
                stadium::event::EventKind::IntentReceived { intent },
                stadium::event::EventKind::OrderAcked {
                    intent_id,
                    broker: broker.to_string(),
                    order_id: order_id.to_string(),
                    native_id: snapshot.native_id.clone(),
                },
                stadium::event::EventKind::OrderAdopted {
                    intent_id,
                    broker: broker.to_string(),
                    order_id: order_id.to_string(),
                    ref_id: snapshot.ref_id.clone(),
                },
            ]
            .map(|kind| stadium::event::NewEvent::new(account, now, kind)),
        );
        self.journal.append_money(&rows).await.map_err(core)?;
        self.read_model.venue_held().adopted(account, order_id);
        self.signals[account].refresh.notify_one();
        Ok(intent_id)
    }

    /// Adopt the venue-held position on `symbol` into the book at the venue's
    /// net and basis; nothing when the venue holds none Taji has not filled.
    ///
    /// # Errors
    /// `Break` `no_basis` when the venue reports no average entry price.
    pub(crate) async fn adopt_position(
        &self,
        account: &str,
        symbol: &str,
        reason: &str,
    ) -> Result<(), TradingError> {
        let _adopting = self.adopting.lock().await;
        let events = self
            .journal
            .events_since(account, None)
            .await
            .map_err(core)?;
        let rows = self.position_rows(account, symbol, reason, &events)?;
        if rows.is_empty() {
            return Ok(());
        }
        self.journal.append_money(&rows).await.map_err(core)?;
        self.signals[account].refresh.notify_one();
        Ok(())
    }

    /// The `VenueAdopted` row moving `symbol`'s venue-held position into the
    /// book, or none when the journal already holds a net on it or the venue
    /// holds nothing there out of scope.
    fn position_rows(
        &self,
        account: &str,
        symbol: &str,
        reason: &str,
        events: &[stadium::event::Event],
    ) -> Result<Vec<stadium::event::NewEvent>, TradingError> {
        let ours = stadium::projection::Projections::from_events(events)
            .positions(account)
            .iter()
            .any(|p| p.instrument.id() == symbol);
        let held = self
            .read_model
            .venue_held()
            .positions(account)
            .into_iter()
            .find(|p| p.key.id() == symbol && !p.net.is_zero());
        let Some(held) = held.filter(|_| !ours) else {
            return Ok(Vec::new());
        };
        let basis = held.basis.ok_or_else(|| TradingError::Break {
            word: Word::NoBasis,
            detail: format!("the venue reports no average entry price for {symbol} on {account}"),
        })?;
        Ok(stadium::discrepancy::adopt_position(
            account,
            &source_key(&OrderSource::Human),
            reason,
            held.key,
            held.net,
            basis,
            self.clock.now(),
        ))
    }

    /// The venue's own working order `order_id` as the last pass listed it.
    ///
    /// # Errors
    /// `Break` `not_working` when that pass did not list it working.
    pub(crate) fn venue_order(
        &self,
        account: &str,
        order_id: &str,
    ) -> Result<OrderSnapshot, TradingError> {
        self.read_model
            .venue_held()
            .orders(account)
            .into_iter()
            .find(|o| o.order_id == order_id)
            .ok_or_else(|| TradingError::Break {
                word: Word::NotWorking,
                detail: format!("the venue lists no working order {order_id} on {account}"),
            })
    }

    /// The venue's own estimate of `intent`: no gate, no journal row, nothing
    /// placed.
    pub(crate) async fn preview_order(
        &self,
        account: &str,
        intent: &OrderIntent,
    ) -> Result<OrderPreview, TradingError> {
        self.priced(account, &intent.kind).await?;
        self.broker(account)?
            .preview_order(SESSION_TOKEN, intent)
            .await
            .map_err(venue_said)
    }

    /// Exercise a held contract, or mark it do-not-exercise. Keyed by the
    /// venue's contract, not an intent, so it cannot route through a
    /// `StadiumHandle`: it asks the halt plane as admission does, and
    /// journals the ask before the venue hears it and the answer after. The
    /// position it changes reconciles in like any other.
    ///
    /// # Errors
    /// `Break` `halted` while `source` or all trading is halted, nothing
    /// sent; the journal's; else the venue's words.
    pub(crate) async fn exercise(
        &self,
        req: &ExerciseRequest,
        source: &OrderSource,
    ) -> Result<(), TradingError> {
        use stadium::event::{EventKind, NewEvent};
        let broker = self.broker(&req.account)?;
        if let Some((scope, taxonomy)) = self.halt.blocking(&HaltScope::Source(source_key(source)))
        {
            let halted = stadium::gate::RejectReason::Halted { scope, taxonomy };
            return Err(TradingError::Break {
                word: Word::Halted,
                detail: format!("{halted}: nothing was sent for {}", req.contract),
            });
        }
        let request_id = uuid::Uuid::now_v7();
        let asked = EventKind::ExerciseRequested {
            request_id,
            source: source.clone(),
            contract: req.contract.clone(),
            qty: req.qty,
            action: req.action,
            force: req.force,
        };
        self.journal
            .append_money(&[NewEvent::new(&req.account, self.clock.now(), asked)])
            .await
            .map_err(core)?;
        let answer = broker
            .exercise(SESSION_TOKEN, req)
            .await
            .map_err(venue_said);
        let answered = EventKind::ExerciseAnswered {
            request_id,
            refused: answer.as_ref().err().map(ToString::to_string),
        };
        // The venue has answered: a journal that will not take the row loses
        // the row, never the answer.
        if let Err(e) = self
            .journal
            .append_money(&[NewEvent::new(&req.account, self.clock.now(), answered)])
            .await
        {
            log::warn!(
                "exercise {request_id} on {}: answer not journaled: {e}",
                req.account
            );
        }
        answer
    }

    /// Change the groups `req.account`'s venue holds, answering the ids the
    /// edit left; the account's pass then runs and asks the venue's groups,
    /// so the next read is the edit's, even when the answer was lost after
    /// the venue may have applied it.
    pub(crate) async fn regroup(&self, req: &Regroup) -> Result<Vec<String>, TradingError> {
        let sent = self.broker(&req.account)?.regroup(SESSION_TOKEN, req).await;
        self.read_model.money().regrouped(&req.account);
        self.refresh(&req.account);
        sent.map_err(venue_said)
    }

    /// Place a plain equity limit at `account`'s venue as another client
    /// would: no intent of this root's names it. Answers the venue's order id.
    #[cfg(any(test, feature = "test-support"))]
    pub async fn place_elsewhere(
        &self,
        account: &str,
        symbol: &str,
        side: taji_brokerage::intent::Side,
        qty: Decimal,
        limit: Decimal,
    ) -> Result<String, TradingError> {
        let intent = OrderIntent {
            intent_id: uuid::Uuid::now_v7(),
            account: account.to_string(),
            source: OrderSource::Human,
            ref_price: limit,
            ref_price_asof: self.clock.now(),
            kind: OrderKind::Order {
                instrument: Instrument::Equity {
                    symbol: symbol.to_string(),
                },
                side,
                qty,
                entry: Some(taji_brokerage::intent::Exec::Limit(limit)),
                exits: Vec::new(),
                tif: taji_brokerage::intent::Tif::Day,
                session: taji_brokerage::EquitySession::Regular,
                notional: None,
                effect: None,
                constraints: None,
                chase: None,
            },
            hedge_ref: None,
        };
        let placed = self
            .broker(account)?
            .place_order(SESSION_TOKEN, &intent)
            .await
            .map_err(venue_said)?;
        Ok(placed.order_id)
    }

    /// Runs `account`'s refresh pass now rather than at its cadence.
    pub(crate) fn refresh(&self, account: &str) {
        if let Some(signals) = self.signals.get(account) {
            signals.refresh.notify_one();
        }
    }

    /// Runs `account`'s refresh pass now and waits until it has seated the venue.
    ///
    /// # Errors
    /// The account has no reconcile driver, or no pass seated within 5 s.
    pub async fn sighted(&self, account: &str) -> Result<(), String> {
        let signals = self
            .signals
            .get(account)
            .ok_or_else(|| "no reconcile driver".to_string())?;
        // A pass already listing when asked would answer from before the ask.
        let asked = jiff::Timestamp::now();
        signals.refresh.notify_one();
        let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(5);
        while self
            .read_model
            .venue_held()
            .as_of(account)
            .is_none_or(|at| at < asked)
        {
            if tokio::time::Instant::now() >= deadline {
                return Err("no venue listing within 5 s".into());
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        Ok(())
    }

    /// The operator's adopt of one confirmed break: the book moved to the
    /// venue's quantity and basis as the last refresh pass read them, then the break
    /// resolved, in one append. `class` keys an instrument Taji holds no single
    /// filled key for. No actor is asked; the pending block re-folds on the next
    /// submit. The reconcile pass it wakes lifts the seat halt the break
    /// latched.
    pub(crate) async fn adopt_break(
        &self,
        account: &str,
        break_id: uuid::Uuid,
        reason: &str,
        class: Option<InstrumentClass>,
    ) -> Result<(), TradingError> {
        let events = self
            .journal
            .events_since(account, None)
            .await
            .map_err(core)?;
        let open = stadium::discrepancy::open_breaks(&events)
            .map_err(|e| TradingError::Config(e.to_string()))?;
        let broker = self.broker(account)?;
        let mut venue_avg = None;
        let found = open.values().find(|b| b.current.break_id == break_id);
        if let Some(d) = found
            .map(|b| &b.current)
            .filter(|d| d.kind != stadium::discrepancy::DiscrepancyKind::OrderMissing)
        {
            let positions = self
                .read_model
                .venue_held()
                .seated(account)
                .ok_or_else(|| TradingError::Break {
                    word: Word::NotSighted,
                    detail: format!(
                        "no refresh pass has read {account}'s positions yet; the next one does"
                    ),
                })?;
            let row = positions.iter().find(|p| p.instrument_id == d.instrument);
            let net = row.map_or(Decimal::ZERO, |p| p.side_quantity);
            if net != d.actual {
                return Err(TradingError::Break {
                    word: Word::Moved,
                    detail: format!(
                        "the venue holds {net} {} now, not the {} sighted; the next pass re-sights it",
                        d.instrument, d.actual
                    ),
                });
            }
            venue_avg = row.and_then(|p| p.avg_entry_price);
        }
        let class_key = match (class, found) {
            (None, _) | (_, None) => None,
            (Some(class), Some(b)) => {
                let id = b.current.instrument.clone();
                Some(match class {
                    InstrumentClass::Equity => Instrument::Equity { symbol: id },
                    InstrumentClass::Future => Instrument::of_symbol(&id)
                        .filter(|i| i.class() == InstrumentClass::Future)
                        .ok_or_else(|| TradingError::Break {
                            word: Word::ClassUnsupported,
                            detail: format!("{id} names no dated future"),
                        })?,
                    InstrumentClass::Crypto => Instrument::Crypto { pair: id },
                    InstrumentClass::Option => Instrument::of_symbol(&id)
                        .filter(|i| i.class() == InstrumentClass::Option)
                        .ok_or_else(|| TradingError::Break {
                            word: Word::ClassUnsupported,
                            detail: format!("{id} names no option contract"),
                        })?,
                    other => {
                        return Err(TradingError::Break {
                            word: Word::ClassUnsupported,
                            detail: format!("a break cannot be adopted as {}", other.wire()),
                        });
                    }
                })
            }
        };
        let rows = stadium::discrepancy::operator_resolution(
            account,
            &open,
            break_id,
            &source_key(&OrderSource::Human),
            reason,
            &stadium::reconcile::adoptable_keys(&events, account),
            class_key,
            venue_avg,
            broker.broker_id(),
            self.clock.now(),
        )
        .map_err(|refusal| {
            use stadium::discrepancy::OperatorRefusal as R;
            let word = match refusal {
                R::NotOpen(_) => Word::NotOpen,
                R::NotConfirmed(_) => Word::NotConfirmed,
                R::EmptyReason => Word::ReasonRequired,
                R::NotAdoptable { .. } => Word::NotAdoptable,
                R::ClassRequired { .. } => Word::ClassRequired,
                R::NoBasis { .. } => Word::NoBasis,
            };
            TradingError::Break {
                word,
                detail: refusal.to_string(),
            }
        })?;
        self.journal.append_money(&rows).await.map_err(core)?;
        self.refresh(account);
        Ok(())
    }

    /// Dollars per point on `contract`: the read model's, else, on a future or a
    /// future option, asked once of `account`'s venue (the sim's of the hub's
    /// facts on each linked provider) and seated.
    pub(crate) async fn ensure_multiplier(&self, account: &str, contract: &str) -> Option<Decimal> {
        // `contract` is the book's or an order's text.
        let instrument = taji_brokerage::Instrument::of_symbol(contract)?;
        let known = self.read_model.per_point(&instrument);
        if known.is_some()
            || !matches!(
                instrument.class(),
                InstrumentClass::Future | InstrumentClass::FutureOption
            )
        {
            return known;
        }
        let stated = match (self.venue_reads.get(account), self.arm(account)) {
            (Some(reads), _) => reads.multiplier(contract).await.unwrap_or_else(|e| {
                log::warn!("the venue would not answer {contract}'s point value: {e}");
                None
            }),
            (None, Some(Arm::Sim)) => {
                let mut stated = None;
                for provider in self.hub.linked() {
                    let facts = crate::hub::facts(&*self.hub, &instrument, Some(provider)).await;
                    if let Some(multiplier) = facts.multiplier {
                        stated = Some(multiplier);
                        break;
                    }
                }
                stated
            }
            (None, _) => None,
        };
        let value = stated.filter(|value| *value > Decimal::ZERO)?;
        if self.read_model.set_multiplier(contract, value) {
            self.journal.wake(account);
        }
        Some(value)
    }

    /// Refuse an order on a contract whose point value is not known after
    /// [`Self::ensure_multiplier`]: every dollar figure on it would be a guess.
    pub(crate) async fn priced(&self, account: &str, kind: &OrderKind) -> Result<(), TradingError> {
        let contracts: Vec<String> = match kind.class() {
            InstrumentClass::Future | InstrumentClass::FutureOption => match kind {
                OrderKind::Spread { legs, .. } => {
                    legs.iter().map(|leg| leg.instrument.id()).collect()
                }
                OrderKind::Order { instrument, .. } => vec![instrument.id()],
            },
            _ => Vec::new(),
        };
        for contract in contracts {
            if self.ensure_multiplier(account, &contract).await.is_none() {
                return Err(TradingError::Refused(format!(
                    "{contract}: the venue has not stated its point value; Taji will not trade a future without it"
                )));
            }
        }
        Ok(())
    }

    /// What `account`'s bound adapter declares, every class.
    pub(crate) fn capabilities(&self, account: &str) -> Option<CapabilityMatrix> {
        self.brokers
            .get(account)
            .map(|broker| broker.capabilities())
    }

    /// Who holds `kind` on `account` (`AssetCapability::holder`); `Err` the
    /// refusal's tail. An account with no adapter holds no word.
    pub(crate) fn holder(&self, account: &str, kind: &OrderKind) -> Result<Holder, String> {
        match self.brokers.get(account) {
            Some(broker) => broker.capabilities().get(kind.class()).holder(kind),
            None => AssetCapability::default().holder(kind),
        }
    }

    fn broker(&self, account: &str) -> Result<&Arc<dyn ExecutionOps>, TradingError> {
        self.brokers
            .get(account)
            .filter(|_| !self.is_quiet())
            .ok_or_else(|| TradingError::UnknownAccount(account.to_string()))
    }
}

/// `Unsupported` keeps its own arm, so a caller can tell "this adapter has no
/// such act" from the venue's refusal.
fn venue_said(err: BrokerageError) -> TradingError {
    match err {
        BrokerageError::Unsupported(words) => TradingError::Unsupported(words),
        other => TradingError::Vendor(other.to_string()),
    }
}

/// The halt plane, narrowed to reads for the read model. Generic in the journal
/// so the concrete type stays unnameable there.
impl<J: Journal> crate::read_model::HaltReads for HaltController<J> {
    fn blocking(&self, scope: &HaltScope) -> Option<(HaltScope, HaltTaxonomy)> {
        HaltController::blocking(self, scope)
    }

    fn halt_of(&self, scope: &HaltScope) -> Option<HaltRecord> {
        HaltController::halt_of(self, scope)
    }
}

/// A carry a test arms with no venue behind it.
#[cfg(feature = "test-support")]
impl Carry {
    /// `account` armed on a sim of its own with no prices (`arms::sim_arm`), as
    /// a carried venue arm binds: a second bound row for a test with no venue
    /// to dial. `state_dir` `None` keeps its book in memory; `Some` keeps it
    /// where `Arm::Sim` does, so it survives a relaunch on the same dir.
    #[must_use]
    pub fn sim_armed(mut self, account: &str, state_dir: Option<&Path>) -> Self {
        let book = state_dir
            .map(|d| sim_book(d, account).expect("invariant: the sim book dir is writable"));
        let (sim, ops) = arms::sim_arm(None, book).expect("invariant: a sim arm always builds");
        self.brokers.insert(account.to_string(), ops);
        self.sims.insert(account.to_string(), sim);
        self
    }
}

impl Drop for TradingRoot {
    fn drop(&mut self) {
        for task in &self.tasks {
            task.abort();
        }
        self.chases.abort_all();
    }
}

/// What [`build_brokers`] returns: the brokers keyed by bound name, the
/// venue-read handles and reconcile wakes keyed by account, and each row that
/// bound nothing with why.
type BrokerSet = (
    BTreeMap<String, Arc<dyn ExecutionOps>>,
    BTreeMap<String, Arc<dyn VenueReads>>,
    BTreeMap<String, broadcast::Receiver<()>>,
    BTreeMap<String, String>,
    std::collections::BTreeSet<String>,
);

/// The file `account`'s sim keeps its book in under `state_dir`.
pub(crate) fn sim_book(state_dir: &Path, account: &str) -> Result<PathBuf, TradingError> {
    let books = state_dir.join("sim");
    std::fs::create_dir_all(&books)
        .map_err(|e| TradingError::Config(format!("sim book dir {}: {e}", books.display())))?;
    Ok(books.join(format!("{account}.json")))
}

/// The file the kernel keeps `account`'s groups in under `state_dir`, where
/// its venue holds none.
pub(crate) fn groups_path(state_dir: &Path, account: &str) -> PathBuf {
    state_dir.join("groups").join(format!("{account}.json"))
}

/// One broker per ACCOUNT, constructed once.
///
/// The adapters are per-account — each holds the venue's own account number it
/// routes for, read back off the venue here — so every row gets its own, and
/// two accounts over one sign-in are two adapters scoped to two
/// numbers. A row named twice is refused rather than silently binding both to
/// the first: an id IS a row, and a duplicate is a wiring bug in whatever built
/// the config.
///
/// A venue row whose arm will not construct — a number the venue does not list,
/// an expired token, a venue that will not answer — gets NO broker and no
/// journal, with the reason logged and returned: the other accounts still
/// trade, and `link.accounts` reads it `bound: false` with that reason. A row
/// that binds nothing is as safe as a refused boot. The sim arm needs nothing
/// external, so its refusal is returned.
///
/// The second map is the arm's read-only handle, keyed by ACCOUNT, for the venue
/// reads that are not order flow ([`poll_money`]). Empty for the sim arm, which
/// is what a `null` money node means.
///
/// The venue arms are built at once: each is a token and an account listing at
/// its venue and shares nothing with the next but the sign-in's token store,
/// which mints once for all of them (seven rows one after another take 27 s).
async fn build_brokers(config: &TradingConfig, hub: &Arc<Hub>) -> Result<BrokerSet, TradingError> {
    let mut brokers: BTreeMap<String, Arc<dyn ExecutionOps>> = BTreeMap::new();
    let mut venue_reads: BTreeMap<String, Arc<dyn VenueReads>> = BTreeMap::new();
    let mut wakes = BTreeMap::new();
    let mut unbound: BTreeMap<String, String> = BTreeMap::new();
    let mut retryable = std::collections::BTreeSet::new();
    let mut seen = std::collections::BTreeSet::new();
    let mut venues = Vec::new();
    for account in &config.accounts {
        if !seen.insert(account.account.as_str()) {
            return Err(TradingError::Config(format!(
                "account {:?} is declared twice; one row is one account",
                account.account
            )));
        }
        if let Some(carry) = &config.carry
            && let Some(ops) = carry.brokers.get(&account.account)
        {
            log::info!("account {} carried", account.account);
            brokers.insert(account.account.clone(), ops.clone());
            if let Some(reads) = carry.venue_reads.get(&account.account) {
                venue_reads.insert(account.account.clone(), reads.clone());
            }
            if let Some(wake) = carry.wakes.get(&account.account) {
                wakes.insert(account.account.clone(), wake.resubscribe());
            }
            continue;
        }
        match account.arm {
            Arm::Sim => {
                let marks = (!crate::config::UNPRICED_SIMS
                    .load(std::sync::atomic::Ordering::Relaxed))
                .then(|| {
                    let marks = Arc::new(HubMarks::new(hub.clone()));
                    wakes.insert(account.account.clone(), marks.wakes());
                    marks as Arc<dyn stadium::sim::Marks>
                });
                let book = sim_book(&config.state_dir, &account.account)?;
                let (_, ops) = arms::sim_arm(marks, Some(book))?;
                brokers.insert(account.account.clone(), ops);
            }
            Arm::Venue { venue, env } => venues.push(async move {
                let started = std::time::Instant::now();
                let built = arms::venue_arm(
                    hub,
                    venue,
                    env,
                    &config.state_dir,
                    config.vault.as_ref(),
                    &account.account,
                    &account.hash,
                    &account.tail,
                )
                .await;
                (account, built, started.elapsed())
            }),
        }
    }
    for (account, built, took) in futures_util::future::join_all(venues).await {
        match built {
            Ok((ops, reads, wake)) => {
                log::info!(
                    "account {} armed in {} ms",
                    account.account,
                    took.as_millis()
                );
                brokers.insert(account.account.clone(), ops);
                venue_reads.insert(account.account.clone(), reads);
                if let Some(wake) = wake {
                    wakes.insert(account.account.clone(), wake);
                }
            }
            Err(e) => {
                if matches!(e, BindError::Later(_)) {
                    retryable.insert(account.account.clone());
                }
                let why = bind_reason(e.error());
                log::warn!(
                    "account {} binds nothing after {} ms: {why}",
                    account.account,
                    took.as_millis()
                );
                unbound.insert(account.account.clone(), why);
            }
        }
    }
    Ok((brokers, venue_reads, wakes, unbound, retryable))
}

/// How long a probe waits on its arm and its two reads before it fails.
const PROBE_WAIT: std::time::Duration = std::time::Duration::from_secs(30);

/// Why an arm would not bind, as `unbound` says it after `bind: `.
fn bind_reason(e: VendorError) -> String {
    match e {
        VendorError::Config(why) => why,
        e => e.to_string(),
    }
}

/// The cadence while an order works and the venue pushes nothing.
const FAST_CADENCE: std::time::Duration = std::time::Duration::from_secs(1);

/// The cadence while the venue pushes orders and positions: a net under the
/// stream, which wakes a pass on every order and every position change.
const STREAMED_CADENCE: std::time::Duration = std::time::Duration::from_secs(60);

/// The reconcile driver: one pass per account over the QUERY-ONLY view, one
/// sooner whenever the venue pushes an order or position change or a write or an
/// adopt notifies `refresh`. Between those, every second while the last pass
/// left a break pending; else a pass every minute (at least `cadence`) while
/// the venue's stream is up; with no stream, every second while any order
/// works, else every `cadence`. A closed stream returns the account to the
/// polled cadences. The boot pass already ran inside
/// `fold_and_reconcile`.
///
/// Each pass lists the account's orders once; that listing feeds the pass and
/// seats the venue-held orders. A rate-limited read ends the pass, seats
/// `paused_until` and holds the next pass until its release, then until the
/// cadence's end unless a push or a refresh comes first; any other failed
/// read seats `refresh_failed`, framed once per outage and reason, as does a failed money
/// read; a listed pass seats the venue's positions and clears the pause, and
/// one whose reconcile and money answered too clears the failure. A pass that
/// panics halts trading and reads the account failed ([`supervised`]). A pass
/// that compared then settles the last closed session's expired options
/// ([`settle`]).
// Eleven unrelated values the spawned loop moves in and never groups: a bundling
// struct would be a named tuple, destructured on the first line.
#[allow(clippy::too_many_arguments)]
fn spawn_reconcile_driver(
    account: String,
    journal: Arc<NotifyingJournal>,
    ops: Arc<dyn ReconcileOps>,
    clock: Clock,
    halt: Arc<HaltController<NotifyingJournal>>,
    sources: Arc<AccountSources>,
    cadence: std::time::Duration,
    read_model: Arc<ReadModel>,
    reads: Option<Arc<dyn VenueReads>>,
    splits: Option<Arc<dyn SplitSource>>,
    mut wake: Option<broadcast::Receiver<()>>,
    refresh: Arc<Notify>,
) -> AbortHandle {
    let what = format!("the reconcile driver for {account}");
    let died = {
        let (account, journal, read_model, clock) = (
            account.clone(),
            journal.clone(),
            read_model.clone(),
            clock.clone(),
        );
        move || {
            let why = "reconcile stopped: it panicked; a restart resumes it".to_string();
            if read_model.venue_held().fail(&account, clock.now(), why) {
                journal.wake(&account);
            }
        }
    };
    let watch = halt.clone();
    let driver = async move {
        let mut initial = true;
        let mut first = true;
        let mut activities_asked = None;
        let mut groups_asked = None;
        let mut rest = None;
        let mut settled = None;
        // A break the last pass left pending: the venue's order read may lag a fill the
        // stream already announced, and no second push comes for it.
        let mut pending = false;
        loop {
            if !std::mem::take(&mut initial) {
                let mut every = if pending
                    || (wake.is_none() && !read_model.open_orders(&account).is_empty())
                {
                    FAST_CADENCE.min(cadence)
                } else if wake.is_some() {
                    cadence.max(STREAMED_CADENCE)
                } else {
                    cadence
                };
                // A refused read frees at its release; asking sooner only spends
                // another refusal, and passing at each release keeps a budget
                // shared with the login's other rows at its cap.
                if let Some(rest) = rest.take() {
                    tokio::time::sleep(rest).await;
                    every = every.saturating_sub(rest);
                }
                let pushed = async {
                    match wake.as_mut() {
                        Some(rx) => rx.recv().await,
                        None => std::future::pending().await,
                    }
                };
                tokio::select! {
                    () = tokio::time::sleep(every) => {}
                    () = refresh.notified() => {}
                    heard = pushed => {
                        if matches!(heard, Err(broadcast::error::RecvError::Closed)) {
                            wake = None;
                            continue;
                        }
                        // A fill arrives as a burst of frames; one pass answers them all.
                        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
                        if let Some(rx) = wake.as_mut() {
                            while !matches!(
                                rx.try_recv(),
                                Err(broadcast::error::TryRecvError::Empty
                                    | broadcast::error::TryRecvError::Closed)
                            ) {}
                        }
                    }
                }
            }
            let now = clock.now();
            let listed = match ops
                .orders_since(SESSION_TOKEN, &account, jiff::Timestamp::UNIX_EPOCH)
                .await
            {
                Ok(listed) => listed,
                Err(BrokerageError::RateLimited { retry_after_ms }) => {
                    pause(&account, retry_after_ms, now, &read_model, &journal);
                    rest = Some(std::time::Duration::from_millis(retry_after_ms));
                    continue;
                }
                Err(e) => {
                    log::warn!("the venue would not list orders for {account}; pass skipped: {e}");
                    if read_model.venue_held().fail(&account, now, e.to_string()) {
                        journal.wake(&account);
                    }
                    continue;
                }
            };
            let mut reserved = false;
            let seated = match reconcile_pass(
                &account,
                &journal,
                &ops,
                &listed,
                None,
                SESSION_TOKEN,
                taji_brokerage::FillSource::BrokerWire,
                splits.as_deref(),
                now,
                halt.as_ref(),
            )
            .await
            {
                Ok(report) => {
                    pending = report.open_after() > 0;
                    let moved = match &report.findings {
                        PassFindings::Compared {
                            out_of_scope: held, ..
                        } => read_model
                            .venue_held()
                            .set_positions(&account, out_of_scope(held)),
                        // The pass journals nothing on the account while this
                        // stands, so it reads failed and keeps its last set.
                        PassFindings::Reserved { reason, .. } => {
                            reserved = true;
                            let news = read_model.venue_held().fail(&account, now, reason.clone());
                            if news {
                                log::warn!(
                                    "reconcile for {account} journals nothing until resolved: {reason}"
                                );
                            }
                            news
                        }
                    };
                    if moved {
                        journal.wake(&account);
                    }
                    if let Err(e) =
                        halt_and_lift(&account, &report, &sources, &read_model, &halt).await
                    {
                        log::warn!("reconcile halt for {account} skipped: {e}");
                    }
                    Some(report.positions)
                }
                Err(stadium::StadiumError::RateLimited { retry_after_ms }) => {
                    pause(&account, retry_after_ms, now, &read_model, &journal);
                    rest = Some(std::time::Duration::from_millis(retry_after_ms));
                    continue;
                }
                Err(e) => {
                    log::warn!("reconcile pass failed for {account}: {e}");
                    if read_model.venue_held().fail(&account, now, e.to_string()) {
                        journal.wake(&account);
                    }
                    None
                }
            };
            // On both outcomes: the pass reconciles what our ledger claims, and
            // a venue-held order is precisely what it claims nothing about.
            seat_venue_orders(&account, listed, ops.as_ref(), &read_model, &journal).await;
            // Stamped last: `sighted` reads the stamp as the venue seated whole.
            let reconciled = seated.is_some() && !reserved;
            if reconciled {
                settle(&account, &journal, &ops, &sources, &halt, now, &mut settled).await;
            }
            let held_moved = seated.as_ref().is_some_and(|listed| {
                (read_model.venue_held().seated(&account))
                    .is_none_or(|was| nets(&was) != nets(listed))
            });
            if let Some(positions) = seated
                && read_model.venue_held().seat(&account, positions, now)
            {
                journal.wake(&account);
            }
            let moved = match poll_money(&account, reads.as_deref(), &read_model, &journal).await {
                Ok(()) => reconciled && read_model.venue_held().recovered(&account),
                Err(why) => read_model.venue_held().fail(&account, now, why),
            };
            if moved {
                journal.wake(&account);
            }
            poll_activities(
                &account,
                reads.as_deref(),
                &read_model,
                &journal,
                now,
                &mut activities_asked,
            )
            .await;
            poll_multipliers(&account, reads.as_deref(), &read_model, &journal).await;
            poll_groups(
                &account,
                reads.as_deref(),
                &read_model,
                &journal,
                now,
                held_moved,
                &mut groups_asked,
            )
            .await;
            if std::mem::take(&mut first) {
                seat_once_per_bind(&account, reads.as_deref(), &read_model, &journal).await;
            }
        }
    };
    supervised(what, watch, driver, died)
}

/// Settle `account`'s options that expired by the last session close before
/// `now`. A session that answered not due, refused or overdue is asked no
/// more; one settled is asked again, for its next underlying. Overdue halts
/// every seat on the account, as stadium's settlement module prescribes.
async fn settle(
    account: &str,
    journal: &Arc<NotifyingJournal>,
    ops: &Arc<dyn ReconcileOps>,
    sources: &AccountSources,
    halt: &HaltController<NotifyingJournal>,
    now: jiff::Timestamp,
    settled: &mut Option<jiff::civil::Date>,
) {
    let Some(session) = SettlementSession::latest_closed(now) else {
        return;
    };
    if *settled == Some(session.date) {
        return;
    }
    match settlement_pass(journal, ops, SESSION_TOKEN, account, &session, now).await {
        Ok(SettlementOutcome::NotDue) => *settled = Some(session.date),
        Ok(SettlementOutcome::Settled { .. } | SettlementOutcome::AwaitingVenueFlat { .. }) => {}
        Ok(
            SettlementOutcome::RefusedForeignClose { reason }
            | SettlementOutcome::RefusedOwnUnjournaled { reason },
        ) => log::warn!("{reason}"),
        Ok(SettlementOutcome::Refused { reason }) => {
            log::warn!("{reason}");
            *settled = Some(session.date);
        }
        Ok(SettlementOutcome::Overdue { reason, .. }) => {
            log::warn!("{reason}");
            *settled = Some(session.date);
            match sources.scopes(account) {
                Ok(scopes) => {
                    for scope in scopes {
                        halt.halt(scope, HaltTaxonomy::SettlementOverdue, &reason)
                            .await;
                    }
                }
                Err(e) => log::warn!("settlement overdue halt for {account} skipped: {e}"),
            }
        }
        Err(e) => log::warn!("settlement pass failed for {account}: {e}"),
    }
}

/// Spawn `task` and watch it the way `AccountActor::spawn` watches the actor:
/// a panic latches a Global `VenueRelayStopped` halt (its doc says why Global)
/// naming `what`, then runs `died`. An abort (quiesce, drop) is no death.
pub(crate) fn supervised(
    what: String,
    halt: Arc<HaltController<NotifyingJournal>>,
    task: impl Future<Output = ()> + Send + 'static,
    died: impl FnOnce() + Send + 'static,
) -> AbortHandle {
    let task = tokio::spawn(task);
    let abort = task.abort_handle();
    tokio::spawn(async move {
        if let Err(e) = task.await
            && e.is_panic()
        {
            log::error!("{what} stopped: {e}; trading is halted until a restart");
            halt.halt(
                HaltScope::Global,
                HaltTaxonomy::VenueRelayStopped,
                &format!("{what} stopped: {e}"),
            )
            .await;
            died();
        }
    });
    abort
}

/// The hub's `corporate_actions`, as a reconcile pass asks them of a quantity break.
struct HubSplits(Arc<Hub>);

impl SplitSource for HubSplits {
    fn split_since(
        &self,
        symbol: &str,
        since: jiff::Timestamp,
        now: jiff::Timestamp,
    ) -> Pin<Box<dyn Future<Output = Option<SplitRatio>> + Send + '_>> {
        let symbol = symbol.to_string();
        Box::pin(async move {
            let equity = Subject::Instrument(Instrument::Equity {
                symbol: symbol.clone(),
            });
            let read = crate::hub::reference::split_since(
                &self.0,
                &equity,
                since.as_second(),
                now.as_second(),
            );
            let read = (tokio::time::timeout(crate::exits::ACTIONS_WAIT, read).await)
                .unwrap_or_else(|_| {
                    Err(format!(
                        "no answer in {}s",
                        crate::exits::ACTIONS_WAIT.as_secs()
                    ))
                });
            match read {
                Ok(split) => split.map(|(from, to)| SplitRatio { from, to }),
                Err(why) => {
                    log::warn!(
                        "{symbol}: corporate actions not read, so a quantity break adopts no split: {why}"
                    );
                    None
                }
            }
        })
    }
}

/// A listing's held quantity per instrument: what a pass compares, the
/// prices in it moving every pass.
fn nets(listed: &[taji_brokerage::execution::InstrumentPosition]) -> BTreeMap<&str, Decimal> {
    (listed.iter())
        .filter(|p| !p.side_quantity.is_zero())
        .map(|p| (p.instrument_id.as_str(), p.side_quantity))
        .collect()
}

/// Seat the venue's hold on `account`'s reads, warning once per hold.
fn pause(
    account: &str,
    retry_after_ms: u64,
    now: jiff::Timestamp,
    read_model: &ReadModel,
    journal: &NotifyingJournal,
) {
    let until = now + jiff::SignedDuration::from_millis(retry_after_ms as i64);
    if read_model.venue_held().pause(account, until) {
        log::warn!("the venue is rate limiting {account}; reads paused until {until}");
        journal.wake(account);
    }
}

/// Every account's appends, forwarded to its actor's `changed`, which a
/// `StadiumHandle` waits on for a terminal. A lagged ring wakes every account.
async fn forward_changes(
    mut rx: broadcast::Receiver<JournalAppend>,
    signals: BTreeMap<String, AccountSignals>,
) {
    loop {
        match rx.recv().await {
            Ok(append) => {
                for account in &append.accounts {
                    if let Some(s) = signals.get(account) {
                        let _ = s.changed.send(());
                    }
                }
            }
            Err(broadcast::error::RecvError::Lagged(_)) => {
                for s in signals.values() {
                    let _ = s.changed.send(());
                }
            }
            Err(broadcast::error::RecvError::Closed) => return,
        }
    }
}

/// Latch the seat halts this pass confirms and lift the ones it no longer
/// justifies, over the fold after the pass.
async fn halt_and_lift(
    account: &str,
    report: &stadium::reconcile::PassReport,
    sources: &AccountSources,
    read_model: &ReadModel,
    halt: &HaltController<NotifyingJournal>,
) -> Result<(), stadium::StadiumError> {
    let projections = read_model.projections(account).await?;
    halt_confirmed(account, report, sources, &projections, halt, "reconcile").await?;
    lift_cleared(account, report, sources, &projections, halt).await?;
    Ok(())
}

/// The venue's route list, asked on the first pass after bind. A failure is
/// logged and seats `null`; it never touches the money poll.
async fn seat_once_per_bind(
    account: &str,
    reads: Option<&dyn VenueReads>,
    read_model: &ReadModel,
    journal: &NotifyingJournal,
) {
    let Some(reads) = reads else {
        return;
    };
    let routes = reads.routes().await.unwrap_or_else(|e| {
        log::warn!("the venue would not list routes for {account}: {e}");
        None
    });
    if read_model.money().set_routes(account, routes) {
        journal.wake(account);
    }
}

/// Ask the venue for the account's money, margin and clock, and seat them;
/// `Err` is the money read's failure, in the venue's words.
///
/// Three reads per account per cadence. Neither is order flow, so neither goes
/// through `ExecutionOps` — the arm's own `VenueReads` handle is asked directly.
/// An `Err` KEEPS the last value: a venue that would not answer has not said the
/// money is gone, and a venue with no clock at all answers `Ok(None)`.
///
/// A moved value is announced through the journal's waker, as `list_venue_orders`
/// does: nothing was appended, so no fold would otherwise wake.
async fn poll_money(
    account: &str,
    reads: Option<&dyn VenueReads>,
    read_model: &ReadModel,
    journal: &NotifyingJournal,
) -> Result<(), String> {
    let Some(reads) = reads else {
        return Ok(());
    };
    let (money, failed) = match reads.money(account).await {
        Ok(money) => (Some(money), Ok(())),
        Err(e) => {
            log::warn!("the venue would not answer the account for {account}: {e}");
            (None, Err(e.to_string()))
        }
    };
    let margin = reads.margin(account).await.unwrap_or_else(|e| {
        log::warn!("the venue would not answer the margin for {account}: {e}");
        None
    });
    let clock = match reads.clock().await {
        Ok(clock) => clock,
        Err(e) => {
            log::warn!("the venue would not answer the clock for {account}: {e}");
            None
        }
    };
    if read_model.money().set(account, money, margin, clock) {
        journal.wake(account);
    }
    failed
}

/// How often an account's groups are asked with no position moved: a
/// venue's groups read can be a stream dial on a small budget, and the passes
/// run every second while an order works.
const GROUPS_CADENCE: jiff::SignedDuration = jiff::SignedDuration::from_secs(30);

/// Ask the venue for the groups it holds on `account` on the first pass, a
/// pass whose positions moved or after an edit the venue applied, and at most
/// every [`GROUPS_CADENCE`] else, and seat them; an account with no venue
/// reads seats `Some(None)`, the kernel holding them. An `Err` keeps the last
/// answer, as [`poll_money`] does, and an edit's ask for the next pass. Where the kernel holds them, every pass
/// settles them to the last listing.
async fn poll_groups(
    account: &str,
    reads: Option<&dyn VenueReads>,
    read_model: &ReadModel,
    journal: &NotifyingJournal,
    now: jiff::Timestamp,
    held_moved: bool,
    asked: &mut Option<jiff::Timestamp>,
) {
    let regrouped = read_model.money().take_regrouped(account);
    let due = held_moved || regrouped;
    let answered = match reads {
        None => Some(None),
        Some(_) if !due && asked.is_some_and(|at| now.duration_since(at) < GROUPS_CADENCE) => None,
        Some(reads) => {
            *asked = Some(now);
            match reads.groups(account).await {
                Ok(groups) => Some(groups),
                Err(e) => {
                    log::warn!("the venue would not answer the groups for {account}: {e}");
                    if regrouped {
                        read_model.money().regrouped(account);
                    }
                    None
                }
            }
        }
    };
    let mut moved = answered.is_some_and(|groups| read_model.money().set_groups(account, groups));
    if let Some(listed) = read_model.venue_held().seated(account) {
        moved |= (read_model.money()).settle_groups(account, &crate::groups::held(&listed));
    }
    if moved {
        journal.wake(account);
    }
}

/// How often the day's fee and fill rows are asked: the venue posts fees at end
/// of day, and our own fills arrive on the order stream.
const ACTIVITY_CADENCE: jiff::SignedDuration = jiff::SignedDuration::from_secs(600);

/// Ask the venue for today's fee and fill rows on the first pass after bind and
/// then at most every [`ACTIVITY_CADENCE`], and seat them. An `Err` keeps the
/// last rows, as [`poll_money`] does.
pub(crate) async fn poll_activities(
    account: &str,
    reads: Option<&dyn VenueReads>,
    read_model: &ReadModel,
    journal: &NotifyingJournal,
    now: jiff::Timestamp,
    asked: &mut Option<jiff::Timestamp>,
) {
    let Some(reads) = reads else {
        return;
    };
    if asked.is_some_and(|at| now.duration_since(at) < ACTIVITY_CADENCE) {
        return;
    }
    *asked = Some(now);
    // From the earlier of the two days a key can have (midnight ET, a coin's
    // 16:00 ET of the previous session's date); the fold and the day node take each key's rows from its own.
    let since = crate::quotes::day_start(InstrumentClass::Equity, now)
        .min(crate::quotes::day_start(InstrumentClass::Crypto, now));
    match reads.fees(account, since).await {
        Ok(fees) => {
            if read_model.money().set_fees(account, fees) {
                journal.wake(account);
            }
        }
        Err(e) => log::warn!("the venue would not answer the fees for {account}: {e}"),
    }
    match reads.fills(account, since).await {
        Ok(fills) => {
            // The pass seated the venue's listing before this poll.
            let anchor =
                read_model
                    .venue_listing(account)
                    .map(|listed| crate::read_model::FillsAnchor {
                        since: crate::read_model::Since::Day,
                        asked_utc: now.as_second(),
                        nets: listed
                            .into_iter()
                            .map(|p| (p.instrument, (p.qty, p.basis)))
                            .collect(),
                    });
            if read_model.money().set_fills(account, fills, anchor) {
                journal.wake(account);
            }
        }
        Err(e) => log::warn!("the venue would not answer the fills for {account}: {e}"),
    }
}

/// Ask the venue the point value of each contract the account has ordered,
/// holds or filled whose multiplier is not known, so the fold can book dollars. An
/// `Err` or `None` leaves it unseated and asked again next pass.
async fn poll_multipliers(
    account: &str,
    reads: Option<&dyn VenueReads>,
    read_model: &ReadModel,
    journal: &NotifyingJournal,
) {
    let Some(reads) = reads else {
        return;
    };
    let mut moved = false;
    for contract in read_model.unpriced_contracts(account) {
        match reads.multiplier(&contract).await {
            Ok(Some(value)) => moved |= read_model.set_multiplier(&contract, value),
            Ok(None) => {}
            Err(e) => log::warn!("the venue would not answer {contract}'s point value: {e}"),
        }
    }
    if moved {
        journal.wake(account);
    }
}

/// List `account`'s orders once and seat them, as a pass does. `Err` keeps the
/// last set.
async fn list_venue_orders(
    account: &str,
    ops: &dyn ReconcileOps,
    read_model: &ReadModel,
    journal: &NotifyingJournal,
) {
    match ops
        .orders_since(SESSION_TOKEN, account, jiff::Timestamp::UNIX_EPOCH)
        .await
    {
        Ok(listed) => seat_venue_orders(account, listed, ops, read_model, journal).await,
        Err(e) => log::warn!("the venue would not list orders for {account}: {e}"),
    }
}

/// Seat what the venue holds on `account` that this root did not place, with
/// whether it still holds each order of ours it listed.
///
/// Every order the venue still holds (cancelable and not `replaced`), less every
/// order [`journaled_owner`] names. The journal is read after the listing, so an
/// order of ours listed before its ack folded is still named, by its ref.
///
/// A moved set is announced through the journal's waker: nothing was appended,
/// so no fold would otherwise wake and the rows would sit unseen until the next
/// order of ours.
async fn seat_venue_orders(
    account: &str,
    listed: Vec<OrderSnapshot>,
    ops: &dyn ReconcileOps,
    read_model: &ReadModel,
    journal: &NotifyingJournal,
) {
    let events = match journal.events_since(account, None).await {
        Ok(events) => events,
        Err(e) => {
            log::warn!("the journal would not read for {account}; venue orders not seated: {e}");
            return;
        }
    };
    let owner = journaled_owner(&events, |intent| ops.expected_ref(intent));
    let (mine, theirs): (Vec<_>, Vec<_>) = listed
        .into_iter()
        .partition(|order| owner(&order.order_id, order.ref_id.as_deref()).is_some());
    let foreign: Vec<_> = theirs.into_iter().filter(venue_holds).collect();
    let groups = mine
        .iter()
        .filter(|order| {
            order
                .legs
                .iter()
                .any(|leg| matches!(leg.role, Some(LegRole::Take | LegRole::Stop)))
        })
        .map(|order| (order.order_id.clone(), order.clone()))
        .collect();
    let pending = (mine.iter())
        .filter(|order| stadium::reconcile::cancel_pending(&order.state))
        .map(|order| order.order_id.clone())
        .collect();
    let mine = mine
        .iter()
        .map(|order| (order.order_id.clone(), venue_holds(order)))
        .collect();
    let moved = read_model.venue_held().set_ours(account, mine)
        | read_model.venue_held().set_cancel_pending(account, pending);
    let regrouped = read_model.venue_held().set_groups(account, groups);
    if read_model.venue_held().set_orders(account, foreign) || moved || regrouped {
        journal.wake(account);
    }
}

/// The intent of ours a listed order is, by the journal alone: an id an ack, a
/// replace or an adoption named, else the ref an intent's adapter stakes or a
/// replace or an adoption recorded. The ref is what names an order placed but
/// not yet acked (intent-before-wire: its `IntentReceived` is on file).
fn journaled_owner(
    events: &[stadium::event::Event],
    expected_ref: impl Fn(&OrderIntent) -> Option<String>,
) -> impl Fn(&str, Option<&str>) -> Option<uuid::Uuid> {
    use stadium::event::EventKind as K;
    let (mut by_id, mut by_ref) = (BTreeMap::new(), BTreeMap::new());
    for e in events {
        let (id, ref_id) = match &e.kind {
            K::IntentReceived { intent } => {
                (None, expected_ref(intent).map(|r| (r, intent.intent_id)))
            }
            K::OrderAcked {
                intent_id,
                order_id,
                ..
            } => (Some((order_id.clone(), *intent_id)), None),
            K::OrderReplaced {
                intent_id,
                new_order_id: order_id,
                new_ref: ref_id,
                ..
            }
            | K::OrderAdopted {
                intent_id,
                order_id,
                ref_id,
                ..
            } => (
                Some((order_id.clone(), *intent_id)),
                ref_id.clone().map(|r| (r, *intent_id)),
            ),
            _ => (None, None),
        };
        by_id.extend(id);
        by_ref.extend(ref_id);
    }
    move |order_id: &str, ref_id: Option<&str>| {
        by_id.get(order_id).or_else(|| by_ref.get(ref_id?)).copied()
    }
}

/// The intent a venue order adopts as, and the price it was asked at: a limit
/// or a stop on an equity, a future or an option; a bracket, OTO or OCO of one
/// tranche, read off its head's snapshot; a spread its adapter describes.
/// Refused where the venue says it takes no modify (`Asked::fixed`) or Taji's
/// model cannot hold the shape, never for who placed it.
///
/// # Errors
/// `Break` `not_adoptable`, naming what is missing.
pub(crate) fn adoption(snapshot: &OrderSnapshot) -> Result<(OrderKind, Decimal), TradingError> {
    use taji_brokerage::intent::{Exec, OcaMode, Stop, Tif, Tranche};
    let refused = |why: &str| TradingError::Break {
        word: Word::NotAdoptable,
        detail: format!("{} cannot be adopted: {why}", snapshot.order_id),
    };
    let asked = snapshot
        .asked
        .as_ref()
        .ok_or_else(|| refused("the venue does not say what it was asked"))?;
    if let Some(why) = &asked.fixed {
        return Err(refused(why));
    }
    if !snapshot.cancelable || snapshot.state == "replaced" {
        return Err(refused("the venue no longer works it"));
    }
    let tif = asked.tif.unwrap_or(Tif::Day);
    if !asked.legs.is_empty() {
        let net = asked
            .net
            .clone()
            .ok_or_else(|| refused("the venue does not state its net"))?;
        let price = net.signed().abs();
        let kind = OrderKind::Spread {
            legs: asked.legs.clone(),
            qty: asked.qty,
            net,
            tif,
            session: taji_brokerage::EquitySession::Regular,
            constraints: None,
            chase: None,
            exits: Vec::new(),
        };
        kind.validate().map_err(|e| refused(&e.to_string()))?;
        return Ok((kind, price));
    }
    if snapshot.legs.iter().filter(|l| l.role.is_none()).count() > 1 {
        return Err(refused("the venue does not describe its legs"));
    }
    let instrument = Instrument::of_symbol(&asked.symbol)
        .filter(|i| {
            matches!(
                i.class(),
                InstrumentClass::Equity | InstrumentClass::Future | InstrumentClass::Option
            )
        })
        .ok_or_else(|| {
            refused(&format!(
                "Taji does not read a {} order's symbol from this venue",
                InstrumentClass::of_symbol(&asked.symbol).wire()
            ))
        })?;
    // A plain order's one leg is unroled; a group names its entry, or has none (an OCO).
    let entry = (snapshot.legs.iter().all(|l| l.role.is_none())
        || snapshot.legs.iter().any(|l| l.role == Some(LegRole::Entry)))
    .then(|| match (asked.limit, asked.stop) {
        (Some(p), None) => Ok((Exec::Limit(p), p)),
        (None, Some(p)) => Ok((Exec::Stop(p), p)),
        (Some(_), Some(_)) => Err(refused("a stop-limit does not re-price")),
        (None, None) => Err(refused("a market order has no price to move")),
    })
    .transpose()?;
    let members: Vec<_> = snapshot
        .legs
        .iter()
        .filter(|l| matches!(l.role, Some(LegRole::Take | LegRole::Stop)))
        .collect();
    let tranches: std::collections::BTreeSet<u32> =
        members.iter().map(|l| l.tranche.unwrap_or(0)).collect();
    if tranches.len() > 1 {
        return Err(refused("a group of several tranches"));
    }
    let exits = if members.is_empty() {
        Vec::new()
    } else {
        let member = |role| members.iter().find(|l| l.role == Some(role));
        let stop = member(LegRole::Stop).ok_or_else(|| refused("an exit with no stop"))?;
        if stop.limit.is_some() {
            return Err(refused("a stop-limit exit"));
        }
        let stop = stop
            .price
            .ok_or_else(|| refused("the venue does not state its stop"))?;
        let take = member(LegRole::Take)
            .map(|l| {
                l.price
                    .ok_or_else(|| refused("the venue does not state its take"))
            })
            .transpose()?;
        vec![Tranche {
            qty: asked.qty,
            take,
            stop: Stop {
                price: stop,
                limit: None,
                adjust: None,
            },
            oca: OcaMode::default(),
        }]
    };
    // With no entry some leg is roled, so an exit is: the OCO's side is its members'.
    let (side, price) = match &entry {
        Some((_, price)) => (asked.side, *price),
        None => (members[0].side, exits[0].stop.price),
    };
    Ok((
        OrderKind::Order {
            instrument,
            side,
            qty: asked.qty,
            entry: entry.map(|(exec, _)| exec),
            exits,
            tif,
            session: taji_brokerage::EquitySession::Regular,
            notional: None,
            effect: asked.effect,
            constraints: None,
            chase: None,
        },
        price,
    ))
}

/// The filled quantity of a venue order's addressed member: for `at` `None`
/// its entry (the legs roled `Entry` or unroled), else the exit whose role and
/// tranche `at` names. A leg's `filled` counts where stated, else the sum of
/// its executions.
pub(crate) fn venue_filled(
    snapshot: &OrderSnapshot,
    at: Option<(usize, taji_brokerage::order::Leg)>,
) -> Decimal {
    use taji_brokerage::order::Leg;
    snapshot
        .legs
        .iter()
        .filter(|l| match (at, l.role) {
            (None, None | Some(LegRole::Entry)) => true,
            (Some((tranche, leg)), Some(role)) => {
                l.tranche.unwrap_or(0) as usize == tranche
                    && matches!(
                        (leg, role),
                        (Leg::Take, LegRole::Take) | (Leg::Stop, LegRole::Stop)
                    )
            }
            _ => false,
        })
        .map(|l| {
            l.filled
                .unwrap_or_else(|| l.executions.iter().map(|e| e.quantity).sum())
        })
        .sum()
}

/// Whether the venue still holds this order, not merely lists it.
///
/// A ref-staking adapter derives `cancelable` from a non-terminal state and keeps
/// `replaced` non-terminal so a reconcile pass never patches a replaced parent.
/// What the venue holds is the replacement, so a replaced order is nobody's row.
fn venue_holds(order: &OrderSnapshot) -> bool {
    order.cancelable && order.state != "replaced"
}

/// A pass's out-of-scope set as typed keys, each by its id's spelling: what the
/// venue holds that this root did not place. An option spelling with an impossible
/// date reads as the bare symbol.
fn out_of_scope(positions: &[stadium::reconcile::OutOfScopePosition]) -> Vec<VenuePosition> {
    positions
        .iter()
        .map(|p| VenuePosition {
            key: Instrument::of_symbol(&p.instrument_id).unwrap_or_else(|| Instrument::Equity {
                symbol: p.instrument_id.clone(),
            }),
            net: p.broker_qty,
            basis: p.avg_entry_price,
            mark: p.current_price,
            unconfirmed: p.unconfirmed,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use rust_decimal::Decimal;
    use std::future::Future;
    use std::pin::Pin;
    use taji_brokerage::error::BrokerageError;
    use taji_brokerage::execution::InstrumentPosition;

    /// A row id, as `<state_dir>/accounts/<id>.json` mints one.
    const ACCOUNT: &str = "first_paper_xxxx";

    /// A `Human` equity market buy, priced and stamped at compose time — the
    /// gate never prices from a feed.
    fn human_equity_intent(account: &str) -> taji_brokerage::intent::OrderIntent {
        use taji_brokerage::EquitySession;
        use taji_brokerage::intent::{Exec, Instrument, OrderIntent, Side, Tif};
        OrderIntent {
            hedge_ref: None,
            intent_id: uuid::Uuid::now_v7(),
            account: account.to_string(),
            source: OrderSource::Human,
            ref_price: Decimal::new(19000, 2),
            ref_price_asof: jiff::Timestamp::now(),
            kind: OrderKind::Order {
                instrument: Instrument::Equity {
                    symbol: "AAPL".into(),
                },
                side: Side::Buy,
                qty: Decimal::new(10, 0),
                entry: Some(Exec::Market),
                exits: vec![],
                tif: Tif::Day,
                session: EquitySession::Regular,
                notional: None,
                effect: None,
                constraints: None,
                chase: None,
            },
        }
    }

    fn sim_config(dir: &std::path::Path, account: &str) -> TradingConfig {
        TradingConfig {
            carry: None,
            state_dir: dir.to_path_buf(),
            vault: None,
            egress: taji_brokerage::egress::Egress::new(),
            accounts: vec![crate::config::AccountConfig {
                account: account.to_string(),
                arm: Arm::Sim,
                hash: String::new(),
                tail: String::new(),
            }],
            reconcile_cadence: std::time::Duration::from_secs(3600),
            seat_gates: Vec::new(),
        }
    }

    /// A sim arm whose `positions` answers `.1` for the first `.2` asks: a
    /// reconcile that cannot RUN.
    struct PositionsFail(
        Arc<dyn ExecutionOps>,
        fn() -> BrokerageError,
        std::sync::atomic::AtomicUsize,
    );

    impl ExecutionOps for PositionsFail {
        fn broker_id(&self) -> &'static str {
            self.0.broker_id()
        }
        fn capabilities(&self) -> taji_brokerage::capabilities::CapabilityMatrix {
            self.0.capabilities()
        }
        fn protection(&self) -> taji_brokerage::capabilities::ProtectionMatrix {
            self.0.protection()
        }
        fn expected_ref(&self, intent: &taji_brokerage::intent::OrderIntent) -> Option<String> {
            self.0.expected_ref(intent)
        }
        fn place_order(
            &self,
            token: &str,
            intent: &taji_brokerage::intent::OrderIntent,
        ) -> Pin<Box<dyn Future<Output = Result<OrderSnapshot, BrokerageError>> + Send + '_>>
        {
            self.0.place_order(token, intent)
        }
        fn order_status(
            &self,
            token: &str,
            order_id: &str,
        ) -> Pin<Box<dyn Future<Output = Result<OrderSnapshot, BrokerageError>> + Send + '_>>
        {
            self.0.order_status(token, order_id)
        }
        fn orders_since(
            &self,
            token: &str,
            account: &str,
            since: jiff::Timestamp,
        ) -> Pin<Box<dyn Future<Output = Result<Vec<OrderSnapshot>, BrokerageError>> + Send + '_>>
        {
            self.0.orders_since(token, account, since)
        }
        fn positions(
            &self,
            token: &str,
            account: &str,
        ) -> Pin<
            Box<dyn Future<Output = Result<Vec<InstrumentPosition>, BrokerageError>> + Send + '_>,
        > {
            use std::sync::atomic::Ordering::SeqCst;
            if self
                .2
                .try_update(SeqCst, SeqCst, |n| n.checked_sub(1))
                .is_ok()
            {
                let e = (self.1)();
                return Box::pin(async { Err(e) });
            }
            self.0.positions(token, account)
        }
        fn cancel_order(
            &self,
            token: &str,
            order_id: &str,
        ) -> Pin<Box<dyn Future<Output = Result<(), BrokerageError>> + Send + '_>> {
            self.0.cancel_order(token, order_id)
        }
        fn supports_replace(
            &self,
            class: taji_brokerage::InstrumentClass,
        ) -> taji_brokerage::capabilities::Tri {
            self.0.supports_replace(class)
        }
        fn replace_order(
            &self,
            token: &str,
            order_id: &str,
            req: &taji_brokerage::amend::ReplaceRequest,
        ) -> Pin<
            Box<
                dyn Future<Output = Result<taji_brokerage::amend::ReplaceAck, BrokerageError>>
                    + Send
                    + '_,
            >,
        > {
            self.0.replace_order(token, order_id, req)
        }
    }

    /// A venue that echoes no ref: the sim, staking none. `.1`, when set, holds
    /// each POST for one of its permits.
    struct Unstaked(Arc<dyn ExecutionOps>, Option<Arc<tokio::sync::Semaphore>>);

    impl ExecutionOps for Unstaked {
        fn broker_id(&self) -> &'static str {
            self.0.broker_id()
        }
        fn capabilities(&self) -> taji_brokerage::capabilities::CapabilityMatrix {
            self.0.capabilities()
        }
        fn protection(&self) -> taji_brokerage::capabilities::ProtectionMatrix {
            self.0.protection()
        }
        fn expected_ref(&self, _: &taji_brokerage::intent::OrderIntent) -> Option<String> {
            None
        }
        fn place_order(
            &self,
            token: &str,
            intent: &taji_brokerage::intent::OrderIntent,
        ) -> Pin<Box<dyn Future<Output = Result<OrderSnapshot, BrokerageError>> + Send + '_>>
        {
            let place = self.0.place_order(token, intent);
            let Some(gate) = self.1.clone() else {
                return place;
            };
            Box::pin(async move {
                gate.acquire().await.expect("never closed").forget();
                place.await
            })
        }
        fn order_status(
            &self,
            token: &str,
            order_id: &str,
        ) -> Pin<Box<dyn Future<Output = Result<OrderSnapshot, BrokerageError>> + Send + '_>>
        {
            self.0.order_status(token, order_id)
        }
        fn orders_since(
            &self,
            token: &str,
            account: &str,
            since: jiff::Timestamp,
        ) -> Pin<Box<dyn Future<Output = Result<Vec<OrderSnapshot>, BrokerageError>> + Send + '_>>
        {
            self.0.orders_since(token, account, since)
        }
        fn positions(
            &self,
            token: &str,
            account: &str,
        ) -> Pin<
            Box<dyn Future<Output = Result<Vec<InstrumentPosition>, BrokerageError>> + Send + '_>,
        > {
            self.0.positions(token, account)
        }
        fn cancel_order(
            &self,
            token: &str,
            order_id: &str,
        ) -> Pin<Box<dyn Future<Output = Result<(), BrokerageError>> + Send + '_>> {
            self.0.cancel_order(token, order_id)
        }
    }

    /// The boot after a kill mid-POST: `intent` on file with no ack, two minutes old.
    async fn booted_after_a_kill(
        dir: &std::path::Path,
        ops: Arc<dyn ExecutionOps>,
        intent: &OrderIntent,
    ) -> (Arc<TradingRoot>, Arc<NotifyingJournal>) {
        let journal = Arc::new(NotifyingJournal::in_memory());
        journal
            .append_money(&[stadium::event::NewEvent::new(
                ACCOUNT,
                jiff::Timestamp::now() - jiff::SignedDuration::from_secs(120),
                stadium::event::EventKind::IntentReceived {
                    intent: intent.clone(),
                },
            )])
            .await
            .unwrap();
        let root = TradingRoot::boot_with(
            &sim_config(dir, ACCOUNT),
            BTreeMap::from([(ACCOUNT.to_string(), ops)]),
            BTreeMap::new(),
            BTreeMap::new(),
            journal.clone(),
        )
        .await
        .unwrap();
        (root, journal)
    }

    fn resting_intent() -> OrderIntent {
        let mut intent = human_equity_intent(ACCOUNT);
        if let OrderKind::Order { entry, .. } = &mut intent.kind {
            *entry = Some(taji_brokerage::intent::Exec::Limit(Decimal::new(19000, 2)));
        }
        intent
    }

    /// The POST landed, the process died before its answer. Where the venue echoes the ref the
    /// reboot adopts the order, and nothing is posted again.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_kill_mid_post_is_adopted_off_the_echoed_ref() {
        let dir = tempfile::tempdir().unwrap();
        let (sim, ops) = crate::arms::sim_arm(None, None).unwrap();
        let intent = resting_intent();
        let placed = sim.place_order("", &intent).await.unwrap();
        let (root, journal) = booted_after_a_kill(dir.path(), ops, &intent).await;
        root.sighted(ACCOUNT).await.unwrap();
        let events = journal.events_since(ACCOUNT, None).await.unwrap();
        assert!(events.iter().any(|e| matches!(
            &e.kind,
            stadium::event::EventKind::OrderAcked { intent_id, order_id, .. }
                if *intent_id == intent.intent_id && *order_id == placed.order_id
        )));
        let listed = sim
            .orders_since("", ACCOUNT, jiff::Timestamp::UNIX_EPOCH)
            .await
            .unwrap();
        assert_eq!(listed.len(), 1, "posted once: {listed:?}");
    }

    /// Where it echoes none the intent ends unknown, never rejected, and the venue's order is on
    /// the account's venue-held rows from the first pass on, posted once.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_kill_mid_post_surfaces_the_venues_order_where_no_ref_echoes() {
        let dir = tempfile::tempdir().unwrap();
        let (sim, ops) = crate::arms::sim_arm(None, None).unwrap();
        let intent = resting_intent();
        let placed = sim.place_order("", &intent).await.unwrap();
        let (root, journal) =
            booted_after_a_kill(dir.path(), Arc::new(Unstaked(ops, None)), &intent).await;
        for _ in 0..4 {
            root.sighted(ACCOUNT).await.unwrap();
            let held = root.read_model().venue_held().orders(ACCOUNT);
            assert_eq!(held.len(), 1, "{held:?}");
            assert_eq!(held[0].order_id, placed.order_id);
        }
        let events = journal.events_since(ACCOUNT, None).await.unwrap();
        assert!(events.iter().any(|e| matches!(
            &e.kind,
            stadium::event::EventKind::OrderTerminated { intent_id, state, .. }
                if *intent_id == intent.intent_id
                    && *state == stadium::event::TerminalState::Unknown
        )));
        assert!(
            !events
                .iter()
                .any(|e| matches!(&e.kind, stadium::event::EventKind::IntentRejected { .. }))
        );
        let listed = sim
            .orders_since("", ACCOUNT, jiff::Timestamp::UNIX_EPOCH)
            .await
            .unwrap();
        assert_eq!(listed.len(), 1, "posted once: {listed:?}");
    }

    /// A root replaced while its POST is out, on a venue that echoes no ref:
    /// the venue's answer is acked on the old root's journal, so the next root
    /// replays the ack rather than writing the order lost.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_reboot_mid_post_keeps_the_ack() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(format!("{ACCOUNT}.jsonl"));
        let (sim, ops) = crate::arms::sim_arm(None, None).unwrap();
        let gate = Arc::new(tokio::sync::Semaphore::new(0));
        let held: Arc<dyn ExecutionOps> = Arc::new(Unstaked(ops.clone(), Some(gate.clone())));
        let boot = |ops: Arc<dyn ExecutionOps>| {
            let (config, path) = (sim_config(dir.path(), ACCOUNT), path.clone());
            async move {
                let (journal, unreadable) =
                    NotifyingJournal::on_disk(&BTreeMap::from([(ACCOUNT.to_string(), path)])).await;
                assert!(unreadable.is_empty(), "{unreadable:?}");
                let journal = Arc::new(journal);
                let root = TradingRoot::boot_with(
                    &config,
                    BTreeMap::from([(ACCOUNT.to_string(), ops)]),
                    BTreeMap::new(),
                    BTreeMap::new(),
                    journal.clone(),
                )
                .await
                .unwrap();
                (root, journal)
            }
        };
        let (first, _) = boot(held).await;
        let intent = resting_intent();
        let id = intent.intent_id;
        let handle = first.handle(ACCOUNT).unwrap().clone();
        let placing = tokio::spawn(async move { handle.submit_working(intent).await });
        first
            .handle(ACCOUNT)
            .unwrap()
            .await_filed(id)
            .await
            .unwrap();

        let quiescing = tokio::spawn({
            let first = first.clone();
            async move { first.quiesce().await }
        });
        tokio::time::sleep(std::time::Duration::from_millis(200)).await;
        gate.add_permits(1);
        quiescing.await.unwrap();
        let _ = placing.await.unwrap();
        drop(first);

        let (second, journal) = boot(Arc::new(Unstaked(ops, None))).await;
        second.sighted(ACCOUNT).await.unwrap();
        let events = journal.events_since(ACCOUNT, None).await.unwrap();
        assert!(
            events.iter().any(|e| matches!(
                &e.kind,
                stadium::event::EventKind::OrderAcked { intent_id, .. } if *intent_id == id
            )),
            "acked: {events:?}"
        );
        assert!(
            !events.iter().any(|e| matches!(
                &e.kind,
                stadium::event::EventKind::OrderTerminated { intent_id, .. } if *intent_id == id
            )),
            "not lost: {events:?}"
        );
        let listed = sim
            .orders_since("", ACCOUNT, jiff::Timestamp::UNIX_EPOCH)
            .await
            .unwrap();
        assert_eq!(listed.len(), 1, "posted once: {listed:?}");
    }

    /// A venue that stakes a ref but echoes none on its listing.
    struct Unechoed(Arc<dyn ExecutionOps>);

    impl ExecutionOps for Unechoed {
        fn broker_id(&self) -> &'static str {
            self.0.broker_id()
        }
        fn capabilities(&self) -> taji_brokerage::capabilities::CapabilityMatrix {
            self.0.capabilities()
        }
        fn protection(&self) -> taji_brokerage::capabilities::ProtectionMatrix {
            self.0.protection()
        }
        fn expected_ref(&self, intent: &taji_brokerage::intent::OrderIntent) -> Option<String> {
            self.0.expected_ref(intent)
        }
        fn place_order(
            &self,
            token: &str,
            intent: &taji_brokerage::intent::OrderIntent,
        ) -> Pin<Box<dyn Future<Output = Result<OrderSnapshot, BrokerageError>> + Send + '_>>
        {
            self.0.place_order(token, intent)
        }
        fn order_status(
            &self,
            token: &str,
            order_id: &str,
        ) -> Pin<Box<dyn Future<Output = Result<OrderSnapshot, BrokerageError>> + Send + '_>>
        {
            let status = self.0.order_status(token, order_id);
            Box::pin(async move { status.await.map(|o| OrderSnapshot { ref_id: None, ..o }) })
        }
        fn orders_since(
            &self,
            token: &str,
            account: &str,
            since: jiff::Timestamp,
        ) -> Pin<Box<dyn Future<Output = Result<Vec<OrderSnapshot>, BrokerageError>> + Send + '_>>
        {
            let listed = self.0.orders_since(token, account, since);
            Box::pin(async move {
                listed.await.map(|orders| {
                    orders
                        .into_iter()
                        .map(|o| OrderSnapshot { ref_id: None, ..o })
                        .collect()
                })
            })
        }
        fn positions(
            &self,
            token: &str,
            account: &str,
        ) -> Pin<
            Box<dyn Future<Output = Result<Vec<InstrumentPosition>, BrokerageError>> + Send + '_>,
        > {
            self.0.positions(token, account)
        }
        fn cancel_order(
            &self,
            token: &str,
            order_id: &str,
        ) -> Pin<Box<dyn Future<Output = Result<(), BrokerageError>> + Send + '_>> {
            self.0.cancel_order(token, order_id)
        }
    }

    /// The POST of a 10 AAPL market buy landed and filled, the process died before its answer:
    /// the root rebooted onto `wrap`'s venue.
    async fn booted_filled_while_down(
        dir: &std::path::Path,
        wrap: fn(Arc<dyn ExecutionOps>) -> Arc<dyn ExecutionOps>,
    ) -> Arc<TradingRoot> {
        let (sim, ops) = crate::arms::sim_arm(None, None).unwrap();
        let intent = human_equity_intent(ACCOUNT);
        let placed = sim.place_order("", &intent).await.unwrap();
        sim.order_status("", &placed.order_id).await.unwrap();
        let held = sim.positions("", ACCOUNT).await.unwrap();
        assert_eq!(held.len(), 1, "the venue filled it: {held:?}");
        // The venue's average entry price, which an adoption books.
        sim.set_positions(
            ACCOUNT,
            vec![InstrumentPosition {
                avg_entry_price: Some(Decimal::new(19000, 2)),
                ..held[0].clone()
            }],
        );
        booted_after_a_kill(dir, wrap(ops), &intent).await.0
    }

    fn aapl_rows(root: &TradingRoot) -> Vec<crate::read_model::BookRow> {
        root.read_model()
            .book(ACCOUNT)
            .into_iter()
            .filter(|row| row.symbol() == "AAPL")
            .collect()
    }

    /// [`booted_filled_while_down`]'s AAPL rows on each of five passes.
    async fn filled_while_down(
        wrap: fn(Arc<dyn ExecutionOps>) -> Arc<dyn ExecutionOps>,
    ) -> Vec<Vec<crate::read_model::BookRow>> {
        let dir = tempfile::tempdir().unwrap();
        let root = booted_filled_while_down(dir.path(), wrap).await;
        let mut passes = Vec::new();
        for _ in 0..5 {
            root.sighted(ACCOUNT).await.unwrap();
            passes.push(aapl_rows(&root));
        }
        passes
    }

    /// Where no ref echoes the lost intent claims the
    /// leg as a break, and the book still shows the 10 AAPL once, venue-held and unconfirmed.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_kill_mid_post_that_filled_stays_on_the_book_where_no_ref_echoes() {
        for (pass, rows) in filled_while_down(|ops| Arc::new(Unstaked(ops, None)))
            .await
            .iter()
            .enumerate()
        {
            assert_eq!(rows.len(), 1, "pass {pass}: {rows:?}");
            assert_eq!(rows[0].net, Decimal::new(10, 0), "pass {pass}");
            assert!(
                rows[0].venue_held && rows[0].unconfirmed,
                "pass {pass}: {rows:?}"
            );
        }
    }

    /// The operator adopts the confirmed break: the 10 AAPL become the book's own, unmarked, once.
    #[tokio::test(flavor = "multi_thread")]
    async fn an_unconfirmed_row_is_unmarked_once_its_break_is_adopted() {
        let dir = tempfile::tempdir().unwrap();
        let root = booted_filled_while_down(dir.path(), |ops| Arc::new(Unstaked(ops, None))).await;
        let claim = |root: &TradingRoot| {
            root.read_model()
                .breaks(ACCOUNT)
                .into_iter()
                .find(|b| b.kind == crate::read_model::BreakKind::UnconfirmedQuantity)
        };
        let mut confirmed = None;
        for _ in 0..5 {
            root.sighted(ACCOUNT).await.unwrap();
            confirmed = claim(&root).filter(|b| b.confirmed);
            if confirmed.is_some() {
                break;
            }
        }
        let confirmed = confirmed.expect("the lost intent's claim confirms");
        assert!(aapl_rows(&root)[0].unconfirmed);

        root.adopt_break(
            ACCOUNT,
            confirmed.break_id,
            "the fill was ours",
            Some(InstrumentClass::Equity),
        )
        .await
        .unwrap();
        root.sighted(ACCOUNT).await.unwrap();
        assert!(
            claim(&root).is_none(),
            "{:?}",
            root.read_model().breaks(ACCOUNT)
        );
        let rows = aapl_rows(&root);
        assert_eq!(rows.len(), 1, "{rows:?}");
        assert_eq!(rows[0].net, Decimal::new(10, 0));
        assert!(!rows[0].venue_held && !rows[0].unconfirmed, "{rows:?}");
    }

    /// A staked ref the venue never echoes proves nothing by its absence: the same row, marked.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_kill_mid_post_that_filled_is_unconfirmed_where_the_staked_ref_is_not_echoed() {
        for (pass, rows) in filled_while_down(|ops| Arc::new(Unechoed(ops)))
            .await
            .iter()
            .enumerate()
        {
            assert_eq!(rows.len(), 1, "pass {pass}: {rows:?}");
            assert_eq!(rows[0].net, Decimal::new(10, 0), "pass {pass}");
            assert!(
                rows[0].venue_held && rows[0].unconfirmed,
                "pass {pass}: {rows:?}"
            );
        }
    }

    /// Where the ref echoes (the sim) the reboot adopts the order and its
    /// fill: the 10 AAPL are ours, once, with no mark.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_kill_mid_post_that_filled_is_ours_where_the_ref_echoes() {
        for (pass, rows) in filled_while_down(|ops| ops).await.iter().enumerate() {
            assert_eq!(rows.len(), 1, "pass {pass}: {rows:?}");
            assert_eq!(rows[0].net, Decimal::new(10, 0), "pass {pass}");
            assert!(
                !rows[0].venue_held && !rows[0].unconfirmed,
                "pass {pass}: {rows:?}"
            );
        }
    }

    /// A pass whose only news is a venue-held row's `unconfirmed` clearing still wakes the
    /// window: no journal row moves with it.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_pass_that_only_clears_unconfirmed_wakes_the_window() {
        let dir = tempfile::tempdir().unwrap();
        let (sim, ops) = crate::arms::sim_arm(None, None).unwrap();
        sim.set_positions(
            ACCOUNT,
            vec![InstrumentPosition {
                instrument_id: "AAPL".into(),
                side_quantity: Decimal::new(10, 0),
                avg_entry_price: Some(Decimal::new(19000, 2)),
                current_price: None,
            }],
        );
        let root = TradingRoot::boot_with(
            &sim_config(dir.path(), ACCOUNT),
            BTreeMap::from([(ACCOUNT.to_string(), ops)]),
            BTreeMap::new(),
            BTreeMap::new(),
            Arc::new(NotifyingJournal::in_memory()),
        )
        .await
        .unwrap();
        root.sighted(ACCOUNT).await.unwrap();
        // The mark an earlier pass left, as one a lost AAPL intent had named.
        let held = root.read_model().venue_held();
        let marked = held
            .positions(ACCOUNT)
            .into_iter()
            .map(|p| VenuePosition {
                unconfirmed: true,
                ..p
            })
            .collect();
        held.set_positions(ACCOUNT, marked);
        assert!(aapl_rows(&root)[0].unconfirmed);

        let mut window = root.subscribe();
        root.sighted(ACCOUNT).await.unwrap();
        let rows = aapl_rows(&root);
        assert!(rows[0].venue_held && !rows[0].unconfirmed, "{rows:?}");
        assert!(
            window
                .try_recv()
                .is_ok_and(|woke| woke.accounts == [ACCOUNT.to_string()]),
            "the window heard nothing of the cleared mark"
        );
    }

    /// One row's boot reconcile erroring must not fell the whole root, sim
    /// included: the failing row drops with its reason; the rest boot.
    #[tokio::test]
    async fn boot_keeps_sim_when_one_rows_reconcile_errors() {
        let dir = tempfile::tempdir().unwrap();
        let mut config = sim_config(dir.path(), "taji_sim");
        let mut bad = config.accounts[0].clone();
        bad.account = ACCOUNT.to_string();
        config.accounts.push(bad);
        let (_, sim) = crate::arms::sim_arm(None, None).unwrap();
        let (_, other) = crate::arms::sim_arm(None, None).unwrap();
        let brokers = BTreeMap::from([
            ("taji_sim".to_string(), sim),
            (
                ACCOUNT.to_string(),
                Arc::new(PositionsFail(
                    other,
                    || BrokerageError::Provider("venue down".into()),
                    usize::MAX.into(),
                )) as Arc<dyn ExecutionOps>,
            ),
        ]);

        let root = TradingRoot::boot_with(
            &config,
            brokers,
            BTreeMap::new(),
            BTreeMap::new(),
            Arc::new(NotifyingJournal::in_memory()),
        )
        .await
        .expect("one row's reconcile error must not refuse the root");

        assert!(root.handle("taji_sim").is_some(), "sim booted");
        assert!(root.handle(ACCOUNT).is_none(), "the bad row got no actor");
        assert!(root.arm(ACCOUNT).is_none(), "the bad row has no arm");
        let why = root.unbound().get(ACCOUNT).expect("the bad row is named");
        assert!(why.starts_with("reconcile: "), "{why}");
    }

    /// What the journal took before a quiesce
    /// is in the quiet root's read model, though the read loop the quiesce
    /// aborts never ran to refold it.
    #[tokio::test]
    async fn quiesce_refolds_what_the_journal_took() {
        let dir = tempfile::tempdir().unwrap();
        let entry = breakout();
        let config = TradingConfig {
            seat_gates: vec![entry.clone()],
            ..sim_config(dir.path(), ACCOUNT)
        };
        let (_, ops) = crate::arms::sim_arm(None, None).unwrap();
        let root = TradingRoot::boot_with(
            &config,
            BTreeMap::from([(ACCOUNT.to_string(), ops)]),
            BTreeMap::new(),
            BTreeMap::new(),
            Arc::new(NotifyingJournal::in_memory()),
        )
        .await
        .unwrap();
        assert!(root.read_model().positions(ACCOUNT).is_empty());

        // One thread and no await between: the read loop never sees the append.
        root.journal()
            .append_money(&holds_ten(&entry))
            .await
            .unwrap();
        root.quiesce().await;

        let positions = root.read_model().positions(ACCOUNT);
        assert_eq!(
            positions.len(),
            1,
            "the quiet root holds the fill: {positions:?}"
        );
    }

    /// A root a parked seat still holds is
    /// closed before the next one replays its journal. Once quiet it hands out
    /// no handle and no broker, its tasks end, its exits go quiet and its
    /// journal refuses an append, so nothing reaches the file the next root
    /// folds.
    #[tokio::test(flavor = "multi_thread")]
    async fn quiesce_closes_the_old_root() {
        let dir = tempfile::tempdir().unwrap();
        let config = sim_config(dir.path(), "taji_sim");
        let (_, sim) = crate::arms::sim_arm(None, None).unwrap();
        let path = dir.path().join("taji_sim.jsonl");
        let (journal, unreadable) =
            NotifyingJournal::on_disk(&BTreeMap::from([("taji_sim".to_string(), path.clone())]))
                .await;
        assert!(unreadable.is_empty(), "{unreadable:?}");
        let root = TradingRoot::boot_with(
            &config,
            BTreeMap::from([("taji_sim".to_string(), sim)]),
            BTreeMap::new(),
            BTreeMap::new(),
            Arc::new(journal),
        )
        .await
        .unwrap();
        assert!(root.handle("taji_sim").is_some());
        assert!(!root.tasks.is_empty(), "a booted root runs its loops");

        root.quiesce().await;

        assert!(root.is_quiet());
        assert!(root.handle("taji_sim").is_none(), "no handle once quiet");
        assert!(root.broker("taji_sim").is_err(), "no broker once quiet");
        assert!(root.exits.quiet(), "its exits are quiet");
        let written = std::fs::read(&path).unwrap();
        let appended = root
            .journal()
            .append_money(&[stadium::event::NewEvent::new(
                "taji_sim".to_string(),
                jiff::Timestamp::now(),
                stadium::event::EventKind::Halted {
                    scope: stadium::halt::HaltScope::Global,
                    taxonomy: stadium::halt::HaltTaxonomy::Other,
                    reason: "after quiesce".into(),
                },
            )])
            .await;
        assert!(appended.is_err(), "a drained journal refuses: {appended:?}");
        assert_eq!(std::fs::read(&path).unwrap(), written, "nothing written");
        for _ in 0..200 {
            if root.tasks.iter().all(AbortHandle::is_finished) {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        assert!(
            root.tasks.iter().all(AbortHandle::is_finished),
            "every loop of the quiet root ended"
        );
    }

    /// A root over `ACCOUNT` as a stand-in's paper row with no vault, a venue
    /// read and a push, whose reconcile `positions` answers `refuse` once.
    async fn refused_once(
        dir: &std::path::Path,
        refuse: fn() -> BrokerageError,
    ) -> (TradingConfig, Arc<TradingRoot>) {
        let mut config = sim_config(dir, ACCOUNT);
        config.accounts[0].arm = Arm::Venue {
            venue: crate::venues::standin::first(),
            env: crate::config::Env::Paper,
        };
        config.carry = Some(Carry::hub(Hub::quiet(tokio::runtime::Handle::current())));
        let (_, ops) = crate::arms::sim_arm(None, None).unwrap();
        let ops = Arc::new(PositionsFail(ops, refuse, 1.into())) as Arc<dyn ExecutionOps>;
        let reads = Arc::new(FeeCounting(0.into())) as Arc<dyn VenueReads>;
        let root = TradingRoot::boot_with(
            &config,
            BTreeMap::from([(ACCOUNT.to_string(), ops)]),
            BTreeMap::from([(ACCOUNT.to_string(), reads)]),
            BTreeMap::from([(ACCOUNT.to_string(), broadcast::channel(1).1)]),
            Arc::new(NotifyingJournal::in_memory()),
        )
        .await
        .unwrap();
        (config, root)
    }

    /// A venue answering each row's boot reconcile 429 must not leave every row
    /// unbound until a relaunch. The refused row's arm carries, and the reboot
    /// after its wait binds it.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_rate_limited_row_binds_on_the_reboot_after_its_wait() {
        let dir = tempfile::tempdir().unwrap();
        let (mut config, a) = refused_once(dir.path(), || BrokerageError::RateLimited {
            retry_after_ms: 50,
        })
        .await;
        assert!(a.arm(ACCOUNT).is_none(), "the refused row is not bound");
        assert_eq!(a.rate_limited(), Some(std::time::Duration::from_millis(50)));
        let why = &a.unbound()[ACCOUNT];
        assert!(
            why.starts_with("reconcile: rate limited; rebinds after "),
            "{why}"
        );
        assert_eq!(a.waiting().collect::<Vec<_>>(), [ACCOUNT]);
        assert!(a.retryable().is_empty(), "its wait reboots it, not a probe");
        let carry = a.carry();
        assert!(
            carry.brokers.contains_key(ACCOUNT)
                && carry.venue_reads.contains_key(ACCOUNT)
                && carry.wakes.contains_key(ACCOUNT),
            "the whole arm carries"
        );

        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        config.carry = Some(a.carry());
        let b = TradingRoot::boot(&config).await.unwrap();
        assert!(b.arm(ACCOUNT).is_some(), "{:?}", b.unbound());
        assert!(b.unbound().is_empty(), "{:?}", b.unbound());
    }

    /// A rotation or an unlink of one record
    /// carried nothing, so every other row booted anew. The record's rows
    /// leave every map, a waiting row's whole arm included; every other row
    /// keeps its arm, its venue read and its wake; a row no longer on disk
    /// goes.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_carry_without_a_row_keeps_every_other_arm() {
        let dir = tempfile::tempdir().unwrap();
        let (_, root) = refused_once(dir.path(), || BrokerageError::RateLimited {
            retry_after_ms: 50,
        })
        .await;
        assert_eq!(root.waiting().collect::<Vec<_>>(), [ACCOUNT]);
        let hub = root.hub().clone();
        let carry = root
            .carry()
            .arm("taji_sim", crate::config::Armed::sim(&hub))
            .arm("first_live_xxxx", crate::config::Armed::sim(&hub))
            .arm("gone_xxxx", crate::config::Armed::sim(&hub));
        let row = |id: &str, brokerage, record: &str| crate::Account {
            id: id.to_string(),
            ..crate::Account::new(
                brokerage,
                false,
                String::new(),
                String::new(),
                String::new(),
                record.to_string(),
                &[],
            )
        };
        let first = crate::Brokerage::of(crate::venues::standin::first());
        let rows = [
            row(ACCOUNT, first, "first"),
            row("taji_sim", crate::Brokerage::Sim, ""),
            row("first_live_xxxx", first, "first-live"),
        ];

        let kept = carry.without_record("first", &rows);
        let others = ["first_live_xxxx", "taji_sim"];
        assert_eq!(kept.accounts().collect::<Vec<_>>(), others);
        assert_eq!(kept.venue_reads.keys().collect::<Vec<_>>(), others);
        assert_eq!(kept.wakes.keys().collect::<Vec<_>>(), others);
        assert!(Arc::ptr_eq(&kept.hub, &hub), "the hub carries");
    }

    /// Any other refusal names no wait, so nothing reboots for it: the row is
    /// a probe's to retry, and no part of its arm carries, so the probe's arm
    /// is the only one on its key.
    #[tokio::test(flavor = "multi_thread")]
    async fn an_auth_refusal_names_no_wait() {
        let dir = tempfile::tempdir().unwrap();
        let (_, root) =
            refused_once(dir.path(), || BrokerageError::Auth("token revoked".into())).await;
        assert!(root.unbound().contains_key(ACCOUNT));
        assert_eq!(root.rate_limited(), None);
        assert_eq!(root.retryable().iter().collect::<Vec<_>>(), [ACCOUNT]);
        let carry = root.carry();
        assert!(carry.accounts().next().is_none(), "nothing carried");
        assert!(carry.venue_reads.is_empty(), "no venue read carried");
        assert!(carry.wakes.is_empty(), "no wake carried");
    }

    /// A sign re-seating the root while the vault is locked must not drop the
    /// bound paper row on the vault's re-read. A carried arm binds
    /// with no vault at all, on the broker the previous root held.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_carried_venue_arm_binds_with_no_vault() {
        let dir = tempfile::tempdir().unwrap();
        let mut config = sim_config(dir.path(), ACCOUNT);
        config.accounts[0].arm = Arm::Venue {
            venue: crate::venues::standin::first(),
            env: crate::config::Env::Paper,
        };
        config.carry = Some(Carry::hub(Hub::quiet(tokio::runtime::Handle::current())));
        let (_, ops) = crate::arms::sim_arm(None, None).unwrap();
        let a = TradingRoot::boot_with(
            &config,
            BTreeMap::from([(ACCOUNT.to_string(), ops)]),
            BTreeMap::new(),
            BTreeMap::new(),
            Arc::new(NotifyingJournal::in_memory()),
        )
        .await
        .unwrap();

        config.carry = Some(a.carry());
        let b = TradingRoot::boot(&config).await.unwrap();
        assert!(b.arm(ACCOUNT).is_some(), "{:?}", b.unbound());
        assert!(b.unbound().is_empty(), "{:?}", b.unbound());
        assert!(Arc::ptr_eq(&b.brokers[ACCOUNT], &a.brokers[ACCOUNT]));

        drop(a);
        let outcome = b
            .handle(ACCOUNT)
            .unwrap()
            .submit_working(human_equity_intent(ACCOUNT))
            .await
            .expect("the carried account's actor answers");
        assert!(
            !matches!(outcome, stadium::actor::SubmitOutcome::Rejected(_)),
            "{outcome:?}"
        );
    }

    /// The sim's reads, with every `orders_since` counted: one per pass.
    struct Counting(
        stadium::reconcile_ops::ReconcileView,
        Arc<std::sync::atomic::AtomicUsize>,
    );

    impl ReconcileOps for Counting {
        fn broker_id(&self) -> &'static str {
            self.0.broker_id()
        }
        fn expected_ref(&self, intent: &taji_brokerage::intent::OrderIntent) -> Option<String> {
            self.0.expected_ref(intent)
        }
        fn order_status(
            &self,
            token: &str,
            order_id: &str,
        ) -> Pin<Box<dyn Future<Output = Result<OrderSnapshot, BrokerageError>> + Send + '_>>
        {
            self.0.order_status(token, order_id)
        }
        fn orders_since(
            &self,
            token: &str,
            account: &str,
            since: jiff::Timestamp,
        ) -> Pin<Box<dyn Future<Output = Result<Vec<OrderSnapshot>, BrokerageError>> + Send + '_>>
        {
            self.1.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            self.0.orders_since(token, account, since)
        }
        fn positions(
            &self,
            token: &str,
            account: &str,
        ) -> Pin<
            Box<dyn Future<Output = Result<Vec<InstrumentPosition>, BrokerageError>> + Send + '_>,
        > {
            self.0.positions(token, account)
        }
    }

    /// The sim's order flow, with every `orders_since` counted.
    struct Listings(Arc<dyn ExecutionOps>, Arc<std::sync::atomic::AtomicUsize>);

    impl ExecutionOps for Listings {
        fn broker_id(&self) -> &'static str {
            self.0.broker_id()
        }
        fn capabilities(&self) -> taji_brokerage::capabilities::CapabilityMatrix {
            self.0.capabilities()
        }
        fn expected_ref(&self, intent: &taji_brokerage::intent::OrderIntent) -> Option<String> {
            self.0.expected_ref(intent)
        }
        fn place_order(
            &self,
            token: &str,
            intent: &taji_brokerage::intent::OrderIntent,
        ) -> Pin<Box<dyn Future<Output = Result<OrderSnapshot, BrokerageError>> + Send + '_>>
        {
            self.0.place_order(token, intent)
        }
        fn order_status(
            &self,
            token: &str,
            order_id: &str,
        ) -> Pin<Box<dyn Future<Output = Result<OrderSnapshot, BrokerageError>> + Send + '_>>
        {
            self.0.order_status(token, order_id)
        }
        fn orders_since(
            &self,
            token: &str,
            account: &str,
            since: jiff::Timestamp,
        ) -> Pin<Box<dyn Future<Output = Result<Vec<OrderSnapshot>, BrokerageError>> + Send + '_>>
        {
            self.1.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            self.0.orders_since(token, account, since)
        }
        fn positions(
            &self,
            token: &str,
            account: &str,
        ) -> Pin<
            Box<dyn Future<Output = Result<Vec<InstrumentPosition>, BrokerageError>> + Send + '_>,
        > {
            self.0.positions(token, account)
        }
        fn cancel_order(
            &self,
            token: &str,
            order_id: &str,
        ) -> Pin<Box<dyn Future<Output = Result<(), BrokerageError>> + Send + '_>> {
            self.0.cancel_order(token, order_id)
        }
    }

    /// A root on the sim at a one-hour cadence, its listings counted.
    async fn counted_root(
        dir: &std::path::Path,
    ) -> (Arc<TradingRoot>, Arc<std::sync::atomic::AtomicUsize>) {
        let (_, sim) = crate::arms::sim_arm(None, None).unwrap();
        let listings = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let ops = Arc::new(Listings(sim, listings.clone())) as Arc<dyn ExecutionOps>;
        let root = TradingRoot::boot_with(
            &sim_config(dir, ACCOUNT),
            BTreeMap::from([(ACCOUNT.to_string(), ops)]),
            BTreeMap::new(),
            BTreeMap::new(),
            Arc::new(NotifyingJournal::in_memory()),
        )
        .await
        .unwrap();
        (root, listings)
    }

    /// A buy limit far under the market: it rests.
    fn resting_limit() -> taji_brokerage::intent::OrderIntent {
        let mut intent = human_equity_intent(ACCOUNT);
        if let OrderKind::Order { entry, .. } = &mut intent.kind {
            *entry = Some(taji_brokerage::intent::Exec::Limit(Decimal::ONE));
        }
        intent
    }

    /// Wait until `count` exceeds `floor`, failing after `within`.
    async fn exceeds(
        count: &std::sync::atomic::AtomicUsize,
        floor: usize,
        within: std::time::Duration,
    ) {
        let deadline = tokio::time::Instant::now() + within;
        while count.load(std::sync::atomic::Ordering::SeqCst) <= floor {
            assert!(
                tokio::time::Instant::now() < deadline,
                "no more than {floor} within {within:?}"
            );
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
    }

    #[tokio::test]
    async fn a_write_answer_triggers_a_pass() {
        let dir = tempfile::tempdir().unwrap();
        let (root, listings) = counted_root(dir.path()).await;
        let before = listings.load(std::sync::atomic::Ordering::SeqCst);
        root.handle(ACCOUNT)
            .unwrap()
            .submit_working(resting_limit())
            .await
            .unwrap();
        exceeds(&listings, before, std::time::Duration::from_secs(1)).await;
    }

    #[tokio::test]
    async fn without_a_push_the_cadence_is_one_second_while_an_order_works() {
        let dir = tempfile::tempdir().unwrap();
        let (root, listings) = counted_root(dir.path()).await;
        let before = listings.load(std::sync::atomic::Ordering::SeqCst);
        root.handle(ACCOUNT)
            .unwrap()
            .submit_working(resting_limit())
            .await
            .unwrap();
        exceeds(&listings, before, std::time::Duration::from_secs(1)).await;
        let after_write = listings.load(std::sync::atomic::Ordering::SeqCst);
        exceeds(
            &listings,
            after_write + 1,
            std::time::Duration::from_millis(2500),
        )
        .await;
    }

    /// A pass lists the account's orders once: the same
    /// listing feeds the pass and seats the venue-held orders.
    #[tokio::test]
    async fn one_order_listing_per_pass() {
        use stadium::event::{EventKind, NewEvent};
        let dir = tempfile::tempdir().unwrap();
        let journal = Arc::new(NotifyingJournal::in_memory());
        let halt = Arc::new(HaltController::new(
            journal.clone(),
            dir.path().to_path_buf(),
            Clock::Wall,
        ));
        let read_model = Arc::new(ReadModel::new(
            crate::journal::reads(&journal),
            halt.clone(),
            vec![ACCOUNT.to_string()],
            Arc::new(VenueHeld::default()),
        ));
        let (_, sim) = crate::arms::sim_arm(None, None).unwrap();
        let intent = resting_limit();
        let placed = sim.place_order(SESSION_TOKEN, &intent).await.unwrap();
        let at = jiff::Timestamp::now();
        journal
            .append_money(&[
                NewEvent::new(
                    ACCOUNT,
                    at,
                    EventKind::IntentReceived {
                        intent: intent.clone(),
                    },
                ),
                NewEvent::new(
                    ACCOUNT,
                    at,
                    EventKind::OrderAcked {
                        native_id: None,
                        intent_id: intent.intent_id,
                        broker: "sim".into(),
                        order_id: placed.order_id,
                    },
                ),
            ])
            .await
            .unwrap();
        tokio::time::sleep(std::time::Duration::from_millis(2)).await;
        let listings = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let refresh = Arc::new(Notify::new());
        let _driver = spawn_reconcile_driver(
            ACCOUNT.to_string(),
            journal,
            Arc::new(Counting(
                stadium::reconcile_ops::ReconcileView::new(sim),
                listings.clone(),
            )),
            Clock::Wall,
            halt,
            Arc::new(AccountSources::default()),
            std::time::Duration::from_secs(3600),
            read_model.clone(),
            None,
            None,
            None,
            refresh.clone(),
        );

        let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(3);
        while read_model.venue_held().as_of(ACCOUNT).is_none() {
            assert!(tokio::time::Instant::now() < deadline, "no pass seated");
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        assert_eq!(listings.load(std::sync::atomic::Ordering::SeqCst), 1);
    }

    /// With the stream up, a pass woken by a fill can read Alpaca's order short of it and leave a
    /// break pending, and the next pass would wait out the streamed minute. A pending break is
    /// polled every second, stream or none.
    #[tokio::test]
    async fn a_pending_break_is_polled_every_second_under_a_stream() {
        use stadium::event::{EventKind, NewEvent};
        let dir = tempfile::tempdir().unwrap();
        let journal = Arc::new(NotifyingJournal::in_memory());
        let halt = Arc::new(HaltController::new(
            journal.clone(),
            dir.path().to_path_buf(),
            Clock::Wall,
        ));
        let read_model = Arc::new(ReadModel::new(
            crate::journal::reads(&journal),
            halt.clone(),
            vec![ACCOUNT.to_string()],
            Arc::new(VenueHeld::default()),
        ));
        let (sim_broker, sim) = crate::arms::sim_arm(None, None).unwrap();
        let intent = resting_limit();
        let placed = sim.place_order(SESSION_TOKEN, &intent).await.unwrap();
        let at = jiff::Timestamp::now();
        journal
            .append_money(&[
                NewEvent::new(
                    ACCOUNT,
                    at,
                    EventKind::IntentReceived {
                        intent: intent.clone(),
                    },
                ),
                NewEvent::new(
                    ACCOUNT,
                    at,
                    EventKind::OrderAcked {
                        native_id: None,
                        intent_id: intent.intent_id,
                        broker: "sim".into(),
                        order_id: placed.order_id,
                    },
                ),
            ])
            .await
            .unwrap();
        let held = human_equity_intent(ACCOUNT);
        let id = held.intent_id;
        journal
            .append_money(
                &[
                    EventKind::IntentReceived { intent: held },
                    EventKind::OrderAcked {
                        native_id: None,
                        intent_id: id,
                        broker: "sim".into(),
                        order_id: "held".into(),
                    },
                    EventKind::LegFilled {
                        intent_id: id,
                        broker: "sim".into(),
                        order_id: "held".into(),
                        instrument_id: "AAPL".into(),
                        side: taji_brokerage::intent::Side::Buy,
                        price: Decimal::new(190, 0),
                        quantity: Decimal::new(10, 0),
                        fee: None,
                        fee_in_kind: None,
                        execution_id: "held".into(),
                        fill_source: taji_brokerage::FillSource::BrokerWire,
                        role: None,
                        tranche: None,
                    },
                    EventKind::OrderTerminated {
                        intent_id: id,
                        order_id: "held".into(),
                        state: stadium::event::TerminalState::Filled,
                        terminal_source: stadium::event::TerminalSource::BrokerWire,
                        broker: "sim".into(),
                        why: None,
                    },
                ]
                .map(|k| NewEvent::new(ACCOUNT, at, k)),
            )
            .await
            .unwrap();
        // The venue holds one more share than the book: the resting buy's fill, which its
        // order read does not show yet.
        sim_broker.set_positions(
            ACCOUNT,
            vec![InstrumentPosition {
                instrument_id: "AAPL".into(),
                side_quantity: Decimal::new(11, 0),
                avg_entry_price: None,
                current_price: None,
            }],
        );
        tokio::time::sleep(std::time::Duration::from_millis(2)).await;
        let listings = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let (_stream, wake) = broadcast::channel(1);
        let _driver = spawn_reconcile_driver(
            ACCOUNT.to_string(),
            journal,
            Arc::new(Counting(
                stadium::reconcile_ops::ReconcileView::new(sim),
                listings.clone(),
            )),
            Clock::Wall,
            halt,
            Arc::new(AccountSources::default()),
            std::time::Duration::from_secs(3600),
            read_model,
            None,
            None,
            Some(wake),
            Arc::new(Notify::new()),
        );
        exceeds(&listings, 2, std::time::Duration::from_millis(3500)).await;
    }

    /// An adopt checks the break against the positions the last pass seated,
    /// not a fresh venue read: the venue moving after the pass is the next
    /// pass's to see.
    #[tokio::test(flavor = "multi_thread")]
    async fn adopt_break_reads_the_seated_positions_not_the_venue() {
        let dir = tempfile::tempdir().unwrap();
        let entry = breakout();
        let config = TradingConfig {
            seat_gates: vec![entry.clone()],
            ..sim_config(dir.path(), ACCOUNT)
        };
        let journal = Arc::new(NotifyingJournal::in_memory());
        journal.append_money(&holds_ten(&entry)).await.unwrap();
        let boot = || async {
            let (sim, ops) = crate::arms::sim_arm(None, None).unwrap();
            let root = TradingRoot::boot_with(
                &config,
                BTreeMap::from([(ACCOUNT.to_string(), ops)]),
                BTreeMap::new(),
                BTreeMap::new(),
                journal.clone(),
            )
            .await
            .unwrap();
            (root, sim)
        };
        drop(boot().await);
        tokio::time::sleep(std::time::Duration::from_millis(2)).await;
        let (root, sim) = boot().await;
        let [row] = root.read_model().breaks(ACCOUNT).try_into().unwrap();
        root.sighted(ACCOUNT).await.expect("a pass");

        // The venue now holds what the journal claims; the seated read says none.
        sim.set_positions(
            ACCOUNT,
            vec![InstrumentPosition {
                instrument_id: "F".into(),
                side_quantity: Decimal::new(10, 0),
                avg_entry_price: None,
                current_price: None,
            }],
        );
        root.adopt_break(ACCOUNT, row.break_id, "the venue is right", None)
            .await
            .expect("the seated read still matches the sighting");
    }

    /// An order of ours the venue lists between its place and its ack (intent
    /// on file, no ack) is never venue-held, so adoption mints no second
    /// intent for it.
    #[tokio::test(flavor = "multi_thread")]
    async fn an_unacked_order_of_ours_is_neither_venue_held_nor_adopted() {
        let dir = tempfile::tempdir().unwrap();
        let journal = Arc::new(NotifyingJournal::in_memory());
        let (_sim, ops) = crate::arms::sim_arm(None, None).unwrap();
        let root = TradingRoot::boot_with(
            &sim_config(dir.path(), ACCOUNT),
            BTreeMap::from([(ACCOUNT.to_string(), ops.clone())]),
            BTreeMap::new(),
            BTreeMap::new(),
            journal.clone(),
        )
        .await
        .unwrap();
        let intent = OrderIntent {
            intent_id: uuid::Uuid::now_v7(),
            account: ACCOUNT.to_string(),
            source: OrderSource::Human,
            ref_price: Decimal::new(200, 0),
            ref_price_asof: jiff::Timestamp::now(),
            kind: OrderKind::Order {
                instrument: Instrument::Equity {
                    symbol: "AMD".into(),
                },
                side: taji_brokerage::intent::Side::Buy,
                qty: Decimal::new(5, 0),
                entry: Some(taji_brokerage::intent::Exec::Limit(Decimal::new(200, 0))),
                exits: Vec::new(),
                tif: taji_brokerage::intent::Tif::Day,
                session: taji_brokerage::EquitySession::Regular,
                notional: None,
                effect: None,
                constraints: None,
                chase: None,
            },
            hedge_ref: None,
        };
        // Intent-before-wire, then the wire; the ack never lands.
        journal
            .append_money(&[stadium::event::NewEvent::new(
                ACCOUNT,
                jiff::Timestamp::now(),
                stadium::event::EventKind::IntentReceived {
                    intent: intent.clone(),
                },
            )])
            .await
            .unwrap();
        let placed = ops.place_order(SESSION_TOKEN, &intent).await.unwrap();
        // A listing seated before any pass could ack it, as the driver seats one.
        let view = stadium::reconcile_ops::ReconcileView::new(ops.clone());
        let listed = view
            .orders_since(SESSION_TOKEN, ACCOUNT, jiff::Timestamp::UNIX_EPOCH)
            .await
            .unwrap();
        seat_venue_orders(ACCOUNT, listed, &view, root.read_model(), &journal).await;

        assert!(
            root.read_model().venue_orders(ACCOUNT).is_empty(),
            "{:?}",
            root.read_model().venue_orders(ACCOUNT)
        );
        let adopted = root
            .adopt_venue_order(ACCOUNT, &placed.order_id, "a race")
            .await;
        assert!(
            matches!(
                adopted,
                Err(TradingError::Break {
                    word: Word::NotWorking,
                    ..
                })
            ),
            "{adopted:?}"
        );
        let minted = journal
            .events_since(ACCOUNT, None)
            .await
            .unwrap()
            .iter()
            .filter(|e| matches!(e.kind, stadium::event::EventKind::IntentReceived { .. }))
            .count();
        assert_eq!(minted, 1, "no second intent");
    }

    /// The sim, refusing every listing with the error while the flag is up,
    /// every listing counted.
    struct Limited(
        stadium::reconcile_ops::ReconcileView,
        Arc<std::sync::atomic::AtomicBool>,
        Arc<std::sync::atomic::AtomicUsize>,
        fn() -> BrokerageError,
    );

    fn rate_limited() -> BrokerageError {
        BrokerageError::RateLimited {
            retry_after_ms: 60_000,
        }
    }

    impl ReconcileOps for Limited {
        fn broker_id(&self) -> &'static str {
            self.0.broker_id()
        }
        fn expected_ref(&self, intent: &taji_brokerage::intent::OrderIntent) -> Option<String> {
            self.0.expected_ref(intent)
        }
        fn order_status(
            &self,
            token: &str,
            order_id: &str,
        ) -> Pin<Box<dyn Future<Output = Result<OrderSnapshot, BrokerageError>> + Send + '_>>
        {
            self.0.order_status(token, order_id)
        }
        fn orders_since(
            &self,
            token: &str,
            account: &str,
            since: jiff::Timestamp,
        ) -> Pin<Box<dyn Future<Output = Result<Vec<OrderSnapshot>, BrokerageError>> + Send + '_>>
        {
            self.2.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            if self.1.load(std::sync::atomic::Ordering::SeqCst) {
                let e = (self.3)();
                return Box::pin(async { Err(e) });
            }
            self.0.orders_since(token, account, since)
        }
        fn positions(
            &self,
            token: &str,
            account: &str,
        ) -> Pin<
            Box<dyn Future<Output = Result<Vec<InstrumentPosition>, BrokerageError>> + Send + '_>,
        > {
            self.0.positions(token, account)
        }
    }

    /// A driver over [`Limited`] refusing with `refuse` at `cadence`: its read
    /// model, the refused flag, the listing count, the refresh and the
    /// journal's wakes.
    #[allow(clippy::type_complexity)] // six handles, destructured at each call
    fn limited_driver(
        dir: &std::path::Path,
        cadence: std::time::Duration,
        refuse: fn() -> BrokerageError,
    ) -> (
        Arc<ReadModel>,
        Arc<std::sync::atomic::AtomicBool>,
        Arc<std::sync::atomic::AtomicUsize>,
        Arc<Notify>,
        broadcast::Receiver<crate::journal::JournalAppend>,
        AbortHandle,
    ) {
        let journal = Arc::new(NotifyingJournal::in_memory());
        let wakes = journal.subscribe();
        let halt = Arc::new(HaltController::new(
            journal.clone(),
            dir.to_path_buf(),
            Clock::Wall,
        ));
        let read_model = Arc::new(ReadModel::new(
            crate::journal::reads(&journal),
            halt.clone(),
            vec![ACCOUNT.to_string()],
            Arc::new(VenueHeld::default()),
        ));
        let (_, sim) = crate::arms::sim_arm(None, None).unwrap();
        let limited = Arc::new(std::sync::atomic::AtomicBool::new(true));
        let listings = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let refresh = Arc::new(Notify::new());
        let driver = spawn_reconcile_driver(
            ACCOUNT.to_string(),
            journal,
            Arc::new(Limited(
                stadium::reconcile_ops::ReconcileView::new(sim),
                limited.clone(),
                listings.clone(),
                refuse,
            )),
            Clock::Wall,
            halt,
            Arc::new(AccountSources::default()),
            cadence,
            read_model.clone(),
            None,
            None,
            None,
            refresh.clone(),
        );
        (read_model, limited, listings, refresh, wakes, driver)
    }

    /// A refused listing is not asked again before its release, whatever the
    /// cadence or a refresh says.
    #[tokio::test(start_paused = true)]
    async fn a_rate_limited_pass_waits_for_its_release_before_reading_again() {
        let dir = tempfile::tempdir().unwrap();
        let (_read_model, _limited, listings, refresh, _wakes, _driver) =
            limited_driver(dir.path(), std::time::Duration::from_secs(1), rate_limited);
        let count = || listings.load(std::sync::atomic::Ordering::SeqCst);
        tokio::time::sleep(std::time::Duration::from_millis(1_500)).await;
        assert_eq!(count(), 1, "the first pass was refused");
        refresh.notify_one();
        tokio::time::sleep(std::time::Duration::from_secs(58)).await;
        assert_eq!(count(), 1, "nothing asked inside the 60 s release");
        tokio::time::sleep(std::time::Duration::from_secs(2)).await;
        assert_eq!(count(), 2, "asked again once it freed");
    }

    /// A release shorter than the cadence still waits the cadence: passing at
    /// each release held two TradeStation SIM rows' shared read budgets at
    /// their cap (2026-11-19).
    #[tokio::test(start_paused = true)]
    async fn a_rate_limited_pass_waits_for_its_cadence_too() {
        let dir = tempfile::tempdir().unwrap();
        let cadence = std::time::Duration::from_secs(5);
        let (_read_model, _limited, listings, _refresh, _wakes, _driver) =
            limited_driver(dir.path(), cadence, || BrokerageError::RateLimited {
                retry_after_ms: 1_000,
            });
        tokio::time::sleep(std::time::Duration::from_secs(10)).await;
        let asked = listings.load(std::sync::atomic::Ordering::SeqCst);
        assert!(
            (1..=10 / 5 + 1).contains(&asked),
            "{asked} listings in 10 s"
        );
    }

    /// A venue that rate limits the listing: the pass ends, `paused_until` is
    /// seated, and a refresh's pass at its release clears it.
    #[tokio::test(start_paused = true)]
    async fn a_rate_limited_pass_seats_paused_until_and_a_good_pass_clears_it() {
        let dir = tempfile::tempdir().unwrap();
        let (read_model, limited, _listings, refresh, _wakes, _driver) = limited_driver(
            dir.path(),
            std::time::Duration::from_secs(3600),
            rate_limited,
        );
        let held = read_model.venue_held();
        let until = |want: bool| async move {
            let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(61);
            while held.paused_until(ACCOUNT).is_some() != want {
                assert!(tokio::time::Instant::now() < deadline, "paused != {want}");
                tokio::time::sleep(std::time::Duration::from_millis(10)).await;
            }
        };

        refresh.notify_one();
        until(true).await;
        assert!(
            held.as_of(ACCOUNT).is_none(),
            "the limited pass seated nothing"
        );

        limited.store(false, std::sync::atomic::Ordering::SeqCst);
        refresh.notify_one();
        until(false).await;
        assert!(
            held.as_of(ACCOUNT).is_some(),
            "the good pass seated the venue"
        );
    }

    /// A venue whose listing fails: `refresh_failed` holds the failure,
    /// the journal wakes once across two failing passes, and a good pass
    /// clears it.
    #[tokio::test(start_paused = true)]
    async fn a_failed_listing_seats_refresh_failed_once_per_outage() {
        let dir = tempfile::tempdir().unwrap();
        let (read_model, limited, listings, refresh, mut wakes, _driver) =
            limited_driver(dir.path(), std::time::Duration::from_secs(3600), || {
                BrokerageError::Provider("venue down".into())
            });
        let held = read_model.venue_held();
        for pass in 1..=2 {
            refresh.notify_one();
            while listings.load(std::sync::atomic::Ordering::SeqCst) < pass {
                tokio::time::sleep(std::time::Duration::from_millis(10)).await;
            }
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        let (_, why) = held.refresh_failed(ACCOUNT).expect("the failure is seated");
        assert!(why.contains("venue down"), "{why}");
        assert!(wakes.try_recv().is_ok(), "the outage woke the journal");
        assert!(wakes.try_recv().is_err(), "once across two failing passes");

        limited.store(false, std::sync::atomic::Ordering::SeqCst);
        refresh.notify_one();
        while held.refresh_failed(ACCOUNT).is_some() {
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
    }

    /// A driver whose pass panics latches a Global halt and reads failed,
    /// rather than leaving the account trading on a book nothing reconciles.
    #[tokio::test(start_paused = true)]
    async fn a_panicked_reconcile_driver_halts_trading_and_reads_failed() {
        let dir = tempfile::tempdir().unwrap();
        let (read_model, _limited, _listings, _refresh, _wakes, _driver) =
            limited_driver(dir.path(), std::time::Duration::from_secs(3600), || {
                panic!("a venue answer the pass cannot read")
            });
        for _ in 0..100 {
            if read_model.halt(&HaltScope::Global).is_halted() {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        assert_eq!(
            read_model
                .halt(&HaltScope::Global)
                .blocking
                .map(|(_, taxonomy)| taxonomy),
            Some(HaltTaxonomy::VenueRelayStopped),
            "the dead driver halts every order"
        );
        let (_, why) = read_model
            .venue_held()
            .refresh_failed(ACCOUNT)
            .expect("the account reads failed");
        assert!(why.contains("reconcile"), "{why}");
    }

    /// A pass reserved by a vertical filled unevenly then cancelled journals
    /// nothing else on the account, so the account reads failed with the
    /// reason, not recovered, and keeps its last out-of-scope set.
    #[tokio::test(start_paused = true)]
    async fn a_reserved_pass_seats_refresh_failed_and_keeps_the_out_of_scope_set() {
        use stadium::event::{EventKind, NewEvent, TerminalSource, TerminalState};
        use taji_brokerage::intent::{Leg, NetPrice, Side, Tif};
        let dir = tempfile::tempdir().unwrap();
        let journal = Arc::new(NotifyingJournal::in_memory());
        let halt = Arc::new(HaltController::new(
            journal.clone(),
            dir.path().to_path_buf(),
            Clock::Wall,
        ));
        let read_model = Arc::new(ReadModel::new(
            crate::journal::reads(&journal),
            halt.clone(),
            vec![ACCOUNT.to_string()],
            Arc::new(VenueHeld::default()),
        ));
        let legs = ["SPY261218C00500000", "SPY261218C00510000"];
        let mut intent = human_equity_intent(ACCOUNT);
        intent.kind = OrderKind::Spread {
            legs: legs
                .iter()
                .zip([Side::Buy, Side::Sell])
                .map(|(id, side)| Leg {
                    instrument: Instrument::of_symbol(id).unwrap(),
                    side,
                    ratio: 1,
                    effect: None,
                })
                .collect(),
            qty: Decimal::new(5, 0),
            net: NetPrice::Debit(Decimal::new(250, 2)),
            tif: Tif::Day,
            session: taji_brokerage::EquitySession::Regular,
            constraints: None,
            chase: None,
            exits: vec![],
        };
        let iid = intent.intent_id;
        let at = jiff::Timestamp::now();
        let row = |kind| NewEvent::new(ACCOUNT, at, kind);
        let fill = |id: &str, side, qty| {
            row(EventKind::LegFilled {
                intent_id: iid,
                broker: "sim".into(),
                order_id: "v1".into(),
                instrument_id: id.into(),
                side,
                price: Decimal::ONE,
                quantity: Decimal::new(qty, 0),
                fee: None,
                fee_in_kind: None,
                execution_id: format!("e-{id}"),
                fill_source: taji_brokerage::FillSource::BrokerWire,
                role: None,
                tranche: None,
            })
        };
        journal
            .append_money(&[
                row(EventKind::IntentReceived { intent }),
                row(EventKind::OrderAcked {
                    native_id: None,
                    intent_id: iid,
                    broker: "sim".into(),
                    order_id: "v1".into(),
                }),
                fill(legs[0], Side::Buy, 2),
                fill(legs[1], Side::Sell, 1),
                row(EventKind::OrderTerminated {
                    intent_id: iid,
                    order_id: "v1".into(),
                    state: TerminalState::Canceled,
                    terminal_source: TerminalSource::BrokerWire,
                    broker: "sim".into(),
                    why: None,
                }),
            ])
            .await
            .unwrap();
        let held = read_model.venue_held();
        let theirs = VenuePosition {
            key: Instrument::Equity {
                symbol: "MSFT".into(),
            },
            net: Decimal::ONE,
            basis: None,
            mark: None,
            unconfirmed: false,
        };
        held.set_positions(ACCOUNT, vec![theirs.clone()]);
        let (_, sim) = crate::arms::sim_arm(None, None).unwrap();
        let _driver = spawn_reconcile_driver(
            ACCOUNT.to_string(),
            journal,
            Arc::new(stadium::reconcile_ops::ReconcileView::new(sim)),
            Clock::Wall,
            halt,
            Arc::new(AccountSources::default()),
            std::time::Duration::from_secs(3600),
            read_model.clone(),
            None,
            None,
            None,
            Arc::new(Notify::new()),
        );
        while held.as_of(ACCOUNT).is_none() {
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        let (_, why) = held
            .refresh_failed(ACCOUNT)
            .expect("the reserved pass reads failed");
        assert!(why.contains(&iid.to_string()), "{why}");
        assert_eq!(held.positions(ACCOUNT), vec![theirs]);
    }

    /// A venue whose money read answers, stamped with its ask's count, or
    /// refuses as IB's 322 did.
    struct Refusing(
        Arc<std::sync::atomic::AtomicBool>,
        Arc<std::sync::atomic::AtomicUsize>,
    );

    impl VenueReads for Refusing {
        fn money(
            &self,
            _: &str,
        ) -> Pin<Box<dyn Future<Output = Result<taji_brokerage::Money, BrokerageError>> + Send + '_>>
        {
            let refused = self.0.load(std::sync::atomic::Ordering::SeqCst);
            Box::pin(async move {
                let asked = self.1.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1;
                if refused {
                    return Err(BrokerageError::Provider(
                        "322: Maximum number of account summary requests exceeded".into(),
                    ));
                }
                Ok(taji_brokerage::Money {
                    cash: None,
                    equity: "1000.00".into(),
                    buying_power: Some("4000.00".into()),
                    regt_buying_power: None,
                    options_buying_power: None,
                    non_marginable_buying_power: None,
                    maintenance_margin: None,
                    options_level: None,
                    shorting_enabled: None,
                    asof_utc: i64::try_from(asked).unwrap(),
                })
            })
        }

        fn clock(
            &self,
        ) -> Pin<
            Box<
                dyn Future<Output = Result<Option<taji_brokerage::VenueClock>, BrokerageError>>
                    + Send
                    + '_,
            >,
        > {
            Box::pin(async { Ok(None) })
        }
    }

    /// A venue answered the account 322 every pass while
    /// `refresh_failed` stayed null, so stale money read fresh. A refused
    /// money read seats `refresh_failed` with the venue's words, once per
    /// outage, and the money keeps its own `asof_utc`; the listing still
    /// seats positions, stamps `as_of` and reconciles a working order; a good
    /// pass clears the failure.
    #[tokio::test(start_paused = true)]
    async fn a_refused_money_read_seats_refresh_failed_and_keeps_the_listing() {
        use stadium::event::{EventKind, NewEvent};
        use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
        let dir = tempfile::tempdir().unwrap();
        let journal = Arc::new(NotifyingJournal::in_memory());
        let halt = Arc::new(HaltController::new(
            journal.clone(),
            dir.path().to_path_buf(),
            Clock::Wall,
        ));
        let read_model = Arc::new(ReadModel::new(
            crate::journal::reads(&journal),
            halt.clone(),
            vec![ACCOUNT.to_string()],
            Arc::new(VenueHeld::default()),
        ));
        let (_, sim) = crate::arms::sim_arm(None, None).unwrap();
        let intent = resting_limit();
        let placed = sim.place_order(SESSION_TOKEN, &intent).await.unwrap();
        let at = jiff::Timestamp::now();
        journal
            .append_money(&[
                NewEvent::new(
                    ACCOUNT,
                    at,
                    EventKind::IntentReceived {
                        intent: intent.clone(),
                    },
                ),
                NewEvent::new(
                    ACCOUNT,
                    at,
                    EventKind::OrderAcked {
                        native_id: None,
                        intent_id: intent.intent_id,
                        broker: "sim".into(),
                        order_id: placed.order_id.clone(),
                    },
                ),
            ])
            .await
            .unwrap();
        let (refused, asked) = (
            Arc::new(AtomicBool::new(false)),
            Arc::new(AtomicUsize::new(0)),
        );
        let refresh = Arc::new(Notify::new());
        let _driver = spawn_reconcile_driver(
            ACCOUNT.to_string(),
            journal,
            Arc::new(stadium::reconcile_ops::ReconcileView::new(sim)),
            Clock::Wall,
            halt,
            Arc::new(AccountSources::default()),
            std::time::Duration::from_secs(3600),
            read_model.clone(),
            Some(Arc::new(Refusing(refused.clone(), asked.clone()))),
            None,
            None,
            refresh.clone(),
        );
        let pass = || async {
            let before = asked.load(Ordering::SeqCst);
            refresh.notify_one();
            while asked.load(Ordering::SeqCst) == before {
                tokio::time::sleep(std::time::Duration::from_millis(10)).await;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        };
        let held = read_model.venue_held();

        let money_asof = || read_model.money().get(ACCOUNT).0.map(|m| m.asof_utc);

        while asked.load(Ordering::SeqCst) == 0 {
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        let good = held.as_of(ACCOUNT).expect("the good pass is stamped");
        assert_eq!(held.refresh_failed(ACCOUNT), None);
        assert_eq!(money_asof(), Some(1));

        refused.store(true, Ordering::SeqCst);
        pass().await;
        let (at, why) = held.refresh_failed(ACCOUNT).expect("the refusal is seated");
        assert!(why.contains("322"), "{why}");
        pass().await;
        assert_eq!(
            held.refresh_failed(ACCOUNT).map(|(at, _)| at),
            Some(at),
            "the outage's first failure"
        );
        assert_eq!(money_asof(), Some(1), "the money keeps its own asof");
        let listed = held.as_of(ACCOUNT).expect("stamped");
        assert!(listed > good, "the listing stamps as_of");
        assert!(held.seated(ACCOUNT).is_some(), "positions seated");
        assert_eq!(
            held.holds(ACCOUNT, &placed.order_id),
            Some(true),
            "the working order reconciled"
        );

        refused.store(false, Ordering::SeqCst);
        pass().await;
        assert_eq!(held.refresh_failed(ACCOUNT), None);
        assert_eq!(money_asof(), Some(4));
        assert!(held.as_of(ACCOUNT).expect("stamped") > listed);
    }

    #[tokio::test(start_paused = true)]
    async fn the_first_reconcile_pass_seats_money_before_the_cadence() {
        use std::sync::atomic::{AtomicBool, AtomicUsize};
        let dir = tempfile::tempdir().unwrap();
        let journal = Arc::new(NotifyingJournal::in_memory());
        let halt = Arc::new(HaltController::new(
            journal.clone(),
            dir.path().to_path_buf(),
            Clock::Wall,
        ));
        let read_model = Arc::new(ReadModel::new(
            crate::journal::reads(&journal),
            halt.clone(),
            vec![ACCOUNT.to_string()],
            Arc::new(VenueHeld::default()),
        ));
        let (_, sim) = crate::arms::sim_arm(None, None).unwrap();
        let (_tx, rx) = broadcast::channel(8);
        let (refused, asked) = (
            Arc::new(AtomicBool::new(false)),
            Arc::new(AtomicUsize::new(0)),
        );
        let _driver = spawn_reconcile_driver(
            ACCOUNT.to_string(),
            journal,
            Arc::new(stadium::reconcile_ops::ReconcileView::new(sim)),
            Clock::Wall,
            halt,
            Arc::new(AccountSources::default()),
            std::time::Duration::from_secs(60),
            read_model.clone(),
            Some(Arc::new(Refusing(refused, asked))),
            None,
            Some(rx),
            Arc::new(Notify::new()),
        );
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        assert!(
            read_model.money().get(ACCOUNT).0.is_some(),
            "money should be seated on the initial pass before the 60s cadence"
        );
    }

    /// A driver at `at` over an empty sim venue, whose journal holds `source`'s
    /// XSP put spread expiring 2026-07-06 (a Monday), filled and held: its
    /// read model and journal.
    async fn expiring_spread_driver(
        dir: &std::path::Path,
        at: &str,
        source: OrderSource,
    ) -> (Arc<ReadModel>, Arc<NotifyingJournal>, AbortHandle) {
        use stadium::event::{EventKind, NewEvent, TerminalSource, TerminalState};
        use taji_brokerage::intent::{Leg, NetPrice, Side, Tif};
        let journal = Arc::new(NotifyingJournal::in_memory());
        let halt = Arc::new(HaltController::new(
            journal.clone(),
            dir.to_path_buf(),
            Clock::Wall,
        ));
        let read_model = Arc::new(ReadModel::new(
            crate::journal::reads(&journal),
            halt.clone(),
            vec![ACCOUNT.to_string()],
            Arc::new(VenueHeld::default()),
        ));
        let legs = ["XSP260706P00480000", "XSP260706P00470000"];
        let mut intent = human_equity_intent(ACCOUNT);
        intent.source = source.clone();
        intent.kind = OrderKind::Spread {
            legs: legs
                .iter()
                .zip([Side::Sell, Side::Buy])
                .map(|(id, side)| Leg {
                    instrument: Instrument::of_symbol(id).unwrap(),
                    side,
                    ratio: 1,
                    effect: None,
                })
                .collect(),
            qty: Decimal::ONE,
            net: NetPrice::Credit(Decimal::new(95, 2)),
            tif: Tif::Day,
            session: taji_brokerage::EquitySession::Regular,
            constraints: None,
            chase: None,
            exits: vec![],
        };
        let iid = intent.intent_id;
        let filled: jiff::Timestamp = "2026-07-06T14:30:00Z".parse().unwrap();
        let row = |kind| NewEvent::new(ACCOUNT, filled, kind);
        let fill = |id: &str, side| {
            row(EventKind::LegFilled {
                intent_id: iid,
                broker: "sim".into(),
                order_id: "v1".into(),
                instrument_id: id.into(),
                side,
                price: Decimal::ONE,
                quantity: Decimal::ONE,
                fee: None,
                fee_in_kind: None,
                execution_id: format!("e-{id}"),
                fill_source: taji_brokerage::FillSource::BrokerWire,
                role: None,
                tranche: None,
            })
        };
        journal
            .append_money(&[
                row(EventKind::IntentReceived { intent }),
                row(EventKind::OrderAcked {
                    native_id: None,
                    intent_id: iid,
                    broker: "sim".into(),
                    order_id: "v1".into(),
                }),
                fill(legs[0], Side::Sell),
                fill(legs[1], Side::Buy),
                row(EventKind::OrderTerminated {
                    intent_id: iid,
                    order_id: "v1".into(),
                    state: TerminalState::Filled,
                    terminal_source: TerminalSource::BrokerWire,
                    broker: "sim".into(),
                    why: None,
                }),
            ])
            .await
            .unwrap();
        let clock = Arc::new(stadium::clock::VirtualClock::new(at.parse().unwrap()));
        let (_, sim) = crate::arms::sim_arm(None, None).unwrap();
        let driver = spawn_reconcile_driver(
            ACCOUNT.to_string(),
            journal.clone(),
            Arc::new(stadium::reconcile_ops::ReconcileView::new(sim)),
            Clock::Virtual(clock),
            halt,
            Arc::new(AccountSources::from_pairs([(
                ACCOUNT.to_string(),
                source_key(&source),
            )])),
            std::time::Duration::from_secs(3600),
            read_model.clone(),
            None,
            None,
            None,
            Arc::new(Notify::new()),
        );
        (read_model, journal, driver)
    }

    /// The spread expired at Monday's close and the venue dropped its legs:
    /// the first pass after the close journals the expiry as a settlement,
    /// rather than holding the legs until Tuesday's open and adopting their
    /// absence then as a discrepancy.
    #[tokio::test(start_paused = true)]
    async fn the_reconcile_driver_settles_an_expired_spread_after_the_close() {
        let dir = tempfile::tempdir().unwrap();
        let (read_model, journal, _driver) =
            expiring_spread_driver(dir.path(), "2026-07-06T20:05:00Z", OrderSource::Human).await;
        let settled = || async {
            journal
                .events_since(ACCOUNT, None)
                .await
                .unwrap()
                .into_iter()
                .filter(|e| {
                    matches!(
                        &e.kind,
                        stadium::event::EventKind::PositionAdjusted {
                            body: stadium::event::AdjustmentBody::ComboSettlement { .. },
                            ..
                        }
                    )
                })
                .count()
        };
        let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(10);
        while settled().await == 0 {
            assert!(
                tokio::time::Instant::now() < deadline,
                "no settlement journaled"
            );
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        tokio::time::sleep(std::time::Duration::from_secs(7200)).await;
        assert_eq!(settled().await, 1, "settled once");
        assert!(
            read_model
                .projections(ACCOUNT)
                .await
                .unwrap()
                .positions(ACCOUNT)
                .is_empty(),
            "the book is flat"
        );
    }

    /// Past Tuesday's open the expiry is still unsettled: the seat that
    /// holds it halts as overdue.
    #[tokio::test(start_paused = true)]
    async fn an_expiry_unsettled_past_the_next_open_halts_its_seat_overdue() {
        let dir = tempfile::tempdir().unwrap();
        let seat = OrderSource::Seat("desk/condor".into());
        let (read_model, _journal, _driver) =
            expiring_spread_driver(dir.path(), "2026-07-07T14:00:00Z", seat.clone()).await;
        let scope = HaltScope::Source(source_key(&seat));
        for _ in 0..100 {
            if read_model.halt(&scope).is_halted() {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        assert_eq!(
            read_model
                .halt(&scope)
                .blocking
                .map(|(_, taxonomy)| taxonomy),
            Some(HaltTaxonomy::SettlementOverdue)
        );
    }

    /// A seat's gate row on [`ACCOUNT`] trading F, as its
    /// plugin writes it.
    fn breakout() -> crate::config::SeatGate {
        use stadium::gate::{SourceConfig, allow_entry, position_limit_key};
        use taji_brokerage::InstrumentClass;
        let ten = Decimal::new(10, 0);
        crate::config::SeatGate {
            source: OrderSource::Seat("desk/breakout".into()),
            account: ACCOUNT.to_string(),
            gate: SourceConfig {
                kill: false,
                max_intents_per_minute: 30,
                notional_cap: Decimal::new(1_000, 0),
                allow: [
                    InstrumentClass::Equity,
                    InstrumentClass::Option,
                    InstrumentClass::Future,
                    InstrumentClass::Crypto,
                ]
                .map(|class| allow_entry(ACCOUNT, class))
                .to_vec(),
                position_limits: [(position_limit_key(ACCOUNT, "F"), ten)].into(),
                max_contracts: ten,
                max_future_contracts: ten,
                max_ref_price_age_ms: 5_000,
                capped_only: false,
                hours: None,
            },
        }
    }

    /// `entry` bought and holds ten F, which the sim venue does not.
    fn holds_ten(entry: &crate::config::SeatGate) -> [stadium::event::NewEvent; 4] {
        holds(
            &entry.source,
            "F",
            Decimal::new(10, 0),
            Decimal::new(12, 0),
            jiff::Timestamp::now(),
        )
    }

    /// `source` bought `qty` `symbol` at `price` at `at`, one filled order.
    fn holds(
        source: &OrderSource,
        symbol: &str,
        qty: Decimal,
        price: Decimal,
        at: jiff::Timestamp,
    ) -> [stadium::event::NewEvent; 4] {
        use stadium::event::{EventKind, NewEvent, TerminalSource, TerminalState};
        use taji_brokerage::EquitySession;
        use taji_brokerage::FillSource;
        use taji_brokerage::intent::{Exec, Instrument, OrderIntent, Side, Tif};
        let id = uuid::Uuid::now_v7();
        [
            EventKind::IntentReceived {
                intent: OrderIntent {
                    hedge_ref: None,
                    intent_id: id,
                    account: ACCOUNT.to_string(),
                    source: source.clone(),
                    ref_price: price,
                    ref_price_asof: at,
                    kind: OrderKind::Order {
                        instrument: Instrument::Equity {
                            symbol: symbol.into(),
                        },
                        side: Side::Buy,
                        qty,
                        entry: Some(Exec::Market),
                        exits: vec![],
                        tif: Tif::Day,
                        session: EquitySession::Regular,
                        notional: None,
                        effect: None,
                        constraints: None,
                        chase: None,
                    },
                },
            },
            EventKind::OrderAcked {
                native_id: None,
                intent_id: id,
                broker: "sim".into(),
                order_id: "o1".into(),
            },
            EventKind::LegFilled {
                intent_id: id,
                broker: "sim".into(),
                order_id: "o1".into(),
                instrument_id: symbol.into(),
                side: Side::Buy,
                price,
                quantity: qty,
                fee: None,
                fee_in_kind: None,
                execution_id: "e1".into(),
                fill_source: FillSource::BrokerWire,
                role: None,
                tranche: None,
            },
            EventKind::OrderTerminated {
                intent_id: id,
                order_id: "o1".into(),
                state: TerminalState::Filled,
                terminal_source: TerminalSource::BrokerWire,
                broker: "sim".into(),
                why: None,
            },
        ]
        .map(|k| NewEvent::new(ACCOUNT, at, k))
    }

    /// Poll `root`'s halt on `scope` until it reads `want`, for up to `within`.
    async fn held(root: &TradingRoot, scope: &HaltScope, want: bool, within: std::time::Duration) {
        let deadline = tokio::time::Instant::now() + within;
        while root.read_model().halt(scope).blocking.is_some() != want {
            assert!(tokio::time::Instant::now() < deadline, "halted != {want}");
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
    }

    /// A seat's position the venue does not hold: the driver's confirming
    /// pass halts the seat, and the pass after the operator adopts lifts it.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_seat_break_confirmed_mid_session_halts_the_seat() {
        let dir = tempfile::tempdir().unwrap();
        let entry = breakout();
        let config = TradingConfig {
            reconcile_cadence: std::time::Duration::from_millis(200),
            seat_gates: vec![entry.clone()],
            ..sim_config(dir.path(), ACCOUNT)
        };
        let (_, sim) = crate::arms::sim_arm(None, None).unwrap();
        let root = TradingRoot::boot_with(
            &config,
            BTreeMap::from([(ACCOUNT.to_string(), sim)]),
            BTreeMap::new(),
            BTreeMap::new(),
            Arc::new(NotifyingJournal::in_memory()),
        )
        .await
        .unwrap();
        root.journal()
            .append_money(&holds_ten(&entry))
            .await
            .unwrap();

        let seat = HaltScope::Source(source_key(&entry.source));
        let within = std::time::Duration::from_secs(10);
        held(&root, &seat, true, within).await;
        assert_eq!(
            root.read_model().halt(&seat).blocking.map(|(s, _)| s),
            Some(seat.clone())
        );
        let human = HaltScope::Source(source_key(&OrderSource::Human));
        assert!(!root.read_model().halt(&human).is_halted());

        let [row] = root.read_model().breaks(ACCOUNT).try_into().unwrap();
        root.adopt_break(ACCOUNT, row.break_id, "the venue is right", None)
            .await
            .unwrap();
        held(&root, &seat, false, within).await;
    }

    /// 100 AMD bought at 100 the day before a 1-for-10 reverse split ex today:
    /// the venue lists 10 at 1,000, and reconcile journals the split as a ratio
    /// adjustment, so the book holds 10 at a basis of 1,000, not 100.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_reverse_split_is_journaled_as_a_ratio_adjustment() {
        let dir = tempfile::tempdir().unwrap();
        let config = TradingConfig {
            carry: Some(Carry::hub(crate::hub::tests::hub_over(
                crate::hub::tests::FakeStream::new(),
            ))),
            reconcile_cadence: std::time::Duration::from_millis(200),
            ..sim_config(dir.path(), ACCOUNT)
        };
        let now = jiff::Timestamp::now();
        let journal = Arc::new(NotifyingJournal::in_memory());
        journal
            .append_money(&holds(
                &OrderSource::Human,
                "AMD",
                Decimal::ONE_HUNDRED,
                Decimal::ONE_HUNDRED,
                now - jiff::SignedDuration::from_hours(24),
            ))
            .await
            .unwrap();
        let (sim, ops) = crate::arms::sim_arm(None, None).unwrap();
        sim.set_positions(
            ACCOUNT,
            vec![InstrumentPosition {
                instrument_id: "AMD".into(),
                side_quantity: Decimal::TEN,
                avg_entry_price: Some(Decimal::new(1_000, 0)),
                current_price: None,
            }],
        );
        let hub = config.carry.as_ref().unwrap().hub.clone();
        let today = now.in_tz("America/New_York").unwrap().date().to_string();
        crate::hub::reference::hold_actions(
            &hub,
            &"equity:AMD".parse().unwrap(),
            &[("split", "reverse", &today, (10, 1))],
        );
        let root = TradingRoot::boot_with(
            &config,
            BTreeMap::from([(ACCOUNT.to_string(), ops)]),
            BTreeMap::new(),
            BTreeMap::new(),
            journal,
        )
        .await
        .unwrap();

        let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(10);
        let amd = loop {
            let held = (root.read_model().account(ACCOUNT).unwrap().positions)
                .into_iter()
                .find(|p| p.instrument.id() == "AMD" && p.qty == Decimal::TEN);
            if let Some(p) = held {
                break p;
            }
            assert!(tokio::time::Instant::now() < deadline, "never adopted");
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        };
        assert_eq!(amd.basis, Some(Decimal::new(1_000, 0)), "{amd:?}");
    }

    /// A seat still broken at a relaunch boots halted, naming the break,
    /// and adopting it lifts the halt at once rather than on the next cadence.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_seat_broken_at_relaunch_boots_halted_and_adopt_lifts_at_once() {
        let dir = tempfile::tempdir().unwrap();
        let entry = breakout();
        let config = TradingConfig {
            reconcile_cadence: std::time::Duration::from_secs(3600),
            seat_gates: vec![entry.clone()],
            ..sim_config(dir.path(), ACCOUNT)
        };
        let journal = Arc::new(NotifyingJournal::in_memory());
        journal.append_money(&holds_ten(&entry)).await.unwrap();
        let boot = || async {
            let (_, sim) = crate::arms::sim_arm(None, None).unwrap();
            TradingRoot::boot_with(
                &config,
                BTreeMap::from([(ACCOUNT.to_string(), sim)]),
                BTreeMap::new(),
                BTreeMap::new(),
                journal.clone(),
            )
            .await
            .unwrap()
        };
        // The first launch's boot pass opens the break; the relaunch's confirms it.
        drop(boot().await);
        tokio::time::sleep(std::time::Duration::from_millis(2)).await;
        let root = boot().await;

        let seat = HaltScope::Source(source_key(&entry.source));
        assert!(
            root.read_model().halt(&seat).blocking.is_some(),
            "boots halted"
        );
        let [row] = root.read_model().breaks(ACCOUNT).try_into().unwrap();
        assert_eq!(
            root.read_model()
                .break_halt(&entry.source, Some(&entry.account)),
            Some(vec![row.break_id])
        );

        root.sighted(ACCOUNT).await.expect("a pass");

        root.adopt_break(ACCOUNT, row.break_id, "the venue is right", None)
            .await
            .unwrap();
        held(&root, &seat, false, std::time::Duration::from_secs(5)).await;
        assert_eq!(
            root.read_model()
                .break_halt(&entry.source, Some(&entry.account)),
            None
        );
    }

    /// A filled paper order (F, 1 at 100.00, its figures made up) as `GET /v2/orders`
    /// lists it.
    const ALPACA_FILLED: &str = r#"{"asset_class":"us_equity","asset_id":"00000000-0000-4000-8000-000000000002","cancel_requested_at":null,"canceled_at":null,"client_order_id":"taji-f-buy","created_at":"2026-01-02T15:00:00.000000001Z","expired_at":null,"expires_at":"2026-01-02T21:00:00Z","extended_hours":false,"failed_at":null,"filled_at":"2026-01-02T15:00:01.000000001Z","filled_avg_price":"100.00","filled_qty":"1","hwm":null,"id":"00000000-0000-4000-8000-000000000001","legs":null,"limit_price":null,"notional":null,"order_class":"","order_type":"market","position_intent":"buy_to_open","qty":"1","replaced_at":null,"replaced_by":null,"replaces":null,"side":"buy","status":"filled","stop_price":null,"submitted_at":"2026-01-02T15:00:00.000000002Z","symbol":"F","time_in_force":"day","trail_percent":null,"trail_price":null,"type":"market","updated_at":"2026-01-02T15:00:01.000000002Z"}"#;

    /// An Alpaca paper account on 127.0.0.1 that fills the one order it is sent
    /// as [`ALPACA_FILLED`]: `POST` answers it accepted under the posted
    /// `client_order_id`, and every later list carries it filled.
    struct AlpacaFills(std::sync::Mutex<Option<String>>);

    impl AlpacaFills {
        fn order(coid: &str, filled: bool) -> serde_json::Value {
            let mut order: serde_json::Value = serde_json::from_str(ALPACA_FILLED).unwrap();
            order["client_order_id"] = coid.into();
            if !filled {
                order["status"] = "accepted".into();
                order["filled_qty"] = "0".into();
                order["filled_avg_price"] = serde_json::Value::Null;
                order["filled_at"] = serde_json::Value::Null;
            }
            order
        }
    }

    impl wiremock::Respond for AlpacaFills {
        fn respond(&self, request: &wiremock::Request) -> wiremock::ResponseTemplate {
            let mut placed = self.0.lock().unwrap();
            let body = match (request.method.as_str(), request.url.path()) {
                ("POST", "/v2/orders") => {
                    let sent: serde_json::Value = serde_json::from_slice(&request.body).unwrap();
                    let coid = sent["client_order_id"].as_str().unwrap().to_string();
                    *placed = Some(coid.clone());
                    Self::order(&coid, false)
                }
                ("GET", "/v2/orders") => serde_json::Value::Array(
                    placed.iter().map(|coid| Self::order(coid, true)).collect(),
                ),
                ("GET", "/v2/positions") => serde_json::json!(
                    placed
                        .iter()
                        .map(|_| serde_json::json!({
                            "symbol": "F", "asset_class": "us_equity",
                            "asset_id": "00000000-0000-4000-8000-000000000002",
                            "qty": "1", "side": "long", "avg_entry_price": "100.00",
                            "current_price": "100.00", "market_value": "100.00"
                        }))
                        .collect::<Vec<_>>()
                ),
                (m, p) => panic!("unexpected {m} {p}"),
            };
            wiremock::ResponseTemplate::new(200).set_body_json(body)
        }
    }

    /// Measured on Alpaca paper 2026-10-06: a placed order's fill read
    /// `ReconcilerDiscovery` although the kernel was up and placed it. The
    /// refresh pass that reads the venue's answer is the wire; only the boot
    /// pass discovers.
    #[tokio::test(flavor = "multi_thread")]
    async fn an_alpaca_fill_of_a_placed_order_is_its_intents_off_the_wire() {
        use taji_brokerage::FillSource;
        let server = wiremock::MockServer::start().await;
        wiremock::Mock::given(wiremock::matchers::any())
            .respond_with(AlpacaFills(std::sync::Mutex::new(None)))
            .mount(&server)
            .await;
        let http = taji_alpaca::exec::http::AlpacaHttpClient::new(
            server.uri(),
            crate::hub::tests::alpaca_login("key", "secret"),
            5,
            Arc::new(Default::default()),
        )
        .unwrap();
        let alpaca = Arc::new(taji_alpaca::exec::AlpacaEquityBroker::new(
            http,
            ACCOUNT.to_string(),
        )) as Arc<dyn ExecutionOps>;
        let dir = tempfile::tempdir().unwrap();
        let root = TradingRoot::boot_with(
            &sim_config(dir.path(), ACCOUNT),
            BTreeMap::from([(ACCOUNT.to_string(), alpaca)]),
            BTreeMap::new(),
            BTreeMap::new(),
            Arc::new(NotifyingJournal::in_memory()),
        )
        .await
        .unwrap();
        let mut intent = human_equity_intent(ACCOUNT);
        if let OrderKind::Order {
            instrument, qty, ..
        } = &mut intent.kind
        {
            *instrument = taji_brokerage::intent::Instrument::Equity { symbol: "F".into() };
            *qty = Decimal::ONE;
        }
        intent.ref_price = Decimal::new(10000, 2);
        let id = intent.intent_id;
        let outcome = root
            .handle(ACCOUNT)
            .unwrap()
            .submit_working(intent)
            .await
            .unwrap();
        assert!(
            matches!(outcome, stadium::actor::SubmitOutcome::Accepted { .. }),
            "{outcome:?}"
        );
        root.sighted(ACCOUNT).await.expect("a pass");

        let fills = root.read_model().refolded(ACCOUNT).await.unwrap().fills;
        let [fill] = fills.as_slice() else {
            panic!("one fill: {fills:?}")
        };
        assert_eq!(
            (fill.id, fill.leg, fill.source),
            (id, None, FillSource::BrokerWire),
            "{fill:?}"
        );
    }

    /// A venue's order event runs the pass now, not at the next cadence.
    #[tokio::test]
    async fn a_pushed_order_event_wakes_the_reconcile_pass() {
        let dir = tempfile::tempdir().unwrap();
        let journal = Arc::new(NotifyingJournal::in_memory());
        let halt = Arc::new(HaltController::new(
            journal.clone(),
            dir.path().to_path_buf(),
            Clock::Wall,
        ));
        let read_model = Arc::new(ReadModel::new(
            crate::journal::reads(&journal),
            halt.clone(),
            vec![ACCOUNT.to_string()],
            Arc::new(VenueHeld::default()),
        ));
        let (_, sim) = crate::arms::sim_arm(None, None).unwrap();
        let passes = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let ops = Arc::new(Counting(
            stadium::reconcile_ops::ReconcileView::new(sim),
            passes.clone(),
        ));
        let (tx, rx) = broadcast::channel(64);
        let _driver = spawn_reconcile_driver(
            ACCOUNT.to_string(),
            journal,
            ops,
            Clock::Wall,
            halt,
            Arc::new(AccountSources::default()),
            std::time::Duration::from_secs(3600),
            read_model,
            None,
            None,
            Some(rx),
            Arc::new(Notify::new()),
        );

        tx.send(()).unwrap();

        let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(3);
        while passes.load(std::sync::atomic::Ordering::SeqCst) == 0 {
            assert!(
                tokio::time::Instant::now() < deadline,
                "no pass within 3 s of the frame"
            );
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
    }

    /// While the venue pushes, the cadence is a minute's net under the stream;
    /// once the stream closes for good, the polled cadence returns.
    #[tokio::test(start_paused = true)]
    async fn a_streamed_account_polls_on_the_minute_and_a_closed_stream_restores_the_cadence() {
        use std::sync::atomic::Ordering::SeqCst;
        let dir = tempfile::tempdir().unwrap();
        let journal = Arc::new(NotifyingJournal::in_memory());
        let halt = Arc::new(HaltController::new(
            journal.clone(),
            dir.path().to_path_buf(),
            Clock::Wall,
        ));
        let read_model = Arc::new(ReadModel::new(
            crate::journal::reads(&journal),
            halt.clone(),
            vec![ACCOUNT.to_string()],
            Arc::new(VenueHeld::default()),
        ));
        let (_, sim) = crate::arms::sim_arm(None, None).unwrap();
        let passes = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let ops = Arc::new(Counting(
            stadium::reconcile_ops::ReconcileView::new(sim),
            passes.clone(),
        ));
        let (tx, rx) = broadcast::channel(64);
        let _driver = spawn_reconcile_driver(
            ACCOUNT.to_string(),
            journal,
            ops,
            Clock::Wall,
            halt,
            Arc::new(AccountSources::default()),
            std::time::Duration::from_secs(1),
            read_model,
            None,
            None,
            Some(rx),
            Arc::new(Notify::new()),
        );
        let sleep = |ms| tokio::time::sleep(std::time::Duration::from_millis(ms));

        sleep(50).await;
        assert_eq!(passes.load(SeqCst), 1, "initial pass");
        sleep(58_950).await;
        assert_eq!(passes.load(SeqCst), 1, "a pass before the minute");
        sleep(2_000).await;
        assert_eq!(passes.load(SeqCst), 2, "one pass on the minute");

        tx.send(()).unwrap();
        sleep(500).await;
        assert_eq!(passes.load(SeqCst), 3, "the push did not wake a pass");

        drop(tx);
        sleep(3_000).await;
        assert!(passes.load(SeqCst) >= 4, "the cadence did not return");
    }

    /// A sim future limit fills on the bar that trades through it: the bar's
    /// arrival wakes the pass, so the Book shows the fill and the position with
    /// its cadence an hour away. The venue's clock held 1 ms before a minute
    /// turns, so the order is placed in one minute and the bar is the next.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_sim_fill_reaches_the_book_off_the_bar_alone() {
        use crate::hub::tests::{FakeStream, future_bar, future_limit, hub_over_many, settle};
        use stadium::event::TerminalState;
        let dir = tempfile::tempdir().unwrap();
        let vendor = FakeStream::new();
        let marks = Arc::new(HubMarks::new(hub_over_many(vec![(
            taji_tradestation::provider(),
            vendor.clone(),
        )])));
        let wake = marks.wakes();
        let turning = jiff::Timestamp::now().as_second() / 60 * 60;
        let clock = Arc::new(stadium::clock::VirtualClock::new(
            jiff::Timestamp::from_millisecond(turning * 1000 - 1).unwrap(),
        ));
        let sim: Arc<dyn ExecutionOps> = Arc::new(stadium::sim::SimBroker::with_marks(
            Clock::Virtual(clock.clone()),
            marks,
        ));
        let config = TradingConfig {
            reconcile_cadence: std::time::Duration::from_secs(3600),
            ..sim_config(dir.path(), "taji_sim")
        };
        let root = TradingRoot::boot_clocked(
            &config,
            BTreeMap::from([("taji_sim".to_string(), sim)]),
            BTreeMap::new(),
            BTreeMap::from([("taji_sim".to_string(), wake)]),
            Arc::new(NotifyingJournal::in_memory()),
            Clock::Virtual(clock.clone()),
        )
        .await
        .unwrap();
        let intent = future_limit();
        let id = intent.intent_id;
        let outcome = root
            .handle("taji_sim")
            .unwrap()
            .submit_working(intent)
            .await
            .unwrap();
        assert!(
            matches!(outcome, stadium::actor::SubmitOutcome::Accepted { .. }),
            "{outcome:?}"
        );
        settle("the future subscribed", || !vendor.asked().is_empty()).await;
        // Past the write's own refresh pass, so only the bar can answer.
        tokio::time::sleep(std::time::Duration::from_millis(300)).await;

        // The next minute: the one it was placed in opened before it.
        let minute = clock.now().as_second() / 60 * 60 + 60;
        assert_eq!(minute, turning);
        let mut appends = root.subscribe();
        vendor.publish(future_bar(minute, 6799.0, false));
        let model = root.read_model();
        let booked = || {
            model
                .order("taji_sim", id)
                .is_some_and(|o| matches!(o.terminal, Some((TerminalState::Filled, _))))
                && !model.positions("taji_sim").is_empty()
        };
        while model.refolded("taji_sim").await.is_none() || !booked() {
            // A hang guard, far inside the cadence.
            let appended =
                tokio::time::timeout(std::time::Duration::from_secs(60), appends.recv()).await;
            assert!(
                appended.is_ok_and(|a| !matches!(a, Err(broadcast::error::RecvError::Closed))),
                "no fill on the Book off the bar"
            );
        }
    }

    /// An account whose venue pushes nothing reads every second while any of
    /// its orders works, however old.
    #[tokio::test(start_paused = true)]
    async fn a_no_push_account_reads_each_second_while_an_old_order_works() {
        use stadium::event::{EventKind, NewEvent};
        let dir = tempfile::tempdir().unwrap();
        let journal = Arc::new(NotifyingJournal::in_memory());
        let halt = Arc::new(HaltController::new(
            journal.clone(),
            dir.path().to_path_buf(),
            Clock::Wall,
        ));
        let read_model = Arc::new(ReadModel::new(
            crate::journal::reads(&journal),
            halt.clone(),
            vec![ACCOUNT.to_string()],
            Arc::new(VenueHeld::default()),
        ));
        let (sim, ops) = crate::arms::sim_arm(None, None).unwrap();
        let mut intent = human_equity_intent(ACCOUNT);
        if let OrderKind::Order { entry, tif, .. } = &mut intent.kind {
            *entry = Some(taji_brokerage::intent::Exec::Limit(Decimal::new(1, 0)));
            *tif = taji_brokerage::intent::Tif::Gtc;
        }
        let placed = sim.place_order("tok", &intent).await.unwrap();
        let at = jiff::Timestamp::now() - jiff::SignedDuration::from_secs(60);
        journal
            .append_money(&[
                NewEvent::new(
                    ACCOUNT,
                    at,
                    EventKind::IntentReceived {
                        intent: intent.clone(),
                    },
                ),
                NewEvent::new(
                    ACCOUNT,
                    at,
                    EventKind::OrderAcked {
                        native_id: None,
                        intent_id: intent.intent_id,
                        broker: "sim".into(),
                        order_id: placed.order_id,
                    },
                ),
            ])
            .await
            .unwrap();
        read_model.refresh_all().await.unwrap();
        assert_eq!(read_model.open_orders(ACCOUNT), vec![intent.intent_id]);

        let passes = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let _driver = spawn_reconcile_driver(
            ACCOUNT.to_string(),
            journal,
            Arc::new(Counting(
                stadium::reconcile_ops::ReconcileView::new(ops),
                passes.clone(),
            )),
            Clock::Wall,
            halt,
            Arc::new(AccountSources::default()),
            std::time::Duration::from_secs(3600),
            read_model,
            None,
            None,
            None,
            Arc::new(Notify::new()),
        );
        tokio::time::sleep(std::time::Duration::from_millis(3_500)).await;
        assert_eq!(passes.load(std::sync::atomic::Ordering::SeqCst), 4);
    }

    /// The named risk, exercised directly: with a `MemJournal` every launch
    /// folds an EMPTY history, so boot reconcile meets a venue that holds
    /// positions no local row explains. It must RENDER that truth, not halt on
    /// it — if it halts, the root cannot boot at all.
    #[tokio::test]
    async fn boot_renders_a_nonempty_venue_against_an_empty_journal() {
        let dir = tempfile::tempdir().unwrap();
        let account = ACCOUNT;
        let (sim, ops) = crate::arms::sim_arm(None, None).unwrap();
        sim.set_positions(
            account,
            vec![InstrumentPosition {
                instrument_id: "AAPL".into(),
                side_quantity: Decimal::new(25, 0),
                avg_entry_price: None,
                current_price: None,
            }],
        );
        let brokers = BTreeMap::from([(account.to_string(), ops)]);

        let config = sim_config(dir.path(), account);
        let root = TradingRoot::boot_with(
            &config,
            brokers,
            BTreeMap::new(),
            BTreeMap::new(),
            Arc::new(NotifyingJournal::in_memory()),
        )
        .await
        .expect("boot reconcile must render broker truth, never refuse on it");

        assert!(root.handle(account).is_some(), "the account got an actor");
        assert!(
            root.read_model().account(account).is_some(),
            "the query interface answers for a booted account"
        );

        // Rendered, not halted: a latched halt refuses at admission, so a submit
        // that gets past it is the measurement rather than an inference.
        let outcome = root
            .handle(account)
            .unwrap()
            .submit_working(human_equity_intent(account))
            .await
            .expect("the actor answered");
        assert!(
            !matches!(
                outcome,
                stadium::actor::SubmitOutcome::Rejected(stadium::gate::RejectReason::Halted { .. })
            ),
            "boot latched a halt on empty-local/nonempty-broker: {outcome:?}"
        );
    }

    /// A sim's future the read model does not list takes the point value of
    /// the first linked provider that states one, in the linked order:
    /// TradeStation's before IBKR is asked, and IBKR asked
    /// first where it is linked first.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_sims_point_value_walks_the_linked_order() {
        use crate::hub::plugin::Source;
        use crate::hub::tests::FakeStream;
        use taji_brokerage::ProviderId;
        use wiremock::{Mock, MockServer, ResponseTemplate, matchers::method};
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "Symbols": [{"Symbol": "XYZZ26", "Root": "XYZ", "AssetType": "FUTURE",
                    "Exchange": "CME", "Currency": "USD",
                    "ExpirationDate": "2026-12-18T00:00:00Z",
                    "PriceFormat": {"Format": "Decimal", "Decimals": "2",
                        "IncrementStyle": "Simple", "Increment": "0.25", "PointValue": "7"}}]
            })))
            .mount(&server)
            .await;
        let asked = |order: [ProviderId; 4]| {
            let (uri, fake) = (server.uri(), Arc::new(taji_ibkr::fake::FakeTws::default()));
            async move {
                let limits = Arc::new(taji_tradestation::ratelimit::RateLimits::new());
                let sources: Vec<Arc<dyn Source>> = vec![
                    Arc::new(taji_tradestation::source::TradeStation::on(&uri, limits)),
                    Arc::new(taji_ibkr::source::Ibkr::over(fake.clone())),
                ];
                let clients = (order.iter())
                    .map(|p| (*p, FakeStream::new() as Arc<dyn taji_brokerage::LiveStream>))
                    .collect();
                let store = crate::hub::store::Store::temp();
                let hub = Hub::sourced(
                    clients,
                    sources,
                    tokio::runtime::Handle::current(),
                    store.clone(),
                );
                assert_eq!(hub.linked(), order);
                let dir = tempfile::tempdir().unwrap();
                let config = TradingConfig {
                    carry: Some(crate::config::Carry::hub(hub)),
                    ..sim_config(dir.path(), "taji_sim")
                };
                let root = TradingRoot::boot(&config).await.unwrap();
                let stated = root.ensure_multiplier("taji_sim", "XYZZ26").await;
                // What the reads wrote has landed before the store goes.
                store.settled().expect("landed");
                let ibkr = fake.details_asked.lock().unwrap().len();
                (stated, ibkr)
            }
        };
        let (stated, ibkr) = asked([
            taji_alpaca::provider(),
            taji_tradestation::provider(),
            taji_ibkr::provider(),
            taji_schwab::provider(),
        ])
        .await;
        assert_eq!((stated, ibkr), (Some(Decimal::from(7)), 0));
        let (_, ibkr) = asked([
            taji_alpaca::provider(),
            taji_ibkr::provider(),
            taji_tradestation::provider(),
            taji_schwab::provider(),
        ])
        .await;
        assert!(ibkr > 0, "IBKR linked first is asked first");
    }

    /// A boot times each of its stages, in the
    /// order they ran, the reconcile apart from what follows it.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_boot_logs_each_stage() {
        use crate::hub::tests::{FakeStream, hub_over};
        let dir = tempfile::tempdir().unwrap();
        let config = TradingConfig {
            carry: Some(crate::config::Carry::hub(hub_over(FakeStream::new()))),
            ..sim_config(dir.path(), "taji_sim")
        };
        let root = TradingRoot::boot(&config).await.unwrap();
        let names: Vec<&str> = root.boot_stages().iter().map(|(name, _)| *name).collect();
        assert_eq!(
            names,
            [
                "hub",
                "brokers",
                "journal",
                "assemble_pre",
                "reconcile",
                "actors",
                "refresh_all",
                "list_venue_orders",
                "assemble_post",
            ]
        );
    }

    /// The sim's book and its ledger outlive the process: a limit resting
    /// before a relaunch is open after it, in the fold and at the venue, and
    /// the boot reconcile finds the two agreeing.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_sim_order_survives_a_relaunch() {
        use crate::hub::tests::{FakeStream, hub_over};
        let dir = tempfile::tempdir().unwrap();
        let config = TradingConfig {
            carry: Some(crate::config::Carry::hub(hub_over(FakeStream::new()))),
            ..sim_config(dir.path(), "taji_sim")
        };
        let mut intent = human_equity_intent("taji_sim");
        if let OrderKind::Order {
            instrument,
            entry,
            tif,
            ..
        } = &mut intent.kind
        {
            *instrument = taji_brokerage::intent::Instrument::Equity {
                symbol: "SPY".into(),
            };
            *entry = Some(taji_brokerage::intent::Exec::Limit(Decimal::ONE));
            *tif = taji_brokerage::intent::Tif::Gtc;
        }
        let id = intent.intent_id;
        let first = TradingRoot::boot(&config).await.unwrap();
        let outcome = first
            .handle("taji_sim")
            .unwrap()
            .submit_working(intent)
            .await
            .unwrap();
        assert!(
            matches!(outcome, stadium::actor::SubmitOutcome::Accepted { .. }),
            "{outcome:?}"
        );
        drop(first);

        let second = TradingRoot::boot(&config).await.unwrap();
        assert_eq!(second.read_model().open_orders("taji_sim"), [id]);
        let held = second.brokers["taji_sim"]
            .orders_since(SESSION_TOKEN, "taji_sim", jiff::Timestamp::UNIX_EPOCH)
            .await
            .unwrap();
        let [order] = held.as_slice() else {
            panic!("one venue order, got {held:?}")
        };
        assert_eq!(order.state, "confirmed");
        let human = HaltScope::Source(source_key(&OrderSource::Human));
        assert!(!second.read_model().halt(&HaltScope::Global).is_halted());
        assert!(!second.read_model().halt(&human).is_halted());
        assert!(dir.path().join("journal/taji_sim.jsonl").exists());
    }

    /// An exercise of AMD on `account`, as the wire asks one.
    fn exercise_ask(account: &str) -> ExerciseRequest {
        ExerciseRequest {
            account: account.to_string(),
            contract: "AMD261218C00200000".to_string(),
            qty: None,
            action: taji_brokerage::ExerciseAction::Exercise,
            force: false,
        }
    }

    /// The exercise rows on `account`'s journal, in order.
    async fn exercise_rows(root: &TradingRoot, account: &str) -> Vec<stadium::event::EventKind> {
        use stadium::event::EventKind;
        root.read_model()
            .events(account)
            .await
            .expect("the journal reads")
            .into_iter()
            .map(|e| e.kind)
            .filter(|k| {
                matches!(
                    k,
                    EventKind::ExerciseRequested { .. } | EventKind::ExerciseAnswered { .. }
                )
            })
            .collect()
    }

    /// A halted source's exercise is refused before the venue is asked, as
    /// admission refuses its order: `halted`, and nothing journaled.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_halted_source_exercises_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let root = TradingRoot::boot(&sim_config(dir.path(), "taji_sim"))
            .await
            .unwrap();
        root.halt
            .halt(
                HaltScope::Source(source_key(&OrderSource::Human)),
                HaltTaxonomy::ReconcileIrreconcilable,
                "a confirmed break",
            )
            .await;
        let refused = root
            .exercise(&exercise_ask("taji_sim"), &OrderSource::Human)
            .await
            .expect_err("halted");
        assert!(
            matches!(
                &refused,
                TradingError::Break {
                    word: Word::Halted,
                    ..
                }
            ),
            "{refused:?}"
        );
        assert!(exercise_rows(&root, "taji_sim").await.is_empty());
    }

    /// An exercise is journaled before the venue is asked, and its answer
    /// after: here the sim's refusal, in its words.
    #[tokio::test(flavor = "multi_thread")]
    async fn an_exercise_and_its_answer_are_journaled() {
        use stadium::event::EventKind;
        let dir = tempfile::tempdir().unwrap();
        let root = TradingRoot::boot(&sim_config(dir.path(), "taji_sim"))
            .await
            .unwrap();
        let refused = root
            .exercise(&exercise_ask("taji_sim"), &OrderSource::Human)
            .await
            .expect_err("the sim has no exercise");
        let rows = exercise_rows(&root, "taji_sim").await;
        let [
            EventKind::ExerciseRequested {
                request_id,
                source,
                contract,
                qty: None,
                action: taji_brokerage::ExerciseAction::Exercise,
                force: false,
            },
            EventKind::ExerciseAnswered {
                request_id: answered,
                refused: Some(words),
            },
        ] = rows.as_slice()
        else {
            panic!("a request and its answer, got {rows:?}")
        };
        assert_eq!(request_id, answered);
        assert_eq!(source, &OrderSource::Human);
        assert_eq!(contract, "AMD261218C00200000");
        assert_eq!(words, &refused.to_string());
    }

    /// A torn tail costs nothing but the half line; a bad line inside the
    /// file unbinds that account, named, and the root still boots.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_corrupt_journal_unbinds_that_account_and_the_root_boots() {
        use crate::hub::tests::{FakeStream, hub_over};
        let dir = tempfile::tempdir().unwrap();
        let config = TradingConfig {
            carry: Some(crate::config::Carry::hub(hub_over(FakeStream::new()))),
            ..sim_config(dir.path(), "taji_sim")
        };
        let mut intent = human_equity_intent("taji_sim");
        if let OrderKind::Order { entry, tif, .. } = &mut intent.kind {
            *entry = Some(taji_brokerage::intent::Exec::Limit(Decimal::ONE));
            *tif = taji_brokerage::intent::Tif::Gtc;
        }
        let id = intent.intent_id;
        let first = TradingRoot::boot(&config).await.unwrap();
        first
            .handle("taji_sim")
            .unwrap()
            .submit_working(intent)
            .await
            .unwrap();
        drop(first);

        let path = config.journal_path("taji_sim");
        let mut text = std::fs::read_to_string(&path).unwrap();
        text.push_str("{\"stream_id\":\"taji_sim\",\"ts\":\"2026-10-09T05:5");
        std::fs::write(&path, &text).unwrap();
        let torn = TradingRoot::boot(&config).await.unwrap();
        assert!(torn.unbound().is_empty(), "{:?}", torn.unbound());
        assert!(torn.handle("taji_sim").is_some());
        assert_eq!(torn.read_model().open_orders("taji_sim"), [id]);
        drop(torn);

        let text = std::fs::read_to_string(&path).unwrap();
        let (_, rest) = text.split_once('\n').unwrap();
        std::fs::write(&path, format!("garbage\n{rest}")).unwrap();
        let corrupt = TradingRoot::boot(&config).await.unwrap();
        let why = &corrupt.unbound()["taji_sim"];
        assert!(why.starts_with("journal: "), "{why}");
        assert!(why.contains(" line 1: "), "{why}");
        assert!(corrupt.handle("taji_sim").is_none());
    }

    /// A venue that counts its fee reads and answers one fee row.
    struct FeeCounting(std::sync::atomic::AtomicUsize);

    impl VenueReads for FeeCounting {
        fn money(
            &self,
            _: &str,
        ) -> Pin<Box<dyn Future<Output = Result<taji_brokerage::Money, BrokerageError>> + Send + '_>>
        {
            Box::pin(async { Err(BrokerageError::Network("unused".into())) })
        }

        fn clock(
            &self,
        ) -> Pin<
            Box<
                dyn Future<Output = Result<Option<taji_brokerage::VenueClock>, BrokerageError>>
                    + Send
                    + '_,
            >,
        > {
            Box::pin(async { Ok(None) })
        }

        fn fees(
            &self,
            _: &str,
            since_utc: i64,
        ) -> Pin<
            Box<
                dyn Future<Output = Result<Option<Vec<taji_brokerage::Fee>>, BrokerageError>>
                    + Send
                    + '_,
            >,
        > {
            self.0.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            Box::pin(async move {
                Ok(Some(vec![taji_brokerage::Fee {
                    id: "taf".into(),
                    at_utc: since_utc,
                    kind: "TAF".into(),
                    symbol: None,
                    amount: Decimal::new(-2, 2),
                    description: None,
                }]))
            })
        }
    }

    /// The fee poll asks on the first pass, not again within ten minutes, and
    /// again after; its rows seat and start at 16:00 ET of the previous session's
    /// date, the earlier day.
    #[tokio::test]
    async fn fees_are_asked_on_the_first_pass_then_every_ten_minutes() {
        let dir = tempfile::tempdir().unwrap();
        let journal = NotifyingJournal::in_memory();
        let halt = Arc::new(HaltController::new(
            Arc::new(NotifyingJournal::in_memory()),
            dir.path().to_path_buf(),
            Clock::Wall,
        ));
        let read_model = ReadModel::new(
            crate::journal::reads(&Arc::new(NotifyingJournal::in_memory())),
            halt,
            vec![ACCOUNT.to_string()],
            Arc::new(VenueHeld::default()),
        );
        let reads = FeeCounting(std::sync::atomic::AtomicUsize::new(0));
        let start: jiff::Timestamp = "2026-10-07T15:00:00Z".parse().unwrap();
        let mut asked = None;
        for minutes in [0, 1, 9] {
            let now = start + jiff::SignedDuration::from_mins(minutes);
            poll_activities(
                ACCOUNT,
                Some(&reads),
                &read_model,
                &journal,
                now,
                &mut asked,
            )
            .await;
        }
        assert_eq!(reads.0.load(std::sync::atomic::Ordering::SeqCst), 1);
        let fees = read_model.money().fees(ACCOUNT).expect("seated");
        assert_eq!(
            fees[0].at_utc,
            "2026-10-06T20:00:00Z"
                .parse::<jiff::Timestamp>()
                .unwrap()
                .as_second()
        );

        let later = start + jiff::SignedDuration::from_mins(10);
        poll_activities(
            ACCOUNT,
            Some(&reads),
            &read_model,
            &journal,
            later,
            &mut asked,
        )
        .await;
        assert_eq!(reads.0.load(std::sync::atomic::Ordering::SeqCst), 2);
    }

    /// A venue answering its outside fills and fees from the second asked.
    struct Outside(Vec<taji_brokerage::VenueFill>, Vec<taji_brokerage::Fee>);

    impl VenueReads for Outside {
        fn money(
            &self,
            _: &str,
        ) -> Pin<Box<dyn Future<Output = Result<taji_brokerage::Money, BrokerageError>> + Send + '_>>
        {
            Box::pin(async { Err(BrokerageError::Network("unused".into())) })
        }

        fn clock(
            &self,
        ) -> Pin<
            Box<
                dyn Future<Output = Result<Option<taji_brokerage::VenueClock>, BrokerageError>>
                    + Send
                    + '_,
            >,
        > {
            Box::pin(async { Ok(None) })
        }

        fn fills(
            &self,
            _: &str,
            since_utc: i64,
        ) -> Pin<
            Box<
                dyn Future<Output = Result<Option<Vec<taji_brokerage::VenueFill>>, BrokerageError>>
                    + Send
                    + '_,
            >,
        > {
            let fills = (self.0.iter())
                .filter(|fill| fill.at >= since_utc)
                .cloned()
                .collect();
            Box::pin(async move { Ok(Some(fills)) })
        }

        fn fees(
            &self,
            _: &str,
            since_utc: i64,
        ) -> Pin<
            Box<
                dyn Future<Output = Result<Option<Vec<taji_brokerage::Fee>>, BrokerageError>>
                    + Send
                    + '_,
            >,
        > {
            let fees = (self.1.iter())
                .filter(|fee| fee.at_utc >= since_utc)
                .cloned()
                .collect();
            Box::pin(async move { Ok(Some(fees)) })
        }
    }

    /// A coin sold flat outside Taji at 02:00 UTC Tuesday is in Tuesday's
    /// day at 10:00 ET, so its fill and fee are asked though nothing is
    /// listed.
    #[tokio::test]
    async fn a_flat_coins_fills_and_fees_are_asked_from_four_pm_new_york() {
        let at = |text: &str| text.parse::<jiff::Timestamp>().unwrap().as_second();
        let sold = at("2026-11-03T02:00:00Z");
        let reads = Outside(
            vec![taji_brokerage::VenueFill {
                instrument: taji_brokerage::intent::Instrument::Crypto {
                    pair: "BTC/USD".into(),
                },
                side: taji_brokerage::intent::Side::Sell,
                qty: Decimal::ONE,
                price: Decimal::from(50_500),
                at: sold,
                order_id: "outside-sale".into(),
                execution_id: "sale".into(),
            }],
            vec![taji_brokerage::Fee {
                id: "cfee".into(),
                at_utc: sold,
                kind: "CFEE".into(),
                symbol: Some("BTC/USD".into()),
                amount: Decimal::from(-5),
                description: None,
            }],
        );
        let dir = tempfile::tempdir().unwrap();
        let halt = Arc::new(HaltController::new(
            Arc::new(NotifyingJournal::in_memory()),
            dir.path().to_path_buf(),
            Clock::Wall,
        ));
        let read_model = ReadModel::new(
            crate::journal::reads(&Arc::new(NotifyingJournal::in_memory())),
            halt,
            vec![ACCOUNT.to_string()],
            Arc::new(VenueHeld::default()),
        );
        let now: jiff::Timestamp = "2026-11-03T15:00:00Z".parse().unwrap();
        read_model.venue_held().seat(ACCOUNT, Vec::new(), now);
        let journal = NotifyingJournal::in_memory();
        poll_activities(ACCOUNT, Some(&reads), &read_model, &journal, now, &mut None).await;

        let money = read_model.money();
        assert_eq!(
            (
                money.fills(ACCOUNT).len(),
                money.fees(ACCOUNT).map(|f| f.len())
            ),
            (1, Some(1))
        );
    }

    /// Each key folds the venue's fills from its own day: the venue is asked
    /// from 16:00 ET Monday, yet 10 AAPL held at the venue's average and
    /// bought 5 more outside Taji at 21:00 ET Monday is still a lot held into
    /// Tuesday at that average, so Tuesday's sell of 5 books against it.
    #[tokio::test]
    async fn each_key_folds_the_venues_fills_from_its_own_day() {
        let at = |text: &str| text.parse::<jiff::Timestamp>().unwrap().as_second();
        let aapl = taji_brokerage::intent::Instrument::Equity {
            symbol: "AAPL".into(),
        };
        let fill = |side, qty, price, when: &str, id: &str| taji_brokerage::VenueFill {
            instrument: aapl.clone(),
            side,
            qty: Decimal::from(qty),
            price: Decimal::from(price),
            at: at(when),
            order_id: format!("outside-{id}"),
            execution_id: id.into(),
        };
        let reads = Outside(
            vec![
                fill(
                    taji_brokerage::intent::Side::Buy,
                    5,
                    101,
                    "2026-11-03T02:00:00Z",
                    "monday",
                ),
                fill(
                    taji_brokerage::intent::Side::Sell,
                    5,
                    110,
                    "2026-11-03T15:30:00Z",
                    "tuesday",
                ),
            ],
            Vec::new(),
        );
        let dir = tempfile::tempdir().unwrap();
        let journal = NotifyingJournal::in_memory();
        let halt = Arc::new(HaltController::new(
            Arc::new(NotifyingJournal::in_memory()),
            dir.path().to_path_buf(),
            Clock::Wall,
        ));
        let read_model = ReadModel::new(
            crate::journal::reads(&Arc::new(NotifyingJournal::in_memory())),
            halt,
            vec![ACCOUNT.to_string()],
            Arc::new(VenueHeld::default()),
        );
        let now: jiff::Timestamp = "2026-11-03T15:31:00Z".parse().unwrap();
        let held = |id: &str, qty, avg| InstrumentPosition {
            instrument_id: id.into(),
            side_quantity: Decimal::from(qty),
            avg_entry_price: Some(Decimal::from(avg)),
            current_price: None,
        };
        read_model
            .venue_held()
            .seat(ACCOUNT, vec![held("AAPL", 10, 100)], now);
        poll_activities(ACCOUNT, Some(&reads), &read_model, &journal, now, &mut None).await;
        read_model.refresh_all().await.unwrap();

        let view = read_model.account(ACCOUNT).unwrap();
        assert_eq!(view.realized.get("tuesday"), Some(&Decimal::from(50)));
        assert!(view.unpriced.is_empty(), "{:?}", view.unpriced);
    }

    /// A venue counting its groups reads, answering one vertical until told
    /// to refuse.
    #[derive(Default)]
    struct Grouping {
        asked: std::sync::atomic::AtomicUsize,
        refuse: std::sync::atomic::AtomicBool,
    }

    impl Grouping {
        fn asked(&self) -> usize {
            self.asked.load(std::sync::atomic::Ordering::SeqCst)
        }
    }

    impl VenueReads for Grouping {
        fn money(
            &self,
            _: &str,
        ) -> Pin<Box<dyn Future<Output = Result<taji_brokerage::Money, BrokerageError>> + Send + '_>>
        {
            Box::pin(async { Err(BrokerageError::Network("unused".into())) })
        }

        fn clock(
            &self,
        ) -> Pin<
            Box<
                dyn Future<Output = Result<Option<taji_brokerage::VenueClock>, BrokerageError>>
                    + Send
                    + '_,
            >,
        > {
            Box::pin(async { Ok(None) })
        }

        fn groups(
            &self,
            _: &str,
        ) -> Pin<
            Box<
                dyn Future<Output = Result<Option<Vec<taji_brokerage::Membership>>, BrokerageError>>
                    + Send
                    + '_,
            >,
        > {
            self.asked.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            let refuse = self.refuse.load(std::sync::atomic::Ordering::SeqCst);
            Box::pin(async move {
                if refuse {
                    return Err(BrokerageError::Network("down".into()));
                }
                Ok(Some(vec![vertical()]))
            })
        }
    }

    fn vertical() -> taji_brokerage::Membership {
        let member = |id: &str, qty| taji_brokerage::Member {
            instrument_id: id.into(),
            qty: Decimal::from(qty),
        };
        taji_brokerage::Membership {
            id: "G1".into(),
            members: vec![member("SPY 261203C738", 1), member("SPY 261203C743", -1)],
        }
    }

    fn groups_read_model(dir: &std::path::Path) -> ReadModel {
        let halt = Arc::new(HaltController::new(
            Arc::new(NotifyingJournal::in_memory()),
            dir.to_path_buf(),
            Clock::Wall,
        ));
        ReadModel::new(
            crate::journal::reads(&Arc::new(NotifyingJournal::in_memory())),
            halt,
            vec![ACCOUNT.to_string(), "sim".to_string()],
            Arc::new(VenueHeld::default()),
        )
    }

    /// The venue's groups seat and wake the account; a refusal keeps them;
    /// an account with no venue reads seats the kernel as holder.
    #[tokio::test]
    async fn poll_groups_seats_the_venues_and_keeps_them_through_a_refusal() {
        let dir = tempfile::tempdir().unwrap();
        let read_model = groups_read_model(dir.path());
        let journal = NotifyingJournal::in_memory();
        let mut woken = journal.subscribe();
        let reads = Grouping::default();
        let now: jiff::Timestamp = "2026-12-02T15:00:00Z".parse().unwrap();
        let mut asked = None;
        assert_eq!(read_model.groups(ACCOUNT), None);

        poll_groups(
            ACCOUNT,
            Some(&reads),
            &read_model,
            &journal,
            now,
            false,
            &mut asked,
        )
        .await;
        assert_eq!(read_model.groups(ACCOUNT), Some(vec![vertical()]));
        assert_eq!(woken.try_recv().unwrap().accounts, [ACCOUNT]);

        reads
            .refuse
            .store(true, std::sync::atomic::Ordering::SeqCst);
        poll_groups(
            ACCOUNT,
            Some(&reads),
            &read_model,
            &journal,
            now,
            true,
            &mut asked,
        )
        .await;
        assert_eq!(reads.asked(), 2);
        assert_eq!(read_model.groups(ACCOUNT), Some(vec![vertical()]));
        assert!(woken.try_recv().is_err());

        poll_groups("sim", None, &read_model, &journal, now, false, &mut None).await;
        assert_eq!(read_model.groups("sim"), Some(vec![]));
    }

    /// The kernel's groups are regrouped and read through the one call, kept
    /// in the account's file and settled by each pass; before the venue's
    /// first answer a regroup is declined; the venue's are checked by the
    /// same rules and answered in the venue's spelling, for the venue.
    #[tokio::test]
    async fn groups_regroup_by_holder_and_settle_on_each_pass() {
        use crate::groups::{GroupRefusal, Regrouping, Store};
        let dir = tempfile::tempdir().unwrap();
        let read_model = groups_read_model(dir.path());
        let journal = NotifyingJournal::in_memory();
        let now: jiff::Timestamp = "2026-12-02T15:00:00Z".parse().unwrap();
        let path = groups_path(dir.path(), "sim");
        read_model
            .money()
            .keep_groups("sim", Store::load(path.clone()));
        let listed = |qty: i64| {
            [("SPY 261203C738", qty), ("SPY 261203C743", -qty)]
                .into_iter()
                .filter(|(_, qty)| *qty != 0)
                .map(|(id, qty)| InstrumentPosition {
                    instrument_id: id.into(),
                    side_quantity: Decimal::from(qty),
                    avg_entry_price: None,
                    current_price: None,
                })
                .collect::<Vec<_>>()
        };
        read_model.venue_held().seat("sim", listed(2), now);
        let create = taji_brokerage::GroupEdit::Create {
            members: vertical().members,
        };
        let code = |r: Result<Regrouping, GroupRefusal>| r.map_err(|e| e.code());
        assert_eq!(
            code(read_model.money().regroup("sim", &create, &listed(2))),
            Err((409, "declined"))
        );

        poll_groups("sim", None, &read_model, &journal, now, false, &mut None).await;
        let Ok(Regrouping::Kept(ids)) = read_model.money().regroup("sim", &create, &listed(2))
        else {
            panic!("the kernel keeps the sim's groups");
        };
        let kept = taji_brokerage::Membership {
            id: ids[0].clone(),
            members: (vertical().members.into_iter())
                .map(|m| taji_brokerage::Member {
                    instrument_id: crate::read_model::listed_id(&m.instrument_id),
                    ..m
                })
                .collect(),
        };
        assert_eq!(read_model.groups("sim"), Some(vec![kept.clone()]));
        assert_eq!(Store::load(path.clone()).groups, vec![kept]);

        let mut woken = journal.subscribe();
        read_model.venue_held().seat("sim", listed(0), now);
        poll_groups("sim", None, &read_model, &journal, now, false, &mut None).await;
        assert_eq!(read_model.groups("sim"), Some(vec![]));
        assert_eq!(woken.try_recv().unwrap().accounts, ["sim"]);
        assert!(Store::load(path).groups.is_empty());

        poll_groups(
            ACCOUNT,
            Some(&Grouping::default()),
            &read_model,
            &journal,
            now,
            false,
            &mut None,
        )
        .await;
        // The venue's vertical holds one of the two held; the kernel's spelling
        // of the other one goes to the venue in its own.
        let keyed = taji_brokerage::GroupEdit::Create {
            members: (vertical().members.into_iter())
                .map(|m| taji_brokerage::Member {
                    instrument_id: crate::read_model::listed_id(&m.instrument_id),
                    ..m
                })
                .collect(),
        };
        assert_eq!(
            read_model.money().regroup(ACCOUNT, &keyed, &listed(2)),
            Ok(Regrouping::AtVenue(create.clone()))
        );
        assert_eq!(
            code(read_model.money().regroup(ACCOUNT, &create, &listed(1))),
            Err((409, "declined"))
        );
        assert!(
            Store::load(groups_path(dir.path(), ACCOUNT))
                .groups
                .is_empty()
        );
    }

    /// An edit's ask the venue refused is asked again on the next pass, not
    /// left to `GROUPS_CADENCE`.
    #[tokio::test]
    async fn poll_groups_asks_again_after_a_refused_ask_for_an_edit() {
        let dir = tempfile::tempdir().unwrap();
        let read_model = groups_read_model(dir.path());
        let journal = NotifyingJournal::in_memory();
        let reads = Grouping::default();
        let now: jiff::Timestamp = "2026-12-02T15:00:00Z".parse().unwrap();
        let mut asked = None;
        for (secs, regrouped, refuse) in [(0, false, false), (1, true, true), (2, false, false)] {
            if regrouped {
                read_model.money().regrouped(ACCOUNT);
            }
            (reads.refuse).store(refuse, std::sync::atomic::Ordering::SeqCst);
            let now = now + jiff::SignedDuration::from_secs(secs);
            poll_groups(
                ACCOUNT,
                Some(&reads),
                &read_model,
                &journal,
                now,
                false,
                &mut asked,
            )
            .await;
        }
        assert_eq!(reads.asked(), 3);
    }

    /// A burst of passes asks the venue once; a pass whose positions moved,
    /// or the first after an edit the venue applied, asks at once; else the
    /// groups are asked again after `GROUPS_CADENCE`.
    #[tokio::test]
    async fn poll_groups_asks_on_the_first_pass_a_positions_move_and_the_cadence() {
        let dir = tempfile::tempdir().unwrap();
        let read_model = groups_read_model(dir.path());
        let journal = NotifyingJournal::in_memory();
        let reads = Grouping::default();
        let start: jiff::Timestamp = "2026-12-02T15:00:00Z".parse().unwrap();
        let mut asked = None;
        // A burst, a positions move, inside the cadence after it, past it, an
        // edit the venue applied and the pass after it.
        for (secs, held_moved, regrouped, total) in [
            (0, false, false, 1),
            (1, false, false, 1),
            (2, false, false, 1),
            (3, false, false, 1),
            (4, true, false, 2),
            (33, false, false, 2),
            (34, false, false, 3),
            (35, false, true, 4),
            (36, false, false, 4),
        ] {
            if regrouped {
                read_model.money().regrouped(ACCOUNT);
            }
            let now = start + jiff::SignedDuration::from_secs(secs);
            poll_groups(
                ACCOUNT,
                Some(&reads),
                &read_model,
                &journal,
                now,
                held_moved,
                &mut asked,
            )
            .await;
            assert_eq!(reads.asked(), total, "at {secs}s");
        }
    }

    mod adopt {
        use super::super::{adoption, venue_filled};
        use crate::{TradingError, Word};
        use rust_decimal::Decimal;
        use taji_brokerage::OrderKind;
        use taji_brokerage::execution::{Asked, Execution, LegRole, LegState, OrderSnapshot};
        use taji_brokerage::intent::{Exec, Instrument, Leg, NetPrice, Side, Stop, Tranche};
        use taji_brokerage::order::Leg as At;

        fn d(n: i64) -> Decimal {
            Decimal::from(n)
        }

        fn leg(role: Option<LegRole>, side: Side, price: Option<i64>) -> LegState {
            LegState {
                instrument_id: "AMD".to_string(),
                side,
                executions: Vec::new(),
                role,
                order_id: role.map(|r| format!("{r:?}")),
                state: None,
                tranche: None,
                price: price.map(d),
                limit: None,
                filled: None,
            }
        }

        /// A working order on AMD, asked to buy 5 at `limit` and `stop`, listing `legs`.
        fn listed(limit: Option<i64>, stop: Option<i64>, legs: Vec<LegState>) -> OrderSnapshot {
            OrderSnapshot {
                native_id: None,
                order_id: "head".to_string(),
                ref_id: None,
                state: "accepted".to_string(),
                cancelable: true,
                legs,
                asked: Some(Asked {
                    symbol: "AMD".to_string(),
                    side: Side::Buy,
                    qty: d(5),
                    limit: limit.map(d),
                    stop: stop.map(d),
                    tif: None,
                    group: Vec::new(),
                    algo: None,
                    volatility: None,
                    effect: None,
                    legs: Vec::new(),
                    net: None,
                    fixed: None,
                }),
                why: None,
            }
        }

        fn bracket() -> OrderSnapshot {
            let mut entry = leg(Some(LegRole::Entry), Side::Buy, Some(200));
            entry.order_id = None;
            listed(
                Some(200),
                None,
                vec![
                    entry,
                    leg(Some(LegRole::Take), Side::Sell, Some(220)),
                    leg(Some(LegRole::Stop), Side::Sell, Some(190)),
                ],
            )
        }

        fn exits(kind: &OrderKind) -> (Option<&Exec>, Side, &[Tranche]) {
            let OrderKind::Order {
                entry, side, exits, ..
            } = kind
            else {
                panic!("an order: {kind:?}")
            };
            (entry.as_ref(), *side, exits)
        }

        fn tranche(take: Option<i64>, stop: i64) -> Tranche {
            Tranche {
                qty: d(5),
                take: take.map(d),
                stop: Stop {
                    price: d(stop),
                    limit: None,
                    adjust: None,
                },
                oca: Default::default(),
            }
        }

        fn refusal(snapshot: &OrderSnapshot) -> String {
            match adoption(snapshot) {
                Err(TradingError::Break {
                    word: Word::NotAdoptable,
                    detail,
                }) => detail,
                other => panic!("not_adoptable, got {other:?}"),
            }
        }

        #[test]
        fn a_bracket_adopts_as_one_order_of_one_tranche() {
            let (kind, price) = adoption(&bracket()).expect("a bracket adopts");
            assert_eq!(price, d(200));
            assert_eq!(
                exits(&kind),
                (
                    Some(&Exec::Limit(d(200))),
                    Side::Buy,
                    &[tranche(Some(220), 190)][..]
                )
            );
        }

        /// TradeStation numbers the entry tranche 0 and the exits 0 too.
        #[test]
        fn a_bracket_numbering_every_member_tranche_0_adopts() {
            let mut group = bracket();
            for l in &mut group.legs {
                l.tranche = Some(0);
            }
            assert!(adoption(&group).is_ok());
        }

        #[test]
        fn an_oco_adopts_with_no_entry_on_its_members_side() {
            let mut take = leg(Some(LegRole::Take), Side::Sell, Some(220));
            take.order_id = None;
            let oco = listed(
                Some(220),
                None,
                vec![take, leg(Some(LegRole::Stop), Side::Sell, Some(190))],
            );
            let (kind, price) = adoption(&oco).expect("an OCO adopts");
            assert_eq!(price, d(190));
            assert_eq!(
                exits(&kind),
                (None, Side::Sell, &[tranche(Some(220), 190)][..])
            );
        }

        #[test]
        fn a_stop_only_oto_adopts_with_no_take() {
            let mut oto = bracket();
            oto.legs.remove(1);
            let (kind, _) = adoption(&oto).expect("an OTO adopts");
            assert_eq!(
                exits(&kind),
                (
                    Some(&Exec::Limit(d(200))),
                    Side::Buy,
                    &[tranche(None, 190)][..]
                )
            );
        }

        #[test]
        fn a_plain_option_limit_adopts_with_its_effect() {
            let mut order = listed(Some(3), None, vec![leg(None, Side::Buy, None)]);
            let asked = order.asked.as_mut().unwrap();
            asked.symbol = "SPY261218C00500000".to_string();
            asked.effect = Some(taji_brokerage::intent::PositionIntentEffect::Close);
            let (kind, _) = adoption(&order).expect("an option limit adopts");
            let OrderKind::Order {
                instrument, effect, ..
            } = kind
            else {
                panic!("an order")
            };
            assert!(matches!(instrument, Instrument::Option { .. }));
            assert_eq!(
                effect,
                Some(taji_brokerage::intent::PositionIntentEffect::Close)
            );
        }

        fn vertical() -> OrderSnapshot {
            let option = |s: &str, side| Leg {
                instrument: Instrument::of_symbol(s).expect("an OCC symbol"),
                side,
                ratio: 1,
                effect: None,
            };
            let mut order = listed(
                None,
                None,
                vec![leg(None, Side::Sell, None), leg(None, Side::Buy, None)],
            );
            let asked = order.asked.as_mut().unwrap();
            asked.symbol = "SPY".to_string();
            asked.side = Side::Sell;
            asked.qty = d(2);
            asked.legs = vec![
                option("SPY261218P00500000", Side::Sell),
                option("SPY261218P00495000", Side::Buy),
            ];
            asked.net = Some(NetPrice::Credit(Decimal::new(125, 2)));
            order
        }

        #[test]
        fn a_spread_adopts_at_its_net() {
            let order = vertical();
            let (kind, price) = adoption(&order).expect("a spread adopts");
            assert_eq!(price, Decimal::new(125, 2));
            let OrderKind::Spread { legs, qty, net, .. } = kind else {
                panic!("a spread")
            };
            assert_eq!(legs, order.asked.unwrap().legs);
            assert_eq!(qty, d(2));
            assert_eq!(net, NetPrice::Credit(Decimal::new(125, 2)));
        }

        #[test]
        fn adopt_refuses_by_the_venue_or_the_shape() {
            let fixed = {
                let mut o = bracket();
                o.asked.as_mut().unwrap().fixed = Some("venue: not editable".into());
                o
            };
            let undescribed = {
                let mut o = vertical();
                o.asked.as_mut().unwrap().legs.clear();
                o
            };
            let no_net = {
                let mut o = vertical();
                o.asked.as_mut().unwrap().net = None;
                o
            };
            let crypto = {
                let mut o = listed(Some(200), None, vec![leg(None, Side::Buy, None)]);
                o.asked.as_mut().unwrap().symbol = "BTC/USD".into();
                o
            };
            let stop_limit = listed(Some(200), Some(199), vec![leg(None, Side::Buy, None)]);
            let market = listed(None, None, vec![leg(None, Side::Buy, None)]);
            let tranches = {
                let mut o = bracket();
                o.legs[2].tranche = Some(1);
                o
            };
            let no_stop = {
                let mut o = bracket();
                o.legs.remove(2);
                o
            };
            let unpriced = {
                let mut o = bracket();
                o.legs[1].price = None;
                o
            };
            let stop_limit_exit = {
                let mut o = bracket();
                o.legs[2].limit = Some(d(189));
                o
            };
            for (order, why) in [
                (fixed, "venue: not editable"),
                (undescribed, "the venue does not describe its legs"),
                (no_net, "the venue does not state its net"),
                (
                    crypto,
                    "Taji does not read a crypto order's symbol from this venue",
                ),
                (stop_limit, "a stop-limit does not re-price"),
                (market, "a market order has no price to move"),
                (tranches, "a group of several tranches"),
                (no_stop, "an exit with no stop"),
                (unpriced, "the venue does not state its take"),
                (stop_limit_exit, "a stop-limit exit"),
            ] {
                assert_eq!(refusal(&order), format!("head cannot be adopted: {why}"));
            }
        }

        fn executed(qty: i64) -> Execution {
            Execution {
                price: d(200),
                quantity: d(qty),
                timestamp: "2026-12-02T15:00:00Z".to_string(),
                execution_id: None,
                fee: None,
                fee_in_kind: None,
                corrects: None,
            }
        }

        #[test]
        fn venue_filled_reads_the_entry_or_the_addressed_member() {
            let mut group = bracket();
            group.legs[0].executions = vec![executed(2), executed(1)];
            group.legs[2].filled = Some(d(4));
            group.legs[2].executions = vec![executed(1)];
            assert_eq!(venue_filled(&group, None), d(3));
            assert_eq!(venue_filled(&group, Some((0, At::Stop))), d(4));
            assert_eq!(venue_filled(&group, Some((0, At::Take))), d(0));
            assert_eq!(venue_filled(&group, Some((1, At::Stop))), d(0));
        }
    }
}
