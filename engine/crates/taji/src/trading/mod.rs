//! Trading, app-side: the chart objects and the bridge to `taji-trading`.
//!
//! No money-shaped state lives here. The draft, the plan, the pending reprice
//! and the venue's last word on every order are the model's, read off its tree;
//! what is here is the geometry that draws the answer. `tests/trading_vs_code.rs`
//! scans this directory to keep any edge to the assistant runtime from ever
//! appearing.

pub mod bridge;
pub mod config;
pub mod objects;
#[cfg(any(test, feature = "test-support"))]
pub(crate) mod rig;
pub mod stakes;
pub mod ticket;

use std::collections::HashMap;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::sync::{Arc, Weak};
use std::time::{Duration, Instant};

use futures_util::FutureExt;
use rust_decimal::Decimal;
use rust_decimal::prelude::ToPrimitive;
use serde_json::Value;
use taji_brokerage::intent::{Instrument, OrderKind};
use taji_chart_objects::geometry::ChartObjectState;
use taji_chart_objects::id::ObjectId;
use taji_chart_objects::source::{ChartObjectSource, DeskId, ObjectOwner};
#[cfg(test)]
use taji_trading::Exec;
use taji_trading::{
    Actor, Arm, Draft, Inferred, LineState, ModelEvent, Size, SymbolView, TradingModel, session,
};
use tokio::runtime::Handle;
use uuid::Uuid;

use crate::strategies::Strategies;

use crate::entitlements::link::AccountState;
use bridge::TradingBridge;
use objects::{OrderLine, PlanLegLine, PlanNote, PositionLine};

/// How long a failed row waits before each probe: the attempts so far index
/// it, the last repeating.
const RETRY: [Duration; 5] = [
    Duration::from_secs(30),
    Duration::from_secs(60),
    Duration::from_secs(120),
    Duration::from_secs(300),
    Duration::from_secs(600),
];

/// How long the venue's last word stays on the chart.
const ECHO_LINGER: Duration = Duration::from_secs(2);

#[cfg(any(test, feature = "test-support"))]
use taji_types::testing::HANG;

/// The venue's last word on `symbol`, drawn on the chart until it ages out: a
/// place, a reprice, a cancel, or a refusal. One at a time, newest wins.
#[derive(Debug, Clone)]
struct VenueEcho {
    symbol: String,
    text: String,
    /// The price the answer is about, where the app knows it: the seat of last
    /// resort, so a receipt is never posted with nowhere to draw it.
    at_price: Option<f64>,
    at: Instant,
}

/// What a (re)boot binds over: the rows on disk, the state dir and the vault
/// session. Read once by the caller so a test can hand its own.
#[derive(Clone)]
struct Ground {
    rows: Vec<taji_trading::Account>,
    state_dir: std::path::PathBuf,
    vault: Option<Arc<taji_secrets::UnlockedVault>>,
    /// How long [`Self::now`] read them for, on the loop: zero for a test's.
    read: Duration,
}

fn sweep_stored_sign_ins(state_dir: &std::path::Path, vault: &taji_secrets::UnlockedVault) {
    crate::entitlements::data_key::remove_unseated(state_dir, vault, &taji_trading::hub::seats());
}

impl Ground {
    fn now() -> Self {
        let reading = Instant::now();
        let (rows, state_dir, vault) = (
            TradingState::accounts(),
            taji_persist::state_dir(),
            crate::entitlements::vault::session(),
        );
        Self {
            rows,
            state_dir,
            vault,
            read: reading.elapsed(),
        }
    }

    /// The rows `state_dir` holds, the vault closed: a kernel test's.
    #[cfg(any(test, feature = "test-support"))]
    fn at(state_dir: &std::path::Path) -> Self {
        Self {
            rows: taji_trading::accounts::read_all(state_dir),
            state_dir: state_dir.to_path_buf(),
            vault: None,
            read: Duration::ZERO,
        }
    }
}

/// Why a reboot ran, named on its `held the loop` line, so the time it held
/// the loop is read per trigger.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Trigger {
    Boot,
    Unlock,
    Credential,
    Rebind,
    Probed,
    /// The boot a request during the last flight asked for.
    Next,
}

impl Trigger {
    fn word(self) -> &'static str {
        match self {
            Self::Boot => "boot",
            Self::Unlock => "unlock",
            Self::Credential => "credential",
            Self::Rebind => "rebind",
            Self::Probed => "probed",
            Self::Next => "next",
        }
    }
}

/// The loop time one reboot held before its flight left: the ground read by
/// its caller, the kept books marked (the flight renders them), the runners
/// asked to park or stop, the unseat, the prepare.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Held {
    ground: Duration,
    preserve: Duration,
    runners: Duration,
    unseat: Duration,
    prepare: Duration,
    carry: bool,
    trigger: Trigger,
}

impl std::fmt::Display for Held {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let ms = |d: Duration| d.as_millis();
        write!(
            f,
            "reboot held the loop {} ms (ground={} preserve={} runners={} unseat={} prepare={} carry={} trigger={})",
            ms(self.ground + self.preserve + self.runners + self.unseat + self.prepare),
            ms(self.ground),
            ms(self.preserve),
            ms(self.runners),
            ms(self.unseat),
            ms(self.prepare),
            self.carry,
            self.trigger.word()
        )
    }
}

/// The history plane the wire's `data/*` reads answer through, re-seated
/// whenever the trading root is.
///
/// Not the `Arc<Hub>` itself: a relink builds a NEW root over the credential
/// the user just sealed, and a wire holding the old hub would keep fetching
/// over the one it replaced, losing the vault-read-per-request rule. With no root seated the dataset cache still
/// answers, which is [`taji_trading::hub::Local`].
/// It holds the seated books too, which the views read, and what each
/// seated hub tells as its upstreams move ([`Plane::frame`]).
#[derive(Default)]
pub struct Plane(
    std::sync::Mutex<Option<Arc<taji_trading::hub::Hub>>>,
    std::sync::Mutex<Vec<TradingModel>>,
    std::sync::Mutex<Option<taji_trading::hub::Moved>>,
);

impl Plane {
    fn seat(&self, hub: Option<Arc<taji_trading::hub::Hub>>, models: Vec<TradingModel>) {
        if let Some(hub) = &hub {
            hub.seat_asked();
            switch_data(hub);
            if let Some(moved) = self.moved() {
                hub.on_moved(moved);
            }
        }
        let rows = |hub: &Option<Arc<taji_trading::hub::Hub>>| {
            hub.as_ref().map(|hub| hub.rows()).unwrap_or_default()
        };
        let mut seated = self
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let switched = rows(&seated) != rows(&hub);
        *seated = hub;
        // Told under the lock `held` reads under, as a hub tells its own moves:
        // a reader that sees the switch finds it already told.
        if switched && let Some(moved) = self.moved() {
            moved();
        }
        drop(seated);
        *self
            .1
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = models;
    }

    /// Every seated book's model.
    #[must_use]
    pub fn models(&self) -> Vec<TradingModel> {
        self.1
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    /// The seated hub, `None` with no root.
    pub fn held(&self) -> Option<Arc<taji_trading::hub::Hub>> {
        self.0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    /// The seated hub's providers on or off as the `data.<provider>`
    /// settings now say.
    pub fn switch_data(&self) {
        if let Some(hub) = self.held() {
            switch_data(&hub);
        }
    }

    /// The seated hub's upstreams, one row each; none with no root.
    #[must_use]
    pub fn rows(&self) -> Vec<taji_trading::hub::Upstream> {
        self.held().map(|hub| hub.rows()).unwrap_or_default()
    }

    /// Each seated hub's upstream opening, closing, lapsing or re-dialing
    /// frames `data/hub` and `data/liveness` on `changes` as it moves, under
    /// the hub's lock ([`taji_trading::hub::Hub::on_moved`]), and so does a
    /// seat that changes the upstreams read: a wire verb answered after the
    /// move counts it in its `seq`. While a source declares an option, `link`
    /// too, whose `data.<provider>.options[].state` the move can have changed;
    /// the `link` in `small` composed before it goes stale.
    pub fn frame(&self, changes: crate::wire::ws::Stamper, small: crate::wire::ws::Carried) {
        let moved: taji_trading::hub::Moved = Arc::new(move || {
            for path in ["data/hub", "data/liveness"] {
                changes.send(taji_trading::ModelEvent::Changed { path: path.into() });
            }
            // The hook names no provider, so any declared option counts.
            if !taji_trading::hub::declared_options().is_empty() {
                small
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .generation += 1;
                changes.send(taji_trading::ModelEvent::Changed {
                    path: "link".into(),
                });
            }
        });
        *self
            .2
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(moved.clone());
        if let Some(hub) = self.held() {
            hub.on_moved(moved);
        }
    }

    fn moved(&self) -> Option<taji_trading::hub::Moved> {
        self.2
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }
}

/// `hub`'s providers off where its state dir's `data.<provider>` setting is
/// `false`, and their options on where `data.<provider>.<key>` is `true`.
pub(crate) fn switch_data(hub: &taji_trading::hub::Hub) {
    hub.data_off(crate::wire::settings::data_off(hub.state_dir()));
    hub.options_on(crate::wire::settings::options_on(hub.state_dir()));
}

#[async_trait::async_trait]
impl taji_trading::hub::HistoryPlane for Plane {
    fn hub(&self) -> Option<Arc<taji_trading::hub::Hub>> {
        self.held()
    }

    async fn fetch(
        &self,
        g: &taji_brokerage::Get,
        policy: &taji_brokerage::Policy,
        paid: &taji_trading::hub::store::Paid,
    ) -> Result<taji_brokerage::Answer, taji_brokerage::ReadError> {
        match self.held() {
            Some(hub) => hub.fetch(g, policy, paid).await,
            None => taji_trading::hub::Local.fetch(g, policy, paid).await,
        }
    }

    async fn get(
        &self,
        g: &taji_brokerage::Get,
        policy: &taji_brokerage::Policy,
        now: i64,
    ) -> Result<Result<taji_brokerage::Answer, taji_brokerage::Miss>, taji_brokerage::ReadError>
    {
        match self.held() {
            Some(hub) => hub.get(g, policy, now).await,
            None => taji_trading::hub::Local.get(g, policy, now).await,
        }
    }

    fn held_spans(
        &self,
        product: Option<taji_brokerage::DataProduct>,
        symbols: &[taji_brokerage::Subject],
    ) -> Vec<taji_brokerage::HeldSpan> {
        match self.held() {
            Some(hub) => hub.held_spans(product, symbols),
            None => taji_trading::hub::Local.held_spans(product, symbols),
        }
    }

    async fn prefetch_chain(&self, item: &taji_brokerage::Subject) {
        if let Some(hub) = self.held() {
            hub.prefetch_chain(item).await;
        }
    }

    fn linked(&self) -> Vec<taji_brokerage::ProviderId> {
        self.held()
            .map(|hub| taji_trading::hub::HistoryPlane::linked(&*hub))
            .unwrap_or_default()
    }

    fn grants(&self) -> taji_trading::hub::grants::Grants {
        self.held().map(|hub| hub.grants()).unwrap_or_default()
    }

    fn source(
        &self,
        ask: &taji_brokerage::Get,
        span: taji_trading::hub::products::Span,
        class: taji_brokerage::InstrumentClass,
        policy: &taji_brokerage::Policy,
    ) -> Result<Vec<taji_brokerage::ProviderId>, taji_brokerage::ReadError> {
        match self.held() {
            Some(hub) => hub.source(ask, span, class, policy),
            None => Err(taji_trading::hub::source::not_served(
                ask.product,
                Some(class),
                Vec::new(),
            )),
        }
    }

    fn stream(
        &self,
        ask: &taji_brokerage::StreamAsk,
        policy: &taji_brokerage::Policy,
    ) -> Result<taji_trading::hub::Feed, taji_brokerage::ReadError> {
        match self.held() {
            Some(hub) => hub.stream(ask, policy),
            None => taji_trading::hub::Local.stream(ask, policy),
        }
    }
}

/// Everything the app holds for trading.
pub struct TradingState {
    /// `None` when the root refused to boot: every verb is then a no-op with
    /// one log line, and the app still runs.
    pub bridge: Option<TradingBridge>,
    /// Every row the running root did not bring up, with why — `link.accounts`
    /// reads it.
    unbound: std::collections::BTreeMap<String, String>,
    /// Per-symbol chart objects, rebuilt whole from the model's tree. The undo
    /// stack inside is present and never written.
    pub objects: HashMap<String, ChartObjectState>,
    /// The last fold per symbol, refreshed by [`TradingState::rebuild`].
    views: HashMap<String, SymbolView>,
    echoed: Option<VenueEcho>,
    /// The receipt already posted per intent, so a node that changed for
    /// another reason does not re-post an answer the trader has already read.
    said: HashMap<Uuid, String>,
    /// A snapshot boot's `trading.json` — the subtree as it was recorded, which
    /// is what [`Self::rebuild`] draws from when there is no model. Read-only
    /// by construction: nothing here writes it, and no verb can, because a
    /// recording has no bridge.
    pinned: Option<Value>,
    /// The armed strategies: their rows in force and the holds the vault
    /// states go into every build, and onto the seated root as they change.
    strategies: Strategies,
    /// The last change put on the seated root ([`Self::apply`]): the next
    /// waits for it, so changes land in the order they were made.
    applying: Option<Applied>,
    /// The events log each strategy hold a change puts on the root is
    /// told to ([`Self::hear_holds`]).
    holds_heard: Option<Arc<crate::wire::events::Events>>,
    /// The sources every hub a (re)boot seats holds.
    vendors: taji_trading::hub::Vendors,
    /// The longest the strategies' lanes may take to park; a test
    /// shortens it.
    park_deadline: Duration,
    /// The strategies' lanes parked as the seated root dropped, waited on
    /// by the next flight before it boots ([`retire`]).
    parking: crate::strategies::park::Parking,
    /// The seated root's hub, for the wire's `data/*` reads. Re-seated beside
    /// the runners, which is every place the bridge changes.
    plane: Arc<Plane>,
    /// The handle the NATIVE window composes on — the window's choice, not the
    /// kernel's, which holds every bound row and no favourite (the web page
    /// picks its own). The first bound row in link order whose arm is not sim,
    /// else sim; a recording's the same way over what it pinned. Recomputed on
    /// every seat.
    pub book: Option<String>,
    /// The (re)boot generation: a boot lands under the one it started, a
    /// rebind or retry timer wakes under the seated one, and a later boot
    /// makes any of them stale.
    boots: u64,
    /// How a flight's end and a rebind or retry timer reach the kernel loop,
    /// which owns this state.
    wake: Option<Arc<dyn Fn(Wake) + Send + Sync>>,
    /// The boot or the probe running off the kernel loop, one at a time.
    flight: Option<Flight>,
    /// What boots once the flight lands, for a request that came during it.
    next: Option<Next>,
    /// The carry a credential change during a probe kept as it dropped the
    /// seated root: every arm but the changed record's, for the boot after
    /// the probe.
    pending: Option<taji_trading::config::Carry>,
    /// The rows the flight is bringing up.
    connecting: std::collections::BTreeSet<String>,
    /// The rows the last boot left behind a locked vault, and any failed row
    /// whose retry fell due while it is.
    locked: std::collections::BTreeSet<String>,
    /// The rows a probe may bring up, each with its failed probes so far; a
    /// row leaves once it binds.
    failed: std::collections::BTreeMap<String, u32>,
    /// The failed rows whose retry fell due during another row's probe, each
    /// probed in turn once that one fails: no seat follows to re-arm them.
    due: std::collections::BTreeSet<String>,
    /// The probe generation: a probe lands under the one it started.
    probes: u64,
    /// The rows a carry reboot keeps bound through its flight, each with the
    /// classes its model traded: `link` reads them `bound` and `settling`, and
    /// a seat on one stays seated. Empty once the flight lands.
    kept: crate::entitlements::link::Bound,
    /// Each kept row's model from [`Self::leave`] until the flight renders it
    /// at quiesce ([`Wake::Preserved`]): read, never written (a verb on it is
    /// `settling`), and let go then, since a model holds the root the flight
    /// replaces.
    keeping: Vec<TradingModel>,
    /// Each kept row's `trading/<id>` subtree as the flight rendered its
    /// model once the old root was quiet, its order history under `history`,
    /// which a read answers until the flight lands: data, never a model.
    preserved: Arc<std::collections::BTreeMap<String, Value>>,
    /// `trading/exits` as the flight rendered it beside the kept books.
    preserved_exits: Option<Value>,
    /// What marking the kept books cost the reboot that took them, on the loop.
    preserving: Duration,
    /// The last root a flight landed, seated or not: the next flight boots
    /// only once nothing holds it, so no two roots write one journal.
    landed_root: Option<Weak<taji_trading::TradingRoot>>,
    /// How long a flight waits for that root to go before it fails closed,
    /// and how long a flight that failed so waits to boot again.
    exit_wait: Duration,
    /// Every reboot's [`Held`], for a test to read.
    #[cfg(test)]
    held: Vec<Held>,
    /// Each flight's steps as [`retire`] and the boot took them, for a test.
    #[cfg(any(test, feature = "test-support"))]
    flown: Arc<std::sync::Mutex<Vec<&'static str>>>,
    /// What each landed render took on its flight, for a test.
    #[cfg(test)]
    rendered: Vec<Duration>,
}

/// What a boot asked for as `next` carries: `pending`, the carry a credential
/// change during a probe kept as it dropped the seated root, else off
/// `bridge`, the root it replaces. An unlock's hub seats what the opened vault
/// links before it is asked whether it carries.
fn carried(
    next: Next,
    pending: Option<taji_trading::config::Carry>,
    bridge: Option<TradingBridge>,
    ground: &Ground,
) -> Option<taji_trading::config::Carry> {
    let carry = match (pending, bridge) {
        (Some(carry), _) => carry,
        (None, Some(bridge)) => bridge.root.carry(),
        (None, None) => return None,
    };
    match next {
        Next::Fresh => None,
        Next::Carry => Some(carry),
        Next::Opened => {
            carry.hub.unlocked(ground.vault.as_ref());
            carry
                .hub
                .carries(&ground.rows, &ground.state_dir, ground.vault.as_ref())
                .then_some(carry)
        }
    }
}

/// A change [`TradingState::apply`] put on the seated root, done once it resolves.
type Applied = futures_util::future::Shared<futures_util::future::BoxFuture<'static, ()>>;

/// What reaches the kernel loop for [`TradingState::woke`].
#[derive(Debug)]
pub enum Wake {
    /// A rate-limited row's wait passed, under the seated boot's generation.
    Rebind(u64),
    /// A flight's boot landed, under the generation it started.
    Booted(u64, Box<Result<TradingBridge, taji_trading::TradingError>>),
    /// A failed row's retry fell due, under the seated boot's generation.
    Due(u64, String),
    /// A row's probe landed, under the probe generation it started.
    Probed(
        u64,
        String,
        Box<Result<taji_trading::config::Armed, taji_trading::config::ProbeFailed>>,
    ),
    /// A flight rendered the books it keeps once their old root was quiet,
    /// under the generation it started.
    Preserved(u64, Box<Rendered>),
    /// An armed child's lane turned off ([`Strategies::offs`]).
    Children,
    /// The minute's sweep of the strategies' expiries ([`Strategies::swept`]).
    Sweep,
}

/// The books a flight keeps bound, rendered off the loop at quiesce.
#[derive(Debug)]
pub struct Rendered {
    /// Each kept row's `TradingModel::snapshot_with_history`.
    books: std::collections::BTreeMap<String, Value>,
    /// `trading/exits`, the one node across accounts.
    exits: Option<Value>,
    /// What rendering them took on the flight.
    took: Duration,
}

impl Rendered {
    /// `models`' books, off the loop, once their root has quiesced: its journal
    /// takes no append and its read model was refolded over every event it took,
    /// so the orders rendered are the journal's last word.
    fn of(models: &[TradingModel]) -> Self {
        let rendering = Instant::now();
        let mut rendered = Self {
            books: std::collections::BTreeMap::new(),
            exits: models.first().map(|model| model.exits().node()),
            took: Duration::ZERO,
        };
        for model in models {
            let id = model.account().to_string();
            rendered.books.insert(id, model.snapshot_with_history());
        }
        rendered.took = rendering.elapsed();
        rendered
    }
}

/// The one boot off the kernel loop: what it read, so a request during it can
/// tell whether the boot already answers it.
enum Flight {
    Boot {
        token: u64,
        vault: Option<Arc<taji_secrets::UnlockedVault>>,
        accounts: Vec<taji_trading::Account>,
    },
    /// One failed row's arm built and asked apart from the seated root.
    Probe { id: u64, account: String },
}

/// The boot a request during a flight asks for, the greatest asked winning:
/// over the landed root's arms, over its hub iff it carries what the opened
/// vault would, or over nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Next {
    Carry,
    Opened,
    Fresh,
}

impl TradingState {
    /// Boot the trading root over every account this device has linked.
    ///
    /// A flight, as every reboot: this answers with the hub seated and every
    /// row `connecting`, and the root seats when `wake` reaches
    /// [`Self::woke`]. A boot failure is logged, not fatal: the chart is the
    /// app, and a trader with no order path still has one. `hub` `None` boots
    /// one off the vault; every hub booted holds `vendors`. `strategies`'
    /// lanes act as its rows on each root seated, and it is swept every
    /// [`crate::strategies::SWEEP`].
    pub fn boot(
        tokio: &Handle,
        tx: impl Fn(ModelEvent) + Send + Sync + 'static,
        hub: Option<Arc<taji_trading::hub::Hub>>,
        vendors: taji_trading::hub::Vendors,
        strategies: Strategies,
        wake: impl Fn(Wake) + Send + Sync + 'static,
    ) -> Self {
        let ground = Ground::now();
        if let Some(vault) = &ground.vault {
            sweep_stored_sign_ins(&ground.state_dir, vault);
        }
        let wake: Arc<dyn Fn(Wake) + Send + Sync> = Arc::new(wake);
        tokio.spawn(sweeping(wake.clone()));
        let mut state = Self {
            wake: Some(wake),
            vendors,
            strategies,
            ..Self::inert()
        };
        state.reboot(
            ground,
            tokio,
            tx,
            hub.map(taji_trading::config::Carry::hub),
            Trigger::Boot,
        );
        state
    }

    /// `id` unbound for `why`, as a boot that could not bring it up leaves it.
    #[cfg(test)]
    pub(crate) fn unbind(&mut self, id: &str, why: &str) {
        self.unbound.insert(id.to_string(), why.to_string());
    }

    /// A boot over `rows` that never lands, its rows `connecting`: the
    /// slowest venue there is, for a kernel test.
    #[cfg(test)]
    pub(crate) fn flying(rows: Vec<taji_trading::Account>) -> Self {
        let mut state = Self {
            wake: Some(Arc::new(|_| {})),
            boots: 1,
            ..Self::inert()
        };
        for row in &rows {
            state.connecting.insert(row.id.clone());
            state.unbound.insert(
                row.id.clone(),
                format!("connecting to {}", row.brokerage.wire()),
            );
        }
        state.flight = Some(Flight::Boot {
            token: 1,
            vault: None,
            accounts: rows,
        });
        state
    }

    /// [`Self::vault_opened`] over `rows` in `state_dir`, the vault closed,
    /// for a kernel test that reads no process state dir.
    #[cfg(test)]
    pub(crate) fn vault_opened_at(
        &mut self,
        rows: Vec<taji_trading::Account>,
        state_dir: &std::path::Path,
        tokio: &Handle,
    ) {
        let ground = Ground {
            rows,
            state_dir: state_dir.to_path_buf(),
            vault: None,
            read: Duration::ZERO,
        };
        let _ = self.vault_opened_over(ground, tokio, |_| {});
    }

    /// The rows `state_dir` holds booted and seated, over a hub that answers
    /// a quote, each later flight landed by [`Self::land_at`]: for a kernel
    /// test.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn seated_at(
        state_dir: &std::path::Path,
        tokio: &Handle,
    ) -> (Self, std::sync::mpsc::Receiver<Wake>) {
        Self::seated_over(state_dir, tokio, Strategies::empty())
    }

