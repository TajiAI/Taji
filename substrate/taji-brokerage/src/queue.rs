//! One write in flight per venue login, and the vendor's rate budgets.
//!
//! Every place, cancel, replace, exercise and regroup a login's arms send holds the
//! login's [`WriteSlot`] for exactly the one adapter call; reads pass straight
//! through. Every request then passes [`admit`] against its [`Budget`]s, which
//! never waits: a read over budget is refused naming when it frees, a write is
//! charged into debt and refused only during a venue-imposed hold.

use std::borrow::Cow;
use std::collections::{HashMap, VecDeque};
use std::fmt;
use std::future::Future;
use std::hash::Hash;
use std::pin::Pin;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use tokio::time::Instant;

use crate::InstrumentClass;
use crate::amend::{ReplaceAck, ReplaceRequest};
use crate::capabilities::{CapabilityMatrix, ProtectionMatrix, Tri};
use crate::error::BrokerageError;
use crate::execution::{InstrumentPosition, OrderSnapshot};
use crate::groups::{Membership, Regroup};
use crate::intent::OrderIntent;
use crate::preview::{ExerciseRequest, OrderPreview};
use crate::traits::{
    ExecutionOps, Fee, Margin, Money, VENUE_CALL_WAIT, VenueClock, VenueFill, VenueReads,
    VenueRoute,
};

/// Tokio's mutex grants waiters in arrival order: writes are FIFO.
#[derive(Default)]
pub struct WriteSlot(tokio::sync::Mutex<()>);

impl WriteSlot {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    pub async fn take(&self) -> tokio::sync::MutexGuard<'_, ()> {
        self.0.lock().await
    }
}

/// An adapter whose every write holds its login's [`WriteSlot`], and whose every error and order is
/// [masked](BrokerageError::masked).
pub struct Queued<T: ?Sized> {
    inner: Arc<T>,
    slot: Arc<WriteSlot>,
}

impl<T: ?Sized> Queued<T> {
    #[must_use]
    pub fn new(inner: Arc<T>, slot: Arc<WriteSlot>) -> Self {
        Self { inner, slot }
    }
}

type Fut<'a, T> = Pin<Box<dyn Future<Output = Result<T, BrokerageError>> + Send + 'a>>;

impl Queued<dyn ExecutionOps> {
    /// `call` at its turn on the slot, [`VENUE_CALL_WAIT`] counted from there. A turn that
    /// does not come in as long, the most the write ahead may take, sends nothing.
    async fn write<T>(&self, call: Fut<'_, T>) -> Result<T, BrokerageError> {
        let (broker, wait) = (self.inner.broker_id(), VENUE_CALL_WAIT.as_secs());
        let Ok(_slot) = tokio::time::timeout(VENUE_CALL_WAIT, self.slot.take()).await else {
            return Err(BrokerageError::NotSent(format!(
                "{broker} has not answered an earlier order on this login in {wait} s"
            )));
        };
        tokio::time::timeout(VENUE_CALL_WAIT, call)
            .await
            .unwrap_or_else(|_| {
                Err(BrokerageError::AckedUnconfirmed(format!(
                    "{broker} did not answer in {wait} s; reconcile will settle it"
                )))
            })
            .map_err(BrokerageError::masked)
    }
}

/// `call`, its error [masked](BrokerageError::masked).
fn said<'a, T: 'a>(call: Fut<'a, T>) -> Fut<'a, T> {
    Box::pin(async move { call.await.map_err(BrokerageError::masked) })
}

impl ExecutionOps for Queued<dyn ExecutionOps> {
    fn broker_id(&self) -> &'static str {
        self.inner.broker_id()
    }

    fn write_wait(&self) -> Duration {
        2 * VENUE_CALL_WAIT
    }

    fn capabilities(&self) -> CapabilityMatrix {
        self.inner.capabilities()
    }

    fn protection(&self) -> ProtectionMatrix {
        self.inner.protection()
    }

    fn expected_ref(&self, intent: &OrderIntent) -> Option<String> {
        self.inner.expected_ref(intent)
    }

    fn lists_every_placed_ref(&self) -> bool {
        self.inner.lists_every_placed_ref()
    }

    fn replaced_order_of(&self, ref_id: &str) -> Option<String> {
        self.inner.replaced_order_of(ref_id)
    }

    fn place_order(&self, token: &str, intent: &OrderIntent) -> Fut<'_, OrderSnapshot> {
        let call = self.inner.place_order(token, intent);
        Box::pin(async move { self.write(call).await.map(OrderSnapshot::masked) })
    }

    fn order_status(&self, token: &str, order_id: &str) -> Fut<'_, OrderSnapshot> {
        let call = said(self.inner.order_status(token, order_id));
        Box::pin(async move { call.await.map(OrderSnapshot::masked) })
    }

    fn orders_since(
        &self,
        token: &str,
        account: &str,
        since: jiff::Timestamp,
    ) -> Fut<'_, Vec<OrderSnapshot>> {
        let call = said(self.inner.orders_since(token, account, since));
        Box::pin(async move {
            let listed = call.await?;
            Ok(listed.into_iter().map(OrderSnapshot::masked).collect())
        })
    }

    fn positions(&self, token: &str, account: &str) -> Fut<'_, Vec<InstrumentPosition>> {
        said(self.inner.positions(token, account))
    }

    fn cancel_order(&self, token: &str, order_id: &str) -> Fut<'_, ()> {
        Box::pin(self.write(self.inner.cancel_order(token, order_id)))
    }

    fn supports_replace(&self, class: InstrumentClass) -> Tri {
        self.inner.supports_replace(class)
    }

    fn replace_order(
        &self,
        token: &str,
        order_id: &str,
        req: &ReplaceRequest,
    ) -> Fut<'_, ReplaceAck> {
        Box::pin(self.write(self.inner.replace_order(token, order_id, req)))
    }

    fn preview_order(&self, token: &str, intent: &OrderIntent) -> Fut<'_, OrderPreview> {
        said(self.inner.preview_order(token, intent))
    }

    fn exercise(&self, token: &str, req: &ExerciseRequest) -> Fut<'_, ()> {
        let call = self.inner.exercise(token, req);
        Box::pin(async move {
            let _slot = self.slot.take().await;
            call.await.map_err(BrokerageError::masked)
        })
    }

    fn regroup(&self, token: &str, req: &Regroup) -> Fut<'_, Vec<String>> {
        let call = self.inner.regroup(token, req);
        Box::pin(async move {
            let _slot = self.slot.take().await;
            call.await.map_err(BrokerageError::masked)
        })
    }
}

