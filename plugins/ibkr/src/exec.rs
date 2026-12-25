//! Equity, option and future orders on one IB account: every shape Taji has
//! a word for, groups and combos included. Each carries its key as `order_ref`, which IB keeps for the
//! order's life and echoes on every list and execution, so it is the
//! snapshot's `order_id`. A lone order's key is the intent id; a group's
//! members are the intent id (a bracket's or OTO's entry) and
//! `<intent id>:tp`/`:sl`, read together under the intent id. The native id is
//! IB's perm id, global and permanent, which the journal keeps (`OrderAcked`,
//! else `NativeIdLearned`); IB's order id is unique per client id only and a
//! completed order lists it as -1, so it stays in `Tracked`.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use ibapi::contracts::{Contract, HasLegs, LegAction, SecurityType, SpreadBuilder, TagValue};
use ibapi::orders::TimeInForce as IbTimeInForce;
use ibapi::orders::conditions::TriggerMethod;
use ibapi::orders::conditions::{
    ExecutionCondition, MarginCondition, PercentChangeCondition, VolumeCondition,
};
use ibapi::orders::{
    Action, AdjustableTrailingUnit, CommissionAndFeesReport, DeltaNeutralHedge,
    Execution as IbExecution, ExecutionData, ExecutionSide, Executions,
    ExerciseAction as IbExercise, OcaType, Order, OrderCondition, OrderData, OrderOpenClose,
    OrderStatusKind, OrderType, OrderUpdate, Orders, PlaceOrder, PriceCondition,
    ReferencePriceType, TimeCondition, VolatilityType,
};
use rust_decimal::Decimal;
use rust_decimal::prelude::{FromPrimitive, ToPrimitive};
use taji_plugin::vendor::brokerage::InstrumentClass;
use taji_plugin::vendor::brokerage::capabilities::{
    AssetCapability, CapabilityMatrix, DirectionScope, EquitySession, NativeBracket, OrderCoverage,
    ProtectionCapability, ProtectionMatrix, ProtectiveScope, RestingProtective, SessionSet,
    StructureScope, Tri,
};
use taji_plugin::vendor::brokerage::execution::{
    Asked, Execution, InstrumentPosition, LegRole, LegState, OrderSnapshot,
};
use taji_plugin::vendor::brokerage::intent::{
    Adjust, AdjustTo, Algo, AlgoPriority, ConstraintWord, Constraints, Exec, GoodTill, Instrument,
    Join, NetPrice, OcaMode, Offset, OrderIntent, OrderKind, OrderWord, Peg, PositionIntentEffect,
    Predicate, RiskAversion, Rule, Scale, Side, SliceOrder, Stop, Tif, TifWord, Trail, Trigger,
    TwapPricing, VolPer, VolReference,
};
use taji_plugin::vendor::brokerage::order::Leg;
use taji_plugin::vendor::brokerage::{
    BrokerageError, ExecutionOps, ExerciseAction, ExerciseRequest, OrderPreview, ReplaceAck,
    ReplaceRequest, Subject,
};
use tokio::sync::{broadcast, mpsc};

use crate::contract::{
    Resolver, as_quoted, details_by_conid, future_option_spelling, ib_symbol, occ_of, spell,
    taji_symbol, untyped,
};
use crate::{IbkrError, OrderEvent, Tws};
use ibapi::subscriptions::SubscriptionItem;

pub const BROKER_ID: &str = "ibkr";

fn equity(symbol: &str) -> Subject {
    Subject::Instrument(Instrument::Equity {
        symbol: symbol.to_string(),
    })
}

/// A row another API client (or TWS itself) placed: its permanent id, since
/// its order id may equal one of ours.
const FOREIGN: &str = "perm:";

/// `Asked.fixed` of a foreign row: IB lets only the placing client modify.
const FOREIGN_FIXED: &str = "ibkr: only the API client that placed an order may modify it, and Taji does not connect as client 0";

/// The key an exercise's order id leads to: it is no order of ours and never
/// another client's.
const EXERCISE: &str = "exercise:";

/// How long an exercise waits for IB's first frame.
const EXERCISE_WAIT: std::time::Duration = std::time::Duration::from_secs(10);

type Fut<'a, T> = Pin<Box<dyn Future<Output = Result<T, BrokerageError>> + Send + 'a>>;

/// Everything one place, cancel or replace asks of TWS: stadium stops waiting on a venue call at
/// `VENUE_CALL_WAIT` and books it unconfirmed, which this answers sooner.
const CALL_BUDGET: std::time::Duration = std::time::Duration::from_secs(8);
const _: () =
    assert!(CALL_BUDGET.as_millis() < taji_plugin::vendor::brokerage::VENUE_CALL_WAIT.as_millis());

/// [`within_call`] on a send: an error before `sent` is set reached nothing.
async fn within_send<T>(
    what: &str,
    sent: &AtomicBool,
    call: impl Future<Output = Result<T, BrokerageError>>,
) -> Result<T, BrokerageError> {
    within_call(what, call).await.map_err(|e| {
        if sent.load(Ordering::Relaxed) {
            e
        } else {
            e.before_send()
        }
    })
}

/// `call` under [`CALL_BUDGET`]; past it a send may be at IB, so reconcile
/// settles it.
async fn within_call<T>(
    what: &str,
    call: impl Future<Output = Result<T, BrokerageError>>,
) -> Result<T, BrokerageError> {
    tokio::time::timeout(CALL_BUDGET, call)
        .await
        .unwrap_or_else(|_| {
            Err(BrokerageError::AckedUnconfirmed(format!(
                "ibkr {what} did not finish in {} s",
                CALL_BUDGET.as_secs()
            )))
        })
}

/// One of our orders as the stream and the lists last described it.
#[derive(Debug, Clone)]
struct Tracked {
    /// IB's order id under our client; 0 until a list or the stream names it.
    ib_id: i32,
    /// IB's permanent id; 0 until a list or our client's status names it.
    perm_id: i64,
    asked: Asked,
    status: OrderStatusKind,
    filled: f64,
    executions: Vec<Execution>,
    /// The order as last sent, or as a list read it back: what a replace
    /// re-sends, on the contract (and so the route) it went to.
    sent: Order,
    contract: Contract,
    /// IB's own words on an order it refused, or an error it spoke of one it
    /// never acknowledged.
    why: Option<String>,
    /// When IB first spoke an error of the order before acking it.
    spoke_at: Option<tokio::time::Instant>,
    /// When IB first acked it, and whether it ever spoke an error of it.
    acked_at: Option<tokio::time::Instant>,
    erred: bool,
    /// An unfilled cancel is not settled before this: IB may speak its
    /// refusal just after.
    hold: Option<tokio::time::Instant>,
    /// While a replace is in flight: the status before it, and IB's words
    /// once it refused the modify.
    replacing: Option<(OrderStatusKind, Option<String>)>,
    /// The order as a replace in flight re-sent it, until IB lists it working
    /// at the new prices.
    unechoed: Option<Order>,
    /// The last modify's send and the order as it was before it.
    modified: Option<(tokio::time::Instant, Order)>,
    /// `Inactive` off a refusal notice alone, never IB's own status: a later
    /// one naming it working stands.
    inferred: bool,
    /// A combo's own executions by execution id stem, its shares: they count
    /// its fill and carry no commission.
    combo_fills: HashMap<String, f64>,
    /// A combo's leg executions by execution id: the leg's conid, OCC and side.
    legs: HashMap<String, (i32, String, Side)>,
    /// A future spread's leg conids, each as its intent spells it: its fills
    /// key as its working legs do (`MNQZ6`, where IB's reads `MNQZ26`).
    leg_names: HashMap<i32, String>,
}

/// How long a place waits for IB's first word on the order: a refusal comes
/// back as a notice within it, so it answers the place in IB's words.
const ANSWER_WAIT: std::time::Duration = std::time::Duration::from_secs(2);

/// A refusal this soon after a modify is the modify's, though it came after
/// [`ANSWER_WAIT`] on a slow Gateway or link.
const MODIFY_WINDOW: std::time::Duration = std::time::Duration::from_secs(30);

/// How long a fill waits for its commission: IB reports one just after the
/// execution. Past it the fill is booked with no fee stated.
const FEE_WAIT: std::time::Duration = std::time::Duration::from_secs(60);

/// Who "ours" is: an order our client placed on our account.
#[derive(Debug, Clone)]
struct Me {
    client: i32,
    account: String,
}

/// Our orders by `order_ref` (a group's by each member's key), the ids that
/// lead to them (an exercise's under [`EXERCISE`]), each execution's
/// commission once IB reported it (`None`: it stated none, or [`FEE_WAIT`]
/// passed), when each still `unpaid` was first read, each future option's Taji
/// spelling by conid, off an intent or IB's details, and each held future's
/// price magnifier.
#[derive(Debug, Default)]
struct Book {
    orders: HashMap<String, Tracked>,
    refs: HashMap<i32, String>,
    fees: HashMap<String, Option<Decimal>>,
    unpaid: HashMap<String, tokio::time::Instant>,
    spelled: HashMap<i32, String>,
    magnifiers: HashMap<i32, i32>,
    /// The broker's answer wait: how long an unfilled cancel is held.
    wait: std::time::Duration,
}

pub struct IbkrBroker {
    tws: Arc<dyn Tws>,
    resolver: Resolver,
    me: Me,
    book: Arc<Mutex<Book>>,
    /// Why the Gateway is not serving right now, off its notices; `None` while
    /// it is.
    gateway: Arc<Mutex<Option<String>>>,
    answer_wait: std::time::Duration,
    wake: broadcast::Sender<()>,
    /// The order feed and the notice watch, which end with the broker: their
    /// streams hang off the process-wide session, so left running each would
    /// fold, and resync on every lag, for a broker nothing holds.
    tasks: [tokio::task::AbortHandle; 2],
}

impl Drop for IbkrBroker {
    fn drop(&mut self) {
        for task in &self.tasks {
            task.abort();
        }
    }
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

impl IbkrBroker {
    /// A broker on `account`, listening to the client's order and notice
    /// streams for as long as it lives.
    ///
    /// # Errors
    /// Either stream would not open.
    pub async fn start(tws: Arc<dyn Tws>, account: String) -> Result<Self, IbkrError> {
        let book = Arc::new(Mutex::new(Book {
            wait: ANSWER_WAIT,
            ..Book::default()
        }));
        let notices = tws.notice_stream()?;
        let gateway = Arc::new(Mutex::new(link_reason(tws.as_ref())));
        let me = Me {
            client: tws.client_id(),
            account,
        };
        let (wake, _) = broadcast::channel(64);
        let tasks = [
            tokio::spawn(feed(
                tws.order_updates().await?,
                Arc::clone(&tws),
                me.clone(),
                Arc::clone(&book),
                wake.clone(),
            ))
            .abort_handle(),
            tokio::spawn(watch(
                notices,
                Arc::clone(&tws),
                me.clone(),
                Arc::clone(&book),
                Arc::clone(&gateway),
                wake.clone(),
            ))
            .abort_handle(),
        ];
        Ok(Self {
            resolver: Resolver::new(tws.clone()),
            tws,
            me,
            book,
            gateway,
            answer_wait: ANSWER_WAIT,
            wake,
            tasks,
        })
    }

    /// A place answers at once, as it did before IB's first word: a fake
    /// never speaks one.
    #[cfg(any(test, feature = "fake"))]
    #[must_use]
    pub fn at_once(mut self) -> Self {
        self.answer_wait = std::time::Duration::ZERO;
        lock(&self.book).wait = std::time::Duration::ZERO;
        self
    }

    #[must_use]
    pub fn gateway_reason(&self) -> Arc<Mutex<Option<String>>> {
        Arc::clone(&self.gateway)
    }

    /// One `()` per order-stream event the book folds, one after each re-list
    /// (a lagged or reopened stream, a reconnect) and one on a 1101/1102 restore.
    #[must_use]
    pub fn wakes(&self) -> broadcast::Receiver<()> {
        self.wake.subscribe()
    }

    /// Keeps the arm's Gateway session warm with a free `reqCurrentTime`.
    pub async fn warm(&self) {
        if let Err(e) = self.tws.server_time().await {
            log::debug!("ibkr: warm: {e}");
        }
    }

    /// Refused unsent while the Gateway has lost IB (1100): it keeps what it
    /// is sent and releases it once IB is back, at a price nobody saw.
    fn serving(&self) -> Result<(), BrokerageError> {
        lock(&self.gateway)
            .clone()
            .map_or(Ok(()), |why| Err(BrokerageError::NotSent(why)))
    }

    /// A group's members go in one batch under the lock, each child naming the
    /// entry as its parent, so no other order takes an id between them. `sent`
    /// is set as the batch goes.
    async fn place(
        &self,
        intent: &OrderIntent,
        sent: &AtomicBool,
    ) -> Result<OrderSnapshot, BrokerageError> {
        self.serving()?;
        let orders = orders_of(intent, &self.resolver).await?;
        let key = intent.intent_id.to_string();
        let _one = self.tws.placing().lock().await;
        let mut batch: Vec<(i32, Contract, Order)> = Vec::with_capacity(orders.len());
        let mut keys = Vec::with_capacity(orders.len());
        for (member, contract, mut order) in orders {
            let id = self.tws.next_order_id().await?;
            if member != key && batch.first().is_some_and(|(_, _, o)| o.order_ref == key) {
                order.parent_id = batch[0].0;
            }
            order.account.clone_from(&self.me.account);
            batch.push((id, contract, order));
            keys.push(member);
        }
        // Tracked once every id is in hand: a refused id leaves no member
        // tracked that was never sent.
        {
            let mut book = lock(&self.book);
            for (member, (id, contract, order)) in keys.iter().zip(&batch) {
                if intent.kind.class() == InstrumentClass::FutureOption {
                    book.spelled
                        .insert(contract.contract_id, intent.kind.instrument().id());
                }
                book.track(
                    member,
                    Tracked {
                        ib_id: *id,
                        perm_id: 0,
                        asked: asked_of(&asked_symbol(intent, contract), contract, order),
                        status: OrderStatusKind::PendingSubmit,
                        filled: 0.0,
                        executions: Vec::new(),
                        sent: order.clone(),
                        contract: contract.clone(),
                        why: None,
                        spoke_at: None,
                        acked_at: None,
                        erred: false,
                        hold: None,
                        replacing: None,
                        unechoed: None,
                        modified: None,
                        inferred: false,
                        combo_fills: HashMap::new(),
                        legs: HashMap::new(),
                        leg_names: match (&intent.kind, intent.kind.class()) {
                            (OrderKind::Spread { legs, .. }, InstrumentClass::Future) => contract
                                .combo_legs
                                .iter()
                                .zip(legs)
                                .map(|(combo, leg)| (combo.contract_id, leg.instrument.id()))
                                .collect(),
                            _ => HashMap::new(),
                        },
                    },
                );
            }
        }
        let members: Vec<(String, i32)> = batch
            .iter()
            .map(|(id, _, o)| (o.order_ref.clone(), *id))
            .collect();
        sent.store(true, Ordering::Relaxed);
        if let Err((written, e)) = self.tws.place_orders(batch).await {
            {
                let mut book = lock(&self.book);
                for (member, id) in &members {
                    book.forget(member, *id);
                }
            }
            if written == 0 {
                return Err(sent_err(e));
            }
            // Its first members are at the venue: each is cancelled, best
            // effort, so none rests untracked.
            for (_, id) in &members {
                if let Err(why) = self.tws.cancel_order(*id).await {
                    log::warn!("ibkr: cancelling {id} of a failed group: {why}");
                }
            }
            return Err(BrokerageError::AckedUnconfirmed(e.to_string()));
        }
        drop(_one);
        if let Some(why) = self.refused(&key).await {
            // A group's other members go with a refused one. Once one was
            // acked (it may have filled), the group is the refresh pass's to follow.
            let (working, acked) = {
                let book = lock(&self.book);
                let group = book.members(&key);
                let working: Vec<i32> = group
                    .iter()
                    .filter(|(_, t)| !t.status.is_terminal())
                    .map(|(_, t)| t.ib_id)
                    .collect();
                let acked = group
                    .iter()
                    .any(|(_, t)| t.filled > 0.0 || !(t.status.is_terminal() || unacked(t)));
                (working, acked)
            };
            for id in &working {
                if let Err(e) = self.tws.cancel_order(*id).await {
                    log::warn!("ibkr: cancelling {id} of a refused group: {e}");
                }
            }
            if !acked {
                let why = format!("ibkr: {why}");
                // A member IB has not spoken of may work until its cancel lands.
                return Err(if working.is_empty() {
                    BrokerageError::OrderRejected(why)
                } else {
                    BrokerageError::AckedUnconfirmed(why)
                });
            }
        }
        lock(&self.book)
            .view(&key)
            .ok_or_else(|| BrokerageError::NotFound(format!("ibkr order {key}")))
    }

    /// IB's words when it refused `key`'s order (a member of its group),
    /// waiting [`ANSWER_WAIT`] until IB has answered every member and named
    /// each live one's perm id, so a refusal is judged with the others' acks
    /// in and the ack carries the native id. An error on a member still
    /// unacked then is a refusal once neither list holds it.
    async fn refused(&self, key: &str) -> Option<String> {
        let deadline = tokio::time::Instant::now() + self.answer_wait;
        let why = |book: &Book| {
            book.members(key)
                .iter()
                .find(|(_, t)| matches!(t.status, OrderStatusKind::Inactive))
                .and_then(|(_, t)| t.why.clone())
        };
        while tokio::time::Instant::now() < deadline {
            let heard = {
                let book = lock(&self.book);
                book.members(key)
                    .iter()
                    .all(|(_, t)| !unacked(t) && (t.perm_id != 0 || t.status.is_terminal()))
            };
            if heard {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(25)).await;
        }
        let spoke: Vec<String> = {
            let book = lock(&self.book);
            book.members(key)
                .iter()
                .filter(|(_, t)| unacked(t) && t.why.is_some())
                .map(|(k, _)| (*k).to_string())
                .collect()
        };
        if !spoke.is_empty()
            && let Err(e) = resync(self.tws.as_ref(), &self.me, &self.book, &spoke).await
        {
            log::warn!("ibkr: the lists would not read after an error on {key}: {e}");
        }
        let book = lock(&self.book);
        why(&book)
    }

    /// Reads the venue's open, completed and execution lists into the book,
    /// answering the order rows it read (ours and every other client's).
    async fn resync(&self) -> Result<Vec<OrderSnapshot>, BrokerageError> {
        let spoke = lock(&self.book).spoke(self.answer_wait);
        resync(self.tws.as_ref(), &self.me, &self.book, &spoke).await
    }

    /// The book's copy when IB is done with it and its fills have landed,
    /// else what a fresh read of the lists says.
    async fn status(&self, order_id: &str) -> Result<OrderSnapshot, BrokerageError> {
        if !order_id.starts_with(FOREIGN) {
            let book = lock(&self.book);
            let members = book.members(order_id);
            if !members.is_empty() && members.iter().all(|(_, t)| settled(t, &book.fees)) {
                return Ok(book.view(order_id).expect("members held"));
            }
        }
        let rows = self.resync().await?;
        if let Some(row) = rows.into_iter().find(|o| o.order_id == order_id) {
            return Ok(row);
        }
        lock(&self.book)
            .view(order_id)
            .ok_or_else(|| BrokerageError::NotFound(format!("ibkr order {order_id}")))
    }

    async fn held(&self) -> Result<Vec<InstrumentPosition>, BrokerageError> {
        Ok(self
            .held_rows()
            .await?
            .into_iter()
            .map(|(p, _)| p)
            .collect())
    }

    /// Each held row beside its conid.
    async fn held_rows(&self) -> Result<Vec<(InstrumentPosition, i32)>, BrokerageError> {
        let rows = self.tws.positions().await?;
        if !rows.iter().any(|p| p.account == self.me.account) {
            listed_here(&*self.tws, &self.me).await?;
        }
        let mut held = Vec::new();
        for p in rows {
            if p.account != self.me.account
                || p.position == 0.0
                || !matches!(
                    p.contract.security_type,
                    Some(
                        SecurityType::Stock
                            | SecurityType::Option
                            | SecurityType::Future
                            | SecurityType::FuturesOption
                            | SecurityType::Crypto
                    )
                )
            {
                continue;
            }
            let per_unit = || {
                p.contract
                    .multiplier
                    .filter(|m| *m > 0.0)
                    .and_then(|m| Decimal::from_f64(p.average_cost / m))
            };
            let dollar_quoted = match &p.contract.security_type {
                Some(kind @ (SecurityType::Future | SecurityType::FuturesOption)) => {
                    self.dollar_quoted(p.contract.contract_id, kind.clone())
                        .await
                }
                _ => true,
            };
            let (instrument_id, avg_entry_price) = match occ_of(&p.contract) {
                // IB's cost is per contract; the book's basis is per share.
                Some(occ) => (occ, per_unit()),
                // IB's `averageCost` on a future or its option is price × multiplier.
                None if p.contract.security_type == Some(SecurityType::FuturesOption) => (
                    self.fop_spelling(&p.contract).await,
                    per_unit().filter(|_| dollar_quoted),
                ),
                None if p.contract.security_type == Some(SecurityType::Future) => {
                    (spell(&p.contract), per_unit().filter(|_| dollar_quoted))
                }
                // A cost off USD would read as dollars.
                None => (
                    taji_symbol(&p.contract),
                    (p.contract.currency.as_str() == "USD")
                        .then(|| Decimal::from_f64(p.average_cost))
                        .flatten(),
                ),
            };
            held.push((
                InstrumentPosition {
                    instrument_id,
                    side_quantity: decimal(p.position),
                    avg_entry_price,
                    current_price: None,
                },
                p.contract.contract_id,
            ));
        }
        Ok(held)
    }

    /// Whether a contract is quoted in dollars, by its details' price magnifier
    /// (kept): 100 is a cent quote (ZC), and IB does not say which of the two
    /// its average cost is in. One whose details do not read is not known to be.
    async fn dollar_quoted(&self, conid: i32, kind: SecurityType) -> bool {
        if let Some(magnifier) = lock(&self.book).magnifiers.get(&conid) {
            return *magnifier <= 1;
        }
        match details_by_conid(&*self.tws, conid, kind).await {
            Ok(row) => {
                lock(&self.book)
                    .magnifiers
                    .insert(conid, row.price_magnifier);
                row.price_magnifier <= 1
            }
            Err(e) => {
                log::warn!("ibkr: conid {conid} has no basis, its details unread: {e}");
                false
            }
        }
    }

    /// A future option's spelling: the book's, else off IB's details (kept),
    /// else, where IB does not answer, off its own symbols.
    async fn fop_spelling(&self, contract: &Contract) -> String {
        if let Some(known) = lock(&self.book).spelled.get(&contract.contract_id) {
            return known.clone();
        }
        match future_option_spelling(&*self.tws, contract).await {
            Ok(spelled) => {
                lock(&self.book)
                    .spelled
                    .insert(contract.contract_id, spelled.clone());
                spelled
            }
            Err(e) => {
                log::warn!(
                    "ibkr: {} spelled off its symbols: {e}",
                    contract.local_symbol
                );
                spell(contract)
            }
        }
    }

    /// Cancels one of ours through our client. Another client's order is
    /// refused: IB would read our client's bare id as our own order.
    async fn cancel(&self, order_id: &str) -> Result<(), BrokerageError> {
        if order_id.starts_with(FOREIGN) {
            return Err(BrokerageError::Unsupported(format!(
                "{order_id} was placed by another API client or TWS; cancel it there"
            )));
        }
        // A group cancels every member IB is not done with, each by name: an
        // OCA member's cancel leaves its sibling working, and a filled entry's
        // children rest on.
        let known = |book: &Book| {
            book.members(order_id)
                .iter()
                .map(|(_, t)| (t.ib_id, t.status.is_terminal()))
                .collect::<Vec<_>>()
        };
        let mut held = known(&lock(&self.book));
        if held.is_empty() || held.iter().any(|(id, _)| *id <= 0) {
            self.resync().await?;
            held = known(&lock(&self.book));
        }
        match held.as_slice() {
            [] | [(..=0, _)] => Err(BrokerageError::NotFound(format!("ibkr order {order_id}"))),
            [(id, _)] => Ok(self.tws.cancel_order(*id).await?),
            members => {
                // Every working member is tried; the first refusal answers.
                let mut first = None;
                for (id, done) in members {
                    if !done
                        && *id > 0
                        && let Err(e) = self.tws.cancel_order(*id).await
                    {
                        first.get_or_insert(e);
                    }
                }
                first.map_or(Ok(()), |e| Err(e.into()))
            }
        }
    }

    /// Re-sends the order on its own id with the new price: IB modifies an
    /// order in place when its id is sent again. `leg` names a group's `:tp`
    /// or `:sl` member; `sent` is set as it goes.
    async fn replace(
        &self,
        order_id: &str,
        req: &ReplaceRequest,
        sent: &AtomicBool,
    ) -> Result<ReplaceAck, BrokerageError> {
        if order_id.starts_with(FOREIGN) {
            return Err(BrokerageError::Provider(format!(
                "{order_id} was placed by another API client or TWS; it is not ours to replace"
            )));
        }
        self.serving()?;
        let root = group_of(order_id).unwrap_or(order_id);
        let key = match req.leg {
            None => order_id.to_string(),
            Some(Leg::Take) => format!("{root}:tp"),
            Some(Leg::Stop) => format!("{root}:sl"),
        };
        let held = |book: &Book| book.orders.get(&key).filter(|t| t.ib_id > 0).cloned();
        let mut t = held(&lock(&self.book));
        if t.is_none() {
            self.resync().await?;
            t = held(&lock(&self.book));
        }
        let Some(t) = t else {
            // An OCO holds no member under its own id.
            return Err(if lock(&self.book).members(&key).is_empty() {
                BrokerageError::NotFound(format!("ibkr order {key}"))
            } else {
                BrokerageError::Provider(format!(
                    "ibkr order {key} is a group; name its leg, tp or sl"
                ))
            });
        };
        if t.status.is_terminal() {
            return Err(BrokerageError::Provider(format!(
                "ibkr order {key} is {}; nothing works to replace",
                t.status.as_str()
            )));
        }
        let mut order = t.sent.clone();
        if order.tif == IbTimeInForce::Auction {
            return Err(unsent("a replace of an auction"));
        }
        if let Some(px) = req.limit_price {
            if order.limit_price.is_none() {
                return Err(unsent(&format!(
                    "a limit price on {}",
                    type_code(&order.order_type)
                )));
            }
            order.limit_price = px.to_f64();
        }
        if let Some(px) = req.stop_price {
            match type_code(&order.order_type) {
                // A touched order's trigger rides in `aux_price`.
                "STP" | "STP LMT" | "MIT" | "LIT" => order.aux_price = px.to_f64(),
                // IB refuses it alone (10067), and a replace carries no
                // trailing amount.
                "TRAIL" => {
                    return Err(unsent("a stop price on TRAIL without its trailing amount"));
                }
                "TRAIL LIMIT" => order.trail_stop_price = px.to_f64(),
                other => return Err(unsent(&format!("a stop price on {other}"))),
            }
        }
        // A bracket's entry and first child went untransmitted.
        order.transmit = true;
        if let Some(t) = lock(&self.book).orders.get_mut(&key) {
            t.replacing = Some((t.status.clone(), None));
            t.unechoed = Some(order.clone());
            t.modified = Some((tokio::time::Instant::now(), t.sent.clone()));
        }
        sent.store(true, Ordering::Relaxed);
        let answer = self
            .tws
            .place_order(t.ib_id, t.contract.clone(), order.clone())
            .await;
        let refused = |book: &Book| {
            book.orders
                .get(&key)
                .and_then(|t| t.replacing.as_ref())
                .and_then(|(_, words)| words.clone())
        };
        if answer.is_ok() {
            // IB refuses a modify with a notice on the order, never an answer,
            // and shows one it took by listing the order at the new prices.
            let answered = |book: &Book| {
                refused(book).is_some()
                    || book.orders.get(&key).is_none_or(|t| t.unechoed.is_none())
            };
            let deadline = tokio::time::Instant::now() + self.answer_wait;
            while tokio::time::Instant::now() < deadline && !answered(&lock(&self.book)) {
                tokio::time::sleep(std::time::Duration::from_millis(25)).await;
            }
        }
        let mut book = lock(&self.book);
        let why = refused(&book);
        let Book { orders, fees, .. } = &mut *book;
        let t = orders.get_mut(&key).expect("held above");
        t.replacing = None;
        t.unechoed = None;
        answer.map_err(sent_err)?;
        if let Some(why) = why {
            return Err(BrokerageError::OrderRejected(format!("ibkr: {why}")));
        }
        t.asked = asked_of(&t.asked.symbol, &t.contract, &order);
        t.sent = order;
        Ok(ReplaceAck {
            replaced_order_id: key.clone(),
            new_order_id: key.clone(),
            new_ref: Some(key),
            state: state_word(t, fees),
        })
    }

    /// IB's what-if on the intent's first order standing alone: a group's
    /// entry (an OCO's take-profit) with no parent, transmitted.
    async fn preview(&self, intent: &OrderIntent) -> Result<OrderPreview, BrokerageError> {
        let orders = orders_of(intent, &self.resolver).await?;
        let (_, contract, first) = orders.into_iter().next().expect("every shape sends one");
        let order = Order {
            parent_id: 0,
            transmit: true,
            account: self.me.account.clone(),
            ..first
        };
        let id = {
            let _one = self.tws.placing().lock().await;
            self.tws.next_order_id().await?
        };
        let state = self.tws.what_if(id, contract, order).await?;
        Ok(OrderPreview {
            estimated_price: None,
            estimated_cost: None,
            // IB's "unset" is f64::MAX.
            commission: state
                .commission_and_fees
                .filter(|c| *c != f64::MAX)
                .and_then(Decimal::from_f64),
            warnings: Some(state.warning_text.clone())
                .filter(|w| !w.is_empty())
                .into_iter()
                .collect(),
            raw: serde_json::to_value(&state).unwrap_or_default(),
        })
    }

    /// IB's exercise, or lapse, of a held contract, `force` its override, the
    /// whole holding when no quantity is named. IB's first answer decides: an
    /// error notice or a cancelled or inactive order is its refusal, a live
    /// one is taken, a warning keeps waiting, a stream that breaks is
    /// unconfirmed, and nothing within [`EXERCISE_WAIT`] is an error, never a
    /// taken.
    async fn exercise(&self, req: &ExerciseRequest) -> Result<(), BrokerageError> {
        self.serving()?;
        if !taji_plugin::vendor::brokerage::data_request::is_occ(&req.contract)
            && InstrumentClass::of_symbol(&req.contract) != InstrumentClass::FutureOption
        {
            return Err(BrokerageError::OrderRejected(format!(
                "{:?} is neither an OCC contract symbol nor a future option (NQZ26 C30750)",
                req.contract
            )));
        }
        let fop = InstrumentClass::of_symbol(&req.contract) == InstrumentClass::FutureOption;
        let holding = if req.qty.is_none() || fop {
            self.held_rows()
                .await?
                .into_iter()
                .find(|(p, _)| p.instrument_id == req.contract)
        } else {
            None
        };
        let qty = match (req.qty, &holding) {
            (Some(qty), _) => qty,
            (None, Some((p, _))) => p.side_quantity,
            (None, None) => {
                return Err(BrokerageError::NotFound(format!(
                    "ibkr holds no {}",
                    req.contract
                )));
            }
        };
        let whole = (qty > Decimal::ZERO && qty.fract() == Decimal::ZERO)
            .then(|| qty.to_i32())
            .flatten()
            .ok_or_else(|| unsent(&format!("an exercise of {qty}")))?;
        // A held future option goes on its own conid: a weekly's spelling
        // names its future, which also lists the standard class.
        let contract = match holding.filter(|_| fop) {
            Some((_, conid)) => {
                let details =
                    details_by_conid(&*self.tws, conid, SecurityType::FuturesOption).await?;
                as_quoted(&details)
            }
            None => self.resolver.resolve(&untyped(&req.contract)?).await?,
        };
        let action = match req.action {
            ExerciseAction::Exercise => IbExercise::Exercise,
            ExerciseAction::DoNotExercise => IbExercise::Lapse,
        };
        let mut frames = {
            let _one = self.tws.placing().lock().await;
            self.tws
                .exercise_options(contract, action, whole, self.me.account.clone(), req.force)
                .await
                .map_err(sent_err)?
        };
        let deadline = tokio::time::Instant::now() + EXERCISE_WAIT;
        loop {
            match tokio::time::timeout_at(deadline, frames.recv()).await {
                Ok(Some(Ok(SubscriptionItem::Data(frame)))) => {
                    let (id, status) = match &frame {
                        PlaceOrder::OpenOrder(data) => {
                            (data.order.order_id, &data.order_state.status)
                        }
                        // The exercise's fills land on the order stream too.
                        PlaceOrder::ExecutionData(_) | PlaceOrder::CommissionAndFeesReport(_) => {
                            continue;
                        }
                        PlaceOrder::OrderStatus(s) => (s.order_id, &s.status),
                    };
                    if matches!(
                        status,
                        OrderStatusKind::Cancelled
                            | OrderStatusKind::ApiCancelled
                            | OrderStatusKind::Inactive
                    ) {
                        return Err(BrokerageError::OrderRejected(format!(
                            "ibkr: the exercise reads {status:?}"
                        )));
                    }
                    lock(&self.book)
                        .refs
                        .insert(id, format!("{EXERCISE}{}", req.contract));
                    return Ok(());
                }
                // A warning, an advisory or a connectivity notice refuses
                // nothing; IB's answer is still to come.
                Ok(Some(Ok(SubscriptionItem::Notice(n))))
                    if matches!(
                        n.category(),
                        ibapi::notices::NoticeCategory::Warning
                            | ibapi::notices::NoticeCategory::DataAdvisory
                            | ibapi::notices::NoticeCategory::SystemMessage
                    ) =>
                {
                    log::info!("ibkr exercise of {}: {n}", req.contract);
                }
                Ok(Some(Ok(SubscriptionItem::Notice(n)))) => {
                    return Err(BrokerageError::OrderRejected(format!("ibkr: {n}")));
                }
                // IB's own codes are positive; Taji's for a gap are not.
                Ok(Some(Err(e @ IbkrError::Notice { code: 1.., .. }))) => {
                    return Err(BrokerageError::OrderRejected(format!("ibkr: {e}")));
                }
                Ok(Some(Ok(SubscriptionItem::Gap(gap)))) => {
                    return Err(unanswered(&format!("{gap:?}")));
                }
                Ok(Some(Err(e))) => return Err(unanswered(&e.to_string())),
                Ok(None) | Err(_) => {
                    return Err(BrokerageError::Provider(
                        "ibkr: no answer to the exercise in 10 s; read the position".into(),
                    ));
                }
            }
        }
    }
}

/// An exercise sent whose answer was lost: IB may hold it.
fn unanswered(why: &str) -> BrokerageError {
    BrokerageError::AckedUnconfirmed(format!(
        "ibkr: the exercise's answer was lost ({why}); read the position before sending it again"
    ))
}

/// A place or re-send that failed: nothing left when ibapi or the message
/// budget refused it or the socket was down, else it may have reached IB.
fn sent_err(e: IbkrError) -> BrokerageError {
    match e {
        IbkrError::Unreachable(why) | IbkrError::Invalid(why) => BrokerageError::NotSent(why),
        held @ IbkrError::Budget(_) => held.into(),
        other => BrokerageError::AckedUnconfirmed(other.to_string()),
    }
}

/// An error where the Gateway's login lists other accounts than ours, so an
/// empty read is no empty book: a Gateway can be logged in again as another
/// user under a held session.
async fn listed_here(tws: &dyn Tws, me: &Me) -> Result<(), BrokerageError> {
    let accounts = tws.managed_accounts().await?;
    if accounts.is_empty() || accounts.contains(&me.account) {
        return Ok(());
    }
    Err(BrokerageError::Provider(
        "ibkr: the Gateway is logged in to other accounts than this one; log it in to this one"
            .into(),
    ))
}

/// A completed row keyed as ours is ours whatever client id it lists under.
/// Each of `spoke`, an order IB spoke an error of before these reads and never
/// acked, that neither list holds IB never took.
async fn resync(
    tws: &dyn Tws,
    me: &Me,
    shared: &Mutex<Book>,
    spoke: &[String],
) -> Result<Vec<OrderSnapshot>, BrokerageError> {
    let open = tws.all_open_orders().await?;
    let completed: Vec<Orders> = tws
        .completed_orders(true)
        .await?
        .into_iter()
        .map(|c| {
            Orders::OpenOrder(OrderData {
                contract: c.contract,
                order: c.order,
                order_state: c.order_state,
            })
        })
        .collect();
    let executions = tws.executions(None).await?;
    let here = |o: &Orders| matches!(o, Orders::OpenOrder(d) if d.order.account == me.account);
    if !open.iter().chain(&completed).any(here) {
        listed_here(tws, me).await?;
    }
    let mut foreign = Vec::new();
    let mut ours = Vec::new();
    // Each of our completed rows' completed day, where IB named one.
    let mut days = HashMap::new();
    let since = {
        let mut book = lock(shared);
        for (list, done) in [(open, false), (completed, true)] {
            for (data, status) in rows_of(list) {
                if data.order.account != me.account {
                    continue;
                }
                // A completed row's id may be another client's: it names none of ours.
                let id = if done { 0 } else { data.order.order_id.max(0) };
                if let Some(key) = book.listed(me, &data, status.as_ref(), done) {
                    if let Some(day) = day_of(&data.order_state.completed_time) {
                        days.insert(key.clone(), day);
                    }
                    ours.push(key);
                } else if !book.key_of(id).is_some_and(|k| k.starts_with(EXERCISE)) {
                    let mut t = tracked_of(&data, &book.spelled);
                    t.ib_id = id;
                    t.status = held(&t.sent, &t.status, t.why.is_some());
                    if let Some(s) = &status {
                        advance(&mut t, &s.status, s.filled, book.wait);
                    }
                    foreign.push(snapshot(
                        &format!("{FOREIGN}{}", data.order.perm_id),
                        &t,
                        &book.fees,
                    ));
                    let row = foreign.last_mut().expect("pushed");
                    row.ref_id = None;
                    if let Some(asked) = row.asked.as_mut() {
                        asked.fixed = Some(FOREIGN_FIXED.into());
                    }
                }
            }
        }
        let wait = book.wait;
        for key in spoke.iter().filter(|k| !ours.contains(k)) {
            if let Some(t) = book.orders.get_mut(key).filter(|t| unacked(t)) {
                advance(t, &OrderStatusKind::Inactive, t.filled, wait);
            }
        }
        // After the lists, so a relaunch's empty book already holds the
        // orders these fills belong to.
        book.fold(me, executions);
        book.stop_awaiting_fees();
        reach_back(&book, &ours, &days)
    };
    // Today's list ends at midnight: a fill from an earlier session is read
    // once more as far back as the Gateway keeps executions.
    if let Some(since) = since {
        match crate::tws::within(tws.executions(Some(since.clone()))).await {
            Ok(rows) => lock(shared).fold(me, rows),
            Err(e) => log::warn!("ibkr: executions since {since} would not read: {e}"),
        }
    }
    let book = lock(shared);
    // A group's members list as the one order they are. One IB is done with
    // lists off the book too: the completed list may leave it out.
    let root = |key: &'_ String| group_of(key).unwrap_or(key).to_string();
    let listed: BTreeSet<String> = ours.iter().map(root).collect();
    let mut roots: BTreeSet<String> = book.orders.keys().map(root).collect();
    roots.retain(|key| {
        listed.contains(key) || (book.members(key).iter()).all(|(_, t)| settled(t, &book.fees))
    });
    let mut out: Vec<OrderSnapshot> = roots.iter().filter_map(|key| book.view(key)).collect();
    out.extend(foreign);
    Ok(out)
}

/// How far back IB keeps executions for the API.
const EXECUTIONS_KEPT: jiff::SignedDuration = jiff::SignedDuration::from_hours(7 * 24);

/// The filter time to read executions from when a terminal order of ours
/// holds fewer executions than it filled: the earliest such order's ack (less
/// a minute of clock skew), else its completed day, else a day ago; never
/// before [`EXECUTIONS_KEPT`].
fn reach_back(
    book: &Book,
    ours: &[String],
    days: &HashMap<String, jiff::Timestamp>,
) -> Option<String> {
    let now = taji_plugin::clock::now();
    let floor = now - EXECUTIONS_KEPT;
    let from = ours
        .iter()
        .filter_map(|key| {
            let t = book.orders.get(key)?;
            let known: f64 = t
                .executions
                .iter()
                .map(|e| e.quantity.to_f64().unwrap_or_default())
                .sum();
            (t.status.is_terminal() && known + 1e-9 < t.filled).then(|| {
                t.acked_at
                    .and_then(|at| jiff::SignedDuration::try_from(at.elapsed()).ok())
                    .map(|ago| now - ago - jiff::SignedDuration::from_mins(1))
                    .or_else(|| days.get(key).copied())
                    .unwrap_or(now - jiff::SignedDuration::from_hours(24))
            })
        })
        .min()?;
    Some(from.max(floor).strftime("%Y%m%d-%H:%M:%S").to_string())
}

/// The UTC midnight opening the date a completed row names
/// (`yyyymmdd hh:mm:ss <zone>`): no later than the exchange's own midnight
/// west of Greenwich.
fn day_of(completed_time: &str) -> Option<jiff::Timestamp> {
    let date = jiff::civil::Date::strptime("%Y%m%d", completed_time.get(..8)?).ok()?;
    date.to_zoned_datetime(jiff::tz::TimeZone::UTC)
        .ok()
        .map(|z| z.timestamp())
}

/// Each order row of a list with the status message that follows it.
fn rows_of(list: Vec<Orders>) -> Vec<(OrderData, Option<ibapi::orders::OrderStatus>)> {
    let mut out: Vec<(OrderData, Option<ibapi::orders::OrderStatus>)> = Vec::new();
    for item in list {
        match item {
            Orders::OpenOrder(data) => out.push((data, None)),
            ibapi::orders::Orders::OrderStatus(s) => {
                if let Some(row) = out.iter_mut().rev().find(|(d, _)| {
                    d.order.order_id == s.order_id
                        && (s.perm_id == 0 || d.order.perm_id == s.perm_id)
                }) {
                    row.1 = Some(s);
                }
            }
        }
    }
    out
}

impl Book {
    fn track(&mut self, key: &str, t: Tracked) {
        if t.ib_id > 0 {
            self.refs.insert(t.ib_id, key.to_string());
        }
        self.orders.insert(key.to_string(), t);
    }

    fn forget(&mut self, key: &str, id: i32) {
        self.orders.remove(key);
        self.refs.remove(&id);
    }

    fn key_of(&self, id: i32) -> Option<String> {
        self.refs.get(&id).cloned()
    }

    /// What `key` names: a member key itself alone, an intent id its lone
    /// order or its group's members, the entry first, then `:tp`, `:sl`.
    /// Each order IB spoke an error of at least `wait` ago and has not acked:
    /// past a place's wait, one no list holds IB never took.
    fn spoke(&self, wait: std::time::Duration) -> Vec<String> {
        self.orders
            .iter()
            .filter(|(_, t)| unacked(t) && t.spoke_at.is_some_and(|at| at.elapsed() >= wait))
            .map(|(k, _)| k.clone())
            .collect()
    }

    fn members(&self, key: &str) -> Vec<(&str, &Tracked)> {
        let mut out: Vec<(&str, &Tracked)> = self
            .orders
            .iter()
            .filter(|(k, _)| *k == key || (group_of(key).is_none() && group_of(k) == Some(key)))
            .map(|(k, t)| (k.as_str(), t))
            .collect();
        out.sort_by_key(|(k, _)| (*k != key, !k.ends_with(":tp")));
        out
    }

    /// `key` as one order: a group reads as its entry (an OCO as the member
    /// that filled, else one still working), cancelable while any member
    /// works, each member a named leg under its own key; an OCO, keyed by no
    /// member, names both.
    fn view(&self, key: &str) -> Option<OrderSnapshot> {
        let members = self.members(key);
        let (head_key, head) = *members.first()?;
        if members.len() == 1 && head_key == key {
            return Some(snapshot(key, head, &self.fees));
        }
        let state = if head_key == key {
            state_word(head, &self.fees)
        } else {
            let pick = members
                .iter()
                .find(|(_, t)| t.filled > 0.0)
                .or_else(|| members.iter().find(|(_, t)| !t.status.is_terminal()))
                .map_or(head, |(_, t)| *t);
            state_word(pick, &self.fees)
        };
        let mut asked = head.asked.clone();
        if head_key != key {
            asked.stop = members.iter().find_map(|(_, t)| t.asked.stop);
        }
        let leg = |(k, t): &(&str, &Tracked)| {
            let own = *k == key;
            LegState {
                instrument_id: t.asked.symbol.clone(),
                side: t.asked.side,
                executions: landed(t, &self.fees),
                role: match k.rsplit_once(':') {
                    _ if own => Some(LegRole::Entry),
                    Some((_, "tp")) => Some(LegRole::Take),
                    Some((_, "sl")) => Some(LegRole::Stop),
                    _ => None,
                },
                order_id: (!own).then(|| k.to_string()),
                state: (!own).then(|| state_word(t, &self.fees)),
                tranche: None,
                price: None,
                filled: cumulative(t),
                limit: None,
            }
        };
        Some(OrderSnapshot {
            order_id: key.to_string(),
            native_id: native(head),
            ref_id: Some(key.to_string()),
            state,
            cancelable: members.iter().any(|(_, t)| t.status.is_active()),
            legs: members.iter().map(leg).collect(),
            asked: Some(asked),
            why: members.iter().find_map(|(_, t)| said(t)),
        })
    }

    /// One listed row folded in when it is ours, answering its key. A
    /// completed row (`done`) names no order id and may name no client id
    /// (0): its `order_ref` finds it, and makes it ours when it has our key's
    /// shape (an intent id, or a member's `<intent id>:tp`/`:sl`).
    fn listed(
        &mut self,
        me: &Me,
        data: &OrderData,
        status: Option<&ibapi::orders::OrderStatus>,
        done: bool,
    ) -> Option<String> {
        let order = &data.order;
        // A preview's answer reaches the order stream too; nothing rests.
        if order.what_if {
            return None;
        }
        let key = order.order_ref.clone();
        let staked = done && (self.orders.contains_key(&key) || keyed(&key));
        if key.is_empty() || !(order.client_id == me.client || staked) {
            return None;
        }
        let fresh = tracked_of(data, &self.spelled);
        let wait = self.wait;
        let id = order.order_id;
        let t = self.orders.entry(key.clone()).or_insert_with(|| Tracked {
            status: held(&fresh.sent, &fresh.status, fresh.why.is_some()),
            ..fresh.clone()
        });
        if id > 0 {
            t.ib_id = id;
        }
        if order.perm_id != 0 {
            t.perm_id = order.perm_id;
        }
        t.unechoed.take_if(|new| {
            matches!(
                fresh.status,
                OrderStatusKind::PreSubmitted | OrderStatusKind::Submitted
            ) && echoes(&t.sent, new, order)
        });
        // While a replace is in flight the row may be either side of it.
        if !done && t.replacing.is_none() && !t.status.is_terminal() && terms_moved(&t.sent, order)
        {
            t.asked = asked_of(&t.asked.symbol, &t.contract, order);
            t.sent = order.clone();
        }
        advance(t, &fresh.status, fresh.filled, wait);
        if fresh.why.is_some() {
            t.why.clone_from(&fresh.why);
        }
        if let Some(s) = status {
            advance(t, &s.status, s.filled, wait);
        }
        let ib_id = t.ib_id;
        if ib_id > 0 {
            self.refs.insert(ib_id, key.clone());
        }
        Some(key)
    }

    /// A status names our order id and, under client id 0, may be another
    /// client's with the same id: once the perm id is known it must match,
    /// unless our own client spoke it without one.
    fn status(&mut self, me: &Me, s: &ibapi::orders::OrderStatus) {
        if s.client_id != 0 && s.client_id != me.client {
            return;
        }
        let wait = self.wait;
        let Some(t) = self
            .key_of(s.order_id)
            .and_then(|k| self.orders.get_mut(&k))
        else {
            return;
        };
        if t.perm_id != 0 && s.perm_id != t.perm_id && !(s.perm_id == 0 && s.client_id == me.client)
        {
            return;
        }
        if t.perm_id == 0 && s.client_id == me.client {
            t.perm_id = s.perm_id;
        }
        advance(t, &s.status, s.filled, wait);
    }

    fn open_order(&mut self, me: &Me, data: &OrderData) {
        if data.order.account == me.account {
            self.listed(me, data, None, false);
        }
    }

    /// A combo's fill arrives twice under its id: once on the BAG, which
    /// counts it, and once per leg on the leg's contract, which the book keeps
    /// as the leg's executions. One under another client id is ours by the ref
    /// of an order the book holds, as a completed row is; its order id is that
    /// client's and names none of ours.
    fn execution(&mut self, me: &Me, contract: &Contract, e: IbExecution) {
        let own = e.client_id == me.client;
        if e.account != me.account || !(own || keyed(&e.order_ref)) {
            return;
        }
        let key = if e.order_ref.is_empty() {
            self.key_of(e.order_id)
        } else {
            Some(e.order_ref.clone())
        };
        let Some(key) = key else {
            return;
        };
        let Some(t) = self.orders.get_mut(&key) else {
            return;
        };
        if own && e.order_id > 0 && t.ib_id <= 0 {
            t.ib_id = e.order_id;
        }
        // IB corrects an execution under the same stem with a higher last
        // suffix; the correction stands in its place.
        let stem = |id: &str| id.rsplit_once('.').map_or(id, |(stem, _)| stem).to_string();
        let combo = t.contract.security_type == Some(SecurityType::Spread);
        if combo && contract.security_type == Some(SecurityType::Spread) {
            t.combo_fills.insert(stem(&e.execution_id), e.shares);
            t.filled = t.filled.max(t.combo_fills.values().sum());
            return;
        }
        if combo {
            let side = match e.side {
                ExecutionSide::Bought => Side::Buy,
                ExecutionSide::Sold => Side::Sell,
            };
            let name = t
                .leg_names
                .get(&contract.contract_id)
                .cloned()
                .unwrap_or_else(|| instrument(contract));
            t.legs
                .insert(e.execution_id.clone(), (contract.contract_id, name, side));
        }
        if !self.fees.contains_key(&e.execution_id) {
            self.unpaid
                .entry(e.execution_id.clone())
                .or_insert_with(tokio::time::Instant::now);
        }
        let suffix = |id: &str| {
            id.rsplit_once('.')
                .and_then(|(_, n)| n.parse::<u32>().ok())
                .unwrap_or_default()
        };
        let held = t.executions.iter_mut().find(|x| {
            x.execution_id
                .as_deref()
                .is_some_and(|id| stem(id) == stem(&e.execution_id))
        });
        match held {
            Some(x) => {
                let id = x.execution_id.clone().unwrap_or_default();
                if suffix(&e.execution_id) > suffix(&id) {
                    x.corrects = Some(x.corrects.take().unwrap_or(id));
                    x.price = decimal(e.price);
                    x.quantity = decimal(e.shares);
                    x.timestamp = e.time;
                    x.execution_id = Some(e.execution_id);
                }
            }
            None => {
                t.executions.push(Execution {
                    price: decimal(e.price),
                    quantity: decimal(e.shares),
                    timestamp: e.time,
                    fee: None,
                    fee_in_kind: None,
                    execution_id: Some(e.execution_id),
                    corrects: None,
                });
                if !combo {
                    let known: f64 = t
                        .executions
                        .iter()
                        .map(|x| x.quantity.to_f64().unwrap_or_default())
                        .sum();
                    t.filled = t.filled.max(known);
                }
            }
        }
        let id = t.ib_id;
        if id > 0 {
            self.refs.insert(id, key);
        }
    }

    fn fold(&mut self, me: &Me, rows: Vec<Executions>) {
        for row in rows {
            match row {
                Executions::ExecutionData(ExecutionData {
                    contract,
                    execution,
                    ..
                }) => {
                    self.execution(me, &contract, execution);
                }
                Executions::CommissionAndFeesReport(c) => self.commission(&c),
            }
        }
    }

    /// IB spells a commission it does not state `f64::MAX`, which is no
    /// `Decimal`: it never stands over one it stated.
    fn commission(&mut self, c: &CommissionAndFeesReport) {
        self.unpaid.remove(&c.execution_id);
        let fee = self.fees.entry(c.execution_id.clone()).or_default();
        *fee = Decimal::from_f64(c.commission_and_fees).or(*fee);
    }

    /// Each execution read [`FEE_WAIT`] ago and still without its commission
    /// states no fee. Called once IB's own list was folded, so a report the
    /// stream dropped is read first.
    fn stop_awaiting_fees(&mut self) {
        let Self { fees, unpaid, .. } = self;
        unpaid.retain(|id, read| {
            let waiting = read.elapsed() < FEE_WAIT;
            if !waiting {
                fees.entry(id.clone()).or_default();
            }
            waiting
        });
    }

    /// An order-bound notice: 202 confirms a cancel, an order rejection or a
    /// request error (200–399 but 202, 317 and 399 warnings) ends it with IB's
    /// words; neither moves an order IB is already done with. A refused change
    /// (104, 105, 10067, 10241, 10242) refuses the modify alone. An error on an
    /// order IB never acked keeps IB's words for the lists to decide. Anything
    /// else (10148 after a fill, a 399 warning: "will not be placed at the
    /// exchange until …", an order IB holds for the open) is logged and
    /// changes nothing.
    fn notice(&mut self, n: &ibapi::notices::Notice) {
        let wait = self.wait;
        let key = match n.request_id {
            // IB refuses a modify's size under order id 0 (10242, 355): it is
            // the one modify in flight's.
            Some(0) => {
                let mut modified = self.orders.iter().filter(|(_, t)| t.replacing.is_some());
                match (modified.next(), modified.next()) {
                    (Some((key, _)), None) => Some(key.clone()),
                    _ => None,
                }
            }
            id => id.and_then(|id| self.key_of(id)),
        };
        let Some(t) = key.and_then(|k| self.orders.get_mut(&k)) else {
            return;
        };
        use ibapi::notices::NoticeCategory as C;
        // ibapi counts 10311 a rejection, but IB acks some orders after it
        // and discards others: the lists decide.
        let lists_decide = n.code == 10311;
        let rejection =
            !lists_decide && matches!(n.category(), C::OrderRejection | C::RequestError);
        // 10147 and 10148 refuse a cancel, never a modify.
        let change = n.category() == C::OrderChangeRejection && !matches!(n.code, 10147 | 10148);
        let refusal = rejection || change || lists_decide || n.category() == C::Error;
        t.erred |= refusal;
        if n.is_cancellation() {
            advance(t, &OrderStatusKind::Cancelled, t.filled, wait);
        } else if refusal && let Some((prior, words)) = t.replacing.as_mut() {
            // A refused modify leaves the order resting as it was, unless it
            // ended first.
            log::warn!("ibkr order {:?} modify refused: {n}", n.request_id);
            words.get_or_insert_with(|| n.to_string());
            if !t.status.is_terminal() || t.status == OrderStatusKind::Inactive {
                t.status = prior.clone();
            }
        } else if (rejection || change)
            && let Some((_, was)) = t.modified.take_if(|(at, _)| at.elapsed() < MODIFY_WINDOW)
        {
            // The replace answered before IB refused it: the order rests as
            // it was.
            log::warn!("ibkr order {:?} modify refused late: {n}", n.request_id);
            t.asked = asked_of(&t.asked.symbol, &t.contract, &was);
            t.sent = was;
        } else if rejection {
            log::warn!("ibkr order {:?} refused: {n}", n.request_id);
            t.why = Some(n.to_string());
            t.inferred |= !t.status.is_terminal();
            // IB may list it `Cancelled` before or after its 201 (paper's
            // discarded NYSE route, 2026-09-30): an unfilled order it refused
            // ends rejected whatever status it spoke.
            if t.filled == 0.0 {
                t.status = OrderStatusKind::Inactive;
            } else {
                advance(t, &OrderStatusKind::Inactive, t.filled, wait);
            }
        } else if refusal && unacked(t) {
            // 10052 refuses a TIF this way, with no status after it; 10311 is
            // an error too, and IB acks the order after it. The lists decide.
            log::info!("ibkr order {:?} unacked: {n}", n.request_id);
            t.why = Some(n.to_string());
            t.spoke_at.get_or_insert_with(tokio::time::Instant::now);
        } else {
            log::info!("ibkr order {:?}: {n}", n.request_id);
        }
    }
}

/// Whether IB's open row holds other terms than `sent`: an edit in TWS, or an
/// OCA sibling's fill that cut it. A price `sent` left unset is IB's own to fill in.
fn terms_moved(sent: &Order, row: &Order) -> bool {
    let priced =
        |sent: Option<f64>, row: Option<f64>| sent.is_some() && row.is_some() && sent != row;
    type_code(&sent.order_type) != type_code(&row.order_type)
        || sent.tif != row.tif
        || (sent.cash_qty.is_none()
            && row.total_quantity > 0.0
            && sent.total_quantity != row.total_quantity)
        || priced(sent.limit_price, row.limit_price)
        || priced(sent.aux_price, row.aux_price)
}

/// Whether IB's `row` holds each price a modify moved from `was` to `new`.
fn echoes(was: &Order, new: &Order, row: &Order) -> bool {
    [
        (was.limit_price, new.limit_price, row.limit_price),
        (was.aux_price, new.aux_price, row.aux_price),
        (
            was.trail_stop_price,
            new.trail_stop_price,
            row.trail_stop_price,
        ),
    ]
    .iter()
    .all(|(was, new, row)| was == new || row == new)
}

/// IB has not yet said a word of its own on the order.
fn unacked(t: &Tracked) -> bool {
    matches!(t.status, OrderStatusKind::PendingSubmit)
}

/// Moves `t` to `status` unless IB was already done with it, or only Taji
/// read it refused and IB says it works. The filled quantity only grows, and
/// a later read's counts even on a terminal order: a dropped status may have
/// carried a fill the terminal one did not.
fn advance(t: &mut Tracked, status: &OrderStatusKind, filled: f64, wait: std::time::Duration) {
    let status = &held(&t.sent, status, t.why.is_some());
    t.filled = t.filled.max(filled);
    let heals = t.inferred
        && matches!(
            status,
            OrderStatusKind::PreSubmitted | OrderStatusKind::Submitted
        );
    if heals || status.is_terminal() {
        t.inferred = false;
    }
    if heals {
        t.why = None;
    }
    let now = tokio::time::Instant::now();
    // An error IB spoke before its ack is not the order's refusal.
    if unacked(t)
        && !matches!(
            status,
            OrderStatusKind::PendingSubmit | OrderStatusKind::Inactive
        )
    {
        t.why = None;
        t.spoke_at = None;
        t.acked_at = Some(now);
    }
    if heals || !t.status.is_terminal() {
        // Paper listed an order `Cancelled`, then spoke its 201 (2026-09-30):
        // an unfilled cancel after an error, or just after the ack, waits for it.
        if t.filled == 0.0
            && matches!(
                status,
                OrderStatusKind::Cancelled | OrderStatusKind::ApiCancelled
            )
            && (t.erred || t.acked_at.is_some_and(|at| now - at < wait))
        {
            t.hold = Some(now + wait);
        }
        t.status = status.clone();
    }
}

/// What the stream says about each order, folded into the book. A lagged
/// stream (-6), or one reopened after an error ended it (-8), may have
/// dropped updates, so the lists are read again at once.
async fn feed(
    mut events: mpsc::UnboundedReceiver<OrderEvent>,
    tws: Arc<dyn Tws>,
    me: Me,
    book: Arc<Mutex<Book>>,
    wake: broadcast::Sender<()>,
) {
    while let Some(event) = events.recv().await {
        if let OrderEvent::Notice(n) = &event
            && [crate::tws::LAG_CODE, crate::tws::RECONNECT_CODE].contains(&n.code)
        {
            relist(tws.as_ref(), &me, &book, n.code).await;
            let _ = wake.send(());
            continue;
        }
        apply(&mut lock(&book), &me, event);
        let _ = wake.send(());
    }
}

/// The lists read into the book after `code` said updates may be lost.
async fn relist(tws: &dyn Tws, me: &Me, book: &Mutex<Book>, code: i32) {
    let spoke = lock(book).spoke(ANSWER_WAIT);
    if let Err(e) = resync(tws, me, book, &spoke).await {
        log::warn!("ibkr: the lists would not read after {code}: {e}");
    }
}

fn apply(book: &mut Book, me: &Me, event: OrderEvent) {
    match event {
        OrderEvent::Notice(n) => book.notice(&n),
        OrderEvent::Update(update) => match *update {
            OrderUpdate::OpenOrder(data) => book.open_order(me, &data),
            ibapi::orders::OrderUpdate::OrderStatus(s) => book.status(me, &s),
            OrderUpdate::ExecutionData(ExecutionData {
                contract,
                execution,
                ..
            }) => {
                book.execution(me, &contract, execution);
            }
            OrderUpdate::CommissionAndFeesReport(c) => book.commission(&c),
            OrderUpdate::OrderBound(_) => {}
        },
    }
}

/// Why the Gateway is not serving, off its session's own link to IB.
fn link_reason(tws: &dyn Tws) -> Option<String> {
    tws.link_lost()
        .then(|| "gateway: connectivity to IB lost (1100)".into())
}

/// The Gateway's link to IB, read again on each request-less notice: IB sends
/// a new session no 1102 for an older one's 1100, so no notice is folded. A
/// data farm's state (2104–2108, 2158) is the hub's business, never the
/// trading row's. ibapi's order stream survives a reconnect and marks nothing
/// in it, so its -8 here, like a 1101, has the lists read again.
async fn watch(
    mut notices: mpsc::UnboundedReceiver<ibapi::notices::Notice>,
    tws: Arc<dyn Tws>,
    me: Me,
    book: Arc<Mutex<Book>>,
    reason: Arc<Mutex<Option<String>>>,
    wake: broadcast::Sender<()>,
) {
    while let Some(n) = notices.recv().await {
        *lock(&reason) = link_reason(tws.as_ref());
        if n.code == crate::tws::RECONNECT_CODE || data_lost(n.code) {
            relist(tws.as_ref(), &me, &book, n.code).await;
        }
        if n.code == crate::tws::RECONNECT_CODE || connectivity(n.code) == Some(false) {
            let _ = wake.send(());
        }
    }
}

/// Whether a notice says the Gateway lost IB (`true`) or has it back; `None`
/// says nothing about it.
#[must_use]
pub fn connectivity(code: i32) -> Option<bool> {
    match code {
        1100 => Some(true),
        1101 | 1102 => Some(false),
        _ => None,
    }
}

/// IB's 1101: connectivity is back but the Gateway's market-data
/// subscriptions were lost, and none resumes unless asked again (a 1102 kept
/// them). The trading row reads it as a restore ([`connectivity`]); every
/// live stream ends on it.
#[must_use]
pub fn data_lost(code: i32) -> bool {
    code == 1101
}

/// The unsent refusal, in this venue's words.
fn unsent(shape: &str) -> BrokerageError {
    BrokerageError::unsent(BROKER_ID, shape)
}

/// `key` is one of ours in shape: an intent id, or a group member's key.
fn keyed(key: &str) -> bool {
    let (root, member) = key
        .split_once(':')
        .map_or((key, None), |(r, m)| (r, Some(m)));
    uuid::Uuid::parse_str(root).is_ok() && matches!(member, None | Some("tp" | "sl" | "hedge"))
}

/// The intent id a group member's key belongs to; `None` for an intent id.
fn group_of(key: &str) -> Option<&str> {
    key.split_once(':').map(|(group, _)| group)
}

/// Every IB order `intent` sends, keyed as the book reads it, each on its
/// contract, else `Unsupported` naming what is not sent. A bracket's or OTO's
/// members are sent untransmitted but the last, each child's parent the entry
/// (set at place, when the ids are known); an OCO's two share an OCA group
/// that cancels the other on a fill, or cuts it by the fill under a reduce
/// `oca`, which also names a bracket's exits as one group (IB links them itself
/// only to cancel). An option group is the equity one on its contract; a
/// `delta_hedge` is IB's hedge child on the underlying. A future's and a
/// future option's shapes and groups are the equity ones on its contract,
/// regular session; a future spread is a `BAG` of its legs' FUT conids on
/// their one exchange; a crypto order is [`crypto_order_of`]. `effect` is accepted
/// and unsent: IB opens a short on a bare SELL, which is what `None` means,
/// and infers an option's.
async fn orders_of(
    intent: &OrderIntent,
    resolver: &Resolver,
) -> Result<Vec<(String, Contract, Order)>, BrokerageError> {
    let key = intent.intent_id.to_string();
    let child = |leg: &str| format!("{key}:{leg}");
    let class = intent.kind.class();
    // The resolver maps an OCC to OPT: an equity kind on one (a held option's
    // close) would leave gated as a share.
    if let OrderKind::Order {
        instrument: Instrument::Equity { symbol },
        ..
    } = &intent.kind
        && InstrumentClass::of_symbol(symbol) != InstrumentClass::Equity
    {
        return Err(unsent(&format!(
            "{symbol} ({}) on an equity instrument; an option goes as an Option instrument",
            InstrumentClass::of_symbol(symbol).wire()
        )));
    }
    // The resolver maps a stock or a continuous future too: either would
    // leave gated as the future the kind names.
    if let OrderKind::Order {
        instrument: Instrument::Future { .. } | Instrument::FutureOption { .. },
        qty,
        ..
    } = &intent.kind
    {
        let what = match class {
            InstrumentClass::FutureOption => "a future option",
            _ => "a future",
        };
        if qty.fract() != Decimal::ZERO {
            return Err(unsent(&format!("fractional qty {qty} on {what}")));
        }
    }
    // A child cancelled at once, or unfilled whole, leaves its entry naked.
    if let OrderKind::Order { exits, tif, .. } = &intent.kind
        && !exits.is_empty()
        && matches!(tif, Tif::Ioc | Tif::Fok)
    {
        return Err(unsent(&format!(
            "a {} on tif {}",
            intent.kind.word().wire(),
            tif.word()
        )));
    }
    // An option trades whole contracts and no `24h` session.
    if class == InstrumentClass::Option {
        if intent.kind.session() == EquitySession::H24 {
            return Err(unsent("option session 24h"));
        }
        let qty = intent.kind.qty();
        if qty.fract() != Decimal::ZERO {
            return Err(unsent(&format!("fractional qty {qty} on an option")));
        }
    }
    // IB refuses a fractional stock size over the API (10243, paper 2026-10-01).
    if let OrderKind::Order {
        instrument: Instrument::Equity { .. },
        qty,
        ..
    } = &intent.kind
        && qty.fract() != Decimal::ZERO
    {
        return Err(unsent(&format!("fractional qty {qty} on an equity")));
    }
    if let OrderKind::Spread { legs, qty, .. } = &intent.kind
        && class == InstrumentClass::Future
    {
        if qty.fract() != Decimal::ZERO {
            return Err(unsent(&format!("fractional qty {qty} on a future spread")));
        }
        if let Some(leg) = legs
            .iter()
            .find(|leg| !taji_plugin::vendor::brokerage::is_dated_future(&leg.instrument.id()))
        {
            return Err(unsent(&format!(
                "{} is not a dated future (root, month code, year: MNQZ26)",
                leg.instrument.id()
            )));
        }
    }
    let mut route = None;
    let mut hedge = None;
    let (contract, orders) = match &intent.kind {
        OrderKind::Spread {
            legs,
            qty,
            net,
            tif,
            session,
            constraints,
            chase: _,
            exits: _,
        } if class == InstrumentClass::Option => {
            let Instrument::Option {
                root: underlying, ..
            } = intent.kind.instrument()
            else {
                return Err(unsent("an option spread with no option leg"));
            };
            // With a BUY, IB's sign on a combo's limit is Taji's: a credit is
            // received below zero.
            let limit = Exec::Limit(match net {
                NetPrice::Credit(px) => -*px,
                NetPrice::Debit(px) => *px,
                NetPrice::Even => Decimal::ZERO,
            });
            let mut order = order_of(Side::Buy, *qty, &limit, *tif, *session, None)?;
            if let Some(c) = constraints.as_ref().filter(|c| c.is_set()) {
                constrain(&mut order, c, Some(&limit), false, resolver).await?;
                route.clone_from(&c.route);
            }
            let mut bag_legs = Vec::with_capacity(legs.len());
            for leg in legs {
                let conid = resolver
                    .contract(option_of(&leg.instrument)?)
                    .await?
                    .contract_id;
                bag_legs.push((conid, leg_action(leg.side), int("ratio", leg.ratio)?));
            }
            // IB refuses a combo without its symbol.
            let contract = bag(ib_symbol(underlying), &bag_legs, "SMART")?
                .build()
                .map_err(|e| unsent(&e.to_string()))?;
            (contract, vec![(key.clone(), order)])
        }
        OrderKind::Spread {
            legs,
            qty,
            net,
            tif,
            constraints,
            ..
        } => {
            // With a BUY, IB's sign on a combo's limit is Taji's: a credit is
            // received below zero.
            let limit = Exec::Limit(match net {
                NetPrice::Credit(px) => -*px,
                NetPrice::Debit(px) => *px,
                NetPrice::Even => Decimal::ZERO,
            });
            let mut order = order_of(Side::Buy, *qty, &limit, *tif, EquitySession::Regular, None)?;
            if let Some(c) = constraints.as_ref().filter(|c| c.is_set()) {
                future_algo(Some(c), false)?;
                constrain(&mut order, c, Some(&limit), true, resolver).await?;
            }
            let mut listed = Vec::with_capacity(legs.len());
            for leg in legs {
                listed.push((resolver.contract(&leg.instrument).await?, leg));
            }
            for (i, (a, first)) in listed.iter().enumerate() {
                if let Some((_, second)) = listed[i + 1..]
                    .iter()
                    .find(|(b, _)| b.contract_id == a.contract_id)
                {
                    return Err(unsent(&format!(
                        "a spread names {} and {}, one contract (conid {})",
                        first.instrument.id(),
                        second.instrument.id(),
                        a.contract_id
                    )));
                }
            }
            let exchange = listed[0].0.exchange.clone();
            if let Some((other, _)) = listed.iter().find(|(c, _)| c.exchange != exchange) {
                return Err(unsent(&format!(
                    "a spread across {exchange} and {}: IB routes a BAG on one exchange",
                    other.exchange
                )));
            }
            let mut bag_legs = Vec::with_capacity(listed.len());
            for (contract, leg) in &listed {
                bag_legs.push((
                    contract.contract_id,
                    leg_action(leg.side),
                    int("ratio", leg.ratio)?,
                ));
            }
            // IB refuses a combo without its symbol: the legs' one root.
            let contract = bag(listed[0].0.symbol.as_str(), &bag_legs, exchange.as_str())?
                .on_exchange(exchange.as_str())
                .build()
                .map_err(|e| unsent(&e.to_string()))?;
            (contract, vec![(key.clone(), order)])
        }
        OrderKind::Order { exits, .. } if exits.len() > 1 => {
            return Err(unsent(OrderWord::MultiBracket.wire()));
        }
        OrderKind::Order {
            instrument,
            side,
            qty,
            entry,
            exits,
            tif,
            session,
            ..
        } if !exits.is_empty() => {
            // The members carry an exit's own `adjust` and `oca` alone.
            if let Some(word) = (intent.kind.words().into_iter())
                .find(|word| !matches!(word, ConstraintWord::Adjust | ConstraintWord::Oca))
            {
                return Err(unsent(&format!(
                    "{} on a {}",
                    word.wire(),
                    intent.kind.word().wire()
                )));
            }
            let exit = &exits[0];
            // A group's session reaches an equity alone.
            let session = match class {
                InstrumentClass::Equity => *session,
                _ => EquitySession::Regular,
            };
            let members = match (entry, exit.take) {
                (Some(entry), Some(take)) => bracket(
                    &key, *side, *qty, entry, *tif, session, take, &exit.stop, exit.oca,
                )?,
                (Some(entry), None) => oto(&key, *side, *qty, entry, *tif, session, &exit.stop)?,
                (None, Some(take)) => {
                    oco(&key, *side, *qty, *tif, session, take, &exit.stop, exit.oca)?
                }
                (None, None) => return Err(unsent("an OCO without a take")),
            };
            let contract = match instrument {
                Instrument::Equity { .. } => resolver.contract(instrument).await?,
                Instrument::Option { .. }
                | Instrument::Future { .. }
                | Instrument::FutureOption { .. } => resolver.contract(instrument).await?,
                Instrument::Crypto { .. } | Instrument::Forex { .. } | Instrument::Index { .. } => {
                    return Err(unsent(&format!(
                        "{} {}",
                        class.wire(),
                        intent.kind.word().wire()
                    )));
                }
            };
            (contract, members)
        }
        OrderKind::Order { entry: None, .. } => return Err(unsent("an order with no entry")),
        OrderKind::Order {
            instrument: Instrument::Equity { symbol },
            side,
            qty,
            entry: Some(exec),
            tif,
            session,
            notional,
            constraints,
            ..
        } => {
            // IB refuses `cashQty` on a stock (10244, paper 2026-10-01): dollars
            // go out as whole shares at the limit, else the ref price.
            let (qty, notional) = match (notional, exec) {
                (Some(dollars), Exec::Market | Exec::Limit(_)) => {
                    let price = match exec {
                        Exec::Limit(px) => *px,
                        _ => intent.ref_price,
                    };
                    let whole = if price > Decimal::ZERO {
                        (dollars / price).floor()
                    } else {
                        Decimal::ZERO
                    };
                    if whole <= Decimal::ZERO {
                        return Err(unsent(&format!(
                            "notional ${dollars} buys no whole share at {price}"
                        )));
                    }
                    (whole, None)
                }
                _ => (*qty, *notional),
            };
            let mut order = order_of(*side, qty, exec, *tif, *session, notional)?;
            // IB asks a trailing stop-limit's first stop (321 without it).
            if let Exec::TrailingStopLimit { trail, .. } = exec {
                let stop = first_stop(*side, trail, intent.ref_price)
                    .ok_or_else(|| unsent("a trail in ticks"))?;
                if stop <= Decimal::ZERO {
                    return Err(unsent(
                        "a trailing stop-limit whose first stop is not above zero",
                    ));
                }
                order.trail_stop_price = stop.to_f64();
            }
            if let Some(c) = constraints.as_ref().filter(|c| c.is_set()) {
                constrain(&mut order, c, Some(exec), false, resolver).await?;
                route.clone_from(&c.route);
            }
            (
                resolver.resolve(&equity(symbol)).await?,
                vec![(key.clone(), order)],
            )
        }
        OrderKind::Order {
            instrument: instrument @ Instrument::Option { root, right, .. },
            side,
            qty,
            entry: Some(exec),
            tif,
            session,
            constraints,
            ..
        } => {
            let vol = matches!(exec, Exec::Vol { .. });
            let mut order = if vol {
                vol_of(*side, *qty, exec, *tif, *session)?
            } else {
                order_of(*side, *qty, exec, *tif, *session, None)?
            };
            let c = constraints.as_ref().filter(|c| c.is_set());
            if let Some(c) = c {
                constrain(&mut order, c, (!vol).then_some(exec), false, resolver).await?;
                route.clone_from(&c.route);
            }
            let child_hedge = c.is_some_and(|c| c.delta_hedge);
            let vol_hedge = matches!(exec, Exec::Vol { hedge: Some(_), .. });
            if child_hedge || vol_hedge {
                let stock = resolver.resolve(&equity(ib_symbol(root))).await?;
                if let Some(hedge) = order.delta_neutral.as_mut().filter(|_| vol_hedge) {
                    hedge.contract_id = stock.contract_id;
                }
                if child_hedge {
                    hedge = Some((stock, hedged(*side, *right)));
                }
            }
            (
                resolver.contract(instrument).await?,
                vec![(key.clone(), order)],
            )
        }
        OrderKind::Order {
            instrument: instrument @ (Instrument::Future { .. } | Instrument::FutureOption { .. }),
            side,
            qty,
            entry: Some(exec),
            tif,
            constraints,
            ..
        } => {
            let c = constraints.as_ref().filter(|c| c.is_set());
            if let Some(word) = c.and_then(Constraints::equity_only) {
                return Err(unsent(&format!("{word} on a future")));
            }
            future_algo(c, class == InstrumentClass::FutureOption)?;
            let mut order = order_of(*side, *qty, exec, *tif, EquitySession::Regular, None)?;
            if let Some(c) = c {
                constrain(&mut order, c, Some(exec), true, resolver).await?;
                route.clone_from(&c.route);
            }
            (
                resolver.contract(instrument).await?,
                vec![(key.clone(), order)],
            )
        }
        OrderKind::Order {
            instrument: Instrument::Crypto { pair },
            side,
            qty,
            entry: Some(exec),
            tif,
            notional,
            ..
        } => (
            resolver
                .resolve(&Subject::Instrument(Instrument::Crypto {
                    pair: pair.clone(),
                }))
                .await?,
            vec![(
                key.clone(),
                crypto_order_of(*side, *qty, exec, *tif, *notional)?,
            )],
        ),
        OrderKind::Order {
            instrument: Instrument::Forex { .. } | Instrument::Index { .. },
            ..
        } => return Err(unsent(class.wire())),
    };
    let mut contract = contract;
    if let Some(route) = route {
        contract.exchange = route.into();
    }
    let mut out: Vec<(String, Contract, Order)> = orders
        .into_iter()
        .map(|(member, order)| (member, contract.clone(), order))
        .collect();
    // CME refuses the zoned form SMART takes (343, paper, 2026-09-30): a
    // future's date goes in IB's UTC form, at its session's close.
    if let (
        InstrumentClass::Future | InstrumentClass::FutureOption,
        Tif::Gtd(GoodTill::Date(date)),
    ) = (intent.kind.class(), intent.kind.tif())
    {
        let close = match resolver
            .hours(contract.contract_id)
            .and_then(|(zone, hours)| session_close(&zone, &hours, date))
        {
            Some(close) => close,
            None => date
                .at(16, 0, 0, 0)
                .in_tz("America/New_York")
                .map_err(|e| unsent(&format!("gtd {date}: {e}")))?
                .timestamp(),
        }
        .strftime("%Y%m%d-%H:%M:%S")
        .to_string();
        for (_, _, order) in &mut out {
            order.good_till_date.clone_from(&close);
        }
    }
    // The option order waits for its hedge child, which transmits both.
    if let Some((stock, order)) = hedge {
        out[0].2.transmit = false;
        out.push((child("hedge"), stock, order));
    }
    for (member, _, order) in &mut out {
        order.order_ref.clone_from(member);
    }
    Ok(out)
}

/// The close of the session ending on `date`, off IB's `trading_hours`
/// (`20261201:1700-20261202:1600` or `20261202:CLOSED`, in `zone`): the
/// latest end on `date`, else the last listed end's time of day on `date`.
fn session_close(zone: &str, hours: &[String], date: jiff::civil::Date) -> Option<jiff::Timestamp> {
    let tz = crate::data::tz(zone).ok()?;
    let ends: Vec<jiff::civil::DateTime> = hours
        .iter()
        .flat_map(|day| day.split(','))
        .filter_map(|range| {
            let end = range.split_once('-')?.1;
            jiff::civil::DateTime::strptime("%Y%m%d:%H%M", end).ok()
        })
        .collect();
    let end = ends
        .iter()
        .filter(|end| end.date() == date)
        .max()
        .copied()
        .or_else(|| ends.iter().max().map(|last| date.to_datetime(last.time())))?;
    end.to_zoned_datetime(tz).ok().map(|z| z.timestamp())
}

/// A bracket's entry and its exits, the exits one OCA group under a reduce
/// `oca`.
#[allow(clippy::too_many_arguments)] // the kind's own fields
fn bracket(
    key: &str,
    side: Side,
    qty: Decimal,
    entry: &Exec,
    tif: Tif,
    session: EquitySession,
    take: Decimal,
    stop: &Stop,
    oca: OcaMode,
) -> Result<Vec<(String, Order)>, BrokerageError> {
    let exit = opposite(side);
    let mut members = vec![
        (key.to_string(), entry_of(side, qty, entry, tif, session)?),
        (
            format!("{key}:tp"),
            order_of(exit, qty, &Exec::Limit(take), tif, session, None)?,
        ),
        (format!("{key}:sl"), stop_of(exit, qty, stop, tif)?),
    ];
    if !oca.is_cancel() {
        for (_, order) in &mut members[1..] {
            order.oca_group = key.to_string();
            order.oca_type = oca_type(oca);
        }
    }
    Ok(chained(members))
}

fn oto(
    key: &str,
    side: Side,
    qty: Decimal,
    entry: &Exec,
    tif: Tif,
    session: EquitySession,
    stop: &Stop,
) -> Result<Vec<(String, Order)>, BrokerageError> {
    Ok(chained(vec![
        (key.to_string(), entry_of(side, qty, entry, tif, session)?),
        (
            format!("{key}:sl"),
            stop_of(opposite(side), qty, stop, tif)?,
        ),
    ]))
}

/// `side` is the exit's.
#[allow(clippy::too_many_arguments)] // the kind's own fields
fn oco(
    key: &str,
    side: Side,
    qty: Decimal,
    tif: Tif,
    session: EquitySession,
    take: Decimal,
    stop: &Stop,
    oca: OcaMode,
) -> Result<Vec<(String, Order)>, BrokerageError> {
    // ibapi builds an adjustable stop only as an attached child.
    if stop.adjust.is_some() {
        return Err(unsent("adjust on an OCO: an adjusted stop needs a parent"));
    }
    let mut members = vec![
        (
            format!("{key}:tp"),
            order_of(side, qty, &Exec::Limit(take), tif, session, None)?,
        ),
        (format!("{key}:sl"), stop_of(side, qty, stop, tif)?),
    ];
    for (_, order) in &mut members {
        order.oca_group = key.to_string();
        order.oca_type = oca_type(oca);
    }
    Ok(members)
}

/// `instrument` where it is an option; anything else is no option leg.
fn option_of(instrument: &Instrument) -> Result<&Instrument, BrokerageError> {
    match instrument {
        Instrument::Option { .. } => Ok(instrument),
        other => Err(unsent(&format!("{} as an option leg", other.id()))),
    }
}

/// IB's VOL order: `volatility` a percent (Taji's fraction × 100), its hedge
/// IB's delta-neutral order on the underlying (the caller sets its conid).
fn vol_of(
    side: Side,
    qty: Decimal,
    exec: &Exec,
    tif: Tif,
    session: EquitySession,
) -> Result<Order, BrokerageError> {
    let Exec::Vol {
        volatility,
        per,
        continuous,
        reference,
        stock_range,
        hedge,
    } = exec
    else {
        return Err(unsent(exec.order_word().wire()));
    };
    if !session.is_regular() {
        return Err(unsent("vol off the regular session"));
    }
    let base = order_of(side, qty, &Exec::Market, tif, session, None)?;
    let (hedge_type, hedge_price) = match hedge.as_ref().map(|h| &*h.exec) {
        None => (None, None),
        Some(Exec::Market) => (Some(OrderType::Market), None),
        Some(Exec::Limit(px)) => (Some(OrderType::Limit), px.to_f64()),
        Some(other) => {
            return Err(unsent(&format!(
                "a vol hedge {}",
                other.order_word().wire()
            )));
        }
    };
    Ok(Order {
        order_type: Some(OrderType::Volatility),
        volatility: (*volatility * Decimal::ONE_HUNDRED).to_f64(),
        volatility_type: Some(match per {
            VolPer::Daily => VolatilityType::Daily,
            VolPer::Annual => VolatilityType::Annual,
        }),
        continuous_update: *continuous,
        reference_price_type: Some(match reference {
            VolReference::NbboAverage => ReferencePriceType::AverageOfNBBO,
            VolReference::Nbbo => ReferencePriceType::NBBO,
        }),
        stock_range_lower: stock_range.as_ref().and_then(|r| r.lower.to_f64()),
        stock_range_upper: stock_range.as_ref().and_then(|r| r.upper.to_f64()),
        delta_neutral: hedge_type.map(|order_type| DeltaNeutralHedge {
            aux_price: hedge_price,
            ..DeltaNeutralHedge::new(order_type)
        }),
        ..base
    })
}

/// IB's order-type code (`LMT`) as ibapi's field; empty is unset.
fn order_type_of(code: &str) -> Option<OrderType> {
    (!code.is_empty()).then(|| {
        code.parse()
            .unwrap_or_else(|_| OrderType::Unknown(code.to_string()))
    })
}

/// An order type's IB code, empty where unset.
fn type_code(order_type: &Option<OrderType>) -> &str {
    order_type.as_ref().map_or("", OrderType::as_str)
}

/// IB's side of a combo leg.
fn leg_action(side: Side) -> LegAction {
    match side {
        Side::Buy => LegAction::Buy,
        Side::Sell => LegAction::Sell,
    }
}

/// A combo named `symbol` of `legs` (conid, side, ratio), each on
/// `exchange`.
fn bag(
    symbol: &str,
    legs: &[(i32, LegAction, i32)],
    exchange: &str,
) -> Result<SpreadBuilder<HasLegs>, BrokerageError> {
    fn leg<L>(
        spread: SpreadBuilder<L>,
        &(conid, action, ratio): &(i32, LegAction, i32),
        exchange: &str,
    ) -> SpreadBuilder<HasLegs> {
        spread
            .add_leg(conid, action)
            .ratio(ratio)
            .on_exchange(exchange)
            .done()
    }
    let (first, rest) = legs
        .split_first()
        .ok_or_else(|| unsent("a spread of no legs"))?;
    Ok(rest.iter().fold(
        leg(Contract::spread(symbol), first, exchange),
        |spread, l| leg(spread, l, exchange),
    ))
}

/// IB's delta hedge child: a market order on the underlying that IB sizes
/// (quantity 0), selling stock against a long call or a short put, buying it
/// against a long put or a short call.
fn hedged(side: Side, right: taji_plugin::vendor::brokerage::OptionRight) -> Order {
    let long_delta =
        (side == Side::Buy) == (right == taji_plugin::vendor::brokerage::OptionRight::Call);
    Order {
        action: if long_delta {
            Action::Sell
        } else {
            Action::Buy
        },
        order_type: Some(OrderType::Market),
        total_quantity: 0.0,
        hedge_type: "D".into(),
        transmit: true,
        ..Order::default()
    }
}

/// IB holds a parent and its children until the last one is transmitted.
fn chained(mut members: Vec<(String, Order)>) -> Vec<(String, Order)> {
    let last = members.len() - 1;
    for (i, (_, order)) in members.iter_mut().enumerate() {
        order.transmit = i == last;
    }
    members
}

fn opposite(side: Side) -> Side {
    match side {
        Side::Buy => Side::Sell,
        Side::Sell => Side::Buy,
    }
}

/// A group's entry: a market or a limit.
fn entry_of(
    side: Side,
    qty: Decimal,
    exec: &Exec,
    tif: Tif,
    session: EquitySession,
) -> Result<Order, BrokerageError> {
    if !matches!(exec, Exec::Market | Exec::Limit(_)) {
        return Err(unsent(&format!(
            "a {} group entry",
            exec.order_word().wire()
        )));
    }
    order_of(side, qty, exec, tif, session, None)
}

fn oca_type(mode: OcaMode) -> OcaType {
    match mode {
        OcaMode::CancelWithBlock => OcaType::CancelWithBlock,
        OcaMode::ReduceWithBlock => OcaType::ReduceWithBlock,
        OcaMode::ReduceNonBlock => OcaType::ReduceWithoutBlock,
    }
}

/// A group's stop child, in the regular session: off it a venue takes a limit
/// alone, so a group's session reaches its limit members only. Its `adjust`
/// is IB's adjusted stop (`order_builder::attach_adjustable_to_*`).
fn stop_of(side: Side, qty: Decimal, stop: &Stop, tif: Tif) -> Result<Order, BrokerageError> {
    let exec = match stop.limit {
        Some(limit) => Exec::StopLimit {
            stop: stop.price,
            limit,
        },
        None => Exec::Stop(stop.price),
    };
    let mut order = order_of(side, qty, &exec, tif, EquitySession::Regular, None)?;
    if let Some(adjust) = &stop.adjust {
        adjust_onto(&mut order, adjust)?;
    }
    Ok(order)
}

/// A trail's unit is 0 for an amount and 100 for a percent, as ibapi's
/// `attach_adjustable_to_trail` spells it (its field doc says 1; unmeasured).
fn adjust_onto(order: &mut Order, adjust: &Adjust) -> Result<(), BrokerageError> {
    let f = |px: Decimal| px.to_f64();
    order.trigger_price = f(adjust.at);
    let (order_type, stop) = match &adjust.to {
        AdjustTo::Stop(stop) => ("STP", stop),
        AdjustTo::StopLimit { stop, limit } => {
            order.adjusted_stop_limit_price = f(*limit);
            ("STP LMT", stop)
        }
        AdjustTo::TrailingStop { stop, trail } => {
            let (amount, unit) = match trail {
                Trail::Amount(amount) => (amount, AdjustableTrailingUnit::Amount),
                Trail::Percent(pct) => (pct, AdjustableTrailingUnit::Percent),
                Trail::Ticks(_) => return Err(unsent("a trail in ticks")),
            };
            order.adjusted_trailing_amount = f(*amount);
            order.adjustable_trailing_unit = unit;
            ("TRAIL", stop)
        }
    };
    order.adjusted_order_type = order_type_of(order_type);
    order.adjusted_stop_price = f(*stop);
    Ok(())
}

/// One IB order off Taji's exec, tif and session, in shares or, beside
/// `notional`, in dollars (`cash_qty`, crypto's alone: an equity notional
/// arrives as whole shares). An opening auction is its market or
/// limit on `OPG`, the pre-open auction `MTL` at a limit on `AUC`; an auction
/// takes `Day` alone, the tif Taji spells it on.
fn order_of(
    side: Side,
    qty: Decimal,
    exec: &Exec,
    tif: Tif,
    session: EquitySession,
    notional: Option<Decimal>,
) -> Result<Order, BrokerageError> {
    let word = exec.order_word().wire();
    let (order_type, limit, stop) = match exec {
        Exec::Market | Exec::Moo => ("MKT", None, None),
        Exec::Limit(px) | Exec::Loo(px) => ("LMT", Some(*px), None),
        Exec::Stop(px) => ("STP", None, Some(*px)),
        Exec::StopLimit { stop, limit } => ("STP LMT", Some(*limit), Some(*stop)),
        Exec::Moc => ("MOC", None, None),
        Exec::Loc(px) => ("LOC", Some(*px), None),
        // A trailing amount rides in `aux_price`, a percent in its own field.
        Exec::TrailingStop(Trail::Amount(amount)) => ("TRAIL", None, Some(*amount)),
        Exec::TrailingStop(Trail::Percent(_)) => ("TRAIL", None, None),
        Exec::TrailingStop(Trail::Ticks(_))
        | Exec::TrailingStopLimit {
            trail: Trail::Ticks(_),
            ..
        } => return Err(unsent(&format!("{word} in ticks"))),
        // The limit is an offset from the trailing stop, never a price.
        Exec::TrailingStopLimit {
            trail: Trail::Amount(amount),
            ..
        } => ("TRAIL LIMIT", None, Some(*amount)),
        Exec::TrailingStopLimit {
            trail: Trail::Percent(_),
            ..
        } => ("TRAIL LIMIT", None, None),
        Exec::Mit(trigger) => ("MIT", None, Some(*trigger)),
        Exec::Lit { trigger, limit } => ("LIT", Some(*limit), Some(*trigger)),
        Exec::Mtl => ("MTL", None, None),
        Exec::Auction(px) => ("MTL", Some(*px), None),
        Exec::Vol { .. } => return Err(unsent(word)),
    };
    let auction = matches!(
        exec,
        Exec::Moc | Exec::Moo | Exec::Loc(_) | Exec::Loo(_) | Exec::Auction(_)
    );
    if auction && tif != Tif::Day {
        return Err(unsent(&format!("{word} on tif {}", tif.word())));
    }
    let (tif, good_till_date) = match tif {
        _ if matches!(exec, Exec::Moo | Exec::Loo(_)) => (IbTimeInForce::OnOpen, String::new()),
        _ if matches!(exec, Exec::Auction(_)) => (IbTimeInForce::Auction, String::new()),
        Tif::Day => (IbTimeInForce::Day, String::new()),
        Tif::Gtc => (IbTimeInForce::GoodTillCanceled, String::new()),
        // Taji's date is good through its close.
        Tif::Gtd(GoodTill::Date(date)) => (
            IbTimeInForce::GoodTillDate,
            format!("{} 16:00:00 US/Eastern", date.strftime("%Y%m%d")),
        ),
        // IB's UTC form.
        Tif::Gtd(GoodTill::At(at)) => (
            IbTimeInForce::GoodTillDate,
            at.strftime("%Y%m%d-%H:%M:%S").to_string(),
        ),
        Tif::Ioc => (IbTimeInForce::ImmediateOrCancel, String::new()),
        Tif::Fok => (IbTimeInForce::FillOrKill, String::new()),
        Tif::Dtc => (IbTimeInForce::DayTillCanceled, String::new()),
        Tif::Gtx => (IbTimeInForce::GoodTillCrossing, String::new()),
        // IB's crypto limit life, which `crypto_order_of` alone sets.
        Tif::Minutes => return Err(unsent(&format!("{word} on tif minutes"))),
        Tif::EndOfWeek | Tif::EndOfMonth | Tif::NextEndOfMonth => {
            return Err(unsent(&format!("{word} on tif {}", tif.word())));
        }
    };
    let plain = matches!(exec, Exec::Market | Exec::Limit(_));
    let (total_quantity, cash_qty) = match notional {
        Some(_) if !plain => return Err(unsent(&format!("notional on {word}"))),
        Some(dollars) => (0.0, dollars.to_f64()),
        None if qty <= Decimal::ZERO => return Err(unsent(&format!("qty {qty}"))),
        None if qty.fract() != Decimal::ZERO && !plain => {
            return Err(unsent(&format!("fractional qty {qty} on {word}")));
        }
        None => (qty.to_f64().unwrap_or_default(), None),
    };
    Ok(Order {
        action: match side {
            Side::Buy => Action::Buy,
            Side::Sell => Action::Sell,
        },
        total_quantity,
        cash_qty,
        order_type: order_type_of(order_type),
        limit_price: limit.and_then(|p| p.to_f64()),
        aux_price: stop.and_then(|p| p.to_f64()),
        trailing_percent: match exec {
            Exec::TrailingStop(Trail::Percent(pct))
            | Exec::TrailingStopLimit {
                trail: Trail::Percent(pct),
                ..
            } => pct.to_f64(),
            _ => None,
        },
        limit_price_offset: match exec {
            Exec::TrailingStopLimit { limit_offset, .. } => limit_offset.to_f64(),
            _ => None,
        },
        tif,
        good_till_date,
        // IB's night is its own flag (`includeOvernight`), beside the curb's.
        outside_rth: !session.is_regular(),
        include_overnight: session == EquitySession::H24,
        transmit: true,
        ..Order::default()
    })
}

/// A crypto order off IB's crypto page, MKT or LMT alone: a market buy is
/// sized in dollars (`cash_qty`), and `Minutes` is IB's own tif word.
fn crypto_order_of(
    side: Side,
    qty: Decimal,
    exec: &Exec,
    tif: Tif,
    notional: Option<Decimal>,
) -> Result<Order, BrokerageError> {
    let shape = match exec {
        Exec::Market => Exec::Market,
        Exec::Limit(px) => Exec::Limit(*px),
        other => return Err(unsent(&format!("crypto {}", other.order_word().wire()))),
    };
    if shape == Exec::Market && side == Side::Buy && notional.is_none() {
        return Err(unsent("a crypto market buy is sized in dollars (notional)"));
    }
    let minutes = tif == Tif::Minutes;
    let sent = if minutes { Tif::Day } else { tif };
    let mut order = order_of(side, qty, &shape, sent, EquitySession::Regular, notional)?;
    if minutes {
        order.tif = IbTimeInForce::Minutes;
    }
    Ok(order)
}

/// The trail off `from`, above it for a buy.
fn first_stop(side: Side, trail: &Trail, from: Decimal) -> Option<Decimal> {
    let by = match trail {
        Trail::Amount(amount) => *amount,
        Trail::Percent(pct) => from * pct / Decimal::ONE_HUNDRED,
        Trail::Ticks(_) => return None,
    };
    Some(
        match side {
            Side::Buy => from + by,
            Side::Sell => from - by,
        }
        .round_dp(2),
    )
}

/// `c` onto `order`. Each rule is an IB condition on the rule symbol's conid
/// (a fill rule on its symbol and IB's security type), at or beyond its value
/// (IB has no strict comparison); the discretion is the increment beyond the
/// limit, IB's own `discretionary_amt`; `active` is today's UTC times;
/// `future` on a future, a future option or a future spread. `activate` and
/// `activate_at` are IB's order conditions (`good_after_time` is
/// `activate_at`), `discretionary_to_limit` its D-Peg
/// (`discretionary_up_to_limit_price`), `block` its `block_order`,
/// `delta_hedge` a `hedge_type` D child, and a good-until time its
/// `auto_cancel_date` (`Tif::Gtd(GoodTill::At)`).
async fn constrain(
    order: &mut Order,
    c: &Constraints,
    exec: Option<&Exec>,
    future: bool,
    resolver: &Resolver,
) -> Result<(), BrokerageError> {
    // `route` rides the order's exchange, set by the caller.
    let Constraints {
        all_or_none,
        activate,
        activate_at,
        trigger,
        rules_cancel,
        rules_outside_rth,
        route: _,
        peg,
        peg_offset: _,
        peg_offset_half: _,
        peg_min_qty: _,
        peg_compete_size: _,
        show_only,
        non_display,
        add_liquidity,
        book_only,
        discretionary_price,
        discretionary_to_limit,
        min_qty,
        sweep_to_fill,
        not_held,
        active,
        inactive,
        randomize_size,
        randomize_price,
        price_mgmt,
        marketable_to_bbo,
        imbalance_only,
        post_to_ats,
        duration_secs,
        scale,
        algo,
        block,
        // A second member, built by the caller.
        delta_hedge: _,
        do_not_reduce,
        tax_lot,
        activation_price,
        stop_link,
        limit_link,
        all_shares,
    } = c;
    // Schwab's words; IB has none of them.
    for (word, set) in [
        ("do_not_reduce", *do_not_reduce),
        ("tax_lot", tax_lot.is_some()),
        ("activation_price", activation_price.is_some()),
        ("stop_link", stop_link.is_some()),
        ("limit_link", limit_link.is_some()),
        ("all_shares", *all_shares),
    ] {
        if set {
            return Err(unsent(word));
        }
    }
    for (word, set) in [("add_liquidity", *add_liquidity), ("book_only", *book_only)] {
        if set {
            return Err(unsent(word));
        }
    }
    order.all_or_none = *all_or_none;
    for rule in activate {
        order.conditions.push(condition(rule, resolver).await?);
    }
    if let Some(at) = activate_at {
        order.conditions.push(OrderCondition::Time(TimeCondition {
            time: at.strftime("%Y%m%d %H:%M:%S UTC").to_string(),
            is_more: true,
            is_conjunction: true,
        }));
    }
    if let Some(t) = trigger {
        order.trigger_method = trigger_method(*t);
    }
    order.conditions_cancel_order = *rules_cancel;
    let limit = match exec {
        Some(Exec::Limit(px) | Exec::StopLimit { limit: px, .. }) => Some(*px),
        _ => None,
    };
    order.display_size = show_only.and_then(|n| n.to_i32());
    order.hidden = *non_display;
    if let Some(amt) = *discretionary_price {
        if limit.is_none() {
            return Err(unsent("discretionary_price without a limit"));
        }
        if amt <= Decimal::ZERO {
            return Err(unsent(&format!("discretionary_price {amt}")));
        }
        order.discretionary_amt = amt.to_f64().unwrap_or_default();
    }
    order.discretionary_up_to_limit_price = *discretionary_to_limit;
    order.min_qty = min_qty.map(|n| int("min_qty", n)).transpose()?;
    order.sweep_to_fill = *sweep_to_fill;
    order.not_held = *not_held;
    if let Some(window) = active {
        // IB takes `hh:mm:ss` in UTC with no date (10315, paper, 2026-09-30),
        // which it reads as today's.
        let today = taji_plugin::clock::now().strftime("%Y%m%d").to_string();
        if [window.start, window.end]
            .iter()
            .any(|at| at.strftime("%Y%m%d").to_string() != today)
        {
            return Err(unsent("an active window off today (UTC)"));
        }
        order.active_start_time = window.start.strftime("%H:%M:%S").to_string();
        order.active_stop_time = window.end.strftime("%H:%M:%S").to_string();
    }
    order.deactivate = *inactive;
    order.randomize_size = *randomize_size;
    order.randomize_price = *randomize_price;
    // Unset leaves IB's default, as a false did before ibapi 6.
    order.use_price_mgmt_algo = price_mgmt.then_some(true);
    order.route_marketable_to_bbo = marketable_to_bbo.then_some(true);
    order.imbalance_only = *imbalance_only;
    order.post_to_ats = post_to_ats.map(|n| int("post_to_ats", n)).transpose()?;
    order.duration = duration_secs.map(|n| int("duration_secs", n)).transpose()?;
    if order.duration.is_some() {
        // A duration or a date, not both (10273, paper 2026-09-30).
        order.tif = IbTimeInForce::GoodTillDate;
        order.good_till_date.clear();
    }
    order.block_order = *block;
    // A vol order is priced in volatility: no peg or ladder rides it.
    if let Some(peg) = peg {
        let exec = exec.ok_or_else(|| unsent(&format!("peg {} on vol", peg.wire())))?;
        pegged(order, peg, c, exec, resolver).await?;
    }
    if let Some(scale) = scale {
        scaled(order, scale, exec.ok_or_else(|| unsent("scale on vol"))?)?;
    }
    if let Some(algo) = algo {
        (order.algo_strategy, order.algo_params) =
            ib_algo(algo, future, taji_plugin::clock::now())?;
    }
    // IB evaluates conditions in regular hours alone unless told otherwise.
    order.conditions_ignore_rth =
        *rules_outside_rth || (order.outside_rth && !order.conditions.is_empty());
    Ok(())
}

/// Each of Taji's algo strategies and IB's `algo_strategy` for it.
const STRATEGIES: [(&str, &str); 14] = [
    ("adaptive", "Adaptive"),
    ("vwap", "Vwap"),
    ("twap", "Twap"),
    ("percent_of_volume", "PctVol"),
    ("arrival_price", "ArrivalPx"),
    ("close_price", "ClosePx"),
    ("dark_ice", "DarkIce"),
    ("ad", "AD"),
    ("accu_distr", "AccuDistr"),
    ("pct_vol_px", "PctVolPx"),
    ("pct_vol_sz", "PctVolSz"),
    ("pct_vol_tm", "PctVolTm"),
    ("balance_impact_risk", "BalanceImpactRisk"),
    ("min_impact", "MinImpact"),
];

/// How IB takes an algo's time: a future's start and end dated in UTC (10314
/// refused `hh:mm:ss US/Eastern` on FUT, paper, 2026-10-01), a share's
/// `hh:mm:ss US/Eastern`, and the active times `hh:mm:ss` in UTC with no date
/// (10315, paper, 2026-09-30); a time with no date is today's.
#[derive(Clone, Copy)]
enum Clock {
    Dated,
    Eastern,
    Utc,
}

/// `algo` as IB takes it at `now`, `future` on a future, a future option or
/// a future spread:
/// its `algo_strategy` and its tags in tag order, each tag `ibapi`'s
/// `algo_builders.rs` names, a boolean `1`/`0` as those builders send one.
fn ib_algo(
    algo: &Algo,
    future: bool,
    now: jiff::Timestamp,
) -> Result<(String, Vec<TagValue>), BrokerageError> {
    let window = if future { Clock::Dated } else { Clock::Eastern };
    let mut tags = BTreeMap::new();
    let mut put = |tag: &'static str, value: Option<String>| {
        if let Some(value) = value {
            tags.insert(tag, value);
        }
    };
    let share = |x: &Option<Decimal>| x.map(|x| x.to_string());
    let flag = |b: &Option<bool>| b.map(|b| if b { "1" } else { "0" }.to_string());
    let time = |at: &Option<i64>, clock: Clock| -> Result<Option<String>, BrokerageError> {
        let Some(s) = *at else {
            return Ok(None);
        };
        let t = jiff::Timestamp::from_second(s)
            .map_err(|_| unsent(&format!("an algo time {s} out of range")))?;
        let (zone, form) = match clock {
            Clock::Dated => return Ok(Some(t.strftime("%Y%m%d-%H:%M:%S").to_string())),
            Clock::Eastern => ("America/New_York", "%H:%M:%S US/Eastern"),
            Clock::Utc => ("UTC", "%H:%M:%S"),
        };
        let zoned = |t: jiff::Timestamp| {
            t.in_tz(zone)
                .map_err(|e| unsent(&format!("an algo time in {zone}: {e}")))
        };
        let at = zoned(t)?;
        if at.date() != zoned(now)?.date() {
            return Err(unsent(&format!("an algo time off today ({zone})")));
        }
        Ok(Some(at.strftime(form).to_string()))
    };
    let risk = |r: &Option<RiskAversion>| {
        r.map(|r| {
            match r {
                RiskAversion::GetDone => "Get Done",
                RiskAversion::Aggressive => "Aggressive",
                RiskAversion::Neutral => "Neutral",
                RiskAversion::Passive => "Passive",
            }
            .to_string()
        })
    };
    match algo {
        Algo::Adaptive { priority } => put(
            "adaptivePriority",
            priority.map(|p| {
                match p {
                    AlgoPriority::Urgent => "Urgent",
                    AlgoPriority::Normal => "Normal",
                    AlgoPriority::Patient => "Patient",
                }
                .to_string()
            }),
        ),
        Algo::Vwap {
            max_volume_share,
            start_utc,
            end_utc,
            allow_past_end,
            no_take_liquidity,
            speed_up,
        } => {
            put("maxPctVol", share(max_volume_share));
            put("startTime", time(start_utc, window)?);
            put("endTime", time(end_utc, window)?);
            put("allowPastEndTime", flag(allow_past_end));
            put("noTakeLiq", flag(no_take_liquidity));
            put("speedUp", flag(speed_up));
        }
        Algo::Twap {
            pricing,
            start_utc,
            end_utc,
            allow_past_end,
        } => {
            put(
                "strategyType",
                pricing.map(|p| {
                    match p {
                        TwapPricing::Marketable => "Marketable",
                        TwapPricing::MatchingMidpoint => "Matching Midpoint",
                        TwapPricing::MatchingSameSide => "Matching Same Side",
                        TwapPricing::MatchingLast => "Matching Last",
                    }
                    .to_string()
                }),
            );
            put("startTime", time(start_utc, window)?);
            put("endTime", time(end_utc, window)?);
            put("allowPastEndTime", flag(allow_past_end));
        }
        Algo::PercentOfVolume {
            volume_share,
            start_utc,
            end_utc,
            no_take_liquidity,
        } => {
            put("pctVol", share(volume_share));
            put("startTime", time(start_utc, window)?);
            put("endTime", time(end_utc, window)?);
            put("noTakeLiq", flag(no_take_liquidity));
        }
        Algo::ArrivalPrice {
            max_volume_share,
            risk_aversion,
            start_utc,
            end_utc,
            force_completion,
            allow_past_end,
        } => {
            put("maxPctVol", share(max_volume_share));
            put("riskAversion", risk(risk_aversion));
            put("startTime", time(start_utc, window)?);
            put("endTime", time(end_utc, window)?);
            put("forceCompletion", flag(force_completion));
            put("allowPastEndTime", flag(allow_past_end));
        }
        Algo::ClosePrice {
            max_volume_share,
            risk_aversion,
            start_utc,
            force_completion,
        } => {
            put("maxPctVol", share(max_volume_share));
            put("riskAversion", risk(risk_aversion));
            put("startTime", time(start_utc, window)?);
            put("forceCompletion", flag(force_completion));
        }
        Algo::DarkIce {
            display_size,
            start_utc,
            end_utc,
            allow_past_end,
        } => {
            put("displaySize", share(display_size));
            put("startTime", time(start_utc, window)?);
            put("endTime", time(end_utc, window)?);
            put("allowPastEndTime", flag(allow_past_end));
        }
        Algo::Ad {
            component_size,
            interval_secs,
            randomize_time,
            randomize_size,
            give_up,
            catch_up,
            wait_for_fill,
            start_utc,
            end_utc,
        } => {
            put("componentSize", share(component_size));
            put("timeBetweenOrders", interval_secs.map(|n| n.to_string()));
            put("randomizeTime20", flag(randomize_time));
            put("randomizeSize55", flag(randomize_size));
            put("giveUp", give_up.map(|n| n.to_string()));
            put("catchUp", flag(catch_up));
            put("waitForFill", flag(wait_for_fill));
            put("activeTimeStart", time(start_utc, Clock::Utc)?);
            put("activeTimeEnd", time(end_utc, Clock::Utc)?);
        }
        Algo::AccuDistr {
            component_size,
            interval_secs,
            start_utc,
            end_utc,
            slice_order,
        } => {
            put("componentSize", share(component_size));
            put("timeBetweenOrders", interval_secs.map(|n| n.to_string()));
            put("activeTimeStart", time(start_utc, Clock::Utc)?);
            put("activeTimeEnd", time(end_utc, Clock::Utc)?);
            put(
                "activeTimeTz",
                (start_utc.is_some() || end_utc.is_some()).then(|| "UTC".to_string()),
            );
            put(
                "routeOrderType",
                slice_order.map(|o| {
                    match o {
                        SliceOrder::Limit => "LMT",
                        SliceOrder::Market => "MKT",
                        SliceOrder::Relative => "REL",
                    }
                    .to_string()
                }),
            );
        }
        Algo::PctVolPx {
            volume_share,
            volume_share_change,
            min_volume_share,
            max_volume_share,
            start_utc,
            end_utc,
            no_take_liquidity,
        } => {
            put("pctVol", share(volume_share));
            put("deltaPctVol", share(volume_share_change));
            put("minPctVol4Px", share(min_volume_share));
            put("maxPctVol4Px", share(max_volume_share));
            put("startTime", time(start_utc, window)?);
            put("endTime", time(end_utc, window)?);
            put("noTakeLiq", flag(no_take_liquidity));
        }
        Algo::PctVolSz {
            start_volume_share,
            end_volume_share,
            start_utc,
            end_utc,
            no_take_liquidity,
        }
        | Algo::PctVolTm {
            start_volume_share,
            end_volume_share,
            start_utc,
            end_utc,
            no_take_liquidity,
        } => {
            put("startPctVol", share(start_volume_share));
            put("endPctVol", share(end_volume_share));
            put("startTime", time(start_utc, window)?);
            put("endTime", time(end_utc, window)?);
            put("noTakeLiq", flag(no_take_liquidity));
        }
        Algo::BalanceImpactRisk {
            max_volume_share,
            risk_aversion,
            force_completion,
        } => {
            put("maxPctVol", share(max_volume_share));
            put("riskAversion", risk(risk_aversion));
            put("forceCompletion", flag(force_completion));
        }
        Algo::MinImpact { max_volume_share } => put("maxPctVol", share(max_volume_share)),
    }
    let strategy = STRATEGIES
        .iter()
        .find(|(word, _)| *word == algo.strategy())
        .map(|(_, ib)| ib.to_string())
        .ok_or_else(|| unsent(&format!("{} has no IB strategy", algo.strategy())))?;
    let tags = tags
        .into_iter()
        .map(|(tag, value)| TagValue {
            tag: tag.to_string(),
            value,
        })
        .collect();
    Ok((strategy, tags))
}

/// `peg` onto `order` by route. On IBKRATS a `best` or `mid` peg is IB's
/// `PEG BEST`/`PEG MID`, not held, capped at the limit, its offsets and sizes
/// IB's IBKRATS fields; elsewhere `best` is `REL`, `mid` `MIDPRICE` (no
/// offset) or `PEG MID` (an amount, capped at the limit), `market` `PEG MKT`,
/// `best_passive` `PASSV REL` and `bench` `PEG BENCH` on `symbol`'s conid,
/// each amount in `aux_price` (`order_builder`: `pegged_to_market`,
/// `relative_pegged_to_primary`, `passive_relative`, `pegged_to_midpoint`,
/// `peg_best_order`, `peg_mid_order`, `PeggedToBenchmark`).
async fn pegged(
    order: &mut Order,
    peg: &Peg,
    c: &Constraints,
    exec: &Exec,
    resolver: &Resolver,
) -> Result<(), BrokerageError> {
    let refused = |what: &str| Err(unsent(&format!("peg {} {what}", peg.wire())));
    let limited = matches!(exec, Exec::Limit(_));
    if !limited && !matches!(exec, Exec::Market) {
        return refused(&format!("on {}", exec.order_word().wire()));
    }
    let ats = c.route.as_deref() == Some("IBKRATS");
    let only_ats = [
        ("peg_offset_half", c.peg_offset_half.is_some()),
        ("peg_min_qty", c.peg_min_qty.is_some()),
        ("peg_compete_size", c.peg_compete_size.is_some()),
    ];
    let ats_peg = ats && matches!(peg, Peg::Best | Peg::Mid);
    if let Some((word, _)) = only_ats.iter().find(|(_, set)| *set && !ats_peg) {
        return refused(&format!("with {word} off IBKRATS"));
    }
    let amount = match c.peg_offset {
        None => None,
        Some(Offset::Amount(amount)) => Some(amount),
        Some(Offset::Percent(_)) if matches!(peg, Peg::Best) && !ats => None,
        Some(Offset::Percent(_)) => return refused("with a percent peg_offset"),
    };
    let f = |px: Decimal| px.to_f64();
    let order_type = match peg {
        Peg::Best | Peg::Mid if ats => {
            if !limited {
                return refused("on IBKRATS without a limit");
            }
            order.not_held = true;
            order.min_trade_qty = c
                .peg_min_qty
                .map(|min| int("peg_min_qty", min))
                .transpose()?;
            if matches!(peg, Peg::Best) {
                if c.peg_offset_half.is_some() {
                    return refused("with peg_offset_half");
                }
                let Some(size) = c.peg_compete_size else {
                    return refused("on IBKRATS without peg_compete_size");
                };
                order.min_compete_size = Some(int("peg_compete_size", size)?);
                order.compete_against_best_offset = amount.and_then(f);
                "PEG BEST"
            } else {
                if c.peg_compete_size.is_some() {
                    return refused("with peg_compete_size");
                }
                order.mid_offset_at_whole = amount.and_then(f);
                order.mid_offset_at_half = c.peg_offset_half.and_then(f);
                "PEG MID"
            }
        }
        Peg::Best => {
            match c.peg_offset {
                Some(Offset::Percent(pct)) => order.percent_offset = f(pct),
                _ => order.aux_price = Some(amount.and_then(f).unwrap_or_default()),
            }
            "REL"
        }
        Peg::Mid if !limited => return refused("without a limit"),
        Peg::Mid => match amount {
            None => "MIDPRICE",
            Some(amount) => {
                order.aux_price = f(amount);
                "PEG MID"
            }
        },
        Peg::Market | Peg::BestPassive => {
            order.aux_price = Some(amount.and_then(f).unwrap_or_default());
            if matches!(peg, Peg::Market) {
                "PEG MKT"
            } else {
                "PASSV REL"
            }
        }
        Peg::Bench {
            symbol,
            start,
            reference,
            change,
            reference_change,
            decrease,
        } => {
            if amount.is_some() {
                return refused("with a peg_offset");
            }
            order.reference_contract_id = resolver.resolve(&untyped(symbol)?).await?.contract_id;
            order.reference_exchange = "SMART".into();
            order.starting_price = f(*start);
            order.stock_ref_price = f(*reference);
            order.pegged_change_amount = f(*change);
            order.reference_change_amount = f(*reference_change);
            order.is_pegged_change_amount_decrease = *decrease;
            "PEG BENCH"
        }
    };
    order.order_type = order_type_of(order_type);
    Ok(())
}

/// A scale ladder onto a limit.
fn scaled(order: &mut Order, scale: &Scale, exec: &Exec) -> Result<(), BrokerageError> {
    if !matches!(exec, Exec::Limit(_)) {
        return Err(unsent(&format!("scale on {}", exec.order_word().wire())));
    }
    let n = |word: &str, n: Option<u32>| n.map(|n| int(word, n)).transpose();
    order.scale_init_level_size = n("scale.level_size", Some(scale.level_size))?;
    order.scale_subs_level_size = n("scale.sub_level_size", scale.sub_level_size)?;
    order.scale_price_increment = scale.increment.to_f64();
    order.scale_price_adjust_value = scale.adjust_value.and_then(|v| v.to_f64());
    order.scale_price_adjust_interval =
        n("scale.adjust_interval_secs", scale.adjust_interval_secs)?;
    order.scale_profit_offset = scale.profit_offset.and_then(|v| v.to_f64());
    order.scale_auto_reset = scale.auto_reset;
    order.scale_init_position = n("scale.init_position", scale.init_position)?;
    order.scale_init_fill_qty = n("scale.init_fill_qty", scale.init_fill_qty)?;
    order.scale_random_percent = scale.random_percent;
    Ok(())
}

/// One rule as IB's condition.
async fn condition(rule: &Rule, resolver: &Resolver) -> Result<OrderCondition, BrokerageError> {
    let is_conjunction = rule.join() == Join::And;
    Ok(match rule {
        Rule::Price(r) => OrderCondition::Price(PriceCondition {
            contract_id: resolver.resolve(&untyped(&r.symbol)?).await?.contract_id,
            exchange: "SMART".into(),
            price: r.price.to_f64().unwrap_or_default(),
            trigger_method: r.trigger.map_or(TriggerMethod::Default, trigger_method),
            is_more: at_or_beyond(r.predicate)?,
            is_conjunction,
        }),
        Rule::Volume(r) => OrderCondition::Volume(VolumeCondition {
            contract_id: resolver.resolve(&untyped(&r.symbol)?).await?.contract_id,
            exchange: "SMART".into(),
            volume: int("activate_volume", r.volume)?,
            is_more: at_or_beyond(r.predicate)?,
            is_conjunction,
        }),
        Rule::Change(r) => OrderCondition::PercentChange(PercentChangeCondition {
            contract_id: resolver.resolve(&untyped(&r.symbol)?).await?.contract_id,
            exchange: "SMART".into(),
            percent: r.percent.to_f64().unwrap_or_default(),
            is_more: at_or_beyond(r.predicate)?,
            is_conjunction,
        }),
        Rule::Margin(r) => OrderCondition::Margin(MarginCondition {
            percent: int("activate_margin", r.cushion)?,
            is_more: at_or_beyond(r.predicate)?,
            is_conjunction,
        }),
        Rule::Fill(r) => OrderCondition::Execution(ExecutionCondition {
            symbol: r.symbol.clone(),
            security_type: Some(
                security_type(r.class).ok_or_else(|| unsent("a fill rule on forex"))?,
            ),
            exchange: "SMART".into(),
            is_conjunction,
        }),
    })
}

/// IB's `is_more`: at or above for `gte`, at or below for `lte`.
fn at_or_beyond(predicate: Predicate) -> Result<bool, BrokerageError> {
    match predicate {
        Predicate::Gte => Ok(true),
        Predicate::Lte => Ok(false),
        Predicate::Gt | Predicate::Lt => Err(unsent(
            "a strict predicate: IB holds gte or lte, at or beyond",
        )),
    }
}

fn trigger_method(trigger: Trigger) -> TriggerMethod {
    match trigger {
        Trigger::DoubleBidAsk => TriggerMethod::DoubleBidAsk,
        Trigger::Last => TriggerMethod::Last,
        Trigger::DoubleLast => TriggerMethod::DoubleLast,
        Trigger::BidAsk => TriggerMethod::BidAsk,
        Trigger::LastOrBidAsk => TriggerMethod::LastOrBidAsk,
        Trigger::Midpoint => TriggerMethod::Midpoint,
    }
}

/// IB's security type for a fill rule's class; `None` for forex, unread yet.
fn security_type(class: InstrumentClass) -> Option<SecurityType> {
    Some(match class {
        InstrumentClass::Equity => SecurityType::Stock,
        InstrumentClass::Index => SecurityType::Index,
        InstrumentClass::Future => SecurityType::Future,
        InstrumentClass::Option => SecurityType::Option,
        InstrumentClass::Crypto => SecurityType::Crypto,
        InstrumentClass::FutureOption => SecurityType::FuturesOption,
        InstrumentClass::Forex => return None,
    })
}

/// IB's `int` field, or unsent naming the word it overflows.
fn int(word: &str, n: u32) -> Result<i32, BrokerageError> {
    i32::try_from(n).map_err(|_| unsent(&format!("{word} {n}")))
}

/// IB's order types a peg sends.
const PEGGED: [&str; 7] = [
    "MIDPRICE",
    "REL",
    "PEG MID",
    "PEG BEST",
    "PEG MKT",
    "PASSV REL",
    "PEG BENCH",
];

/// The `Constraints` words an IB order carries, and `adjust` on a stop
/// member, as an open-order read echoes them (`route` rides the contract, not
/// the order).
#[must_use]
pub fn echoed(order: &Order) -> Vec<ConstraintWord> {
    let has = |word| match word {
        ConstraintWord::AllOrNone => order.all_or_none,
        ConstraintWord::Activate => condition_of(order, |c| matches!(c, OrderCondition::Price(_))),
        ConstraintWord::ActivateVolume => {
            condition_of(order, |c| matches!(c, OrderCondition::Volume(_)))
        }
        ConstraintWord::ActivateChange => {
            condition_of(order, |c| matches!(c, OrderCondition::PercentChange(_)))
        }
        ConstraintWord::ActivateMargin => {
            condition_of(order, |c| matches!(c, OrderCondition::Margin(_)))
        }
        ConstraintWord::ActivateFill => {
            condition_of(order, |c| matches!(c, OrderCondition::Execution(_)))
        }
        ConstraintWord::ActivateAt => condition_of(order, |c| matches!(c, OrderCondition::Time(_))),
        ConstraintWord::Trigger => {
            order.trigger_method != TriggerMethod::Default
                || condition_of(
                    order,
                    |c| matches!(c, OrderCondition::Price(p) if p.trigger_method != TriggerMethod::Default),
                )
        }
        ConstraintWord::RulesCancel => order.conditions_cancel_order,
        ConstraintWord::RulesOutsideRth => order.conditions_ignore_rth,
        ConstraintWord::Route
        | ConstraintWord::AddLiquidity
        | ConstraintWord::BookOnly
        | ConstraintWord::DoNotReduce
        | ConstraintWord::TaxLot
        | ConstraintWord::ActivationPrice
        | ConstraintWord::StopLink
        | ConstraintWord::LimitLink
        | ConstraintWord::AllShares
        | ConstraintWord::CrossExpiry => false,
        ConstraintWord::Peg => PEGGED.contains(&type_code(&order.order_type)),
        ConstraintWord::PegOffset => {
            let set = |x: Option<f64>| x.is_some_and(|x| x != 0.0);
            let aux = matches!(
                type_code(&order.order_type),
                "REL" | "PEG MID" | "PEG MKT" | "PASSV REL"
            ) && set(order.aux_price);
            PEGGED.contains(&type_code(&order.order_type))
                && (aux
                    || set(order.percent_offset)
                    || set(order.compete_against_best_offset)
                    || set(order.mid_offset_at_whole))
        }
        ConstraintWord::PegOffsetHalf => order.mid_offset_at_half.is_some(),
        ConstraintWord::PegMinQty => order.min_trade_qty.is_some_and(|n| n > 0),
        ConstraintWord::PegCompeteSize => order.min_compete_size.is_some_and(|n| n > 0),
        ConstraintWord::Scale => order.scale_price_increment.is_some_and(|x| x > 0.0),
        ConstraintWord::Algo => !order.algo_strategy.is_empty(),
        ConstraintWord::Adjust => order.adjusted_order_type.is_some(),
        ConstraintWord::Oca => matches!(
            order.oca_type,
            OcaType::ReduceWithBlock | OcaType::ReduceWithoutBlock
        ),
        ConstraintWord::ShowOnly => order.display_size.is_some_and(|n| n > 0),
        ConstraintWord::NonDisplay => order.hidden,
        ConstraintWord::DiscretionaryPrice => order.discretionary_amt > 0.0,
        ConstraintWord::DiscretionaryToLimit => order.discretionary_up_to_limit_price,
        ConstraintWord::MinQty => order.min_qty.is_some_and(|n| n > 0),
        ConstraintWord::SweepToFill => order.sweep_to_fill,
        ConstraintWord::NotHeld => order.not_held,
        ConstraintWord::Active => {
            !order.active_start_time.is_empty() || !order.active_stop_time.is_empty()
        }
        ConstraintWord::Inactive => order.deactivate,
        ConstraintWord::RandomizeSize => order.randomize_size,
        ConstraintWord::RandomizePrice => order.randomize_price,
        ConstraintWord::PriceMgmt => order.use_price_mgmt_algo == Some(true),
        ConstraintWord::MarketableToBbo => order.route_marketable_to_bbo == Some(true),
        ConstraintWord::ImbalanceOnly => order.imbalance_only,
        ConstraintWord::PostToAts => order.post_to_ats.is_some_and(|n| n > 0),
        ConstraintWord::DurationSecs => order.duration.is_some_and(|n| n > 0),
        ConstraintWord::Block => order.block_order,
        // It rides the hedge child, IB's delta hedge on the option.
        ConstraintWord::DeltaHedge => order.hedge_type == "D",
    };
    ConstraintWord::ALL
        .into_iter()
        .filter(|w| has(*w))
        .collect()
}

fn condition_of(order: &Order, kind: impl Fn(&OrderCondition) -> bool) -> bool {
    order.conditions.iter().any(kind)
}

fn decimal(x: f64) -> Decimal {
    Decimal::from_f64(x).unwrap_or_default()
}

/// The terms as IB holds them: the limit of every type priced by one (a peg's
/// cap, an auction's price and a combo's signed net included), a stop's or a
/// touched order's trigger or a trail's stop, and a vol order's volatility.
fn asked_of(symbol: &str, contract: &Contract, order: &Order) -> Asked {
    let priced = |p: Option<f64>| p.and_then(Decimal::from_f64);
    let limit = match type_code(&order.order_type) {
        "LMT" | "STP LMT" | "LOC" | "LIT" | "MTL" => priced(order.limit_price),
        pegged if PEGGED.contains(&pegged) => priced(order.limit_price),
        _ => None,
    };
    let stop = match type_code(&order.order_type) {
        "STP" | "STP LMT" | "MIT" | "LIT" => priced(order.aux_price),
        "TRAIL" | "TRAIL LIMIT" => priced(order.trail_stop_price),
        _ => None,
    };
    Asked {
        symbol: symbol.to_string(),
        side: match order.action {
            Action::Buy => Side::Buy,
            Action::Sell | Action::SellShort | Action::SellLong => Side::Sell,
        },
        qty: decimal(order.total_quantity),
        limit,
        stop,
        tif: match order.tif {
            // An auction is Day in Taji's words.
            IbTimeInForce::Day | IbTimeInForce::OnOpen | IbTimeInForce::Auction => Some(Tif::Day),
            IbTimeInForce::GoodTillCanceled => Some(Tif::Gtc),
            IbTimeInForce::ImmediateOrCancel => Some(Tif::Ioc),
            IbTimeInForce::FillOrKill => Some(Tif::Fok),
            IbTimeInForce::DayTillCanceled => Some(Tif::Dtc),
            IbTimeInForce::GoodTillCrossing => Some(Tif::Gtx),
            // A duration goes dateless (10273): IB echoes its seconds, not when they began, so
            // the instant read is the latest the order can still work.
            IbTimeInForce::GoodTillDate => good_till(&order.good_till_date)
                .or_else(|| {
                    order.duration.filter(|n| *n > 0).map(|n| {
                        GoodTill::At(
                            taji_plugin::clock::now() + jiff::SignedDuration::from_secs(n.into()),
                        )
                    })
                })
                .map(Tif::Gtd),
            IbTimeInForce::Minutes => Some(Tif::Minutes),
            IbTimeInForce::Unknown(_) => None,
        },
        group: Vec::new(),
        algo: STRATEGIES
            .iter()
            .find(|(_, ib)| *ib == order.algo_strategy)
            .map(|(word, _)| (*word).to_string()),
        volatility: (order.order_type == Some(OrderType::Volatility))
            .then(|| order.volatility.and_then(Decimal::from_f64))
            .flatten()
            .map(|pct| pct / Decimal::ONE_HUNDRED),
        // IB sets `openClose` for institutional accounts only; a combo's legs state none.
        effect: match (&contract.security_type, &order.open_close) {
            (
                Some(SecurityType::Option | SecurityType::FuturesOption),
                Some(OrderOpenClose::Open),
            ) => Some(PositionIntentEffect::Open),
            (
                Some(SecurityType::Option | SecurityType::FuturesOption),
                Some(OrderOpenClose::Close),
            ) => Some(PositionIntentEffect::Close),
            _ => None,
        },
        legs: Vec::new(),
        net: None,
        fixed: None,
    }
}

/// IB's `good_till_date` echo: `yyyymmdd-HH:MM:SS` in UTC, or
/// `yyyymmdd HH:MM:SS <zone>` in any zone, a date's 16:00 New York reading as
/// that date. With no zone the instant is the Gateway's own local time, which
/// Taji cannot know, so the date alone is read.
fn good_till(echo: &str) -> Option<GoodTill> {
    let date = jiff::civil::Date::strptime("%Y%m%d", echo.get(..8)?).ok()?;
    let rest = echo.get(8..).unwrap_or_default();
    let (time, zone) = if let Some(time) = rest.strip_prefix('-') {
        (time, "UTC")
    } else {
        let mut words = rest.split_whitespace();
        match (words.next(), words.next()) {
            (Some(time), Some(zone)) => (time, zone),
            (None, _) => return Some(GoodTill::Date(date)),
            // A time without its zone names no instant.
            _ => return None,
        }
    };
    let time = jiff::civil::Time::strptime("%H:%M:%S", time).ok()?;
    let at = date
        .to_datetime(time)
        .to_zoned_datetime(crate::data::tz(zone).ok()?)
        .ok()?
        .timestamp();
    let close = date
        .at(16, 0, 0, 0)
        .in_tz("America/New_York")
        .ok()
        .map(|z| z.timestamp());
    Some(if close == Some(at) {
        GoodTill::Date(date)
    } else {
        GoodTill::At(at)
    })
}

/// `Inactive` on an order placed deactivated that IB spoke no words on is IB
/// holding it, not working it: `PreSubmitted`, open and cancellable. Applied
/// where a status meets the book's own `why`, never to a list row alone.
fn held(order: &Order, status: &OrderStatusKind, refused: bool) -> OrderStatusKind {
    match status {
        OrderStatusKind::Inactive if order.deactivate && !refused => OrderStatusKind::PreSubmitted,
        other => other.clone(),
    }
}

/// A completed row IB refused lists as `Cancelled`, its words in
/// `completed_status` ("Rejected by System:\n…"): it reads rejected.
fn tracked_of(data: &OrderData, spelled: &HashMap<i32, String>) -> Tracked {
    let words = &data.order_state.completed_status;
    let refused = words.starts_with("Rejected") && data.order.filled_quantity == 0.0;
    Tracked {
        ib_id: data.order.order_id.max(0),
        perm_id: data.order.perm_id,
        asked: asked_of(
            &spelled
                .get(&data.contract.contract_id)
                .cloned()
                .unwrap_or_else(|| instrument(&data.contract)),
            &data.contract,
            &data.order,
        ),
        status: if refused {
            OrderStatusKind::Inactive
        } else {
            data.order_state.status.clone()
        },
        filled: data.order.filled_quantity,
        executions: Vec::new(),
        sent: data.order.clone(),
        contract: data.contract.clone(),
        why: refused.then(|| words.replace('\n', " ")),
        spoke_at: None,
        acked_at: None,
        erred: false,
        hold: None,
        replacing: None,
        unechoed: None,
        modified: None,
        inferred: false,
        combo_fills: HashMap::new(),
        legs: HashMap::new(),
        leg_names: HashMap::new(),
    }
}

/// What a contract's orders and fills are journaled on: an option's OCC, a
/// dated future's or its option's Taji spelling (its symbol is the root), else
/// its Taji symbol (a pair's, or a combo's underlying).
fn instrument(contract: &Contract) -> String {
    occ_of(contract).unwrap_or_else(|| match contract.security_type {
        Some(SecurityType::Future | SecurityType::FuturesOption) => spell(contract),
        _ => taji_symbol(contract),
    })
}

/// What a placed member reads as: a combo its Taji underlying (`SPXW`, where
/// the BAG carries IB's `SPX`), a future or future option the intent's own
/// contract (its ownership is keyed on it), anything else its contract.
fn asked_symbol(intent: &OrderIntent, contract: &Contract) -> String {
    match (&intent.kind, intent.kind.instrument()) {
        (OrderKind::Spread { legs, .. }, _) if intent.kind.class() == InstrumentClass::Future => {
            spread_symbol(contract, legs)
        }
        (
            OrderKind::Spread { .. },
            Instrument::Option {
                root: underlying, ..
            },
        ) => underlying.clone(),
        (_, instrument @ (Instrument::Future { .. } | Instrument::FutureOption { .. })) => {
            instrument.id()
        }
        _ => instrument(contract),
    }
}
/// A future spread as its root and its legs as the intent spells them, each
/// signed by its side, a ratio past 1 before the contract: `MNQ +MNQZ26
/// -MNQH27`.
fn spread_symbol(
    contract: &Contract,
    legs: &[taji_plugin::vendor::brokerage::intent::Leg],
) -> String {
    let legs: Vec<String> = legs
        .iter()
        .map(|leg| {
            let sign = match leg.side {
                Side::Buy => '+',
                Side::Sell => '-',
            };
            let ratio = if leg.ratio > 1 {
                leg.ratio.to_string()
            } else {
                String::new()
            };
            format!("{sign}{ratio}{}", leg.instrument.id())
        })
        .collect();
    format!("{} {}", contract.symbol, legs.join(" "))
}

/// The executions whose commission IB has reported, or never will. A fill is
/// journaled once per execution id, so one is shown only when it is whole.
fn landed(t: &Tracked, fees: &HashMap<String, Option<Decimal>>) -> Vec<Execution> {
    t.executions
        .iter()
        .filter_map(|e| {
            let fee = fees.get(e.execution_id.as_ref()?)?;
            Some(Execution {
                fee: *fee,
                ..e.clone()
            })
        })
        .collect()
}

fn landed_qty(t: &Tracked, fees: &HashMap<String, Option<Decimal>>) -> f64 {
    landed(t, fees)
        .iter()
        .map(|e| e.quantity.to_f64().unwrap_or_default())
        .sum()
}

/// IB is done with it, every share it filled has landed as an execution (a
/// combo's on each leg, by its ratio), and no execution it holds still waits
/// for its commission.
fn settled(t: &Tracked, fees: &HashMap<String, Option<Decimal>>) -> bool {
    let whole = if t.contract.security_type == Some(SecurityType::Spread) {
        t.contract.combo_legs.iter().all(|leg| {
            let landed: f64 = landed(t, fees)
                .iter()
                .filter(|e| {
                    e.execution_id
                        .as_ref()
                        .and_then(|id| t.legs.get(id))
                        .is_some_and(|(conid, ..)| *conid == leg.contract_id)
                })
                .map(|e| e.quantity.to_f64().unwrap_or_default())
                .sum();
            landed + 1e-9 >= t.filled * f64::from(leg.ratio)
        })
    } else {
        landed_qty(t, fees) + 1e-9 >= t.filled
    };
    t.status.is_terminal()
        && whole
        && t.hold.is_none_or(|at| tokio::time::Instant::now() >= at)
        && t.executions.iter().all(|e| {
            e.execution_id
                .as_ref()
                .is_some_and(|id| fees.contains_key(id))
        })
}

/// IB's status in reconcile's `map_broker_terminal` vocabulary: its terminal words only once the
/// fills behind them have landed (a terminal read with a missing execution
/// would journal the order done without it), `terminal_partial` for an
/// `Inactive` one over a fill (a rejection cannot have executed), IB's own word
/// lowercased while it is working, `pendingsubmit` for `ApiPending` and
/// `unknown` for a word this ibapi does not model.
fn state_word(t: &Tracked, fees: &HashMap<String, Option<Decimal>>) -> String {
    let partly = t.filled > 0.0;
    if settled(t, fees) {
        return match &t.status {
            OrderStatusKind::Filled => "filled",
            OrderStatusKind::Inactive if partly => "terminal_partial",
            OrderStatusKind::Inactive => "rejected",
            _ => "canceled",
        }
        .into();
    }
    match &t.status {
        _ if partly => "partially_filled".into(),
        OrderStatusKind::ApiPending => "pendingsubmit".into(),
        OrderStatusKind::Unknown(_) => "unknown".into(),
        // Terminal with its fills still in flight.
        s if s.is_terminal() => "submitted".into(),
        other => other.as_str().to_lowercase(),
    }
}

fn snapshot(key: &str, t: &Tracked, fees: &HashMap<String, Option<Decimal>>) -> OrderSnapshot {
    OrderSnapshot {
        order_id: key.to_string(),
        native_id: native(t),
        ref_id: Some(key.to_string()),
        state: state_word(t, fees),
        cancelable: t.status.is_active(),
        legs: legs_of(t, fees),
        asked: Some(t.asked.clone()),
        why: said(t),
    }
}

/// IB's perm id, once IB named it.
fn native(t: &Tracked) -> Option<String> {
    (t.perm_id != 0).then(|| t.perm_id.to_string())
}

/// IB's cumulative filled quantity on a lone contract's order: `orderStatus`'s
/// `filled`, "number of filled positions" (interactivebrokers.github.io/tws-api/interfaceIBApi_1_1EWrapper.html#a27ec36f07dff982f50968c8a8887d676,
/// fetched 2026-12-01). A combo's counts the BAG, not a leg.
fn cumulative(t: &Tracked) -> Option<Decimal> {
    (t.contract.security_type != Some(SecurityType::Spread)).then(|| decimal(t.filled))
}

/// The order's one leg, or a combo's legs that have landed executions, each on
/// its contract.
fn legs_of(t: &Tracked, fees: &HashMap<String, Option<Decimal>>) -> Vec<LegState> {
    let executions = landed(t, fees);
    if t.contract.security_type != Some(SecurityType::Spread) {
        return vec![LegState {
            instrument_id: t.asked.symbol.clone(),
            side: t.asked.side,
            executions,
            role: None,
            order_id: None,
            state: None,
            tranche: None,
            price: None,
            filled: cumulative(t),
            limit: None,
        }];
    }
    let mut legs: Vec<LegState> = Vec::new();
    for e in executions {
        let Some((_, occ, side)) = e.execution_id.as_ref().and_then(|id| t.legs.get(id)) else {
            continue;
        };
        match legs.iter_mut().find(|l| l.instrument_id == *occ) {
            Some(leg) => leg.executions.push(e),
            None => legs.push(LegState {
                instrument_id: occ.clone(),
                side: *side,
                executions: vec![e],
                role: None,
                order_id: None,
                state: None,
                tranche: None,
                price: None,
                filled: None,
                limit: None,
            }),
        }
    }
    legs
}

/// Schwab's durations, which IB has none of.
const fn schwab_tif(word: TifWord) -> bool {
    matches!(
        word,
        TifWord::EndOfWeek | TifWord::EndOfMonth | TifWord::NextEndOfMonth
    )
}

/// IB's words on an order it refused; an acked order's notice is not one.
fn said(t: &Tracked) -> Option<String> {
    matches!(t.status, OrderStatusKind::Inactive)
        .then(|| t.why.clone())
        .flatten()
}

/// What this adapter sends: every equity shape Taji has a word for but the
/// pre-open auction, in every session, in dollars or fractions on a market or
/// limit; every option shape, whole contracts, combos and index roots
/// included; a dated future's five shapes, three groups and calendar `BAG`,
/// and its option's five shapes and three groups; a crypto pair's market and
/// limit on ioc or IB's five-minute life. What paper refused outright is left
/// out; a constraint word it discarded on a route (201) stays, since a live
/// route may take it. Of shorting, a future's alone is measured.
#[must_use]
pub fn ibkr_capabilities() -> CapabilityMatrix {
    let future = AssetCapability {
        trade: true,
        data: true,
        // A calendar as one `BAG`.
        multi_leg: true,
        index_underlyings: false,
        orders: OrderCoverage {
            kinds: vec![
                OrderWord::Market,
                OrderWord::Limit,
                OrderWord::Stop,
                OrderWord::StopLimit,
                OrderWord::TrailingStop,
                // Paper refused 321, 2026-10-01 (tests/live.rs future_trailing_stop_limit).
                OrderWord::Mit,
                OrderWord::Bracket,
                OrderWord::Oto,
                OrderWord::Oco,
                OrderWord::MultiLeg,
            ],
            // Paper refused FOK on CME (201, 2026-09-30).
            tifs: vec![TifWord::Day, TifWord::Gtc, TifWord::Gtd, TifWord::Ioc],
            sessions: SessionSet::regular_only(),
            // Paper 2026-09-30, `plugins/ibkr/scripts/ibkr_walk.py future_order` step 16: a bare
            // SELL 1 MNQZ26 with nothing held read net -1.
            short: Tri::Yes,
            constraints: ConstraintWord::ALL
                .into_iter()
                .filter(|word| future_word(*word))
                .collect(),
            ..OrderCoverage::default()
        },
    };
    let mut future_option = future.clone();
    future_option.multi_leg = false;
    future_option.orders.short = Tri::Unverified;
    future_option
        .orders
        .kinds
        .retain(|w| *w != OrderWord::MultiLeg);
    CapabilityMatrix {
        equity: AssetCapability {
            trade: true,
            data: true,
            multi_leg: false,
            index_underlyings: false,
            orders: OrderCoverage {
                kinds: vec![
                    OrderWord::Market,
                    OrderWord::Limit,
                    OrderWord::Stop,
                    OrderWord::StopLimit,
                    OrderWord::TrailingStop,
                    OrderWord::Moc,
                    OrderWord::Moo,
                    OrderWord::Loo,
                    OrderWord::Loc,
                    OrderWord::Bracket,
                    OrderWord::Oto,
                    OrderWord::Oco,
                    OrderWord::TrailingStopLimit,
                    OrderWord::Mit,
                    OrderWord::Lit,
                    OrderWord::Mtl,
                ],
                // Paper refused AUC and FOK on a SMART stock (201) and GTX
                // (10052), 2026-09-30; `minutes` is a crypto limit's alone.
                tifs: TifWord::ALL
                    .into_iter()
                    .filter(|t| {
                        !matches!(t, TifWord::Fok | TifWord::Gtx | TifWord::Minutes)
                            && !schwab_tif(*t)
                    })
                    .collect(),
                sessions: SessionSet::all(),
                // Whole shares at the limit or ref price; IB refuses `cashQty`
                // (10244) and a fractional size (10243), paper 2026-10-01.
                notional: true,
                fractional: false,
                short: Tri::Unverified,
                // IB has no add-liquidity or book-only flag; block and the
                // delta hedge are option words. Paper's 201 discarded ISLAND
                // non-display, marketable-to-BBO and both IBKRATS pegs
                // (`plugins/ibkr/README.md`, 2026-09-30); live may route them.
                constraints: ConstraintWord::ALL
                    .into_iter()
                    .filter(|word| {
                        !word.declared_only()
                            && !matches!(
                                word,
                                ConstraintWord::AddLiquidity
                                | ConstraintWord::BookOnly
                                | ConstraintWord::Block
                                | ConstraintWord::DeltaHedge
                                | ConstraintWord::CrossExpiry
                                // Paper refused 10302, 2026-10-01 (tests/live.rs equity_peg_min_qty).
                                | ConstraintWord::PegMinQty
                            )
                    })
                    .collect(),
            },
        },
        option: AssetCapability {
            trade: true,
            data: true,
            multi_leg: true,
            index_underlyings: true,
            orders: OrderCoverage {
                kinds: vec![
                    OrderWord::Market,
                    OrderWord::Limit,
                    OrderWord::Stop,
                    OrderWord::StopLimit,
                    OrderWord::TrailingStop,
                    OrderWord::Vol,
                    OrderWord::Bracket,
                    OrderWord::Oto,
                    OrderWord::Oco,
                    OrderWord::MultiLeg,
                ],
                // Paper refused GTX on an option (10052, 2026-09-30).
                tifs: TifWord::ALL
                    .into_iter()
                    .filter(|t| !matches!(t, TifWord::Gtx | TifWord::Minutes) && !schwab_tif(*t))
                    .collect(),
                sessions: SessionSet {
                    h24: false,
                    ..SessionSet::all()
                },
                short: Tri::Unverified,
                // What IB's builders send on OPT; an option kind has no `oca`.
                // Paper refused not held (10297) and sweep to fill (10267) on
                // OPT, 2026-09-30 and 2026-10-01; a cross-expiry BAG is
                // unmeasured on OPT (`plugins/ibkr/README.md`).
                constraints: ConstraintWord::ALL
                    .into_iter()
                    .filter(|word| {
                        !word.stock_only()
                            && !word.declared_only()
                            && !matches!(
                                word,
                                ConstraintWord::Oca
                                    | ConstraintWord::NotHeld
                                    | ConstraintWord::SweepToFill
                                    | ConstraintWord::CrossExpiry
                            )
                    })
                    .collect(),
                ..OrderCoverage::default()
            },
        },
        future,
        future_option,
        // The crypto page's two; the router reads these, so an undeclared tif never lands here.
        crypto: AssetCapability {
            trade: true,
            data: true,
            multi_leg: false,
            index_underlyings: false,
            orders: OrderCoverage {
                kinds: vec![OrderWord::Market, OrderWord::Limit],
                tifs: vec![TifWord::Ioc, TifWord::Minutes],
                sessions: SessionSet::all(),
                notional: true,
                fractional: true,
                // IB's Paxos risk disclosure (form 4249) prohibits short sales.
                short: Tri::No,
                ..OrderCoverage::default()
            },
        },
    }
}

/// A word IB's builders send on FUT: an option's words less the pegs, the
/// scale ladder and the option-only ones, `show_only` added; a future group
/// has no `oca`. Which algo is [`future_algo`]'s.
fn future_word(word: ConstraintWord) -> bool {
    (!word.stock_only() || word == ConstraintWord::ShowOnly)
        && !word.declared_only()
        && !matches!(
            word,
            ConstraintWord::Peg
                | ConstraintWord::PegOffset
                | ConstraintWord::Scale
                | ConstraintWord::Block
                | ConstraintWord::DeltaHedge
                | ConstraintWord::Oca
                // IB keeps an active window to a scale or AD order; a future's under AD is unmeasured.
                | ConstraintWord::Active
                // Paper refused 10257, 2026-10-01 (tests/live.rs future_all_or_none).
                | ConstraintWord::AllOrNone
                // Paper refused 10256, 2026-10-01 (tests/live.rs future_min_qty).
                | ConstraintWord::MinQty
                // Paper refused 10297, 2026-10-01 (tests/live.rs future_not_held).
                | ConstraintWord::NotHeld
                // Paper refused 10267, 2026-10-01 (tests/live.rs future_sweep_to_fill).
                | ConstraintWord::SweepToFill
                // Paper refused an MNQ calendar BAG, 110 (`plugins/ibkr/README.md`).
                | ConstraintWord::CrossExpiry
        )
}

/// An algo IB lists for FUT on its order-types page's product filter
/// (interactivebrokers.com/en/trading/ordertypes.php, read 2026-09-30): AD,
/// Adaptive, Dark Ice, the four PoV and TWAP and VWAP; on FOP AD alone.
fn future_algo(c: Option<&Constraints>, option: bool) -> Result<(), BrokerageError> {
    let Some(algo) = c.and_then(|c| c.algo.as_ref()) else {
        return Ok(());
    };
    let listed = match algo {
        Algo::Ad { .. } => true,
        Algo::Adaptive { .. }
        | Algo::DarkIce { .. }
        | Algo::PercentOfVolume { .. }
        | Algo::PctVolPx { .. }
        | Algo::PctVolSz { .. }
        | Algo::PctVolTm { .. }
        | Algo::Twap { .. }
        | Algo::Vwap { .. } => !option,
        _ => false,
    };
    let class = if option {
        "a future option"
    } else {
        "a future"
    };
    if listed {
        Ok(())
    } else {
        Err(unsent(&format!("{} on {class}", algo.strategy())))
    }
}

/// What this adapter rests, on a share, an option, a future or a future
/// option alike: a bracket as an entry and its `parent_id` children, an OCO as
/// one `oca_group`, and a standalone stop. Depth 1 is the one pair per entry
/// placed; the regular-only session set is a labeled floor, not a measurement.
#[must_use]
pub fn ibkr_protection() -> ProtectionMatrix {
    let rests = ProtectionCapability {
        native_bracket: NativeBracket::BracketNative,
        bracket_depth: Some(1),
        oco: true,
        resting_protective: RestingProtective::Scoped(ProtectiveScope {
            direction: DirectionScope::Any,
            structure: StructureScope::Any,
            sessions: SessionSet::regular_only(),
            entry_window: None,
        }),
        duplicate_protective_ok: Tri::Unverified,
    };
    ProtectionMatrix {
        option: rests,
        future: rests,
        future_option: rests,
        equity: rests,
        ..ProtectionMatrix::default()
    }
}

impl ExecutionOps for IbkrBroker {
    fn broker_id(&self) -> &'static str {
        BROKER_ID
    }

    fn capabilities(&self) -> CapabilityMatrix {
        ibkr_capabilities()
    }

    fn protection(&self) -> ProtectionMatrix {
        ibkr_protection()
    }

    /// The intent id, which the order carries as `order_ref` and which is the
    /// venue order id Taji holds.
    fn expected_ref(&self, intent: &OrderIntent) -> Option<String> {
        Some(intent.intent_id.to_string())
    }

    fn place_order(&self, _token: &str, intent: &OrderIntent) -> Fut<'_, OrderSnapshot> {
        let intent = intent.clone();
        Box::pin(async move {
            let sent = AtomicBool::new(false);
            within_send("place_order", &sent, self.place(&intent, &sent)).await
        })
    }

    fn order_status(&self, _token: &str, order_id: &str) -> Fut<'_, OrderSnapshot> {
        let order_id = order_id.to_string();
        Box::pin(async move { self.status(&order_id).await })
    }

    /// IB lists today's open and completed orders; `since` is older than
    /// either list reaches for any reconcile this root runs.
    fn orders_since(
        &self,
        _token: &str,
        _account: &str,
        _since: jiff::Timestamp,
    ) -> Fut<'_, Vec<OrderSnapshot>> {
        Box::pin(async move { self.resync().await })
    }

    fn positions(&self, _token: &str, _account: &str) -> Fut<'_, Vec<InstrumentPosition>> {
        Box::pin(async move { self.held().await })
    }

    fn cancel_order(&self, _token: &str, order_id: &str) -> Fut<'_, ()> {
        let order_id = order_id.to_string();
        Box::pin(within_call("cancel_order", async move {
            self.cancel(&order_id).await
        }))
    }

    /// IB modifies an order sent again on its own id, "the same fields as the
    /// open order" but the changed one (TWS API, Modifying Orders), whatever the
    /// class. No order routes for an index or a currency pair.
    fn supports_replace(&self, class: InstrumentClass) -> Tri {
        match class {
            InstrumentClass::Equity
            | InstrumentClass::Option
            | InstrumentClass::Future
            | InstrumentClass::FutureOption => Tri::Yes,
            InstrumentClass::Index | InstrumentClass::Forex => Tri::No,
            InstrumentClass::Crypto => Tri::Unverified,
        }
    }

    fn replace_order(
        &self,
        _token: &str,
        order_id: &str,
        req: &ReplaceRequest,
    ) -> Fut<'_, ReplaceAck> {
        let order_id = order_id.to_string();
        let req = req.clone();
        Box::pin(async move {
            let sent = AtomicBool::new(false);
            within_send("replace_order", &sent, self.replace(&order_id, &req, &sent)).await
        })
    }

    /// IB's what-if: its commission and warning typed, its `OrderState` (the
    /// margin before, change and after) in `raw`.
    fn preview_order(&self, _token: &str, intent: &OrderIntent) -> Fut<'_, OrderPreview> {
        let intent = intent.clone();
        Box::pin(async move { self.preview(&intent).await })
    }

    fn exercise(&self, _token: &str, req: &ExerciseRequest) -> Fut<'_, ()> {
        let req = req.clone();
        Box::pin(async move { self.exercise(&req).await })
    }
}

#[cfg(test)]
mod tests {

    fn it(text: &str) -> taji_plugin::vendor::brokerage::Subject {
        text.parse().expect("an item")
    }
    use ibapi::accounts::Position;
    use ibapi::contracts::{Contract, ContractDetails};
    use ibapi::orders::{Execution as IbExecution, Executions};
    use serde_json::json;
    use taji_plugin::vendor::brokerage::EquitySession;
    use taji_plugin::vendor::brokerage::intent::{
        Instrument, Leg, OcaMode, OrderSource, PriceRule, Stop, Tranche,
    };

    use super::*;
    use crate::fake::FakeTws;
    use crate::quarterly::quarterly;

    const ACCOUNT: &str = "DU123999000013";

    fn intent(exec: Exec, tif: Tif) -> OrderIntent {
        OrderIntent {
            hedge_ref: None,
            intent_id: taji_plugin::ids::mint("intent"),
            account: "ibkr_paper_999000013".into(),
            source: OrderSource::Human,
            ref_price: Decimal::new(200, 0),
            ref_price_asof: taji_plugin::clock::now(),
            kind: OrderKind::Order {
                instrument: Instrument::Equity {
                    symbol: "aapl".into(),
                },
                side: Side::Buy,
                qty: Decimal::ONE,
                entry: Some(exec),
                exits: vec![],
                tif,
                session: EquitySession::Regular,
                notional: None,
                effect: None,
                constraints: None,
                chase: None,
            },
        }
    }

    async fn broker() -> (Arc<FakeTws>, IbkrBroker) {
        let fake = Arc::new(FakeTws::default());
        let mut contract = Contract::stock("AAPL").build();
        contract.contract_id = 100_001;
        fake.details(vec![ContractDetails {
            contract,
            ..ContractDetails::default()
        }]);
        let broker = IbkrBroker::start(fake.clone(), ACCOUNT.into())
            .await
            .unwrap()
            .at_once();
        (fake, broker)
    }

    async fn settle() {
        for _ in 0..10 {
            tokio::task::yield_now().await;
        }
    }

    /// 2026-10-27: a probe that failed after `start` (a Read-Only 321) left its
    /// feed and watch running on the shared session, two per failed probe. A
    /// dropped broker ends both. (The fake's notice stream has no sender, so
    /// its watch ends at once; its order stream stays open.)
    #[tokio::test]
    async fn a_dropped_broker_ends_its_feed_and_watch() {
        let (_fake, broker) = broker().await;
        let tasks = broker.tasks.clone();
        settle().await;
        assert!(
            !tasks[0].is_finished(),
            "the feed runs while the broker lives"
        );
        drop(broker);
        settle().await;
        assert!(tasks.iter().all(tokio::task::AbortHandle::is_finished));
    }

    #[tokio::test]
    async fn warm_asks_only_server_time() {
        let (fake, broker) = broker().await;
        broker.warm().await;
        assert_eq!(*fake.time_asked.lock().unwrap(), 1);
        assert!(fake.asked.lock().unwrap().is_empty());
    }

    fn px(n: i64) -> Decimal {
        Decimal::new(n, 0)
    }

    /// The four shapes reach IB's order fields, the intent id rides as
    /// `order_ref`, and each status the stream sends reads back in
    /// `map_broker_terminal`'s words.
    #[tokio::test]
    async fn the_four_shapes_place_and_their_status_round_trips() {
        let (fake, broker) = broker().await;
        let shapes = [
            (Exec::Market, Tif::Day, "MKT", None, None, "DAY"),
            (
                Exec::Limit(px(100)),
                Tif::Gtc,
                "LMT",
                Some(100.0),
                None,
                "GTC",
            ),
            (Exec::Stop(px(90)), Tif::Day, "STP", None, Some(90.0), "DAY"),
            (
                Exec::StopLimit {
                    stop: px(90),
                    limit: px(89),
                },
                Tif::Day,
                "STP LMT",
                Some(89.0),
                Some(90.0),
                "DAY",
            ),
        ];
        for (exec, tif, order_type, limit, aux, ib_tif) in shapes {
            let intent = intent(exec, tif);
            let placed = broker.place_order("", &intent).await.unwrap();
            assert_eq!(placed.state, "pendingsubmit");
            assert_eq!(placed.ref_id, broker.expected_ref(&intent));
            assert_eq!(Some(placed.order_id.clone()), placed.ref_id);
            let (_, contract, order) = fake.placed.lock().unwrap().last().cloned().unwrap();
            assert_eq!(contract.contract_id, 100_001);
            assert_eq!(type_code(&order.order_type), order_type);
            assert_eq!(order.limit_price, limit);
            assert_eq!(order.aux_price, aux);
            assert_eq!(order.tif.as_str(), ib_tif);
            assert_eq!(order.action, Action::Buy);
            assert_eq!(order.total_quantity, 1.0);
            assert_eq!(order.account, ACCOUNT);
            assert_eq!(order.order_ref, intent.intent_id.to_string());
        }

        let (id, _, order) = fake.placed.lock().unwrap()[1].clone();
        let key = order.order_ref;
        // A fill reads terminal only once its execution and commission landed.
        for (kind, filled, word) in [
            (OrderStatusKind::Submitted, 0.0, "submitted"),
            (OrderStatusKind::Submitted, 0.5, "partially_filled"),
            (OrderStatusKind::Filled, 1.0, "partially_filled"),
        ] {
            fake.push(status(id, kind, filled));
            settle().await;
            assert_eq!(broker.order_status("", &key).await.unwrap().state, word);
        }

        let e = IbExecution {
            order_id: id,
            client_id: crate::fake::CLIENT,
            account: ACCOUNT.into(),
            execution_id: "0001.01".into(),
            shares: 1.0,
            price: 100.0,
            ..IbExecution::default()
        };
        for _ in 0..2 {
            fake.push(OrderEvent::Update(Box::new(OrderUpdate::ExecutionData(
                ExecutionData {
                    request_id: -1,
                    contract: Contract::default(),
                    execution: e.clone(),
                },
            ))));
        }
        fake.push(OrderEvent::Update(Box::new(
            OrderUpdate::CommissionAndFeesReport(CommissionAndFeesReport {
                execution_id: "0001.01".into(),
                commission_and_fees: 1.0,
                ..CommissionAndFeesReport::default()
            }),
        )));
        settle().await;
        let filled = broker.order_status("", &key).await.unwrap();
        assert_eq!(filled.state, "filled");
        assert_eq!(
            filled.legs[0].executions.len(),
            1,
            "an execution id lands once"
        );
        assert_eq!(filled.legs[0].executions[0].price, px(100));

        let working = fake.placed.lock().unwrap()[0].clone();
        broker.cancel_order("", &working.2.order_ref).await.unwrap();
        assert_eq!(*fake.cancelled.lock().unwrap(), [working.0]);
    }

    fn kind(kind: OrderKind) -> OrderIntent {
        OrderIntent {
            kind,
            ..intent(Exec::Market, Tif::Day)
        }
    }

    fn constrained(exec: Exec, c: Constraints) -> OrderIntent {
        let mut out = intent(exec, Tif::Day);
        if let OrderKind::Order { constraints, .. } = &mut out.kind {
            *constraints = Some(c);
        }
        out
    }

    fn pair() -> Tranche {
        Tranche {
            qty: Decimal::ONE,
            take: Some(px(400)),
            stop: Stop {
                price: px(80),
                limit: None,
                adjust: None,
            },
            oca: OcaMode::default(),
        }
    }

    async fn sent(broker: &IbkrBroker, fake: &FakeTws, intent: &OrderIntent) -> Order {
        broker.place_order("", intent).await.unwrap();
        fake.placed.lock().unwrap().last().cloned().unwrap().2
    }

    /// Refused by name, nothing sent: a strict predicate, whatever its rule; a
    /// shape, a tif or a size IB has no field for; a trailing stop-limit whose
    /// first stop would be at or under zero; a condition on a group, whose members
    /// carry none; a peg IB has no field for on its route or exec.
    #[tokio::test]
    async fn what_ib_takes_no_word_for_is_refused_before_the_wire() {
        let (fake, broker) = broker().await;
        let limit = Exec::Limit(px(100));
        let ruled = |rule: serde_json::Value| {
            let c = Constraints {
                activate: vec![serde_json::from_value(rule).unwrap()],
                ..Constraints::default()
            };
            constrained(Exec::Limit(px(100)), c)
        };
        let group = |side, entry, take, tif| {
            kind(OrderKind::Order {
                instrument: Instrument::Equity {
                    symbol: "AAPL".into(),
                },
                side,
                qty: Decimal::ONE,
                entry,
                exits: vec![Tranche { take, ..pair() }],
                tif,
                session: EquitySession::Regular,
                notional: None,
                effect: None,
                constraints: None,
                chase: None,
            })
        };
        let timed = |mut group: OrderIntent| {
            if let OrderKind::Order { constraints, .. } = &mut group.kind {
                *constraints = Some(Constraints {
                    activate_at: Some("2026-12-23T15:00:00Z".parse().unwrap()),
                    ..Constraints::default()
                });
            }
            group
        };
        let mut oto = bracket();
        if let OrderKind::Order { exits, .. } = &mut oto.kind {
            exits[0].take = None;
        }
        let sized = |exec, size| {
            let mut asked = intent(exec, Tif::Day);
            if let OrderKind::Order { qty, .. } = &mut asked.kind {
                *qty = size;
            }
            asked
        };
        let trailed = |trail| {
            let mut asked = intent(
                Exec::TrailingStopLimit {
                    trail,
                    limit_offset: Decimal::new(5, 2),
                },
                Tif::Day,
            );
            if let OrderKind::Order { side, .. } = &mut asked.kind {
                *side = Side::Sell;
            }
            asked
        };
        let mut notional_stop = intent(Exec::Stop(px(90)), Tif::Day);
        if let OrderKind::Order { qty, notional, .. } = &mut notional_stop.kind {
            *qty = Decimal::ZERO;
            *notional = Some(px(500));
        }
        let cent = Some(Offset::Amount(Decimal::new(1, 2)));
        let take = Some(px(400));
        let bad = [
            (
                constrained(
                    limit.clone(),
                    Constraints {
                        activate: vec![Rule::Price(PriceRule {
                            symbol: "AAPL".into(),
                            predicate: Predicate::Gt,
                            price: px(300),
                            join: Join::And,
                            trigger: None,
                            judge: None,
                        })],
                        ..Constraints::default()
                    },
                ),
                "a strict predicate: ib holds gte or lte",
            ),
            (
                ruled(json!({"symbol": "AAPL", "predicate": "Gt", "volume": 1})),
                "a strict predicate: ib holds gte or lte",
            ),
            (
                ruled(json!({"symbol": "AAPL", "predicate": "Lt", "percent": "1"})),
                "a strict predicate: ib holds gte or lte",
            ),
            (
                ruled(json!({"predicate": "Gt", "cushion": 1})),
                "a strict predicate: ib holds gte or lte",
            ),
            (
                constrained(
                    limit.clone(),
                    Constraints {
                        add_liquidity: true,
                        book_only: true,
                        ..Constraints::default()
                    },
                ),
                "add_liquidity",
            ),
            (notional_stop, "notional on stop"),
            (intent(Exec::Moc, Tif::Gtc), "moc on tif gtc"),
            (
                group(Side::Buy, Some(Exec::Stop(px(90))), take, Tif::Day),
                "stop group entry",
            ),
            (
                group(Side::Buy, Some(Exec::Auction(px(100))), take, Tif::Day),
                "auction group entry",
            ),
            (
                group(Side::Buy, Some(Exec::Auction(px(100))), None, Tif::Day),
                "auction group entry",
            ),
            (
                constrained(
                    limit.clone(),
                    Constraints {
                        discretionary_price: Some(Decimal::ZERO),
                        ..Constraints::default()
                    },
                ),
                "discretionary_price 0",
            ),
            (
                group(Side::Buy, Some(Exec::Limit(px(90))), take, Tif::Ioc),
                "on tif ioc",
            ),
            (group(Side::Sell, None, take, Tif::Fok), "on tif fok"),
            (timed(bracket()), "activate_at on a bracket"),
            (timed(oto), "activate_at on a oto"),
            (timed(oco()), "activate_at on a oco"),
            (
                sized(Exec::Stop(px(90)), Decimal::new(15, 1)),
                "fractional qty 1.5 on an equity",
            ),
            (sized(limit.clone(), Decimal::ZERO), "send qty 0"),
            (sized(limit.clone(), Decimal::NEGATIVE_ONE), "send qty -1"),
            (
                trailed(Trail::Percent(Decimal::ONE_HUNDRED)),
                "first stop is not above zero",
            ),
            (
                trailed(Trail::Amount(Decimal::new(250, 0))),
                "first stop is not above zero",
            ),
            (
                constrained(
                    limit.clone(),
                    Constraints {
                        peg_min_qty: Some(1),
                        ..pegged(Peg::Best, None, Some("IBKRATS"))
                    },
                ),
                "peg best on ibkrats without peg_compete_size",
            ),
            (
                constrained(
                    Exec::Market,
                    Constraints {
                        peg_min_qty: Some(1),
                        ..pegged(Peg::Mid, None, Some("IBKRATS"))
                    },
                ),
                "peg mid on ibkrats without a limit",
            ),
            (
                constrained(
                    limit.clone(),
                    Constraints {
                        peg_min_qty: Some(1),
                        peg_compete_size: Some(1),
                        ..pegged(Peg::Mid, None, Some("IBKRATS"))
                    },
                ),
                "peg mid with peg_compete_size",
            ),
            (
                constrained(
                    limit.clone(),
                    Constraints {
                        peg_min_qty: Some(1),
                        ..pegged(Peg::Mid, None, None)
                    },
                ),
                "peg mid with peg_min_qty off ibkrats",
            ),
            (
                constrained(
                    limit.clone(),
                    pegged(Peg::Mid, Some(Offset::Percent(Decimal::ONE)), None),
                ),
                "peg mid with a percent peg_offset",
            ),
            (
                constrained(
                    limit.clone(),
                    pegged(
                        Peg::Bench {
                            symbol: "SPY".into(),
                            start: px(100),
                            reference: px(600),
                            change: Decimal::ONE,
                            reference_change: Decimal::ONE,
                            decrease: false,
                        },
                        cent,
                        None,
                    ),
                ),
                "peg bench with a peg_offset",
            ),
            (
                constrained(Exec::Stop(px(90)), pegged(Peg::Market, None, None)),
                "peg market on stop",
            ),
            (
                constrained(
                    Exec::Market,
                    Constraints {
                        scale: Some(Scale {
                            level_size: 1,
                            sub_level_size: None,
                            increment: Decimal::new(1, 2),
                            adjust_value: None,
                            adjust_interval_secs: None,
                            profit_offset: None,
                            auto_reset: false,
                            init_position: None,
                            init_fill_qty: None,
                            random_percent: false,
                        }),
                        ..Constraints::default()
                    },
                ),
                "scale on market",
            ),
        ];
        for (asked, word) in bad {
            let err = broker.place_order("", &asked).await.unwrap_err();
            assert!(fake.placed.lock().unwrap().is_empty(), "{word}");
            assert!(
                matches!(&err, BrokerageError::Unsupported(why) if why.to_lowercase().contains(word)),
                "{word}: {err}"
            );
        }
        broker
            .place_order("", &intent(limit, Tif::Day))
            .await
            .unwrap();
        assert_eq!(fake.placed.lock().unwrap().len(), 1);
    }

    /// A held option reads as its OCC, and a close of it builds an equity
    /// kind on that OCC: refused unsent, before any contract is asked, until
    /// option orders are built.
    #[tokio::test]
    async fn an_equity_kind_on_an_option_is_refused_unsent() {
        let (fake, broker) = broker().await;
        let asked = fake.details_asked.lock().unwrap().len();
        for occ in ["AAPL261218C00200000", "AAPL 261218C200"] {
            let mut close = intent(Exec::Market, Tif::Day);
            if let OrderKind::Order {
                instrument, side, ..
            } = &mut close.kind
            {
                *instrument = Instrument::Equity { symbol: occ.into() };
                *side = Side::Sell;
            }
            let err = broker.place_order("", &close).await.unwrap_err();
            assert!(
                matches!(&err, BrokerageError::Unsupported(why)
                    if why.contains(occ) && why.contains("an Option instrument")),
                "{occ}: {err}"
            );
        }
        assert!(fake.placed.lock().unwrap().is_empty());
        assert_eq!(fake.details_asked.lock().unwrap().len(), asked);
    }

    /// Each Taji word reaches the IB order field that means it.
    #[tokio::test]
    async fn each_shape_reaches_its_ib_fields() {
        let (fake, broker) = broker().await;
        let trail_limit = |trail| Exec::TrailingStopLimit {
            trail,
            limit_offset: Decimal::new(5, 2),
        };
        let lit = Exec::Lit {
            trigger: px(90),
            limit: px(91),
        };
        // The limit, the aux price, the trailing percent and the limit's offset.
        for (exec, tif, order_type, prices, ib_tif) in [
            (
                Exec::TrailingStop(Trail::Amount(px(5))),
                Tif::Gtc,
                "TRAIL",
                [None, Some(5.0), None, None],
                "GTC",
            ),
            (
                Exec::TrailingStop(Trail::Percent(px(2))),
                Tif::Day,
                "TRAIL",
                [None, None, Some(2.0), None],
                "DAY",
            ),
            (Exec::Moc, Tif::Day, "MOC", [None; 4], "DAY"),
            (
                Exec::Loc(px(100)),
                Tif::Day,
                "LOC",
                [Some(100.0), None, None, None],
                "DAY",
            ),
            (Exec::Moo, Tif::Day, "MKT", [None; 4], "OPG"),
            (
                Exec::Loo(px(100)),
                Tif::Day,
                "LMT",
                [Some(100.0), None, None, None],
                "OPG",
            ),
            (
                trail_limit(Trail::Amount(px(5))),
                Tif::Day,
                "TRAIL LIMIT",
                [None, Some(5.0), None, Some(0.05)],
                "DAY",
            ),
            (
                trail_limit(Trail::Percent(px(50))),
                Tif::Day,
                "TRAIL LIMIT",
                [None, None, Some(50.0), Some(0.05)],
                "DAY",
            ),
            (
                Exec::Mit(px(90)),
                Tif::Day,
                "MIT",
                [None, Some(90.0), None, None],
                "DAY",
            ),
            (
                lit,
                Tif::Day,
                "LIT",
                [Some(91.0), Some(90.0), None, None],
                "DAY",
            ),
            (Exec::Mtl, Tif::Day, "MTL", [None; 4], "DAY"),
            (
                Exec::Auction(px(100)),
                Tif::Day,
                "MTL",
                [Some(100.0), None, None, None],
                "AUC",
            ),
        ] {
            let order = sent(&broker, &fake, &intent(exec.clone(), tif)).await;
            assert_eq!(
                (
                    type_code(&order.order_type),
                    [
                        order.limit_price,
                        order.aux_price,
                        order.trailing_percent,
                        order.limit_price_offset
                    ],
                    order.tif.as_str()
                ),
                (order_type, prices, ib_tif),
                "{exec:?}"
            );
        }
        // IB asks a trailing stop-limit's first stop (321 "Please enter a stop
        // price"): the trail off the price the order was placed against.
        for (toward, trail, stop) in [
            (Side::Buy, Trail::Percent(Decimal::new(50, 0)), 300.0),
            (Side::Sell, Trail::Percent(Decimal::new(50, 0)), 100.0),
            (Side::Buy, Trail::Amount(Decimal::new(1025, 2)), 210.25),
            (Side::Sell, Trail::Amount(Decimal::new(1025, 2)), 189.75),
        ] {
            let case = format!("{toward:?} {trail:?}");
            let mut asked = intent(trail_limit(trail), Tif::Day);
            if let OrderKind::Order { side, .. } = &mut asked.kind {
                *side = toward;
            }
            let order = sent(&broker, &fake, &asked).await;
            assert_eq!(order.trail_stop_price, Some(stop), "{case}");
        }
        let date = jiff::civil::date(2026, 10, 2);
        let at: jiff::Timestamp = "2026-10-30T14:30:00-04:00".parse().unwrap();
        for (tif, word, till) in [
            (
                Tif::Gtd(GoodTill::Date(date)),
                "GTD",
                "20261002 16:00:00 US/Eastern",
            ),
            (Tif::Gtd(GoodTill::At(at)), "GTD", "20261030-18:30:00"),
            (Tif::Ioc, "IOC", ""),
            (Tif::Fok, "FOK", ""),
            (Tif::Dtc, "DTC", ""),
            (Tif::Gtx, "GTX", ""),
        ] {
            let order = sent(&broker, &fake, &intent(Exec::Limit(px(100)), tif)).await;
            assert_eq!(
                (order.tif.as_str(), order.good_till_date.as_str()),
                (word, till)
            );
        }
        let mut extended = intent(Exec::Limit(px(100)), Tif::Day);
        let mut h24 = intent(Exec::Limit(px(100)), Tif::Day);
        for (intent, word) in [
            (&mut extended, EquitySession::Extended),
            (&mut h24, EquitySession::H24),
        ] {
            if let OrderKind::Order { session, .. } = &mut intent.kind {
                *session = word;
            }
        }
        let curb = sent(&broker, &fake, &extended).await;
        assert!(curb.outside_rth && !curb.include_overnight);
        let curb_contract = fake.placed.lock().unwrap().last().cloned().unwrap().1;
        // `24h` is the curb's order (its own id and ref) with IB's
        // `includeOvernight` beside `outsideRth`, on the same contract.
        let night = sent(&broker, &fake, &h24).await;
        assert_eq!(
            night,
            Order {
                order_id: night.order_id,
                order_ref: night.order_ref.clone(),
                include_overnight: true,
                ..curb
            }
        );
        assert_eq!(
            fake.placed.lock().unwrap().last().cloned().unwrap().1,
            curb_contract
        );
    }

    /// IB refuses `cashQty` (10244) and a fractional size (10243) on a stock,
    /// paper 2026-10-01: dollars go out as whole shares at the limit or the
    /// ref price.
    #[tokio::test]
    async fn an_equity_notional_goes_out_as_whole_shares() {
        let (fake, broker) = broker().await;
        let dollars = |exec, amount, ref_price| {
            let mut it = intent(exec, Tif::Day);
            it.ref_price = ref_price;
            if let OrderKind::Order { qty, notional, .. } = &mut it.kind {
                *qty = Decimal::ZERO;
                *notional = Some(amount);
            }
            it
        };
        let ref_price = Decimal::new(104, 1);
        let market = sent(&broker, &fake, &dollars(Exec::Market, px(25), ref_price)).await;
        assert_eq!((market.total_quantity, market.cash_qty), (2.0, None));
        let limit = dollars(Exec::Limit(Decimal::new(125, 1)), px(25), ref_price);
        assert_eq!(sent(&broker, &fake, &limit).await.total_quantity, 2.0);
        let placed = fake.placed.lock().unwrap().len();
        let short = dollars(Exec::Market, px(5), ref_price);
        assert!(
            broker
                .place_order("", &short)
                .await
                .unwrap_err()
                .to_string()
                .contains("notional $5 buys no whole share at 10.4")
        );
        let mut half = intent(Exec::Market, Tif::Day);
        if let OrderKind::Order { qty, .. } = &mut half.kind {
            *qty = Decimal::new(5, 1);
        }
        assert!(
            broker
                .place_order("", &half)
                .await
                .unwrap_err()
                .to_string()
                .contains("fractional qty 0.5 on an equity")
        );
        assert_eq!(fake.placed.lock().unwrap().len(), placed);
    }

    /// `Constraints` as IB's own fields and conditions, on the route asked.
    #[tokio::test]
    async fn constraints_reach_their_ib_fields() {
        let (fake, broker) = broker().await;
        let at: jiff::Timestamp = "2026-10-01T14:30:00Z".parse().unwrap();
        let c = Constraints {
            all_or_none: true,
            activate: vec![
                Rule::Price(PriceRule {
                    symbol: "AAPL".into(),
                    predicate: Predicate::Gte,
                    price: px(300),
                    join: Join::Or,
                    trigger: None,
                    judge: None,
                }),
                Rule::Price(PriceRule {
                    symbol: "AAPL".into(),
                    predicate: Predicate::Lte,
                    price: px(50),
                    join: Join::And,
                    trigger: Some(Trigger::Midpoint),
                    judge: None,
                }),
            ],
            activate_at: Some(at),
            route: Some("ISLAND".into()),
            show_only: Some(Decimal::ONE),
            non_display: true,
            discretionary_price: Some(Decimal::new(5, 2)),
            ..Constraints::default()
        };
        broker
            .place_order("", &constrained(Exec::Limit(px(100)), c.clone()))
            .await
            .unwrap();
        let (_, contract, order) = fake.placed.lock().unwrap().last().cloned().unwrap();
        assert_eq!(contract.exchange.as_str(), "ISLAND");
        assert!(order.all_or_none && order.hidden);
        assert_eq!(order.display_size, Some(1));
        // An increment beyond the limit, as Taji words it.
        assert!((order.discretionary_amt - 0.05).abs() < 1e-9);
        assert!(!order.conditions_ignore_rth);
        let mut extended = constrained(Exec::Limit(px(100)), c);
        if let OrderKind::Order { session, .. } = &mut extended.kind {
            *session = EquitySession::Extended;
        }
        assert!(sent(&broker, &fake, &extended).await.conditions_ignore_rth);
        let [
            OrderCondition::Price(above),
            OrderCondition::Price(below),
            OrderCondition::Time(time),
        ] = order.conditions.as_slice()
        else {
            panic!("{:?}", order.conditions)
        };
        assert_eq!(
            (
                above.contract_id,
                above.exchange.as_str(),
                above.price,
                above.is_more,
                above.is_conjunction
            ),
            (100_001, "SMART", 300.0, true, false)
        );
        assert_eq!((below.is_more, below.is_conjunction), (false, true));
        assert_eq!(
            (above.trigger_method, below.trigger_method),
            (TriggerMethod::Default, TriggerMethod::Midpoint)
        );
        assert_eq!(time.time, "20261001 14:30:00 UTC");

        for (peg, exec, order_type, aux, limit) in [
            (
                Peg::Mid,
                Exec::Limit(px(100)),
                "MIDPRICE",
                None,
                Some(100.0),
            ),
            (
                Peg::Best,
                Exec::Limit(px(100)),
                "REL",
                Some(0.0),
                Some(100.0),
            ),
        ] {
            let c = Constraints {
                peg: Some(peg),
                ..Constraints::default()
            };
            let order = sent(&broker, &fake, &constrained(exec, c)).await;
            assert_eq!(
                (
                    type_code(&order.order_type),
                    order.aux_price,
                    order.limit_price
                ),
                (order_type, aux, limit)
            );
        }
        let uncapped = Constraints {
            peg: Some(Peg::Mid),
            ..Constraints::default()
        };
        assert!(
            broker
                .place_order("", &constrained(Exec::Market, uncapped))
                .await
                .is_err()
        );
    }

    /// The rule kinds, the trigger and the flags as IB's own fields, and every
    /// word read back off the order IB holds.
    #[tokio::test]
    async fn conditions_and_flags_reach_their_ib_fields_and_echo_back() {
        let (fake, broker) = broker().await;
        let start = taji_plugin::clock::now()
            .to_zoned_datetime(jiff::tz::TimeZone::UTC)
            .date()
            .at(14, 0, 0, 0)
            .to_zoned_datetime(jiff::tz::TimeZone::UTC)
            .unwrap()
            .timestamp();
        let rules: Vec<Rule> = serde_json::from_value(serde_json::json!([
            {"symbol": "AAPL", "predicate": "Gte", "volume": 1_000_000_000_u32, "join": "And"},
            {"symbol": "AAPL", "predicate": "Lte", "percent": "-50", "join": "Or"},
            {"predicate": "Lte", "cushion": 1},
            {"symbol": "AAPL", "class": "Equity"}
        ]))
        .unwrap();
        let c = Constraints {
            activate: rules,
            trigger: Some(Trigger::DoubleLast),
            rules_cancel: true,
            rules_outside_rth: true,
            discretionary_price: Some(Decimal::new(5, 2)),
            discretionary_to_limit: true,
            min_qty: Some(1),
            sweep_to_fill: true,
            not_held: true,
            active: Some(taji_plugin::vendor::brokerage::Window {
                start,
                end: start + jiff::SignedDuration::from_hours(1),
            }),
            inactive: true,
            randomize_size: true,
            randomize_price: true,
            price_mgmt: true,
            marketable_to_bbo: true,
            post_to_ats: Some(5),
            duration_secs: Some(60),
            ..Constraints::default()
        };
        let order = sent(
            &broker,
            &fake,
            &constrained(Exec::Limit(px(100)), c.clone()),
        )
        .await;
        let [
            OrderCondition::Volume(volume),
            OrderCondition::PercentChange(change),
            OrderCondition::Margin(margin),
            OrderCondition::Execution(fill),
        ] = order.conditions.as_slice()
        else {
            panic!("{:?}", order.conditions)
        };
        assert_eq!(
            (volume.contract_id, volume.exchange.as_str(), volume.volume),
            (100_001, "SMART", 1_000_000_000)
        );
        assert!(volume.is_more && volume.is_conjunction);
        assert_eq!(
            (
                change.contract_id,
                change.percent,
                change.is_more,
                change.is_conjunction
            ),
            (100_001, -50.0, false, false)
        );
        assert_eq!((margin.percent, margin.is_more), (1, false));
        assert_eq!(
            (
                fill.symbol.as_str(),
                fill.security_type.as_ref().map_or("", |t| t.as_str()),
                fill.exchange.as_str()
            ),
            ("AAPL", "STK", "SMART")
        );
        assert_eq!(order.trigger_method, TriggerMethod::DoubleLast);
        assert!(order.conditions_cancel_order && order.conditions_ignore_rth);
        assert_eq!(
            (order.min_qty, order.post_to_ats, order.duration),
            (Some(1), Some(5), Some(60))
        );
        assert!(order.sweep_to_fill && order.not_held && order.deactivate);
        assert!(order.randomize_size && order.randomize_price);
        assert!(order.discretionary_up_to_limit_price && order.use_price_mgmt_algo == Some(true));
        assert_eq!(order.route_marketable_to_bbo, Some(true));
        assert_eq!(
            (
                order.active_start_time.as_str(),
                order.active_stop_time.as_str()
            ),
            ("14:00:00", "15:00:00")
        );
        assert_eq!(echoed(&order), c.words());

        let imbalance = Constraints {
            imbalance_only: true,
            ..Constraints::default()
        };
        let moc = sent(&broker, &fake, &constrained(Exec::Moc, imbalance)).await;
        assert!(moc.imbalance_only);
        assert_eq!(echoed(&moc), [ConstraintWord::ImbalanceOnly]);
    }

    /// An order's times go in the form IB takes. `active` goes as `hh:mm:ss` in UTC
    /// with no date (10315, paper, 2026-09-30), so a window off today's UTC date is
    /// refused unsent. A duration goes as GTD with no date: IB takes one or the
    /// other, not both (10273, paper 2026-09-30). A future's GTD goes at its
    /// contract's session close off its details: CME's 16:00 CT, 17:00 ET.
    #[tokio::test]
    async fn an_orders_times_take_the_form_ib_takes() {
        let (fake, broker) = broker().await;
        let midnight = taji_plugin::clock::now()
            .to_zoned_datetime(jiff::tz::TimeZone::UTC)
            .start_of_day()
            .unwrap()
            .timestamp();
        let window = |start: jiff::Timestamp| Constraints {
            active: Some(taji_plugin::vendor::brokerage::Window {
                start,
                end: start + jiff::SignedDuration::from_mins(1),
            }),
            ..Constraints::default()
        };
        let today = midnight + jiff::SignedDuration::from_secs(60);
        let order = sent(
            &broker,
            &fake,
            &constrained(Exec::Limit(px(100)), window(today)),
        )
        .await;
        assert_eq!(
            (
                order.active_start_time.as_str(),
                order.active_stop_time.as_str()
            ),
            ("00:01:00", "00:02:00")
        );
        let tomorrow = today + jiff::SignedDuration::from_hours(24);
        let err = broker
            .place_order("", &constrained(Exec::Limit(px(100)), window(tomorrow)))
            .await
            .unwrap_err();
        assert!(
            matches!(&err, BrokerageError::Unsupported(why) if why.contains("today")),
            "{err:?}"
        );
        assert_eq!(fake.placed.lock().unwrap().len(), 1);

        let mut gtd = constrained(
            Exec::Limit(px(100)),
            Constraints {
                duration_secs: Some(60),
                ..Constraints::default()
            },
        );
        if let OrderKind::Order { tif, .. } = &mut gtd.kind {
            *tif = Tif::Gtd(GoodTill::Date(jiff::civil::date(2026, 10, 1)));
        }
        let order = sent(&broker, &fake, &gtd).await;
        let before = taji_plugin::clock::now();
        let echo = asked_of("AAPL", &Contract::default(), &order).tif;
        assert_eq!(
            (order.tif, order.good_till_date.as_str(), order.duration),
            (IbTimeInForce::GoodTillDate, "", Some(60))
        );
        let Some(Tif::Gtd(GoodTill::At(at))) = echo else {
            panic!("a duration echoes Gtd: {echo:?}");
        };
        assert!(at >= before + jiff::SignedDuration::from_secs(60));
        assert!(at <= taji_plugin::clock::now() + jiff::SignedDuration::from_secs(60));

        fake.details(vec![ContractDetails {
            contract: mnq(),
            time_zone_id: "US/Central".into(),
            trading_hours: vec![
                "20261130:1700-20261201:1600".into(),
                "20261201:1700-20261202:1600".into(),
            ],
            ..ContractDetails::default()
        }]);
        let gtd = Tif::Gtd(GoodTill::Date(jiff::civil::date(2026, 12, 1)));
        let order = sent(&broker, &fake, &future(Exec::Stop(px(15_000)), gtd, None)).await;
        assert_eq!(order.good_till_date, "20261201-22:00:00");
    }

    fn bracket() -> OrderIntent {
        kind(OrderKind::Order {
            instrument: Instrument::Equity {
                symbol: "AAPL".into(),
            },
            side: Side::Buy,
            qty: Decimal::ONE,
            entry: Some(Exec::Limit(px(100))),
            exits: vec![Tranche {
                qty: Decimal::ONE,
                oca: Default::default(),
                ..pair()
            }],
            tif: Tif::Gtc,
            session: EquitySession::Regular,
            notional: None,
            effect: None,
            constraints: None,
            chase: None,
        })
    }

    /// A `24h` group takes the session on its limit members alone: a bracket's
    /// entry and take-profit, an OCO's take; the stop rests for the regular session.
    #[tokio::test]
    async fn a_24h_group_sends_the_session_on_its_limits_alone() {
        let (on, off) = ((true, true), (false, false));
        for (case, mut intent, want) in [
            ("a bracket", bracket(), vec![on, on, off]),
            ("an OCO", oco(), vec![on, off]),
        ] {
            let (fake, broker) = broker().await;
            if let OrderKind::Order { session, .. } = &mut intent.kind {
                *session = EquitySession::H24;
            }
            broker.place_order("", &intent).await.unwrap();
            let rows = fake.placed.lock().unwrap().clone();
            let flags: Vec<(bool, bool)> = rows
                .iter()
                .map(|(_, _, o)| (o.outside_rth, o.include_overnight))
                .collect();
            assert_eq!(flags, want, "{case}");
        }
    }

    fn oco() -> OrderIntent {
        kind(OrderKind::Order {
            instrument: Instrument::Equity {
                symbol: "AAPL".into(),
            },
            side: Side::Sell,
            qty: Decimal::ONE,
            entry: None,
            exits: vec![Tranche {
                qty: Decimal::ONE,
                oca: Default::default(),
                ..pair()
            }],
            tif: Tif::Gtc,
            session: EquitySession::Regular,
            notional: None,
            effect: None,
            constraints: None,
            chase: None,
        })
    }

    /// IB sends a new session no 1102 for the old one's 1100, and one opened
    /// inside the outage a 2110.
    #[tokio::test]
    async fn a_new_gateway_session_is_blocked_by_its_own_link_alone() {
        let (fake, broker) = broker().await;
        let order = || intent(Exec::Limit(px(100)), Tif::Day);
        fake.push_notice(1100);
        fake.push_notice(crate::tws::RECONNECT_CODE);
        fake.link_lost
            .store(true, std::sync::atomic::Ordering::Relaxed);
        settle().await;
        let err = broker.place_order("", &order()).await.unwrap_err();
        assert!(matches!(err, BrokerageError::NotSent(_)), "{err:?}");
        fake.push_notice(crate::tws::RECONNECT_CODE);
        settle().await;
        broker.place_order("", &order()).await.unwrap();
    }

    /// IB's average cost is per contract, a held contract's basis per unit: an
    /// option's, read as OCC, per share, a future's, read as Taji's spelling,
    /// per point, unread where IB states no multiplier. IB does not say whether
    /// a cent-quoted contract's cost is in dollars or in its quote's cents, so
    /// its basis is unread. A stock's cost is its basis.
    #[tokio::test]
    async fn a_held_contracts_basis_is_per_unit_and_a_cent_quoted_ones_unread() {
        let (fake, broker) = broker().await;
        let (front, next) = (quarterly(0), quarterly(1));
        let mut option =
            crate::contract::contract_of(&it("option:AAPL261218C00330000"), EquitySession::Regular)
                .unwrap();
        option.local_symbol = "AAPL  261218C00330000".into();
        option.multiplier = Some(100.0);
        let future = |conid: i32, root: &str, local: String, multiplier: Option<f64>| {
            let mut contract = crate::contract::contract_of(
                &crate::contract::untyped(&front.id("MNQ")).unwrap(),
                EquitySession::Regular,
            )
            .unwrap();
            contract.contract_id = conid;
            contract.symbol = root.into();
            contract.local_symbol = local;
            contract.multiplier = multiplier;
            contract
        };
        let corn = future(7, "ZC", front.local("ZC"), Some(5_000.0));
        let micro = future(8, "MNQ", front.local("MNQ"), Some(2.0));
        // Dollar-quoted as `micro` is: only its multiplier is missing.
        let unpriced = future(8, "MNQ", next.local("MNQ"), None);
        *fake.by_conid.lock().unwrap() = [(&corn, 100), (&micro, 1)]
            .map(|(contract, price_magnifier)| ContractDetails {
                contract: contract.clone(),
                price_magnifier,
                ..ContractDetails::default()
            })
            .to_vec();
        *fake.positions.lock().unwrap() = Some(Ok([
            (option, 2.0, 512.0),
            (corn, 1.0, 22_500.0),
            (micro.clone(), 1.0, 22_500.0),
            (Contract::stock("AAPL").build(), 3.0, 201.5),
            (micro, -1.0, 42_000.0),
            (unpriced, 2.0, 42_000.0),
        ]
        .map(|(contract, position, average_cost)| Position {
            account: ACCOUNT.into(),
            contract,
            position,
            average_cost,
        })
        .to_vec()));
        let book: Vec<_> = (broker.positions("", "").await.unwrap().into_iter())
            .map(|p| (p.instrument_id, p.side_quantity, p.avg_entry_price))
            .collect();
        assert_eq!(
            book,
            [
                (
                    "AAPL261218C00330000".to_string(),
                    px(2),
                    Some(Decimal::new(512, 2))
                ),
                (front.id("ZC"), px(1), None),
                (front.id("MNQ"), px(1), Some(px(11_250))),
                ("AAPL".to_string(), px(3), Some(Decimal::new(2015, 1))),
                (front.id("MNQ"), px(-1), Some(px(21_000))),
                (next.id("MNQ"), px(2), None),
            ]
        );
    }

    /// `reqIds` answers one id until an order uses it: two places at once must
    /// still send two ids. Two accounts on one Gateway session share its order
    /// ids: each group takes its ids in one run and goes before the next asks, so
    /// IB never sees a lower id after a higher one.
    #[tokio::test]
    async fn places_at_once_never_share_or_interleave_order_ids() {
        let (fake, one) = broker().await;
        let (a, b) = (
            intent(Exec::Limit(px(100)), Tif::Day),
            intent(Exec::Limit(px(101)), Tif::Day),
        );
        let (x, y) = tokio::join!(one.place_order("", &a), one.place_order("", &b));
        x.unwrap();
        y.unwrap();
        let ids: Vec<i32> = fake.placed.lock().unwrap().iter().map(|p| p.0).collect();
        assert_eq!(ids.len(), 2);
        assert_ne!(ids[0], ids[1], "one id sent twice");

        let (fake, a) = broker().await;
        let b = IbkrBroker::start(fake.clone(), "DU0000002".into())
            .await
            .unwrap()
            .at_once();
        let (one, two) = tokio::join!(a.place_order("", &bracket()), b.place_order("", &bracket()));
        one.unwrap();
        two.unwrap();
        let sent: Vec<i32> = fake.batches.lock().unwrap().concat();
        assert_eq!(sent, (100..106).collect::<Vec<_>>(), "{:?}", fake.batches);
    }

    /// A bracket is an entry and two children naming it, held until the last
    /// is transmitted; an OTO the entry and its stop; an OCO two exits in one
    /// OCA group. Each is one batch, read back as one order.
    #[tokio::test]
    async fn a_group_goes_as_one_batch_of_linked_orders() {
        let (fake, broker) = broker().await;
        let intent = bracket();
        let key = intent.intent_id.to_string();
        let placed = broker.place_order("", &intent).await.unwrap();
        assert_eq!(
            (placed.order_id.as_str(), placed.state.as_str()),
            (key.as_str(), "pendingsubmit")
        );
        let rows = fake.placed.lock().unwrap().clone();
        let [(entry_id, _, entry), (tp_id, _, tp), (sl_id, _, sl)] = rows.as_slice() else {
            panic!("{rows:?}")
        };
        assert_eq!(
            *fake.batches.lock().unwrap(),
            [vec![*entry_id, *tp_id, *sl_id]]
        );
        assert!(entry_id < tp_id && tp_id < sl_id);
        assert_eq!(
            (
                entry.order_ref.clone(),
                tp.order_ref.clone(),
                sl.order_ref.clone()
            ),
            (key.clone(), format!("{key}:tp"), format!("{key}:sl"))
        );
        assert_eq!(
            (entry.parent_id, tp.parent_id, sl.parent_id),
            (0, *entry_id, *entry_id)
        );
        assert_eq!(
            (entry.transmit, tp.transmit, sl.transmit),
            (false, false, true)
        );
        assert_eq!(
            (type_code(&tp.order_type), tp.limit_price, tp.action),
            ("LMT", Some(400.0), Action::Sell)
        );
        assert_eq!(
            (type_code(&sl.order_type), sl.aux_price, sl.action),
            ("STP", Some(80.0), Action::Sell)
        );

        let oto = kind(OrderKind::Order {
            instrument: Instrument::Equity {
                symbol: "AAPL".into(),
            },
            side: Side::Buy,
            qty: Decimal::ONE,
            entry: Some(Exec::Market),
            exits: vec![Tranche {
                qty: Decimal::ONE,
                take: None,
                stop: Stop {
                    price: px(80),
                    limit: Some(px(79)),
                    adjust: None,
                },
                oca: OcaMode::default(),
            }],
            tif: Tif::Day,
            session: EquitySession::Regular,
            notional: None,
            effect: None,
            constraints: None,
            chase: None,
        });
        broker.place_order("", &oto).await.unwrap();
        let rows = fake.placed.lock().unwrap()[3..].to_vec();
        let [(entry_id, _, entry), (_, _, stop)] = rows.as_slice() else {
            panic!("{rows:?}")
        };
        assert_eq!(
            (entry.transmit, stop.transmit, stop.parent_id),
            (false, true, *entry_id)
        );
        assert_eq!(type_code(&stop.order_type), "STP LMT");

        let pair = oco();
        let key = pair.intent_id.to_string();
        let placed = broker.place_order("", &pair).await.unwrap();
        assert_eq!(placed.order_id, key);
        let rows = fake.placed.lock().unwrap()[5..].to_vec();
        for (_, _, order) in &rows {
            assert_eq!(
                (
                    order.oca_group.as_str(),
                    order.oca_type,
                    order.transmit,
                    order.parent_id,
                    order.action
                ),
                (
                    key.as_str(),
                    OcaType::CancelWithBlock,
                    true,
                    0,
                    Action::Sell
                )
            );
        }
        assert_eq!(rows.len(), 2);
    }

    /// A member's status answers under its own key; the group reads as its entry
    /// (an OCO, which has none, as its member that filled), cancelable while any
    /// member works, every member a named leg under its key: a working exit reads
    /// a word no terminal maps; once one filled, its execution rides its own leg
    /// and the canceled other stays named.
    #[tokio::test]
    async fn a_group_reads_as_one_order_and_names_its_members() {
        for (exit, filled, ended, exec_id, take, stop) in [
            ("tp", 1, 2, "0002.01", ("filled", 1), ("canceled", 0)),
            ("sl", 2, 1, "0003.01", ("canceled", 0), ("filled", 1)),
        ] {
            let (fake, broker) = broker().await;
            let intent = bracket();
            let key = intent.intent_id.to_string();
            broker.place_order("", &intent).await.unwrap();
            let ids: Vec<i32> = fake.placed.lock().unwrap().iter().map(|p| p.0).collect();
            fake.push(status(ids[0], OrderStatusKind::Filled, 1.0));
            fake.push(execution_row(ids[0], &intent, "0001.01"));
            fake.push(commission("0001.01"));
            fake.push(status(ids[1], OrderStatusKind::Submitted, 0.0));
            fake.push(status(ids[2], OrderStatusKind::PreSubmitted, 0.0));
            settle().await;
            let named = |s: &OrderSnapshot| -> Vec<_> {
                s.legs
                    .iter()
                    .map(|l| {
                        (
                            l.role,
                            l.order_id.clone(),
                            l.state.clone(),
                            l.executions.len(),
                        )
                    })
                    .collect()
            };
            let legs = |take: (&str, usize), stop: (&str, usize)| {
                let exit = |role, member: &str, (state, fills): (&str, usize)| {
                    let own = Some(format!("{key}:{member}"));
                    (Some(role), own, Some(state.to_string()), fills)
                };
                [
                    (Some(LegRole::Entry), None, None, 1),
                    exit(LegRole::Take, "tp", take),
                    exit(LegRole::Stop, "sl", stop),
                ]
            };
            let tp = broker.order_status("", &format!("{key}:tp")).await.unwrap();
            assert_eq!(
                (tp.state.as_str(), tp.order_id),
                ("submitted", format!("{key}:tp"))
            );
            let group = broker.order_status("", &key).await.unwrap();
            assert_eq!((group.state.as_str(), group.cancelable), ("filled", true));
            assert_eq!(named(&group), legs(("submitted", 0), ("presubmitted", 0)));

            let mut fill = execution(ids[filled], &intent, exec_id);
            fill.order_ref = format!("{key}:{exit}");
            fake.push(status(ids[filled], OrderStatusKind::Filled, 1.0));
            fake.push(OrderEvent::Update(Box::new(OrderUpdate::ExecutionData(
                ExecutionData {
                    request_id: -1,
                    contract: Contract::stock("AAPL").build(),
                    execution: fill,
                },
            ))));
            fake.push(commission(exec_id));
            fake.push(status(ids[ended], OrderStatusKind::Cancelled, 0.0));
            settle().await;
            let done = broker.order_status("", &key).await.unwrap();
            assert!(!done.cancelable, "{done:?}");
            assert_eq!(named(&done), legs(take, stop), "{exit}");
            assert_eq!(
                done.legs[filled].executions[0].execution_id.as_deref(),
                Some(exec_id)
            );
            assert_eq!(done.legs[filled].side, Side::Sell, "{exit}");
        }

        let (fake, broker) = broker().await;
        let intent = oco();
        let key = intent.intent_id.to_string();
        broker.place_order("", &intent).await.unwrap();
        let ids: Vec<i32> = fake.placed.lock().unwrap().iter().map(|p| p.0).collect();
        let mut fill = execution(ids[1], &intent, "0001.01");
        fill.order_ref = format!("{key}:sl");
        fake.push(status(ids[0], OrderStatusKind::Cancelled, 0.0));
        fake.push(status(ids[1], OrderStatusKind::Filled, 1.0));
        fake.push(OrderEvent::Update(Box::new(OrderUpdate::ExecutionData(
            ExecutionData {
                request_id: -1,
                contract: Contract::stock("AAPL").build(),
                execution: fill,
            },
        ))));
        fake.push(commission("0001.01"));
        settle().await;
        let done = broker.order_status("", &key).await.unwrap();
        assert_eq!((done.state.as_str(), done.cancelable), ("filled", false));
    }

    /// A group cancel names every member IB still works: the whole bracket,
    /// then only the children once the entry filled, and an OCO's surviving
    /// member alone once the other ended. A refused member leaves the others
    /// tried, and the refusal answers.
    #[tokio::test]
    async fn a_group_cancel_cancels_every_working_member() {
        let (fake, working) = broker().await;
        let intent = bracket();
        let key = intent.intent_id.to_string();
        working.place_order("", &intent).await.unwrap();
        let ids: Vec<i32> = fake.placed.lock().unwrap().iter().map(|p| p.0).collect();
        working.cancel_order("", &key).await.unwrap();
        assert_eq!(*fake.cancelled.lock().unwrap(), ids);

        fake.cancelled.lock().unwrap().clear();
        fake.push(status(ids[0], OrderStatusKind::Filled, 1.0));
        settle().await;
        working.cancel_order("", &key).await.unwrap();
        assert_eq!(*fake.cancelled.lock().unwrap(), ids[1..]);

        fake.cancelled.lock().unwrap().clear();
        let pair = oco();
        working.place_order("", &pair).await.unwrap();
        let ids: Vec<i32> = fake.placed.lock().unwrap()[3..]
            .iter()
            .map(|p| p.0)
            .collect();
        fake.push(status(ids[1], OrderStatusKind::Cancelled, 0.0));
        settle().await;
        working
            .cancel_order("", &pair.intent_id.to_string())
            .await
            .unwrap();
        assert_eq!(*fake.cancelled.lock().unwrap(), [ids[0]]);

        let (fake, broker) = broker().await;
        let intent = bracket();
        broker.place_order("", &intent).await.unwrap();
        let ids: Vec<i32> = fake.placed.lock().unwrap().iter().map(|p| p.0).collect();
        *fake.cancel_err.lock().unwrap() = Some(IbkrError::Api("refused".into()));
        assert!(
            broker
                .cancel_order("", &intent.intent_id.to_string())
                .await
                .is_err()
        );
        assert_eq!(*fake.cancelled.lock().unwrap(), ids);
    }

    /// A place that failed before its first order was written is not sent, and
    /// nothing is cancelled: a contract IB does not name, ibapi's own checks, a
    /// socket down or the message budget held. A group whose batch failed part way
    /// is cancelled member by member, so what reached IB rests nowhere untracked.
    #[tokio::test]
    async fn a_failed_place_is_not_sent_or_cancels_every_member() {
        let lone = || intent(Exec::Limit(px(100)), Tif::Day);
        let unnamed = None;
        let unread = IbkrError::from(ibapi::Error::ServerVersion {
            required: 200,
            actual: 180,
            feature: "order ref".into(),
        });
        let held = IbkrError::Budget(taji_plugin::vendor::brokerage::queue::Held {
            budget: "ibkr-msgs".into(),
            until: tokio::time::Instant::now() + std::time::Duration::from_secs(1),
        });
        let down = IbkrError::Unreachable("socket down".into());
        let closed = IbkrError::Api("socket closed".into());
        for (case, asked, refusal, written, cancelled, want) in [
            ("no contract", lone(), unnamed, 0, vec![], "NotSent("),
            (
                "ibapi's own checks",
                lone(),
                Some(unread),
                0,
                vec![],
                "NotSent(",
            ),
            ("socket down", bracket(), Some(down), 0, vec![], "NotSent("),
            (
                "budget held",
                bracket(),
                Some(held),
                0,
                vec![],
                "RateLimited {",
            ),
            (
                "failed after its first order",
                bracket(),
                Some(closed),
                1,
                vec![100, 101, 102],
                "AckedUnconfirmed(",
            ),
        ] {
            let (fake, broker) = broker().await;
            fake.refuse_unmatched
                .store(refusal.is_none(), std::sync::atomic::Ordering::Relaxed);
            *fake.place_err.lock().unwrap() = refusal;
            fake.written
                .store(written, std::sync::atomic::Ordering::SeqCst);
            let err = broker.place_order("", &asked).await.unwrap_err();
            assert_eq!(*fake.cancelled.lock().unwrap(), cancelled, "{case}");
            assert_eq!(fake.placed.lock().unwrap().len(), written, "{case}");
            assert!(format!("{err:?}").starts_with(want), "{case}: {err:?}");
        }
    }

    /// A replace re-sends the held order on its own id, transmitted, with the
    /// new price where the type keeps it; a trail's stop is refused unsent. An
    /// OCO has no member under its own id: a reprice must name its leg.
    #[tokio::test]
    async fn a_replace_re_sends_on_the_same_id() {
        let (fake, broker) = broker().await;
        let group = bracket();
        let key = group.intent_id.to_string();
        broker.place_order("", &group).await.unwrap();
        let ids: Vec<i32> = fake.placed.lock().unwrap().iter().map(|p| p.0).collect();
        let ack = broker
            .replace_order(
                "",
                &key,
                &ReplaceRequest {
                    leg: None,
                    tranche: None,
                    limit_price: Some(px(110)),
                    stop_price: None,
                    source: None,
                },
            )
            .await
            .unwrap();
        assert_eq!(
            (ack.new_order_id.as_str(), ack.new_ref),
            (key.as_str(), Some(key.clone()))
        );
        let (id, _, entry) = fake.placed.lock().unwrap().last().cloned().unwrap();
        assert_eq!(
            (id, entry.limit_price, entry.transmit),
            (ids[0], Some(110.0), true)
        );
        let ack = broker
            .replace_order(
                "",
                &key,
                &ReplaceRequest {
                    leg: Some(taji_plugin::vendor::brokerage::order::Leg::Stop),
                    tranche: None,
                    limit_price: None,
                    stop_price: Some(px(85)),
                    source: None,
                },
            )
            .await
            .unwrap();
        assert_eq!(ack.replaced_order_id, format!("{key}:sl"));
        let (id, _, stop) = fake.placed.lock().unwrap().last().cloned().unwrap();
        assert_eq!(
            (id, stop.aux_price, stop.parent_id),
            (ids[2], Some(85.0), ids[0])
        );
        assert_eq!(
            broker
                .order_status("", &ack.new_order_id)
                .await
                .unwrap()
                .asked
                .unwrap()
                .stop,
            Some(px(85))
        );

        let trail = intent(Exec::TrailingStop(Trail::Amount(px(5))), Tif::Day);
        broker.place_order("", &trail).await.unwrap();
        let trail_id = fake.placed.lock().unwrap().last().unwrap().0;
        let sent = fake.placed.lock().unwrap().len();
        let err = broker
            .replace_order(
                "",
                &trail.intent_id.to_string(),
                &ReplaceRequest {
                    leg: None,
                    tranche: None,
                    limit_price: None,
                    stop_price: Some(px(190)),
                    source: None,
                },
            )
            .await
            .unwrap_err();
        assert!(
            matches!(&err, BrokerageError::Unsupported(why) if why.contains("a stop price on TRAIL")),
            "{err:?}"
        );
        assert_eq!(fake.placed.lock().unwrap().len(), sent);

        fake.push(status(trail_id, OrderStatusKind::Cancelled, 0.0));
        settle().await;
        let err = broker
            .replace_order(
                "",
                &trail.intent_id.to_string(),
                &ReplaceRequest {
                    leg: None,
                    tranche: None,
                    limit_price: None,
                    stop_price: Some(px(191)),
                    source: None,
                },
            )
            .await
            .unwrap_err();
        assert!(matches!(err, BrokerageError::NotSent(_)), "{err}");
        assert!(matches!(
            broker
                .replace_order(
                    "",
                    "perm:9",
                    &ReplaceRequest {
                        leg: None,
                        tranche: None,
                        limit_price: Some(px(1)),
                        stop_price: None,
                        source: None,
                    }
                )
                .await,
            Err(BrokerageError::NotSent(_))
        ));

        let pair = oco();
        broker.place_order("", &pair).await.unwrap();
        let err = broker
            .replace_order(
                "",
                &pair.intent_id.to_string(),
                &ReplaceRequest {
                    leg: None,
                    tranche: None,
                    limit_price: Some(px(410)),
                    stop_price: None,
                    source: None,
                },
            )
            .await
            .unwrap_err();
        assert!(
            matches!(&err, BrokerageError::NotSent(why) if why.contains("tp or sl")),
            "{err}"
        );
    }

    /// A preview asks IB's what-if on the first order standing alone and
    /// places nothing: the answer also reaches the order stream, and a previewed
    /// intent never reads as an order.
    #[tokio::test]
    async fn a_preview_asks_what_if_on_the_first_order_alone() {
        let (fake, broker) = broker().await;
        *fake.what_if.lock().unwrap() = Some(ibapi::orders::OrderState {
            commission_and_fees: Some(1.25),
            warning_text: "Order size exceeds".into(),
            initial_margin_after: Some(5000.0),
            ..ibapi::orders::OrderState::default()
        });
        let preview = broker.preview_order("", &bracket()).await.unwrap();
        assert_eq!(preview.commission, Decimal::from_f64(1.25));
        assert_eq!(preview.warnings, ["Order size exceeds"]);
        assert_eq!(preview.raw["initial_margin_after"], 5000.0);
        let (_, contract, order) = fake.previewed.lock().unwrap()[0].clone();
        assert_eq!(contract.contract_id, 100_001);
        assert_eq!(
            (
                order.parent_id,
                order.transmit,
                type_code(&order.order_type)
            ),
            (0, true, "LMT")
        );
        assert_eq!(order.account, ACCOUNT);
        assert!(fake.placed.lock().unwrap().is_empty());

        *fake.what_if.lock().unwrap() = Some(ibapi::orders::OrderState {
            commission_and_fees: Some(f64::MAX),
            ..ibapi::orders::OrderState::default()
        });
        let unset = broker
            .preview_order("", &intent(Exec::Market, Tif::Day))
            .await
            .unwrap();
        assert_eq!((unset.commission, unset.warnings.len()), (None, 0));

        *fake.what_if.lock().unwrap() = Some(ibapi::orders::OrderState::default());
        let asked = intent(Exec::Limit(px(100)), Tif::Day);
        broker.preview_order("", &asked).await.unwrap();
        settle().await;
        assert!(matches!(
            broker.order_status("", &asked.intent_id.to_string()).await,
            Err(BrokerageError::NotFound(_))
        ));
    }

    /// Schwab's own order words, which IB has no field for and every builder
    /// here refuses, are declared on no class.
    #[test]
    fn no_class_declares_schwab_s_words() {
        let m = ibkr_capabilities();
        for class in InstrumentClass::ORDERABLE {
            let declared = &m.get(class).orders.constraints;
            for word in [
                ConstraintWord::DoNotReduce,
                ConstraintWord::TaxLot,
                ConstraintWord::ActivationPrice,
                ConstraintWord::StopLink,
                ConstraintWord::LimitLink,
                ConstraintWord::AllShares,
            ] {
                assert!(!declared.contains(&word), "{class:?} declares {word:?}");
            }
        }
    }

    /// What the engine reads off the adapter: a resting stop, a native
    /// bracket and OCO, a replace, and every word sent.
    #[tokio::test]
    async fn the_declaration_holds_what_is_sent() {
        let (_fake, broker) = broker().await;
        let equity = broker.protection().equity;
        assert_eq!(equity.native_bracket, NativeBracket::BracketNative);
        assert!(equity.oco && matches!(equity.resting_protective, RestingProtective::Scoped(_)));
        assert_eq!(broker.supports_replace(InstrumentClass::Equity), Tri::Yes);
        let orders = broker.capabilities().equity.orders;
        // Paper refused AUC, FOK and GTX on a SMART stock (201, 10052;
        // 2026-09-30), and GTX on an option.
        assert!(!orders.kinds.contains(&OrderWord::Auction));
        assert_eq!(orders.kinds.len(), 16);
        assert_eq!(
            orders.tifs,
            [
                TifWord::Day,
                TifWord::Gtc,
                TifWord::Gtd,
                TifWord::Ioc,
                TifWord::Dtc
            ]
        );
        assert!(orders.notional && !orders.fractional);
        assert_eq!(orders.constraints.len(), ConstraintWord::ALL.len() - 12);
        assert!(!orders.constraints.contains(&ConstraintWord::PegMinQty));
        for option_word in [ConstraintWord::Block, ConstraintWord::DeltaHedge] {
            assert!(!orders.constraints.contains(&option_word));
        }
        assert!(!orders.constraints.contains(&ConstraintWord::AddLiquidity));
        assert!(!orders.constraints.contains(&ConstraintWord::BookOnly));
        assert_eq!(orders.sessions, SessionSet::all());
        let option = broker.capabilities().option;
        assert!(option.trade && option.multi_leg && option.index_underlyings);
        assert!(option.orders.kinds.contains(&OrderWord::Vol));
        assert!(option.orders.kinds.contains(&OrderWord::MultiLeg));
        assert!(!option.orders.notional && !option.orders.fractional);
        assert_eq!(
            option.orders.sessions,
            SessionSet {
                h24: false,
                ..SessionSet::all()
            }
        );
        assert!(!option.orders.tifs.contains(&TifWord::Gtx));
        assert!(option.orders.tifs.contains(&TifWord::Fok));
        for word in ConstraintWord::ALL {
            assert_eq!(
                option.orders.constraints.contains(&word),
                !word.stock_only()
                    && !word.declared_only()
                    && !matches!(
                        word,
                        ConstraintWord::Oca
                            | ConstraintWord::NotHeld
                            | ConstraintWord::SweepToFill
                            | ConstraintWord::CrossExpiry
                    ),
                "{word:?}"
            );
        }
        assert_eq!(broker.protection().option, broker.protection().equity);
        assert_eq!(broker.supports_replace(InstrumentClass::Option), Tri::Yes);
        let future = broker.capabilities().future;
        assert!(future.trade && future.data && future.multi_leg);
        assert_eq!(
            future.orders.kinds,
            [
                OrderWord::Market,
                OrderWord::Limit,
                OrderWord::Stop,
                OrderWord::StopLimit,
                OrderWord::TrailingStop,
                OrderWord::Mit,
                OrderWord::Bracket,
                OrderWord::Oto,
                OrderWord::Oco,
                OrderWord::MultiLeg,
            ]
        );
        assert_eq!(
            future.orders.tifs,
            [TifWord::Day, TifWord::Gtc, TifWord::Gtd, TifWord::Ioc]
        );
        assert_eq!(future.orders.sessions, SessionSet::regular_only());
        assert_eq!(future.orders.short, Tri::Yes);
        assert!(!future.orders.notional && !future.orders.fractional);
        for word in [
            ConstraintWord::Activate,
            ConstraintWord::ActivateAt,
            ConstraintWord::Trigger,
            ConstraintWord::Route,
            ConstraintWord::ShowOnly,
            ConstraintWord::Adjust,
            ConstraintWord::Algo,
        ] {
            assert!(future.orders.constraints.contains(&word), "{word:?}");
        }
        for word in [
            ConstraintWord::Peg,
            ConstraintWord::NonDisplay,
            ConstraintWord::DiscretionaryPrice,
            ConstraintWord::Scale,
            ConstraintWord::Block,
            ConstraintWord::DeltaHedge,
            ConstraintWord::Oca,
            ConstraintWord::Active,
            ConstraintWord::AllOrNone,
            ConstraintWord::MinQty,
            ConstraintWord::NotHeld,
            ConstraintWord::SweepToFill,
        ] {
            assert!(!future.orders.constraints.contains(&word), "{word:?}");
        }
        assert_eq!(broker.protection().future, broker.protection().equity);
        assert_eq!(broker.supports_replace(InstrumentClass::Future), Tri::Yes);
        assert_eq!(
            broker.supports_replace(InstrumentClass::FutureOption),
            Tri::Yes
        );
        let fop = broker.capabilities().future_option;
        assert!(fop.trade && fop.data && !fop.multi_leg);
        assert_eq!(fop.orders.kinds, &future.orders.kinds[..9]);
        assert_eq!(fop.orders.short, Tri::Unverified);
        assert_eq!(
            (fop.orders.tifs, fop.orders.constraints),
            (future.orders.tifs, future.orders.constraints)
        );
        assert_eq!(
            broker.protection().future_option,
            broker.protection().equity
        );
    }

    /// A relaunched broker's book is empty: it finds the order it placed on
    /// the venue's lists by the `order_ref` it staked. A list may name a child
    /// before (or without) its entry: its key alone names its group, which lists as
    /// one order. An order neither list holds is `NotFound`, never a refusal that
    /// would end a filled order unbooked: the empty book cannot tell one IB never
    /// took from one that completed while Taji was down and aged out of IB's lists,
    /// or one working under another client id.
    #[tokio::test]
    async fn a_relaunch_finds_an_order_on_ibs_lists_by_its_ref_or_not_at_all() {
        for (case, intent) in [
            ("a lone order", intent(Exec::Limit(px(100)), Tif::Day)),
            ("a group, its members in reverse", oco()),
        ] {
            let (fake, broker) = broker().await;
            broker.place_order("", &intent).await.unwrap();
            let rows = fake.placed.lock().unwrap().clone();
            let ids: Vec<i32> = rows.iter().map(|p| p.0).collect();
            for (id, contract, order) in rows.into_iter().rev() {
                fake.open.lock().unwrap().push((
                    OrderData {
                        contract,
                        order,
                        ..OrderData::default()
                    },
                    ibapi::orders::OrderStatus {
                        order_id: id,
                        status: OrderStatusKind::Submitted,
                        ..ibapi::orders::OrderStatus::default()
                    },
                ));
            }
            let relaunched = relaunch(&fake).await;
            let listed = relaunched
                .orders_since("", "", taji_plugin::clock::now())
                .await
                .unwrap();
            let [found] = listed.as_slice() else {
                panic!("{case}: {listed:?}")
            };
            assert_eq!(found.order_id, intent.intent_id.to_string(), "{case}");
            assert_eq!(found.ref_id, relaunched.expected_ref(&intent), "{case}");
            assert_eq!(
                (found.state.as_str(), found.cancelable),
                ("submitted", true),
                "{case}"
            );
            assert_eq!(
                relaunched
                    .order_status("", &found.order_id)
                    .await
                    .unwrap()
                    .state,
                "submitted",
                "{case}"
            );
            relaunched.cancel_order("", &found.order_id).await.unwrap();
            assert_eq!(*fake.cancelled.lock().unwrap(), ids, "{case}");

            // A relaunch asked to cancel before it has read a list reads them
            // for it, and the stream's `Cancelled` then names the order.
            fake.cancelled.lock().unwrap().clear();
            let cold = relaunch(&fake).await;
            let cancelled = cold.cancel_order("", &found.order_id).await;
            assert_eq!(*fake.cancelled.lock().unwrap(), ids, "{case}");
            cancelled.unwrap();
            for id in ids {
                fake.push(status(id, OrderStatusKind::Cancelled, 0.0));
            }
            settle().await;
            let ended = cold.order_status("", &found.order_id).await.unwrap();
            assert_eq!(ended.state, "canceled", "{case}");
        }

        let (fake, broker) = broker().await;
        let absent = "01a0f107-8bc0-7020-992d-707300beeee4";
        let err = broker.cancel_order("", absent).await.unwrap_err();
        assert!(matches!(err, BrokerageError::NotFound(_)), "{err:?}");
        let err = broker.order_status("", absent).await.unwrap_err();
        assert!(matches!(err, BrokerageError::NotFound(_)), "{err:?}");
        assert!(fake.cancelled.lock().unwrap().is_empty());
    }

    /// The money path's rule: a failed positions read is an error, never a
    /// flat book. A Gateway logged in again as another user lists none of this
    /// account's rows: that is no flat book either, and no empty order list.
    #[tokio::test]
    async fn a_read_that_failed_or_lacks_the_account_is_an_error_not_a_flat_book() {
        let (fake, read) = broker().await;
        *fake.positions.lock().unwrap() = Some(Err(IbkrError::Unreachable("down".into())));
        assert!(read.positions("", "").await.is_err());

        let held = Position {
            account: ACCOUNT.into(),
            contract: Contract::stock("AAPL").build(),
            position: 3.0,
            average_cost: 201.5,
        };
        let other = Position {
            account: "DU0000000".into(),
            ..held.clone()
        };
        *fake.positions.lock().unwrap() = Some(Ok(vec![held, other]));
        let book = read.positions("", "").await.unwrap();
        assert_eq!(book.len(), 1);
        assert_eq!(book[0].instrument_id, "AAPL");
        assert_eq!(book[0].side_quantity, px(3));

        let (fake, broker) = broker().await;
        let now = taji_plugin::clock::now();
        *fake.accounts.lock().unwrap() = vec!["DU0000000".into()];
        let err = broker.positions("", "").await.unwrap_err();
        assert!(!err.to_string().contains(ACCOUNT), "{err}");
        assert!(broker.orders_since("", "", now).await.is_err());
        *fake.accounts.lock().unwrap() = vec!["DU0000000".into(), ACCOUNT.into()];
        assert!(broker.positions("", "").await.unwrap().is_empty());
        assert!(broker.orders_since("", "", now).await.unwrap().is_empty());
    }

    /// A stock or an option held in another currency is named with it, so it is
    /// never the USD listing's row, its cost is no dollar figure, and no order on
    /// the name reaches IB, lone or grouped.
    #[tokio::test]
    async fn a_holding_off_usd_never_reads_or_closes_as_the_us_listing() {
        let (fake, broker) = broker().await;
        let held = |currency: &str, position, average_cost| Position {
            account: ACCOUNT.into(),
            contract: Contract::stock("SHOP").in_currency(currency).build(),
            position,
            average_cost,
        };
        let mut call = held("CAD", 2.0, 900.0);
        call.contract = crate::contract::contract_of(
            &"option:SHOP270115C00100000".parse().unwrap(),
            EquitySession::Regular,
        )
        .unwrap();
        call.contract.currency = "CAD".into();
        *fake.positions.lock().unwrap() = Some(Ok(vec![
            held("CAD", 100.0, 140.0),
            held("USD", 7.0, 101.0),
            call,
        ]));
        let book = broker.positions("", "").await.unwrap();
        let rows: Vec<_> = book
            .iter()
            .map(|p| (p.instrument_id.as_str(), p.side_quantity, p.avg_entry_price))
            .collect();
        assert_eq!(
            rows,
            [
                ("SHOP.CAD", px(100), None),
                ("SHOP", px(7), Some(px(101))),
                ("SHOP270115C00100000.CAD", px(2), None),
            ]
        );
        let on_the_name = |mut asked: OrderIntent, name: &str| {
            if let OrderKind::Order { instrument, .. } = &mut asked.kind {
                *instrument = Instrument::Equity {
                    symbol: name.into(),
                };
            }
            asked
        };
        for name in ["SHOP.CAD", "SHOP270115C00100000.CAD"] {
            for asked in [intent(Exec::Market, Tif::Day), bracket()] {
                let asked = on_the_name(asked, name);
                let err = broker.place_order("", &asked).await.unwrap_err();
                assert!(
                    matches!(&err, BrokerageError::Unsupported(why) if why.contains(name)),
                    "{err:?}"
                );
            }
        }
        assert!(fake.placed.lock().unwrap().is_empty());
    }

    fn crypto(
        side: Side,
        qty: Decimal,
        exec: Exec,
        tif: Tif,
        notional: Option<Decimal>,
    ) -> OrderIntent {
        OrderIntent {
            kind: OrderKind::Order {
                instrument: Instrument::Crypto {
                    pair: "BTC/USD".into(),
                },
                side,
                qty,
                entry: Some(exec),
                exits: vec![],
                tif,
                session: EquitySession::Regular,
                notional,
                effect: None,
                constraints: None,
                chase: None,
            },
            ..intent(Exec::Market, Tif::Day)
        }
    }

    /// A crypto market or limit reaches IB on every tif, `minutes` as IB's
    /// own word, a market buy in dollars; a stop and a market buy in units
    /// are refused before the wire; the order and the held row read
    /// `BTC/USD`.
    #[tokio::test]
    async fn a_crypto_order_goes_on_every_tif_and_reads_its_pair() {
        let (fake, broker) = broker().await;
        let mut btc =
            crate::contract::contract_of(&it("crypto:BTC/USD"), EquitySession::Regular).unwrap();
        btc.contract_id = 100_003;
        fake.details(vec![ContractDetails {
            contract: btc.clone(),
            ..ContractDetails::default()
        }]);
        let tenth = Decimal::new(1, 1);
        for word in TifWord::ALL {
            let tif = match word {
                TifWord::Day => Tif::Day,
                TifWord::Gtc => Tif::Gtc,
                TifWord::Gtd => Tif::Gtd(GoodTill::Date(jiff::civil::date(2099, 1, 2))),
                TifWord::Ioc => Tif::Ioc,
                TifWord::Fok => Tif::Fok,
                TifWord::Dtc => Tif::Dtc,
                TifWord::Gtx => Tif::Gtx,
                TifWord::Minutes => Tif::Minutes,
                // Schwab's words, which IB has none of.
                TifWord::EndOfWeek | TifWord::EndOfMonth | TifWord::NextEndOfMonth => continue,
            };
            let asked = crypto(Side::Buy, tenth, Exec::Limit(px(60_000)), tif, None);
            let placed = broker.place_order("", &asked).await.unwrap();
            let (_, contract, order) = fake.placed.lock().unwrap().last().cloned().unwrap();
            assert_eq!(
                (
                    contract.contract_id,
                    type_code(&order.order_type),
                    order.total_quantity
                ),
                (100_003, "LMT", 0.1),
                "{word:?}"
            );
            let echoed = placed.asked.unwrap();
            assert_eq!((echoed.symbol.as_str(), echoed.tif), ("BTC/USD", Some(tif)));
            if word == TifWord::Minutes {
                assert_eq!(order.tif.as_str(), "Minutes");
            }
        }
        let dollars = crypto(
            Side::Buy,
            Decimal::ZERO,
            Exec::Market,
            Tif::Ioc,
            Some(px(5)),
        );
        broker.place_order("", &dollars).await.unwrap();
        let (_, _, order) = fake.placed.lock().unwrap().last().cloned().unwrap();
        assert_eq!(
            (
                type_code(&order.order_type),
                order.cash_qty,
                order.total_quantity,
                order.tif.as_str()
            ),
            ("MKT", Some(5.0), 0.0, "IOC")
        );
        let sell = crypto(Side::Sell, tenth, Exec::Market, Tif::Ioc, None);
        broker.place_order("", &sell).await.unwrap();

        let sent = fake.placed.lock().unwrap().len();
        for (refused, words) in [
            (
                crypto(Side::Buy, tenth, Exec::Market, Tif::Ioc, None),
                "a crypto market buy is sized in dollars (notional)",
            ),
            (
                crypto(Side::Sell, tenth, Exec::Stop(px(50_000)), Tif::Gtc, None),
                "crypto stop",
            ),
        ] {
            let err = broker.place_order("", &refused).await.unwrap_err();
            assert!(err.to_string().contains(words), "{err}");
        }
        let mut minutes = intent(Exec::Limit(px(100)), Tif::Minutes);
        minutes.intent_id = taji_plugin::ids::mint("intent");
        let err = broker.place_order("", &minutes).await.unwrap_err();
        assert!(err.to_string().contains("on tif minutes"), "{err}");
        assert_eq!(fake.placed.lock().unwrap().len(), sent);

        *fake.positions.lock().unwrap() = Some(Ok(vec![Position {
            account: ACCOUNT.into(),
            contract: btc,
            position: 0.25,
            average_cost: 61_000.0,
        }]));
        let book = broker.positions("", "").await.unwrap();
        assert_eq!(
            (book[0].instrument_id.as_str(), book[0].side_quantity),
            ("BTC/USD", Decimal::new(25, 2))
        );
    }

    fn status(id: i32, status: OrderStatusKind, filled: f64) -> OrderEvent {
        OrderEvent::Update(Box::new(ibapi::orders::OrderUpdate::OrderStatus(
            ibapi::orders::OrderStatus {
                order_id: id,
                status,
                filled,
                client_id: crate::fake::CLIENT,
                ..ibapi::orders::OrderStatus::default()
            },
        )))
    }

    fn status_perm(id: i32, status: OrderStatusKind, perm_id: i64) -> OrderEvent {
        OrderEvent::Update(Box::new(ibapi::orders::OrderUpdate::OrderStatus(
            ibapi::orders::OrderStatus {
                order_id: id,
                status,
                perm_id,
                client_id: crate::fake::CLIENT,
                ..ibapi::orders::OrderStatus::default()
            },
        )))
    }

    fn notice(id: i32, code: i32, message: &str) -> OrderEvent {
        OrderEvent::Notice(ibapi::notices::Notice {
            request_id: Some(id),
            code,
            message: message.into(),
            error_time: None,
            advanced_order_reject_json: None,
        })
    }

    fn execution(id: i32, intent: &OrderIntent, exec_id: &str) -> IbExecution {
        IbExecution {
            order_id: id,
            client_id: crate::fake::CLIENT,
            execution_id: exec_id.into(),
            account: ACCOUNT.into(),
            shares: 1.0,
            price: 100.0,
            order_ref: intent.intent_id.to_string(),
            ..IbExecution::default()
        }
    }

    fn filled_by_stream(fake: &FakeTws, id: i32, intent: &OrderIntent) {
        fake.push(status(id, OrderStatusKind::Filled, 1.0));
        fake.push(OrderEvent::Update(Box::new(OrderUpdate::ExecutionData(
            ExecutionData {
                request_id: -1,
                contract: Contract::stock("AAPL").build(),
                execution: execution(id, intent, "0001.01"),
            },
        ))));
        fake.push(OrderEvent::Update(Box::new(
            OrderUpdate::CommissionAndFeesReport(CommissionAndFeesReport {
                execution_id: "0001.01".into(),
                commission_and_fees: 1.0,
                ..CommissionAndFeesReport::default()
            }),
        )));
    }

    /// `order` as IB lists it under `status`.
    fn listed_as(contract: Contract, order: Order, status: OrderStatusKind) -> OrderData {
        let mut data = OrderData {
            contract,
            order,
            ..OrderData::default()
        };
        data.order_state.status = status;
        data
    }

    /// The fill of [`filled_by_stream`] as IB's executions list holds it.
    fn fill_rows(id: i32, intent: &OrderIntent) -> [Executions; 2] {
        [
            Executions::ExecutionData(ExecutionData {
                request_id: 1,
                contract: Contract::stock("AAPL").build(),
                execution: execution(id, intent, "0001.01"),
            }),
            Executions::CommissionAndFeesReport(CommissionAndFeesReport {
                execution_id: "0001.01".into(),
                commission_and_fees: 1.0,
                ..CommissionAndFeesReport::default()
            }),
        ]
    }

    /// A fresh process's broker on the same Gateway: its book is empty.
    async fn relaunch(fake: &Arc<FakeTws>) -> IbkrBroker {
        IbkrBroker::start(fake.clone(), ACCOUNT.into())
            .await
            .unwrap()
            .at_once()
    }

    /// A completed order lists with `order_id` -1 and may name client 0: after a
    /// relaunch the venue id the kernel holds still finds it, filled, and a fresh
    /// adapter's list names it under that key, never its perm id. A row under client
    /// 0 with a ref we never staked is not ours.
    #[tokio::test]
    async fn a_relaunch_finds_and_lists_a_completed_order_under_its_key() {
        let (fake, broker) = broker().await;
        let intent = intent(Exec::Limit(px(100)), Tif::Day);
        let placed = broker.place_order("", &intent).await.unwrap();
        let (id, contract, mut order) = fake.placed.lock().unwrap()[0].clone();
        order.filled_quantity = 1.0;
        order.client_id = 0;
        let mut ours = listed_as(contract, order, OrderStatusKind::Filled);
        let mut theirs = ours.clone();
        theirs.order.order_ref = "theirs-1".into();
        theirs.order.perm_id = 777;
        fake.completed
            .lock()
            .unwrap()
            .extend([ours.clone(), theirs]);
        fake.executions
            .lock()
            .unwrap()
            .extend(fill_rows(id, &intent));
        let relaunched = relaunch(&fake).await;
        let found = relaunched.order_status("", &placed.order_id).await.unwrap();
        assert_eq!(found.state, "filled");
        assert_eq!(found.legs[0].executions.len(), 1);
        assert_eq!(found.legs[0].executions[0].fee, Some(Decimal::ONE));
        assert!(
            fake.reached.lock().unwrap().is_empty(),
            "nothing short, nothing reached back for"
        );
        let listed = relaunched
            .orders_since("", "", taji_plugin::clock::now())
            .await
            .unwrap();
        assert!(
            listed
                .iter()
                .any(|o| o.order_id == placed.order_id && o.state == "filled"),
            "{listed:?}"
        );
        assert!(
            listed
                .iter()
                .any(|o| o.order_id == "perm:777" && o.ref_id.is_none()),
            "a completed row under client 0 with a ref we never staked is not ours: {listed:?}"
        );

        ours.order.perm_id = 888;
        *fake.completed.lock().unwrap() = vec![ours];
        fake.executions.lock().unwrap().clear();
        let fresh = relaunch(&fake).await;
        let listed = fresh
            .orders_since("", "", taji_plugin::clock::now())
            .await
            .unwrap();
        let row = listed
            .iter()
            .find(|o| o.order_id == placed.order_id)
            .unwrap_or_else(|| panic!("{listed:?}"));
        assert_eq!(row.ref_id.as_deref(), Some(placed.order_id.as_str()));
        assert_eq!(row.native_id.as_deref(), Some("888"));
        assert!(
            !listed.iter().any(|o| o.order_id == "perm:888"),
            "{listed:?}"
        );
    }

    /// A terminal order short of its executions reaches back for them once: from its
    /// ack in the book that saw it, not as far as IB keeps them, else from its
    /// completed day. Filled at 15:59, Taji quit before the commission landed,
    /// relaunched the next day: today's executions no longer hold the fill, and the
    /// order reads filled with its fee.
    #[tokio::test]
    async fn a_terminal_order_short_of_its_executions_reaches_back_for_them() {
        let limit = || intent(Exec::Limit(px(100)), Tif::Day);
        let (fake, acked) = broker().await;
        let placed = acked.place_order("", &limit()).await.unwrap();
        let (id, contract, mut order) = fake.placed.lock().unwrap()[0].clone();
        fake.push(status(id, OrderStatusKind::Filled, 1.0));
        settle().await;
        order.filled_quantity = 1.0;
        let data = listed_as(contract, order, OrderStatusKind::Filled);
        fake.completed.lock().unwrap().push(data);
        let before = taji_plugin::clock::now() - jiff::SignedDuration::from_mins(5);
        acked.order_status("", &placed.order_id).await.unwrap();
        let reached = fake.reached.lock().unwrap().clone();
        assert_eq!(reached.len(), 1, "{reached:?}");
        let from = jiff::civil::DateTime::strptime("%Y%m%d-%H:%M:%S", &reached[0])
            .unwrap()
            .to_zoned_datetime(jiff::tz::TimeZone::UTC)
            .unwrap()
            .timestamp();
        assert!(from >= before, "reached back to {from}, before the ack");

        let (fake, broker) = broker().await;
        let intent = limit();
        let placed = broker.place_order("", &intent).await.unwrap();
        let (id, contract, mut order) = fake.placed.lock().unwrap()[0].clone();
        order.filled_quantity = 1.0;
        let mut data = listed_as(contract, order, OrderStatusKind::Filled);
        let yesterday = taji_plugin::clock::now() - jiff::SignedDuration::from_hours(24);
        data.order_state.completed_time =
            format!("{} 15:59:58 America/New_York", yesterday.strftime("%Y%m%d"));
        fake.completed.lock().unwrap().push(data);
        fake.executions_back
            .lock()
            .unwrap()
            .extend(fill_rows(id, &intent));
        let relaunched = relaunch(&fake).await;
        let found = relaunched.order_status("", &placed.order_id).await.unwrap();
        assert_eq!(found.state, "filled", "{found:?}");
        assert_eq!(found.legs[0].executions[0].fee, Some(Decimal::ONE));
        let reached = fake.reached.lock().unwrap().clone();
        assert_eq!(reached.len(), 1, "{reached:?}");
        assert!(
            reached[0].starts_with(&yesterday.strftime("%Y%m%d").to_string()),
            "from the completed day: {reached:?}"
        );
    }

    /// Order ids are unique per client id only: another client's order with
    /// our id is not ours, and is never cancelled through our client.
    #[tokio::test]
    async fn a_foreign_clients_order_is_never_ours() {
        let (fake, broker) = broker().await;
        let intent = intent(Exec::Limit(px(100)), Tif::Day);
        let placed = broker.place_order("", &intent).await.unwrap();
        let (id, contract, order) = fake.placed.lock().unwrap()[0].clone();
        let theirs = Order {
            client_id: 9,
            perm_id: 555,
            order_ref: String::new(),
            ..order.clone()
        };
        let ours = Order {
            perm_id: 111,
            ..order
        };
        for (order, status) in [
            (ours, OrderStatusKind::PreSubmitted),
            (theirs, OrderStatusKind::PendingCancel),
        ] {
            let status = ibapi::orders::OrderStatus {
                order_id: id,
                client_id: order.client_id,
                perm_id: order.perm_id,
                status,
                ..ibapi::orders::OrderStatus::default()
            };
            let data = OrderData {
                contract: contract.clone(),
                order,
                ..OrderData::default()
            };
            fake.open.lock().unwrap().push((data, status));
        }
        let listed = broker
            .orders_since("", "", taji_plugin::clock::now())
            .await
            .unwrap();
        let foreign = listed
            .iter()
            .find(|o| o.ref_id.is_none())
            .expect("the foreign row lists");
        assert_ne!(foreign.order_id, placed.order_id);
        let ours = listed.iter().find(|o| o.order_id == placed.order_id);
        assert_eq!(
            (ours.map(|o| o.state.as_str()), foreign.state.as_str()),
            (Some("presubmitted"), "pendingcancel"),
            "each row its own status"
        );
        assert!(broker.cancel_order("", &foreign.order_id).await.is_err());
        assert!(fake.cancelled.lock().unwrap().is_empty());
        assert_eq!(
            foreign.asked.as_ref().and_then(|a| a.fixed.as_deref()),
            Some(FOREIGN_FIXED)
        );
    }

    /// An order the stream filled stays filled. IB's completed list may leave it
    /// out: it lists off the book, never as one IB has lost. 10148 (cannot cancel:
    /// filled) is no rejection, and nothing moves a terminal order: its leg states
    /// IB's cumulative filled quantity.
    #[tokio::test]
    async fn an_order_the_stream_filled_stays_filled_whatever_ib_lists_or_says_next() {
        let (fake, broker) = broker().await;
        let now = taji_plugin::clock::now();
        let intent = intent(Exec::Limit(px(100)), Tif::Day);
        let placed = broker.place_order("", &intent).await.unwrap();
        assert!(broker.orders_since("", "", now).await.unwrap().is_empty());
        let id = fake.placed.lock().unwrap()[0].0;
        filled_by_stream(&fake, id, &intent);
        settle().await;
        let listed = broker.orders_since("", "", now).await.unwrap();
        let rows: Vec<_> = (listed.iter())
            .map(|o| (o.order_id.as_str(), o.state.as_str()))
            .collect();
        assert_eq!(rows, [(placed.order_id.as_str(), "filled")]);

        fake.push(notice(
            id,
            10148,
            "OrderId that needs to be cancelled cannot be cancelled, state: Filled.",
        ));
        fake.push(notice(
            id,
            399,
            "Warning: your order will not be placed at the exchange until",
        ));
        fake.push(notice(id, 201, "Order rejected"));
        settle().await;
        let filled = broker.order_status("", &placed.order_id).await.unwrap();
        assert_eq!(filled.state, "filled");
        assert_eq!(filled.legs[0].filled, Some(Decimal::ONE));
        assert_eq!(filled.legs[0].executions[0].fee, Some(Decimal::ONE));
    }

    /// IB's words after a place, in order: each on the batch's `member`th
    /// order, `wait` ms after the one before, the status `words` names where
    /// `code` is 0 (its whole share filled under `Filled`), else a notice.
    fn speak_after_place(fake: &Arc<FakeTws>, said: Vec<(usize, i32, &'static str, u64)>) {
        let fake = Arc::clone(fake);
        tokio::spawn(async move {
            while fake.placed.lock().unwrap().is_empty() {
                tokio::task::yield_now().await;
            }
            for (member, code, words, wait) in said {
                tokio::time::sleep(std::time::Duration::from_millis(wait)).await;
                let id = fake.placed.lock().unwrap()[member].0;
                fake.push(if code == 0 {
                    let filled = if words == "Filled" { 1.0 } else { 0.0 };
                    status(id, words.parse().expect("a status"), filled)
                } else {
                    notice(id, code, words)
                });
            }
        });
    }

    /// An error IB never acks after is the order's end. What it spoke to a GTX limit
    /// on a SMART stock (paper, 2026-09-30) was 10052 and nothing after, the order in
    /// neither list: the place answers IB's words. Spoken after the place answered, a
    /// wait ago, on an order no list holds, the next read of the lists ends it in
    /// them. 10311 is an error IB acks the order after: it works, however late the
    /// ack comes inside the wait and though no list holds it before.
    #[tokio::test(start_paused = true)]
    async fn an_error_ib_never_acks_after_refuses_the_place_or_ends_the_order_a_wait_on() {
        let routed = "This order will be directly routed to ISLAND.";
        for (case, tif, said, want) in [
            (
                "nothing after it",
                Tif::Gtx,
                vec![(0, 10052, "Invalid time in force:GTX", 0)],
                Err("ibkr: [10052] Invalid time in force:GTX"),
            ),
            (
                "an ack at once",
                Tif::Day,
                vec![(0, 10311, routed, 0), (0, 0, "Submitted", 0)],
                Ok(("submitted", true)),
            ),
            (
                "an ack 300 ms on",
                Tif::Day,
                vec![(0, 10311, routed, 0), (0, 0, "Submitted", 300)],
                Ok(("submitted", true)),
            ),
        ] {
            let (fake, mut broker) = broker().await;
            broker.answer_wait = ANSWER_WAIT;
            speak_after_place(&fake, said);
            let placed = broker
                .place_order("", &intent(Exec::Limit(px(100)), tif))
                .await;
            match want {
                Err(words) => assert!(
                    matches!(&placed, Err(BrokerageError::OrderRejected(why)) if why == words),
                    "{case}: {placed:?}"
                ),
                Ok(want) => {
                    let id = placed.unwrap().order_id;
                    let row = broker.order_status("", &id).await.unwrap();
                    assert_eq!((row.state.as_str(), row.cancelable), want, "{case}");
                }
            }
        }

        let (fake, mut broker) = broker().await;
        broker.answer_wait = std::time::Duration::from_millis(50);
        let placed = broker
            .place_order("", &intent(Exec::Limit(px(100)), Tif::Gtx))
            .await
            .unwrap();
        let id = fake.placed.lock().unwrap()[0].0;
        fake.push(notice(id, 10052, "Invalid time in force:GTX"));
        settle().await;
        let row = broker.order_status("", &placed.order_id).await.unwrap();
        assert_eq!(row.state, "pendingsubmit");
        tokio::time::sleep(std::time::Duration::from_millis(60)).await;
        let row = broker.order_status("", &placed.order_id).await.unwrap();
        assert_eq!(
            (row.state.as_str(), row.why.as_deref()),
            ("rejected", Some("[10052] Invalid time in force:GTX"))
        );
    }

    /// The place waits its answer for IB's perm id, the order's native id. A Gateway
    /// that never answers the order ends the call inside the stadium's 10 s, as the
    /// outcome reconcile settles.
    #[tokio::test(start_paused = true)]
    async fn a_place_waits_for_ibs_perm_id_inside_the_stadiums_bound() {
        let (fake, mut answered) = broker().await;
        answered.answer_wait = ANSWER_WAIT;
        let speaker = Arc::clone(&fake);
        tokio::spawn(async move {
            while speaker.placed.lock().unwrap().is_empty() {
                tokio::task::yield_now().await;
            }
            let id = speaker.placed.lock().unwrap()[0].0;
            speaker.push(status(id, OrderStatusKind::PreSubmitted, 0.0));
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
            speaker.push(status_perm(id, OrderStatusKind::Submitted, 4242));
        });
        let placed = answered
            .place_order("", &intent(Exec::Limit(px(100)), Tif::Day))
            .await
            .unwrap();
        assert_eq!(placed.native_id.as_deref(), Some("4242"), "{placed:?}");

        let (fake, broker) = broker().await;
        fake.place_hangs
            .store(true, std::sync::atomic::Ordering::SeqCst);
        let started = tokio::time::Instant::now();
        let err = broker
            .place_order("", &intent(Exec::Market, Tif::Day))
            .await
            .unwrap_err();
        assert!(matches!(err, BrokerageError::AckedUnconfirmed(_)), "{err}");
        assert!(started.elapsed() < std::time::Duration::from_secs(10));
    }

    /// An order placed `inactive` that IB lists `Inactive` is held, open and
    /// cancellable, to a relaunch that first meets it on the list too; a refusal's
    /// words on it still make it rejected, and so does an error IB spoke before any
    /// ack, which a later `Inactive` leaves so.
    #[tokio::test]
    async fn a_deactivated_order_listed_inactive_is_held_not_refused() {
        let (fake, acked) = broker().await;
        let c = Constraints {
            inactive: true,
            ..Constraints::default()
        };
        let placed = acked
            .place_order("", &constrained(Exec::Limit(px(100)), c.clone()))
            .await
            .unwrap();
        let id = fake.placed.lock().unwrap()[0].0;
        fake.push(status(id, OrderStatusKind::Inactive, 0.0));
        settle().await;
        let row = acked.order_status("", &placed.order_id).await.unwrap();
        assert_eq!((row.state.as_str(), row.cancelable), ("presubmitted", true));

        let (_, contract, order) = fake.placed.lock().unwrap()[0].clone();
        let mut listed = OrderData {
            contract,
            order,
            ..OrderData::default()
        };
        listed.order_state.status = OrderStatusKind::Inactive;
        let (again, _) = broker().await;
        again.open.lock().unwrap().push((
            listed,
            ibapi::orders::OrderStatus {
                order_id: id,
                client_id: crate::fake::CLIENT,
                status: OrderStatusKind::Inactive,
                ..ibapi::orders::OrderStatus::default()
            },
        ));
        let relaunched = IbkrBroker::start(again, ACCOUNT.into())
            .await
            .unwrap()
            .at_once();
        let row = relaunched.order_status("", &placed.order_id).await.unwrap();
        assert_eq!((row.state.as_str(), row.cancelable), ("presubmitted", true));

        fake.push(status(id, OrderStatusKind::Cancelled, 0.0));
        settle().await;
        let row = acked.order_status("", &placed.order_id).await.unwrap();
        assert_eq!(row.state, "canceled");

        let refused = acked
            .place_order("", &constrained(Exec::Limit(px(100)), c.clone()))
            .await
            .unwrap();
        let id = fake.placed.lock().unwrap()[1].0;
        fake.push(notice(id, 201, "Order rejected - reason: deactivate"));
        settle().await;
        let row = acked.order_status("", &refused.order_id).await.unwrap();
        assert_eq!(row.state, "rejected");

        let (fake, broker) = broker().await;
        let placed = broker
            .place_order("", &constrained(Exec::Limit(px(100)), c))
            .await
            .unwrap();
        let (id, contract, order) = fake.placed.lock().unwrap()[0].clone();
        fake.push(notice(
            id,
            10311,
            "This order will be directly routed to ISLAND.",
        ));
        let mut data = OrderData {
            contract,
            order: Order {
                order_id: id,
                client_id: crate::fake::CLIENT,
                ..order
            },
            ..OrderData::default()
        };
        data.order_state.status = OrderStatusKind::Inactive;
        fake.push(open_order(data));
        fake.push(status(id, OrderStatusKind::Inactive, 0.0));
        settle().await;
        let row = broker.order_status("", &placed.order_id).await.unwrap();
        assert_eq!(
            (row.state.as_str(), row.cancelable, row.why.as_deref()),
            (
                "rejected",
                false,
                Some("[10311] This order will be directly routed to ISLAND.")
            ),
            "{row:?}"
        );
    }

    /// A refused member takes every other working member of its group with
    /// it. The place is unconfirmed while IB has said nothing of one it
    /// cancels; once one was acked, the group is the refresh pass's to follow
    /// through the cancels.
    #[tokio::test(start_paused = true)]
    async fn a_refused_member_cancels_its_whole_group() {
        let refused = "Order rejected - reason:Order was discarded.";
        // An OCO's stop refused: its take-profit goes too.
        let (fake, mut oco_side) = broker().await;
        oco_side.answer_wait = ANSWER_WAIT;
        speak_after_place(&fake, vec![(1, 201, refused, 0)]);
        let err = oco_side.place_order("", &oco()).await.unwrap_err();
        assert!(
            matches!(&err, BrokerageError::AckedUnconfirmed(why) if why.contains(refused)),
            "{err:?}"
        );
        let ids: Vec<i32> = fake.placed.lock().unwrap().iter().map(|p| p.0).collect();
        assert_eq!(*fake.cancelled.lock().unwrap(), [ids[0]]);

        // A bracket's acked entry and its stop go with its refused
        // take-profit; the place answers the group.
        let (fake, mut acked) = broker().await;
        acked.answer_wait = ANSWER_WAIT;
        speak_after_place(&fake, vec![(0, 0, "Submitted", 0), (1, 201, refused, 0)]);
        let intent = bracket();
        let placed = acked.place_order("", &intent).await.unwrap();
        assert_eq!(placed.order_id, intent.intent_id.to_string());
        let ids: Vec<i32> = fake.placed.lock().unwrap().iter().map(|p| p.0).collect();
        let mut cancelled = fake.cancelled.lock().unwrap().clone();
        cancelled.sort_unstable();
        assert_eq!(cancelled, [ids[0], ids[2]]);

        // A bracket's entry filled and its take-profit refused before IB's first
        // word on its stop: the fill alone makes the group one to follow.
        let (fake, mut filled) = broker().await;
        filled.answer_wait = ANSWER_WAIT;
        speak_after_place(&fake, vec![(0, 0, "Filled", 0), (1, 201, refused, 0)]);
        let intent = bracket();
        let placed = filled.place_order("", &intent).await;
        let ids: Vec<i32> = fake.placed.lock().unwrap().iter().map(|p| p.0).collect();
        assert_eq!(*fake.cancelled.lock().unwrap(), [ids[2]]);
        assert_eq!(
            placed.expect("the group").order_id,
            intent.intent_id.to_string()
        );

        // An OCO's stop refused before its take-profit's ack: the place waits
        // for that ack, and answers the group.
        let (fake, mut late) = broker().await;
        late.answer_wait = ANSWER_WAIT;
        speak_after_place(&fake, vec![(1, 201, refused, 0), (0, 0, "Submitted", 300)]);
        let placed = late.place_order("", &oco()).await.unwrap();
        assert_eq!(placed.state, "submitted");
        let ids: Vec<i32> = fake.placed.lock().unwrap().iter().map(|p| p.0).collect();
        assert_eq!(*fake.cancelled.lock().unwrap(), [ids[0]]);

        // A bracket's refused entry, its children cancelled with it: no member
        // was acked, so the place is refused.
        let (fake, mut entry) = broker().await;
        entry.answer_wait = ANSWER_WAIT;
        speak_after_place(
            &fake,
            vec![
                (0, 201, refused, 0),
                (1, 202, "Order Canceled - reason:", 0),
                (2, 202, "Order Canceled - reason:", 0),
            ],
        );
        let err = entry.place_order("", &bracket()).await.unwrap_err();
        assert!(matches!(err, BrokerageError::OrderRejected(_)), "{err:?}");
    }

    /// An order IB ended carries the words of its refusal alone, off the
    /// stream's 201, whatever status comes before or after it, or, the stream
    /// missed, off the completed list a working order's status re-reads, where IB
    /// lists it `Cancelled` with "Rejected by System" (paper, 2026-09-30): they
    /// replace an error IB spoke before, and an error IB acked the order after is
    /// not the words of a later end.
    #[tokio::test]
    async fn an_order_ib_ended_carries_its_refusals_own_words() {
        let routed = "This order will be directly routed to ISLAND.";
        // The id the fake hands out first.
        let id = 100;
        for (case, tif, said, listed, want) in [
            (
                "a 201 after the ack",
                Tif::Fok,
                vec![
                    status(id, OrderStatusKind::PreSubmitted, 0.0),
                    notice(id, 201, "Order rejected - reason:FOK is invalid"),
                ],
                None,
                (
                    "rejected",
                    Some("[201] Order rejected - reason:FOK is invalid"),
                ),
            ),
            // Paper's NYSE route under the precautionary setting (2026-09-30).
            (
                "a 201 between two of IB's `Cancelled`",
                Tif::Day,
                vec![
                    notice(id, 10311, "This order will be directly routed to NYSE."),
                    status(id, OrderStatusKind::Submitted, 0.0),
                    status(id, OrderStatusKind::Cancelled, 0.0),
                    notice(id, 201, "Order rejected - reason:Order was discarded."),
                    status(id, OrderStatusKind::Cancelled, 0.0),
                ],
                None,
                (
                    "rejected",
                    Some("[201] Order rejected - reason:Order was discarded."),
                ),
            ),
            (
                "refused on the completed list",
                Tif::Fok,
                vec![],
                Some("Rejected by System:\nThe time-in-force FOK is invalid"),
                (
                    "rejected",
                    Some("Rejected by System: The time-in-force FOK is invalid"),
                ),
            ),
            (
                "refused on the completed list after an error",
                Tif::Day,
                vec![notice(id, 10311, routed)],
                Some("Rejected by System:\nOrder was discarded."),
                ("rejected", Some("Rejected by System: Order was discarded.")),
            ),
            (
                "an error, its ack, then an end",
                Tif::Day,
                vec![
                    notice(id, 10311, routed),
                    status(id, OrderStatusKind::Submitted, 0.0),
                    status(id, OrderStatusKind::Inactive, 0.0),
                ],
                None,
                ("rejected", None),
            ),
            (
                "canceled on the completed list",
                Tif::Day,
                vec![],
                Some(""),
                ("canceled", None),
            ),
        ] {
            let (fake, broker) = broker().await;
            let placed = broker
                .place_order("", &intent(Exec::Limit(px(100)), tif))
                .await
                .unwrap();
            let (first, contract, order) = fake.placed.lock().unwrap()[0].clone();
            assert_eq!(first, id);
            for event in said {
                fake.push(event);
            }
            settle().await;
            if let Some(words) = listed {
                let mut data = listed_as(contract, order, OrderStatusKind::Cancelled);
                data.order_state.completed_status = words.into();
                fake.completed.lock().unwrap().push(data);
            }
            let row = broker.order_status("", &placed.order_id).await.unwrap();
            assert_eq!((row.state.as_str(), row.why.as_deref()), want, "{case}");
        }

        // Of two orders in one book, a completed row ends its own.
        let (fake, broker) = broker().await;
        let limit = || intent(Exec::Limit(px(100)), Tif::Fok);
        broker.place_order("", &limit()).await.unwrap();
        fake.push(status(id, OrderStatusKind::PreSubmitted, 0.0));
        fake.push(notice(id, 201, "Order rejected - reason:FOK is invalid"));
        settle().await;
        let second = broker.place_order("", &limit()).await.unwrap();
        let (_, contract, order) = fake.placed.lock().unwrap()[1].clone();
        let mut data = listed_as(contract, order, OrderStatusKind::Cancelled);
        data.order_state.completed_status = "Rejected by System:\nOrder was discarded.".into();
        fake.completed.lock().unwrap().push(data);
        let row = broker.order_status("", &second.order_id).await.unwrap();
        assert_eq!(
            (row.state.as_str(), row.why.as_deref()),
            ("rejected", Some("Rejected by System: Order was discarded."))
        );
    }

    /// A lagged order stream (-6) or a reconnect (-8) re-lists at once and wakes, as
    /// each folded order event does. ibapi's order stream survives a reconnect and
    /// marks nothing in it: the notice stream's -8, and a 1101, re-read the lists
    /// too. Each of those wakes, as a 1102 does; a loss or a farm notice does neither.
    #[tokio::test]
    async fn each_order_event_and_restore_wakes_and_what_may_be_lost_is_re_listed() {
        use std::sync::atomic::Ordering;
        let (fake, broker) = broker().await;
        let mut wakes = broker.wakes();
        let mut woken = || std::iter::from_fn(|| wakes.try_recv().ok()).count();
        for code in [crate::tws::LAG_CODE, crate::tws::RECONNECT_CODE] {
            let before = fake.lists.load(Ordering::SeqCst);
            fake.push(OrderEvent::Notice(crate::tws::synthesized(code)));
            settle().await;
            assert!(fake.lists.load(Ordering::SeqCst) > before, "{code}");
            assert_eq!(woken(), 1, "{code}");
        }
        for (code, reads, heard) in [
            (crate::tws::RECONNECT_CODE, 1, 1),
            (1101, 1, 1),
            (1100, 0, 0),
            (2104, 0, 0),
            (1101, 1, 1),
            (1102, 0, 1),
        ] {
            let before = fake.lists.load(Ordering::SeqCst);
            fake.push_notice(code);
            settle().await;
            assert_eq!(fake.lists.load(Ordering::SeqCst), before + reads, "{code}");
            assert_eq!(woken(), heard, "{code} on the notice stream");
        }
        broker
            .place_order("", &intent(Exec::Limit(px(100)), Tif::Day))
            .await
            .unwrap();
        let id = fake.placed.lock().unwrap()[0].0;
        fake.push(status(id, OrderStatusKind::Submitted, 0.0));
        fake.push(OrderEvent::Notice(crate::tws::synthesized(
            crate::tws::RECONNECT_CODE,
        )));
        settle().await;
        assert_eq!(woken(), 2, "the status and the re-list");
    }

    /// Past a 1100 the Gateway keeps what it is sent and releases it once IB
    /// is back, at a price nobody saw: place, replace and exercise are refused
    /// unsent until a restore.
    #[tokio::test(start_paused = true)]
    async fn nothing_is_sent_while_the_gateway_has_lost_ib() {
        let (fake, broker) = broker().await;
        let placed = broker
            .place_order("", &intent(Exec::Limit(px(100)), Tif::Day))
            .await
            .unwrap();
        fake.push_notice(1100);
        settle().await;
        let lost =
            |e: &BrokerageError| matches!(e, BrokerageError::NotSent(why) if why.contains("1100"));
        let place = broker
            .place_order("", &intent(Exec::Limit(px(100)), Tif::Day))
            .await
            .unwrap_err();
        assert!(lost(&place), "{place:?}");
        let reprice = ReplaceRequest {
            leg: None,
            tranche: None,
            limit_price: Some(px(101)),
            stop_price: None,
            source: None,
        };
        let replace = broker
            .replace_order("", &placed.order_id, &reprice)
            .await
            .unwrap_err();
        assert!(lost(&replace), "{replace:?}");
        let exercise = broker
            .exercise(&exercise_of(
                Some(Decimal::ONE),
                ExerciseAction::Exercise,
                false,
            ))
            .await
            .unwrap_err();
        assert!(lost(&exercise), "{exercise:?}");
        assert_eq!(fake.placed.lock().unwrap().len(), 1);
        assert!(fake.exercised.lock().unwrap().is_empty());
        fake.push_notice(1102);
        settle().await;
        broker
            .place_order("", &intent(Exec::Limit(px(100)), Tif::Day))
            .await
            .unwrap();
        assert_eq!(fake.placed.lock().unwrap().len(), 2);
    }

    /// The order id is ibapi's local counter, no message: a read budget
    /// spent by data reads leaves a bracket sent whole, with no member
    /// tracked that was never sent.
    #[tokio::test(start_paused = true)]
    async fn a_spent_read_budget_still_places_a_bracket() {
        let fake = Arc::new(FakeTws::default());
        let mut contract = Contract::stock("AAPL").build();
        contract.contract_id = 100_001;
        fake.details(vec![ContractDetails {
            contract,
            ..ContractDetails::default()
        }]);
        let tws = Arc::new(crate::tws::Metered::new(fake.clone()));
        let broker = IbkrBroker::start(tws.clone(), ACCOUNT.into())
            .await
            .unwrap()
            .at_once();
        // Resolves AAPL once, so the bracket reads nothing before its ids.
        broker
            .place_order("", &intent(Exec::Limit(px(100)), Tif::Day))
            .await
            .unwrap();
        tokio::time::advance(std::time::Duration::from_secs(2)).await;
        for _ in 0..48 {
            tws.server_time().await.unwrap();
        }
        let intent = bracket();
        let placed = broker.place_order("", &intent).await;
        let key = intent.intent_id.to_string();
        let tracked: Vec<i32> = (lock(&broker.book).members(&key).iter())
            .map(|(_, t)| t.ib_id)
            .collect();
        assert!(placed.is_ok(), "{placed:?}; tracked {tracked:?}");
        assert_eq!(tracked.len(), 3);
        assert_eq!(fake.batches.lock().unwrap().last(), Some(&tracked));
    }

    /// An order whose terms changed at IB (edited in TWS, or an OCA sibling's
    /// fill cut it) reads as IB holds it, and a reprice keeps the change.
    #[tokio::test]
    async fn an_order_edited_in_tws_reprices_on_the_terms_ib_holds() {
        let (fake, broker) = broker().await;
        let mut asked = intent(Exec::Limit(px(100)), Tif::Day);
        if let OrderKind::Order { qty, .. } = &mut asked.kind {
            *qty = px(10);
        }
        let placed = broker.place_order("", &asked).await.unwrap();
        let (id, contract, mut order) = fake.placed.lock().unwrap()[0].clone();
        order.order_id = id;
        order.client_id = crate::fake::CLIENT;
        order.total_quantity = 4.0;
        order.limit_price = Some(99.0);
        order.tif = IbTimeInForce::GoodTillCanceled;
        let mut data = OrderData {
            contract,
            order,
            ..OrderData::default()
        };
        data.order_state.status = OrderStatusKind::Submitted;
        fake.push(OrderEvent::Update(Box::new(OrderUpdate::OpenOrder(data))));
        settle().await;
        let terms = lock(&broker.book)
            .view(&placed.order_id)
            .and_then(|o| o.asked)
            .unwrap();
        assert_eq!(
            (terms.symbol.as_str(), terms.qty, terms.limit, terms.tif),
            ("AAPL", px(4), Some(px(99)), Some(Tif::Gtc))
        );
        broker
            .replace_order(
                "",
                &placed.order_id,
                &ReplaceRequest {
                    leg: None,
                    tranche: None,
                    limit_price: Some(px(101)),
                    stop_price: None,
                    source: None,
                },
            )
            .await
            .unwrap();
        let (again, _, sent) = fake.placed.lock().unwrap().last().cloned().unwrap();
        assert_eq!(
            (again, sent.total_quantity, sent.limit_price, sent.tif),
            (id, 4.0, Some(101.0), IbTimeInForce::GoodTillCanceled)
        );

        // A limit IB filled in on an order sent with none, and a row naming no
        // quantity, are no edit.
        let mtl = intent(Exec::Mtl, Tif::Day);
        let placed = broker.place_order("", &mtl).await.unwrap();
        let (_, contract, order) = fake.placed.lock().unwrap().last().cloned().unwrap();
        fake.push(open_order(OrderData {
            contract,
            order: Order {
                limit_price: Some(101.0),
                total_quantity: 0.0,
                ..order
            },
            ..OrderData::default()
        }));
        settle().await;
        let row = lock(&broker.book).view(&placed.order_id).unwrap();
        assert_eq!(row.state, "submitted", "the row was read");
        let terms = row.asked.unwrap();
        assert_eq!((terms.qty, terms.limit), (Decimal::ONE, None));
    }

    /// A refusal Taji reads off a notice, never off IB's status, is not the last
    /// word. An error younger than the place's wait ends nothing on another read of
    /// the lists, which may predate the order; an order read as refused works again
    /// once IB's open list names it working.
    #[tokio::test]
    async fn an_inferred_refusal_waits_out_the_place_and_heals_when_ib_lists_it_working() {
        let limit = || intent(Exec::Limit(px(100)), Tif::Day);
        let (fake, mut waiting) = broker().await;
        let placed = waiting.place_order("", &limit()).await.unwrap();
        let id = fake.placed.lock().unwrap()[0].0;
        fake.push(notice(
            id,
            10311,
            "This order will be directly routed to ISLAND.",
        ));
        settle().await;
        waiting.answer_wait = ANSWER_WAIT;
        waiting.resync().await.unwrap();
        let row = waiting.order_status("", &placed.order_id).await.unwrap();
        assert_eq!(
            (row.state.as_str(), row.cancelable),
            ("pendingsubmit", true)
        );

        let (fake, broker) = broker().await;
        let placed = broker.place_order("", &limit()).await.unwrap();
        let (id, contract, order) = fake.placed.lock().unwrap()[0].clone();
        fake.push(status(id, OrderStatusKind::Submitted, 0.0));
        fake.push(notice(id, 201, "Order rejected - reason:Not now."));
        settle().await;
        let row = broker.order_status("", &placed.order_id).await.unwrap();
        assert_eq!(row.state, "rejected");
        fake.open.lock().unwrap().push((
            listed_as(contract, order, OrderStatusKind::Submitted),
            ibapi::orders::OrderStatus {
                order_id: id,
                client_id: crate::fake::CLIENT,
                status: OrderStatusKind::Submitted,
                ..ibapi::orders::OrderStatus::default()
            },
        ));
        broker
            .orders_since("", "", taji_plugin::clock::now())
            .await
            .unwrap();
        let row = broker.order_status("", &placed.order_id).await.unwrap();
        assert_eq!(
            (row.state.as_str(), row.cancelable, row.why),
            ("submitted", true, None)
        );
    }

    #[tokio::test]
    async fn each_ib_status_reads_a_known_word() {
        let (fake, broker) = broker().await;
        for (kind, word, cancelable) in [
            (OrderStatusKind::PendingCancel, "pendingcancel", true),
            (OrderStatusKind::ApiCancelled, "canceled", false),
            (OrderStatusKind::Inactive, "rejected", false),
            (OrderStatusKind::ApiPending, "pendingsubmit", false),
            (OrderStatusKind::Unknown("Odd".into()), "unknown", false),
        ] {
            let placed = broker
                .place_order("", &intent(Exec::Limit(px(100)), Tif::Day))
                .await
                .unwrap();
            let id = fake.placed.lock().unwrap().last().unwrap().0;
            fake.push(status(id, kind.clone(), 0.0));
            settle().await;
            let got = broker.order_status("", &placed.order_id).await.unwrap();
            assert_eq!(
                (got.state.as_str(), got.cancelable),
                (word, cancelable),
                "{kind:?}"
            );
        }
    }

    fn open_order(data: OrderData) -> OrderEvent {
        OrderEvent::Update(Box::new(OrderUpdate::OpenOrder(data)))
    }

    fn execution_row(id: i32, intent: &OrderIntent, exec_id: &str) -> OrderEvent {
        OrderEvent::Update(Box::new(OrderUpdate::ExecutionData(ExecutionData {
            request_id: -1,
            contract: Contract::stock("AAPL").build(),
            execution: execution(id, intent, exec_id),
        })))
    }

    fn commission(exec_id: &str) -> OrderEvent {
        OrderEvent::Update(Box::new(OrderUpdate::CommissionAndFeesReport(
            CommissionAndFeesReport {
                execution_id: exec_id.into(),
                commission_and_fees: 1.0,
                ..CommissionAndFeesReport::default()
            },
        )))
    }

    /// An order IB ended is not done until every share it filled has landed with its
    /// commission. A stale status says 0 filled while an execution is known: that
    /// execution's commission is waited for, and an order IB then calls `Inactive`
    /// was no rejection. A lag dropped the status that said 1 filled, then a 202
    /// cancelled the rest: the re-list's filled quantity still counts.
    #[tokio::test]
    async fn an_ended_order_is_not_done_until_its_fill_lands_with_its_commission() {
        for (end, word) in [
            (OrderStatusKind::Cancelled, "canceled"),
            (OrderStatusKind::Inactive, "terminal_partial"),
        ] {
            let (fake, broker) = broker().await;
            let intent = intent(Exec::Limit(px(100)), Tif::Day);
            let placed = broker.place_order("", &intent).await.unwrap();
            let id = fake.placed.lock().unwrap()[0].0;
            fake.push(status(id, end, 0.0));
            fake.push(execution_row(id, &intent, "0001.01"));
            settle().await;
            let held = broker.order_status("", &placed.order_id).await.unwrap();
            assert_eq!(held.state, "partially_filled", "{word}: {held:?}");
            fake.push(commission("0001.01"));
            settle().await;
            let done = broker.order_status("", &placed.order_id).await.unwrap();
            assert_eq!(done.state, word);
            assert_eq!(done.legs[0].executions.len(), 1, "{word}");
        }

        let (fake, broker) = broker().await;
        let intent = intent(Exec::Limit(px(100)), Tif::Day);
        let placed = broker.place_order("", &intent).await.unwrap();
        let (id, contract, mut order) = fake.placed.lock().unwrap()[0].clone();
        fake.push(notice(id, 202, "Order Canceled - reason:"));
        settle().await;
        order.filled_quantity = 1.0;
        let data = listed_as(contract, order, OrderStatusKind::Cancelled);
        fake.completed.lock().unwrap().push(data);
        fake.push(OrderEvent::Notice(crate::tws::synthesized(
            crate::tws::LAG_CODE,
        )));
        settle().await;
        let held = broker.order_status("", &placed.order_id).await.unwrap();
        assert_eq!(held.state, "partially_filled", "{held:?}");
        fake.executions
            .lock()
            .unwrap()
            .extend(fill_rows(id, &intent));
        let done = broker.order_status("", &placed.order_id).await.unwrap();
        assert_eq!(done.state, "canceled");
        assert_eq!(done.legs[0].executions.len(), 1);
    }

    /// IB may name an order's perm id after the place answered: the next read carries
    /// it. A status under client id 0 names only an order id, which another client
    /// may share: once the perm id is known, it must match. Our own client's status
    /// names none once the book knows it: it is still ours, and applied.
    #[tokio::test]
    async fn a_perm_id_named_late_is_read_and_a_client_zero_status_must_match_it() {
        for (named_on, perm_id) in [("an open order", 111), ("a status", 4243)] {
            let (fake, broker) = broker().await;
            let placed = broker
                .place_order("", &intent(Exec::Limit(px(100)), Tif::Day))
                .await
                .unwrap();
            assert_eq!(placed.native_id, None, "{named_on}");
            let (id, contract, mut order) = fake.placed.lock().unwrap()[0].clone();
            order.perm_id = perm_id;
            fake.push(if named_on == "a status" {
                status_perm(id, OrderStatusKind::Submitted, perm_id)
            } else {
                open_order(listed_as(contract, order, OrderStatusKind::Submitted))
            });
            settle().await;
            let row = broker.order_status("", &placed.order_id).await.unwrap();
            assert_eq!(row.native_id, Some(perm_id.to_string()), "{named_on}");

            fake.push(OrderEvent::Update(Box::new(
                ibapi::orders::OrderUpdate::OrderStatus(ibapi::orders::OrderStatus {
                    order_id: id,
                    status: OrderStatusKind::Cancelled,
                    perm_id: 222,
                    client_id: 0,
                    ..ibapi::orders::OrderStatus::default()
                }),
            )));
            settle().await;
            let row = broker.order_status("", &placed.order_id).await.unwrap();
            assert_eq!(row.state, "submitted", "{named_on}: another client's");

            fake.push(status_perm(id, OrderStatusKind::Cancelled, 0));
            settle().await;
            let row = broker.order_status("", &placed.order_id).await.unwrap();
            assert_eq!(row.state, "canceled", "{named_on}: {row:?}");
        }
    }

    /// The paper walk's sequence after hours: IB holds the order for the open
    /// with a 399 warning, our cancel ends it, and the completed list carries
    /// it at `order_id` -1 under our client and its own order id.
    #[tokio::test]
    async fn an_order_held_for_the_open_works_until_its_cancel_lists_canceled() {
        let (fake, broker) = broker().await;
        let intent = intent(Exec::Limit(px(100)), Tif::Day);
        let placed = broker.place_order("", &intent).await.unwrap();
        let (id, contract, mut order) = fake.placed.lock().unwrap()[0].clone();
        order.perm_id = 999_000_001;
        let perm_id = order.perm_id;
        let at = |status: OrderStatusKind| {
            OrderEvent::Update(Box::new(ibapi::orders::OrderUpdate::OrderStatus(
                ibapi::orders::OrderStatus {
                    order_id: id,
                    status,
                    perm_id,
                    client_id: crate::fake::CLIENT,
                    ..ibapi::orders::OrderStatus::default()
                },
            )))
        };
        fake.push(notice(
            id,
            399,
            "Order Message:\nBUY 1 AAPL NASDAQ.NMS\nWarning: Your order will not be placed \
             at the exchange until 2026-09-30 09:30:00 US/Eastern.",
        ));
        let mut data = OrderData {
            contract,
            order,
            ..OrderData::default()
        };
        data.order_state.status = OrderStatusKind::PreSubmitted;
        fake.push(open_order(data.clone()));
        fake.push(at(OrderStatusKind::PreSubmitted));
        settle().await;
        let held = broker.order_status("", &placed.order_id).await.unwrap();
        assert_eq!(
            (held.state.as_str(), held.cancelable),
            ("presubmitted", true)
        );

        broker.cancel_order("", &placed.order_id).await.unwrap();
        assert_eq!(*fake.cancelled.lock().unwrap(), [id]);
        fake.push(at(OrderStatusKind::Cancelled));
        fake.push(notice(id, 202, "Order Canceled - reason:"));
        settle().await;
        data.order_state.status = OrderStatusKind::Cancelled;
        fake.completed.lock().unwrap().push(data);
        let listed = broker
            .orders_since("", "", taji_plugin::clock::now())
            .await
            .unwrap();
        let row = listed
            .iter()
            .find(|o| o.order_id == placed.order_id)
            .unwrap_or_else(|| panic!("{listed:?}"));
        assert_eq!((row.state.as_str(), row.cancelable), ("canceled", false));
    }

    /// IB corrects an execution under the same id stem with a higher suffix:
    /// the correction stands in its place, naming the execution it corrects,
    /// never a second fill; a stale re-delivery moves nothing.
    #[tokio::test]
    async fn an_execution_correction_stands_in_its_place() {
        let (fake, broker) = broker().await;
        let intent = intent(Exec::Limit(px(100)), Tif::Day);
        let placed = broker.place_order("", &intent).await.unwrap();
        let id = fake.placed.lock().unwrap()[0].0;
        let first = "0000e0d5.6551a2b3.01.01";
        let fixed = "0000e0d5.6551a2b3.01.02";
        let mut correction = execution(id, &intent, fixed);
        correction.price = 99.5;
        fake.push(status(id, OrderStatusKind::Filled, 1.0));
        fake.push(execution_row(id, &intent, first));
        fake.push(commission(first));
        fake.push(OrderEvent::Update(Box::new(OrderUpdate::ExecutionData(
            ExecutionData {
                request_id: -1,
                contract: Contract::stock("AAPL").build(),
                execution: correction,
            },
        ))));
        fake.push(commission(fixed));
        fake.push(execution_row(id, &intent, first));
        settle().await;
        let filled = broker.order_status("", &placed.order_id).await.unwrap();
        assert_eq!(filled.state, "filled");
        let execs: Vec<_> = filled.legs[0]
            .executions
            .iter()
            .map(|e| (e.execution_id.as_deref(), e.corrects.as_deref(), e.price))
            .collect();
        assert_eq!(execs, [(Some(fixed), Some(first), Decimal::new(995, 1))]);
    }

    /// Only IB-to-Gateway connectivity moves the trading row; a data farm's
    /// state never does.
    #[test]
    fn a_connectivity_notice_sets_and_clears_the_reason_and_a_data_farms_never_does() {
        assert_eq!(connectivity(1100), Some(true));
        for back in [1101, 1102] {
            assert_eq!(connectivity(back), Some(false), "{back}");
        }
        for farm in [2104, 2105, 2106, 2107, 2108, 2158] {
            assert_eq!(connectivity(farm), None, "{farm}");
        }
        assert!(data_lost(1101) && !data_lost(1102));
    }

    /// A touched order's trigger and a trail-limit's stop reprice; its offset,
    /// an MTL and an auction do not.
    #[tokio::test]
    async fn the_touched_and_trail_limit_shapes_reprice() {
        let (fake, broker) = broker().await;
        let replace = |id: String, limit_price, stop_price| {
            let broker = &broker;
            async move {
                broker
                    .replace_order(
                        "",
                        &id,
                        &ReplaceRequest {
                            leg: None,
                            tranche: None,
                            limit_price,
                            stop_price,
                            source: None,
                        },
                    )
                    .await
            }
        };
        let lit = intent(
            Exec::Lit {
                trigger: px(90),
                limit: px(91),
            },
            Tif::Day,
        );
        broker.place_order("", &lit).await.unwrap();
        let key = lit.intent_id.to_string();
        replace(key.clone(), Some(px(92)), Some(px(89)))
            .await
            .unwrap();
        let order = fake.placed.lock().unwrap().last().cloned().unwrap().2;
        assert_eq!(
            (order.aux_price, order.limit_price),
            (Some(89.0), Some(92.0))
        );
        let asked = broker.order_status("", &key).await.unwrap().asked.unwrap();
        assert_eq!((asked.stop, asked.limit), (Some(px(89)), Some(px(92))));

        let mit = intent(Exec::Mit(px(90)), Tif::Day);
        broker.place_order("", &mit).await.unwrap();
        replace(mit.intent_id.to_string(), None, Some(px(88)))
            .await
            .unwrap();
        let order = fake.placed.lock().unwrap().last().cloned().unwrap().2;
        assert_eq!(order.aux_price, Some(88.0));

        let trail = intent(
            Exec::TrailingStopLimit {
                trail: Trail::Percent(px(50)),
                limit_offset: Decimal::new(5, 2),
            },
            Tif::Day,
        );
        broker.place_order("", &trail).await.unwrap();
        let key = trail.intent_id.to_string();
        replace(key.clone(), None, Some(px(150))).await.unwrap();
        let order = fake.placed.lock().unwrap().last().cloned().unwrap().2;
        assert_eq!(
            (
                order.trail_stop_price,
                order.trailing_percent,
                order.limit_price_offset
            ),
            (Some(150.0), Some(50.0), Some(0.05))
        );
        let asked = broker.order_status("", &key).await.unwrap().asked.unwrap();
        assert_eq!(asked.stop, Some(px(150)));
        let refused = |r: Result<ReplaceAck, BrokerageError>| match r {
            Err(BrokerageError::Unsupported(words)) => words,
            other => panic!("{other:?}"),
        };
        assert_eq!(
            refused(replace(key, Some(px(1)), None).await),
            "ibkr does not send a limit price on TRAIL LIMIT"
        );
        for (exec, words) in [
            (Exec::Mtl, "a limit price on MTL"),
            (Exec::Auction(px(100)), "a replace of an auction"),
        ] {
            let asked = intent(exec, Tif::Day);
            broker.place_order("", &asked).await.unwrap();
            assert_eq!(
                refused(replace(asked.intent_id.to_string(), Some(px(1)), None).await),
                format!("ibkr does not send {words}")
            );
        }
    }

    /// IB's `good_till_date` echo reads in any zone; a date's close reads as
    /// the date.
    #[test]
    fn a_good_till_echo_reads_in_any_zone() {
        let at = |s: &str| GoodTill::At(s.parse().unwrap());
        let date = GoodTill::Date(jiff::civil::date(2026, 10, 30));
        for (echo, want) in [
            ("20261030 16:00:00 US/Eastern", Some(date)),
            ("20261030 16:00:00 America/New_York", Some(date)),
            ("20261030", Some(date)),
            ("20261030-18:30:00", Some(at("2026-10-30T18:30:00Z"))),
            ("20261030 18:30:00 UTC", Some(at("2026-10-30T18:30:00Z"))),
            (
                "20261030 11:30:00 US/Pacific",
                Some(at("2026-10-30T18:30:00Z")),
            ),
            ("20261030 18:30:00", None),
            ("20261030 18:30:00 Mars/Base", None),
            ("", None),
        ] {
            assert_eq!(good_till(echo), want, "{echo:?}");
        }
    }

    fn pegged(peg: Peg, offset: Option<Offset>, route: Option<&str>) -> Constraints {
        Constraints {
            peg: Some(peg),
            peg_offset: offset,
            route: route.map(Into::into),
            ..Constraints::default()
        }
    }

    /// A word reads back off a field that says something: IB's read fills the
    /// offset fields on orders that asked none, so an offset only on a peg, and
    /// a number only off zero; a window off either of its ends.
    #[test]
    fn a_word_is_echoed_off_a_field_that_is_set_never_off_zero() {
        for (case, order, want) in [
            (
                "offsets off a peg",
                Order {
                    order_type: order_type_of("LMT"),
                    percent_offset: Some(1.0),
                    aux_price: Some(1.0),
                    ..Order::default()
                },
                vec![],
            ),
            (
                "a peg's offsets at zero",
                Order {
                    order_type: order_type_of("PEG BEST"),
                    percent_offset: Some(0.0),
                    compete_against_best_offset: Some(0.0),
                    mid_offset_at_whole: Some(0.0),
                    ..Order::default()
                },
                vec![ConstraintWord::Peg],
            ),
            (
                "a peg's offset",
                Order {
                    order_type: order_type_of("REL"),
                    percent_offset: Some(1.0),
                    ..Order::default()
                },
                vec![ConstraintWord::Peg, ConstraintWord::PegOffset],
            ),
            (
                "counts at zero",
                Order {
                    display_size: Some(0),
                    min_qty: Some(0),
                    post_to_ats: Some(0),
                    duration: Some(0),
                    ..Order::default()
                },
                vec![],
            ),
            (
                "a window's start alone",
                Order {
                    active_start_time: "14:00:00".into(),
                    ..Order::default()
                },
                vec![ConstraintWord::Active],
            ),
            (
                "a window's end alone",
                Order {
                    active_stop_time: "15:00:00".into(),
                    ..Order::default()
                },
                vec![ConstraintWord::Active],
            ),
        ] {
            assert_eq!(echoed(&order), want, "{case}");
        }
    }

    /// Each peg by route: IBKRATS's `PEG BEST`/`PEG MID` with their sizes and
    /// offsets, not held; elsewhere `REL`, `MIDPRICE`, `PEG MID`, `PEG MKT`,
    /// `PASSV REL`, `PEG BENCH`; each read back as `peg` (and `peg_offset`).
    #[tokio::test]
    async fn each_peg_reaches_its_ib_fields_by_route() {
        let (fake, broker) = broker().await;
        let cent = Some(Offset::Amount(Decimal::new(1, 2)));
        let limit = Exec::Limit(px(100));
        for (c, order_type, aux, pct) in [
            (pegged(Peg::Best, cent, None), "REL", Some(0.01), None),
            (
                pegged(Peg::Best, Some(Offset::Percent(Decimal::ONE)), None),
                "REL",
                None,
                Some(1.0),
            ),
            (pegged(Peg::Mid, None, None), "MIDPRICE", None, None),
            (pegged(Peg::Mid, cent, None), "PEG MID", Some(0.01), None),
            (pegged(Peg::Market, cent, None), "PEG MKT", Some(0.01), None),
            (pegged(Peg::Market, None, None), "PEG MKT", Some(0.0), None),
            (
                pegged(Peg::BestPassive, cent, None),
                "PASSV REL",
                Some(0.01),
                None,
            ),
        ] {
            let order = sent(&broker, &fake, &constrained(limit.clone(), c.clone())).await;
            assert_eq!(
                (
                    type_code(&order.order_type),
                    order.aux_price,
                    order.percent_offset,
                    order.limit_price,
                    order.not_held
                ),
                (order_type, aux, pct, Some(100.0), false),
                "{c:?}"
            );
            assert_eq!(echoed(&order), c.words(), "{c:?}");
        }

        for ((min, compete), sent_sizes) in [((1, 2), (1, 2)), ((2, 1), (2, 1))] {
            let best = Constraints {
                peg_min_qty: Some(min),
                peg_compete_size: Some(compete),
                ..pegged(Peg::Best, cent, Some("IBKRATS"))
            };
            broker
                .place_order("", &constrained(limit.clone(), best))
                .await
                .unwrap();
            let (_, contract, order) = fake.placed.lock().unwrap().last().cloned().unwrap();
            assert_eq!(contract.exchange.as_str(), "IBKRATS", "{min} {compete}");
            assert_eq!(
                (
                    type_code(&order.order_type),
                    order.limit_price,
                    order.not_held,
                    order.min_trade_qty.zip(order.min_compete_size),
                    order.compete_against_best_offset
                ),
                ("PEG BEST", Some(100.0), true, Some(sent_sizes), Some(0.01)),
                "{min} {compete}"
            );
            // `route` rides the contract; IBKRATS holds a peg not held.
            assert_eq!(
                echoed(&order),
                [
                    ConstraintWord::Peg,
                    ConstraintWord::PegOffset,
                    ConstraintWord::PegMinQty,
                    ConstraintWord::PegCompeteSize,
                    ConstraintWord::NotHeld,
                ],
                "{min} {compete}"
            );
        }

        let mid = Constraints {
            peg_min_qty: Some(1),
            peg_offset_half: Some(Decimal::new(5, 3)),
            ..pegged(Peg::Mid, cent, Some("IBKRATS"))
        };
        let order = sent(&broker, &fake, &constrained(limit.clone(), mid)).await;
        assert_eq!(
            (
                type_code(&order.order_type),
                order.not_held,
                order.min_trade_qty,
                order.mid_offset_at_whole,
                order.mid_offset_at_half,
                order.min_compete_size
            ),
            ("PEG MID", true, Some(1), Some(0.01), Some(0.005), None)
        );
        // Without `peg_min_qty` none is sent (paper refused the size, 10302, 2026-09-30).
        let bare = constrained(limit.clone(), pegged(Peg::Mid, cent, Some("IBKRATS")));
        let order = sent(&broker, &fake, &bare).await;
        assert_eq!(
            (
                type_code(&order.order_type),
                order.min_trade_qty,
                order.not_held
            ),
            ("PEG MID", None, true)
        );

        let bench = pegged(
            Peg::Bench {
                symbol: "SPY".into(),
                start: px(100),
                reference: px(600),
                change: Decimal::new(1, 1),
                reference_change: Decimal::ONE,
                decrease: true,
            },
            None,
            None,
        );
        let order = sent(&broker, &fake, &constrained(limit, bench.clone())).await;
        assert_eq!(
            (
                type_code(&order.order_type),
                order.reference_contract_id,
                order.reference_exchange.as_str(),
                order.starting_price,
                order.stock_ref_price,
                order.pegged_change_amount,
                order.reference_change_amount,
                order.is_pegged_change_amount_decrease
            ),
            (
                "PEG BENCH",
                100_001,
                "SMART",
                Some(100.0),
                Some(600.0),
                Some(0.1),
                Some(1.0),
                true
            )
        );
        assert_eq!(echoed(&order), bench.words());
    }

    /// An `adjust` rides the stop member alone, as IB's adjusted stop.
    #[tokio::test]
    async fn an_adjusted_stop_reaches_the_stop_member() {
        let (fake, broker) = broker().await;
        for (to, order_type, stop_limit, trail) in [
            (AdjustTo::Stop(px(85)), "STP", None, None),
            (
                AdjustTo::StopLimit {
                    stop: px(85),
                    limit: px(84),
                },
                "STP LMT",
                Some(84.0),
                None,
            ),
            (
                AdjustTo::TrailingStop {
                    stop: px(85),
                    trail: Trail::Percent(Decimal::TEN),
                },
                "TRAIL",
                None,
                Some((10.0, AdjustableTrailingUnit::Percent)),
            ),
            (
                AdjustTo::TrailingStop {
                    stop: px(85),
                    trail: Trail::Amount(px(5)),
                },
                "TRAIL",
                None,
                Some((5.0, AdjustableTrailingUnit::Amount)),
            ),
        ] {
            let mut intent = bracket();
            if let OrderKind::Order { exits, .. } = &mut intent.kind {
                exits[0].stop.adjust = Some(Adjust { at: px(90), to });
            }
            broker.place_order("", &intent).await.unwrap();
            let rows = fake.placed.lock().unwrap().clone();
            let [.., (_, _, entry), (_, _, tp), (_, _, sl)] = rows.as_slice() else {
                panic!("{rows:?}")
            };
            assert_eq!(
                (
                    type_code(&sl.order_type),
                    sl.trigger_price,
                    type_code(&sl.adjusted_order_type),
                    sl.adjusted_stop_price,
                    sl.adjusted_stop_limit_price,
                    sl.adjusted_trailing_amount
                        .map(|a| (a, sl.adjustable_trailing_unit))
                ),
                ("STP", Some(90.0), order_type, Some(85.0), stop_limit, trail)
            );
            assert_eq!(echoed(sl), [ConstraintWord::Adjust]);
            assert!(entry.adjusted_order_type.is_none() && tp.adjusted_order_type.is_none());
        }
        // IB adjusts an attached stop alone; an OCO's stop has no parent.
        let mut pair = oco();
        if let OrderKind::Order { exits, .. } = &mut pair.kind {
            exits[0].stop.adjust = Some(Adjust {
                at: px(90),
                to: AdjustTo::Stop(px(85)),
            });
        }
        let placed = fake.placed.lock().unwrap().len();
        let err = broker.place_order("", &pair).await.unwrap_err();
        assert!(
            matches!(&err, BrokerageError::Unsupported(why) if why.contains("an adjusted stop needs a parent")),
            "{err}"
        );
        assert_eq!(fake.placed.lock().unwrap().len(), placed, "never sent");
    }

    /// A reduce mode names a bracket's exits as one OCA group and sets an
    /// OCO's type; the default leaves a bracket's children to IB's own link.
    #[tokio::test]
    async fn a_reduce_oca_names_the_exit_group() {
        let (fake, broker) = broker().await;
        for (mode, ib) in [
            (OcaMode::CancelWithBlock, OcaType::None),
            (OcaMode::ReduceWithBlock, OcaType::ReduceWithBlock),
            (OcaMode::ReduceNonBlock, OcaType::ReduceWithoutBlock),
        ] {
            let mut intent = bracket();
            if let OrderKind::Order { exits, .. } = &mut intent.kind {
                exits[0].oca = mode;
            }
            let key = intent.intent_id.to_string();
            let group = if mode.is_cancel() { "" } else { key.as_str() };
            broker.place_order("", &intent).await.unwrap();
            let rows = fake.placed.lock().unwrap().clone();
            let [.., (_, _, entry), (_, _, tp), (_, _, sl)] = rows.as_slice() else {
                panic!("{rows:?}")
            };
            assert_eq!(
                (entry.oca_group.as_str(), entry.oca_type),
                ("", OcaType::None)
            );
            for child in [tp, sl] {
                assert_eq!(
                    (child.oca_group.as_str(), child.oca_type),
                    (group, ib),
                    "{mode:?}"
                );
            }
        }
        let mut pair = oco();
        if let OrderKind::Order { exits, .. } = &mut pair.kind {
            exits[0].oca = OcaMode::ReduceNonBlock;
        }
        broker.place_order("", &pair).await.unwrap();
        let rows = fake.placed.lock().unwrap().clone();
        let [.., (_, _, tp), (_, _, sl)] = rows.as_slice() else {
            panic!("{rows:?}")
        };
        for member in [tp, sl] {
            assert_eq!(
                (member.oca_group.clone(), member.oca_type),
                (pair.intent_id.to_string(), OcaType::ReduceWithoutBlock)
            );
        }
    }

    /// A scale ladder's every field reaches IB's `scale_*`, read back as
    /// `scale`.
    #[tokio::test]
    async fn a_scale_ladder_reaches_its_ib_fields() {
        let (fake, broker) = broker().await;
        let c = Constraints {
            scale: Some(Scale {
                level_size: 1,
                sub_level_size: Some(2),
                increment: Decimal::new(1, 2),
                adjust_value: Some(Decimal::new(5, 2)),
                adjust_interval_secs: Some(60),
                profit_offset: Some(Decimal::new(10, 2)),
                auto_reset: true,
                init_position: Some(3),
                init_fill_qty: Some(4),
                random_percent: true,
            }),
            ..Constraints::default()
        };
        let order = sent(
            &broker,
            &fake,
            &constrained(Exec::Limit(px(100)), c.clone()),
        )
        .await;
        assert_eq!(
            (
                order.scale_init_level_size,
                order.scale_subs_level_size,
                order.scale_price_increment,
                order.scale_price_adjust_value,
                order.scale_price_adjust_interval,
                order.scale_profit_offset,
                order.scale_auto_reset,
                order.scale_init_position,
                order.scale_init_fill_qty,
                order.scale_random_percent
            ),
            (
                Some(1),
                Some(2),
                Some(0.01),
                Some(0.05),
                Some(60),
                Some(0.1),
                true,
                Some(3),
                Some(4),
                true
            )
        );
        assert_eq!(type_code(&order.order_type), "LMT");
        assert_eq!(echoed(&order), c.words());
    }

    /// An algo is IB's `algo_strategy` and its tags in key order, a boolean as
    /// ibapi's builders send one (`1` or `0`), read back as `algo` on the
    /// open-order echo and on `asked`.
    #[tokio::test]
    async fn an_algo_reaches_ibs_strategy_and_params() {
        let (fake, broker) = broker().await;
        for (word, strategy, algo, sent_tags) in [
            (
                "ad",
                "AD",
                json!({"strategy": "ad", "interval_secs": 60, "component_size": "1"}),
                &[("componentSize", "1"), ("timeBetweenOrders", "60")][..],
            ),
            (
                "vwap",
                "Vwap",
                json!({"strategy": "vwap", "allow_past_end": true,
                    "no_take_liquidity": false, "max_volume_share": "0.1"}),
                &[
                    ("allowPastEndTime", "1"),
                    ("maxPctVol", "0.1"),
                    ("noTakeLiq", "0"),
                ][..],
            ),
        ] {
            let c = Constraints {
                algo: Some(serde_json::from_value(algo).unwrap()),
                ..Constraints::default()
            };
            let asked = constrained(Exec::Limit(px(100)), c.clone());
            let order = sent(&broker, &fake, &asked).await;
            assert_eq!(order.algo_strategy, strategy);
            let tags: Vec<(&str, &str)> = order
                .algo_params
                .iter()
                .map(|t| (t.tag.as_str(), t.value.as_str()))
                .collect();
            assert_eq!(tags, sent_tags, "{word}");
            assert_eq!(type_code(&order.order_type), "LMT", "{word}");
            assert_eq!(echoed(&order), c.words(), "{word}");
            assert_eq!(
                asked_of("AAPL", &Contract::default(), &order)
                    .algo
                    .as_deref(),
                Some(word)
            );
        }
        let plain = sent(&broker, &fake, &intent(Exec::Limit(px(100)), Tif::Day)).await;
        assert!(plain.algo_strategy.is_empty() && plain.algo_params.is_empty());
        assert_eq!(asked_of("AAPL", &Contract::default(), &plain).algo, None);
    }

    /// Each strategy's members reach IB as its `algo_strategy` and the tags
    /// `ibapi`'s builders name, in tag order, and its strategy reads back.
    #[test]
    fn each_algo_reaches_ib_as_its_strategy_and_tags() {
        const AT: &str = "10:13:20 US/Eastern";
        const TO: &str = "11:13:20 US/Eastern";
        let now = jiff::Timestamp::from_second(1_790_000_000).unwrap();
        let window = |mut v: serde_json::Value| {
            v["start_utc"] = 1_790_000_000.into();
            v["end_utc"] = 1_790_003_600.into();
            v
        };
        type Case = (
            serde_json::Value,
            &'static str,
            &'static [(&'static str, &'static str)],
        );
        let cases: [Case; 14] = [
            (
                json!({"strategy": "adaptive", "priority": "patient"}),
                "Adaptive",
                &[("adaptivePriority", "Patient")],
            ),
            (
                window(json!({"strategy": "vwap", "max_volume_share": "0.2",
                    "allow_past_end": true, "no_take_liquidity": false, "speed_up": true})),
                "Vwap",
                &[
                    ("allowPastEndTime", "1"),
                    ("endTime", TO),
                    ("maxPctVol", "0.2"),
                    ("noTakeLiq", "0"),
                    ("speedUp", "1"),
                    ("startTime", AT),
                ],
            ),
            (
                window(json!({"strategy": "twap", "pricing": "matching_same_side",
                    "allow_past_end": false})),
                "Twap",
                &[
                    ("allowPastEndTime", "0"),
                    ("endTime", TO),
                    ("startTime", AT),
                    ("strategyType", "Matching Same Side"),
                ],
            ),
            (
                window(
                    json!({"strategy": "percent_of_volume", "volume_share": "0.1",
                    "no_take_liquidity": true}),
                ),
                "PctVol",
                &[
                    ("endTime", TO),
                    ("noTakeLiq", "1"),
                    ("pctVol", "0.1"),
                    ("startTime", AT),
                ],
            ),
            (
                window(
                    json!({"strategy": "arrival_price", "max_volume_share": "0.1",
                    "risk_aversion": "get_done", "force_completion": true,
                    "allow_past_end": false}),
                ),
                "ArrivalPx",
                &[
                    ("allowPastEndTime", "0"),
                    ("endTime", TO),
                    ("forceCompletion", "1"),
                    ("maxPctVol", "0.1"),
                    ("riskAversion", "Get Done"),
                    ("startTime", AT),
                ],
            ),
            (
                json!({"strategy": "close_price", "max_volume_share": "0.5",
                    "risk_aversion": "neutral", "start_utc": 1_790_000_000,
                    "force_completion": false}),
                "ClosePx",
                &[
                    ("forceCompletion", "0"),
                    ("maxPctVol", "0.5"),
                    ("riskAversion", "Neutral"),
                    ("startTime", AT),
                ],
            ),
            (
                window(json!({"strategy": "dark_ice", "display_size": "100",
                    "allow_past_end": true})),
                "DarkIce",
                &[
                    ("allowPastEndTime", "1"),
                    ("displaySize", "100"),
                    ("endTime", TO),
                    ("startTime", AT),
                ],
            ),
            (
                window(
                    json!({"strategy": "ad", "component_size": "10", "interval_secs": 60,
                    "randomize_time": true, "randomize_size": false, "give_up": 7,
                    "catch_up": true, "wait_for_fill": false}),
                ),
                "AD",
                &[
                    ("activeTimeEnd", "15:13:20"),
                    ("activeTimeStart", "14:13:20"),
                    ("catchUp", "1"),
                    ("componentSize", "10"),
                    ("giveUp", "7"),
                    ("randomizeSize55", "0"),
                    ("randomizeTime20", "1"),
                    ("timeBetweenOrders", "60"),
                    ("waitForFill", "0"),
                ],
            ),
            (
                window(json!({"strategy": "accu_distr", "component_size": "10",
                    "interval_secs": 30, "slice_order": "relative"})),
                "AccuDistr",
                &[
                    ("activeTimeEnd", "15:13:20"),
                    ("activeTimeStart", "14:13:20"),
                    ("activeTimeTz", "UTC"),
                    ("componentSize", "10"),
                    ("routeOrderType", "REL"),
                    ("timeBetweenOrders", "30"),
                ],
            ),
            (
                window(json!({"strategy": "pct_vol_px", "volume_share": "0.2",
                    "volume_share_change": "0.1", "min_volume_share": "0.1",
                    "max_volume_share": "0.4", "no_take_liquidity": false})),
                "PctVolPx",
                &[
                    ("deltaPctVol", "0.1"),
                    ("endTime", TO),
                    ("maxPctVol4Px", "0.4"),
                    ("minPctVol4Px", "0.1"),
                    ("noTakeLiq", "0"),
                    ("pctVol", "0.2"),
                    ("startTime", AT),
                ],
            ),
            (
                window(
                    json!({"strategy": "pct_vol_sz", "start_volume_share": "0.1",
                    "end_volume_share": "0.4", "no_take_liquidity": true}),
                ),
                "PctVolSz",
                &[
                    ("endPctVol", "0.4"),
                    ("endTime", TO),
                    ("noTakeLiq", "1"),
                    ("startPctVol", "0.1"),
                    ("startTime", AT),
                ],
            ),
            (
                window(
                    json!({"strategy": "pct_vol_tm", "start_volume_share": "0.2",
                    "end_volume_share": "0.3"}),
                ),
                "PctVolTm",
                &[
                    ("endPctVol", "0.3"),
                    ("endTime", TO),
                    ("startPctVol", "0.2"),
                    ("startTime", AT),
                ],
            ),
            (
                json!({"strategy": "balance_impact_risk", "max_volume_share": "0.1",
                    "risk_aversion": "passive", "force_completion": true}),
                "BalanceImpactRisk",
                &[
                    ("forceCompletion", "1"),
                    ("maxPctVol", "0.1"),
                    ("riskAversion", "Passive"),
                ],
            ),
            (
                json!({"strategy": "min_impact", "max_volume_share": "0.3"}),
                "MinImpact",
                &[("maxPctVol", "0.3")],
            ),
        ];
        for (body, strategy, want) in cases {
            let algo: Algo = serde_json::from_value(body).unwrap();
            let (sent, tags) = ib_algo(&algo, false, now).unwrap();
            let tags: Vec<(&str, &str)> = tags
                .iter()
                .map(|t| (t.tag.as_str(), t.value.as_str()))
                .collect();
            assert_eq!(
                (sent.as_str(), tags.as_slice()),
                (strategy, want),
                "{algo:?}"
            );
            let bare: Algo = serde_json::from_value(json!({"strategy": algo.strategy()})).unwrap();
            assert_eq!(
                ib_algo(&bare, false, now).unwrap(),
                (strategy.to_string(), vec![])
            );
            let order = Order {
                algo_strategy: sent,
                ..Order::default()
            };
            assert_eq!(
                asked_of("AAPL", &Contract::default(), &order)
                    .algo
                    .as_deref(),
                Some(algo.strategy())
            );
        }
    }

    /// A future's start and end go dated in UTC; a time IB reads without a
    /// date is refused off today.
    #[test]
    fn an_algos_times_take_the_form_ib_takes_on_its_class() {
        let now = jiff::Timestamp::from_second(1_790_000_000).unwrap();
        let algo = |v| serde_json::from_value::<Algo>(v).unwrap();
        let (_, tags) = ib_algo(
            &algo(json!({"strategy": "vwap", "start_utc": 1_790_000_000})),
            true,
            now,
        )
        .unwrap();
        assert_eq!(
            (tags[0].tag.as_str(), tags[0].value.as_str()),
            ("startTime", "20260921-14:13:20")
        );
        let tomorrow = 1_790_000_000 + 86_400;
        let vwap = algo(json!({"strategy": "vwap", "start_utc": tomorrow}));
        let err = ib_algo(&vwap, false, now).unwrap_err();
        assert!(
            err.to_string().contains("off today (America/New_York)"),
            "{err}"
        );
        assert!(ib_algo(&vwap, true, now).is_ok());
        let ad = algo(json!({"strategy": "ad", "end_utc": tomorrow}));
        let err = ib_algo(&ad, true, now).unwrap_err();
        assert!(err.to_string().contains("off today (UTC)"), "{err}");
    }

    const CALL: &str = "AAPL261218C00200000";
    const CALL_HIGH: &str = "AAPL261218C00210000";

    /// `occ` listed on the fake under `conid`, beside the other strikes of its
    /// expiry and right.
    fn listed(fake: &FakeTws, occ: &str, conid: i32) {
        let mut contract = crate::contract::option_contract(occ).unwrap();
        contract.contract_id = conid;
        contract.multiplier = Some(100.0);
        let key = crate::fake::option_key(&contract);
        let row = ContractDetails {
            contract,
            ..ContractDetails::default()
        };
        let mut held = fake.option_details.lock().unwrap();
        match held.iter_mut().find(|(k, _)| *k == key) {
            Some((_, rows)) => rows.push(row),
            None => held.push((key, vec![row])),
        }
    }

    fn leg(strike: i64, side: Side) -> Leg {
        Leg {
            instrument: Instrument::Option {
                root: "AAPL".into(),
                expiry: jiff::civil::date(2026, 12, 18),
                strike: px(strike),
                right: taji_plugin::vendor::brokerage::OptionRight::Call,
            },
            side,
            ratio: 1,
            effect: Some(taji_plugin::vendor::brokerage::intent::PositionIntentEffect::Open),
        }
    }

    fn single(exec: Exec, c: Option<Constraints>) -> OrderIntent {
        kind(OrderKind::Order {
            instrument: leg(200, Side::Buy).instrument,
            side: Side::Buy,
            qty: px(2),
            entry: Some(exec),
            exits: vec![],
            tif: Tif::Day,
            session: EquitySession::Regular,
            notional: None,
            effect: Some(taji_plugin::vendor::brokerage::intent::PositionIntentEffect::Open),
            constraints: c,
            chase: None,
        })
    }

    async fn option_broker() -> (Arc<FakeTws>, IbkrBroker) {
        let (fake, broker) = broker().await;
        listed(&fake, CALL, 900_200);
        listed(&fake, CALL_HIGH, 900_210);
        (fake, broker)
    }

    /// IB's VOL takes a percent: Taji's fraction × 100, every knob on its
    /// field, the hedge on the underlying's conid; the status reads it back
    /// as the fraction.
    #[tokio::test]
    async fn a_vol_order_sends_its_volatility_as_a_percent_and_every_knob() {
        let (fake, broker) = option_broker().await;
        let vol = single(
            Exec::Vol {
                volatility: Decimal::new(25, 2),
                per: VolPer::Annual,
                continuous: true,
                reference: VolReference::Nbbo,
                stock_range: Some(taji_plugin::vendor::brokerage::StockRange {
                    lower: px(180),
                    upper: px(220),
                }),
                hedge: Some(taji_plugin::vendor::brokerage::VolHedge {
                    exec: Box::new(Exec::Limit(Decimal::new(15, 1))),
                }),
            },
            None,
        );
        let placed = broker.place_order("", &vol).await.unwrap();
        let order = sent(&broker, &fake, &vol).await;
        assert_eq!(type_code(&order.order_type), "VOL");
        assert_eq!(order.volatility, Some(25.0));
        assert_eq!(order.volatility_type, Some(VolatilityType::Annual));
        assert!(order.continuous_update);
        assert_eq!(order.reference_price_type, Some(ReferencePriceType::NBBO));
        assert_eq!(
            (order.stock_range_lower, order.stock_range_upper),
            (Some(180.0), Some(220.0))
        );
        let hedge = order.delta_neutral.clone().expect("a hedge");
        assert_eq!(
            (
                hedge.order_type.as_str(),
                hedge.aux_price,
                hedge.contract_id
            ),
            ("LMT", Some(1.5), 100_001)
        );
        assert_eq!((order.total_quantity, order.action), (2.0, Action::Buy));
        let contract = fake.placed.lock().unwrap()[0].1.clone();
        assert_eq!(contract.contract_id, 900_200);
        let asked = placed.asked.unwrap();
        assert_eq!(asked.volatility, Some(Decimal::new(25, 2)));
        assert_eq!(asked.symbol, CALL);
        assert_eq!(asked.limit, None);
        let repriced = broker
            .replace_order(
                "",
                &vol.intent_id.to_string(),
                &ReplaceRequest {
                    leg: None,
                    tranche: None,
                    limit_price: Some(px(3)),
                    stop_price: None,
                    source: None,
                },
            )
            .await
            .unwrap_err();
        assert!(
            repriced.to_string().contains("a limit price on VOL"),
            "{repriced}"
        );
        let mut extended = vol.clone();
        extended.intent_id = taji_plugin::ids::mint("intent");
        if let OrderKind::Order { session, .. } = &mut extended.kind {
            *session = EquitySession::Extended;
        }
        let off = broker.place_order("", &extended).await.unwrap_err();
        assert!(
            off.to_string().contains("vol off the regular session"),
            "{off}"
        );

        let (fake, broker) = option_broker().await;
        let bare = single(
            Exec::Vol {
                volatility: Decimal::new(3, 1),
                per: VolPer::Daily,
                continuous: false,
                reference: VolReference::NbboAverage,
                stock_range: None,
                hedge: None,
            },
            None,
        );
        let order = sent(&broker, &fake, &bare).await;
        assert_eq!(order.volatility_type, Some(VolatilityType::Daily));
        assert_eq!(
            order.reference_price_type,
            Some(ReferencePriceType::AverageOfNBBO)
        );
        assert_eq!((order.stock_range_lower, order.delta_neutral), (None, None));
    }

    /// A priced single leg goes on its contract as the equity shape does,
    /// extended hours as `outside_rth`; `block` is IB's ISE block, an option
    /// algo its strategy, a ladder its scale fields; `24h`, a fraction, and a peg
    /// or ladder on vol are refused before the wire.
    #[tokio::test]
    async fn a_single_leg_option_goes_on_its_contract_block_and_algo_included() {
        let (fake, broker) = option_broker().await;
        let limit = single(
            Exec::Limit(Decimal::new(35, 1)),
            Some(Constraints {
                block: true,
                algo: Some(Algo::MinImpact {
                    max_volume_share: Some(Decimal::new(1, 1)),
                }),
                ..Constraints::default()
            }),
        );
        let order = sent(&broker, &fake, &limit).await;
        assert_eq!(
            (type_code(&order.order_type), order.limit_price),
            ("LMT", Some(3.5))
        );
        assert!(order.block_order);
        assert_eq!(order.algo_strategy, "MinImpact");
        assert!(echoed(&order).contains(&ConstraintWord::Block));
        assert_eq!(fake.placed.lock().unwrap()[0].1.contract_id, 900_200);

        let laddered = single(
            Exec::Limit(Decimal::new(35, 1)),
            Some(Constraints {
                scale: Some(
                    serde_json::from_value(json!({"level_size": 1, "increment": "0.05"})).unwrap(),
                ),
                ..Constraints::default()
            }),
        );
        let order = sent(&broker, &fake, &laddered).await;
        assert_eq!(
            (order.scale_init_level_size, order.scale_price_increment),
            (Some(1), Some(0.05))
        );

        let mut extended = single(Exec::Limit(Decimal::ONE), None);
        if let OrderKind::Order { session, .. } = &mut extended.kind {
            *session = EquitySession::Extended;
        }
        assert!(sent(&broker, &fake, &extended).await.outside_rth);

        let placed = fake.placed.lock().unwrap().len();
        let mut refusals = Vec::new();
        let mut h24 = extended.clone();
        if let OrderKind::Order { session, .. } = &mut h24.kind {
            *session = EquitySession::H24;
        }
        refusals.push((h24, "option session 24h"));
        let mut fraction = single(Exec::Limit(Decimal::ONE), None);
        if let OrderKind::Order { qty, .. } = &mut fraction.kind {
            *qty = Decimal::new(15, 1);
        }
        refusals.push((fraction, "fractional qty 1.5 on an option"));
        let vol = Exec::Vol {
            volatility: Decimal::new(25, 2),
            per: VolPer::Annual,
            continuous: false,
            reference: VolReference::NbboAverage,
            stock_range: None,
            hedge: None,
        };
        let pegged = single(
            vol.clone(),
            Some(Constraints {
                peg: Some(Peg::Best),
                ..Constraints::default()
            }),
        );
        refusals.push((pegged, "peg best on vol"));
        for (intent, words) in refusals {
            let err = broker.place_order("", &intent).await.unwrap_err();
            assert_eq!(err.to_string(), unsent(words).to_string());
        }
        assert_eq!(fake.placed.lock().unwrap().len(), placed);
    }

    /// `delta_hedge` is IB's hedge child: a market order on the underlying,
    /// IB-sized, `hedge_type` D, against the option's delta, its parent the
    /// option order, which waits for it.
    #[tokio::test]
    async fn a_delta_hedge_rides_as_ibs_hedge_child() {
        let (fake, broker) = option_broker().await;
        let hedged = single(
            Exec::Limit(Decimal::new(35, 1)),
            Some(Constraints {
                delta_hedge: true,
                ..Constraints::default()
            }),
        );
        let key = hedged.intent_id.to_string();
        broker.place_order("", &hedged).await.unwrap();
        let rows = fake.placed.lock().unwrap().clone();
        let [(parent_id, option, parent), (_, stock, child)] = rows.as_slice() else {
            panic!("{rows:?}")
        };
        assert_eq!((option.contract_id, stock.contract_id), (900_200, 100_001));
        assert_eq!(
            (parent.order_ref.clone(), child.order_ref.clone()),
            (key.clone(), format!("{key}:hedge"))
        );
        assert_eq!((parent.transmit, child.transmit), (false, true));
        assert_eq!(child.parent_id, *parent_id);
        assert_eq!(
            (
                type_code(&child.order_type),
                child.total_quantity,
                child.hedge_type.as_str(),
                child.action
            ),
            ("MKT", 0.0, "D", Action::Sell)
        );
        assert!(echoed(child).contains(&ConstraintWord::DeltaHedge));
        assert!(!echoed(parent).contains(&ConstraintWord::DeltaHedge));
        broker.cancel_order("", &key).await.unwrap();
        assert_eq!(fake.cancelled.lock().unwrap().len(), 2);
    }

    fn vertical() -> OrderIntent {
        kind(OrderKind::Spread {
            legs: vec![leg(200, Side::Sell), leg(210, Side::Buy)],
            qty: Decimal::ONE,
            net: NetPrice::Credit(Decimal::new(12, 1)),
            tif: Tif::Day,
            session: EquitySession::Regular,
            constraints: None,
            chase: None,
            exits: vec![],
        })
    }

    /// A combo is one BAG: its symbol the underlying's, each leg on SMART
    /// under its conid and action, bought at IB's signed net (a credit
    /// below zero).
    #[tokio::test]
    async fn a_combo_goes_as_one_bag_with_its_symbol_and_leg_exchanges() {
        let (fake, broker) = option_broker().await;
        let placed = broker.place_order("", &vertical()).await.unwrap();
        let (_, bag, order) = fake.placed.lock().unwrap()[0].clone();
        assert_eq!(bag.security_type, Some(SecurityType::Spread));
        assert_eq!(bag.symbol.as_str(), "AAPL");
        let legs: Vec<_> = bag
            .combo_legs
            .iter()
            .map(|l| (l.contract_id, l.action, l.ratio, l.exchange.as_str()))
            .collect();
        assert_eq!(
            legs,
            [
                (900_200, LegAction::Sell, 1, "SMART"),
                (900_210, LegAction::Buy, 1, "SMART")
            ]
        );
        assert_eq!(
            (
                order.action,
                type_code(&order.order_type),
                order.limit_price,
                order.total_quantity
            ),
            (Action::Buy, "LMT", Some(-1.2), 1.0)
        );
        assert_eq!(placed.asked.unwrap().symbol, "AAPL");

        let (fake, broker) = option_broker().await;
        listed(&fake, "SPXW261218C06000000", 900_300);
        listed(&fake, "SPXW261218C06010000", 900_310);
        let mut weekly = vertical();
        if let OrderKind::Spread { legs, .. } = &mut weekly.kind {
            *legs = vec![leg(6000, Side::Sell), leg(6010, Side::Buy)];
            for leg in legs.iter_mut() {
                if let Instrument::Option {
                    root: underlying, ..
                } = &mut leg.instrument
                {
                    *underlying = "SPXW".into();
                }
            }
        }
        let placed = broker.place_order("", &weekly).await.unwrap();
        assert_eq!(fake.placed.lock().unwrap()[0].1.symbol.as_str(), "SPX");
        assert_eq!(placed.asked.unwrap().symbol, "SPXW");
    }

    /// IB reports a combo's fill on the BAG and once per leg: a 1-lot
    /// vertical fills as 1, and reads filled once both legs' commissions
    /// have landed, each leg on its own contract.
    #[tokio::test]
    async fn a_one_lot_vertical_fills_as_one_and_settles_on_both_legs() {
        let (fake, broker) = option_broker().await;
        let intent = vertical();
        let key = intent.intent_id.to_string();
        broker.place_order("", &intent).await.unwrap();
        let (id, bag, _) = fake.placed.lock().unwrap()[0].clone();
        let details = fake.option_details.lock().unwrap()[0].1.clone();
        let (short, long) = (details[0].contract.clone(), details[1].contract.clone());
        let fill = |contract: Contract, exec_id: &str, side: ExecutionSide| {
            OrderEvent::Update(Box::new(OrderUpdate::ExecutionData(ExecutionData {
                request_id: -1,
                contract,
                execution: IbExecution {
                    side,
                    ..execution(id, &intent, exec_id)
                },
            })))
        };
        let fee = |exec_id: &str| {
            OrderEvent::Update(Box::new(OrderUpdate::CommissionAndFeesReport(
                CommissionAndFeesReport {
                    execution_id: exec_id.into(),
                    commission_and_fees: 0.65,
                    ..CommissionAndFeesReport::default()
                },
            )))
        };
        fake.push(fill(bag, "0001.01", ExecutionSide::Bought));
        fake.push(fill(short, "0002.01", ExecutionSide::Sold));
        fake.push(fill(long, "0003.01", ExecutionSide::Bought));
        fake.push(status(id, OrderStatusKind::Filled, 1.0));
        fake.push(fee("0002.01"));
        settle().await;
        let one_fee = broker.order_status("", &key).await.unwrap();
        assert_eq!(one_fee.state, "partially_filled");
        fake.push(fee("0003.01"));
        settle().await;
        let done = broker.order_status("", &key).await.unwrap();
        assert_eq!(done.state, "filled");
        let legs: Vec<_> = done
            .legs
            .iter()
            .map(|l| {
                (
                    l.instrument_id.as_str(),
                    l.side,
                    l.executions.iter().map(|e| e.quantity).sum::<Decimal>(),
                )
            })
            .collect();
        assert_eq!(
            legs,
            [
                (CALL, Side::Sell, Decimal::ONE),
                (CALL_HIGH, Side::Buy, Decimal::ONE)
            ]
        );
        let book = lock(&broker.book);
        assert_eq!(book.orders[&key].filled, 1.0);
    }

    /// A derivative's group is the equity group on its contract: a bracket's
    /// and an OTO's children name the entry at place, an OCO's two share a
    /// group; an IOC bracket and a stop entry are refused.
    #[tokio::test]
    async fn a_derivatives_group_goes_as_the_equity_group_on_its_contract() {
        struct Row {
            rig: (Arc<FakeTws>, IbkrBroker),
            instrument: Instrument,
            symbol: &'static str,
            conid: i32,
            /// The entry, the take and the stop, as asked and as sent.
            asked: [Decimal; 3],
            sent: [f64; 3],
            bracket: (Tif, &'static str),
            oto: (Exec, &'static str),
            oco: Tif,
        }
        for row in [
            Row {
                rig: option_broker().await,
                instrument: leg(200, Side::Buy).instrument,
                symbol: CALL,
                conid: 900_200,
                asked: [Decimal::new(35, 1), px(5), px(2)],
                sent: [3.5, 5.0, 2.0],
                bracket: (Tif::Day, "DAY"),
                oto: (Exec::Limit(Decimal::new(35, 1)), "LMT"),
                oco: Tif::Gtc,
            },
            Row {
                rig: future_broker().await,
                instrument: Instrument::Future {
                    root: "MNQ".into(),
                    year: 2026,
                    month: 12,
                },
                symbol: "MNQZ26",
                conid: 100_050,
                asked: [px(14_000), px(27_000), px(12_000)],
                sent: [14_000.0, 27_000.0, 12_000.0],
                bracket: (Tif::Gtc, "GTC"),
                oto: (Exec::Market, "MKT"),
                oco: Tif::Gtc,
            },
            Row {
                rig: future_option_broker().await,
                instrument: Instrument::FutureOption {
                    contract: "NQZ26 C30750".into(),
                },
                symbol: "NQZ26 C30750",
                conid: 880_100,
                asked: [px(30), px(300), px(15)],
                sent: [30.0, 300.0, 15.0],
                bracket: (Tif::Day, "DAY"),
                oto: (Exec::Limit(px(30)), "LMT"),
                oco: Tif::Day,
            },
        ] {
            let case = row.symbol;
            eprintln!("case: {case}");
            let (fake, broker) = row.rig;
            let conid = row.conid;
            let [entry, take, stop] = row.asked;
            let exit = |take: Option<Decimal>| Tranche {
                qty: Decimal::ONE,
                take,
                stop: Stop {
                    price: stop,
                    limit: None,
                    adjust: None,
                },
                oca: OcaMode::default(),
            };
            let group = |side: Side, entry: Option<Exec>, exit: Tranche, tif: Tif| {
                kind(OrderKind::Order {
                    instrument: row.instrument.clone(),
                    side,
                    qty: Decimal::ONE,
                    entry,
                    exits: vec![exit],
                    tif,
                    session: EquitySession::Regular,
                    notional: None,
                    effect: None,
                    constraints: None,
                    chase: None,
                })
            };
            let (tif, tif_word) = row.bracket;
            let bracket = group(Side::Buy, Some(Exec::Limit(entry)), exit(Some(take)), tif);
            let placed = broker.place_order("", &bracket).await.unwrap();
            assert_eq!(placed.asked.unwrap().symbol, row.symbol, "{case}");
            let rows = fake.placed.lock().unwrap().clone();
            let parent = rows[0].0;
            let got: Vec<_> = rows
                .iter()
                .map(|(_, c, o)| {
                    (
                        c.contract_id,
                        o.action,
                        type_code(&o.order_type),
                        o.limit_price.or(o.aux_price),
                        o.tif.as_str(),
                        o.transmit,
                        o.parent_id,
                    )
                })
                .collect();
            let [entry_sent, take_sent, stop_sent] = row.sent.map(Some);
            assert_eq!(
                got,
                [
                    (conid, Action::Buy, "LMT", entry_sent, tif_word, false, 0),
                    (
                        conid,
                        Action::Sell,
                        "LMT",
                        take_sent,
                        tif_word,
                        false,
                        parent
                    ),
                    (
                        conid,
                        Action::Sell,
                        "STP",
                        stop_sent,
                        tif_word,
                        true,
                        parent
                    ),
                ],
                "{case}"
            );

            let (oto_entry, oto_word) = row.oto;
            let oto = group(Side::Buy, Some(oto_entry), exit(None), Tif::Day);
            broker.place_order("", &oto).await.unwrap();
            let rows = fake.placed.lock().unwrap().clone();
            assert_eq!(type_code(&rows[3].2.order_type), oto_word, "{case}");
            assert!(!rows[3].2.transmit && rows[4].2.transmit, "{case}");
            assert_eq!(rows[4].2.parent_id, rows[3].0, "{case}");

            let oco = group(Side::Sell, None, exit(Some(take)), row.oco);
            broker.place_order("", &oco).await.unwrap();
            let rows = fake.placed.lock().unwrap().clone();
            let key = oco.intent_id.to_string();
            assert_eq!(rows.len(), 7, "{case}");
            assert!(
                rows[5..].iter().all(|(_, c, o)| c.contract_id == conid
                    && o.oca_group == key
                    && o.action == Action::Sell
                    && o.parent_id == 0),
                "{case}"
            );

            for bad in [
                group(
                    Side::Buy,
                    Some(Exec::Limit(entry)),
                    exit(Some(take)),
                    Tif::Ioc,
                ),
                group(Side::Buy, Some(Exec::Stop(take)), exit(None), Tif::Day),
            ] {
                assert!(
                    matches!(
                        broker.place_order("", &bad).await,
                        Err(BrokerageError::Unsupported(_))
                    ),
                    "{bad:?}"
                );
            }
            assert_eq!(fake.placed.lock().unwrap().len(), 7, "{case}");
        }
    }

    fn exercise_of(qty: Option<Decimal>, action: ExerciseAction, force: bool) -> ExerciseRequest {
        ExerciseRequest {
            account: ACCOUNT.into(),
            contract: CALL.into(),
            qty,
            action,
            force,
        }
    }

    /// IB's first frame to the exercise under `order_id`, which takes it.
    fn taken(order_id: i32) -> crate::Frame<ibapi::orders::PlaceOrder> {
        Ok(SubscriptionItem::Data(
            ibapi::orders::PlaceOrder::OrderStatus(ibapi::orders::OrderStatus {
                order_id,
                status: OrderStatusKind::PreSubmitted,
                ..ibapi::orders::OrderStatus::default()
            }),
        ))
    }

    /// An exercise sends the contract, IB's action, the quantity and the
    /// override under the id lock; IB's first frame takes it, and its order id
    /// never lists as another client's row. A held corn call goes at the 450 its
    /// chain lists: IB takes no strike in its details' dollars.
    #[tokio::test]
    async fn an_exercise_sends_its_contract_action_and_override() {
        let (fake, options) = option_broker().await;
        fake.exercise_frames.lock().unwrap().push(taken(150));
        ExecutionOps::exercise(
            &options,
            "",
            &exercise_of(Some(px(2)), ExerciseAction::DoNotExercise, true),
        )
        .await
        .unwrap();
        let asked = fake.exercised.lock().unwrap().clone();
        assert_eq!(asked.len(), 1);
        let (contract, action, qty, account, ovrd) = &asked[0];
        assert_eq!(
            (contract.contract_id, *qty, account.as_str(), *ovrd),
            (900_200, 2, ACCOUNT, true)
        );
        assert!(matches!(action, IbExercise::Lapse));
        let mut row = OrderData::default();
        row.order.order_id = 150;
        row.order.account = ACCOUNT.into();
        row.order.client_id = crate::fake::CLIENT;
        fake.open
            .lock()
            .unwrap()
            .push((row, ibapi::orders::OrderStatus::default()));
        let rows = options
            .orders_since("", ACCOUNT, taji_plugin::clock::now())
            .await
            .unwrap();
        assert!(rows.is_empty(), "{rows:?}");

        let (fake, broker) = broker().await;
        let row = crate::source::fake::corn_call();
        *fake.by_conid.lock().unwrap() = vec![row.clone()];
        *fake.positions.lock().unwrap() = Some(Ok(vec![Position {
            account: ACCOUNT.into(),
            contract: row.contract,
            position: 1.0,
            average_cost: 400.0,
        }]));
        let held = broker.positions("", "").await.unwrap();
        fake.exercise_frames.lock().unwrap().push(taken(160));
        let req = ExerciseRequest {
            account: ACCOUNT.into(),
            contract: held[0].instrument_id.clone(),
            qty: None,
            action: ExerciseAction::Exercise,
            force: false,
        };
        ExecutionOps::exercise(&broker, "", &req).await.unwrap();
        let asked = fake.exercised.lock().unwrap().clone();
        assert_eq!(
            (asked[0].0.contract_id, asked[0].0.strike),
            (100_007, Some(450.0))
        );
    }

    /// IB's refusal answers in its words, a cancelled or inactive status or
    /// order row included, while a warning keeps waiting; a stream that breaks
    /// is unconfirmed, never a refusal, which would be sent again: the exercise
    /// left before it, so IB may hold it. A Gateway that never answers is an
    /// error, never a taken; the whole holding is exercised when no quantity is
    /// named, and nothing is sent for a contract not held or not OCC.
    #[tokio::test]
    async fn an_exercise_answers_ibs_first_frame_and_never_silence() {
        type Frame = Result<SubscriptionItem<PlaceOrder>, IbkrError>;
        let (fake, broker) = option_broker().await;
        let said = |code: i32, message: &str| -> Frame {
            Ok(SubscriptionItem::Notice(ibapi::notices::Notice {
                request_id: Some(151),
                code,
                message: message.into(),
                error_time: None,
                advanced_order_reject_json: None,
            }))
        };
        let status = |status| -> Frame {
            Ok(SubscriptionItem::Data(PlaceOrder::OrderStatus(
                ibapi::orders::OrderStatus {
                    order_id: 151,
                    status,
                    ..ibapi::orders::OrderStatus::default()
                },
            )))
        };
        let open = |status| -> Frame {
            let mut row = OrderData::default();
            row.order.order_id = 152;
            row.order_state.status = status;
            Ok(SubscriptionItem::Data(PlaceOrder::OpenOrder(row)))
        };
        let lost = crate::tws::synthesized(crate::tws::RECONNECT_CODE);
        for (case, action, frames, outcome, words) in [
            (
                "a notice",
                ExerciseAction::Exercise,
                vec![said(322, "exercise refused")],
                "refused",
                "exercise refused",
            ),
            (
                "warnings, then a status",
                ExerciseAction::Exercise,
                vec![
                    said(2109, "outside regular trading hours"),
                    said(399, "Warning: your order will not be placed until the open"),
                    status(OrderStatusKind::Submitted),
                ],
                "taken",
                "",
            ),
            (
                "a cancelled status",
                ExerciseAction::Exercise,
                vec![status(OrderStatusKind::Cancelled)],
                "refused",
                "reads Cancelled",
            ),
            (
                "an inactive status",
                ExerciseAction::Exercise,
                vec![status(OrderStatusKind::Inactive)],
                "refused",
                "reads Inactive",
            ),
            (
                "an inactive row",
                ExerciseAction::DoNotExercise,
                vec![open(OrderStatusKind::Inactive)],
                "refused",
                "reads Inactive",
            ),
            (
                "a cancelled row",
                ExerciseAction::DoNotExercise,
                vec![open(OrderStatusKind::Cancelled)],
                "refused",
                "reads Cancelled",
            ),
            (
                "an API-cancelled row",
                ExerciseAction::DoNotExercise,
                vec![open(OrderStatusKind::ApiCancelled)],
                "refused",
                "reads ApiCancelled",
            ),
            (
                "a live row",
                ExerciseAction::DoNotExercise,
                vec![open(OrderStatusKind::PreSubmitted)],
                "taken",
                "",
            ),
            (
                "a gap",
                ExerciseAction::Exercise,
                vec![Ok(SubscriptionItem::Gap(
                    ibapi::subscriptions::Gap::Lagged { skipped: 3 },
                ))],
                "unconfirmed",
                "read the position before sending it again",
            ),
            (
                "a reset",
                ExerciseAction::Exercise,
                vec![Err(IbkrError::Unreachable("connection reset".into()))],
                "unconfirmed",
                "connection reset",
            ),
            (
                "a frame that parses to nothing",
                ExerciseAction::Exercise,
                vec![Err(IbkrError::Api("parse error".into()))],
                "unconfirmed",
                "parse error",
            ),
            (
                "a reconnect",
                ExerciseAction::Exercise,
                vec![Err(IbkrError::Notice {
                    code: lost.code,
                    message: lost.message,
                })],
                "unconfirmed",
                "read the position before sending it again",
            ),
            (
                "IB's error on the stream",
                ExerciseAction::Exercise,
                vec![Err(IbkrError::Notice {
                    code: 322,
                    message: "no unlapsed position".into(),
                })],
                "refused",
                "no unlapsed position",
            ),
        ] {
            eprintln!("case: {case}");
            fake.exercise_frames.lock().unwrap().extend(frames);
            let answer = broker
                .exercise(&exercise_of(Some(px(1)), action, false))
                .await;
            let (got, why) = match &answer {
                Ok(()) => ("taken", ""),
                Err(BrokerageError::OrderRejected(why)) => ("refused", why.as_str()),
                Err(BrokerageError::AckedUnconfirmed(why)) => ("unconfirmed", why.as_str()),
                Err(_) => ("another error", ""),
            };
            assert_eq!(got, outcome, "{case}: {answer:?}");
            assert!(why.contains(words), "{case}: {answer:?}");
        }
        let silent = broker
            .exercise(&exercise_of(Some(px(1)), ExerciseAction::Exercise, false))
            .await
            .unwrap_err();
        assert_eq!(
            silent.to_string(),
            BrokerageError::Provider(
                "ibkr: no answer to the exercise in 10 s; read the position".into()
            )
            .to_string()
        );
        let mut held = crate::contract::option_contract(CALL).unwrap();
        held.multiplier = Some(100.0);
        *fake.positions.lock().unwrap() = Some(Ok(vec![Position {
            account: ACCOUNT.into(),
            contract: held,
            position: 3.0,
            average_cost: 350.0,
        }]));
        let _ = broker
            .exercise(&exercise_of(None, ExerciseAction::Exercise, false))
            .await;
        assert_eq!(fake.exercised.lock().unwrap().last().unwrap().2, 3);
        let sent_before = fake.exercised.lock().unwrap().len();
        *fake.positions.lock().unwrap() = Some(Ok(Vec::new()));
        let unheld = broker
            .exercise(&exercise_of(None, ExerciseAction::Exercise, false))
            .await
            .unwrap_err();
        assert!(matches!(unheld, BrokerageError::NotFound(_)), "{unheld}");
        let not_occ = broker
            .exercise(&ExerciseRequest {
                contract: "AAPL".into(),
                ..exercise_of(Some(px(1)), ExerciseAction::Exercise, false)
            })
            .await
            .unwrap_err();
        assert!(
            matches!(not_occ, BrokerageError::OrderRejected(_)),
            "{not_occ}"
        );
        assert_eq!(fake.exercised.lock().unwrap().len(), sent_before);
    }

    /// `MNQZ26` as CME lists it, a FUT under conid 100_050.
    fn mnq() -> Contract {
        let mut contract =
            crate::contract::contract_of(&it("future:MNQZ26"), EquitySession::Regular).unwrap();
        contract.contract_id = 100_050;
        contract.local_symbol = "MNQZ6".into();
        contract.exchange = "CME".into();
        contract.currency = "USD".into();
        contract.multiplier = Some(2.0);
        contract.last_trade_date_or_contract_month = Some("20261218".parse().unwrap());
        contract
    }

    async fn future_broker() -> (Arc<FakeTws>, IbkrBroker) {
        let (fake, broker) = broker().await;
        fake.details(vec![ContractDetails {
            contract: mnq(),
            ..ContractDetails::default()
        }]);
        (fake, broker)
    }

    fn future(exec: Exec, tif: Tif, c: Option<Constraints>) -> OrderIntent {
        kind(OrderKind::Order {
            instrument: Instrument::Future {
                root: "MNQ".into(),
                year: 2026,
                month: 12,
            },
            side: Side::Sell,
            qty: Decimal::ONE,
            entry: Some(exec),
            exits: vec![],
            tif,
            session: EquitySession::Regular,
            notional: None,
            effect: None,
            constraints: c,
            chase: None,
        })
    }

    /// Each future shape is its equity twin on the regular session, on the
    /// contract's conid, keyed on the intent's own spelling.
    #[tokio::test]
    async fn each_future_shape_reaches_its_ib_fields() {
        let (fake, broker) = future_broker().await;
        let gtd = Tif::Gtd(GoodTill::Date(jiff::civil::date(2026, 12, 1)));
        let shapes = [
            (Exec::Market, Tif::Day, "MKT", None, None, None, "DAY"),
            (
                Exec::Limit(px(21_000)),
                Tif::Gtc,
                "LMT",
                Some(21_000.0),
                None,
                None,
                "GTC",
            ),
            (
                Exec::Stop(px(15_000)),
                gtd,
                "STP",
                None,
                Some(15_000.0),
                None,
                "GTD",
            ),
            (
                Exec::StopLimit {
                    stop: px(15_000),
                    limit: px(14_990),
                },
                Tif::Ioc,
                "STP LMT",
                Some(14_990.0),
                Some(15_000.0),
                None,
                "IOC",
            ),
            (
                Exec::TrailingStop(Trail::Amount(px(6_000))),
                Tif::Fok,
                "TRAIL",
                None,
                Some(6_000.0),
                None,
                "FOK",
            ),
            (
                Exec::TrailingStop(Trail::Percent(px(30))),
                Tif::Day,
                "TRAIL",
                None,
                None,
                Some(30.0),
                "DAY",
            ),
            (
                Exec::TrailingStopLimit {
                    trail: Trail::Amount(px(6_000)),
                    limit_offset: px(100),
                },
                Tif::Day,
                "TRAIL LIMIT",
                None,
                Some(6_000.0),
                None,
                "DAY",
            ),
            (
                Exec::Mit(px(15_000)),
                Tif::Day,
                "MIT",
                None,
                Some(15_000.0),
                None,
                "DAY",
            ),
        ];
        for (exec, tif, order_type, limit, aux, pct, ib_tif) in shapes {
            let intent = future(exec, tif, None);
            let placed = broker.place_order("", &intent).await.unwrap();
            assert_eq!(placed.asked.unwrap().symbol, "MNQZ26");
            let (_, contract, order) = fake.placed.lock().unwrap().last().cloned().unwrap();
            assert_eq!(contract.contract_id, 100_050);
            assert_eq!(type_code(&order.order_type), order_type);
            assert_eq!(order.limit_price, limit);
            assert_eq!(order.aux_price, aux);
            assert_eq!(order.trailing_percent, pct);
            assert_eq!(order.tif.as_str(), ib_tif);
            assert_eq!(order.action, Action::Sell);
            assert_eq!(order.total_quantity, 1.0);
            assert_eq!(order.cash_qty, None);
            assert!(!order.outside_rth && !order.include_overnight && order.transmit);
            assert_eq!(order.parent_id, 0);
        }
        // CME refuses the zoned form SMART takes (343, paper, 2026-09-30):
        // 16:00 ET on the date, in IB's UTC form.
        assert_eq!(
            fake.placed.lock().unwrap()[2].2.good_till_date,
            "20261201-21:00:00"
        );
    }

    /// A future trades in whole lots, a fraction refused before the wire, and
    /// the 2d words it takes ride through `constrain`; an equity-only one is
    /// refused by name before the wire.
    #[tokio::test]
    async fn a_future_takes_whole_lots_and_the_2d_words_and_refuses_the_equity_ones() {
        let (fake, broker) = future_broker().await;
        let asked = fake.details_asked.lock().unwrap().len();
        let stop = Stop {
            price: px(12_000),
            limit: None,
            adjust: None,
        };
        let pair = Tranche {
            qty: Decimal::ONE,
            take: Some(px(27_000)),
            stop: stop.clone(),
            oca: OcaMode::default(),
        };
        let half = Decimal::new(5, 1);
        let entry = || Some(Exec::Limit(px(14_000)));
        for (shape, side, entry, exits) in [
            ("an order", Side::Buy, entry(), vec![]),
            ("a bracket", Side::Buy, entry(), vec![pair.clone()]),
            (
                "an OTO",
                Side::Buy,
                entry(),
                vec![Tranche {
                    qty: half,
                    take: None,
                    stop,
                    oca: OcaMode::default(),
                }],
            ),
            ("an OCO", Side::Sell, None, vec![pair]),
        ] {
            let fraction = kind(OrderKind::Order {
                instrument: Instrument::of_symbol("MNQZ26").unwrap(),
                side,
                qty: half,
                entry,
                exits,
                tif: Tif::Day,
                session: EquitySession::Regular,
                notional: None,
                effect: None,
                constraints: None,
                chase: None,
            });
            let err = broker.place_order("", &fraction).await.unwrap_err();
            assert!(
                matches!(&err, BrokerageError::Unsupported(why) if why.contains("fractional qty 0.5 on a future")),
                "{shape}: {err}"
            );
        }
        assert!(fake.placed.lock().unwrap().is_empty());
        assert_eq!(fake.details_asked.lock().unwrap().len(), asked);

        let at = jiff::Timestamp::from_second(1_800_000_000).unwrap();
        let order = sent(
            &broker,
            &fake,
            &future(
                Exec::Limit(px(21_000)),
                Tif::Day,
                Some(Constraints {
                    all_or_none: true,
                    activate_at: Some(at),
                    show_only: Some(Decimal::ONE),
                    trigger: Some(Trigger::Last),
                    route: Some("CME".into()),
                    ..Constraints::default()
                }),
            ),
        )
        .await;
        assert!(order.all_or_none);
        assert_eq!(order.display_size, Some(1));
        assert_eq!(order.conditions.len(), 1);
        assert_eq!(order.trigger_method, TriggerMethod::Last);
        assert_eq!(
            fake.placed.lock().unwrap().last().unwrap().1.exchange,
            "CME"
        );
        let placed = fake.placed.lock().unwrap().len();
        for (c, word) in [
            (
                Constraints {
                    peg: Some(Peg::Mid),
                    ..Constraints::default()
                },
                "peg",
            ),
            (
                Constraints {
                    non_display: true,
                    ..Constraints::default()
                },
                "non_display",
            ),
            (
                Constraints {
                    discretionary_price: Some(Decimal::ONE),
                    ..Constraints::default()
                },
                "discretionary_price",
            ),
        ] {
            let err = broker
                .place_order("", &future(Exec::Limit(px(21_000)), Tif::Day, Some(c)))
                .await
                .unwrap_err();
            assert!(
                matches!(&err, BrokerageError::Unsupported(why) if why.contains(&format!("{word} on a future"))),
                "{word}: {err}"
            );
        }
        assert_eq!(fake.placed.lock().unwrap().len(), placed);
    }

    /// `contract` listed on the fake on `exchange` under `conid`, held by the
    /// broker's resolver.
    async fn future_listed(
        broker: &IbkrBroker,
        fake: &FakeTws,
        contract: &str,
        exchange: &str,
        conid: i32,
    ) {
        let mut listed = crate::contract::contract_of(
            &crate::contract::untyped(contract).unwrap(),
            EquitySession::Regular,
        )
        .unwrap();
        listed.contract_id = conid;
        listed.exchange = exchange.into();
        listed.currency = "USD".into();
        listed.multiplier = Some(2.0);
        fake.details(vec![ContractDetails {
            contract: listed,
            ..ContractDetails::default()
        }]);
        broker
            .resolver
            .resolve(&crate::contract::untyped(contract).unwrap())
            .await
            .unwrap();
    }

    fn calendar(net: NetPrice) -> OrderIntent {
        kind(OrderKind::Spread {
            legs: vec![
                Leg {
                    instrument: Instrument::Future {
                        root: "MNQ".into(),
                        year: 2026,
                        month: 12,
                    },
                    side: Side::Buy,
                    ratio: 1,
                    effect: None,
                },
                Leg {
                    instrument: Instrument::Future {
                        root: "MNQ".into(),
                        year: 2027,
                        month: 3,
                    },
                    side: Side::Sell,
                    ratio: 1,
                    effect: None,
                },
            ],
            qty: Decimal::ONE,
            net,
            tif: Tif::Day,
            session: EquitySession::Regular,
            constraints: None,
            chase: None,
            exits: vec![],
        })
    }

    /// A calendar goes as one BAG of its legs' FUT conids on their listing's
    /// exchange, the root its symbol, bought at IB's signed net; legs on two
    /// exchanges are refused before IB is asked.
    #[tokio::test]
    async fn a_future_spread_goes_as_one_bag_on_its_legs_exchange() {
        let (fake, broker) = broker().await;
        future_listed(&broker, &fake, "MNQZ26", "CME", 100_050).await;
        future_listed(&broker, &fake, "MNQH27", "CME", 100_051).await;
        let placed = broker
            .place_order("", &calendar(NetPrice::Credit(Decimal::new(125, 1))))
            .await
            .unwrap();
        let (_, bag, order) = fake.placed.lock().unwrap()[0].clone();
        assert_eq!(
            (
                bag.security_type.clone(),
                bag.symbol.as_str(),
                bag.exchange.as_str()
            ),
            (Some(SecurityType::Spread), "MNQ", "CME")
        );
        let legs: Vec<_> = bag
            .combo_legs
            .iter()
            .map(|l| (l.contract_id, l.action, l.ratio, l.exchange.as_str()))
            .collect();
        assert_eq!(
            legs,
            [
                (100_050, LegAction::Buy, 1, "CME"),
                (100_051, LegAction::Sell, 1, "CME")
            ]
        );
        assert_eq!(
            (
                order.action,
                type_code(&order.order_type),
                order.limit_price,
                order.total_quantity
            ),
            (Action::Buy, "LMT", Some(-12.5), 1.0)
        );
        assert_eq!(placed.asked.unwrap().symbol, "MNQ +MNQZ26 -MNQH27");
        for (net, limit) in [(NetPrice::Debit(px(10)), 10.0), (NetPrice::Even, 0.0)] {
            broker.place_order("", &calendar(net)).await.unwrap();
            let rows = fake.placed.lock().unwrap().clone();
            assert_eq!(rows.last().unwrap().2.limit_price, Some(limit));
        }

        let (fake, broker) = super::tests::broker().await;
        future_listed(&broker, &fake, "MNQZ26", "CME", 100_050).await;
        future_listed(&broker, &fake, "MNQH27", "CBOT", 100_051).await;
        match broker.place_order("", &calendar(NetPrice::Even)).await {
            Err(BrokerageError::Unsupported(words)) => {
                assert!(words.contains("CME and CBOT"), "{words}");
            }
            other => panic!("{other:?}"),
        }
        assert!(fake.placed.lock().unwrap().is_empty());

        // Two spellings of one contract are one conid: refused unsent.
        let (fake, broker) = super::tests::broker().await;
        future_listed(&broker, &fake, "MNQZ26", "CME", 100_050).await;
        future_listed(&broker, &fake, "MNQZ6", "CME", 100_050).await;
        let mut twice = calendar(NetPrice::Even);
        if let OrderKind::Spread { legs, .. } = &mut twice.kind {
            legs[1].instrument = Instrument::Future {
                root: "MNQ".into(),
                year: 2026,
                month: 12,
            };
        }
        match broker.place_order("", &twice).await {
            Err(BrokerageError::Unsupported(words)) => {
                assert!(words.contains("conid 100050"), "{words}");
            }
            other => panic!("{other:?}"),
        }
        assert!(fake.placed.lock().unwrap().is_empty());
    }

    /// A three-token spelling places on its class's conid, never the
    /// standard class's at the same strike. A future option whose one listing
    /// is a class off its root's (CL's LO) is refused on two tokens, naming the
    /// third, and placed on three: its order, fill and held row key on that one
    /// spelling.
    #[tokio::test]
    async fn a_class_off_the_root_places_on_its_three_token_spelling() {
        let fop = |contract: &str, limit: i64| {
            kind(OrderKind::Order {
                instrument: Instrument::FutureOption {
                    contract: contract.into(),
                },
                side: Side::Buy,
                qty: Decimal::ONE,
                entry: Some(Exec::Limit(px(limit))),
                exits: vec![],
                tif: Tif::Day,
                session: EquitySession::Regular,
                notional: None,
                effect: None,
                constraints: None,
                chase: None,
            })
        };
        let (fake, broker) = broker().await;
        let row = |class: &str, conid: i32| {
            let mut contract = crate::contract::contract_of(
                &it("future_option:NQZ26 C30500"),
                EquitySession::Regular,
            )
            .unwrap();
            contract.trading_class = class.into();
            contract.exchange = "CME".into();
            contract.contract_id = conid;
            ContractDetails {
                contract,
                ..ContractDetails::default()
            }
        };
        fake.details(vec![row("NQ", 880_400), row("Q1A", 880_300)]);
        let placed = broker
            .place_order("", &fop("NQZ26 C30500 Q1A", 5))
            .await
            .unwrap();
        assert_eq!(fake.placed.lock().unwrap()[0].1.contract_id, 880_300);
        assert_eq!(placed.asked.unwrap().symbol, "NQZ26 C30500 Q1A");

        let (fake, broker) = future_option_broker().await;
        let lo = fake.by_conid.lock().unwrap()[1].clone();
        fake.details(vec![lo.clone()]);
        let err = broker
            .place_order("", &fop("CLZ26 C80", 2))
            .await
            .unwrap_err();
        assert!(err.to_string().contains("spell it CLZ26 C80 LO"), "{err}");
        assert!(fake.placed.lock().unwrap().is_empty());
        let intent = fop("CLZ26 C80 LO", 2);
        let key = intent.intent_id.to_string();
        let placed = broker.place_order("", &intent).await.unwrap();
        assert_eq!(placed.asked.unwrap().symbol, "CLZ26 C80 LO");
        let (id, contract, _) = fake.placed.lock().unwrap()[0].clone();
        assert_eq!(contract.contract_id, 880_200);
        fake.push(status(id, OrderStatusKind::Filled, 1.0));
        fake.push(OrderEvent::Update(Box::new(OrderUpdate::ExecutionData(
            ExecutionData {
                request_id: -1,
                contract: lo.contract.clone(),
                execution: execution(id, &intent, "0001.01"),
            },
        ))));
        fake.push(OrderEvent::Update(Box::new(
            OrderUpdate::CommissionAndFeesReport(CommissionAndFeesReport {
                execution_id: "0001.01".into(),
                commission_and_fees: 2.0,
                ..CommissionAndFeesReport::default()
            }),
        )));
        settle().await;
        let done = broker.order_status("", &key).await.unwrap();
        assert_eq!(
            done.legs
                .iter()
                .map(|l| (l.instrument_id.as_str(), l.executions.len()))
                .collect::<Vec<_>>(),
            [("CLZ26 C80 LO", 1)]
        );
        *fake.positions.lock().unwrap() = Some(Ok(vec![Position {
            account: ACCOUNT.into(),
            contract: lo.contract,
            position: 1.0,
            average_cost: 2_000.0,
        }]));
        let book = broker.positions("", "").await.unwrap();
        assert_eq!(book[0].instrument_id, "CLZ26 C80 LO");
    }

    /// An algo on a future is one IB lists for FUT, on a future option AD
    /// alone, on a spread FUT's; any other is refused before IB is asked.
    #[tokio::test]
    async fn a_future_takes_the_algos_ib_lists_for_it() {
        let algo = |strategy| {
            Some(Constraints {
                algo: Some(serde_json::from_value(json!({ "strategy": strategy })).unwrap()),
                ..Constraints::default()
            })
        };
        let (fake, broker) = broker().await;
        future_listed(&broker, &fake, "MNQZ26", "CME", 100_050).await;
        let future = |c| {
            kind(OrderKind::Order {
                instrument: Instrument::Future {
                    root: "MNQ".into(),
                    year: 2026,
                    month: 12,
                },
                side: Side::Buy,
                qty: Decimal::ONE,
                entry: Some(Exec::Limit(px(20_000))),
                exits: vec![],
                tif: Tif::Day,
                session: EquitySession::Regular,
                notional: None,
                effect: None,
                constraints: c,
                chase: None,
            })
        };
        broker.place_order("", &future(algo("vwap"))).await.unwrap();
        assert_eq!(fake.placed.lock().unwrap()[0].2.algo_strategy, "Vwap");
        let err = broker
            .place_order("", &future(algo("arrival_price")))
            .await
            .unwrap_err();
        assert!(
            err.to_string().contains("arrival_price on a future"),
            "{err}"
        );
        future_listed(&broker, &fake, "MNQH27", "CME", 100_051).await;
        let mut spread = calendar(NetPrice::Debit(px(250)));
        if let OrderKind::Spread { constraints, .. } = &mut spread.kind {
            *constraints = algo("twap");
        }
        broker.place_order("", &spread).await.unwrap();
        assert_eq!(fake.placed.lock().unwrap()[1].2.algo_strategy, "Twap");

        let (fake, broker) = future_option_broker().await;
        let fop = |c| {
            kind(OrderKind::Order {
                instrument: Instrument::FutureOption {
                    contract: "NQZ26 C30750".into(),
                },
                side: Side::Buy,
                qty: Decimal::ONE,
                entry: Some(Exec::Limit(px(12))),
                exits: vec![],
                tif: Tif::Day,
                session: EquitySession::Regular,
                notional: None,
                effect: None,
                constraints: c,
                chase: None,
            })
        };
        broker.place_order("", &fop(algo("ad"))).await.unwrap();
        assert_eq!(fake.placed.lock().unwrap()[0].2.algo_strategy, "AD");
        let err = broker
            .place_order("", &fop(algo("twap")))
            .await
            .unwrap_err();
        assert!(err.to_string().contains("twap on a future option"), "{err}");
        assert_eq!(fake.placed.lock().unwrap().len(), 1);
    }

    /// A spread's leg fills key on the intent's legs, as its working legs do,
    /// not IB's local symbol (`MNQZ6`).
    #[tokio::test]
    async fn a_future_spread_fills_on_its_intents_leg_spellings() {
        let (fake, broker) = broker().await;
        let (front_q, next_q) = (quarterly(0), quarterly(1));
        let listed = |contract: &str, local: &str, conid: i32| {
            let mut c = crate::contract::contract_of(
                &crate::contract::untyped(contract).unwrap(),
                EquitySession::Regular,
            )
            .unwrap();
            c.contract_id = conid;
            c.local_symbol = local.into();
            c.exchange = "CME".into();
            c.currency = "USD".into();
            c
        };
        let (front_local, next_local) = (front_q.local("MNQ"), next_q.local("MNQ"));
        let front = listed(&front_local, &front_local, 100_050);
        let next = listed(&next_local, &next_local, 100_051);
        for c in [&front, &next] {
            fake.details(vec![ContractDetails {
                contract: c.clone(),
                ..ContractDetails::default()
            }]);
            let id = Instrument::of_symbol(&c.local_symbol).unwrap().id();
            broker
                .resolver
                .resolve(&crate::contract::untyped(&id).unwrap())
                .await
                .unwrap();
        }
        let mut intent = calendar(NetPrice::Debit(px(250)));
        if let OrderKind::Spread { legs, .. } = &mut intent.kind {
            legs[0].instrument = Instrument::Future {
                root: "MNQ".into(),
                year: front_q.year(),
                month: front_q.month(),
            };
            legs[1].instrument = Instrument::Future {
                root: "MNQ".into(),
                year: next_q.year(),
                month: next_q.month(),
            };
        }
        let key = intent.intent_id.to_string();
        broker.place_order("", &intent).await.unwrap();
        let (id, bag, _) = fake.placed.lock().unwrap()[0].clone();
        let fill = |contract: Contract, exec_id: &str, side: ExecutionSide| {
            OrderEvent::Update(Box::new(OrderUpdate::ExecutionData(ExecutionData {
                request_id: -1,
                contract,
                execution: IbExecution {
                    side,
                    ..execution(id, &intent, exec_id)
                },
            })))
        };
        let fee = |exec_id: &str| {
            OrderEvent::Update(Box::new(OrderUpdate::CommissionAndFeesReport(
                CommissionAndFeesReport {
                    execution_id: exec_id.into(),
                    commission_and_fees: 0.5,
                    ..CommissionAndFeesReport::default()
                },
            )))
        };
        fake.push(fill(bag, "0001.01", ExecutionSide::Bought));
        fake.push(fill(front, "0002.01", ExecutionSide::Bought));
        fake.push(fill(next, "0003.01", ExecutionSide::Sold));
        fake.push(status(id, OrderStatusKind::Filled, 1.0));
        fake.push(fee("0002.01"));
        fake.push(fee("0003.01"));
        settle().await;
        let done = broker.order_status("", &key).await.unwrap();
        assert_eq!(
            done.legs
                .iter()
                .map(|l| (l.instrument_id.as_str(), l.side))
                .collect::<Vec<_>>(),
            [
                (front_q.id("MNQ").as_str(), Side::Buy),
                (next_q.id("MNQ").as_str(), Side::Sell)
            ]
        );
    }

    /// `NQZ26 C30750` listed on the fake as CME's FOP under conid 880_100.
    async fn future_option_broker() -> (Arc<FakeTws>, IbkrBroker) {
        let (fake, broker) = broker().await;
        let mut contract =
            crate::contract::contract_of(&it("future_option:NQZ26 C30750"), EquitySession::Regular)
                .unwrap();
        contract.contract_id = 880_100;
        contract.local_symbol = "NQZ6 C30750".into();
        contract.trading_class = "NQ".into();
        contract.exchange = "CME".into();
        contract.multiplier = Some(20.0);
        contract.last_trade_date_or_contract_month = Some("20261218".parse().unwrap());
        let standard = ContractDetails {
            contract,
            contract_month: crate::contract::expiry_field("202612"),
            ..ContractDetails::default()
        };
        fake.details(vec![standard.clone()]);
        let row = |conid: i32, root: &str, class: &str, local: &str, expiry: &str, strike: f64| {
            let mut contract = standard.contract.clone();
            contract.contract_id = conid;
            contract.symbol = root.into();
            contract.trading_class = class.into();
            contract.local_symbol = local.into();
            contract.last_trade_date_or_contract_month = crate::contract::expiry_field(expiry);
            contract.strike = Some(strike);
            ContractDetails {
                contract,
                contract_month: crate::contract::expiry_field("202612"),
                ..ContractDetails::default()
            }
        };
        *fake.by_conid.lock().unwrap() = vec![
            standard.clone(),
            row(880_200, "CL", "LO", "LOZ6 C80", "20261117", 80.0),
            row(880_300, "NQ", "Q1A", "Q1AV6 C30500", "20261016", 30500.0),
            row(880_400, "NQ", "NQ", "NQZ6 C30500", "20261218", 30500.0),
        ];
        (fake, broker)
    }

    /// A future option goes as a future's shape on its FOP conid, keyed on
    /// the intent's spelling; a fraction and an equity-only word are refused
    /// before IB is asked.
    #[tokio::test]
    async fn a_future_option_goes_as_a_future_on_its_fop() {
        let (fake, broker) = future_option_broker().await;
        let fop = |exec: Exec, qty: Decimal, c: Option<Constraints>| {
            kind(OrderKind::Order {
                instrument: Instrument::FutureOption {
                    contract: "NQZ26 C30750".into(),
                },
                side: Side::Buy,
                qty,
                entry: Some(exec),
                exits: vec![],
                tif: Tif::Day,
                session: EquitySession::Regular,
                notional: None,
                effect: None,
                constraints: c,
                chase: None,
            })
        };
        let placed = broker
            .place_order("", &fop(Exec::Limit(px(12)), Decimal::ONE, None))
            .await
            .unwrap();
        assert_eq!(placed.asked.unwrap().symbol, "NQZ26 C30750");
        assert_eq!(
            lock(&broker.book).spelled.get(&880_100).map(String::as_str),
            Some("NQZ26 C30750")
        );
        let (_, contract, order) = fake.placed.lock().unwrap().last().cloned().unwrap();
        assert_eq!(
            (contract.contract_id, contract.security_type),
            (880_100, Some(SecurityType::FuturesOption))
        );
        assert_eq!(
            (
                type_code(&order.order_type),
                order.limit_price,
                order.action
            ),
            ("LMT", Some(12.0), Action::Buy)
        );
        assert!(!order.outside_rth);
        let half = broker
            .place_order("", &fop(Exec::Market, Decimal::new(5, 1), None))
            .await
            .unwrap_err();
        assert!(
            half.to_string()
                .contains("fractional qty 0.5 on a future option"),
            "{half}"
        );
        let hidden = Constraints {
            non_display: true,
            ..Constraints::default()
        };
        assert!(
            broker
                .place_order("", &fop(Exec::Market, Decimal::ONE, Some(hidden)))
                .await
                .is_err()
        );
        assert_eq!(fake.placed.lock().unwrap().len(), 1);
    }

    /// A held future option reads as the future month its row names as its
    /// underlying (LO on CLZ26, the October weekly Q1A on NQZ26) and its
    /// class off the root's own, so the weekly and the standard class at one
    /// strike are two rows, each exercised on its own conid; a row of the
    /// same contract reads the same.
    #[tokio::test]
    async fn a_held_future_option_reads_its_spelling_and_exercises() {
        let (fake, broker) = future_option_broker().await;
        let held: Vec<(Contract, f64)> = fake.by_conid.lock().unwrap()[..4]
            .iter()
            .zip([2.0, 1.0, 1.0, 1.0])
            .map(|(d, n)| (d.contract.clone(), n))
            .collect();
        *fake.positions.lock().unwrap() = Some(Ok(held
            .iter()
            .map(|(contract, n)| Position {
                account: ACCOUNT.into(),
                contract: contract.clone(),
                position: *n,
                average_cost: 5_000.0 * n,
            })
            .collect()));
        let book = broker.positions("", "").await.unwrap();
        let spelled = [
            "NQZ26 C30750",
            "CLZ26 C80 LO",
            "NQZ26 C30500 Q1A",
            "NQZ26 C30500",
        ];
        assert_eq!(
            book.iter()
                .map(|p| (p.instrument_id.as_str(), p.side_quantity))
                .collect::<Vec<_>>(),
            spelled
                .iter()
                .copied()
                .zip([px(2), px(1), px(1), px(1)])
                .collect::<Vec<_>>()
        );
        assert_eq!(book[0].avg_entry_price, Some(px(500)));
        for (contract, action) in spelled.iter().zip([
            ExerciseAction::DoNotExercise,
            ExerciseAction::Exercise,
            ExerciseAction::Exercise,
            ExerciseAction::Exercise,
        ]) {
            fake.exercise_frames.lock().unwrap().push(taken(160));
            let req = ExerciseRequest {
                account: ACCOUNT.into(),
                contract: (*contract).into(),
                qty: None,
                action,
                force: false,
            };
            ExecutionOps::exercise(&broker, "", &req).await.unwrap();
        }
        let asked = fake.exercised.lock().unwrap().clone();
        assert_eq!(
            (asked.iter())
                .map(|a| (a.0.contract_id, a.2))
                .collect::<Vec<_>>(),
            [(880_100, 2), (880_200, 1), (880_300, 1), (880_400, 1)]
        );
        assert!(matches!(asked[0].1, IbExercise::Lapse));
        assert!(matches!(asked[1].1, IbExercise::Exercise));
        let data = OrderData {
            contract: held[2].0.clone(),
            ..OrderData::default()
        };
        let row = tracked_of(&data, &lock(&broker.book).spelled);
        assert_eq!(row.asked.symbol, "NQZ26 C30500 Q1A");
    }

    /// An option order's `openClose` (`O` / `C`) lists as its asked effect; an
    /// equity's, an empty one and a word IB spells otherwise read as none.
    #[test]
    fn a_listed_option_orders_open_close_is_its_asked_effect() {
        let effect = |security_type, open_close| {
            let data = OrderData {
                contract: Contract {
                    security_type,
                    symbol: "AAPL".into(),
                    ..Contract::default()
                },
                order: Order {
                    open_close,
                    ..Order::default()
                },
                ..OrderData::default()
            };
            tracked_of(&data, &HashMap::new()).asked.effect
        };
        let option = || Some(SecurityType::Option);
        assert_eq!(
            effect(option(), Some(OrderOpenClose::Open)),
            Some(PositionIntentEffect::Open)
        );
        assert_eq!(
            effect(option(), Some(OrderOpenClose::Close)),
            Some(PositionIntentEffect::Close)
        );
        assert_eq!(effect(option(), None), None);
        assert_eq!(
            effect(option(), Some(OrderOpenClose::Unknown("X".into()))),
            None
        );
        assert_eq!(
            effect(Some(SecurityType::Stock), Some(OrderOpenClose::Open)),
            None
        );
    }

    /// Paper's answers to a held NQ call (`held_future_option_lookups`,
    /// 2026-10-01): its conid answers one row naming `contract_month` 202612
    /// and its class, and its fields on no exchange are 200. A held future
    /// option spells off the conid's row: the weekly Q1A in October on NQZ26,
    /// its class the third token.
    #[tokio::test]
    async fn a_held_future_option_spells_off_its_conid_row() {
        let (fake, broker) = broker().await;
        fake.refuse_unmatched
            .store(true, std::sync::atomic::Ordering::Relaxed);
        let held = |conid: i32, class: &str, local: &str, expiry: &str, strike: f64| Contract {
            contract_id: conid,
            symbol: "NQ".into(),
            security_type: Some(SecurityType::FuturesOption),
            trading_class: class.into(),
            local_symbol: local.into(),
            last_trade_date_or_contract_month: crate::contract::expiry_field(expiry),
            strike: Some(strike),
            right: Some(ibapi::contracts::OptionRight::Call),
            multiplier: Some(20.0),
            exchange: "CME".into(),
            currency: "USD".into(),
            ..Contract::default()
        };
        let standard = held(888_991_287, "NQ", "NQZ6 C44000", "20261218", 44_000.0);
        let weekly = held(880_300, "Q1A", "Q1AV6 C30500", "20261016", 30_500.0);
        *fake.by_conid.lock().unwrap() = [&standard, &weekly]
            .into_iter()
            .map(|contract| ContractDetails {
                contract: Contract {
                    last_trade_date_or_contract_month: crate::contract::expiry_field(&format!(
                        "{} 08:30:00 US/Central",
                        crate::contract::expiry_text(
                            contract.last_trade_date_or_contract_month.as_ref()
                        )
                    )),
                    ..contract.clone()
                },
                contract_month: crate::contract::expiry_field("202612"),
                underlying_contract_id: 563_947_726,
                ..ContractDetails::default()
            })
            .collect();
        *fake.positions.lock().unwrap() = Some(Ok([standard, weekly]
            .into_iter()
            .map(|contract| Position {
                account: ACCOUNT.into(),
                contract,
                position: 1.0,
                average_cost: 60.0,
            })
            .collect()));
        let book = broker.positions("", "").await.unwrap();
        assert_eq!(
            book.iter()
                .map(|p| p.instrument_id.as_str())
                .collect::<Vec<_>>(),
            ["NQZ26 C44000", "NQZ26 C30500 Q1A"]
        );
    }

    /// Walk 1's order (paper, 2026-09-30): 10311, the ack, `Cancelled`, a
    /// poll, then 201. The poll between reads it working, not canceled, and
    /// the 201 ends it rejected.
    #[tokio::test(start_paused = true)]
    async fn a_cancel_then_its_201_never_reads_canceled_between() {
        let (fake, broker) = broker().await;
        let wait = std::time::Duration::from_millis(300);
        lock(&broker.book).wait = wait;
        let placed = broker
            .place_order("", &intent(Exec::Limit(px(100)), Tif::Day))
            .await
            .unwrap();
        let id = fake.placed.lock().unwrap()[0].0;
        fake.push(notice(
            id,
            10311,
            "This order will be directly routed to NYSE.",
        ));
        fake.push(status(id, OrderStatusKind::Submitted, 0.0));
        fake.push(status(id, OrderStatusKind::Cancelled, 0.0));
        settle().await;
        let row = broker.order_status("", &placed.order_id).await.unwrap();
        assert_ne!(row.state, "canceled");
        fake.push(notice(
            id,
            201,
            "Order rejected - reason:Order was discarded.",
        ));
        tokio::time::sleep(wait).await;
        let row = broker.order_status("", &placed.order_id).await.unwrap();
        assert_eq!(
            (row.state.as_str(), row.why.as_deref()),
            (
                "rejected",
                Some("[201] Order rejected - reason:Order was discarded.")
            )
        );
    }

    /// A change IB refuses fails the reprice in IB's words and leaves the order as IB
    /// has it. It rests at its old price, on an option, on a future and by each code
    /// IB refuses a change with, 10242 naming order id 0 and never the order's. One
    /// IB finished while its change was in flight stays finished: IB answers the
    /// change 104, or 201, after the fill.
    #[tokio::test(start_paused = true)]
    async fn a_refused_change_leaves_the_order_as_ib_has_it() {
        for code in [104, 105, 10067, 10241, 10242] {
            let (fake, broker) = broker().await;
            let asked = intent(Exec::Limit(px(100)), Tif::Day);
            refused_modify(fake, broker, asked, 100, code).await;
        }
        let (fake, options) = option_broker().await;
        refused_modify(fake, options, single(Exec::Limit(px(2)), None), 2, 110).await;
        let (fake, futures) = future_broker().await;
        let asked = future(Exec::Limit(px(21_000)), Tif::Day, None);
        refused_modify(fake, futures, asked, 21_000, 110).await;

        for (code, end, filled) in [
            (201, OrderStatusKind::Filled, 1.0),
            (104, OrderStatusKind::Filled, 1.0),
            (104, OrderStatusKind::Cancelled, 0.0),
        ] {
            let (fake, mut broker) = broker().await;
            broker.answer_wait = std::time::Duration::from_millis(500);
            let placed = broker
                .place_order("", &intent(Exec::Limit(px(100)), Tif::Day))
                .await
                .unwrap();
            let id = fake.placed.lock().unwrap()[0].0;
            fake.push(status(id, OrderStatusKind::Submitted, 0.0));
            settle().await;
            let reprice = ReplaceRequest {
                leg: None,
                tranche: None,
                limit_price: Some(px(101)),
                stop_price: None,
                source: None,
            };
            let overtaken = async {
                tokio::time::sleep(std::time::Duration::from_millis(50)).await;
                fake.push(status(id, end.clone(), filled));
                fake.push(notice(id, code, "Cannot modify a filled order."));
            };
            let answer = broker.replace_order("", &placed.order_id, &reprice);
            match tokio::join!(answer, overtaken).0 {
                Err(BrokerageError::OrderRejected(_)) => {}
                other => panic!("{code}: {other:?}"),
            }
            assert_eq!(
                lock(&broker.book).orders[&placed.order_id].status,
                end,
                "{code}"
            );
        }
    }

    /// The same refusal after the replace's answer wait: the order still rests
    /// at its old price, and reads working. A cancel's own refusal (10148)
    /// undoes no modify.
    #[tokio::test]
    async fn a_change_refused_after_the_wait_leaves_the_old_price() {
        let unmodified = "Order rejected - reason:The modification is not allowed.";
        for (code, words, limit) in [
            (105, "refused", 100),
            (201, unmodified, 100),
            (10067, "refused", 100),
            (10148, "refused", 101),
        ] {
            let (fake, broker) = broker().await;
            let placed = broker
                .place_order("", &intent(Exec::Limit(px(100)), Tif::Day))
                .await
                .unwrap();
            let id = fake.placed.lock().unwrap()[0].0;
            fake.push(status(id, OrderStatusKind::Submitted, 0.0));
            settle().await;
            let reprice = ReplaceRequest {
                leg: None,
                tranche: None,
                limit_price: Some(px(101)),
                stop_price: None,
                source: None,
            };
            broker
                .replace_order("", &placed.order_id, &reprice)
                .await
                .unwrap();
            fake.push(notice(id, code, words));
            settle().await;
            let row = broker.order_status("", &placed.order_id).await.unwrap();
            assert_eq!(
                (row.state.as_str(), row.cancelable, row.asked.unwrap().limit),
                ("submitted", true, Some(px(limit))),
                "{code}"
            );
        }
    }

    async fn refused_modify(
        fake: Arc<FakeTws>,
        mut broker: IbkrBroker,
        asked: OrderIntent,
        was: i64,
        code: i32,
    ) {
        broker.answer_wait = std::time::Duration::from_millis(500);
        let placed = broker.place_order("", &asked).await.unwrap();
        let id = fake.placed.lock().unwrap()[0].0;
        fake.push(status(id, OrderStatusKind::Submitted, 0.0));
        settle().await;
        let refuse = async {
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
            let named = if code == 10242 { 0 } else { id };
            fake.push(notice(named, code, "the change is refused"));
        };
        let reprice = broker.replace_order(
            "",
            &placed.order_id,
            &ReplaceRequest {
                leg: None,
                tranche: None,
                limit_price: Some(px(was + 1)),
                stop_price: None,
                source: None,
            },
        );
        match tokio::join!(reprice, refuse).0 {
            Err(BrokerageError::OrderRejected(why)) => {
                assert!(why.contains(&format!("[{code}]")), "{why}");
            }
            other => panic!("{code}: {other:?}"),
        }
        let row = broker.order_status("", &placed.order_id).await.unwrap();
        assert_eq!((row.state.as_str(), row.why), ("submitted", None), "{code}");
        assert_eq!(row.asked.unwrap().limit, Some(px(was)), "{code}");
    }

    /// The place waits its answer for IB's perm id, the order's native id.
    #[tokio::test(start_paused = true)]
    async fn a_placed_orders_snapshot_carries_ibs_perm_id() {
        let (fake, mut broker) = broker().await;
        broker.answer_wait = ANSWER_WAIT;
        let speaker = Arc::clone(&fake);
        tokio::spawn(async move {
            while speaker.placed.lock().unwrap().is_empty() {
                tokio::task::yield_now().await;
            }
            let id = speaker.placed.lock().unwrap()[0].0;
            speaker.push(status(id, OrderStatusKind::PreSubmitted, 0.0));
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
            speaker.push(status_perm(id, OrderStatusKind::Submitted, 4242));
        });
        let placed = broker
            .place_order("", &intent(Exec::Limit(px(100)), Tif::Day))
            .await
            .unwrap();
        assert_eq!(placed.native_id.as_deref(), Some("4242"), "{placed:?}");
    }

    /// Named after the place answered: the next read carries it. Our own
    /// client's status names no perm id once the book knows it: it is still
    /// ours, and applied.
    #[tokio::test]
    async fn a_perm_id_named_late_reaches_the_next_read_and_a_status_without_it_applies() {
        let (fake, broker) = broker().await;
        let placed = broker
            .place_order("", &intent(Exec::Limit(px(100)), Tif::Day))
            .await
            .unwrap();
        assert_eq!(placed.native_id, None);
        let id = fake.placed.lock().unwrap()[0].0;
        fake.push(status_perm(id, OrderStatusKind::Submitted, 4243));
        settle().await;
        let row = broker.order_status("", &placed.order_id).await.unwrap();
        assert_eq!(row.native_id.as_deref(), Some("4243"));

        fake.push(status_perm(id, OrderStatusKind::Cancelled, 0));
        settle().await;
        let row = broker.order_status("", &placed.order_id).await.unwrap();
        assert_eq!(row.state, "canceled", "{row:?}");
    }

    /// A fresh adapter's `orders_since` lists a client-0 completed row whose
    /// `order_ref` is an intent id under that key, as `status` does.
    #[tokio::test]
    async fn a_fresh_adapters_orders_since_lists_our_completed_row_under_its_key() {
        let (fake, broker) = broker().await;
        let intent = intent(Exec::Limit(px(100)), Tif::Day);
        let placed = broker.place_order("", &intent).await.unwrap();
        let (_, contract, mut order) = fake.placed.lock().unwrap()[0].clone();
        order.filled_quantity = 1.0;
        order.client_id = 0;
        order.perm_id = 888;
        let mut data = OrderData {
            contract,
            order,
            ..OrderData::default()
        };
        data.order_state.status = OrderStatusKind::Filled;
        fake.completed.lock().unwrap().push(data);
        let relaunched = IbkrBroker::start(fake.clone(), ACCOUNT.into())
            .await
            .unwrap()
            .at_once();
        let listed = relaunched
            .orders_since("", "", taji_plugin::clock::now())
            .await
            .unwrap();
        let row = listed
            .iter()
            .find(|o| o.order_id == placed.order_id)
            .unwrap_or_else(|| panic!("{listed:?}"));
        assert_eq!(row.ref_id.as_deref(), Some(placed.order_id.as_str()));
        assert_eq!(row.native_id.as_deref(), Some("888"));
        assert!(
            !listed.iter().any(|o| o.order_id == "perm:888"),
            "{listed:?}"
        );
    }

    /// A terminal order short of its executions reaches back from its ack, not
    /// as far as IB keeps them.
    #[tokio::test]
    async fn a_terminal_order_short_of_executions_reaches_back_from_its_ack() {
        let (fake, broker) = broker().await;
        let intent = intent(Exec::Limit(px(100)), Tif::Day);
        let placed = broker.place_order("", &intent).await.unwrap();
        let (id, contract, mut order) = fake.placed.lock().unwrap()[0].clone();
        fake.push(status(id, OrderStatusKind::Filled, 1.0));
        settle().await;
        order.filled_quantity = 1.0;
        let mut data = OrderData {
            contract,
            order,
            ..OrderData::default()
        };
        data.order_state.status = OrderStatusKind::Filled;
        fake.completed.lock().unwrap().push(data);
        let before = taji_plugin::clock::now() - jiff::SignedDuration::from_mins(5);
        broker.order_status("", &placed.order_id).await.unwrap();
        let reached = fake.reached.lock().unwrap().clone();
        assert_eq!(reached.len(), 1, "{reached:?}");
        let from = jiff::civil::DateTime::strptime("%Y%m%d-%H:%M:%S", &reached[0])
            .unwrap()
            .to_zoned_datetime(jiff::tz::TimeZone::UTC)
            .unwrap()
            .timestamp();
        assert!(from >= before, "reached back to {from}, before the ack");
    }

    /// A future's GTD goes at its contract's session close off its details:
    /// CME's 16:00 CT, 17:00 ET.
    #[tokio::test]
    async fn a_future_gtd_goes_at_its_contracts_session_close() {
        let (fake, broker) = broker().await;
        let mut contract =
            crate::contract::contract_of(&it("future:MNQZ26"), EquitySession::Regular).unwrap();
        contract.contract_id = 100_050;
        contract.local_symbol = "MNQZ6".into();
        contract.exchange = "CME".into();
        contract.currency = "USD".into();
        contract.multiplier = Some(2.0);
        contract.last_trade_date_or_contract_month = Some("20261218".parse().unwrap());
        fake.details(vec![ContractDetails {
            contract,
            time_zone_id: "US/Central".into(),
            trading_hours: vec![
                "20261130:1700-20261201:1600".into(),
                "20261201:1700-20261202:1600".into(),
            ],
            ..ContractDetails::default()
        }]);
        let gtd = Tif::Gtd(GoodTill::Date(jiff::civil::date(2026, 12, 1)));
        let order = sent(&broker, &fake, &future(Exec::Stop(px(15_000)), gtd, None)).await;
        assert_eq!(order.good_till_date, "20261201-22:00:00");
    }

    /// Audit 8, finding 1: a future trades nearly round the clock, so a stop resting on one is
    /// sent able to trigger outside regular hours. A session is an equity or option order's word,
    /// so no trader can ask for it.
    #[tokio::test]
    async fn audit_8_1_a_futures_stop_is_sent_able_to_trigger_overnight() {
        let (fake, broker) = future_broker().await;
        let stop = future(Exec::Stop(px(20_000)), Tif::Gtc, None);
        broker.place_order("", &stop).await.unwrap();
        let (_, _, order) = fake.placed.lock().unwrap().last().cloned().unwrap();
        assert_eq!(
            (
                type_code(&order.order_type),
                order.tif.as_str(),
                order.outside_rth
            ),
            ("STP", "GTC", true)
        );
    }

    /// A relink may take another client id: an order placed under the last one is ours by its
    /// ref, and so is its fill. Its order id is that client's, and is never cancelled as ours. A
    /// fill whose ref names no order of ours stays out.
    #[tokio::test]
    async fn a_fill_under_an_earlier_client_id_is_booked_by_its_ref() {
        let earlier = crate::fake::CLIENT + 2;
        for (case, client, known, booked) in [
            ("this client's", crate::fake::CLIENT, true, 1),
            ("the last link's client", earlier, true, 1),
            ("another program's ref", earlier, false, 0),
        ] {
            let (fake, broker) = broker().await;
            let ours = intent(Exec::Limit(px(100)), Tif::Gtc);
            let placed = broker.place_order("", &ours).await.unwrap();
            let (id, contract, mut order) = fake.placed.lock().unwrap()[0].clone();
            drop(broker);
            order.filled_quantity = 1.0;
            order.client_id = client;
            order.order_id = -1;
            let done = listed_as(contract, order, OrderStatusKind::Filled);
            fake.completed.lock().unwrap().push(done);
            let mut rows = fill_rows(id, &ours);
            if let Executions::ExecutionData(row) = &mut rows[0] {
                row.execution.client_id = client;
                if !known {
                    row.execution.order_ref = "theirs-1".into();
                }
            }
            fake.executions.lock().unwrap().extend(rows);

            let relaunched = relaunch(&fake).await;
            let row = relaunched.order_status("", &placed.order_id).await.unwrap();
            let state = ["partially_filled", "filled"][booked];
            assert_eq!(
                (row.state.as_str(), row.legs[0].executions.len()),
                (state, booked),
                "{case}"
            );
            let _ = relaunched.cancel_order("", &placed.order_id).await;
            let cancelled = fake.cancelled.lock().unwrap().clone();
            assert!(
                client != earlier || cancelled.is_empty(),
                "{case}: {cancelled:?}"
            );
        }
    }

    /// A fill waits [`FEE_WAIT`] for its commission and is then booked with no fee stated, as it
    /// is at once where IB reports `f64::MAX`, its word for no value: never a fee of $0. A
    /// commission in IB's list by then is its fee, and one that comes later books no second fill.
    #[tokio::test(start_paused = true)]
    async fn a_fill_whose_commission_ib_never_states_is_booked_with_no_fee() {
        let report = |fee| CommissionAndFeesReport {
            execution_id: "0001.01".into(),
            commission_and_fees: fee,
            ..CommissionAndFeesReport::default()
        };
        for (case, spoken, listed, at_once, fee) in [
            ("no report", None, None, 0, None),
            ("no value", Some(f64::MAX), None, 1, None),
            ("in the list", None, Some(1.0), 0, Some(Decimal::ONE)),
        ] {
            let (fake, broker) = broker().await;
            let intent = intent(Exec::Limit(px(100)), Tif::Day);
            let placed = broker.place_order("", &intent).await.unwrap();
            let id = fake.placed.lock().unwrap()[0].0;
            fake.push(status(id, OrderStatusKind::Filled, 1.0));
            fake.push(execution_row(id, &intent, "0001.01"));
            if let Some(fee) = spoken {
                fake.push(OrderEvent::Update(Box::new(
                    OrderUpdate::CommissionAndFeesReport(report(fee)),
                )));
            }
            let [row, _] = fill_rows(id, &intent);
            fake.executions.lock().unwrap().push(row);
            settle().await;
            tokio::time::advance(FEE_WAIT - std::time::Duration::from_secs(1)).await;
            let row = broker.order_status("", &placed.order_id).await.unwrap();
            assert_eq!(row.legs[0].executions.len(), at_once, "{case}");

            let listed = listed.map(|fee| Executions::CommissionAndFeesReport(report(fee)));
            fake.executions.lock().unwrap().extend(listed);
            tokio::time::advance(std::time::Duration::from_secs(1)).await;
            let row = broker.order_status("", &placed.order_id).await.unwrap();
            let fees: Vec<_> = row.legs[0].executions.iter().map(|e| e.fee).collect();
            assert_eq!((row.state.as_str(), fees), ("filled", vec![fee]), "{case}");

            fake.push(commission("0001.01"));
            settle().await;
            let row = broker.order_status("", &placed.order_id).await.unwrap();
            assert_eq!(
                (row.state.as_str(), row.legs[0].executions.len()),
                ("filled", 1),
                "{case}: a late report"
            );
        }
    }

    /// A reprice ends when IB lists the order working at the new price. A row at the old price,
    /// or one IB has not yet taken, ends nothing: the whole wait for a refusal runs.
    #[tokio::test(start_paused = true)]
    async fn a_reprice_ends_when_ib_echoes_the_new_price() {
        use std::time::Duration;
        for (status, limit, ends) in [
            (OrderStatusKind::Submitted, 101.0, true),
            (OrderStatusKind::PreSubmitted, 101.0, true),
            (OrderStatusKind::Submitted, 100.0, false),
            (OrderStatusKind::PendingSubmit, 101.0, false),
        ] {
            let case = format!("{status:?} at {limit}");
            let (fake, mut broker) = broker().await;
            let resting = intent(Exec::Limit(px(100)), Tif::Gtc);
            let placed = broker.place_order("", &resting).await.unwrap();
            broker.answer_wait = ANSWER_WAIT;
            let echo = async {
                tokio::time::sleep(Duration::from_millis(50)).await;
                let (_, contract, mut order) = fake.placed.lock().unwrap()[1].clone();
                order.limit_price = Some(limit);
                fake.push(open_order(listed_as(contract, order, status)));
            };
            let reprice = ReplaceRequest::new(None, Some(px(101)), None).unwrap();
            let began = tokio::time::Instant::now();
            let answer = async {
                let answer = broker.replace_order("", &placed.order_id, &reprice).await;
                (answer, began.elapsed())
            };
            let ((answer, took), ()) = tokio::join!(answer, echo);
            answer.unwrap();
            assert_eq!(took < Duration::from_millis(500), ends, "{case}: {took:?}");
            assert_eq!(took >= ANSWER_WAIT, !ends, "{case}: {took:?}");
        }
    }
}