    /// [`Self::seated_at`] over `strategies`.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn seated_over(
        state_dir: &std::path::Path,
        tokio: &Handle,
        strategies: Strategies,
    ) -> (Self, std::sync::mpsc::Receiver<Wake>) {
        let (tx, rx) = std::sync::mpsc::channel();
        let mut state = Self {
            wake: Some(Arc::new(move |wake| {
                let _ = tx.send(wake);
            })),
            strategies,
            ..Self::inert()
        };
        let hub = taji_trading::hub::Hub::quiet(tokio.clone());
        let carry = Some(taji_trading::config::Carry::hub(hub));
        state.reboot(Ground::at(state_dir), tokio, |_| {}, carry, Trigger::Boot);
        state.land_at(&rx, state_dir, tokio);
        (state, rx)
    }

    /// The root booted again over the arms it holds, as a rebind boots it,
    /// over the rows `state_dir` holds, for a kernel test.
    #[cfg(test)]
    pub(crate) fn reseat_at(&mut self, state_dir: &std::path::Path, tokio: &Handle) {
        self.reseat_over(Ground::at(state_dir), tokio, |_| {}, Trigger::Rebind);
    }

    /// Every wake off `rx` until the state settles, as the kernel loop takes
    /// them, for a kernel test.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn land_at(
        &mut self,
        rx: &std::sync::mpsc::Receiver<Wake>,
        state_dir: &std::path::Path,
        tokio: &Handle,
    ) {
        while self.settling() {
            let wake = rx.recv_timeout(HANG).expect("the flight lands");
            self.woke_over(wake, || Ground::at(state_dir), tokio, |_| {});
        }
    }

    /// Every wake off `rx` until the flight's render of the kept books lands,
    /// as the kernel loop takes them, for a kernel test.
    #[cfg(test)]
    pub(crate) fn render_at(
        &mut self,
        rx: &std::sync::mpsc::Receiver<Wake>,
        state_dir: &std::path::Path,
        tokio: &Handle,
    ) {
        while !self.keeping.is_empty() {
            let wake = rx.recv_timeout(HANG).expect("the flight renders");
            self.woke_over(wake, || Ground::at(state_dir), tokio, |_| {});
        }
    }

    /// `hub` seated on the plane alone, no root: a kernel test's reads.
    #[cfg(test)]
    pub(crate) fn hold(&self, hub: Arc<taji_trading::hub::Hub>) {
        self.plane.seat(Some(hub), Vec::new());
    }

    /// No root and no arm: every trading verb is a no-op. What a snapshot boot
    /// (`TAJI_SNAPSHOT`) runs on — a recording has no order path.
    #[must_use]
    pub fn inert() -> Self {
        Self {
            bridge: None,
            unbound: std::collections::BTreeMap::new(),
            objects: HashMap::new(),
            views: HashMap::new(),
            echoed: None,
            said: HashMap::new(),
            pinned: None,
            strategies: Strategies::empty(),
            applying: None,
            holds_heard: None,
            vendors: taji_trading::hub::Vendors::builtin(),
            park_deadline: crate::strategies::park::DEADLINE,
            parking: crate::strategies::park::Parking::default(),
            plane: Arc::new(Plane::default()),
            book: None,
            boots: 0,
            wake: None,
            flight: None,
            next: None,
            pending: None,
            connecting: std::collections::BTreeSet::new(),
            locked: std::collections::BTreeSet::new(),
            failed: std::collections::BTreeMap::new(),
            due: std::collections::BTreeSet::new(),
            probes: 0,
            kept: std::collections::BTreeMap::new(),
            keeping: Vec::new(),
            preserved: Arc::default(),
            preserved_exits: None,
            preserving: Duration::ZERO,
            landed_root: None,
            exit_wait: crate::wire::EXIT_WAIT,
            #[cfg(test)]
            held: Vec::new(),
            #[cfg(any(test, feature = "test-support"))]
            flown: Arc::default(),
            #[cfg(test)]
            rendered: Vec::new(),
        }
    }

    /// The history plane the wire reads bars, prices and quotes through. Handed
    /// to the wire once at boot and current from then on.
    #[must_use]
    pub fn plane(&self) -> Arc<Plane> {
        self.plane.clone()
    }

    /// A recording's trading subtree, drawn as lines with no arm behind them:
    /// what `TAJI_SNAPSHOT` boots. Every verb is still a no-op — there is no
    /// bridge — so the lines are read like a venue-held row.
    #[must_use]
    pub fn pinned(trading: Value) -> Self {
        let rows = trading.as_object().into_iter().flatten();
        let book = rows
            .clone()
            .find(|(_, row)| row["account"]["arm"] != "sim")
            .or_else(|| rows.clone().next())
            .map(|(handle, _)| handle.clone());
        Self {
            pinned: Some(trading),
            book,
            ..Self::inert()
        }
    }

    /// The vault holds the credential now — after an unlock, a mint that
    /// follows a link, or a link: a flight starts when a row this device has
    /// is not bound (the old bridge dropped, closing its forwarders), and the
    /// hub seats what a lock dropped. Answers before the flight lands, a row
    /// its carry keeps bound through it.
    pub fn vault_opened(
        &mut self,
        tokio: &Handle,
        tx: impl Fn(ModelEvent) + Send + Sync + 'static,
    ) {
        let _ = self.vault_opened_over(Ground::now(), tokio, tx);
    }

    /// The hub carries iff it opens nothing the now-readable vault would not
    /// and has seated what it does ([`Hub::unlocked`] first, so a venue a link
    /// just added is seated rather than a reason to boot a new hub). During a
    /// flight over this same session and these same rows the flight already
    /// answers it. The strategies are verified again under the open vault
    /// ([`Strategies::unlocked`]), and where no boot follows, what changed is
    /// put on the seated root.
    ///
    /// [`Hub::unlocked`]: taji_trading::hub::Hub::unlocked
    fn vault_opened_over(
        &mut self,
        ground: Ground,
        tokio: &Handle,
        tx: impl Fn(ModelEvent) + Send + Sync + 'static,
    ) -> Option<Applied> {
        let vault = ground.vault.clone();
        if let Some(vault) = &vault {
            sweep_stored_sign_ins(&ground.state_dir, vault);
        }
        if let Some(hub) = self.plane.held() {
            hub.unlocked(vault.as_ref());
        }
        if let Some(vault) = &vault {
            let root = self.bridge.as_ref().map(|bridge| bridge.root.clone());
            let held = |seat: &str| {
                root.as_ref()
                    .map(|root| root.held(seat))
                    .unwrap_or_default()
            };
            self.strategies.unlocked(vault, &held);
        }
        if let Some(Flight::Boot {
            vault: flying,
            accounts,
            ..
        }) = &self.flight
        {
            let same = flying.as_ref().map(Arc::as_ptr) == vault.as_ref().map(Arc::as_ptr)
                && accounts
                    .iter()
                    .map(|row| &row.id)
                    .eq(ground.rows.iter().map(|row| &row.id));
            if !same {
                self.ask(Next::Opened);
                self.mark_connecting(&ground.rows);
            }
        } else if self.flight.is_some() {
            // A probe's row is unbound, so the root boots again once it lands.
            self.ask(Next::Opened);
            self.mark_connecting(&ground.rows);
        } else {
            let bound = self
                .bridge
                .as_ref()
                .map(|b| b.accounts.len())
                .unwrap_or_default();
            if bound != ground.rows.len() {
                let carry = self
                    .leave(tokio)
                    .filter(|b| {
                        b.root
                            .hub()
                            .carries(&ground.rows, &ground.state_dir, ground.vault.as_ref())
                    })
                    .map(|b| b.root.carry());
                self.reboot(ground, tokio, tx, carry, Trigger::Unlock);
                return None;
            }
        }
        self.apply(tokio)
    }

    /// Boot the root again now that the credential sealed under `records`
    /// (each a record of `venue`) CHANGED under a running one — deleted (the
    /// unlink) or replaced (the rotation, a re-link). The hub's `venue` client
    /// on the old key goes at once ([`Hub::relink_venue`]); the root goes only
    /// where it binds a row on one of `records`, and boots again over every
    /// other row's arm and the hub, reading the vault as it is now for those
    /// rows alone: unbound when the record is gone, the new key when it was
    /// replaced. A root that binds none of them keeps running. A boot flying
    /// over a venue row read the vault before the change and `Next` names no
    /// record, so a fresh boot follows it, carrying nothing; so does a probe
    /// of a row on `records`.
    ///
    /// [`Hub::relink_venue`]: taji_trading::hub::Hub::relink_venue
    pub fn reboot_on_credential_change(
        &mut self,
        venue: taji_types::Venue,
        records: &[&str],
        tokio: &Handle,
        tx: impl Fn(ModelEvent) + Send + Sync + 'static,
    ) {
        self.reboot_on_credential_change_over(venue, records, Ground::now, tokio, tx);
    }

    /// Every row of `rows` the seated root does not bind reads `connecting`
    /// until the boot asked behind the flight lands: a link's 200, answered
    /// with the flight still up, names its minted row so, never `unbound`.
    /// A row in `failed` or `locked` reads `connecting` too until then, its
    /// reason replaced: the asked boot reads every row's credential again.
    fn mark_connecting(&mut self, rows: &[taji_trading::Account]) {
        let bound = self.bound();
        for row in rows.iter().filter(|row| !bound.contains_key(&row.id)) {
            if self.connecting.insert(row.id.clone()) {
                self.unbound.insert(
                    row.id.clone(),
                    format!("connecting to {}", row.brokerage.wire()),
                );
            }
        }
        self.tell();
    }

    fn reboot_on_credential_change_over(
        &mut self,
        venue: taji_types::Venue,
        records: &[&str],
        ground: impl FnOnce() -> Ground,
        tokio: &Handle,
        tx: impl Fn(ModelEvent) + Send + Sync + 'static,
    ) {
        if let Some(Flight::Boot { accounts, .. }) = &self.flight {
            if accounts.iter().any(|row| row.arm() != Arm::Sim) {
                self.ask(Next::Fresh);
            }
            return;
        }
        let ground = ground();
        if let Some(hub) = self.plane.held() {
            hub.relink_venue(venue, ground.vault.as_ref());
        }
        let on = |row: &taji_trading::Account| records.contains(&row.record.as_str());
        let kept = self.carry_without(records, &ground.rows);
        let probing = match &self.flight {
            Some(Flight::Probe { account, .. }) => Some(account.clone()),
            _ => None,
        };
        let Some(probing) = probing else {
            if let Some(kept) = kept {
                // The carried reboot parks the strategies' lanes; `retire`
                // quiesces the old root and waits it out before the boot.
                let _ = self.leave(tokio);
                self.reboot(ground, tokio, tx, Some(kept), Trigger::Credential);
            }
            return;
        };
        if ground.rows.iter().any(|row| row.id == probing && on(row)) {
            self.ask(Next::Fresh);
        }
        match kept {
            // A seated root on the old key goes now, as with no flight; the
            // boot after the probe carries the rest.
            Some(kept) => {
                self.park(tokio);
                if let Some(bridge) = self.bridge.take() {
                    for row in &bridge.accounts {
                        self.unbound.insert(
                            row.id.clone(),
                            format!("connecting to {}", row.brokerage.wire()),
                        );
                        self.connecting.insert(row.id.clone());
                    }
                }
                self.unseat();
                self.plane.seat(Some(kept.hub.clone()), Vec::new());
                self.tell();
                self.pending = Some(kept);
                self.ask(Next::Carry);
            }
            None => {
                self.pending = self.pending.take().map(|carry| {
                    records.iter().fold(carry, |carry, record| {
                        carry.without_record(record, &ground.rows)
                    })
                });
            }
        }
    }

    /// The seated root's carry less every arm on `records`, where it holds
    /// one (a waiting row's included) or one `rows` no longer has: what a
    /// credential change boots over. `None` when the root holds none, so
    /// nothing reboots.
    fn carry_without(
        &self,
        records: &[&str],
        rows: &[taji_trading::Account],
    ) -> Option<taji_trading::config::Carry> {
        let whole = self.bridge.as_ref()?.root.carry();
        let all = whole.accounts().count();
        let kept = records
            .iter()
            .fold(whole, |carry, record| carry.without_record(record, rows));
        (kept.accounts().count() != all).then_some(kept)
    }

    /// Nothing the kernel holds keeps the seated root, its journal or its arms:
    /// the plane, the book and the lanes' view of it let go.
    fn unseat(&mut self) {
        self.forget_kept();
        self.unseat_except();
    }

    /// No row is kept through a flight: no model, book, exits or orders of one.
    fn forget_kept(&mut self) {
        self.kept.clear();
        self.keeping.clear();
        self.preserved = Arc::default();
        self.preserved_exits = None;
    }

    /// [`Self::unseat`] but for the rows [`Self::kept`] holds: the book stays
    /// on one of them. Their models stay only until the flight renders them
    /// at quiesce: each holds the root.
    fn unseat_except(&mut self) {
        self.plane.seat(None, Vec::new());
        if !self
            .book
            .as_ref()
            .is_some_and(|book| self.kept.contains_key(book))
        {
            self.book = None;
        }
        self.tell();
    }

    /// The seated bridge, taken for a reboot with each bound row marked kept,
    /// its model read until the flight renders it once the old root is quiet
    /// (the book moves until then): the reboot keeps bound those its carry
    /// holds. The strategies' lanes park first.
    fn leave(&mut self, tokio: &Handle) -> Option<TradingBridge> {
        self.park(tokio);
        let bridge = self.bridge.take()?;
        let preserving = Instant::now();
        for model in &bridge.models {
            self.kept
                .insert(model.account().to_string(), model.classes().to_vec());
        }
        self.keeping = bridge.models.clone();
        self.preserving = preserving.elapsed();
        Some(bridge)
    }

    /// Every strategy lane parked, from tasks on `tokio`, where a root is
    /// seated: the next flight waits on them before it boots.
    fn park(&mut self, tokio: &Handle) {
        if self.bridge.is_some() {
            let lanes = self.strategies.lanes().park(tokio, self.park_deadline);
            self.parking.add(lanes);
        }
    }

    /// The kernel quits: every strategy lane parked, a park a root drop
    /// left unwaited included; what the quit waits on.
    pub fn quit(&mut self, tokio: &Handle) -> crate::strategies::park::Parking {
        self.park(tokio);
        std::mem::take(&mut self.parking)
    }

    /// Armed children started under `gate` from now on, from tasks on `tokio`.
    pub fn children_under(&mut self, gate: crate::strategies::armed::Gate, tokio: Handle) {
        self.strategies.children_under(gate, tokio);
    }

    /// Each armed child built from now on told into its plugin's `health`.
    pub fn hear_children(&mut self, health: crate::strategies::armed::Health) {
        self.strategies.children_heard_by(health);
    }

    /// Every armed child stopped, once the quit's park is done: what the
    /// quit waits on next.
    pub fn stop_children(&mut self) -> impl Future<Output = ()> + Send + use<> {
        self.strategies.stop_children()
    }

    /// Each armed child as its row stands now, started where a root is
    /// seated once the rows last put on it are; a turn off wakes the loop.
    fn children(&mut self) {
        let told: Option<crate::strategies::armed::Told> =
            (self.wake.clone()).map(|wake| Arc::new(move || wake(Wake::Children)) as _);
        (self.strategies).children(self.bridge.is_some(), self.applying.as_ref(), told.as_ref());
    }

    /// Each hold of a strategy a change puts on the root from now on
    /// told to `events` as an `strategy_held` row ([`Self::apply`]).
    pub fn hear_holds(&mut self, events: Arc<crate::wire::events::Events>) {
        self.holds_heard = Some(events);
    }

    /// The strategies changed (an arm, a disarm or a hold, each made under
    /// the open vault): loaded again, and put on the seated root without a
    /// rebuild ([`Self::apply`]).
    fn strategies_changed_over(
        &mut self,
        vault: Option<&taji_secrets::UnlockedVault>,
        tokio: &Handle,
    ) -> Option<Applied> {
        self.strategies.changed(vault);
        self.apply(tokio)
    }

    /// The plugins moved (an install, an update, a disable, an uninstall):
    /// each row held to its plugin as it is now, put on the seated root, and
    /// its child stopped where its row left force.
    pub fn plugins_moved(&mut self, tokio: &Handle) {
        let vault = crate::entitlements::vault::session();
        let _ = self.plugins_moved_over(vault.as_deref(), tokio);
    }

    fn plugins_moved_over(
        &mut self,
        vault: Option<&taji_secrets::UnlockedVault>,
        tokio: &Handle,
    ) -> Option<Applied> {
        self.strategies.plugins_moved(vault);
        self.apply(tokio)
    }

    /// An account's approvals were switched: each row of an account whose
    /// approvals are now on, not armed by hand, held `approvals_on` and put
    /// on the seated root.
    pub fn approvals_moved(&mut self, tokio: &Handle) {
        let vault = crate::entitlements::vault::session();
        let _ = self.approvals_moved_over(vault.as_deref(), tokio);
    }

    /// Whether a row of `account` holds `approvals_on` no open vault signed
    /// yet ([`Strategies::unsigned_approvals_on`]).
    #[must_use]
    pub fn unsigned_approvals_on(&self, account: &str) -> bool {
        self.strategies.unsigned_approvals_on(account)
    }

    fn approvals_moved_over(
        &mut self,
        vault: Option<&taji_secrets::UnlockedVault>,
        tokio: &Handle,
    ) -> Option<Applied> {
        self.strategies.approvals_moved(vault);
        self.apply(tokio)
    }

    /// A strategy verb answered off the loop, finished on it: the
    /// registry loaded again and put on the seated root, each hold it told
    /// told to `events`, and a resume made; the answer, and what it waits on.
    pub fn strategies_answered(
        &mut self,
        answered: crate::strategies::Answered,
        tokio: &Handle,
    ) -> (crate::wire::Reply, Option<Applied>) {
        let vault = crate::entitlements::vault::session();
        self.answered_over(vault.as_deref(), answered, tokio)
    }

    fn answered_over(
        &mut self,
        vault: Option<&taji_secrets::UnlockedVault>,
        answered: crate::strategies::Answered,
        tokio: &Handle,
    ) -> (crate::wire::Reply, Option<Applied>) {
        use crate::strategies::Answered;
        match answered {
            Answered::Now(reply) => (reply, None),
            Answered::Loaded { reply, told } => {
                let applied = self.strategies_changed_over(vault, tokio);
                let Some(events) = self.holds_heard.clone().filter(|_| !told.is_empty()) else {
                    return (reply, applied);
                };
                let task = tokio.spawn(async move {
                    if let Some(applied) = applied {
                        applied.await;
                    }
                    // The log reads the link through the wire, which may wait on the loop.
                    let _ = tokio::task::spawn_blocking(move || {
                        for (hold, event) in told {
                            events.strategy_held(&hold.account, hold.reason, event);
                        }
                    })
                    .await;
                });
                let told = async move {
                    let _ = task.await;
                }
                .boxed()
                .shared();
                (reply, Some(told))
            }
            Answered::Resume { key, by, over } => {
                let resumed = match self.strategies.resume(vault, &key, by, over) {
                    Err(crate::strategies::arm::Refused::Asks(mut asking)) => {
                        let row = (self.strategies_listed().into_iter()).find(|row| {
                            row.key == key.source()
                                && row.state != crate::wire::strategies::RowState::Proposed
                        });
                        asking.preview = serde_json::to_value(row).unwrap_or_default();
                        Err(crate::strategies::arm::Refused::Asks(asking))
                    }
                    resumed => resumed,
                };
                let applied = resumed.is_ok().then(|| self.apply(tokio)).flatten();
                (crate::wire::strategies::resumed(resumed), applied)
            }
            Answered::Grant {
                id,
                on,
                digest,
                hand,
            } => {
                let granted = (self.strategies).grant(vault, &id, on, digest.as_deref(), hand);
                let applied = granted.is_ok().then(|| self.apply(tokio)).flatten();
                (crate::wire::strategies::granted(granted), applied)
            }
        }
    }

    /// The gate rows of a build: the strategies' rows in force.
    fn gates(&self) -> Vec<taji_trading::SeatGate> {
        self.strategies.in_force()
    }

    /// Why `row` stays off the seated root's rows at `now`, whatever the
    /// registry says: its account is live (O7), or it fails its account's
    /// bounds.
    fn kept_out(&self, row: &taji_trading::SeatGate, now: jiff::Timestamp) -> Option<String> {
        match self.arm_of(&row.account) {
            Some(Arm::Venue {
                env: taji_trading::Env::Live,
                ..
            }) => Some(format!(
                "live: {} is a live account, where no strategy trades yet",
                row.account
            )),
            Some(arm) => row.bounds(&arm, now).err().map(|e| e.to_string()),
            None => None,
        }
    }

    /// Every strategy as `GET /read/strategies` and `link.accounts[].strategies`
    /// list it: what holds each on the registry and the seated root, and
    /// `armed` only for a row whose orders the gate takes now.
    #[must_use]
    pub fn strategies_listed(&self) -> Vec<crate::wire::strategies::Row> {
        let now = taji_types::clock::now();
        let root = self.bridge.as_ref().map(|bridge| bridge.root.clone());
        (self.strategies).listed(root.as_deref(), &|row| self.kept_out(row, now))
    }

    /// What the strategies say now put on the seated root, in a task after
    /// the last change's: a Kernel hold the registry made that its row no
    /// longer calls for lifted, every hold it states latched, then the rows
    /// set. A row its account's arm would refuse (O7's live account, or a
    /// bound it fails) is left out, so it keeps no other row from force.
    /// During a boot's flight the boot after it reads them instead; with no
    /// root seated the next boot does. `None` where nothing changed or
    /// nothing was put.
    fn apply(&mut self, tokio: &Handle) -> Option<Applied> {
        let applied = self.applied(tokio);
        self.children();
        applied
    }

    /// [`Self::apply`]'s rows put on the root.
    fn applied(&mut self, tokio: &Handle) -> Option<Applied> {
        if !self.strategies.take_changed() {
            return None;
        }
        let lanes = self.strategies.lanes().clone();
        if matches!(self.flight, Some(Flight::Boot { .. })) {
            self.ask(Next::Carry);
            lanes.moved();
            return None;
        }
        let Some(root) = self.bridge.as_ref().map(|bridge| bridge.root.clone()) else {
            lanes.moved();
            return None;
        };
        let now = taji_types::clock::now();
        let rows: Vec<taji_trading::SeatGate> = (self.gates().into_iter())
            .filter(|row| match self.kept_out(row, now) {
                Some(why) => {
                    log::warn!("strategies: {why}; not in force");
                    false
                }
                None => true,
            })
            .collect();
        let (holds, kernel) = (self.strategies.signed_holds(), self.strategies.kernel());
        let tell = self.strategies.holds_to_tell();
        let releases = self.strategies.take_releases();
        let gone = self.strategies.take_gone();
        let heard = self.holds_heard.clone();
        let before = self.applying.take();
        let task = tokio.spawn(async move {
            if let Some(before) = before {
                before.await;
            }
            use taji_trading::strategy::Holder;
            for (seat, holder) in releases {
                match holder {
                    Holder::Person => root.release_as_person(&seat).await,
                    Holder::Agent => root.release_as_agent(&seat).await,
                    Holder::Kernel => root.release_as_kernel(&seat).await,
                    Holder::Source => false,
                };
            }
            for (seat, wanted) in kernel {
                let made = (root
                    .held(&seat)
                    .get(&taji_trading::strategy::Holder::Kernel))
                .filter(|reason| crate::strategies::kernel_made(reason))
                .cloned();
                if made.is_some() && made.as_deref() != wanted {
                    root.release_as_kernel(&seat).await;
                }
            }
            let told = held_anew(&root, tell).await;
            root.latch_signed(&holds).await;
            if let Some(events) = heard.filter(|_| !told.is_empty()) {
                // The log reads the link through the wire, which may wait on the loop.
                let _ = tokio::task::spawn_blocking(move || {
                    for (hold, event) in told {
                        events.strategy_held(&hold.account, hold.reason, event);
                    }
                })
                .await;
            }
            let in_force: std::collections::BTreeSet<String> = (rows.iter())
                .filter_map(|row| match &row.source {
                    taji_brokerage::OrderSource::Seat(seat) => Some(seat.clone()),
                    _ => None,
                })
                .collect();
            if let Err(e) = root.set_rows(rows).await {
                log::error!("strategies: the rows were not put in force: {e}");
                lanes.moved();
                return;
            }
            // Only once its row is out of force: a disarmed row is never in force unheld.
            for seat in gone.iter().filter(|seat| !in_force.contains(*seat)) {
                root.release_as_person(seat).await;
                root.release_as_agent(seat).await;
                root.release_as_kernel(seat).await;
            }
            lanes.moved();
        });
        let applied = async move {
            let _ = task.await;
        }
        .boxed()
        .shared();
        self.applying = Some(applied.clone());
        Some(applied)
    }

    fn reseat_over(
        &mut self,
        ground: Ground,
        tokio: &Handle,
        tx: impl Fn(ModelEvent) + Send + Sync + 'static,
        trigger: Trigger,
    ) {
        if self.flight.is_some() {
            self.ask(Next::Carry);
            return;
        }
        let carry = self.leave(tokio).map(|b| b.root.carry());
        self.reboot(ground, tokio, tx, carry, trigger);
    }

    /// A flight's end, a rebind timer, a retry timer or an armed child's
    /// turn off ([`Wake::Children`]), on the kernel loop. `true` once
    /// settled ([`Self::settling`]).
    ///
    /// A rebind boots again over the arms the root holds, so a row the venue
    /// rate limited at boot reconciles once more. A landed boot is seated only
    /// when nothing was asked during its flight: its seat set and
    /// credentials predate the ask, so the asked boot starts instead, over what
    /// the ask lets it carry. A due retry probes its row alone, and only a
    /// probe that answers boots the root again, over its arm.
    pub fn woke(
        &mut self,
        wake: Wake,
        tokio: &Handle,
        tx: impl Fn(ModelEvent) + Send + Sync + 'static,
    ) -> bool {
        self.woke_over(wake, Ground::now, tokio, tx)
    }

    fn woke_over(
        &mut self,
        wake: Wake,
        ground: impl FnOnce() -> Ground,
        tokio: &Handle,
        tx: impl Fn(ModelEvent) + Send + Sync + 'static,
    ) -> bool {
        match wake {
            Wake::Rebind(token) => {
                if token == self.boots {
                    self.reseat_over(ground(), tokio, tx, Trigger::Rebind);
                }
            }
            Wake::Booted(token, booted) => {
                if matches!(&self.flight, Some(Flight::Boot { token: flying, .. }) if *flying == token)
                {
                    self.landed(*booted, ground, tokio, tx);
                }
            }
            Wake::Due(token, row) => {
                if token == self.boots {
                    self.due(row, ground, tokio);
                }
            }
            Wake::Probed(id, row, probed) => {
                if matches!(&self.flight, Some(Flight::Probe { id: flying, account }) if *flying == id && *account == row)
                {
                    self.probed(row, *probed, ground, tokio, tx);
                }
            }
            Wake::Preserved(token, rendered) => {
                if matches!(&self.flight, Some(Flight::Boot { token: flying, .. }) if *flying == token)
                {
                    self.preserved_landed(*rendered);
                }
            }
            Wake::Children => {
                self.strategies.offs(ground().vault.as_deref());
                self.apply(tokio);
            }
            Wake::Sweep => {
                self.strategies.swept(ground().vault.as_deref());
                self.apply(tokio);
            }
        }
        !self.settling()
    }

    /// Desk `desk` deleted: its strategies disarmed and their files removed,
    /// each held `desk_deleted` on the seated root until it is out of force
    /// ([`Strategies::desk_deleted`]).
    pub fn desk_deleted(&mut self, desk: &str, tokio: &Handle) {
        let vault = crate::entitlements::vault::session();
        let _ = self.desk_deleted_over(vault.as_deref(), desk, tokio);
    }

    fn desk_deleted_over(
        &mut self,
        vault: Option<&taji_secrets::UnlockedVault>,
        desk: &str,
        tokio: &Handle,
    ) -> Option<Applied> {
        self.strategies.desk_deleted(vault, desk);
        self.apply(tokio)
    }

    /// The flight rendered the kept books at quiesce: reads answer them from
    /// here on, and the models go, so nothing here holds the old root. The
    /// plane already swapped to the rendered orders on the flight.
    fn preserved_landed(&mut self, rendered: Rendered) {
        #[cfg(test)]
        self.rendered.push(rendered.took);
        let kept = &self.kept;
        let books = rendered
            .books
            .into_iter()
            .filter(|(id, _)| kept.contains_key(id));
        let mut preserved = (*self.preserved).clone();
        preserved.extend(books);
        self.preserved = Arc::new(preserved);
        if rendered.exits.is_some() && !self.kept.is_empty() {
            self.preserved_exits = rendered.exits;
        }
        self.keeping.clear();
    }

    /// `row`'s retry: a probe on the runtime, the row `connecting` until it
    /// lands; `true` once one starts. Dropped during a boot, whose seat arms
    /// it again; during another row's probe it waits for that one. Dropped too
    /// once the row is no longer failed, and when its record is sealed in the
    /// locked vault, whose unlock boots it: the row then reads `locked`.
    fn due(&mut self, row: String, ground: impl FnOnce() -> Ground, tokio: &Handle) -> bool {
        if !self.failed.contains_key(&row) {
            return false;
        }
        match self.flight {
            Some(Flight::Probe { .. }) => {
                self.due.insert(row);
                return false;
            }
            Some(Flight::Boot { .. }) => return false,
            None => {}
        }
        let Ground {
            rows,
            state_dir,
            vault,
            ..
        } = ground();
        let Some(account) = rows.into_iter().find(|account| account.id == row) else {
            return false;
        };
        if vault.is_none()
            && crate::entitlements::vault::state_at(&state_dir)
                == crate::entitlements::vault::VaultState::Locked
            && bridge::sealed(&account, &state_dir)
        {
            self.failed.remove(&row);
            self.unbound
                .insert(row.clone(), taji_brokerage::VAULT_LOCKED.to_string());
            self.locked.insert(row);
            self.tell();
            return false;
        }
        let Some(wake) = self.wake.clone() else {
            return false;
        };
        self.probes += 1;
        let id = self.probes;
        self.flight = Some(Flight::Probe {
            id,
            account: row.clone(),
        });
        self.connecting.insert(row.clone());
        self.unbound.insert(
            row.clone(),
            format!("connecting to {}", account.brokerage.wire()),
        );
        self.tell();
        let mut config = config::for_accounts(std::slice::from_ref(&account), state_dir, vault);
        config.carry = self.plane.held().map(taji_trading::config::Carry::hub);
        // A task, as a boot's flight.
        tokio.spawn(async move {
            let started = Instant::now();
            let probed =
                std::panic::AssertUnwindSafe(taji_trading::TradingRoot::probe(&config, &row))
                    .catch_unwind()
                    .await
                    .unwrap_or_else(|_| {
                        Err(taji_trading::config::ProbeFailed {
                            why: "bind: the probe panicked".into(),
                            retry: true,
                        })
                    });
            let ms = started.elapsed().as_millis();
            match &probed {
                Ok(_) => log::info!("account {row} answered its probe in {ms} ms"),
                Err(why) => log::warn!("account {row} failed its probe in {ms} ms ({why})"),
            }
            wake(Wake::Probed(id, row, Box::new(probed)));
        });
        true
    }

    /// A probe landed. One that answered boots the root again over the seated
    /// root's arms and this one, or over what a request during the probe asks
    /// for. One that failed says why and when it retries, or leaves `failed`
    /// where no retry could bind it; then the asked boot starts, else the
    /// next row due.
    fn probed(
        &mut self,
        row: String,
        probed: Result<taji_trading::config::Armed, taji_trading::config::ProbeFailed>,
        ground: impl FnOnce() -> Ground,
        tokio: &Handle,
        tx: impl Fn(ModelEvent) + Send + Sync + 'static,
    ) {
        self.flight = None;
        self.connecting.remove(&row);
        match probed {
            Ok(armed) => {
                let ground = ground();
                let next = self
                    .next
                    .take()
                    .map_or(Next::Carry, |next| next.max(Next::Carry));
                let carry = carried(next, self.pending.take(), self.leave(tokio), &ground)
                    .map(|carry| carry.arm(&row, armed));
                self.reboot(ground, tokio, tx, carry, Trigger::Probed);
            }
            Err(fail) => {
                self.unbound.insert(row.clone(), fail.why);
                if fail.retry {
                    *self.failed.entry(row.clone()).or_default() += 1;
                    self.arm_retry(tokio, row);
                } else {
                    self.failed.remove(&row);
                }
                self.tell();
                if let Some(next) = self.next.take() {
                    let ground = ground();
                    let carry = carried(next, self.pending.take(), self.leave(tokio), &ground);
                    self.reboot(ground, tokio, tx, carry, Trigger::Next);
                } else if !self.due.is_empty() {
                    let ground = ground();
                    while let Some(row) = self.due.pop_first() {
                        if self.due(row, || ground.clone(), tokio) {
                            break;
                        }
                    }
                }
            }
        }
    }

    fn landed(
        &mut self,
        booted: Result<TradingBridge, taji_trading::TradingError>,
        ground: impl FnOnce() -> Ground,
        tokio: &Handle,
        tx: impl Fn(ModelEvent) + Send + Sync + 'static,
    ) {
        let Some(Flight::Boot { accounts: rows, .. }) = self.flight.take() else {
            return;
        };
        if let Ok(bridge) = &booted {
            self.landed_root = Some(Arc::downgrade(&bridge.root));
        }
        // The kept books ride into the asked boot, which keeps those its
        // carry still holds.
        if let Some(next) = self.next.take() {
            let ground = ground();
            let carry = carried(next, None, booted.ok(), &ground);
            self.reboot(ground, tokio, tx, carry, Trigger::Next);
            return;
        }
        match booted {
            Ok(bridge) => {
                self.unbound = bridge.unbound.clone();
                self.bridge = Some(bridge);
            }
            Err(err) => {
                // Nothing seated arms no retry: the boot is asked again, over
                // what the vault holds then, once the old root has had as long
                // again to go.
                if matches!(&err, taji_trading::TradingError::Config(why) if why == STILL_HELD) {
                    self.arm_rebind(tokio, Some(self.exit_wait));
                }
                self.unbound = boot_failed(&rows, &err);
            }
        }
        // A kept book is the landed model's now, or nobody's: a frozen one
        // never outlives its flight.
        self.forget_kept();
        self.connecting.clear();
        self.arm_retries(tokio);
        self.seat_bridge();
        self.strategies.lanes().reseated(tokio);
        self.children();
        self.arm_rebind(tokio, self.rate_limited());
    }

    /// One retry timer per row the seated root may probe, each keeping its
    /// attempts; every other row leaves `failed`.
    fn arm_retries(&mut self, tokio: &Handle) {
        let retryable = self
            .bridge
            .as_ref()
            .map(|bridge| bridge.root.retryable().clone())
            .unwrap_or_default();
        self.failed = retryable
            .iter()
            .map(|row| (row.clone(), self.failed.get(row).copied().unwrap_or(0)))
            .collect();
        for row in retryable {
            self.arm_retry(tokio, row);
        }
    }

    /// Wake `row`'s retry under the seated boot's generation after its
    /// attempts' wait; its reason says when, as a rate-limited row's does.
    fn arm_retry(&mut self, tokio: &Handle, row: String) {
        let Some(wake) = self.wake.clone() else {
            return;
        };
        let attempts = self.failed.get(&row).copied().unwrap_or(0) as usize;
        let wait = RETRY[attempts.min(RETRY.len() - 1)];
        if let Some(why) = self.unbound.get_mut(&row) {
            let at = taji_types::clock::now() + wait;
            why.push_str(&format!("; retries after {at:.0}"));
        }
        let token = self.boots;
        tokio.spawn(async move {
            tokio::time::sleep(wait).await;
            wake(Wake::Due(token, row));
        });
    }

    /// Whether a flight runs with no root seated: what a held exit or sign
    /// waits out. A probe beside a seated root touches one unbound row, so
    /// every bound row's request answers on its model, a boot asked behind the
    /// probe following.
    #[must_use]
    pub fn settling(&self) -> bool {
        matches!(self.flight, Some(Flight::Boot { .. }))
            || (self.flight.is_some() && self.bridge.is_none())
    }

    /// Each row whose state is not the seated root's own answer:
    /// `connecting` while a flight brings it up, else `locked` while its
    /// record is sealed in the locked vault, which no probe can read, else
    /// `failed` while it waits for a probe or out a rate limit.
    #[must_use]
    pub fn states(&self) -> std::collections::BTreeMap<String, AccountState> {
        let waiting = self.bridge.iter().flat_map(|bridge| bridge.root.waiting());
        self.failed
            .keys()
            .map(String::as_str)
            .chain(waiting)
            .map(|id| (id.to_string(), AccountState::Failed))
            .chain(
                self.locked
                    .iter()
                    .map(|id| (id.clone(), AccountState::Locked)),
            )
            .chain(
                self.connecting
                    .iter()
                    .map(|id| (id.clone(), AccountState::Connecting)),
            )
            .collect()
    }

    /// `next` raised to at least `asked`.
    fn ask(&mut self, asked: Next) {
        self.next = self.next.max(Some(asked));
    }

    /// The seated root's longest rate-limit wait on a row it did not bind.
    fn rate_limited(&self) -> Option<Duration> {
        self.bridge.as_ref()?.root.rate_limited()
    }

    /// With `wait`, wake a rebind under the seated boot's generation a second
    /// after the wait.
    fn arm_rebind(&self, tokio: &Handle, wait: Option<Duration>) {
        let (Some(wake), Some(wait)) = (self.wake.clone(), wait) else {
            return;
        };
        let (token, after) = (self.boots, wait + Duration::from_secs(1));
        log::info!("rate-limited rows rebind in {} ms", after.as_millis());
        tokio.spawn(async move {
            tokio::time::sleep(after).await;
            wake(Wake::Rebind(token));
        });
    }

    /// Start a flight: the root boots in a runtime task and lands through the
    /// wake. Until then nothing the kernel holds keeps the old root, its
    /// journal or its arms, but a kept row's model until it is rendered: the
    /// plane holds the hub the new root boots on and the kept books, every
    /// row the carry holds that [`Self::leave`] marked stays bound,
    /// read off its model until the flight renders its book at quiesce and
    /// off that book after, and every other row it brings up reads
    /// `connecting`. The flight boots only once the old root is closed and
    /// gone ([`retire`]), so nothing writes through it while the new one
    /// replays its journals.
    ///
    /// `carry` is the previous root's hub and arms, taken by the caller as it
    /// dropped that root: with it, a thread whose identity is unchanged keeps
    /// its module and its upstreams across the boot. The arms travel WITH the
    /// hub because two live sockets on one key is a 406 for the rest of the
    /// process; without a carry the threads stop and the plane lets go of the
    /// old hub BEFORE a new one dials.
    fn reboot(
        &mut self,
        ground: Ground,
        tokio: &Handle,
        tx: impl Fn(ModelEvent) + Send + Sync + 'static,
        carry: Option<taji_trading::config::Carry>,
        trigger: Trigger,
    ) {
        // A recording's state has no wake, and nothing to land a boot on.
        let Some(wake) = self.wake.clone() else {
            return;
        };
        let mut lap = Instant::now();
        let mut since = || {
            let now = Instant::now();
            now - std::mem::replace(&mut lap, now)
        };
        let carried = carry.is_some();
        let keeps: std::collections::BTreeSet<&str> = carry
            .iter()
            .flat_map(taji_trading::config::Carry::accounts)
            .filter(|id| ground.rows.iter().any(|row| row.id == *id))
            .collect();
        self.kept.retain(|id, _| keeps.contains(id.as_str()));
        self.keeping
            .retain(|model| self.kept.contains_key(model.account()));
        // A row this flight renders again is read off its model until then.
        let stale = |id: &String| {
            !self.kept.contains_key(id) || self.keeping.iter().any(|model| model.account() == id)
        };
        if self.preserved.keys().any(stale) {
            Arc::make_mut(&mut self.preserved).retain(|id, _| !stale(id));
        }
        if self.kept.is_empty() {
            self.preserved_exits = None;
        }
        let runners = since();
        self.unseat_except();
        let unseat = since();
        let Ground {
            rows,
            state_dir,
            vault,
            read,
        } = ground;
        // The build reads the strategies as they are now, and latches their holds with no event.
        self.strategies.take_changed();
        self.strategies.told_now();
        let prepared = bridge::prepare(
            &rows,
            tokio,
            state_dir,
            vault.clone(),
            carry,
            (self.gates(), self.strategies.signed_holds()),
            &self.vendors,
        );
        let held = Held {
            ground: read,
            preserve: std::mem::take(&mut self.preserving),
            runners,
            unseat,
            prepare: since(),
            carry: carried,
            trigger,
        };
        log::info!("{held}");
        #[cfg(test)]
        self.held.push(held);
        self.plane.seat(
            prepared
                .config
                .carry
                .as_ref()
                .map(|carry| carry.hub.clone()),
            Vec::new(),
        );
        self.unbound = prepared.unbound.clone();
        self.locked = prepared.locked.clone();
        let connecting = prepared
            .accounts
            .iter()
            .filter(|row| !self.kept.contains_key(&row.id));
        self.connecting = connecting.clone().map(|row| row.id.clone()).collect();
        for row in connecting {
            self.unbound.insert(
                row.id.clone(),
                format!("connecting to {}", row.brokerage.wire()),
            );
        }
        self.tell();
        // The seat arms every row still failed again.
        self.due.clear();
        self.failed.retain(|row, _| self.connecting.contains(row));
        self.boots += 1;
        let token = self.boots;
        self.flight = Some(Flight::Boot {
            token,
            vault,
            accounts: rows,
        });
        let (gone, exit_wait) = (self.landed_root.clone(), self.exit_wait);
        let lanes = std::mem::take(&mut self.parking);
        let render = {
            let (keeping, wake) = (self.keeping.clone(), wake.clone());
            move || {
                if keeping.is_empty() {
                    return None;
                }
                let rendered = Rendered::of(&keeping);
                if crate::telemetry::timing_on() {
                    log::debug!(
                        target: crate::telemetry::TIMING,
                        "reboot rendered {} kept book(s) in {:.3} ms off the loop",
                        keeping.len(),
                        rendered.took.as_secs_f64() * 1000.0
                    );
                }
                drop(keeping);
                Some(move || wake(Wake::Preserved(token, Box::new(rendered))))
            }
        };
        #[cfg(any(test, feature = "test-support"))]
        let trace = {
            let flown = self.flown.clone();
            move |step| flown.lock().expect("the trace").push(step)
        };
        #[cfg(not(any(test, feature = "test-support")))]
        let trace = |_: &'static str| {};
        // A task, never a thread's `block_on`: the runtime's shutdown at quit
        // drops it, where a thread polled its timers once the time driver had
        // stopped and panicked.
        tokio.spawn(async move {
            let started = Instant::now();
            let booted = std::panic::AssertUnwindSafe(async {
                let chased = retire(lanes, gone, exit_wait, render, &trace).await?;
                trace("booting");
                let bridge = bridge::boot(prepared, tx).await?;
                bridge.root.resume_chases(chased);
                Ok(bridge)
            })
            .catch_unwind()
            .await
            .unwrap_or_else(|_| {
                Err(taji_trading::TradingError::Config(
                    "the boot panicked".to_string(),
                ))
            });
            let ms = started.elapsed().as_millis();
            match &booted {
                Ok(bridge) => log::info!("trading root booted over {} in {ms} ms", over(bridge)),
                Err(err) => log::warn!("trading root did not boot in {ms} ms ({err})"),
            }
            wake(Wake::Booted(token, Box::new(booted)));
        });
    }

    /// The landed bridge seated: the plane, the book and the strategies'
    /// lanes over its root.
    fn seat_bridge(&mut self) {
        self.plane.seat(
            self.bridge.as_ref().map(|bridge| bridge.root.hub().clone()),
            self.models().to_vec(),
        );
        self.book = self.bridge.as_ref().and_then(|bridge| {
            bridge
                .models
                .iter()
                .find(|model| model.arm() != Arm::Sim)
                .or(bridge.models.first())
                .map(|model| model.account().to_string())
        });
        self.tell();
    }

    /// The strategies' lanes told the root they see now.
    fn tell(&self) {
        (self.strategies.lanes()).seat(self.bridge.as_ref().map(|bridge| bridge.root.clone()));
    }

    /// Every account this device has linked, with the sim row minted when it
    /// has none: a launch always has a book.
    fn accounts() -> Vec<taji_trading::Account> {
        if let Err(e) = taji_trading::accounts::ensure_sim(&taji_persist::state_dir()) {
            log::warn!("accounts: the sim row would not be written ({e})");
        }
        config::accounts()
    }

    /// The native window's model — every verb here calls it — or `None` when
    /// no root came up.
    #[must_use]
    pub fn book_model(&self) -> Option<&TradingModel> {
        self.bridge.as_ref()?.model_of(self.book.as_deref()?)
    }

    /// `account`'s draft and what the clamp did to it — its ticket's face.
    #[must_use]
    pub fn draft_of(&self, account: &str) -> Option<(Draft, Size)> {
        let model = self.bridge.as_ref()?.model_of(account)?;
        Some((model.draft()?, model.draft_size()?))
    }

    /// The arm `account` is bound on, for the native chip.
    #[must_use]
    pub fn arm_of(&self, account: &str) -> Option<Arm> {
        Some(self.bridge.as_ref()?.model_of(account)?.arm())
    }

    /// Every bound account's model, in row order — what `trading/<id>/…`
    /// answers from.
    #[must_use]
    pub fn models(&self) -> &[TradingModel] {
        self.bridge.as_ref().map_or(&[], |b| &b.models)
    }

    /// The accounts the seated root brought up, and through a flight each row
    /// it keeps bound ([`Self::carried`]), each with the classes its adapter
    /// declares it trades. `link` reads it, because only the root knows which
    /// rows found their credential.
    #[must_use]
    pub fn bound(
        &self,
    ) -> std::collections::BTreeMap<String, Vec<taji_brokerage::InstrumentClass>> {
        let mut bound: std::collections::BTreeMap<_, _> = self
            .bridge
            .as_ref()
            .map(|b| {
                b.accounts
                    .iter()
                    .map(|row| {
                        let classes = b.model_of(&row.id).map(TradingModel::classes);
                        (row.id.clone(), classes.unwrap_or_default().to_vec())
                    })
                    .collect()
            })
            .unwrap_or_default();
        for (id, classes) in &self.kept {
            bound.entry(id.clone()).or_insert_with(|| classes.clone());
        }
        bound
    }

    /// The rows a flight keeps bound, read and never written: `link` reads
    /// each `settling`, and a verb on one is refused until it lands.
    #[must_use]
    pub fn carried(&self) -> std::collections::BTreeSet<String> {
        self.kept.keys().cloned().collect()
    }

    /// Each kept row's rendered `trading/<id>` subtree through a flight, once
    /// it rendered them at quiesce.
    #[must_use]
    pub fn preserved(&self) -> Arc<std::collections::BTreeMap<String, Value>> {
        self.preserved.clone()
    }

    /// Each kept row's model through a flight until it renders them: read,
    /// never written.
    #[must_use]
    pub fn keeping(&self) -> &[TradingModel] {
        &self.keeping
    }

    /// `trading/exits` as a flight rendered it beside the kept books.
    #[must_use]
    pub fn preserved_exits(&self) -> Option<Value> {
        self.preserved_exits.clone()
    }

    /// Every row the running root did not bring up, with why.
    #[must_use]
    pub fn unbound(&self) -> &std::collections::BTreeMap<String, String> {
        &self.unbound
    }

    /// The recording this state was seated from, when it was one: `App::tree`
    /// seats it under `trading/` so a snapshot boot reads back the nodes it
    /// recorded rather than nothing at all.
    #[must_use]
    pub fn pinned_trading(&self) -> Option<&Value> {
        self.pinned.as_ref()
    }

    /// The book's row of a recording, which is what a snapshot boot draws.
    fn pinned_book(&self) -> Option<&Value> {
        self.pinned.as_ref()?.get(self.book.as_deref()?)
    }

    /// The draft the model holds.
    #[must_use]
    pub fn draft(&self) -> Option<Draft> {
        self.book_model().and_then(TradingModel::draft)
    }

    /// Record the last price a pane shows for `symbol` as the model's mark —
    /// what every order is priced against, as of `at`. Passed through: the
    /// model rounds by class.
    pub fn mark(&self, symbol: &str, price: f64, at: jiff::Timestamp) {
        let (Some(model), Some(price)) = (self.book_model(), taji_types::px::from_f64(price))
        else {
            return;
        };
        model.mark(symbol, price, at);
    }

    /// The plan on `symbol`, an item's key.
    #[must_use]
    pub fn plan(&self, symbol: &str) -> Option<taji_trading::Plan> {
        self.book_model()?.plan(symbol)
    }

    /// One [`ModelEvent`]. Every venue answer echoes on the chart, because the
    /// gesture that asked happened there.
    ///
    /// The words are the model's — it owns what a place, a reprice and a
    /// refusal are called. What is decided here is only where the receipt is
    /// seated, and an answer about an intent no surface knows says nothing.
    pub fn on_event(&mut self, event: &ModelEvent) {
        match event {
            ModelEvent::Changed { path } => {
                let Some(id) = order_id(path) else { return };
                let Some(word) = self.book_model().and_then(|m| m.answer(id)) else {
                    return;
                };
                if self.said.get(&id) == Some(&word) {
                    return;
                }
                if self.say_about(id, word.clone()) {
                    self.said.insert(id, word);
                }
            }
            // An account- or plan-wide failure has no line to sit on; the log
            // the model already wrote is the record.
            ModelEvent::Failed { path, err } => {
                let Some(id) = order_id(path) else { return };
                let text = format!("FAILED · {err}");
                if self.say_about(id, text.clone()) {
                    self.said.insert(id, text);
                }
            }
            ModelEvent::Link { .. } => {}
        }
    }

    /// Clear and re-add `symbol`'s objects from the model's tree. Cheap: a
    /// handful of objects, and it is what makes the model's event the only
    /// repaint trigger.
    pub fn rebuild(&mut self, symbol: &str, desk_id: DeskId, spot: Option<f64>) {
        let key = symbol.to_string();
        let mut state = ChartObjectState::new();
        let mut add = |obj: Box<dyn taji_chart_objects::object::ChartObject>| {
            if let Err(err) = state.add(obj) {
                log::warn!("trading object rejected: {err}");
            }
        };

        // Every line names the node it projects: an object whose node does not
        // read may not be drawn.
        let account = self.book.clone();
        let node = |tail: &str| account.as_ref().map(|a| format!("trading/{a}/{tail}"));
        // No model, no verb: a recording's lines show and cannot be acted on.
        let inert = self.book_model().is_none();

        // The model's fold, or a recording's — the same shape either way, so
        // every builder below is unchanged by which one it came from.
        let view = match (self.book_model(), self.pinned_book()) {
            (Some(model), _) => model.symbol(symbol),
            (None, Some(pinned)) => SymbolView::from_pinned(pinned, symbol),
            (None, None) => SymbolView::default(),
        };
        let mut rows = view.orders.clone();
        // Between release and the venue's answer the line is PENDING at the
        // asked price under its OLD id. The model clears it when the fold rests
        // a row there — the same id after a native replace, the fallback's
        // after a place — so on the fallback route the naked window is RENDERED.
        let pending = self
            .book_model()
            .map(TradingModel::pending_reprices)
            .unwrap_or_default();
        for pending in pending.into_iter().filter(|p| p.symbol == symbol) {
            let mut line = self
                .line(
                    desk_id,
                    symbol,
                    pending.price.to_f64().unwrap_or(0.0),
                    Inferred {
                        side: pending.side,
                        exec: pending.exec,
                    },
                    LineState::Pending,
                )
                .with_qty(pending.qty);
            line.intent_id = Some(pending.intent_id);
            line.node = node(&format!("orders/{}", pending.intent_id));
            rows.retain(|r| r.intent_id != pending.intent_id);
            add(Box::new(line));
        }
        for row in &rows {
            // The intent IS the identity: a fresh id every rebuild would lose
            // the hover that triggered the rebuild.
            add(Box::new(OrderLine {
                id: ObjectId::from_uuid(row.intent_id),
                source: source(desk_id),
                node: node(&format!("orders/{}", row.intent_id)),
                inert,
                intent_id: Some(row.intent_id),
                symbol: symbol.to_string(),
                side: row.side,
                exec: row.exec,
                price: row.price.to_f64().unwrap_or(0.0),
                qty: row.qty,
                state: row.state,
                actor: None,
            }));
        }
        // An order the VENUE holds and this app did not place: a line at the
        // price the venue was asked for, keyed by the venue's own id, whose
        // first reprice or cancel adopts it. A row whose adapter could not say
        // what was asked draws nothing — there is no price to draw it at.
        for row in &view.venue_orders {
            let (Some(side), Some(exec), Some(price)) = (row.side, row.exec, row.price) else {
                continue;
            };
            add(Box::new(OrderLine {
                id: ObjectId::from_uuid(Uuid::new_v5(
                    &Uuid::NAMESPACE_OID,
                    row.order_id.as_bytes(),
                )),
                source: source(desk_id),
                node: node(&format!("orders/{}", row.order_id)),
                inert,
                intent_id: None,
                symbol: symbol.to_string(),
                side,
                exec,
                price: price.to_f64().unwrap_or(0.0),
                qty: row.qty.unwrap_or(Decimal::ZERO),
                state: LineState::Working,
                actor: None,
            }));
        }
        if let (false, Some(basis), Some(position_node)) = (
            view.position_qty.is_zero(),
            view.basis,
            node(&format!("account/positions/{symbol}")),
        ) {
            let id = position_id(symbol);
            let basis = basis.to_f64().unwrap_or(0.0);
            let qty = view.position_qty.to_f64().unwrap_or(0.0);
            add(Box::new(PositionLine {
                id,
                source: source(desk_id),
                node: position_node,
                inert,
                symbol: symbol.to_string(),
                qty: view.position_qty,
                basis,
                mark: spot.map(|spot| (spot - basis) * qty),
            }));
        }
        if let Some(plan) = self.plan(symbol)
            && let tail = taji_trading::Plan::tail(&plan.symbol)
            && let Some(plan_node) = node(&tail)
        {
            let pending_legs: Vec<_> = self
                .book_model()
                .map(TradingModel::pending_legs)
                .unwrap_or_default()
                .into_iter()
                .filter(|p| p.symbol == symbol)
                .collect();
            // A stop on another symbol is not in this chart's price.
            for leg in (self.book_model())
                .map(|model| model.plan_legs(symbol))
                .unwrap_or_default()
                .into_iter()
                .filter(|leg| leg.on.is_none())
            {
                // Between the release and the venue's answer the leg is PENDING
                // at the asked price, exactly as its order line is.
                let pending = pending_legs
                    .iter()
                    .find(|p| p.tranche == leg.tranche && p.leg == leg.leg && p.from == leg.price);
                let mark = plan.money(&leg);
                add(Box::new(PlanLegLine {
                    id: ObjectId::new(),
                    source: source(desk_id),
                    node: node(&format!("{tail}/legs/{}", leg.label)),
                    inert,
                    symbol: symbol.to_string(),
                    label: leg.label,
                    leg: leg.leg,
                    price: match &pending {
                        Some(p) => p.to.to_f64().unwrap_or(0.0),
                        None => leg.price.to_f64().unwrap_or(0.0),
                    },
                    qty: leg.qty,
                    state: if pending.is_some() {
                        LineState::Pending
                    } else {
                        leg.state
                    },
                    ask: None,
                    mark: Some(mark),
                }));
            }
            let text = plan.caption(session());
            add(Box::new(PlanNote {
                id: ObjectId::new(),
                source: source(desk_id),
                node: plan_node,
                symbol: symbol.to_string(),
                anchor: plan.basis.to_f64().unwrap_or(0.0),
                text,
            }));
        }
        // A recording's plan: the legs as they were pinned. No `Plan` behind
        // them, so no mark and no ceremony — a snapshot's line is read like a
        // venue-held row.
        if let (None, Some(pinned)) = (self.book_model(), self.pinned_book())
            && let Some((item, legs)) = taji_trading::PlanLeg::from_pinned(pinned, symbol)
        {
            let tail = taji_trading::Plan::tail(&item);
            for leg in legs {
                add(Box::new(PlanLegLine {
                    id: ObjectId::new(),
                    source: source(desk_id),
                    node: node(&format!("{tail}/legs/{}", leg.label)),
                    inert,
                    symbol: symbol.to_string(),
                    label: leg.label,
                    leg: leg.leg,
                    price: leg.price.to_f64().unwrap_or(0.0),
                    qty: leg.qty,
                    state: leg.state,
                    ask: None,
                    mark: None,
                }));
            }
        }

        // The draft, drawn from the model: staged until the place spends it.
        if let Some(draft) = self.draft().filter(|d| d.symbol.key() == symbol) {
            let mut line = self
                .line(
                    desk_id,
                    symbol,
                    draft.price.to_f64().unwrap_or(0.0),
                    draft.inferred,
                    LineState::Staged,
                )
                .with_qty(draft.qty);
            line.id = draft_id(symbol);
            line.node = node("draft");
            line.actor = actor_chip(&draft.actor);
            add(Box::new(line));
        }

        // The venue's last word, seated at the price the answer is about, else
        // the position's basis.
        match self.echoed.as_ref() {
            Some(e) if e.at.elapsed() >= ECHO_LINGER => self.echoed = None,
            Some(e) if e.symbol == key => {
                let seat = e.at_price.or_else(|| view.basis.and_then(|b| b.to_f64()));
                if let Some(price) = seat {
                    add(Box::new(objects::EchoChip {
                        id: ObjectId::new(),
                        source: source(desk_id),
                        symbol: symbol.to_string(),
                        price,
                        text: e.text.clone(),
                    }));
                }
            }
            _ => {}
        }

        self.objects.insert(key.clone(), state);
        self.views.insert(key, view);
    }

    /// Drop the receipt once its two seconds are up, and say whether it was
    /// dropped: the caller owes one [`Self::rebuild`] to take the chip off the
    /// chart. Dropping it here, pane or no pane, is what settles the demand.
    pub fn expire_echo(&mut self) -> bool {
        let done = self.echo_aged_out();
        if done {
            self.echoed = None;
        }
        done
    }

    fn echo_aged_out(&self) -> bool {
        self.echoed
            .as_ref()
            .is_some_and(|e| e.at.elapsed() >= ECHO_LINGER)
    }

    /// Post the venue's last word on `symbol`. Newest wins: two receipts in one
    /// place read as one sentence, and the second is the true one.
    fn seat(&mut self, symbol: String, text: String, at_price: Option<f64>) {
        self.echoed = Some(VenueEcho {
            symbol,
            text,
            at_price,
            at: Instant::now(),
        });
    }

    /// The same, for an answer that names an intent rather than a symbol.
    /// `false` when no surface knows the intent: there is no pane to say it on,
    /// and the caller must not record a receipt nobody was shown.
    fn say_about(&mut self, intent_id: Uuid, text: String) -> bool {
        match self.known_intent(intent_id) {
            Some((symbol, price)) => {
                self.seat(symbol, text, Some(price));
                true
            }
            None => false,
        }
    }

    /// Where the app knows an intent from — the reprice in flight, then the
    /// model's own orders, then the last fold. The model is asked before the
    /// fold because an answer about an order this rebuild has not drawn yet is
    /// exactly the answer that opens one.
    fn known_intent(&self, intent_id: Uuid) -> Option<(String, f64)> {
        let model = self.book_model();
        if let Some(p) = model
            .map(TradingModel::pending_reprices)
            .unwrap_or_default()
            .into_iter()
            .find(|p| p.intent_id == intent_id || p.fallback_id == intent_id)
        {
            return Some((p.symbol.clone(), p.price.to_f64().unwrap_or(0.0)));
        }
        model
            .into_iter()
            .flat_map(TradingModel::orders)
            .find(|o| o.intent_id == intent_id)
            .map(|row| (row.symbol.clone(), row.price.to_f64().unwrap_or(0.0)))
            .or_else(|| {
                self.views.iter().find_map(|(key, view)| {
                    let row = view.orders.iter().find(|o| o.intent_id == intent_id)?;
                    Some((key.clone(), row.price.to_f64().unwrap_or(0.0)))
                })
            })
    }

    fn line(
        &self,
        desk_id: DeskId,
        symbol: &str,
        price: f64,
        inferred: Inferred,
        state: LineState,
    ) -> OrderLine {
        OrderLine {
            id: ObjectId::new(),
            source: source(desk_id),
            // Until a caller that has a node says so.
            node: None,
            inert: self.book_model().is_none(),
            intent_id: None,
            symbol: symbol.to_string(),
            side: inferred.side,
            exec: inferred.exec,
            price,
            qty: Decimal::ZERO,
            state,
            actor: None,
        }
    }
}