/// A venue's reads, whose every error is [masked](BrokerageError::masked).
pub struct Masked(pub Arc<dyn VenueReads>);

impl VenueReads for Masked {
    fn money(&self, account: &str) -> Fut<'_, Money> {
        said(self.0.money(account))
    }

    fn clock(&self) -> Fut<'_, Option<VenueClock>> {
        said(self.0.clock())
    }

    fn margin(&self, account: &str) -> Fut<'_, Option<Margin>> {
        said(self.0.margin(account))
    }

    fn fees(&self, account: &str, since_utc: i64) -> Fut<'_, Option<Vec<Fee>>> {
        said(self.0.fees(account, since_utc))
    }

    fn fills(&self, account: &str, since_utc: i64) -> Fut<'_, Option<Vec<VenueFill>>> {
        said(self.0.fills(account, since_utc))
    }

    fn routes(&self) -> Fut<'_, Option<Vec<VenueRoute>>> {
        said(self.0.routes())
    }

    fn groups(&self, account: &str) -> Fut<'_, Option<Vec<Membership>>> {
        said(self.0.groups(account))
    }

    fn multiplier(&self, contract: &str) -> Fut<'_, Option<rust_decimal::Decimal>> {
        said(self.0.multiplier(contract))
    }
}

/// Whether a budget counts every request or only the failed ones.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Counted {
    All,
    FailedOnly,
}

/// One vendor rate scope (this login, this key, this path): a sliding window
/// of charges against a quota.
pub struct Budget {
    name: Cow<'static, str>,
    counted: Counted,
    state: Mutex<State>,
}

struct State {
    /// `None` counts and never refuses.
    quota: Option<u32>,
    /// The quota is the code's own, not one learned at runtime.
    seeded: bool,
    window: Duration,
    charges: VecDeque<(Instant, u32)>,
    hold_until: Option<Instant>,
    venue: Option<Venue>,
}

/// The venue's own counter as of a reply, plus what we charged since.
struct Venue {
    remaining: u32,
    reset_at: Instant,
    charged_since: u32,
}

impl State {
    fn prune(&mut self, now: Instant) {
        while self
            .charges
            .front()
            .is_some_and(|(at, _)| now.duration_since(*at) >= self.window)
        {
            self.charges.pop_front();
        }
        if self.venue.as_ref().is_some_and(|v| now >= v.reset_at) {
            self.venue = None;
        }
        if self.hold_until.is_some_and(|h| now >= h) {
            self.hold_until = None;
        }
    }

    fn used(&self) -> i64 {
        self.charges.iter().map(|(_, c)| i64::from(*c)).sum()
    }

    /// Units free now, negative in debt; `None` when nothing bounds it.
    fn available(&self) -> Option<i64> {
        let local = self.quota.map(|q| i64::from(q) - self.used());
        let venue = self
            .venue
            .as_ref()
            .map(|v| i64::from(v.remaining) - i64::from(v.charged_since));
        match (local, venue) {
            (Some(l), Some(v)) => Some(l.min(v)),
            (l, v) => l.or(v),
        }
    }

    /// When `cost` is free: the oldest charges aging out, the venue's reset,
    /// or the hold's end, whichever is latest.
    fn frees(&self, cost: u32, now: Instant) -> Instant {
        let mut until = self.hold_until.unwrap_or(now);
        if let Some(quota) = self.quota {
            let mut short = i64::from(cost) - (i64::from(quota) - self.used());
            let mut at = now;
            for (charged, c) in &self.charges {
                if short <= 0 {
                    break;
                }
                short -= i64::from(*c);
                at = *charged + self.window;
            }
            // A cost over the whole quota never fits; a window is the honest guess.
            until = until.max(if short > 0 { now + self.window } else { at });
        }
        if let Some(v) = &self.venue
            && i64::from(v.remaining) - i64::from(v.charged_since) < i64::from(cost)
        {
            until = until.max(v.reset_at);
        }
        until
    }

    fn charge(&mut self, cost: u32, now: Instant) {
        self.charges.push_back((now, cost));
        if let Some(v) = self.venue.as_mut() {
            v.charged_since = v.charged_since.saturating_add(cost);
        }
    }
}