/// The intent one `trading/<account>/orders/<id>` node names, or `None` for
/// every other node in the tree.
fn order_id(path: &str) -> Option<Uuid> {
    let (head, id) = path.rsplit_once('/')?;
    head.ends_with("/orders").then(|| id.parse().ok())?
}

/// The chip a staged line wears when the agent or a plugin pane drafted it. The prefix is the
/// whole of the actor's presence on the chart — provenance already rides
/// `ChartObjectSource`.
fn actor_chip(actor: &Actor) -> Option<&'static str> {
    match actor {
        Actor::Human => None,
        Actor::Agent { .. } => Some("agent"),
        Actor::Pane(_) => Some("pane"),
    }
}

impl OrderLine {
    fn with_qty(mut self, qty: Decimal) -> Self {
        self.qty = qty;
        self
    }
}

fn source(desk_id: DeskId) -> ChartObjectSource {
    ChartObjectSource {
        owner: ObjectOwner::Builtin,
        desk_id,
        model: None,
        turn_id: None,
    }
}

/// The log line's account list.
fn over(bridge: &TradingBridge) -> String {
    let handles: Vec<&str> = bridge.models.iter().map(TradingModel::account).collect();
    format!("{} account(s): {}", handles.len(), handles.join(", "))
}

/// Each of `tell` held on `root` with what its hold left, as its event names
/// it: a `Kernel` hold always (a new condition, held or held again), a
/// `Person` or `Agent` hold only where `root` does not hold it yet.
async fn held_anew(
    root: &taji_trading::TradingRoot,
    tell: Vec<crate::strategies::Hold>,
) -> Vec<(crate::strategies::Hold, crate::wire::events::StrategyHold)> {
    use crate::wire::events::StrategyHolder;
    use taji_trading::strategy::Holder;
    let mut told = Vec::new();
    for hold in tell {
        let (seat, reason) = (&hold.seat, &hold.reason);
        let held = match hold.holder {
            StrategyHolder::Kernel => root.hold_as_kernel(seat, reason).await,
            StrategyHolder::Person if !root.held(seat).contains_key(&Holder::Person) => {
                root.hold_as_person(seat, reason).await
            }
            StrategyHolder::Agent if !root.held(seat).contains_key(&Holder::Agent) => {
                root.hold_as_agent(seat, reason).await
            }
            StrategyHolder::Person | StrategyHolder::Agent => continue,
        };
        let held = held.unwrap_or_else(|unwritten| {
            log::error!("{}", unwritten.error);
            unwritten.held
        });
        let event = crate::strategies::held_event(&hold, &held);
        told.push((hold, event));
    }
    told
}

/// [`Wake::Sweep`] every [`crate::strategies::SWEEP`] on tokio's clock,
/// which a suspend stops: a wake is swept within one.
async fn sweeping(wake: Arc<dyn Fn(Wake) + Send + Sync>) {
    let every = crate::strategies::SWEEP;
    let mut ticks = tokio::time::interval_at(tokio::time::Instant::now() + every, every);
    ticks.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        ticks.tick().await;
        wake(Wake::Sweep);
    }
}

/// Why a flight did not boot when the root it replaces outlived its wait.
const STILL_HELD: &str = "the previous root is still held";

/// Close the root a flight replaces before the next one replays its journals:
/// every parked strategy lane ([`crate::strategies::park`]) answered or
/// closed at its deadline, the root quiesced so no task, verb or exit writes
/// through it, its chase rows taken for the next root to resume (the answer),
/// the kept books rendered off it (`render`, answering its landing when it
/// kept any, which lets go of the flight's models and the plane's, the loop's
/// following on its wake), then nothing left holding it, waited up to
/// `exit_wait`. `Err` fails the flight closed.
async fn retire<L: FnOnce() + Send + 'static>(
    lanes: crate::strategies::park::Parking,
    gone: Option<Weak<taji_trading::TradingRoot>>,
    exit_wait: Duration,
    render: impl FnOnce() -> Option<L> + Send + 'static,
    trace: &(dyn Fn(&'static str) + Sync),
) -> Result<taji_trading::config::Chased, taji_trading::TradingError> {
    let closed = lanes.wait().await;
    if !closed.is_empty() {
        log::warn!(
            "reboot closed {} strategy lane(s) at the park's deadline",
            closed.len()
        );
    }
    // The trace precedes the landing: a test reads it on the wake.
    let render = move || async move {
        // On a thread: a `spawn_blocking` the quit refused answered at once,
        // and the flight landed that refusal.
        let (rendered, land) = tokio::sync::oneshot::channel();
        std::thread::spawn(move || drop(rendered.send(render())));
        let land = land.await.map_err(|_| {
            taji_trading::TradingError::Config("the kept books' render panicked".to_string())
        })?;
        if let Some(land) = land {
            trace("rendered");
            land();
        }
        Ok::<_, taji_trading::TradingError>(())
    };
    let Some(gone) = gone else {
        render().await?;
        return Ok(taji_trading::config::Chased::default());
    };
    let mut chased = taji_trading::config::Chased::default();
    if let Some(old) = gone.upgrade() {
        let quiescing = Instant::now();
        old.quiesce().await;
        log::info!(
            "reboot quiesced the previous root in {} ms",
            quiescing.elapsed().as_millis()
        );
        trace("quiesced");
        // Once quiet: no walk moves a row after it is taken.
        chased = old.chased();
    }
    // Before the barrier, never during it: the render holds the old root,
    // which the barrier waits out.
    render().await?;
    // The loop lets go on serving `Wake::Preserved`: stalled past `exit_wait`, the boot fails.
    let waiting = Instant::now();
    while gone.strong_count() > 0 {
        if waiting.elapsed() >= exit_wait {
            log::warn!(
                "reboot: {STILL_HELD} after {} ms; the boot fails closed",
                waiting.elapsed().as_millis()
            );
            return Err(taji_trading::TradingError::Config(STILL_HELD.into()));
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    log::info!(
        "reboot: the previous root let go in {} ms",
        waiting.elapsed().as_millis()
    );
    trace("released");
    Ok(chased)
}

/// A root that did not boot brought no row up, and each says why: its own
/// reason where the root bound none, else the boot's error.
fn boot_failed(
    rows: &[taji_trading::Account],
    err: &taji_trading::TradingError,
) -> std::collections::BTreeMap<String, String> {
    let own = match err {
        taji_trading::TradingError::NoneBound(why) => Some(why),
        _ => None,
    };
    rows.iter()
        .map(|row| {
            let why = own.and_then(|why| why.get(&row.id).cloned());
            (
                row.id.clone(),
                why.unwrap_or_else(|| format!("boot: {err}")),
            )
        })
        .collect()
}

/// One object per symbol per role, stable across rebuilds because the hover
/// they carry triggers one: a fresh id every repaint would lose the chips the
/// hover just grew.
fn stable_id(symbol: &str, role: &str) -> ObjectId {
    let mut h = DefaultHasher::new();
    symbol.hash(&mut h);
    let hi = h.finish();
    role.hash(&mut h);
    ObjectId::from_uuid(Uuid::from_u64_pair(hi, h.finish()))
}

fn position_id(symbol: &str) -> ObjectId {
    stable_id(symbol, "position")
}

fn draft_id(symbol: &str) -> ObjectId {
    stable_id(symbol, "draft")
}

/// What an order is keyed by: an option's underlying, else its instrument's
/// id (`stadium::projection::underlying_key`'s rule).
pub(crate) fn underlying(kind: &OrderKind) -> String {
    match kind.instrument() {
        Instrument::Option { root, .. } => root.clone(),
        instrument => instrument.id(),
    }
}

#[cfg(test)]
mod tests {
    use super::rig::{alpaca_offline, sim_only, waking};
    use super::*;
    use crate::Block;
    use taji_brokerage::intent::{Side, Tif};
    use taji_trading::OrderRow;
    use taji_types::testing::until;

    fn d(v: f64) -> rust_decimal::Decimal {
        taji_types::px::from_f64(v).unwrap()
    }

    /// Owner call 18: the sweep wakes the loop once a minute on tokio's
    /// clock, which a suspend stops, so a wake past an expiry is swept
    /// within a minute of it.
    #[test]
    fn the_sweep_wakes_the_loop_each_minute() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .start_paused(true)
            .build()
            .expect("a paused runtime");
        let (tx, rx) = std::sync::mpsc::channel();
        let swept = move || rx.try_iter().filter(|w| matches!(w, Wake::Sweep)).count();
        rt.block_on(async {
            let sweeping = tokio::spawn(sweeping(Arc::new(move |wake| {
                let _ = tx.send(wake);
            })));
            let tick = Duration::from_millis(1);
            tokio::time::sleep(crate::strategies::SWEEP - tick).await;
            assert_eq!(swept(), 0);
            tokio::time::sleep(tick * 2).await;
            assert_eq!(swept(), 1);
            tokio::time::sleep(crate::strategies::SWEEP).await;
            assert_eq!(swept(), 1);
            sweeping.abort();
        });
    }

    fn alpaca() -> taji_types::Venue {
        taji_alpaca::venue()
    }

    /// No root, no venue: everything under test here reads the last fold, which
    /// is plain data.
    fn state() -> TradingState {
        TradingState::inert()
    }

    /// A feed opening is framed on `data/hub`, `data/liveness` and `link`
    /// (the composed sources declare an option) before the open returns, and
    /// its close before the drop does: a wire verb answered after either
    /// counts it in its `seq`, whenever it comes.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_feed_opening_and_closing_is_framed_before_either_returns() {
        let _vendors = crate::wire::fixture::composed();
        let changes = crate::wire::ws::Stamper::booted();
        let plane = Arc::new(Plane::default());
        let hub = taji_trading::hub::Hub::quiet(Handle::current());
        plane.seat(Some(hub.clone()), Vec::new());
        plane.frame(changes.clone(), Default::default());
        let mut heard = changes.subscribe();
        let mut framed = || {
            std::iter::from_fn(|| heard.try_recv().ok())
                .map(|crate::wire::ws::Stamped(_, event)| match event {
                    ModelEvent::Changed { path } => path,
                    other => panic!("{other:?}"),
                })
                .collect::<Vec<_>>()
        };
        let ask = taji_brokerage::StreamAsk {
            product: taji_brokerage::DataProduct::Bars,
            symbols: vec![crate::it("equity:SPY")],
            timeframe: Some(taji_types::Timeframe::from_word("1m").expect("1m")),
            since_utc: None,
            session: Some(taji_brokerage::EquitySession::Regular),
            words: std::collections::BTreeMap::new(),
        };
        let feed = taji_trading::hub::HistoryPlane::stream(
            plane.as_ref(),
            &ask,
            &taji_brokerage::Policy::default(),
        )
        .expect("SPY's minutes stream");
        assert_eq!(hub.rows().len(), 1, "the upstream opened");
        assert_eq!(
            framed(),
            ["data/hub", "data/liveness", "link"],
            "framed as it opened"
        );
        drop(feed);
        assert!(hub.rows().is_empty(), "the upstream closed");
        assert_eq!(
            framed(),
            ["data/hub", "data/liveness", "link"],
            "framed as it closed"
        );
    }

    /// A re-seat that changes the upstreams read is framed on `data/hub`,
    /// `data/liveness` and `link` as it seats: an uncarried one, which seats
    /// no hub until the new root lands, as a carried one's moves are.
    /// Carried, the same hub again, it moves nothing and frames nothing.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_re_seat_that_drops_the_upstreams_is_framed_as_it_seats() {
        let _vendors = crate::wire::fixture::composed();
        let changes = crate::wire::ws::Stamper::booted();
        let plane = Arc::new(Plane::default());
        let hub = taji_trading::hub::Hub::quiet(Handle::current());
        plane.seat(Some(hub.clone()), Vec::new());
        plane.frame(changes.clone(), Default::default());
        let mut heard = changes.subscribe();
        let mut framed = || {
            std::iter::from_fn(|| heard.try_recv().ok())
                .map(|crate::wire::ws::Stamped(_, event)| match event {
                    ModelEvent::Changed { path } => path,
                    other => panic!("{other:?}"),
                })
                .collect::<Vec<_>>()
        };
        let ask = taji_brokerage::StreamAsk {
            product: taji_brokerage::DataProduct::Bars,
            symbols: vec![crate::it("equity:SPY")],
            timeframe: Some(taji_types::Timeframe::from_word("1m").expect("1m")),
            since_utc: None,
            session: Some(taji_brokerage::EquitySession::Regular),
            words: std::collections::BTreeMap::new(),
        };
        let _feed = taji_trading::hub::HistoryPlane::stream(
            plane.as_ref(),
            &ask,
            &taji_brokerage::Policy::default(),
        )
        .expect("SPY's minutes stream");
        assert_eq!(framed(), ["data/hub", "data/liveness", "link"], "the open");

        plane.seat(Some(hub), Vec::new());
        assert_eq!(framed(), Vec::<String>::new(), "carried: nothing moved");
        plane.seat(None, Vec::new());
        assert!(plane.rows().is_empty(), "no upstream is read");
        assert_eq!(
            framed(),
            ["data/hub", "data/liveness", "link"],
            "framed as it seated"
        );
    }

    static WINDOW: [taji_plugin::vendor::SourceOption; 1] = [taji_plugin::vendor::SourceOption {
        key: "window",
        label: "The window",
        caption: "Futures from the window.",
        products: &[],
    }];
    static OPTIONED: taji_plugin::vendor::Facts = taji_plugin::vendor::Facts {
        id: "option-moves",
        options: &WINDOW,
        ..taji_plugin::vendor::Facts::NONE
    };

    /// A seated source whose option `window` notes the word it holds.
    struct OptionMoves(std::sync::Mutex<&'static str>);

    #[taji_plugin::async_trait]
    impl taji_plugin::vendor::Source for OptionMoves {
        fn facts(&self) -> &'static taji_plugin::vendor::Facts {
            &OPTIONED
        }
        fn seat(&self, _: &taji_plugin::Cx) -> Option<taji_plugin::vendor::Seated> {
            Some(taji_plugin::vendor::Seated {
                history: None,
                live: None,
                kept: true,
            })
        }
        async fn probe(&self, _: &taji_plugin::Cx) -> Option<taji_plugin::vendor::Plan> {
            None
        }
        async fn read(
            &self,
            _: &taji_plugin::Cx,
            _: &taji_plugin::vendor::Unit,
        ) -> Result<serde_json::Value, taji_plugin::vendor::VendorError> {
            Err(taji_plugin::vendor::VendorError::Vendor("unused".into()))
        }
        fn option_state(&self, key: &str) -> Option<taji_plugin::vendor::OptionState> {
            (key == "window")
                .then(|| taji_plugin::vendor::OptionState::Note((*self.0.lock().unwrap()).into()))
        }
    }

    /// A source's option moving its state frames `link` after `data/hub` and `data/liveness`,
    /// the `link` carried before it stale, and `link` then reads the new state.
    #[tokio::test(flavor = "multi_thread")]
    async fn an_options_state_change_reframes_link() {
        let p = taji_brokerage::ProviderId::register(OPTIONED.id).expect("an id");
        let source = Arc::new(OptionMoves(std::sync::Mutex::new("Starting")));
        let hub = taji_trading::hub::Hub::sourced(
            Vec::new(),
            vec![source.clone()],
            Handle::current(),
            taji_trading::hub::store::Store::temp(),
        );
        taji_trading::hub::fake::reseat(&hub, p);
        // An option that is off has no state.
        let dir = tempfile::tempdir().expect("a temp state dir");
        std::fs::write(
            dir.path().join("settings.json"),
            serde_json::json!({"data.option-moves.window": true}).to_string(),
        )
        .unwrap();
        let changes = crate::wire::ws::Stamper::booted();
        let small = crate::wire::ws::Carried::default();
        small.lock().unwrap().link = Some((0, serde_json::json!({"stale": true})));
        let plane = Arc::new(Plane::default());
        plane.seat(Some(hub.clone()), Vec::new());
        plane.frame(changes.clone(), small.clone());
        let mut heard = changes.subscribe();
        let state = || {
            crate::entitlements::link::options_at(dir.path(), p, Some(&hub))[0]
                .state
                .clone()
        };
        assert!(
            matches!(state(), Some(crate::entitlements::link::LinkedOptionState::Note(n)) if n == "Starting")
        );

        *source.0.lock().unwrap() = "Ready";
        taji_trading::hub::fake::cx(&hub, p).moved();
        let framed: Vec<_> = std::iter::from_fn(|| heard.try_recv().ok())
            .map(|crate::wire::ws::Stamped(_, event)| match event {
                ModelEvent::Changed { path } => path,
                other => panic!("{other:?}"),
            })
            .collect();
        assert_eq!(framed, ["data/hub", "data/liveness", "link"]);
        assert_ne!(
            small.lock().unwrap().generation,
            0,
            "the carried link is stale"
        );
        assert!(
            matches!(state(), Some(crate::entitlements::link::LinkedOptionState::Note(n)) if n == "Ready")
        );
    }

    /// A probe failure a later probe could repair, saying `why`.
    fn retried(why: &str) -> taji_trading::config::ProbeFailed {
        taji_trading::config::ProbeFailed {
            why: why.into(),
            retry: true,
        }
    }

    fn runtime() -> tokio::runtime::Runtime {
        tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .expect("a tokio runtime")
    }

    /// Every wake until the state settles, taken as the kernel loop takes them.
    fn settle(
        app: &mut TradingState,
        rx: &std::sync::mpsc::Receiver<Wake>,
        rt: &tokio::runtime::Runtime,
        ground: impl Fn() -> Ground,
    ) {
        while app.settling() {
            let wake = rx.recv_timeout(HANG).expect("the flight lands");
            app.woke_over(wake, &ground, rt.handle(), |_| {});
        }
    }

    /// Every wake until the flight's render of the kept books lands.
    fn render(
        app: &mut TradingState,
        rx: &std::sync::mpsc::Receiver<Wake>,
        rt: &tokio::runtime::Runtime,
        ground: impl Fn() -> Ground,
    ) {
        while !app.keeping.is_empty() {
            let wake = rx.recv_timeout(HANG).expect("the flight renders");
            app.woke_over(wake, &ground, rt.handle(), |_| {});
        }
    }

    /// A row rate limited at boot never stays unbound until a relaunch. A wait
    /// wakes once, a second after it, under the seated
    /// boot's generation, which the next boot makes stale; no wait arms
    /// nothing. On a paused clock, an hour on: every wake due has come.
    #[test]
    fn a_rate_limit_wait_wakes_once_under_its_boot_and_none_arms_nothing() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .start_paused(true)
            .build()
            .expect("a paused runtime");
        let (mut app, rx) = waking();
        app.boots = 1;

        app.arm_rebind(rt.handle(), Some(Duration::from_millis(10)));
        app.arm_rebind(rt.handle(), None);
        rt.block_on(async { tokio::time::sleep(Duration::from_secs(3600)).await });
        let heard: Vec<u64> = rx
            .try_iter()
            .map(|wake| match wake {
                Wake::Rebind(token) => token,
                other => panic!("{other:?}"),
            })
            .collect();
        assert_eq!(heard, vec![1]);
        assert_eq!(app.boots, 1, "arming moves no generation");

        app.boots = 2;
        let settled = app.woke_over(
            Wake::Rebind(1),
            || unreachable!("a stale wake boots nothing"),
            rt.handle(),
            |_| {},
        );
        assert!(settled, "the second boot made the wake stale");
    }

    /// Ground over the sim row and a sealed Alpaca paper row, the vault open.
    fn sealed(dir: &std::path::Path) -> impl Fn() -> Ground {
        let _vendors = crate::wire::fixture::composed();
        let vault = session_vault(dir);
        assert!(taji_secrets::pair::store(
            Some(&vault),
            "alpaca",
            "PK",
            "SK"
        ));
        let sim = taji_trading::accounts::ensure_sim(dir).expect("the sim row");
        let paper = taji_trading::accounts::mint(
            dir,
            None,
            taji_trading::Brokerage::of(taji_alpaca::venue()),
            false,
            "PA1",
            "",
            "alpaca",
        )
        .expect("the paper row");
        let dir = dir.to_path_buf();
        move || Ground {
            rows: vec![sim.clone(), paper.clone()],
            state_dir: dir.clone(),
            vault: Some(vault.clone()),
            read: Duration::ZERO,
        }
    }

    /// An unlock never blocks the kernel loop on the boot. It answers with the boot
    /// still in flight and every row `connecting`; the sim row binds once it
    /// lands, whatever the venue answered.
    #[test]
    #[ignore = "binds an Alpaca paper row, whose arm dials paper-api.alpaca.markets"]
    fn an_unlock_answers_before_any_venue_check_lands() {
        let dir = tempfile::tempdir().expect("a temp state dir");
        let ground = sealed(dir.path());
        let rt = runtime();
        let (mut app, rx) = waking();

        app.vault_opened_over(ground(), rt.handle(), |_| {});
        assert!(app.bridge.is_none(), "the unlock answered after the boot");
        assert!(app.settling());
        assert!(
            app.plane.held().is_some(),
            "the hub serves while rows connect"
        );
        let link = crate::entitlements::link::linked_at(
            dir.path(),
            &ground().rows,
            &taji_trading::hub::Vendors::default(),
            Vec::new,
            &app.bound(),
            app.unbound(),
            &app.states(),
        );
        let states: Vec<&Value> = link["accounts"]
            .as_array()
            .expect("the rows")
            .iter()
            .map(|row| &row["state"])
            .collect();
        assert_eq!(states, ["connecting", "connecting"], "{link}");
        assert_eq!(
            link["accounts"][1]["reason"], "connecting to alpaca",
            "{link}"
        );

        settle(&mut app, &rx, &rt, &ground);
        assert!(app.bound().contains_key("taji_sim"), "{:?}", app.unbound());
        let failed = std::collections::BTreeMap::from([(
            "alpaca_paper_pa1".to_string(),
            AccountState::Failed,
        )]);
        assert_eq!(app.states(), failed, "the fake key binds nothing");
    }

    /// A rotation, or a link that re-seals a record, during a flight: the
    /// kernel's landing is a credential change then `after_vault_opened` over
    /// the same session and rows. The boot that read the old key lands and is
    /// dropped, and the one seated read the vault afresh over a new hub.
    #[test]
    #[ignore = "binds an Alpaca paper row, whose arm dials paper-api.alpaca.markets"]
    fn a_credential_change_mid_flight_seats_only_the_fresh_boot() {
        let dir = tempfile::tempdir().expect("a temp state dir");
        let ground = sealed(dir.path());
        let rt = runtime();
        let (mut app, rx) = waking();

        app.vault_opened_over(ground(), rt.handle(), |_| {});
        let first = app.plane.held().expect("the flight's hub");
        app.vault_opened_over(ground(), rt.handle(), |_| {});
        assert_eq!(app.next, None, "a re-seal alone looks like the same unlock");
        app.reboot_on_credential_change_over(alpaca(), &["alpaca"], &ground, rt.handle(), |_| {});
        app.vault_opened_over(ground(), rt.handle(), |_| {});
        assert_eq!(app.next, Some(Next::Fresh));

        settle(&mut app, &rx, &rt, &ground);
        assert_eq!(app.boots, 2, "one boot more, not one per ask");
        let bridge = app.bridge.as_ref().expect("the fresh root");
        assert!(!Arc::ptr_eq(bridge.root.hub(), &first), "nothing carried");
        assert!(app.bound().contains_key("taji_sim"));
    }

    /// A rebind asked during a flight: the root boots once more, over the
    /// landed root's arms and hub.
    #[test]
    fn a_rebind_mid_flight_boots_once_more_over_its_arms() {
        let dir = tempfile::tempdir().expect("a temp state dir");
        let ground = sim_only(dir.path());
        let rt = runtime();
        let (mut app, rx) = waking();

        app.vault_opened_over(ground(), rt.handle(), |_| {});
        let first = app.plane.held().expect("the flight's hub");
        app.reseat_over(ground(), rt.handle(), |_| {}, Trigger::Rebind);
        app.reseat_over(ground(), rt.handle(), |_| {}, Trigger::Rebind);

        settle(&mut app, &rx, &rt, &ground);
        assert_eq!(app.boots, 2, "two asks, one boot more");
        let bridge = app.bridge.as_ref().expect("the re-seated root");
        assert!(Arc::ptr_eq(bridge.root.hub(), &first), "the hub carried");
        assert!(app.bound().contains_key("taji_sim"));
    }

    /// A link seals, a credential change follows, then `after_vault_opened`:
    /// over the same session and rows as the flight, that is the same boot.
    #[test]
    fn a_second_unlock_mid_flight_is_the_same_boot() {
        let dir = tempfile::tempdir().expect("a temp state dir");
        let ground = sim_only(dir.path());
        let rt = runtime();
        let (mut app, rx) = waking();

        app.vault_opened_over(ground(), rt.handle(), |_| {});
        app.reboot_on_credential_change_over(alpaca(), &["alpaca"], &ground, rt.handle(), |_| {});
        app.vault_opened_over(ground(), rt.handle(), |_| {});
        assert_eq!(app.next, None);

        settle(&mut app, &rx, &rt, &ground);
        assert_eq!(app.boots, 1);
        assert!(app.bound().contains_key("taji_sim"));
    }

    /// A link that minted a row lands during a flight over the rows before
    /// it: the root boots once more, over them all.
    #[test]
    #[ignore = "binds an Alpaca paper row, whose arm dials paper-api.alpaca.markets"]
    fn an_unlock_over_new_rows_mid_flight_boots_once_more() {
        let dir = tempfile::tempdir().expect("a temp state dir");
        let before = sim_only(dir.path());
        let rt = runtime();
        let (mut app, rx) = waking();

        app.vault_opened_over(before(), rt.handle(), |_| {});
        let after = sealed(dir.path());
        app.vault_opened_over(after(), rt.handle(), |_| {});
        assert_eq!(app.next, Some(Next::Opened));

        settle(&mut app, &rx, &rt, &after);
        assert_eq!(app.boots, 2, "{:?}", app.unbound());
        assert!(app.bound().contains_key("taji_sim"));
        assert!(
            app.unbound().contains_key("alpaca_paper_pa1"),
            "the minted row was booted over: {:?}",
            app.unbound()
        );
    }

    /// The vault opened again, another session over the same rows, during a
    /// flight that read the first: the root boots once more on the second.
    #[test]
    #[ignore = "binds an Alpaca paper row, whose arm dials paper-api.alpaca.markets"]
    fn a_second_unlock_with_another_vault_mid_flight_boots_once_more() {
        let dir = tempfile::tempdir().expect("a temp state dir");
        let first = sealed(dir.path());
        let vault = session_vault(dir.path());
        let rows = first().rows;
        let second = || Ground {
            rows: rows.clone(),
            state_dir: dir.path().to_path_buf(),
            vault: Some(vault.clone()),
            read: Duration::ZERO,
        };
        assert!(!Arc::ptr_eq(
            first().vault.as_ref().expect("a session"),
            &vault
        ));
        let rt = runtime();
        let (mut app, rx) = waking();

        app.vault_opened_over(first(), rt.handle(), |_| {});
        app.vault_opened_over(second(), rt.handle(), |_| {});
        assert_eq!(app.next, Some(Next::Opened));

        settle(&mut app, &rx, &rt, second);
        assert_eq!(app.boots, 2);
        assert!(app.bound().contains_key("taji_sim"));
    }

    /// A boot that failed or panicked with a follow-up asked still runs it,
    /// carrying nothing; the failed flight's own landing, and any later one
    /// under a spent token, is dropped.
    #[test]
    fn a_failed_boot_runs_its_follow_up_and_a_stale_landing_is_dropped() {
        let dir = tempfile::tempdir().expect("a temp state dir");
        let ground = sim_only(dir.path());
        let rt = runtime();
        let (mut app, rx) = waking();
        let panicked = || {
            Box::new(Err(taji_trading::TradingError::Config(
                "the boot panicked".to_string(),
            )))
        };

        app.vault_opened_over(ground(), rt.handle(), |_| {});
        app.reseat_over(ground(), rt.handle(), |_| {}, Trigger::Rebind);
        let settled = app.woke_over(Wake::Booted(1, panicked()), &ground, rt.handle(), |_| {});
        assert!(!settled, "the follow-up is in flight");
        assert_eq!((app.boots, app.next), (2, None));

        settle(&mut app, &rx, &rt, &ground);
        assert_eq!(app.boots, 2, "boot 1's own landing seated nothing");
        assert!(app.bound().contains_key("taji_sim"));

        let settled = app.woke_over(
            Wake::Booted(1, panicked()),
            || unreachable!("a stale landing boots nothing"),
            rt.handle(),
            |_| {},
        );
        assert!(settled);
        assert!(app.bridge.is_some(), "the seated root stands");
        assert!(app.unbound().is_empty(), "{:?}", app.unbound());
    }

    /// The sim row and an Alpaca paper row with no credential, no vault: a
    /// root seated over the sim row alone, and the paper row's id.
    fn seated_beside_paper(
        dir: &std::path::Path,
        app: &mut TradingState,
        rx: &std::sync::mpsc::Receiver<Wake>,
        rt: &tokio::runtime::Runtime,
    ) -> (impl Fn() -> Ground + use<>, String) {
        let sim = taji_trading::accounts::ensure_sim(dir).expect("the sim row");
        let paper = taji_trading::accounts::mint(
            dir,
            None,
            taji_trading::Brokerage::of(taji_alpaca::venue()),
            false,
            "PA1",
            "",
            "alpaca",
        )
        .expect("the paper row");
        let id = paper.id.clone();
        let dir = dir.to_path_buf();
        let ground = move || Ground {
            rows: vec![sim.clone(), paper.clone()],
            state_dir: dir.clone(),
            vault: None,
            read: Duration::ZERO,
        };
        app.vault_opened_over(ground(), rt.handle(), |_| {});
        settle(app, rx, rt, &ground);
        assert!(app.bound().contains_key("taji_sim"));
        assert!(!app.bound().contains_key(&id));
        (ground, id)
    }

    /// A venue whose bind never answers, waiting under a timer as a venue
    /// socket read waits under its timeout.
    struct Hung;

    static HUNG: taji_plugin::vendor::VenueFacts = taji_plugin::vendor::VenueFacts {
        name: "Hung",
        handle: "hung",
        records: &[(taji_trading::Env::Paper, "hung")],
        env_pair: Some(("HUNG_KEY", "HUNG_SECRET")),
        ..taji_plugin::vendor::VenueFacts::NONE
    };

    #[async_trait::async_trait]
    impl taji_plugin::vendor::VenueArm for Hung {
        fn id(&self) -> &'static str {
            "hung"
        }

        async fn bind(
            &self,
            _: &taji_plugin::Cx,
            _: taji_plugin::vendor::Bind<'_>,
        ) -> Result<taji_plugin::vendor::Bound, taji_plugin::vendor::BindError> {
            tokio::time::sleep(Duration::from_secs(3600)).await;
            Err(taji_plugin::vendor::BindError::Never(
                taji_plugin::vendor::VendorError::NoStoredCredentials,
            ))
        }

        fn facts(&self) -> &'static taji_plugin::vendor::VenueFacts {
            &HUNG
        }
    }

    /// A venue that refuses the stored sign-in at bind, as an expired token is refused.
    struct Spent;

    static SPENT: taji_plugin::vendor::VenueFacts = taji_plugin::vendor::VenueFacts {
        name: "Spent",
        handle: "spent",
        records: &[(taji_trading::Env::Paper, "spent")],
        env_pair: Some(("SPENT_KEY", "SPENT_SECRET")),
        ..taji_plugin::vendor::VenueFacts::NONE
    };

    #[async_trait::async_trait]
    impl taji_plugin::vendor::VenueArm for Spent {
        fn id(&self) -> &'static str {
            "spent"
        }

        async fn bind(
            &self,
            _: &taji_plugin::Cx,
            _: taji_plugin::vendor::Bind<'_>,
        ) -> Result<taji_plugin::vendor::Bound, taji_plugin::vendor::BindError> {
            Err(taji_plugin::vendor::VendorError::SignIn("401 token expired".into()).into())
        }

        fn facts(&self) -> &'static taji_plugin::vendor::VenueFacts {
            &SPENT
        }
    }

    /// [`Hung`] and [`Spent`] registered as a plugin's arms are, once a process.
    fn fake_vendors() -> &'static taji_trading::hub::Vendors {
        static VENDORS: std::sync::OnceLock<taji_trading::hub::Vendors> =
            std::sync::OnceLock::new();
        VENDORS.get_or_init(|| {
            let mut vendors = taji_trading::hub::Vendors::default();
            vendors
                .add(
                    Vec::new(),
                    vec![Arc::new(Hung), Arc::new(Spent)],
                    Vec::new(),
                )
                .expect("the fake venues");
            vendors
        })
    }

    /// The sim row and a paper row on the fake venue `id` ([`Hung`] or
    /// [`Spent`]), its pair in the state dir's `.env`, no vault.
    fn beside(dir: &std::path::Path, id: &str) -> (impl Fn() -> Ground + use<>, String) {
        fake_vendors();
        let sim = taji_trading::accounts::ensure_sim(dir).expect("the sim row");
        let venue = taji_types::Venue::from_wire(id).expect("registered");
        let row = taji_trading::accounts::mint(
            dir,
            None,
            taji_trading::Brokerage::of(venue),
            false,
            "H1",
            "",
            id,
        )
        .expect("the fake venue's row");
        let up = id.to_uppercase();
        std::fs::write(dir.join(".env"), format!("{up}_KEY=k\n{up}_SECRET=s\n")).expect("the pair");
        let id = row.id.clone();
        let dir = dir.to_path_buf();
        let ground = move || Ground {
            rows: vec![sim.clone(), row.clone()],
            state_dir: dir.clone(),
            vault: None,
            read: Duration::ZERO,
        };
        (ground, id)
    }

    /// Every wake the flights still land once the runtime has shut down and
    /// the state is gone: none of them a probe's or a boot's.
    fn after_quit(
        rt: tokio::runtime::Runtime,
        app: TradingState,
        rx: &std::sync::mpsc::Receiver<Wake>,
    ) {
        rt.shutdown_timeout(Duration::from_millis(100));
        drop(app);
        // A hang guard: the last sender goes with the flight.
        // The flight is hung, so any landing is one the quit did not drop.
        while let Ok(wake) = rx.recv_timeout(Duration::from_secs(60)) {
            assert!(
                !matches!(wake, Wake::Probed(..) | Wake::Booted(..)),
                "a flight landed after the quit"
            );
        }
        assert!(
            matches!(
                rx.try_recv(),
                Err(std::sync::mpsc::TryRecvError::Disconnected)
            ),
            "every flight let go of its wake"
        );
    }

    /// The timer-entry panic at quit: a flight driven by `block_on` on a
    /// detached thread polled its timers after the runtime's time driver shut
    /// down. Quit mid-probe lands no panicked flight.
    #[test]
    fn a_quit_mid_probe_lands_no_panicked_flight() {
        let dir = tempfile::tempdir().expect("a temp state dir");
        let (ground, hung) = beside(dir.path(), "hung");
        let rt = runtime();
        let (mut app, rx) = waking();
        app.vendors = fake_vendors().clone();
        app.reboot(
            sim_only(dir.path())(),
            rt.handle(),
            |_| {},
            None,
            Trigger::Boot,
        );
        settle(&mut app, &rx, &rt, sim_only(dir.path()));
        app.failed.insert(hung.clone(), 0);
        app.woke_over(
            Wake::Due(app.boots, hung.clone()),
            &ground,
            rt.handle(),
            |_| {},
        );
        assert!(matches!(&app.flight, Some(Flight::Probe { account, .. }) if *account == hung));
        after_quit(rt, app, &rx);
    }

    /// [`a_quit_mid_probe_lands_no_panicked_flight`], mid-boot.
    #[test]
    fn a_quit_mid_boot_lands_no_panicked_flight() {
        let dir = tempfile::tempdir().expect("a temp state dir");
        let (ground, _) = beside(dir.path(), "hung");
        let rt = runtime();
        let (mut app, rx) = waking();
        app.vendors = fake_vendors().clone();
        app.reboot(ground(), rt.handle(), |_| {}, None, Trigger::Boot);
        assert!(app.settling(), "a boot is up");
        after_quit(rt, app, &rx);
    }

    /// A sign-in the venue refuses at bind leaves the row unbound in the
    /// kernel's words for an expired sign-in, retried never: only a new
    /// sign-in repairs it.
    #[test]
    fn a_sign_in_refused_at_bind_says_sign_in_again_and_is_not_retried() {
        let dir = tempfile::tempdir().expect("a temp state dir");
        let (ground, spent) = beside(dir.path(), "spent");
        let rt = runtime();
        let (mut app, rx) = waking();
        app.vendors = fake_vendors().clone();
        app.reboot(ground(), rt.handle(), |_| {}, None, Trigger::Boot);
        settle(&mut app, &rx, &rt, &ground);
        assert!(app.bound().contains_key("taji_sim"));
        assert_eq!(
            app.unbound().get(&spent).map(String::as_str),
            Some("bind: Your Spent sign-in expired. Sign in again.")
        );
        assert!(
            !app.failed.contains_key(&spent),
            "a refused sign-in is retried"
        );
        assert_eq!(app.states().get(&spent), None);
    }

    /// A retry whose probe finds the sign-in expired says so as the boot
    /// does, and leaves `failed`: no retry fixes it.
    #[test]
    fn a_sign_in_refused_at_a_retry_probe_is_not_retried_again() {
        let dir = tempfile::tempdir().expect("a temp state dir");
        let (ground, spent) = beside(dir.path(), "spent");
        let rt = runtime();
        let (mut app, rx) = waking();
        app.vendors = fake_vendors().clone();
        app.reboot(ground(), rt.handle(), |_| {}, None, Trigger::Boot);
        settle(&mut app, &rx, &rt, &ground);
        app.failed.insert(spent.clone(), 1);
        app.woke_over(
            Wake::Due(app.boots, spent.clone()),
            &ground,
            rt.handle(),
            |_| {},
        );
        let Ok(probed @ Wake::Probed(..)) = rx.recv_timeout(HANG) else {
            panic!("the probe lands");
        };
        app.woke_over(probed, &ground, rt.handle(), |_| {});
        assert!(
            !app.failed.contains_key(&spent),
            "a refused sign-in is retried"
        );
        assert_eq!(
            app.unbound().get(&spent).map(String::as_str),
            Some("bind: Your Spent sign-in expired. Sign in again.")
        );
        assert_eq!(app.states().get(&spent), None);
    }

    /// A row that fails its boot check never stays unbound until a relaunch.
    /// A failed probe says why and when it retries, and counts.
    #[test]
    fn a_failed_probe_says_why_and_when_it_retries() {
        let dir = tempfile::tempdir().expect("a temp state dir");
        let rt = runtime();
        let (mut app, rx) = waking();
        let (ground, paper) = seated_beside_paper(dir.path(), &mut app, &rx, &rt);
        app.probes = 1;
        app.flight = Some(Flight::Probe {
            id: 1,
            account: paper.clone(),
        });

        let settled = app.woke_over(
            Wake::Probed(1, paper.clone(), Box::new(Err(retried("reconcile: down")))),
            &ground,
            rt.handle(),
            |_| {},
        );
        assert!(settled, "a failed probe boots nothing");
        let why = &app.unbound()[&paper];
        assert!(why.starts_with("reconcile: down; retries after "), "{why}");
        assert_eq!(app.failed.get(&paper), Some(&1));
        assert_eq!(app.states().get(&paper), Some(&AccountState::Failed));
        assert!(
            app.bound().contains_key("taji_sim"),
            "the seated root stands"
        );
    }

    /// A retry falls due only under the seated boot, for a row still failed,
    /// and with no boot in flight; during another row's probe it waits, and
    /// once that one fails the queue is popped until a probe starts. With no
    /// vault open it still probes; a row sealed in the locked vault reads
    /// `locked` instead.
    #[test]
    fn a_retry_due_stale_bound_locked_or_mid_flight_probes_nothing() {
        let _session = crate::entitlements::vault::SESSION_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        crate::entitlements::vault::lock_session();
        let dir = tempfile::tempdir().expect("a temp state dir");
        let rt = runtime();
        let (mut app, rx) = waking();
        let (ground, paper) = seated_beside_paper(dir.path(), &mut app, &rx, &rt);
        app.failed.insert(paper.clone(), 0);
        let seated = app.boots;
        let woke =
            |app: &mut TradingState, wake: Wake| app.woke_over(wake, &ground, rt.handle(), |_| {});

        assert!(
            woke(&mut app, Wake::Due(seated - 1, paper.clone())),
            "stale"
        );
        assert!(
            woke(&mut app, Wake::Due(seated, "taji_sim".into())),
            "bound"
        );
        assert!(app.flight.is_none() && app.connecting.is_empty());

        app.probes = 9;
        app.flight = Some(Flight::Probe {
            id: 9,
            account: "another".into(),
        });
        app.failed.insert("another".into(), 0);
        assert!(woke(&mut app, Wake::Due(seated, paper.clone())));
        app.due.insert("a_gone".into());
        assert!(app.due.contains(&paper), "it waits for the running probe");
        assert!(
            matches!(&app.flight, Some(Flight::Probe { id: 9, .. })),
            "one flight at a time"
        );

        let down = Box::new(Err(retried("bind: down")));
        woke(&mut app, Wake::Probed(9, "another".into(), down));
        assert!(
            matches!(&app.flight, Some(Flight::Probe { account, .. }) if *account == paper),
            "past a row no longer failed, the next due probes, no vault open"
        );
        assert!(app.due.is_empty());
        let Ok(probed @ Wake::Probed(..)) = rx.recv_timeout(HANG) else {
            panic!("the probe lands");
        };
        woke(&mut app, probed);
        assert_eq!(app.failed.get(&paper), Some(&1));
        assert_eq!(app.states().get(&paper), Some(&AccountState::Failed));

        crate::entitlements::vault::seal_at(dir.path(), None, Some("a vault password"), None)
            .expect("seal");
        let open = crate::entitlements::vault::session().expect("the session vault");
        assert!(taji_secrets::pair::store(Some(&open), "alpaca", "PK", "SK"));
        crate::entitlements::vault::lock_session();
        assert!(woke(&mut app, Wake::Due(seated, paper.clone())));
        assert!(app.flight.is_none(), "a locked vault probes nothing");
        assert_eq!(app.states().get(&paper), Some(&AccountState::Locked));
        assert_eq!(app.unbound()[&paper], taji_brokerage::VAULT_LOCKED);
        assert!(!app.failed.contains_key(&paper));
    }

    /// A probe touches only its unbound row: while it runs nothing settles,
    /// so an exit on a bound row answers at once, and the bound row stays
    /// bound.
    #[test]
    fn a_probe_in_flight_leaves_the_bound_rows_settled() {
        let dir = tempfile::tempdir().expect("a temp state dir");
        let rt = runtime();
        let (mut app, rx) = waking();
        let (ground, paper) = seated_beside_paper(dir.path(), &mut app, &rx, &rt);
        let vault = session_vault(dir.path());
        let open = || Ground {
            vault: Some(vault.clone()),
            ..ground()
        };
        app.failed.insert(paper.clone(), 0);

        let settled = app.woke_over(
            Wake::Due(app.boots, paper.clone()),
            open,
            rt.handle(),
            |_| {},
        );
        assert!(matches!(&app.flight, Some(Flight::Probe { account, .. }) if *account == paper));
        assert!(settled && !app.settling(), "a probe holds no request");
        assert_eq!(app.states().get(&paper), Some(&AccountState::Connecting));
        let link = crate::entitlements::link::linked_at(
            dir.path(),
            &ground().rows,
            &taji_trading::hub::Vendors::default(),
            Vec::new,
            &app.bound(),
            app.unbound(),
            &app.states(),
        );
        assert_eq!(link["accounts"][0]["state"], "bound", "{link}");

        app.reseat_over(ground(), rt.handle(), |_| {}, Trigger::Rebind);
        assert!(
            !app.settling()
                && matches!(&app.flight, Some(Flight::Probe { account, .. }) if *account == paper)
                && app.next == Some(Next::Carry),
            "the seated root answers; the asked boot follows the probe"
        );
        assert!(matches!(rx.recv_timeout(HANG), Ok(Wake::Probed(..))));
    }

    /// A probe that answered boots the root once more, over the seated arms
    /// and the probed one: the row reads `connecting` through that boot, then
    /// `bound`, and is failed no more.
    #[test]
    fn an_answered_probe_boots_once_over_its_arm() {
        let dir = tempfile::tempdir().expect("a temp state dir");
        let rt = runtime();
        let (mut app, rx) = waking();
        let (ground, paper) = seated_beside_paper(dir.path(), &mut app, &rx, &rt);
        let hub = app.plane.held().expect("the seated hub");
        app.failed.insert(paper.clone(), 1);
        app.probes = 1;
        app.flight = Some(Flight::Probe {
            id: 1,
            account: paper.clone(),
        });

        let armed = taji_trading::config::Armed::sim(&hub);
        let settled = app.woke_over(
            Wake::Probed(1, paper.clone(), Box::new(Ok(armed))),
            &ground,
            rt.handle(),
            |_| {},
        );
        assert!(!settled && app.settling(), "one boot in flight");
        assert_eq!(app.boots, 2);
        assert_eq!(app.states().get(&paper), Some(&AccountState::Connecting));

        settle(&mut app, &rx, &rt, &ground);
        assert_eq!(app.boots, 2, "one boot");
        assert!(app.bound().contains_key(&paper), "{:?}", app.unbound());
        assert!(app.bound().contains_key("taji_sim"));
        assert!(app.states().is_empty(), "{:?}", app.states());
        assert!(app.failed.is_empty());
    }

    /// `desk`'s sim row and an Alpaca paper row bound on the sim arm (as its
    /// probe answered), with `echo`'s strategies on the sim row over `call`:
    /// the ground and the strategies' lanes.
    fn bound_beside_paper(
        desk: &crate::trading::automated::Desk,
        app: &mut TradingState,
        rx: &std::sync::mpsc::Receiver<Wake>,
        call: crate::strategies::park::Call,
    ) -> (impl Fn() -> Ground + use<>, crate::strategies::lane::Lanes) {
        app.strategies = crate::strategies::park::tests::strategies(desk, call);
        let lanes = app.strategies.lanes().clone();
        let (ground, paper) = seated_beside_paper(desk.path(), app, rx, &desk.rt);
        let hub = app.plane.held().expect("the seated hub");
        app.probes = 1;
        app.flight = Some(Flight::Probe {
            id: 1,
            account: paper.clone(),
        });
        let armed = taji_trading::config::Armed::sim(&hub);
        app.woke_over(
            Wake::Probed(1, paper.clone(), Box::new(Ok(armed))),
            &ground,
            desk.tokio(),
            |_| {},
        );
        settle(app, rx, &desk.rt, &ground);
        assert!(app.bound().contains_key(&paper), "a venue row is seated");
        (ground, lanes)
    }

    /// `facts` of `echo`'s `buyer` on its plugin lane.
    fn facts(
        desk: &crate::trading::automated::Desk,
        lanes: &crate::strategies::lane::Lanes,
    ) -> Result<Value, taji_plugin::Refusal> {
        let lane = crate::strategies::lane::Lane::Plugin("echo".into());
        let body = serde_json::json!({"automation": "desk/buyer"});
        desk.rt.block_on(lanes.ask(&lane, "facts", body))
    }

    /// A credential change that drops the seated root parks the lanes
    /// before it, and tells them `seated` once the root it boots is seated.
    #[test]
    fn a_credential_change_parks_and_reseats() {
        use crate::strategies::park::tests::{armed, heard, lane};
        use crate::strategies::registry::Runner;
        let desk = crate::trading::automated::Desk::new();
        armed(&desk, "buyer", "SPY", Runner::Process);
        let (mut app, rx) = waking();
        let (tx, calls) = std::sync::mpsc::channel();
        let (ground, lanes) = bound_beside_paper(&desk, &mut app, &rx, lane(tx, None));
        let old = Arc::downgrade(&app.bridge.as_ref().expect("the seated root").root);
        assert!(facts(&desk, &lanes).is_ok());
        for landing in ["boot", "probe"] {
            assert!(
                heard(&calls, "seated").is_some(),
                "seated at the {landing}'s landing"
            );
        }

        app.reboot_on_credential_change_over(alpaca(), &["alpaca"], &ground, desk.tokio(), |_| {});
        let refused = facts(&desk, &lanes).err().map(|r| (r.status, r.error));
        assert_eq!(refused, Some((409, "parked".into())));
        let park = heard(&calls, "park");
        let parked = serde_json::json!({"deadline_ms": 30_000, "automation": "desk/buyer"});
        assert_eq!(park, Some(parked));
        settle(&mut app, &rx, &desk.rt, &ground);
        assert!(app.bridge.is_some(), "the carried root seated");
        assert_eq!(old.strong_count(), 0, "the old root went");
        let seated = heard(&calls, "seated").expect("seated after the park");
        assert_eq!(seated["bound"], true, "{seated}");
        assert!(facts(&desk, &lanes).is_ok());
    }

    /// A credential change during a probe drops the seated root at once:
    /// every lane, a plugin's and an armed child's, is parked then, and told
    /// `seated` once the boot after the probe seats.
    #[test]
    fn a_credential_change_during_a_probe_parks_every_lane() {
        use crate::strategies::park::tests::{armed, heard, lane};
        use crate::strategies::registry::Runner;
        let desk = crate::trading::automated::Desk::new();
        armed(&desk, "buyer", "SPY", Runner::Process);
        let kid = armed(&desk, "kid", "QQQ", Runner::Child);
        let (mut app, rx) = waking();
        let (tx, calls) = std::sync::mpsc::channel();
        let (ground, lanes) = bound_beside_paper(&desk, &mut app, &rx, lane(tx, None));
        let (child, kids) = std::sync::mpsc::channel();
        lanes.hear(&kid, lane(child, None));
        for landing in ["boot", "probe"] {
            assert!(
                heard(&calls, "seated").is_some(),
                "seated at the {landing}'s landing"
            );
        }

        app.probes = 2;
        app.flight = Some(Flight::Probe {
            id: 2,
            account: "another".into(),
        });
        app.reboot_on_credential_change_over(alpaca(), &["alpaca"], &ground, desk.tokio(), |_| {});
        assert!(app.bridge.is_none(), "the root on the old key is gone");
        let park = heard(&calls, "park").map(|park| park["automation"].clone());
        assert_eq!(park, Some(serde_json::json!("desk/buyer")));
        assert_eq!(
            heard(&kids, "park"),
            Some(serde_json::json!({"deadline_ms": 30_000}))
        );
        let refused = facts(&desk, &lanes).err().map(|r| (r.status, r.error));
        assert_eq!(refused, Some((409, "parked".into())));

        app.woke_over(
            Wake::Probed(2, "another".into(), Box::new(Err(retried("bind: down")))),
            &ground,
            desk.tokio(),
            |_| {},
        );
        settle(&mut app, &rx, &desk.rt, &ground);
        assert!(app.bridge.is_some(), "the boot after the probe seated");
        for heard_on in [&calls, &kids] {
            let seated = heard(heard_on, "seated").expect("seated after the probe");
            assert_eq!(seated["bound"], true, "{seated}");
        }
        assert!(facts(&desk, &lanes).is_ok());
    }

    /// A credential deleted or replaced during a probe left
    /// the seated root and its runners trading on the old key until the probe
    /// landed. The root goes at once, as with no flight; the boot after the
    /// probe carries every row but the changed record's, and the hub, which
    /// serves reads meanwhile, the sim row
    /// with it.
    #[test]
    fn a_credential_change_mid_probe_drops_the_seated_root_at_once() {
        let dir = tempfile::tempdir().expect("a temp state dir");
        let rt = runtime();
        let (mut app, rx) = waking();
        let (ground, paper) = seated_beside_paper(dir.path(), &mut app, &rx, &rt);
        let hub = app.plane.held().expect("the seated hub");
        app.probes = 1;
        app.flight = Some(Flight::Probe {
            id: 1,
            account: paper.clone(),
        });
        let armed = taji_trading::config::Armed::sim(&hub);
        app.woke_over(
            Wake::Probed(1, paper.clone(), Box::new(Ok(armed))),
            &ground,
            rt.handle(),
            |_| {},
        );
        settle(&mut app, &rx, &rt, &ground);
        assert!(app.bound().contains_key(&paper), "a venue row is seated");

        app.probes = 2;
        app.flight = Some(Flight::Probe {
            id: 2,
            account: "another".into(),
        });
        app.reboot_on_credential_change_over(alpaca(), &["alpaca"], &ground, rt.handle(), |_| {});
        assert!(app.bridge.is_none(), "the root on the old key is gone");
        assert!(app.plane.models().is_empty());
        assert!(
            app.plane
                .held()
                .is_some_and(|held| Arc::ptr_eq(&held, &hub)),
            "the hub serves through the probe"
        );
        assert!(app.settling(), "nothing is seated");
        assert_eq!(app.next, Some(Next::Carry), "no fresh boot");
        assert_eq!(app.states().get(&paper), Some(&AccountState::Connecting));

        app.woke_over(
            Wake::Probed(2, "another".into(), Box::new(Err(retried("bind: down")))),
            &ground,
            rt.handle(),
            |_| {},
        );
        settle(&mut app, &rx, &rt, &ground);
        assert!(app.bound().contains_key("taji_sim"));
        assert!(
            !app.bound().contains_key(&paper),
            "the changed record's arm is not carried"
        );
        let bridge = app.bridge.as_ref().expect("the carried root");
        assert!(Arc::ptr_eq(bridge.root.hub(), &hub), "the hub carried");
        assert_eq!(app.held.last().map(|held| held.carry), Some(true));
    }

    /// The kernel follows every credential change with the
    /// ceremony's unlock, which asks `Next::Opened` over a probe. The boot
    /// after the probe still carries the hub and the sim row, after a
    /// rotation (the new pair's client seated) and after an unlink (no client
    /// can be, the row still on disk).
    #[test]
    #[ignore = "binds an Alpaca paper row, whose arm dials paper-api.alpaca.markets"]
    fn a_credential_change_mid_probe_then_the_unlock_carries() {
        for unlink in [false, true] {
            let dir = tempfile::tempdir().expect("a temp state dir");
            let rt = runtime();
            let (mut app, rx) = waking();
            let (ground, paper) = seated_beside_paper(dir.path(), &mut app, &rx, &rt);
            let hub = app.plane.held().expect("the seated hub");
            app.probes = 1;
            app.flight = Some(Flight::Probe {
                id: 1,
                account: paper.clone(),
            });
            let armed = taji_trading::config::Armed::sim(&hub);
            app.woke_over(
                Wake::Probed(1, paper.clone(), Box::new(Ok(armed))),
                &ground,
                rt.handle(),
                |_| {},
            );
            settle(&mut app, &rx, &rt, &ground);
            let vault = session_vault(dir.path());
            if !unlink {
                seal(&vault, "PK2");
            }
            let open = || Ground {
                vault: Some(vault.clone()),
                ..ground()
            };

            app.probes = 2;
            app.flight = Some(Flight::Probe {
                id: 2,
                account: "another".into(),
            });
            app.reboot_on_credential_change_over(alpaca(), &["alpaca"], open, rt.handle(), |_| {});
            app.vault_opened_over(open(), rt.handle(), |_| {});
            assert_eq!(app.next, Some(Next::Opened), "unlink {unlink}");
            app.woke_over(
                Wake::Probed(2, "another".into(), Box::new(Err(retried("bind: down")))),
                open,
                rt.handle(),
                |_| {},
            );
            settle(&mut app, &rx, &rt, open);
            let held = *app.held.last().expect("the boot after the probe");
            assert!(held.carry, "unlink {unlink}: {held}");
            let bridge = app.bridge.as_ref().expect("the carried root");
            assert!(
                Arc::ptr_eq(bridge.root.hub(), &hub),
                "unlink {unlink}: the hub carried"
            );
            assert!(app.bound().contains_key("taji_sim"), "unlink {unlink}");
        }
    }

    /// `provider`'s seated stream client on the plane's hub, as a bare pointer
    /// to compare.
    fn client_of(app: &TradingState, provider: taji_brokerage::ProviderId) -> Option<*const ()> {
        let client = app.plane.held()?.seated_stream(provider)?;
        Some(Arc::as_ptr(&client).cast::<()>())
    }

    /// `pair` sealed under the paper Alpaca record in `vault`.
    fn seal(vault: &Arc<taji_secrets::UnlockedVault>, pair: &str) {
        assert!(taji_secrets::pair::store(Some(vault), "alpaca", pair, "SK"));
    }

    /// A rotation dropped the whole root and
    /// its hub, so every row booted anew. The changed record's row reboots on
    /// the new pair; every other row's arm and the hub carry, the hub's Alpaca
    /// client rebuilt off the new pair before the boot.
    #[test]
    #[ignore = "binds an Alpaca paper row, whose arm dials paper-api.alpaca.markets"]
    fn a_credential_change_carries_every_row_the_record_does_not_bind() {
        let dir = tempfile::tempdir().expect("a temp state dir");
        let rt = runtime();
        let (mut app, rx) = waking();
        let (ground, paper) = seated_beside_paper(dir.path(), &mut app, &rx, &rt);
        let hub = app.plane.held().expect("the seated hub");
        app.failed.insert(paper.clone(), 1);
        app.probes = 1;
        app.flight = Some(Flight::Probe {
            id: 1,
            account: paper.clone(),
        });
        let armed = taji_trading::config::Armed::sim(&hub);
        app.woke_over(
            Wake::Probed(1, paper.clone(), Box::new(Ok(armed))),
            &ground,
            rt.handle(),
            |_| {},
        );
        settle(&mut app, &rx, &rt, &ground);
        assert!(app.bound().contains_key(&paper), "the paper row is seated");
        let vault = session_vault(dir.path());
        seal(&vault, "PK1");
        hub.unlocked(Some(&vault));
        let old = client_of(&app, taji_alpaca::provider()).expect("seated");
        let open = || Ground {
            vault: Some(vault.clone()),
            ..ground()
        };

        seal(&vault, "PK2");
        let boots = app.boots;
        app.reboot_on_credential_change_over(alpaca(), &["alpaca"], open, rt.handle(), |_| {});
        assert_eq!(app.boots, boots + 1, "the root boots again");
        let held = *app.held.last().expect("the reboot");
        assert!(held.carry && held.trigger == Trigger::Credential, "{held}");
        let new = client_of(&app, taji_alpaca::provider()).expect("rebuilt");
        assert_ne!(new, old, "the hub's client is on the new pair");

        settle(&mut app, &rx, &rt, open);
        let bridge = app.bridge.as_ref().expect("the carried root");
        assert!(Arc::ptr_eq(bridge.root.hub(), &hub), "the hub carried");
        assert!(app.bound().contains_key("taji_sim"));
        assert!(
            !app.bound().contains_key(&paper),
            "the paper row's old arm did not carry"
        );
        assert_eq!(client_of(&app, taji_alpaca::provider()), Some(new));
    }

    /// A credential change carried by the reboot must neither leave the old
    /// root's reconcile and exits running on the old key beside the new one
    /// over the same journal, nor restart cold a seat on a row the change
    /// keeps. The boot waits for the old root to be quiesced and gone.
    #[test]
    #[ignore = "binds an Alpaca paper row, whose arm dials paper-api.alpaca.markets"]
    fn a_credential_change_boots_once_the_old_root_is_gone() {
        let dir = tempfile::tempdir().expect("a temp state dir");
        let rt = runtime();
        let (mut app, rx) = waking();
        let (ground, paper) = seated_beside_paper(dir.path(), &mut app, &rx, &rt);
        let hub = app.plane.held().expect("the seated hub");
        app.probes = 1;
        app.flight = Some(Flight::Probe {
            id: 1,
            account: paper.clone(),
        });
        let armed = taji_trading::config::Armed::sim(&hub);
        app.woke_over(
            Wake::Probed(1, paper.clone(), Box::new(Ok(armed))),
            &ground,
            rt.handle(),
            |_| {},
        );
        settle(&mut app, &rx, &rt, &ground);
        let vault = session_vault(dir.path());
        seal(&vault, "PK2");
        let open = || Ground {
            vault: Some(vault.clone()),
            ..ground()
        };
        let old = Arc::downgrade(&app.bridge.as_ref().expect("the seated root").root);
        app.flown.lock().unwrap().clear();

        app.reboot_on_credential_change_over(alpaca(), &["alpaca"], open, rt.handle(), |_| {});
        let held = *app.held.last().expect("the reboot");
        assert!(held.carry && held.trigger == Trigger::Credential, "{held}");
        settle(&mut app, &rx, &rt, open);
        // `quiesced` only where something still held the old root then, and
        // `rendered` where it kept a book.
        let flown: Vec<_> = (app.flown.lock().unwrap().iter())
            .filter(|step| !["quiesced", "rendered"].contains(*step))
            .copied()
            .collect();
        assert_eq!(flown, ["released", "booting"]);
        assert_eq!(old.strong_count(), 0, "the old root outlived its boot");
        assert!(app.bound().contains_key("taji_sim"));
    }

    /// A first link from a sim-only root booted
    /// a new hub, the sim row with it, because the hub held no client for the
    /// new venue. The ceremony's credential change and unlock seat the venue
    /// on the running hub, and the boot carries it and the sim row.
    #[test]
    #[ignore = "binds an Alpaca paper row, whose arm dials paper-api.alpaca.markets"]
    fn a_first_link_from_a_sim_only_root_carries() {
        let dir = tempfile::tempdir().expect("a temp state dir");
        let before = sim_only(dir.path());
        let rt = runtime();
        let (mut app, rx) = waking();
        app.reboot(before(), rt.handle(), |_| {}, None, Trigger::Boot);
        settle(&mut app, &rx, &rt, &before);
        let hub = app.plane.held().expect("the seated hub");
        assert!(client_of(&app, taji_alpaca::provider()).is_none());

        let ground = sealed(dir.path());
        app.reboot_on_credential_change_over(alpaca(), &["alpaca"], &ground, rt.handle(), |_| {});
        assert_eq!(app.boots, 1, "the sim root binds nothing on the record");
        app.vault_opened_over(ground(), rt.handle(), |_| {});
        let held = *app.held.last().expect("the link's boot");
        assert!(held.carry && held.trigger == Trigger::Unlock, "{held}");
        assert!(client_of(&app, taji_alpaca::provider()).is_some());

        settle(&mut app, &rx, &rt, &ground);
        let bridge = app.bridge.as_ref().expect("the carried root");
        assert!(Arc::ptr_eq(bridge.root.hub(), &hub), "the hub carried");
        assert!(app.bound().contains_key("taji_sim"));
    }

    /// An unlock over a hub that already linked
    /// one venue never wanted the next one a link added, so it never carried.
    /// The unlock adds every venue the rows link to `wanted`, seats it, then
    /// asks whether the hub carries.
    #[test]
    #[ignore = "binds an Alpaca paper row, whose arm dials paper-api.alpaca.markets"]
    fn unlocked_recomputes_wanted_then_carries() {
        let dir = tempfile::tempdir().expect("a temp state dir");
        let vault = session_vault(dir.path());
        assert!(taji_secrets::pair::store(
            Some(&vault),
            "ibkr",
            "127.0.0.1:1",
            "1701"
        ));
        let sim = taji_trading::accounts::ensure_sim(dir.path()).expect("the sim row");
        let ibkr = taji_trading::accounts::mint(
            dir.path(),
            None,
            taji_trading::Brokerage::of(taji_ibkr::venue()),
            false,
            "DU1",
            "",
            "ibkr",
        )
        .expect("the ibkr row");
        let state_dir = dir.path().to_path_buf();
        let rows = vec![sim, ibkr];
        let before = {
            let (rows, state_dir, vault) = (rows.clone(), state_dir.clone(), vault.clone());
            move || Ground {
                rows: rows.clone(),
                state_dir: state_dir.clone(),
                vault: Some(vault.clone()),
                read: Duration::ZERO,
            }
        };
        let rt = runtime();
        let (mut app, rx) = waking();
        app.reboot(before(), rt.handle(), |_| {}, None, Trigger::Boot);
        settle(&mut app, &rx, &rt, &before);
        let hub = app.plane.held().expect("the seated hub");
        assert!(client_of(&app, taji_ibkr::provider()).is_some());
        assert!(client_of(&app, taji_alpaca::provider()).is_none());

        seal(&vault, "PK");
        let paper = taji_trading::accounts::mint(
            dir.path(),
            None,
            taji_trading::Brokerage::of(taji_alpaca::venue()),
            false,
            "PA1",
            "",
            "alpaca",
        )
        .expect("the paper row");
        let after = move || Ground {
            rows: [rows.clone(), vec![paper.clone()]].concat(),
            state_dir: state_dir.clone(),
            vault: Some(vault.clone()),
            read: Duration::ZERO,
        };
        app.vault_opened_over(after(), rt.handle(), |_| {});
        let held = *app.held.last().expect("the unlock's boot");
        assert!(held.carry && held.trigger == Trigger::Unlock, "{held}");
        assert!(client_of(&app, taji_alpaca::provider()).is_some());

        settle(&mut app, &rx, &rt, &after);
        let bridge = app.bridge.as_ref().expect("the carried root");
        assert!(Arc::ptr_eq(bridge.root.hub(), &hub), "the hub carried");
        assert!(client_of(&app, taji_ibkr::provider()).is_some());
        assert!(app.bound().contains_key("taji_sim"));
    }

    /// A row unbound by its own journal keeps that reason when it was the only
    /// row, rather than the bridge's "no account bound".
    #[test]
    fn a_lone_row_unbound_by_its_journal_says_journal() {
        let dir = tempfile::tempdir().expect("a temp state dir");
        let rows = [taji_trading::accounts::ensure_sim(dir.path()).expect("the sim row")];
        std::fs::create_dir_all(dir.path().join("journal")).unwrap();
        std::fs::write(dir.path().join("journal/taji_sim.jsonl"), "garbage\n").unwrap();
        let rt = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .expect("a tokio runtime");
        let Err(err) = bridge::booted(&rows, &rt, dir.path().to_path_buf(), None, None) else {
            panic!("no row bound, so no bridge");
        };
        let why = &boot_failed(&rows, &err)["taji_sim"];
        assert!(
            why.starts_with("journal: ") && why.contains(" line 1: "),
            "{why}"
        );
    }

    /// A pane's f64 mark enters the model as its shortest decimal: a coin's
    /// 0.00001234 carries no binary tail, a share still prices in cents.
    #[test]
    fn a_pane_mark_enters_as_its_shortest_decimal() {
        let dir = tempfile::tempdir().expect("a temp state dir");
        let rows = [taji_trading::accounts::ensure_sim(dir.path()).expect("the sim row")];
        let rt = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .expect("a tokio runtime");
        let mut app = TradingState {
            bridge: Some(
                bridge::booted(&rows, &rt, dir.path().to_path_buf(), None, None)
                    .expect("the sim arm boots"),
            ),
            ..TradingState::inert()
        };
        app.seat_bridge();
        let spot = |app: &TradingState, symbol| app.book_model().unwrap().spot(symbol);

        app.mark("SHIB/USD", 0.000_012_34, taji_types::clock::now());
        assert_eq!(spot(&app, "SHIB/USD"), Some(Decimal::new(1234, 8)));
        app.mark("AMD", 187.1234, taji_types::clock::now());
        assert_eq!(spot(&app, "AMD"), Some(Decimal::new(18712, 2)));
        app.mark("DOGE/USD", 0.123_45, taji_types::clock::now());
        assert_eq!(spot(&app, "DOGE/USD"), Some(Decimal::new(12345, 5)));
        app.mark("TSLA", 251.236, taji_types::clock::now());
        assert_eq!(spot(&app, "TSLA"), Some(Decimal::new(25124, 2)));
    }

    /// The wire is handed its history plane once, at boot, over a root that
    /// came up locked; the unlock re-seats the root, and the plane the wire
    /// already holds reads through the new one, never answering "credential
    /// did not read" with the vault unlocked.
    #[test]
    fn the_plane_the_wire_holds_reads_the_credential_an_unlock_opened() {
        use taji_trading::hub::HistoryPlane;

        let dir = tempfile::tempdir().expect("a temp state dir");
        let vault = session_vault(dir.path());
        assert!(taji_secrets::pair::store(
            Some(&vault),
            "alpaca",
            "PK",
            "SK"
        ));
        let rows = [taji_trading::accounts::ensure_sim(dir.path()).expect("the sim row")];
        let rt = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .expect("a tokio runtime");
        let boot = |vault| {
            Some(
                bridge::booted(&rows, &rt, dir.path().to_path_buf(), vault, None)
                    .expect("the sim arm boots"),
            )
        };
        let ask = taji_brokerage::Get {
            timeframe: Some(taji_types::Timeframe::Daily),
            from: Some(1_700_000_000),
            ..taji_brokerage::Get::new(
                taji_brokerage::DataProduct::Bars,
                vec!["equity:SPY".parse().unwrap()],
                1_700_086_400,
            )
        };
        let paid = taji_trading::hub::store::Paid::default();
        let priced = taji_brokerage::Policy {
            provider: Some(taji_alpaca::provider()),
            dry_run: true,
            ..taji_brokerage::Policy::default()
        };

        let mut app = TradingState {
            bridge: boot(None),
            ..TradingState::inert()
        };
        app.seat_bridge();
        let wire = app.plane();
        assert!(matches!(
            wire.fetch(&ask, &priced, &paid).block(),
            Err(taji_brokerage::ReadError::NotLinked { .. })
        ));

        app.bridge = boot(Some(vault));
        app.seat_bridge();
        assert_eq!(
            taji_trading::hub::sole_part(wire.fetch(&ask, &priced, &paid).block())
                .expect("the unlocked credential reads")
                .cost_usd,
            Some(Decimal::ZERO)
        );
    }

    /// A lock stops nothing running: the hub keeps the venue it seated and
    /// the plane the wire holds still answers it, and the unlock after re-boots
    /// nothing.
    #[test]
    fn a_vault_lock_leaves_the_running_hub_serving() {
        use taji_trading::hub::HistoryPlane;

        let dir = tempfile::tempdir().expect("a temp state dir");
        let pass = session_vault(dir.path());
        assert!(taji_secrets::pair::store(Some(&pass), "alpaca", "PK", "SK"));
        let sim = taji_trading::accounts::ensure_sim(dir.path()).expect("the sim row");
        let paper = taji_trading::accounts::mint(
            dir.path(),
            None,
            taji_trading::Brokerage::of(taji_alpaca::venue()),
            false,
            "PA1",
            "",
            "alpaca",
        )
        .expect("the paper row");
        let rt = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .expect("a tokio runtime");
        // The hub a root over both rows boots; the arm is the sim's alone and
        // Alpaca's source is on the discard port, so nothing dials the venue.
        let vendors = crate::wire::fixture::composed().vendors().clone();
        alpaca_offline(&vendors);
        let hub = taji_trading::hub::Hub::boot(
            &config::for_accounts(
                &[sim.clone(), paper],
                dir.path().to_path_buf(),
                Some(pass.clone()),
            ),
            rt.handle().clone(),
            &vendors,
        );
        let bridge = bridge::booted(
            std::slice::from_ref(&sim),
            &rt,
            dir.path().to_path_buf(),
            Some(pass.clone()),
            Some(taji_trading::config::Carry::hub(hub)),
        )
        .expect("the sim arm boots");
        let mut app = TradingState {
            bridge: Some(bridge),
            ..TradingState::inert()
        };
        app.seat_bridge();
        let wire = app.plane();
        let quotes = taji_brokerage::Get::new(
            taji_brokerage::DataProduct::Quotes,
            vec!["equity:AAPL".parse().unwrap()],
            taji_types::clock::now().as_second(),
        );
        let paid = taji_trading::hub::store::Paid::default();
        let priced = taji_brokerage::Policy {
            provider: Some(taji_alpaca::provider()),
            dry_run: true,
            ..taji_brokerage::Policy::default()
        };
        assert!(wire.fetch(&quotes, &priced, &paid).block().is_ok());

        pass.lock();
        assert!(
            wire.fetch(&quotes, &priced, &paid).block().is_ok(),
            "the seated venue outlives the lock"
        );

        let reopened = session_vault(dir.path());
        let ground = Ground {
            rows: vec![sim],
            state_dir: dir.path().to_path_buf(),
            vault: Some(reopened),
            read: Duration::ZERO,
        };
        app.vault_opened_over(ground, rt.handle(), |_| {});
        assert!(!app.settling(), "every row is bound: nothing boots");
        assert!(wire.fetch(&quotes, &priced, &paid).block().is_ok());
    }

    /// A sign while the vault is idle-locked never re-boots the root off the
    /// vault and drops the bound account. A rebind re-boots over the arms it
    /// holds: every bound row stays, on the same hub, with no vault read.
    #[test]
    fn a_rebind_keeps_every_bound_account_with_no_vault() {
        let dir = tempfile::tempdir().expect("a temp state dir");
        let ground = sim_only(dir.path());
        let rt = runtime();
        let (mut app, rx) = waking();
        app.reboot(ground(), rt.handle(), |_| {}, None, Trigger::Boot);
        settle(&mut app, &rx, &rt, &ground);
        let bridge = app.bridge.as_ref().expect("the sim root");
        let (bound, hub) = (bridge.accounts.clone(), bridge.root.hub().clone());

        app.reseat_over(ground(), rt.handle(), |_| {}, Trigger::Rebind);
        settle(&mut app, &rx, &rt, &ground);
        let bridge = app.bridge.as_ref().expect("the re-seated root");
        assert_eq!(bridge.accounts, bound);
        assert!(app.bound().contains_key("taji_sim"));
        assert!(Arc::ptr_eq(bridge.root.hub(), &hub), "the hub carried");
    }

    /// The sim row booted and seated, with one buy limit resting far below
    /// the mark: a book with a working order.
    fn seated_with_a_resting_order(
        app: &mut TradingState,
        rx: &std::sync::mpsc::Receiver<Wake>,
        rt: &tokio::runtime::Runtime,
        ground: &impl Fn() -> Ground,
    ) {
        // A hub that answers a quote, so the sim rests a limit.
        let hub = taji_trading::hub::Hub::quiet(rt.handle().clone());
        let carry = Some(taji_trading::config::Carry::hub(hub));
        app.reboot(ground(), rt.handle(), |_| {}, carry, Trigger::Boot);
        settle(app, rx, rt, ground);
        let model = app.models()[0].clone();
        model.mark("AMD", Decimal::new(20_000, 2), taji_types::clock::now());
        let draft = taji_trading::Draft::human(
            "equity:AMD".parse().unwrap(),
            Decimal::new(10_000, 2),
            Decimal::new(20_000, 2),
            Side::Buy,
        );
        model.stage(draft).expect("the draft seats");
        rt.block_on(model.place(false))
            .expect("the sim arm accepted");
        assert_eq!(app.models()[0].orders().len(), 1, "one order rests");
    }

    /// A sign blanked every book until the
    /// root seated again. Through the flight a row the carry holds
    /// stays bound off its rendered book, and the landing hands it to the new
    /// model.
    #[test]
    fn a_rebind_leaves_every_bound_book_seated_through_the_flight() {
        let dir = tempfile::tempdir().expect("a temp state dir");
        let ground = sim_only(dir.path());
        let rt = runtime();
        let (mut app, rx) = waking();
        seated_with_a_resting_order(&mut app, &rx, &rt, &ground);
        let resting: Vec<_> = (app.models()[0].orders().iter())
            .map(|o| o.intent_id)
            .collect();
        let rendered = app.models()[0].snapshot();

        app.reseat_over(ground(), rt.handle(), |_| {}, Trigger::Rebind);

        assert!(app.settling() && app.bridge.is_none(), "a flight is up");
        assert_eq!(app.keeping()[0].snapshot()["orders"], rendered["orders"]);
        render(&mut app, &rx, &rt, &ground);
        assert!(app.settling(), "rendered before the boot");
        assert!(
            app.states().is_empty(),
            "nothing connecting: {:?}",
            app.states()
        );
        assert!(app.bound().contains_key("taji_sim"));
        assert!(
            !app.unbound().contains_key("taji_sim"),
            "{:?}",
            app.unbound()
        );
        assert_eq!(app.carried(), ["taji_sim".to_string()].into());
        assert_eq!(app.book.as_deref(), Some("taji_sim"));
        let preserved = app.preserved();
        let book = preserved.get("taji_sim").expect("the kept book");
        assert_eq!(book["orders"], rendered["orders"]);
        assert_eq!(book["account"]["account"], "taji_sim");

        settle(&mut app, &rx, &rt, &ground);
        assert!(app.carried().is_empty() && app.preserved().is_empty());
        let landed: Vec<_> = (app.models()[0].orders().iter())
            .map(|o| o.intent_id)
            .collect();
        assert_eq!(landed, resting, "the new model's");
        assert!(app.bound().contains_key("taji_sim"));
    }

    /// The kept books were rendered
    /// on the loop before the flight, while the old root still ran, so what a
    /// book did between the reboot and the quiesce (a module mid-turn placing,
    /// the venue answering a cancel) was missing from what the flight kept.
    /// The flight renders them once the root is quiet, off the loop, with
    /// every order's history and the held exits beside them. An
    /// strategy's lane mid-turn, its park answered once `open` is told,
    /// holds the quiesce off while the book moves.
    #[test]
    fn a_book_moving_before_the_quiesce_is_in_the_rendered_book() {
        use crate::strategies::park::tests::{armed, strategies};
        let desk = crate::trading::automated::Desk::new();
        armed(
            &desk,
            "buyer",
            "SPY",
            crate::strategies::registry::Runner::Process,
        );
        let open = Arc::new(tokio::sync::Notify::new());
        let turn = open.clone();
        let lane: crate::strategies::park::Call = Arc::new(move |kind, _| {
            let (parks, turn) = (kind == "park", turn.clone());
            Box::pin(async move {
                if parks {
                    turn.notified().await;
                }
                Some(Ok(Value::Null))
            })
        });
        let ground = sim_only(desk.path());
        let rt = &desk.rt;
        let (mut app, rx) = waking();
        app.strategies = strategies(&desk, lane);
        seated_with_a_resting_order(&mut app, &rx, rt, &ground);
        let model = app.models()[0].clone();
        let resting = model.orders()[0].intent_id;
        app.flown.lock().unwrap().clear();

        app.reseat_over(ground(), rt.handle(), |_| {}, Trigger::Rebind);
        assert!(app.preserved().is_empty(), "the loop rendered no book");
        model.mark("AMZN", Decimal::new(20_000, 2), taji_types::clock::now());
        model
            .stage(taji_trading::Draft::human(
                "equity:AMZN".parse().unwrap(),
                Decimal::new(10_000, 2),
                Decimal::new(20_000, 2),
                Side::Buy,
            ))
            .expect("the draft seats");
        let placed = rt
            .block_on(model.place(false))
            .expect("the sim arm accepted");
        rt.block_on(model.cancel(resting)).expect("the sim cancels");
        drop(model);
        assert!(
            !app.flown.lock().unwrap().contains(&"quiesced"),
            "moved before the quiesce: {:?}",
            app.flown.lock().unwrap()
        );

        open.notify_one();
        render(&mut app, &rx, rt, &ground);
        let preserved = app.preserved();
        let book = preserved.get("taji_sim").expect("the kept book");
        let ids = |list: &Value| -> Vec<String> {
            (list.as_array().into_iter().flatten())
                .filter_map(|row| row["intent_id"].as_str().map(str::to_string))
                .collect()
        };
        assert_eq!(ids(&book["orders"]), [placed.to_string()], "{book}");
        let history = ids(&book["history"]);
        assert!(
            history.contains(&placed.to_string()) && history.contains(&resting.to_string()),
            "{history:?}"
        );
        assert!(
            app.preserved_exits()
                .is_some_and(|exits| exits["rows"].is_array())
        );
        assert_eq!(app.rendered.len(), 1);
        assert_eq!(app.flown.lock().unwrap()[..2], ["quiesced", "rendered"]);

        settle(&mut app, &rx, rt, &ground);
        assert!(app.preserved().is_empty() && app.preserved_exits().is_none());
    }

    /// A reboot ended every chase and its row read `relaunch` though none
    /// happened. The walk carries: its order's row reads it as it was, its
    /// next step kept.
    #[test]
    fn a_chase_walks_on_across_a_reboot() {
        let dir = tempfile::tempdir().expect("a temp state dir");
        let ground = sim_only(dir.path());
        let rt = runtime();
        let (mut app, rx) = waking();
        let hub = taji_trading::hub::Hub::quiet(rt.handle().clone());
        let carry = Some(taji_trading::config::Carry::hub(hub));
        app.reboot(ground(), rt.handle(), |_| {}, carry, Trigger::Boot);
        settle(&mut app, &rx, &rt, &ground);
        let model = app.models()[0].clone();
        model.mark("AMD", Decimal::new(20_000, 2), taji_types::clock::now());
        let mut draft = taji_trading::Draft::human(
            "equity:AMD".parse().unwrap(),
            Decimal::new(10_000, 2),
            Decimal::new(20_000, 2),
            Side::Buy,
        );
        // No step lands in the test, open or shut.
        draft.chase = Some(taji_brokerage::intent::Chase {
            every_secs: 3600,
            step: Decimal::new(50, 2),
            cap: Decimal::new(10_100, 2),
            then: taji_brokerage::intent::ChaseEnd::Cancel,
        });
        model.stage(draft).expect("the chased draft seats");
        rt.block_on(model.place(false))
            .expect("the sim arm accepted");
        let path = format!(
            "trading/{}/orders/{}",
            model.account(),
            model.orders()[0].intent_id
        );
        let walking = model.read(&path).expect("the order")["chase"].clone();
        assert_eq!(walking["state"], "chasing", "{walking}");
        drop(model);

        app.reseat_over(ground(), rt.handle(), |_| {}, Trigger::Rebind);
        settle(&mut app, &rx, &rt, &ground);
        let carried = app.models()[0].read(&path).expect("the order")["chase"].clone();
        assert_eq!(carried, walking);
    }

    /// Across a sign over two rows
    /// `trading/<id>/…` answered nothing until the root seated again. Every
    /// row reads through the flight, its book as rendered.
    #[test]
    fn the_trading_node_answers_every_row_across_a_two_row_sign() {
        let dir = tempfile::tempdir().expect("a temp state dir");
        let sim = taji_trading::accounts::ensure_sim(dir.path()).expect("the sim row");
        let paper = taji_trading::accounts::mint(
            dir.path(),
            None,
            taji_trading::Brokerage::of(taji_alpaca::venue()),
            false,
            "PA1",
            "",
            "alpaca",
        )
        .expect("the paper row");
        let state_dir = dir.path().to_path_buf();
        let ground = move || Ground {
            rows: vec![sim.clone(), paper.clone()],
            state_dir: state_dir.clone(),
            vault: None,
            read: Duration::ZERO,
        };
        let rt = runtime();
        let (mut app, rx) = waking();
        // The paper row on a carried arm, as a bound venue row carries: no
        // credential is read.
        let carry =
            taji_trading::config::Carry::hub(taji_trading::hub::Hub::quiet(rt.handle().clone()))
                .sim_armed(&ground().rows[1].id, None);
        app.reboot(ground(), rt.handle(), |_| {}, Some(carry), Trigger::Boot);
        settle(&mut app, &rx, &rt, &ground);
        let ids: Vec<String> = app.bound().into_keys().collect();
        assert_eq!(ids.len(), 2, "both rows bound: {ids:?} {:?}", app.unbound());
        let node = |app: &TradingState| {
            crate::tree::TradingNode::live(app.models().to_vec(), Default::default())
                .with_preserved(app.preserved())
                .with_settling(app.keeping().to_vec(), app.preserved_exits())
        };

        app.reseat_over(ground(), rt.handle(), |_| {}, Trigger::Rebind);
        assert!(app.bridge.is_none(), "the flight is up");
        for id in &ids {
            let account = node(&app).read(&format!("trading/{id}/account"));
            assert_eq!(account.expect(id)["account"], id.as_str());
        }
        render(&mut app, &rx, &rt, &ground);
        assert!(app.bridge.is_none() && app.keeping().is_empty());
        for id in &ids {
            let account = node(&app).read(&format!("trading/{id}/account"));
            assert_eq!(account.expect(id)["account"], id.as_str());
        }
        settle(&mut app, &rx, &rt, &ground);
        for id in &ids {
            assert!(node(&app).read(&format!("trading/{id}/account")).is_some());
        }
    }

    /// A seated root and a holder of it the test keeps: the shape of a
    /// thread or task the reboot does not know of.
    fn held_through_a_reboot(
        exit_wait: Duration,
    ) -> (
        tempfile::TempDir,
        tokio::runtime::Runtime,
        TradingState,
        std::sync::mpsc::Receiver<Wake>,
        Arc<taji_trading::TradingRoot>,
        impl Fn() -> Ground,
    ) {
        let dir = tempfile::tempdir().expect("a temp state dir");
        let sim = taji_trading::accounts::ensure_sim(dir.path()).expect("the sim row");
        let state_dir = dir.path().to_path_buf();
        let ground = move || Ground {
            rows: vec![sim.clone()],
            state_dir: state_dir.clone(),
            vault: None,
            read: Duration::ZERO,
        };
        let rt = runtime();
        let (mut app, rx) = waking();
        seated_with_a_resting_order(&mut app, &rx, &rt, &ground);
        app.exit_wait = exit_wait;
        let held = app.bridge.as_ref().expect("the sim root").root.clone();
        app.flown.lock().unwrap().clear();
        app.reseat_over(ground(), rt.handle(), |_| {}, Trigger::Rebind);
        (dir, rt, app, rx, held, ground)
    }

    /// The new root boots only once nothing
    /// holds the old one, which is quiet meanwhile.
    #[test]
    fn the_flight_waits_for_the_old_root_to_release() {
        let (_dir, rt, mut app, rx, held, ground) = held_through_a_reboot(HANG);
        let flown = app.flown.clone();
        until("quiesced", || flown.lock().unwrap().contains(&"quiesced"));
        assert!(held.is_quiet(), "quiesced before the barrier");
        render(&mut app, &rx, &rt, &ground);

        drop(held);
        settle(&mut app, &rx, &rt, &ground);
        assert_eq!(
            *app.flown.lock().unwrap(),
            ["quiesced", "rendered", "released", "booting"]
        );
        assert!(app.bridge.is_some() && app.bound().contains_key("taji_sim"));
    }

    /// A root still held past the wait fails the flight closed, never two
    /// roots on one journal, and the boot is asked again once the wait has
    /// passed once more.
    #[test]
    fn a_held_old_root_fails_closed_and_rearms() {
        let (_dir, rt, mut app, rx, held, ground) =
            held_through_a_reboot(Duration::from_millis(200));
        render(&mut app, &rx, &rt, &ground);
        let booted = rx.recv_timeout(HANG).expect("the flight lands");
        assert!(
            matches!(&booted, Wake::Booted(_, b) if matches!(&**b, Err(taji_trading::TradingError::Config(why)) if why == STILL_HELD)),
            "{booted:?}"
        );
        app.woke_over(booted, &ground, rt.handle(), |_| {});
        assert!(app.bridge.is_none(), "nothing seated over a held root");
        assert!(!app.flown.lock().unwrap().contains(&"booting"));

        let rearmed = rx.recv_timeout(HANG).expect("the boot is asked again");
        assert!(
            matches!(rearmed, Wake::Rebind(token) if token == app.boots),
            "{rearmed:?}"
        );
        drop(held);
        app.woke_over(rearmed, &ground, rt.handle(), |_| {});
        settle(&mut app, &rx, &rt, &ground);
        assert!(app.bridge.is_some() && app.bound().contains_key("taji_sim"));
    }

    /// A flight that fails drops the books it kept: a frozen book never
    /// answers past its flight, nor holds the gate.
    #[test]
    fn a_frozen_book_drops_on_err() {
        let (_dir, rt, mut app, rx, held, ground) =
            held_through_a_reboot(Duration::from_millis(100));
        render(&mut app, &rx, &rt, &ground);
        assert!(!app.preserved().is_empty(), "kept through the flight");
        let booted = rx.recv_timeout(HANG).expect("the flight lands");
        app.woke_over(booted, &ground, rt.handle(), |_| {});

        assert!(app.preserved().is_empty() && app.carried().is_empty());
        assert!(app.models().is_empty() && app.keeping().is_empty());
        assert!(!app.bound().contains_key("taji_sim"));
        assert!(
            app.unbound()["taji_sim"].contains(STILL_HELD),
            "{:?}",
            app.unbound()
        );
        drop(held);
    }

    /// The cost of keeping a book through a flight: the loop's (marking it
    /// kept, under 1 ms) and the render's (rendering the fixture rig's
    /// largest book at quiesce), timed, debug. `TAJI_PRESERVE_ORDERS` sets how
    /// many orders rest on it (default 200).
    #[test]
    #[ignore = "a measurement, not a check"]
    fn preserve_bench_renders_the_largest_book() {
        let dir = tempfile::tempdir().expect("a temp state dir");
        let ground = sim_only(dir.path());
        let rt = runtime();
        let (mut app, rx) = waking();
        let hub = taji_trading::hub::Hub::quiet(rt.handle().clone());
        let carry = Some(taji_trading::config::Carry::hub(hub));
        app.reboot(ground(), rt.handle(), |_| {}, carry, Trigger::Boot);
        settle(&mut app, &rx, &rt, &ground);
        let orders: usize = std::env::var("TAJI_PRESERVE_ORDERS")
            .ok()
            .and_then(|n| n.parse().ok())
            .unwrap_or(200);
        let model = app.models()[0].clone();
        for n in 0..orders {
            // Letters alone: a digit could spell a future's contract.
            let symbol: String = [n / 676, n / 26 % 26, n % 26]
                .iter()
                .map(|d| char::from(b'A' + *d as u8))
                .collect();
            model.mark(&symbol, Decimal::new(20_000, 2), taji_types::clock::now());
            let draft = taji_trading::Draft::human(
                format!("equity:{symbol}").parse().unwrap(),
                Decimal::new(10_000, 2),
                Decimal::new(20_000, 2),
                Side::Buy,
            );
            model.stage(draft).expect("the draft seats");
            rt.block_on(model.place(false))
                .expect("the sim arm accepted");
        }
        rt.block_on(async { tokio::time::sleep(Duration::from_millis(300)).await });
        let bytes = serde_json::to_vec(&model.snapshot()).unwrap().len();
        drop(model);
        let mut took = Vec::new();
        for _ in 0..5 {
            app.reseat_over(ground(), rt.handle(), |_| {}, Trigger::Rebind);
            took.push(app.held.last().unwrap().preserve);
            settle(&mut app, &rx, &rt, &ground);
        }
        let rendered = app.rendered.split_off(app.rendered.len() - 5);
        println!(
            "preserve bench: {orders} orders, {bytes} bytes rendered, preserve {:?}, rendered off the loop {:?}",
            took, rendered
        );
        assert!(
            took.iter()
                .all(|loop_time| *loop_time < Duration::from_millis(1)),
            "the loop held {took:?}"
        );
    }

    /// Every reboot names the loop time it held
    /// and why it ran, with a carry and without.
    #[test]
    fn a_reboot_logs_the_loop_time_it_held() {
        let dir = tempfile::tempdir().expect("a temp state dir");
        let ground = sim_only(dir.path());
        let rt = runtime();
        let (mut app, rx) = waking();
        app.reboot(ground(), rt.handle(), |_| {}, None, Trigger::Boot);
        settle(&mut app, &rx, &rt, &ground);
        app.reseat_over(ground(), rt.handle(), |_| {}, Trigger::Rebind);
        settle(&mut app, &rx, &rt, &ground);

        let held: Vec<(bool, Trigger)> = app.held.iter().map(|h| (h.carry, h.trigger)).collect();
        assert_eq!(
            held,
            [(false, Trigger::Boot), (true, Trigger::Rebind)],
            "{:?}",
            app.held
        );
        let line = app.held[1].to_string();
        assert!(line.starts_with("reboot held the loop "), "{line}");
        assert!(line.ends_with(" carry=true trigger=rebind)"), "{line}");
        for part in ["ground=0 ", "preserve=", "runners=", "unseat=", "prepare="] {
            assert!(line.contains(part), "{line}");
        }
    }

    /// `data.yahoo` set in the hub's own state dir, as the kernel does it: a
    /// settings POST, then a switch. Off drops Yahoo from what the plane
    /// links; on brings it back. Its worker is a fake that no read reaches.
    #[test]
    fn the_data_yahoo_setting_switches_yahoo() {
        use taji_plugin::vendor::python::{CallError, Worker};
        use taji_trading::hub::HistoryPlane;
        let dir = tempfile::tempdir().expect("a temp state dir");
        let ground = sim_only(dir.path());
        let rt = runtime();
        let (mut app, rx) = waking();
        app.vendors = crate::wire::fixture::composed().vendors().clone();
        app.vendors.workers(Arc::new(|_: &str, _| {
            Ok(Worker::fake(|_, name, _| {
                Err(CallError::Worker(format!("{name}: no read is made")))
            }))
        }));
        app.reboot(ground(), rt.handle(), |_| {}, None, Trigger::Boot);
        settle(&mut app, &rx, &rt, &ground);
        let yahoo = |plane: &Plane| plane.linked().contains(&taji_yahoo::provider());
        assert!(yahoo(&app.plane), "on with no setting");
        let settings = crate::wire::settings::Settings::load(dir.path());
        let changes = crate::wire::ws::Stamper::booted();
        for on in [false, true] {
            let set = crate::wire::Request {
                method: "POST".into(),
                path: "/verb/ui/settings/set".into(),
                body: serde_json::json!({"key": "data.yahoo", "value": on})
                    .to_string()
                    .into_bytes(),
                token: None,
                scope: taji_plugin::Scope::Local,
                hand: false,
                nonce: None,
                origin: None,
                upgrade: None,
                ws_key: None,
                accept_encoding: None,
                chat: None,
                client: None,
                by: None,
                asked: None,
                pane: None,
            };
            let reply =
                crate::wire::settings::intercept(&set, &settings, &changes, &Default::default())
                    .expect("ours");
            assert_eq!(reply.status, 200);
            app.plane.switch_data();
            assert_eq!(yahoo(&app.plane), on);
        }
    }

    fn session_vault(dir: &std::path::Path) -> Arc<taji_secrets::UnlockedVault> {
        Arc::new(
            taji_secrets::VaultHandle::open(dir)
                .and_then(|h| {
                    h.unlock(&taji_secrets::SecretBytes::from_slice(
                        b"the session password",
                    ))
                })
                .expect("the vault opens"),
        )
    }

    fn row(exec: Exec, price: Decimal, state: LineState) -> OrderRow {
        OrderRow {
            intent_id: taji_types::ids::mint("intent"),
            symbol: "AMD".to_string(),
            side: Side::Sell,
            exec,
            price,
            qty: Decimal::new(600, 0),
            tif: Tif::Day,
            state,
        }
    }

    fn seated(app: &mut TradingState, rows: Vec<OrderRow>) {
        app.views.insert(
            "AMD".to_string(),
            SymbolView {
                position_qty: Decimal::new(600, 0),
                basis: Some(Decimal::new(10000, 2)),
                orders: rows,
                venue_orders: Vec::new(),
            },
        );
    }

    /// Every venue answer says so on the chart, and stops saying
    /// it: an echo that stayed would be a log, and the book is the log.
    #[test]
    fn the_venue_echo_posts_on_an_answer_and_ages_out() {
        let mut app = state();
        let row = row(Exec::Lmt, Decimal::new(21240, 2), LineState::Working);
        let intent_id = row.intent_id;
        seated(&mut app, vec![row]);
        app.on_event(&ModelEvent::Failed {
            path: format!("trading/alpaca_paper_0000/orders/{intent_id}"),
            err: "insufficient buying power".to_string(),
        });
        let echoed = app.echoed.clone().expect("an echo");
        assert_eq!(echoed.symbol, "AMD".to_string());
        assert_eq!(echoed.text, "FAILED · insufficient buying power");

        let desk_id = DeskId(taji_types::ids::mint("desk"));
        app.rebuild("AMD", desk_id, Some(213.10));
        assert!(app.echoed.is_some(), "still inside the linger");

        app.echoed.as_mut().expect("an echo").at = Instant::now() - ECHO_LINGER;
        app.rebuild("AMD", desk_id, Some(213.10));
        assert!(app.echoed.is_none(), "it ages out on the next rebuild");
    }

    /// An answer about an intent no surface knows says nothing: there is no
    /// pane to say it on.
    #[test]
    fn an_echo_about_an_unknown_intent_is_not_posted() {
        let mut app = state();
        app.on_event(&ModelEvent::Failed {
            path: format!(
                "trading/alpaca_paper_0000/orders/{}",
                taji_types::ids::mint("intent")
            ),
            err: "gone".to_string(),
        });
        assert!(app.echoed.is_none());
    }

    /// Only an order node names an intent; the account and the plan are not
    /// receipts about one line.
    #[test]
    fn only_an_order_node_names_an_intent() {
        let id = taji_types::ids::mint("intent");
        assert_eq!(
            order_id(&format!("trading/alpaca_paper_0000/orders/{id}")),
            Some(id)
        );
        assert_eq!(order_id("trading/alpaca_paper_0000/account"), None);
        assert_eq!(order_id("trading/alpaca_paper_0000/plans"), None);
        assert_eq!(order_id("trading/alpaca_paper_0000/orders/not-an-id"), None);
    }

    /// A receipt is posted once. A node that changes again for another reason —
    /// the pending line seated by the next drag — must not re-post an answer
    /// the trader has already read.
    #[test]
    fn the_same_answer_is_not_posted_twice() {
        let mut app = state();
        let row = row(Exec::Lmt, Decimal::new(21240, 2), LineState::Working);
        let intent_id = row.intent_id;
        seated(&mut app, vec![row]);
        let path = format!("trading/alpaca_paper_0000/orders/{intent_id}");
        app.on_event(&ModelEvent::Failed {
            path: path.clone(),
            err: "gone".to_string(),
        });
        app.echoed = None;
        app.on_event(&ModelEvent::Changed { path });
        assert!(
            app.echoed.is_none(),
            "no model, no fresh answer — and nothing re-posted"
        );
    }

    /// The plane forwards `get` and `held_spans` to its seated hub, whose
    /// store holds the minutes: listed, and a store-only read past them a miss.
    #[test]
    fn a_seated_plane_gets_through_its_hub() {
        use taji_brokerage::{DataProduct, EquitySession, Get, Policy};
        use taji_trading::hub::HistoryPlane;
        use taji_trading::hub::store::{Fetch, Series, Store};
        use taji_types::Timeframe;
        let from = 1_704_292_200;
        let runtime = tokio::runtime::Runtime::new().expect("a runtime");
        let cache = tempfile::tempdir().expect("a temp cache");
        let store = Store::new(cache.path().to_path_buf());
        let bars: Vec<taji_types::OHLCV> = (0..3)
            .map(|i| taji_types::OHLCV {
                time: from + i * 60,
                open: d(1.0),
                high: d(1.0),
                low: d(1.0),
                close: d(1.0),
                volume: d(1.0),
                vwap: None,
                ..taji_types::OHLCV::default()
            })
            .collect();
        store
            .seed(
                &Series {
                    symbol: "AAPL".into(),
                    class: taji_brokerage::InstrumentClass::Equity,
                    interval: taji_brokerage::Interval::OneMinute,
                    adjustment: taji_types::Adjustment::SplitSpinoff,
                    provider: taji_alpaca::provider(),
                    session: EquitySession::Regular,
                },
                &bars,
                (from, from + 180),
                false,
                Fetch {
                    at_utc: from + 180,
                    from,
                    to: from + 180,
                    rows: bars.len(),
                    cost_usd: Decimal::ZERO,
                },
                None,
                None,
            )
            .expect("the minutes");
        let plane = Plane::default();
        plane.seat(
            Some(taji_trading::hub::Hub::sourced(
                Vec::new(),
                crate::wire::fixture::composed().vendors().seat().0,
                runtime.handle().clone(),
                store,
            )),
            Vec::new(),
        );
        assert_eq!(plane.held_spans(None, &[crate::it("equity:AAPL")]).len(), 1);
        let past = Get {
            product: DataProduct::Bars,
            provider: None,
            class: None,
            symbols: vec!["equity:AAPL".parse().unwrap()],
            timeframe: Some(Timeframe::OneMinute),
            adjustment: None,
            session: None,
            words: std::collections::BTreeMap::new(),
            limit: None,
            from: Some(from),
            to: from + 600,
            at: None,
        };
        let held = Policy {
            store_only: true,
            ..Policy::default()
        };
        let got = plane.get(&past, &held, from + 3_600).block();
        assert!(matches!(got, Ok(Err(_))), "{got:?}");
    }
}