/// A rate over a sliding window, a count of what is open now, or the
/// distinct symbols one multiplexed stream carries now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LimitKind {
    Rate,
    Cap,
    Symbols,
}

impl LimitKind {
    #[must_use]
    pub const fn word(self) -> &'static str {
        match self {
            Self::Rate => "rate",
            Self::Cap => "cap",
            Self::Symbols => "symbols",
        }
    }
}

/// Where a scope's quota comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Basis {
    /// A reply's own counters seat it ([`Budget::observe`], [`Cap::set_cap`]).
    Venue,
    /// The code's seeded quota.
    Published,
    /// A quota set at runtime on a scope seeded with none.
    Learned,
    /// No quota.
    Unbounded,
    /// Only failed requests count ([`Counted::FailedOnly`]).
    FailedOnly,
}

impl Basis {
    #[must_use]
    pub const fn word(self) -> &'static str {
        match self {
            Self::Venue => "venue",
            Self::Published => "published",
            Self::Learned => "learned",
            Self::Unbounded => "unbounded",
            Self::FailedOnly => "failed_only",
        }
    }
}

/// A budget's or a cap's state for a report.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Spend {
    pub name: String,
    pub kind: LimitKind,
    pub used: u32,
    /// `None`: unlimited.
    pub quota: Option<u32>,
    /// Zero for a cap and a symbol count.
    pub window: Duration,
    pub debt: u32,
    pub held_until: Option<Instant>,
    pub basis: Basis,
    /// When one more request is admitted; `None` when now.
    pub frees: Option<Instant>,
    /// When `used` reaches 0; `None` when it is 0, and for a cap or a symbol count.
    pub clears: Option<Instant>,
    /// What this scope serves (`bars`, `orders`): the adapter's words.
    pub draws: &'static [&'static str],
    /// The classes `draws` holds for; empty is every class.
    pub classes: &'static [InstrumentClass],
}

impl Spend {
    /// A count of `used` open against `quota`, not held by a [`Cap`].
    #[must_use]
    pub fn cap(name: impl Into<String>, used: u32, quota: u32) -> Spend {
        Spend {
            name: name.into(),
            kind: LimitKind::Cap,
            used,
            quota: Some(quota),
            window: Duration::ZERO,
            debt: 0,
            held_until: None,
            basis: Basis::Published,
            frees: None,
            clears: None,
            draws: &[],
            classes: &[],
        }
    }

    /// The `used` distinct symbols a multiplexed stream carries now, against
    /// `quota` where one is measured or published; named by [`Self::as_scope`].
    #[must_use]
    pub fn symbols(used: usize, quota: Option<u32>) -> Spend {
        Spend {
            name: String::new(),
            kind: LimitKind::Symbols,
            used: u32::try_from(used).unwrap_or(u32::MAX),
            quota,
            window: Duration::ZERO,
            debt: 0,
            held_until: None,
            basis: if quota.is_some() {
                Basis::Published
            } else {
                Basis::Unbounded
            },
            frees: None,
            clears: None,
            draws: &[],
            classes: &[],
        }
    }

    /// Reported under `name`, serving `draws`.
    #[must_use]
    pub fn as_scope(mut self, name: impl Into<String>, draws: &'static [&'static str]) -> Spend {
        self.name = name.into();
        self.draws = draws;
        self
    }
}

impl Budget {
    #[must_use]
    pub fn new(name: impl Into<Cow<'static, str>>, quota: u32, window: Duration) -> Arc<Budget> {
        Self::with_quota(name.into(), Some(quota), window)
    }

    /// Counts, never refuses: a scope whose quota no reply has named yet.
    #[must_use]
    pub fn unlimited(name: impl Into<Cow<'static, str>>) -> Arc<Budget> {
        Self::with_quota(name.into(), None, Duration::from_secs(60))
    }

    fn with_quota(name: Cow<'static, str>, quota: Option<u32>, window: Duration) -> Arc<Budget> {
        Arc::new(Budget {
            name,
            counted: Counted::All,
            state: Mutex::new(State {
                quota,
                seeded: quota.is_some(),
                window,
                charges: VecDeque::new(),
                hold_until: None,
                venue: None,
            }),
        })
    }

    /// Charged only by [`Admitted::settle`] with `failed`. Call on a fresh
    /// budget, before it is shared.
    #[must_use]
    pub fn failed_only(self: Arc<Self>) -> Arc<Self> {
        let budget = Arc::into_inner(self).expect("failed_only on a shared budget");
        Arc::new(Budget {
            counted: Counted::FailedOnly,
            ..budget
        })
    }

    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// A plan read at runtime.
    pub fn set_quota(&self, quota: u32, window: Duration) {
        let mut s = self.lock();
        s.quota = Some(quota);
        s.window = window;
    }

    /// The venue's counter outranks ours until `reset_in` from now.
    pub fn observe(&self, remaining: u32, reset_in: Duration) {
        self.lock().venue = Some(Venue {
            remaining,
            reset_at: Instant::now() + reset_in,
            charged_since: 0,
        });
    }

    /// Take `other`'s charges into this budget's window: the same requests,
    /// now known to count against this scope.
    pub fn absorb(&self, other: &Budget) {
        let taken: Vec<_> = other.lock().charges.drain(..).collect();
        let mut s = self.lock();
        s.charges.extend(taken);
        s.charges.make_contiguous().sort_by_key(|(at, _)| *at);
    }

    /// Refuse everything until `until`; only ever extends.
    pub fn hold(&self, until: Instant) {
        let mut s = self.lock();
        s.hold_until = Some(s.hold_until.map_or(until, |h| h.max(until)));
    }

    #[must_use]
    pub fn spend(&self) -> Spend {
        let now = Instant::now();
        let mut s = self.lock();
        s.prune(now);
        let basis = if self.counted == Counted::FailedOnly {
            Basis::FailedOnly
        } else if s.venue.is_some() {
            Basis::Venue
        } else if s.quota.is_none() {
            Basis::Unbounded
        } else if s.seeded {
            Basis::Published
        } else {
            Basis::Learned
        };
        let frees = s.frees(1, now);
        Spend {
            name: self.name.to_string(),
            kind: LimitKind::Rate,
            used: u32::try_from(s.used()).unwrap_or(u32::MAX),
            quota: s.quota,
            window: s.window,
            debt: s
                .available()
                .map_or(0, |a| u32::try_from(-a.min(0)).unwrap_or(u32::MAX)),
            held_until: s.hold_until,
            basis,
            frees: (frees > now).then_some(frees),
            clears: s.charges.back().map(|(at, _)| *at + s.window),
            draws: &[],
            classes: &[],
        }
    }
}

/// One request's draw on one budget.
pub struct Charge {
    pub budget: Arc<Budget>,
    pub cost: u32,
}

impl Charge {
    #[must_use]
    pub fn one(budget: &Arc<Budget>) -> Charge {
        Charge {
            budget: budget.clone(),
            cost: 1,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Write,
    Read,
}

/// A refusal: `budget` frees at `until`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Held {
    pub budget: String,
    pub until: Instant,
}

impl Held {
    #[must_use]
    pub fn retry_after_ms(&self) -> u64 {
        u64::try_from(
            self.until
                .saturating_duration_since(Instant::now())
                .as_millis(),
        )
        .unwrap_or(u64::MAX)
    }
}

impl fmt::Display for Held {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "the {} rate budget is spent; it frees in {} ms",
            self.budget,
            self.retry_after_ms()
        )
    }
}

impl From<Held> for BrokerageError {
    fn from(held: Held) -> Self {
        BrokerageError::RateLimited {
            retry_after_ms: held.retry_after_ms(),
        }
    }
}

/// What [`admit`] charged; [`Self::settle`] charges the failed-only budgets.
pub struct Admitted {
    charges: Vec<Charge>,
}

impl Admitted {
    pub fn settle(self, failed: bool) {
        if !failed {
            return;
        }
        let now = Instant::now();
        for c in &self.charges {
            if c.budget.counted == Counted::FailedOnly {
                let mut s = c.budget.lock();
                s.prune(now);
                s.charge(c.cost, now);
            }
        }
    }
}

/// All budgets or none, never waiting. A read is refused when any budget is
/// held or short of its cost, naming the budget that frees last; a write only
/// when one is held, else charged, into debt when short.
pub fn admit(kind: Kind, charges: Vec<Charge>) -> Result<Admitted, Held> {
    admit_at(kind, charges, Instant::now())
}

/// [`admit`] at `now`, which a caller's own clock reads.
pub fn admit_at(kind: Kind, charges: Vec<Charge>, now: Instant) -> Result<Admitted, Held> {
    let mut merged: Vec<Charge> = Vec::new();
    for c in charges {
        match merged
            .iter_mut()
            .find(|m| Arc::ptr_eq(&m.budget, &c.budget))
        {
            Some(m) => m.cost += c.cost,
            None => merged.push(c),
        }
    }
    // One lock order for every caller: two admits over the same pair never deadlock.
    merged.sort_by_key(|c| Arc::as_ptr(&c.budget) as usize);
    let mut states: Vec<_> = merged.iter().map(|c| c.budget.lock()).collect();
    let mut refused: Option<Held> = None;
    for (c, s) in merged.iter().zip(states.iter_mut()) {
        s.prune(now);
        let until = match kind {
            Kind::Write => s.hold_until,
            Kind::Read => {
                let short = s.available().is_some_and(|a| a < i64::from(c.cost));
                (s.hold_until.is_some() || short).then(|| s.frees(c.cost, now))
            }
        };
        if let Some(until) = until
            && refused.as_ref().is_none_or(|r| until > r.until)
        {
            refused = Some(Held {
                budget: c.budget.name.to_string(),
                until,
            });
        }
    }
    if let Some(held) = refused {
        return Err(held);
    }
    for (c, s) in merged.iter().zip(states.iter_mut()) {
        if c.budget.counted == Counted::All {
            s.charge(c.cost, now);
        }
    }
    drop(states);
    Ok(Admitted { charges: merged })
}

/// One budget per key, all of one shape: per endpoint, per asset class.
pub struct Family<K> {
    name: Cow<'static, str>,
    quota: u32,
    window: Duration,
    budgets: Mutex<HashMap<K, Arc<Budget>>>,
}

impl<K: Eq + Hash + Clone + fmt::Display> Family<K> {
    #[must_use]
    pub fn new(name: impl Into<Cow<'static, str>>, quota: u32, window: Duration) -> Self {
        Self {
            name: name.into(),
            quota,
            window,
            budgets: Mutex::new(HashMap::new()),
        }
    }