/// The strategies registry feeding the root: its rows in force at every build
/// and on the seated root as they change, its holds latched from the vault.
#[cfg(test)]
pub(crate) mod automated {
    use std::collections::BTreeMap;
    use std::path::Path;
    use std::sync::Arc;

    use rust_decimal::Decimal;
    use taji_brokerage::intent::{Exec, Instrument, OrderIntent, OrderKind, OrderSource, Tif};
    use taji_brokerage::{DataProduct, EquitySession, InstrumentClass, OrderWord};
    use taji_secrets::{SecretBytes, UnlockedVault, VaultHandle};
    use taji_trading::strategy::{Holder, SourceConfig};

    use super::{Applied, Ground, TradingState};
    use crate::strategies::registry::{
        self, Declared, Index, KernelWhy, Key, Plugin, Row, Runner, Side,
    };
    use crate::strategies::{Current, Strategies, words};

    const PASSWORD: &[u8] = b"a throwaway test vault";

    impl TradingState {
        /// [`Self::vault_opened`] under `vault`, over the rows `state_dir` holds.
        fn unlocked_at(
            &mut self,
            state_dir: &Path,
            vault: Arc<UnlockedVault>,
            tokio: &tokio::runtime::Handle,
        ) -> Option<Applied> {
            let ground = Ground {
                rows: taji_trading::accounts::read_all(state_dir),
                state_dir: state_dir.to_path_buf(),
                vault: Some(vault),
                read: std::time::Duration::ZERO,
            };
            self.vault_opened_over(ground, tokio, |_| {})
        }