    #[must_use]
    pub fn budget(&self, key: K) -> Arc<Budget> {
        self.budgets
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .entry(key.clone())
            .or_insert_with(|| Budget::new(format!("{} {key}", self.name), self.quota, self.window))
            .clone()
    }

    #[must_use]
    pub fn spend(&self) -> Vec<Spend> {
        self.budgets
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .values()
            .map(|b| b.spend())
            .collect()
    }
}

/// A count of open streams, not a rate.
pub struct Cap {
    name: Cow<'static, str>,
    /// (cap, open, whether a reply named the cap)
    state: Mutex<(u32, u32, bool)>,
}

impl Cap {
    #[must_use]
    pub fn new(name: impl Into<Cow<'static, str>>, cap: u32) -> Arc<Cap> {
        Arc::new(Cap {
            name: name.into(),
            state: Mutex::new((cap, 0, false)),
        })
    }

    fn lock(&self) -> MutexGuard<'_, (u32, u32, bool)> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The venue's cap, named by a reply.
    pub fn set_cap(&self, cap: u32) {
        let mut s = self.lock();
        s.0 = cap;
        s.2 = true;
    }

    #[must_use]
    pub fn spend(&self) -> Spend {
        let s = self.lock();
        Spend {
            basis: if s.2 { Basis::Venue } else { Basis::Published },
            ..Spend::cap(self.name.to_string(), s.1, s.0)
        }
    }

    /// The refusal an [`open`](Self::open) would answer now, without taking a place.
    #[must_use]
    pub fn full(&self) -> Option<Full> {
        let s = self.lock();
        (s.1 >= s.0).then(|| Full {
            cap: self.name.to_string(),
            limit: s.0,
        })
    }

    /// One more open, released when the [`Opened`] drops. Owned rather than
    /// borrowed: a stream outlives the call that opened it.
    pub fn open(self: &Arc<Self>) -> Result<Opened, Full> {
        let mut s = self.lock();
        if s.1 >= s.0 {
            return Err(Full {
                cap: self.name.to_string(),
                limit: s.0,
            });
        }
        s.1 += 1;
        Ok(Opened(self.clone()))
    }
}

/// One open stream on a [`Cap`].
pub struct Opened(Arc<Cap>);

impl Drop for Opened {
    fn drop(&mut self) {
        let mut s = self.0.lock();
        s.1 = s.1.saturating_sub(1);
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Full {
    pub cap: String,
    pub limit: u32,
}

impl fmt::Display for Full {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{} {} streams are open, the venue's cap",
            self.limit, self.cap
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::intent::{Exec, Instrument, OrderKind, OrderSource, Side, Tif};
    use rust_decimal::Decimal;
    use std::sync::Mutex;
    use std::time::Duration;

    /// The longest a test waits on one event: a hang guard, never a budget.
    const HANG: Duration = Duration::from_secs(60);

    /// Each call notes when it starts and, for a place, says so on `arrived`
    /// and holds until released.
    #[derive(Default)]
    struct Venue {
        log: Mutex<Vec<&'static str>>,
        arrived: tokio::sync::Notify,
        release: tokio::sync::Notify,
    }

    impl ExecutionOps for Venue {
        fn broker_id(&self) -> &'static str {
            "venue"
        }
        fn capabilities(&self) -> CapabilityMatrix {
            CapabilityMatrix::default()
        }
        fn expected_ref(&self, _: &OrderIntent) -> Option<String> {
            None
        }
        fn place_order(&self, _: &str, _: &OrderIntent) -> Fut<'_, OrderSnapshot> {
            Box::pin(async move {
                self.log.lock().unwrap().push("place");
                self.arrived.notify_one();
                self.release.notified().await;
                Err(BrokerageError::Network("released".into()))
            })
        }
        fn order_status(&self, _: &str, _: &str) -> Fut<'_, OrderSnapshot> {
            Box::pin(async {
                Err(BrokerageError::NotFound(
                    "order O is not on account QUEUE1234567".into(),
                ))
            })
        }
        fn orders_since(
            &self,
            _: &str,
            _: &str,
            _: jiff::Timestamp,
        ) -> Fut<'_, Vec<OrderSnapshot>> {
            Box::pin(async move {
                self.log.lock().unwrap().push("list");
                Ok(vec![OrderSnapshot {
                    order_id: "O".into(),
                    native_id: None,
                    ref_id: None,
                    state: "rejected".into(),
                    cancelable: false,
                    legs: Vec::new(),
                    asked: None,
                    why: Some("account QUEUE1234567 is restricted".into()),
                }])
            })
        }
        fn positions(&self, _: &str, _: &str) -> Fut<'_, Vec<InstrumentPosition>> {
            Box::pin(async { Ok(Vec::new()) })
        }
        fn cancel_order(&self, _: &str, _: &str) -> Fut<'_, ()> {
            Box::pin(async move {
                self.log.lock().unwrap().push("cancel");
                Ok(())
            })
        }
        fn regroup(&self, _: &str, _: &Regroup) -> Fut<'_, Vec<String>> {
            Box::pin(async move {
                self.log.lock().unwrap().push("regroup");
                Ok(vec!["g".into()])
            })
        }
    }

    // A fixture stamped with the real clock: the queue's rules read no clock.
    #[allow(clippy::disallowed_methods)]
    fn intent() -> OrderIntent {
        OrderIntent {
            hedge_ref: None,
            intent_id: taji_types::ids::mint("intent"),
            account: "A".into(),
            source: OrderSource::Human,
            ref_price: Decimal::ONE,
            ref_price_asof: taji_types::clock::now(),
            kind: OrderKind::Order {
                instrument: Instrument::Equity { symbol: "F".into() },
                side: Side::Buy,
                qty: Decimal::ONE,
                entry: Some(Exec::Market),
                exits: vec![],
                tif: Tif::Day,
                session: crate::EquitySession::Regular,
                notional: None,
                effect: None,
                constraints: None,
                chase: None,
            },
        }
    }

    fn queued() -> (Arc<Venue>, Arc<dyn ExecutionOps>) {
        let venue = Arc::new(Venue::default());
        let ops = Arc::new(Queued::new(
            venue.clone() as Arc<dyn ExecutionOps>,
            Arc::new(WriteSlot::new()),
        ));
        (venue, ops)
    }

    /// A place, spawned and held inside the venue.
    async fn placing(
        venue: &Venue,
        ops: &Arc<dyn ExecutionOps>,
    ) -> tokio::task::JoinHandle<Result<OrderSnapshot, BrokerageError>> {
        let place = tokio::spawn({
            let ops = ops.clone();
            async move { ops.place_order("t", &intent()).await }
        });
        venue.arrived.notified().await;
        place
    }

    /// Runs every other ready task to its first await: on this test's
    /// current-thread runtime a spawned write has by then reached the venue or
    /// the slot's queue.
    async fn parked() {
        tokio::task::yield_now().await;
    }

    #[tokio::test]
    async fn writes_on_one_slot_are_one_in_flight() {
        let (venue, ops) = queued();
        let place = placing(&venue, &ops).await;
        let cancel = tokio::spawn({
            let ops = ops.clone();
            async move { ops.cancel_order("t", "O").await }
        });
        parked().await;
        assert_eq!(*venue.log.lock().unwrap(), ["place"], "the cancel waits");
        venue.release.notify_one();
        place.await.unwrap().unwrap_err();
        cancel.await.unwrap().unwrap();
        assert_eq!(*venue.log.lock().unwrap(), ["place", "cancel"]);
    }

    /// Three entries on one login, the first slow, then a cancel: it takes the next turn.
    #[tokio::test]
    async fn audit_1_4_a_cancel_goes_before_entries_still_waiting() {
        let (venue, ops) = queued();
        let first = placing(&venue, &ops).await;
        let mut waiting = Vec::new();
        for _ in 0..2 {
            let ops = ops.clone();
            waiting.push(tokio::spawn(async move {
                ops.place_order("t", &intent()).await
            }));
            parked().await;
        }
        let cancel = tokio::spawn({
            let ops = ops.clone();
            async move { ops.cancel_order("t", "O").await }
        });
        parked().await;

        venue.release.notify_one();
        first.await.unwrap().unwrap_err();
        for place in waiting {
            venue.arrived.notified().await;
            venue.release.notify_one();
            place.await.unwrap().unwrap_err();
        }
        cancel.await.unwrap().unwrap();
        assert_eq!(
            *venue.log.lock().unwrap(),
            ["place", "cancel", "place", "place"]
        );
    }

    #[tokio::test]
    async fn an_error_and_an_orders_refusal_name_an_account_by_its_last_four() {
        let (_, ops) = queued();
        crate::number::know("QUEUE1234567");
        let e = ops.order_status("t", "O").await.unwrap_err();
        assert_eq!(
            e.to_string(),
            "not found: order O is not on account ****4567"
        );
        let listed = (ops.orders_since("t", "A", jiff::Timestamp::UNIX_EPOCH)).await;
        assert_eq!(
            listed.unwrap()[0].why.as_deref(),
            Some("account ****4567 is restricted")
        );
    }

    #[tokio::test]
    async fn a_regroup_forwards_and_waits_on_the_slot() {
        let (venue, ops) = queued();
        let place = placing(&venue, &ops).await;
        let req = Regroup {
            account: "A".into(),
            edit: crate::groups::GroupEdit::Merge { ids: vec![] },
        };
        let regroup = tokio::spawn({
            let ops = ops.clone();
            async move { ops.regroup("t", &req).await }
        });
        parked().await;
        assert_eq!(*venue.log.lock().unwrap(), ["place"], "the regroup waits");
        venue.release.notify_one();
        place.await.unwrap().unwrap_err();
        assert_eq!(regroup.await.unwrap().unwrap(), ["g"]);
        assert_eq!(*venue.log.lock().unwrap(), ["place", "regroup"]);
    }

    #[tokio::test]
    async fn reads_pass_the_slot() {
        let (venue, ops) = queued();
        let place = placing(&venue, &ops).await;
        let listed = tokio::time::timeout(
            HANG,
            ops.orders_since("t", "A", jiff::Timestamp::UNIX_EPOCH),
        )
        .await;
        assert!(listed.is_ok(), "a read waited on a write");
        venue.release.notify_one();
        place.await.unwrap().unwrap_err();
    }

    fn read(b: &Arc<Budget>) -> Result<Admitted, Held> {
        admit(Kind::Read, vec![Charge::one(b)])
    }

    fn write(b: &Arc<Budget>) -> Result<Admitted, Held> {
        admit(Kind::Write, vec![Charge::one(b)])
    }

    #[tokio::test(start_paused = true)]
    async fn a_read_over_budget_is_refused_naming_the_release() {
        let b = Budget::new("quotes", 2, Duration::from_secs(60));
        let t0 = Instant::now();
        read(&b).unwrap();
        tokio::time::sleep(Duration::from_secs(10)).await;
        read(&b).unwrap();
        let held = read(&b).err().expect("the third read is over budget");
        assert_eq!(held.budget, "quotes");
        assert_eq!(held.until, t0 + Duration::from_secs(60));
        let e = BrokerageError::from(held.clone());
        assert!(
            matches!(
                e,
                BrokerageError::RateLimited {
                    retry_after_ms: 50_000
                }
            ),
            "{e:?}"
        );
        assert!(held.to_string().contains("quotes"), "{held}");
        tokio::time::sleep(Duration::from_secs(50)).await;
        read(&b).expect("the oldest charge aged out");
    }

    #[tokio::test(start_paused = true)]
    async fn a_write_on_an_empty_budget_is_admitted_into_debt() {
        let b = Budget::new("orders", 1, Duration::from_secs(60));
        read(&b).unwrap();
        write(&b).expect("a write is never refused by a budget");
        let spend = b.spend();
        assert_eq!((spend.used, spend.debt), (2, 1));
    }

    #[tokio::test(start_paused = true)]
    async fn a_read_while_in_debt_is_refused() {
        let b = Budget::new("orders", 1, Duration::from_secs(60));
        write(&b).unwrap();
        tokio::time::sleep(Duration::from_secs(10)).await;
        write(&b).unwrap();
        let t1 = Instant::now();
        let held = read(&b).err().expect("in debt");
        assert_eq!(
            held.until,
            t1 + Duration::from_secs(60),
            "both must age out"
        );
        tokio::time::sleep(Duration::from_secs(50)).await;
        assert!(read(&b).is_err(), "still in debt after the first ages out");
        tokio::time::sleep(Duration::from_secs(10)).await;
        read(&b).unwrap();
    }

    #[tokio::test(start_paused = true)]
    async fn a_write_during_a_hold_is_refused() {
        let b = Budget::new("orderexecution", 100, Duration::from_secs(60));
        let until = Instant::now() + Duration::from_secs(30);
        b.hold(until);
        b.hold(until - Duration::from_secs(20));
        let held = write(&b).err().expect("held");
        assert_eq!(held.until, until, "a hold only extends");
        assert_eq!(b.spend().used, 0, "a refused write is not charged");
        tokio::time::sleep(Duration::from_secs(30)).await;
        write(&b).unwrap();
    }

    #[tokio::test(start_paused = true)]
    async fn a_charge_against_two_budgets_is_all_or_nothing() {
        let wide = Budget::new("barcharts", 5, Duration::from_secs(300));
        let spent = Budget::new("bar-credits", 1, Duration::from_secs(60));
        read(&spent).unwrap();
        let held = admit(Kind::Read, vec![Charge::one(&wide), Charge::one(&spent)])
            .err()
            .expect("one budget is short");
        assert_eq!(held.budget, "bar-credits");
        assert_eq!(wide.spend().used, 0, "the other budget is not charged");
        tokio::time::sleep(Duration::from_secs(60)).await;
        admit(Kind::Read, vec![Charge::one(&wide), Charge::one(&spent)]).unwrap();
        assert_eq!((wide.spend().used, spent.spend().used), (1, 1));
    }

    #[tokio::test(start_paused = true)]
    async fn a_cost_draws_more_than_one() {
        let b = Budget::new("bar-credits", 10, Duration::from_secs(60));
        let cost = |cost| {
            admit(
                Kind::Read,
                vec![Charge {
                    budget: b.clone(),
                    cost,
                }],
            )
        };
        cost(7).unwrap();
        assert!(cost(4).is_err());
        cost(3).unwrap();
        assert_eq!(b.spend().used, 10);
    }

    #[tokio::test(start_paused = true)]
    async fn a_failed_only_budget_charges_on_settle_failed() {
        let b = Budget::new("penalties", 1, Duration::from_secs(60)).failed_only();
        read(&b).unwrap().settle(false);
        read(&b).unwrap();
        assert_eq!(
            b.spend().used,
            0,
            "a success and an unsettled read charge nothing"
        );
        read(&b).unwrap().settle(true);
        assert_eq!(b.spend().used, 1);
        assert_eq!(read(&b).err().map(|h| h.budget), Some("penalties".into()));
    }

    #[tokio::test(start_paused = true)]
    async fn an_observation_outranks_the_local_estimate_until_reset() {
        let b = Budget::new("quotes", 100, Duration::from_secs(300));
        b.observe(1, Duration::from_secs(30));
        let reset = Instant::now() + Duration::from_secs(30);
        read(&b).unwrap();
        let held = read(&b).err().expect("the venue said one left");
        assert_eq!(held.until, reset);
        tokio::time::sleep(Duration::from_secs(30)).await;
        read(&b).expect("an expired observation never blocks");
    }

    #[tokio::test(start_paused = true)]
    async fn set_quota_widens_at_runtime() {
        let b = Budget::new("symbols", 1, Duration::from_secs(60));
        read(&b).unwrap();
        assert!(read(&b).is_err());
        b.set_quota(3, Duration::from_secs(60));
        read(&b).unwrap();
        read(&b).unwrap();
        assert!(read(&b).is_err());
        assert_eq!(b.spend().quota, Some(3));
    }

    #[tokio::test(start_paused = true)]
    async fn a_family_keeps_one_budget_per_key() {
        let f = Family::new("options", 1, Duration::from_secs(60));
        assert!(Arc::ptr_eq(&f.budget("strikes"), &f.budget("strikes")));
        read(&f.budget("strikes")).unwrap();
        assert!(read(&f.budget("strikes")).is_err());
        read(&f.budget("expirations")).expect("another key has its own budget");
        assert_eq!(f.spend().len(), 2);
        assert_eq!(f.budget("strikes").spend().name, "options strikes");
    }

    #[tokio::test(start_paused = true)]
    async fn a_spend_names_its_kind_and_basis() {
        let seeded = Budget::new("data", 2, Duration::from_secs(60));
        assert_eq!(seeded.spend().kind, LimitKind::Rate);
        assert_eq!(seeded.spend().basis, Basis::Published);
        seeded.observe(5, Duration::from_secs(30));
        assert_eq!(seeded.spend().basis, Basis::Venue);
        tokio::time::sleep(Duration::from_secs(30)).await;
        assert_eq!(
            seeded.spend().basis,
            Basis::Published,
            "the reply's reset passed"
        );
        let open = Budget::unlimited("stocks");
        assert_eq!(open.spend().basis, Basis::Unbounded);
        open.set_quota(5, Duration::from_secs(60));
        assert_eq!(open.spend().basis, Basis::Learned);
        let failed = Budget::new("logins", 5, Duration::from_secs(60)).failed_only();
        assert_eq!(failed.spend().basis, Basis::FailedOnly);
    }

    #[tokio::test(start_paused = true)]
    async fn frees_is_when_one_more_is_admitted() {
        let b = Budget::new("data", 2, Duration::from_secs(60));
        let t0 = Instant::now();
        read(&b).unwrap();
        assert_eq!(b.spend().frees, None, "one is free now");
        tokio::time::sleep(Duration::from_secs(10)).await;
        read(&b).unwrap();
        assert_eq!(b.spend().frees, Some(t0 + Duration::from_secs(60)));
        let until = Instant::now() + Duration::from_secs(90);
        b.hold(until);
        assert_eq!(b.spend().frees, Some(until), "a hold outlasts the window");
        let open = Budget::unlimited("market");
        read(&open).unwrap();
        assert_eq!(open.spend().frees, None, "nothing bounds it");
    }

    #[tokio::test(start_paused = true)]
    async fn clears_is_when_the_last_charge_ages_out() {
        let b = Budget::new("data", 5, Duration::from_secs(60));
        assert_eq!(b.spend().clears, None, "nothing used");
        read(&b).unwrap();
        tokio::time::sleep(Duration::from_secs(10)).await;
        read(&b).unwrap();
        let last = Instant::now();
        assert_eq!(b.spend().clears, Some(last + Duration::from_secs(60)));
        tokio::time::sleep(Duration::from_secs(60)).await;
        assert_eq!((b.spend().used, b.spend().clears), (0, None));
    }

    #[test]
    fn as_scope_names_the_report_and_its_draws() {
        let spend = Budget::new("alpaca-data", 200, Duration::from_secs(60))
            .spend()
            .as_scope("data", &["bars", "quotes"]);
        assert_eq!(
            (spend.name.as_str(), spend.draws),
            ("data", &["bars", "quotes"][..])
        );
    }

    #[test]
    fn a_cap_spends_its_open_count() {
        let cap = Cap::new("marketdepth", 10);
        let _one = cap.open().unwrap();
        let spend = cap.spend();
        assert_eq!(
            (spend.kind, spend.used, spend.quota, spend.basis),
            (LimitKind::Cap, 1, Some(10), Basis::Published)
        );
        assert_eq!(
            (spend.window, spend.frees, spend.clears),
            (Duration::ZERO, None, None)
        );
        cap.set_cap(5);
        assert_eq!(
            (cap.spend().quota, cap.spend().basis),
            (Some(5), Basis::Venue)
        );
    }

    #[test]
    fn a_symbol_count_has_a_quota_only_where_one_is_known() {
        let open = Spend::symbols(12, None).as_scope("stream", &["quotes"]);
        assert_eq!(
            (open.name.as_str(), open.kind.word(), open.used, open.quota),
            ("stream", "symbols", 12, None)
        );
        assert_eq!(
            (open.basis, open.window, open.frees, open.clears),
            (Basis::Unbounded, Duration::ZERO, None, None)
        );
        let basic = Spend::symbols(3, Some(30));
        assert_eq!((basic.quota, basic.basis), (Some(30), Basis::Published));
    }

    #[test]
    fn a_cap_refuses_when_full_and_frees_on_drop() {
        let cap = Cap::new("marketdepth", 2);
        let one = cap.open().unwrap();
        let _two = cap.open().unwrap();
        assert_eq!(
            cap.open().err(),
            Some(Full {
                cap: "marketdepth".into(),
                limit: 2
            })
        );
        assert_eq!(cap.full().map(|full| full.limit), Some(2));
        drop(one);
        assert!(cap.full().is_none());
        let _three = cap.open().expect("a drop frees one");
        cap.set_cap(3);
        let _four = cap.open().expect("set_cap widens");
        assert!(cap.open().is_err());
    }
}