        /// The seated root.
        pub(crate) fn root(&self) -> Arc<taji_trading::TradingRoot> {
            self.bridge.as_ref().expect("a root").root.clone()
        }

        pub(crate) fn strategies(&self) -> &Strategies {
            &self.strategies
        }

        /// [`super::Wake::Children`] woken under `vault`.
        // Its callers start armed children, which Windows refuses until P3.
        #[cfg(not(windows))]
        pub(crate) fn children_woke(
            &mut self,
            vault: Option<&UnlockedVault>,
            tokio: &tokio::runtime::Handle,
        ) -> Option<Applied> {
            self.strategies.offs(vault);
            self.apply(tokio)
        }

        /// The strategies changed, under `vault` ([`Self::strategies_changed_over`]).
        pub(crate) fn changed(
            &mut self,
            vault: Option<&UnlockedVault>,
            tokio: &tokio::runtime::Handle,
        ) -> Option<Applied> {
            self.strategies_changed_over(vault, tokio)
        }

        /// [`Wake::Sweep`] woken under `vault`.
        pub(crate) fn swept(
            &mut self,
            vault: Option<&UnlockedVault>,
            tokio: &tokio::runtime::Handle,
        ) -> Option<Applied> {
            self.strategies.swept(vault);
            self.apply(tokio)
        }

        /// [`Self::desk_deleted`] under `vault`.
        pub(crate) fn desk_gone(
            &mut self,
            vault: Option<&UnlockedVault>,
            desk: &str,
            tokio: &tokio::runtime::Handle,
        ) -> Option<Applied> {
            self.desk_deleted_over(vault, desk, tokio)
        }

        /// [`Self::plugins_moved`] under `vault`.
        pub(crate) fn moved(
            &mut self,
            vault: Option<&UnlockedVault>,
            tokio: &tokio::runtime::Handle,
        ) -> Option<Applied> {
            self.plugins_moved_over(vault, tokio)
        }

        /// [`Self::approvals_moved`] under `vault`.
        pub(crate) fn approvals_switched(
            &mut self,
            vault: Option<&UnlockedVault>,
            tokio: &tokio::runtime::Handle,
        ) -> Option<Applied> {
            self.approvals_moved_over(vault, tokio)
        }

        /// [`Self::vault_opened`] under `vault`.
        pub(crate) fn opened(
            &mut self,
            state_dir: &Path,
            vault: Arc<UnlockedVault>,
            tokio: &tokio::runtime::Handle,
        ) -> Option<Applied> {
            self.unlocked_at(state_dir, vault, tokio)
        }

        /// [`Self::strategies_answered`] under `vault`.
        pub(crate) fn answered(
            &mut self,
            vault: Option<&UnlockedVault>,
            answered: crate::strategies::Answered,
            tokio: &tokio::runtime::Handle,
        ) -> (crate::wire::Reply, Option<Applied>) {
            self.answered_over(vault, answered, tokio)
        }

        /// `key` resumed under `vault` on `local`: its answer's JSON, the
        /// change put on the root.
        pub(crate) fn resumed(
            &mut self,
            vault: &UnlockedVault,
            key: &Key,
            tokio: &tokio::runtime::Handle,
        ) -> (u16, serde_json::Value) {
            let asked = crate::strategies::Answered::Resume {
                key: key.clone(),
                by: crate::strategies::registry::ArmBy::Plain,
                over: None,
            };
            let (reply, applied) = self.answered_over(Some(vault), asked, tokio);
            if let Some(applied) = applied {
                tokio.block_on(applied);
            }
            let body = serde_json::from_slice(&reply.body).expect("JSON");
            (reply.status, body)
        }
    }

    /// A sim account's state dir, its vault minted, and a runtime.
    pub(crate) struct Desk {
        dir: tempfile::TempDir,
        pub(crate) rt: tokio::runtime::Runtime,
        pub(crate) account: String,
        pub(crate) vault: UnlockedVault,
    }

    impl Desk {
        pub(crate) fn new() -> Self {
            let dir = tempfile::tempdir().expect("a state dir");
            let sim = taji_trading::accounts::ensure_sim(dir.path()).expect("the sim row");
            let vault = minted(dir.path());
            Self {
                rt: tokio::runtime::Builder::new_multi_thread()
                    .enable_all()
                    .build()
                    .expect("a runtime"),
                account: sim.key(),
                vault,
                dir,
            }
        }

        pub(crate) fn path(&self) -> &Path {
            self.dir.path()
        }

        pub(crate) fn tokio(&self) -> &tokio::runtime::Handle {
            self.rt.handle()
        }

        /// `name` of `echo` on `desk`, proposed and armed on this account.
        fn armed(&self, name: &str, side: Side) -> Key {
            let key = Key::new("desk", "echo", name).expect("a valid key");
            registry::propose(&key.dir(self.path()), None, &serde_json::json!({}))
                .expect("proposed");
            let row = row(&self.account, name, side);
            registry::commit(self.path(), Some(&self.vault), row).expect("armed");
            key
        }

        /// The registry as the state dir holds it, under `vault`.
        fn strategies(&self, vault: &UnlockedVault) -> Strategies {
            Strategies::over(self.path(), Some(vault), current())
        }

        /// The trading state seated over `strategies`, with its wakes.
        pub(crate) fn seated(
            &self,
            strategies: Strategies,
        ) -> (TradingState, std::sync::mpsc::Receiver<super::Wake>) {
            TradingState::seated_over(self.path(), self.tokio(), strategies)
        }

        /// The root booted again over the same arms, landed.
        pub(crate) fn rebuilt(
            &self,
            state: &mut TradingState,
            rx: &std::sync::mpsc::Receiver<super::Wake>,
        ) {
            state.reseat_at(self.path(), self.tokio());
            state.land_at(rx, self.path(), self.tokio());
        }

        pub(crate) fn done(&self, applied: Option<Applied>) {
            self.rt.block_on(applied.expect("a change put on the root"));
        }

        /// `key`'s seat buying one share on the seated root, as its actor
        /// answers. Each seat buys its own symbol: one a seat's accepted order
        /// owns is refused to every other seat, whatever its row.
        fn buys(&self, state: &TradingState, key: &Key) -> String {
            let root = state.bridge.as_ref().expect("a root").root.clone();
            let symbol = symbol(&key.seat());
            let intent = OrderIntent {
                hedge_ref: None,
                intent_id: taji_types::ids::mint("intent"),
                account: self.account.clone(),
                source: OrderSource::Seat(key.seat()),
                ref_price: Decimal::ONE_HUNDRED,
                ref_price_asof: taji_types::clock::now(),
                kind: OrderKind::Order {
                    instrument: Instrument::Equity {
                        symbol: symbol.into(),
                    },
                    side: taji_brokerage::intent::Side::Buy,
                    qty: Decimal::ONE,
                    entry: Some(Exec::Limit(Decimal::ONE_HUNDRED)),
                    exits: Vec::new(),
                    tif: Tif::Gtc,
                    session: EquitySession::Regular,
                    notional: None,
                    effect: None,
                    constraints: None,
                    chase: None,
                },
            };
            let handle = root.handle(&self.account).expect("the sim row's actor");
            let answer = self.rt.block_on(handle.submit_working(intent));
            // `taji` declares no `stadium`, so the outcome is read by its name.
            format!("{answer:?}")
        }

        fn held(state: &TradingState, key: &Key) -> BTreeMap<Holder, String> {
            (state.bridge.as_ref().expect("a root").root).held(&key.seat())
        }

        fn holds_file(&self) -> std::path::PathBuf {
            self.path().join("halt").join("holds.json")
        }
    }

    pub(crate) fn minted(state: &Path) -> UnlockedVault {
        VaultHandle::open(state)
            .and_then(|handle| handle.unlock(&SecretBytes::from_slice(PASSWORD)))
            .expect("a vault minted for the test")
    }

    pub(crate) fn plugin() -> Plugin {
        Plugin {
            digest: "a".repeat(64),
            version: "1.0.0".into(),
            publisher: "Acme".into(),
            off: false,
            down: false,
        }
    }

    fn current() -> Current {
        Arc::new(|id| (id == "echo").then(plugin))
    }

    /// `echo`'s row `name` on `account`, buying SPY; `Side::Live` marks it
    /// live for the test alone (S-h), on the sim.
    /// The symbol the seat named `seat` buys and its row limits.
    pub(crate) fn symbol(seat: &str) -> &'static str {
        if seat.ends_with("gone") { "QQQ" } else { "SPY" }
    }

    pub(crate) fn row(account: &str, name: &str, side: Side) -> Row {
        let plugin = plugin();
        Row {
            key: String::new(),
            desk: "desk".into(),
            plugin: "echo".into(),
            plugin_digest: plugin.digest,
            plugin_version: plugin.version,
            name: name.into(),
            account: account.into(),
            side,
            by_hand: side == Side::Live,
            runner: Runner::Process,
            gate: SourceConfig {
                kill: false,
                expires: Some(taji_types::clock::now() + jiff::SignedDuration::from_hours(24)),
                max_intents_per_minute: 30,
                notional_cap: Decimal::new(1_000, 0),
                allow: vec![format!("{account}/Equity")],
                position_limits: [(format!("{account}/{}", symbol(name)), Decimal::TEN)].into(),
                capped_only: true,
                hours: None,
                max_contracts: Decimal::ONE,
                max_future_contracts: Decimal::ONE,
                max_ref_price_age_ms: 60_000,
            },
            capital_usd: Decimal::new(500, 0),
            reads: vec![DataProduct::Bars],
            orders: Declared {
                classes: [InstrumentClass::Equity].into(),
                kinds: [OrderWord::Limit].into(),
                reprice: true,
            },
            program_digest: None,
            params_digest: String::new(),
            armed_at: taji_types::clock::now(),
            mac: String::new(),
        }
    }

    /// Past the gate: accepted, or refused by the sim alone, which rests no
    /// equity order without a quote stream.
    fn placed(answer: &str) -> bool {
        answer.starts_with("Ok(Accepted") || answer.starts_with("Ok(Rejected(VenueRefused")
    }

    fn rowless(answer: &str) -> bool {
        answer.contains("NotAllowlisted")
    }

    fn halted(answer: &str) -> bool {
        answer.contains("Halted")
    }

    /// A hold the vault's index signed is held again by the next build after
    /// `holds.json` is deleted.
    #[test]
    fn a_deleted_holds_file_lifts_no_signed_hold() {
        let desk = Desk::new();
        let key = desk.armed("buyer", Side::Sim);
        let mut index = Index::read(&desk.vault).expect("an index");
        assert!(index.hold(&key.source(), Holder::Person, "stop"));
        index.write(&desk.vault).expect("signed");
        let (mut state, rx) = desk.seated(desk.strategies(&desk.vault));
        let stop = BTreeMap::from([(Holder::Person, "stop".to_string())]);
        assert_eq!(Desk::held(&state, &key), stop);

        std::fs::remove_file(desk.holds_file()).expect("holds.json was there");
        desk.rebuilt(&mut state, &rx);
        assert_eq!(Desk::held(&state, &key), stop);
        let answer = desk.buys(&state, &key);
        assert!(halted(&answer), "{answer}");
    }

    /// `holds.json` put back as it was before a signed hold lifts it at no build.
    #[test]
    fn a_restored_holds_file_lifts_no_hold() {
        let desk = Desk::new();
        let key = desk.armed("buyer", Side::Sim);
        let (mut state, rx) = desk.seated(desk.strategies(&desk.vault));
        let answer = desk.buys(&state, &key);
        assert!(placed(&answer), "{answer}");
        let before = std::fs::read(desk.holds_file()).unwrap_or_else(|_| b"{}".to_vec());

        let mut index = Index::read(&desk.vault).expect("an index");
        assert!(index.hold(&key.source(), Holder::Agent, "stop"));
        index.write(&desk.vault).expect("signed");
        let applied = state.strategies_changed_over(Some(&desk.vault), desk.tokio());
        desk.done(applied);
        let stop = BTreeMap::from([(Holder::Agent, "stop".to_string())]);
        assert_eq!(Desk::held(&state, &key), stop);

        std::fs::write(desk.holds_file(), before).expect("put back");
        desk.rebuilt(&mut state, &rx);
        assert_eq!(Desk::held(&state, &key), stop);
        let answer = desk.buys(&state, &key);
        assert!(halted(&answer), "{answer}");
    }

    /// A live row of a plugin opted in to trade live loads held
    /// `vault_locked` under a locked vault, and the unlock verifies it and
    /// lifts that hold; no row on a live account is in force yet (O7), so it
    /// places nothing still.
    #[test]
    fn a_held_live_row_is_verified_at_unlock() {
        let desk = Desk::new();
        let key = desk.armed("buyer", Side::Live);
        let mut index = Index::read(&desk.vault).expect("an index");
        let grant = crate::strategies::registry::LiveGrant {
            publisher: plugin().publisher,
            sha256: plugin().digest,
            granted_at: taji_types::clock::now(),
        };
        index.live.insert(key.plugin().to_string(), grant);
        index.write(&desk.vault).expect("granted");
        desk.vault.lock();
        let (mut state, _rx) = desk.seated(desk.strategies(&desk.vault));
        let locked = BTreeMap::from([(Holder::Kernel, words(KernelWhy::VaultLocked).to_string())]);
        assert_eq!(Desk::held(&state, &key), locked);

        let applied = state.unlocked_at(desk.path(), Arc::new(minted(desk.path())), desk.tokio());
        desk.done(applied);
        assert_eq!(Desk::held(&state, &key), BTreeMap::new());
        assert_eq!(state.strategies.kernel(), [(key.seat(), None)]);
        let answer = desk.buys(&state, &key);
        assert!(rowless(&answer), "{answer}");
    }

    /// An arm puts its row in force on the seated root: no rebuild.
    #[test]
    fn an_arm_changes_rows_without_a_root_rebuild() {
        let desk = Desk::new();
        let (mut state, _rx) = desk.seated(desk.strategies(&desk.vault));
        let root = state.bridge.as_ref().expect("a root").root.clone();
        let reboots = state.held.len();
        let key = Key::new("desk", "echo", "buyer").expect("a valid key");
        let answer = desk.buys(&state, &key);
        assert!(rowless(&answer), "{answer}");

        desk.armed("buyer", Side::Sim);
        let applied = state.strategies_changed_over(Some(&desk.vault), desk.tokio());
        desk.done(applied);
        let answer = desk.buys(&state, &key);
        assert!(placed(&answer), "{answer}");
        let now = state.bridge.as_ref().expect("a root").root.clone();
        assert!(Arc::ptr_eq(&root, &now), "the same root");
        assert_eq!(state.held.len(), reboots, "no reboot");
    }

    /// Resume under a locked vault lifts nothing: the row stays held
    /// `vault_locked`, and its `crashed` waits for a resume under the open
    /// vault, which puts it back in force.
    #[test]
    fn resume_of_a_crashed_row_keeps_a_vault_locked_hold() {
        let desk = Desk::new();
        let key = desk.armed("buyer", Side::Sim);
        let mut index = Index::read(&desk.vault).expect("an index");
        let entry = index.rows.get_mut(&key.source()).expect("its entry");
        entry.kernel.insert(KernelWhy::Crashed);
        index.write(&desk.vault).expect("written");
        desk.vault.lock();
        let (mut state, _rx) = desk.seated(desk.strategies(&desk.vault));
        let kernel = |why| BTreeMap::from([(Holder::Kernel, words(why).to_string())]);
        assert_eq!(Desk::held(&state, &key), kernel(KernelWhy::VaultLocked));

        let (status, resumed) = state.resumed(&desk.vault, &key, desk.tokio());
        assert_eq!(
            (status, &resumed["error"]),
            (409, &serde_json::json!("locked"))
        );
        assert_eq!(Desk::held(&state, &key), kernel(KernelWhy::VaultLocked));

        let open = Arc::new(minted(desk.path()));
        let applied = state.unlocked_at(desk.path(), open.clone(), desk.tokio());
        desk.done(applied);
        assert_eq!(Desk::held(&state, &key), kernel(KernelWhy::Crashed));
        let answer = desk.buys(&state, &key);
        assert!(!placed(&answer), "{answer}");

        let (status, resumed) = state.resumed(&open, &key, desk.tokio());
        assert_eq!(status, 200, "{resumed}");
        assert_eq!(resumed["lifted"], serde_json::json!(["crashed"]));
        assert_eq!(resumed["state"], "armed");
        assert_eq!(Desk::held(&state, &key), BTreeMap::new());
        let answer = desk.buys(&state, &key);
        assert!(placed(&answer), "{answer}");
    }

    /// A row disarmed in the registry leaves the seated root, and the next
    /// build puts it in force no more; the row kept stays in force.
    #[test]
    fn a_row_removed_by_set_rows_stays_removed_across_a_rebuild() {
        let desk = Desk::new();
        let kept = desk.armed("kept", Side::Sim);
        let gone = desk.armed("gone", Side::Sim);
        let (mut state, rx) = desk.seated(desk.strategies(&desk.vault));
        for key in [&kept, &gone] {
            let answer = desk.buys(&state, key);
            assert!(placed(&answer), "{answer}");
        }

        registry::disarm(desk.path(), &desk.vault, &gone, None).expect("disarmed");
        let applied = state.strategies_changed_over(Some(&desk.vault), desk.tokio());
        desk.done(applied);
        let answer = desk.buys(&state, &gone);
        assert!(rowless(&answer), "{answer}");

        desk.rebuilt(&mut state, &rx);
        let answer = desk.buys(&state, &gone);
        assert!(rowless(&answer), "{answer}");
        let answer = desk.buys(&state, &kept);
        assert!(placed(&answer), "{answer}");
    }
}
