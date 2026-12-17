//! The strategy door, and the order core's names a strategy's caller
//! needs: `taji` declares no `stadium` (`tests/dependency_audit.rs`), so it
//! names them here.
//!
//! [`TradingRoot::door`] over a row the caller verified ([`Armed`]) is the
//! one way a seat sends: `decide`, `place`, `cancel`, `reprice` and `policy`
//! take the order path every order takes, from the account's actor on. The
//! door adds what the row binds and the actor does not hold: a place names a
//! decision journaled first, stays inside the row's declared orders and its
//! side; a held row cancels and reprices nothing, and no strategy cancels
//! a protected entry that filled. The door also holds and releases its row
//! as its own source (`Holder::Source`), never lifting another holder's
//! hold. The kernel's strategy lanes alone reach the door; no route does.
//!
//! It is also the row's reads: `facts` and `feed`, its own orders and fills;
//! `sight`, the venue's positions; `bars`, read only where the row declares
//! them. Other owners' claims and positions nobody owns are read only on the
//! underlyings the row lists.

use std::collections::btree_map::Entry;
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::sync::Arc;

use rust_decimal::Decimal;
use stadium::event::EventKind;
use stadium::journal::Journal;
use stadium::projection::instrument_underlying_key;
use taji_brokerage::intent::{OrderKind, OrderSource, OrderWord};
use taji_brokerage::order::Leg;
use taji_brokerage::{
    Bar, DataProduct, InstrumentClass, Policy, Position, ReadError, StreamAsk, Subject, Update,
};
use taji_types::Timeframe;
use uuid::Uuid;

pub use crate::owner::Mark;
pub use stadium::actor::{CancelOutcome, ReplaceOutcome};
pub use stadium::discrepancy::DiscrepancyPolicy;
pub use stadium::gate::SourceConfig;
pub use stadium::halt::Holder;

use crate::config::{Arm, Env};
use crate::error::{TradingError, core};
use crate::hub::history::{History, HistoryAsk, HistoryError};
use crate::hub::{Feed, Hub};
use crate::owner::OwnerFeed;
use crate::read_model::{Facts, lists};
use crate::{Held, Placed, SeatOrder, TradingRoot, Unwritten};

/// A row its caller verified and put in force: who sends, on which account,
/// inside what.
#[derive(Debug, Clone)]
pub struct Armed {
    /// `<desk>/<plugin>/<name>`; its source key is `seat:<seat>`.
    pub seat: String,
    pub account: String,
    /// The side the row was armed on.
    pub side: Side,
    pub orders: Declared,
    pub gate: SourceConfig,
    pub reads: Vec<DataProduct>,
}

/// What a row may place: its plugin's `[orders]`, or less, fixed at arm.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Declared {
    pub classes: BTreeSet<InstrumentClass>,
    pub kinds: BTreeSet<OrderWord>,
    /// May it reprice.
    pub reprice: bool,
}

/// Which side of the paper/live line an account is on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Paper,
    Sim,
    Live,
}

impl Side {
    /// The side of an account on `arm`.
    #[must_use]
    pub const fn of(arm: Arm) -> Self {
        match arm {
            Arm::Sim => Side::Sim,
            Arm::Venue {
                env: Env::Paper, ..
            } => Side::Paper,
            Arm::Venue { env: Env::Live, .. } => Side::Live,
        }
    }
}

/// Why the door refused a send ([`TradingError::Door`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DoorWord {
    /// No decision of the row's names the intent.
    Undecided,
    /// The order's class or kind, or a reprice, is outside the row's orders.
    Undeclared,
    /// The account's arm in force is not the row's side.
    Side,
    /// The row is held.
    Held,
    /// A protected entry that filled: its exits stand.
    Protective,
    /// A decision id already journaled with other intents.
    Decision,
    /// A read of a product the row does not declare: the wire's 403.
    NotGranted,
}

impl DoorWord {
    /// Its wire word.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            DoorWord::Undecided => "undecided",
            DoorWord::Undeclared => "undeclared",
            DoorWord::Side => "side",
            DoorWord::Held => "held",
            DoorWord::Protective => "protective",
            DoorWord::Decision => "decision",
            DoorWord::NotGranted => "not_granted",
        }
    }
}

/// On each account, each seat's decisions by id: the intents each names and
/// its stamp, read from the account's journal once per root.
#[derive(Default)]
pub(crate) struct Decisions(tokio::sync::Mutex<BTreeMap<String, Decided>>);

/// `(seat, decision id)` to the intents it names and its stamp.
type Decided = BTreeMap<(String, String), (BTreeSet<Uuid>, jiff::Timestamp)>;

/// A pass begun this recently answers a [`Door::sight`].
pub const SIGHT_REUSE: jiff::SignedDuration = jiff::SignedDuration::from_secs(10);

/// Each account's sight, one at a time: a waiter reads the pass the one
/// before it ran.
#[derive(Default)]
pub(crate) struct Sights(std::sync::Mutex<BTreeMap<String, Arc<tokio::sync::Mutex<()>>>>);

/// What [`Door::sight`] answers: the venue's positions on the row's listed
/// underlyings, as the pass begun at `listed_at` listed them.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct Sight {
    pub listed_at: jiff::Timestamp,
    pub positions: Vec<Position>,
}

/// A row's [`Door::bars`]: `symbol`'s bars at `timeframe`, warmed from the
/// store from `from` (UTC seconds) when it names one.
#[derive(Debug, Clone, PartialEq)]
pub struct BarsAsk {
    pub symbol: Subject,
    pub timeframe: Timeframe,
    pub from: Option<i64>,
}

/// One line of [`Bars`]; `bars` counts the lines from 1.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
#[serde(untagged)]
pub enum BarsLine {
    /// A stored or a streamed bar; `lag_ms` past its window's end, read at
    /// the hub's clock.
    Bar {
        bars: u64,
        bar: Bar,
        forming: bool,
        lag_ms: i64,
    },
    State {
        bars: u64,
        state: BarsState,
        why: String,
    },
}

/// Why [`Bars`] stopped serving a part: refused (a span the store lacks is
/// `missing`), or its stream lapsed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum BarsState {
    Refused,
    Lapsed,
}

/// [`Door::bars`]: the store's bars from the ask's `from` as of its instant,
/// then the live stream's after the last of them, which no plugin's process
/// feeds. Where the store lacks a span, the bars before it, then a `missing`
/// line: a store is fetched through some past instant, so its newest span is
/// lacked at almost every read. It buys nothing.
pub struct Bars {
    hub: Arc<Hub>,
    /// The timeframe's width in seconds.
    width: i64,
    stored: Option<History>,
    /// The stored read, until a page of it is read or it is asked again over
    /// the part held.
    ask: Option<HistoryAsk>,
    /// Where the store's first lack starts, once the part before it is read
    /// and a bar could have closed in it.
    lacks: Option<i64>,
    live: Option<Result<Feed, String>>,
    ready: VecDeque<BarsLine>,
    /// The newest stored bar's open: a streamed bar at or before it was read.
    last: i64,
    n: u64,
}

impl Bars {
    /// The next line; `None` once the stream ended.
    pub async fn next(&mut self) -> Option<BarsLine> {
        loop {
            if let Some(line) = self.ready.pop_front() {
                return Some(line);
            }
            if let Some(stored) = self.stored.as_mut() {
                match stored.next().await {
                    Some(Ok(read)) => {
                        self.ask = None;
                        let rows = (read.part.rows.batch())
                            .map(taji_brokerage::read::ohlcv)
                            .unwrap_or_default();
                        for bar in rows {
                            // Its window runs into what is lacked: what was
                            // stored of it is not the whole bar.
                            if self
                                .lacks
                                .is_some_and(|lacks| bar.time + self.width > lacks)
                            {
                                continue;
                            }
                            self.last = self.last.max(bar.time);
                            let line = self.bar(bar.into(), false);
                            self.ready.push_back(line);
                        }
                    }
                    Some(Err(refused)) => {
                        if let Some(ask) = self.ask.take()
                            && let Some(to) = held_to(&refused, &ask)
                        {
                            self.lacks = (to < ask.at).then_some(to);
                            let to = Some(to);
                            self.stored = Some(self.hub.history(HistoryAsk { to, ..ask }));
                            continue;
                        }
                        self.lacks = None;
                        let line = self.state(BarsState::Refused, unread(refused));
                        self.ready.push_back(line);
                    }
                    None => {
                        self.stored = None;
                        if self.lacks.take().is_some() {
                            return Some(self.state(BarsState::Refused, MISSING.into()));
                        }
                    }
                }
                continue;
            }
            let got = match self.live.as_mut()? {
                Ok(feed) => feed.recv().await,
                Err(why) => {
                    let why = std::mem::take(why);
                    self.live = None;
                    return Some(self.state(BarsState::Refused, why));
                }
            };
            let line = match got {
                None => {
                    self.live = None;
                    return None;
                }
                Some(Update::Closed { bar, .. }) if bar.t > self.last => self.bar(bar, false),
                Some(Update::Forming { bar, .. }) if bar.t > self.last => self.bar(bar, true),
                Some(Update::Lapsed { reason, .. }) => self.state(BarsState::Lapsed, reason),
                Some(Update::Refused(missing)) => self.state(
                    BarsState::Refused,
                    crate::hub::reason(&missing.error).into(),
                ),
                Some(_) => continue,
            };
            return Some(line);
        }
    }

    fn bar(&mut self, bar: Bar, forming: bool) -> BarsLine {
        self.n += 1;
        let late = self.hub.wall() - (bar.t + self.width);
        BarsLine::Bar {
            bars: self.n,
            bar,
            forming,
            lag_ms: late.max(0).saturating_mul(1_000),
        }
    }

    fn state(&mut self, state: BarsState, why: String) -> BarsLine {
        self.n += 1;
        BarsLine::State {
            bars: self.n,
            state,
            why,
        }
    }
}

/// A span the store lacks, in a line's words.
const MISSING: &str = "missing";

/// Where the first span `refused` names as lacked starts, if the store holds
/// any of `ask` before it.
fn held_to(refused: &HistoryError, ask: &HistoryAsk) -> Option<i64> {
    let HistoryError::Missing(missing) = refused else {
        return None;
    };
    let ReadError::FetchFirst { gaps, .. } = &missing.error else {
        return None;
    };
    let first = gaps.iter().map(|gap| gap.from).min()?;
    ask.from.is_some_and(|from| from < first).then_some(first)
}

/// A stored read's refusal in a line's words.
fn unread(refused: HistoryError) -> String {
    match refused {
        HistoryError::Missing(_) => MISSING.into(),
        HistoryError::Read(error) => crate::hub::reason(&error).into(),
        HistoryError::Moving { datasets, .. } => format!("moving: {}", datasets.join(", ")),
        HistoryError::Unstamped { reason } => reason,
    }
}

/// One row's sends and reads ([`TradingRoot::door`]).
pub struct Door<'a> {
    root: &'a Arc<TradingRoot>,
    row: &'a Armed,
}

impl TradingRoot {
    /// The door `row` sends through. Its caller verified `row` and put it in
    /// force; the door trusts the row and binds every send to it.
    #[must_use]
    pub fn door<'a>(self: &'a Arc<Self>, row: &'a Armed) -> Door<'a> {
        Door { root: self, row }
    }
}

impl Door<'_> {
    /// Journal decision `id` naming `intents`, at the root's clock, before
    /// any of them is placed: `detail` is journaled as `{intents, detail}`.
    /// The same id again answers its first stamp and journals nothing.
    ///
    /// # Errors
    /// `Door` `decision` for an id journaled with other intents; else
    /// `journal_decision`'s.
    pub async fn decide(
        &self,
        id: &str,
        intents: &[Uuid],
        decision: &str,
        detail: serde_json::Value,
    ) -> Result<jiff::Timestamp, TradingError> {
        let named: BTreeSet<Uuid> = intents.iter().copied().collect();
        let mut index = self.root.decisions().0.lock().await;
        let decided = self.decided(&mut index).await?;
        let key = (self.row.seat.clone(), id.to_string());
        if let Some((filed, at)) = decided.get(&key) {
            return if *filed == named {
                Ok(*at)
            } else {
                Err(refused(
                    DoorWord::Decision,
                    format!("decision {id} names other intents"),
                ))
            };
        }
        let at = self.root.now();
        let detail = serde_json::json!({"intents": intents, "detail": detail});
        (self.root)
            .journal_decision(
                &self.row.seat,
                &self.row.account,
                at,
                id.into(),
                decision.into(),
                detail,
            )
            .await?;
        decided.insert(key, (named, at));
        Ok(at)
    }

    /// Place `kind` under `intent` as the row's seat on its account. A
    /// re-sent `intent` is answered by the actor's replay guard, across a
    /// root rebuild too.
    ///
    /// # Errors
    /// `Door` `side`, `undecided` or `undeclared`, nothing sent; else
    /// `place_seat`'s.
    pub async fn place(
        &self,
        decision: &str,
        intent: Uuid,
        kind: OrderKind,
    ) -> Result<Placed, TradingError> {
        let row = self.row;
        let side = self.root.arm(&row.account).map(Side::of);
        if side != Some(row.side) {
            return Err(refused(
                DoorWord::Side,
                format!(
                    "{} was armed {:?}; {} is {side:?}",
                    row.seat, row.side, row.account
                ),
            ));
        }
        let named = {
            let mut index = self.root.decisions().0.lock().await;
            let decided = self.decided(&mut index).await?;
            (decided.get(&(row.seat.clone(), decision.to_string())))
                .is_some_and(|(intents, _)| intents.contains(&intent))
        };
        if !named {
            return Err(refused(
                DoorWord::Undecided,
                format!("no decision {decision} of {} names {intent}", row.seat),
            ));
        }
        let (class, word) = (kind.class(), kind.word());
        if !(row.orders.classes.contains(&class) && row.orders.kinds.contains(&word)) {
            return Err(refused(
                DoorWord::Undeclared,
                format!("{} declares no {class:?} {word:?} order", row.seat),
            ));
        }
        let order = SeatOrder {
            account: row.account.clone(),
            kind,
        };
        self.root.place_seat(&row.seat, intent, order).await
    }

    /// Cancel the row's own `intent`.
    ///
    /// # Errors
    /// `Door` `held` or `protective`, nothing asked; else `cancel_seat`'s.
    pub async fn cancel(&self, intent: Uuid) -> Result<CancelOutcome, TradingError> {
        self.unheld()?;
        let events = (self.root.journal())
            .events_since(&self.row.account, None)
            .await
            .map_err(core)?;
        let source = OrderSource::Seat(self.row.seat.clone());
        let own = events.iter().any(|e| {
            matches!(&e.kind, EventKind::IntentReceived { intent: i } if i.intent_id == intent && i.source == source)
        });
        let ended = (events.iter()).any(
            |e| matches!(&e.kind, EventKind::OrderTerminated { intent_id, .. } if *intent_id == intent),
        );
        if own && !ended && stadium::event::entry_filled(events.iter().map(|e| &e.kind), intent) {
            return Err(refused(
                DoorWord::Protective,
                format!("{intent}'s entry filled and its exits stand: place a close"),
            ));
        }
        (self.root)
            .cancel_seat(&self.row.seat, &self.row.account, intent, REASON)
            .await
    }

    /// Reprice the row's own `intent`: its entry, or `at` a tranche's leg.
    ///
    /// # Errors
    /// `Door` `undeclared` or `held`, nothing asked; else `replace_seat`'s.
    pub async fn reprice(
        &self,
        intent: Uuid,
        at: Option<(usize, Leg)>,
        price: Decimal,
    ) -> Result<ReplaceOutcome, TradingError> {
        if !self.row.orders.reprice {
            return Err(refused(
                DoorWord::Undeclared,
                format!("{} never reprices", self.row.seat),
            ));
        }
        self.unheld()?;
        (self.root)
            .replace_seat(&self.row.seat, &self.row.account, intent, at, price, REASON)
            .await
    }

    /// Hold the row as its own source ([`Holder::Source`]): its new orders
    /// are refused from now and its unfilled entries cancelled, as any hold
    /// of it does. A hold another holder made is not touched.
    ///
    /// # Errors
    /// [`Unwritten`] when `holds.json` was not written: the hold stands.
    pub async fn hold(&self, reason: &str) -> Result<Held, Unwritten> {
        self.root.hold(&self.row.seat, Holder::Source, reason).await
    }

    /// Lift the row's own source hold and no other holder's; `false` where
    /// it held none.
    pub async fn release(&self) -> bool {
        self.root.release(&self.row.seat, Holder::Source).await
    }

    /// Journal the row's discrepancy table on its account.
    ///
    /// # Errors
    /// `declare_policy`'s.
    pub async fn policy(&self, policy: DiscrepancyPolicy) -> Result<(), TradingError> {
        (self.root)
            .declare_policy(&self.row.seat, &self.row.account, policy)
            .await
    }

    /// What the row stands on in its account ([`crate::ReadModel::facts`]
    /// over its gate row): `through` is where its [`Self::feed`] resumes.
    ///
    /// # Errors
    /// The journal's read.
    pub async fn facts(&self) -> Result<Facts, TradingError> {
        let source = OrderSource::Seat(self.row.seat.clone());
        (self.root.read_model())
            .facts(&self.row.account, &source, &self.row.gate)
            .await
            .map_err(core)
    }

    /// The row's own facts after `after` (`None`: from the stream's start),
    /// then each as it is journaled ([`TradingRoot::owner_feed`]).
    ///
    /// # Errors
    /// `owner_feed`'s: `FeedPastEnd`, and `FeedMoved` for a mark whose row
    /// is not the one it names, a bare ordinal's included.
    pub async fn feed(&self, after: Option<Mark>) -> Result<OwnerFeed, TradingError> {
        let source = OrderSource::Seat(self.row.seat.clone());
        (self.root)
            .owner_feed(&source, &self.row.account, after.unwrap_or(Mark::START))
            .await
    }

    /// The venue's positions on the row's listed underlyings: from the
    /// account's last pass when it began within [`SIGHT_REUSE`], else from
    /// one pass run now, which every sight waiting on the account reads.
    ///
    /// # Errors
    /// `Core` when no pass listed the venue ([`TradingRoot::sighted`]).
    pub async fn sight(&self) -> Result<Sight, TradingError> {
        let (root, account) = (self.root, &self.row.account);
        let one = {
            let mut sights = root.sights().0.lock().expect("sights lock");
            sights.entry(account.clone()).or_default().clone()
        };
        let _one = one.lock().await;
        let read = root.read_model();
        let fresh =
            (read.listed_at(account)).is_some_and(|at| root.now().duration_since(at) < SIGHT_REUSE);
        if !fresh {
            root.sighted(account).await.map_err(TradingError::Core)?;
        }
        let (listed_at, listed) = (read.listing(account))
            .ok_or_else(|| TradingError::Core(format!("no pass listed {account}")))?;
        let positions = (listed.into_iter())
            .filter(|p| {
                lists(
                    &self.row.gate,
                    account,
                    &instrument_underlying_key(&p.instrument),
                )
            })
            .collect();
        Ok(Sight {
            listed_at,
            positions,
        })
    }

    /// `ask`'s bars, where the row declares bars: nothing else is read,
    /// subscribed or bought.
    ///
    /// # Errors
    /// `Door` `not_granted` for a row whose `reads` names no bars.
    pub fn bars(&self, ask: BarsAsk) -> Result<Bars, TradingError> {
        if !self.row.reads.contains(&DataProduct::Bars) {
            return Err(refused(
                DoorWord::NotGranted,
                format!("{} declares no bars read", self.row.seat),
            ));
        }
        let hub = self.root.hub().clone();
        let at = hub.wall();
        let warm = ask.from.map(|from| HistoryAsk {
            product: DataProduct::Bars,
            symbols: vec![ask.symbol.clone()],
            at,
            from: Some(from),
            to: None,
            timeframe: Some(ask.timeframe),
            adjustment: None,
            session: None,
            words: BTreeMap::new(),
            provider: None,
            limit: None,
            acts: true,
        });
        let live = StreamAsk {
            product: DataProduct::Bars,
            symbols: vec![ask.symbol],
            timeframe: Some(ask.timeframe),
            since_utc: None,
            session: None,
            words: BTreeMap::new(),
        };
        // A strategy decides orders on these bars: no plugin's process feeds them.
        let acts = Policy {
            acts: true,
            ..Policy::default()
        };
        let live = (hub.stream(&live, &acts)).map_err(|e| crate::hub::reason(&e).into());
        Ok(Bars {
            width: ask.timeframe.seconds(),
            stored: warm.clone().map(|ask| hub.history(ask)),
            hub,
            ask: warm,
            lacks: None,
            live: Some(live),
            ready: VecDeque::new(),
            last: i64::MIN,
            n: 0,
        })
    }

    /// `held` while any holder holds the row: the actor checks no hold on a
    /// cancel, and a held row's program keeps running.
    fn unheld(&self) -> Result<(), TradingError> {
        let held = self.root.held(&self.row.seat);
        if held.is_empty() {
            return Ok(());
        }
        let why: Vec<String> = (held.into_iter())
            .map(|(holder, reason)| format!("{holder:?}: {reason}"))
            .collect();
        Err(refused(
            DoorWord::Held,
            format!("{} is held ({})", self.row.seat, why.join("; ")),
        ))
    }

    /// The row's account's decisions, read from its journal on first use.
    async fn decided<'m>(
        &self,
        index: &'m mut BTreeMap<String, Decided>,
    ) -> Result<&'m mut Decided, TradingError> {
        let vacant = match index.entry(self.row.account.clone()) {
            Entry::Occupied(read) => return Ok(read.into_mut()),
            Entry::Vacant(vacant) => vacant,
        };
        let events = (self.root.journal())
            .events_since(&self.row.account, None)
            .await
            .map_err(core)?;
        let mut decided = Decided::new();
        for e in events {
            if let EventKind::SeatDecision {
                source: OrderSource::Seat(seat),
                decision_id,
                detail,
                ..
            } = e.kind
            {
                let intents = (detail.get("intents").cloned())
                    .and_then(|v| serde_json::from_value(v).ok())
                    .unwrap_or_default();
                // The journal keeps a repeated id's first row.
                (decided.entry((seat, decision_id))).or_insert((intents, e.ts));
            }
        }
        Ok(vacant.insert(decided))
    }
}

/// The reason a door's cancel or reprice journals.
const REASON: &str = "strategy";

fn refused(word: DoorWord, detail: String) -> TradingError {
    TradingError::Door { word, detail }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::sync::Arc;

    use stadium::actor::SubmitOutcome;
    use taji_brokerage::intent::{Exec, Side as Way};

    use super::*;
    use crate::config::{Carry, TradingConfig};
    use crate::hub::Hub;
    use crate::journal::NotifyingJournal;
    use crate::root::tests::{
        ACCOUNT, breakout, breakout_root_over, resting, rows_root, sim_config, until_filled,
    };

    const SEAT: &str = "desk/breakout";

    /// [`breakout`]'s row armed on the sim: equity limits, repricing.
    fn armed() -> Armed {
        Armed {
            seat: SEAT.into(),
            account: ACCOUNT.into(),
            side: Side::Sim,
            orders: Declared {
                classes: [InstrumentClass::Equity].into(),
                kinds: [OrderWord::Limit].into(),
                reprice: true,
            },
            gate: breakout().gate,
            reads: Vec::new(),
        }
    }

    /// The door's word on `result`, if it refused.
    fn word<T>(result: &Result<T, TradingError>) -> Option<DoorWord> {
        match result {
            Err(TradingError::Door { word, .. }) => Some(*word),
            _ => None,
        }
    }

    /// The kinds of [`ACCOUNT`]'s rows naming `id`.
    async fn rows_naming(root: &TradingRoot, id: Uuid) -> Vec<&'static str> {
        (root.journal().events_since(ACCOUNT, None).await.unwrap())
            .iter()
            .filter(|e| format!("{:?}", e.kind).contains(&id.to_string()))
            .map(|e| e.kind.discriminant())
            .collect()
    }

    /// One AMD bought at a 100 limit, quoted 99 to 100: stamped at 100.
    fn amd(root: &TradingRoot) -> OrderKind {
        resting(root, "AMD", Way::Buy).kind
    }

    /// The door's resting AMD buy under a new id, decided and placed, folded.
    async fn rests(root: &Arc<TradingRoot>, row: &Armed) -> Uuid {
        rests_on(root, row, "AMD").await
    }

    /// The door's resting buy of one `symbol` at 100 under a new id, decided
    /// and placed, folded.
    async fn rests_on(root: &Arc<TradingRoot>, row: &Armed, symbol: &str) -> Uuid {
        let id = taji_types::ids::mint("intent");
        let door = root.door(row);
        let decision = id.to_string();
        (door.decide(&decision, &[id], "rest", serde_json::json!({})))
            .await
            .expect("decided");
        let kind = resting(root, symbol, Way::Buy).kind;
        let placed = door.place(&decision, id, kind).await.expect("placed");
        assert_eq!(placed.outcome, SubmitOutcome::Accepted { intent_id: id });
        let end = std::time::Instant::now() + taji_types::testing::HANG;
        while root.read_model().order(ACCOUNT, id).is_none() {
            assert!(std::time::Instant::now() < end, "never folded");
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        id
    }

    /// The door's send takes the order path: its decision is journaled with
    /// the intents it names, its place is the seat's own and gated by its
    /// row, and the gate's refusal is journaled as any order's.
    #[tokio::test]
    async fn a_strategy_send_is_gated_and_journaled_as_any_order() {
        let dir = tempfile::tempdir().unwrap();
        let root = rows_root(dir.path(), vec![breakout()]).await;
        let row = armed();
        let door = root.door(&row);
        let (one, many) = (
            taji_types::ids::mint("intent"),
            taji_types::ids::mint("intent"),
        );
        door.decide(
            "buy",
            &[one, many],
            "buy",
            serde_json::json!({"why": "open"}),
        )
        .await
        .expect("decided");
        let detail = (root.journal().events_since(ACCOUNT, None).await.unwrap())
            .into_iter()
            .find_map(|e| match e.kind {
                EventKind::SeatDecision {
                    source,
                    decision_id,
                    detail,
                    ..
                } if decision_id == "buy" => Some((source, detail)),
                _ => None,
            });
        assert_eq!(
            detail,
            Some((
                OrderSource::Seat(SEAT.into()),
                serde_json::json!({"intents": [one, many], "detail": {"why": "open"}})
            ))
        );
        let placed = door.place("buy", one, amd(&root)).await.expect("placed");
        assert_eq!(placed.outcome, SubmitOutcome::Accepted { intent_id: one });
        let source = (root.journal().events_since(ACCOUNT, None).await.unwrap())
            .into_iter()
            .find_map(|e| match e.kind {
                EventKind::IntentReceived { intent } if intent.intent_id == one => {
                    Some(intent.source)
                }
                _ => None,
            });
        assert_eq!(source, Some(OrderSource::Seat(SEAT.into())));
        let mut over = amd(&root);
        if let OrderKind::Order { qty, .. } = &mut over {
            *qty = Decimal::new(20, 0);
        }
        let refused = door
            .place("buy", many, over)
            .await
            .expect("the actor answers");
        assert!(
            matches!(refused.outcome, SubmitOutcome::Rejected(_)),
            "{refused:?}"
        );
        assert_eq!(
            rows_naming(&root, many).await,
            ["SeatDecision", "IntentRejected"]
        );
    }

    /// A place names a decision journaled first that lists its intent.
    #[tokio::test]
    async fn a_place_without_a_decision_naming_it_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let root = rows_root(dir.path(), vec![breakout()]).await;
        let row = armed();
        let door = root.door(&row);
        let (named, other) = (
            taji_types::ids::mint("intent"),
            taji_types::ids::mint("intent"),
        );
        door.decide("buy", &[named], "buy", serde_json::json!({}))
            .await
            .expect("decided");
        let unnamed = door.place("buy", other, amd(&root)).await;
        assert_eq!(word(&unnamed), Some(DoorWord::Undecided), "{unnamed:?}");
        let undecided = door.place("sell", named, amd(&root)).await;
        assert_eq!(word(&undecided), Some(DoorWord::Undecided), "{undecided:?}");
        assert!(rows_naming(&root, other).await.is_empty());
        assert_eq!(rows_naming(&root, named).await, ["SeatDecision"]);
    }

    /// A root rebuilt on the same state reads the decisions its journal holds.
    #[tokio::test]
    async fn a_place_after_a_root_rebuild_finds_its_journaled_decision() {
        let dir = tempfile::tempdir().unwrap();
        let row = armed();
        let id = taji_types::ids::mint("intent");
        let first = rows_root(dir.path(), vec![breakout()]).await;
        (first
            .door(&row)
            .decide("buy", &[id], "buy", serde_json::json!({})))
        .await
        .expect("decided");
        first.quiesce().await;
        drop(first);
        let root = rows_root(dir.path(), vec![breakout()]).await;
        let placed = root.door(&row).place("buy", id, amd(&root)).await;
        assert!(
            matches!(&placed, Ok(Placed { outcome: SubmitOutcome::Accepted { intent_id }, .. }) if *intent_id == id),
            "{placed:?}"
        );
    }

    /// A kind or a class the row did not declare is refused, nothing sent.
    #[tokio::test]
    async fn an_undeclared_order_kind_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let root = rows_root(dir.path(), vec![breakout()]).await;
        let futures = Armed {
            orders: Declared {
                classes: [InstrumentClass::Future].into(),
                ..armed().orders
            },
            ..armed()
        };
        let row = armed();
        let id = taji_types::ids::mint("intent");
        (root
            .door(&row)
            .decide("buy", &[id], "buy", serde_json::json!({})))
        .await
        .expect("decided");
        let mut market = amd(&root);
        if let OrderKind::Order { entry, .. } = &mut market {
            *entry = Some(Exec::Market);
        }
        let kind = root.door(&row).place("buy", id, market).await;
        assert_eq!(word(&kind), Some(DoorWord::Undeclared), "{kind:?}");
        let class = root.door(&futures).place("buy", id, amd(&root)).await;
        assert_eq!(word(&class), Some(DoorWord::Undeclared), "{class:?}");
        assert_eq!(rows_naming(&root, id).await, ["SeatDecision"]);
    }

    /// What the door adds to a place: 1000 places its last check refuses, so
    /// each runs every check and sends nothing, timed and printed.
    #[tokio::test]
    #[ignore = "a measurement: `strategy_gate.sh` runs it and prints its line"]
    async fn the_doors_checks_per_place() {
        let dir = tempfile::tempdir().unwrap();
        let root = rows_root(dir.path(), vec![breakout()]).await;
        let row = armed();
        let door = root.door(&row);
        let id = taji_types::ids::mint("intent");
        (door.decide("buy", &[id], "buy", serde_json::json!({})))
            .await
            .expect("decided");
        let mut market = amd(&root);
        if let OrderKind::Order { entry, .. } = &mut market {
            *entry = Some(Exec::Market);
        }
        let mut took = Vec::new();
        for _ in 0..1000 {
            let kind = market.clone();
            let since = std::time::Instant::now();
            let refused = door.place("buy", id, kind).await;
            took.push(since.elapsed().as_secs_f64() * 1e3);
            assert_eq!(word(&refused), Some(DoorWord::Undeclared), "{refused:?}");
        }
        took.sort_by(f64::total_cmp);
        let (p50, p99, max) = (took[500], took[990], took[999]);
        println!("door checks per place: p50 {p50:.3} ms, p99 {p99:.3} ms, max {max:.3} ms");
    }

    /// A row armed without `reprice` reprices nothing.
    #[tokio::test]
    async fn a_reprice_on_a_row_without_reprice_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let root = rows_root(dir.path(), vec![breakout()]).await;
        let row = Armed {
            orders: Declared {
                reprice: false,
                ..armed().orders
            },
            ..armed()
        };
        let id = rests(&root, &row).await;
        let moved = (root.door(&row))
            .reprice(id, None, Decimal::new(99, 0))
            .await;
        assert_eq!(word(&moved), Some(DoorWord::Undeclared), "{moved:?}");
        assert!(
            !(rows_naming(&root, id).await).contains(&"ReplaceRequested"),
            "nothing asked"
        );
    }

    /// A decision id sent again answers its first stamp and journals nothing;
    /// with other intents it is refused.
    #[tokio::test]
    async fn a_decide_twice_answers_the_first_stamp() {
        let dir = tempfile::tempdir().unwrap();
        let root = rows_root(dir.path(), vec![breakout()]).await;
        let row = armed();
        let door = root.door(&row);
        let (a, b) = (
            taji_types::ids::mint("intent"),
            taji_types::ids::mint("intent"),
        );
        let first = (door.decide("buy", &[a, b], "buy", serde_json::json!({})))
            .await
            .expect("decided");
        tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        let again = (door.decide("buy", &[b, a], "buy", serde_json::json!({})))
            .await
            .expect("the same decision");
        assert_eq!(again, first);
        let other = door.decide("buy", &[a], "buy", serde_json::json!({})).await;
        assert_eq!(word(&other), Some(DoorWord::Decision), "{other:?}");
        let decisions = (root.journal().events_since(ACCOUNT, None).await.unwrap())
            .iter()
            .filter(|e| matches!(e.kind, EventKind::SeatDecision { .. }))
            .count();
        assert_eq!(decisions, 1);
    }

    /// A row armed on paper places nothing on a live account, nor on the sim:
    /// its side is the arm in force, read at every place.
    #[tokio::test]
    async fn an_armed_paper_row_cannot_send_to_a_live_account() {
        const LIVE: &str = "live_xxxx";
        let dir = tempfile::tempdir().unwrap();
        let mut config = TradingConfig {
            carry: Some(Carry::hub(Hub::quiet(tokio::runtime::Handle::current()))),
            seat_gates: vec![breakout()],
            ..sim_config(dir.path(), ACCOUNT)
        };
        config.accounts.push(crate::config::AccountConfig {
            account: LIVE.to_string(),
            arm: Arm::Venue {
                venue: taji_alpaca::venue(),
                env: Env::Live,
            },
            hash: String::new(),
            tail: String::new(),
        });
        let (_, sim) = crate::arms::sim_arm(None, None).unwrap();
        let (_, live) = crate::arms::sim_arm(None, None).unwrap();
        let root = TradingRoot::boot_with(
            &config,
            BTreeMap::from([(ACCOUNT.to_string(), sim), (LIVE.to_string(), live)]),
            BTreeMap::new(),
            BTreeMap::new(),
            Arc::new(NotifyingJournal::in_memory()),
        )
        .await
        .unwrap();
        let id = taji_types::ids::mint("intent");
        for account in [LIVE, ACCOUNT] {
            let row = Armed {
                account: account.into(),
                side: Side::Paper,
                ..armed()
            };
            let sent = root.door(&row).place("buy", id, amd(&root)).await;
            assert_eq!(word(&sent), Some(DoorWord::Side), "{account}: {sent:?}");
            let events = root.journal().events_since(account, None).await.unwrap();
            let sent =
                (events.iter()).filter(|e| format!("{:?}", e.kind).contains(&id.to_string()));
            assert_eq!(sent.count(), 0, "{account}: nothing journaled");
        }
    }

    /// A held row's cancel is refused while held, though its order works; once
    /// released it cancels.
    #[tokio::test]
    async fn a_held_strategy_cannot_cancel() {
        let dir = tempfile::tempdir().unwrap();
        let root = rows_root(dir.path(), vec![breakout()]).await;
        let row = armed();
        let id = rests(&root, &row).await;
        // The hold alone, its entries not yet cancelled.
        let _ = root.halts().hold(SEAT, Holder::Person, "stop").await;
        let refused = root.door(&row).cancel(id).await;
        assert_eq!(word(&refused), Some(DoorWord::Held), "{refused:?}");
        assert!(!(rows_naming(&root, id).await).contains(&"CancelRequested"));
        assert!(root.release_as_person(SEAT).await);
        let cancelled = root.door(&row).cancel(id).await;
        assert_eq!(cancelled.ok(), Some(CancelOutcome::Canceled));
    }

    /// The door holds as its row's source and releases that hold alone:
    /// a person's, the agent's or the kernel's hold on the row stays.
    #[tokio::test]
    async fn a_door_holds_and_releases_as_its_own_source_alone() {
        let dir = tempfile::tempdir().unwrap();
        let root = rows_root(dir.path(), vec![breakout()]).await;
        let row = armed();
        for other in [Holder::Person, Holder::Agent, Holder::Kernel] {
            let _ = root.halts().hold(SEAT, other, "theirs").await;
            assert!(root.door(&row).hold("its own").await.is_ok());
            let both = [
                (other, "theirs".to_string()),
                (Holder::Source, "its own".into()),
            ];
            assert_eq!(root.held(SEAT), BTreeMap::from(both));
            assert!(root.door(&row).release().await);
            assert!(!root.door(&row).release().await, "{other:?}");
            assert_eq!(
                root.held(SEAT),
                BTreeMap::from([(other, "theirs".to_string())])
            );
            assert!(root.release(SEAT, other).await);
        }
    }

    /// A held row's reprice is refused while held; once released it reprices.
    #[tokio::test]
    async fn a_held_strategy_cannot_reprice() {
        let dir = tempfile::tempdir().unwrap();
        let root = rows_root(dir.path(), vec![breakout()]).await;
        let row = armed();
        let id = rests(&root, &row).await;
        let _ = root.halts().hold(SEAT, Holder::Agent, "stop").await;
        let refused = (root.door(&row))
            .reprice(id, None, Decimal::new(99, 0))
            .await;
        assert_eq!(word(&refused), Some(DoorWord::Held), "{refused:?}");
        assert!(!(rows_naming(&root, id).await).contains(&"ReplaceRequested"));
        assert!(root.release_as_agent(SEAT).await);
        let moved = (root.door(&row))
            .reprice(id, None, Decimal::new(99, 0))
            .await;
        assert!(
            matches!(moved, Ok(ReplaceOutcome::Replaced { .. })),
            "{moved:?}"
        );
    }

    /// A bracket whose entry filled is refused `protective`: its exits stand
    /// at the venue, and the strategy closes by placing a close.
    #[tokio::test]
    async fn a_strategy_cannot_cancel_its_filled_protected_entry() {
        use taji_brokerage::intent::{OcaMode, Stop, Tranche};
        let dir = tempfile::tempdir().unwrap();
        let (sim, ops) = crate::arms::sim_arm(None, None).unwrap();
        let root = breakout_root_over(dir.path(), ops).await;
        let row = Armed {
            orders: Declared {
                kinds: [OrderWord::Bracket].into(),
                ..armed().orders
            },
            ..armed()
        };
        let mut bracket = amd(&root);
        if let OrderKind::Order { exits, .. } = &mut bracket {
            *exits = vec![Tranche {
                qty: Decimal::ONE,
                take: Some(Decimal::new(110, 0)),
                stop: Stop {
                    price: Decimal::new(90, 0),
                    limit: None,
                    adjust: None,
                },
                oca: OcaMode::default(),
            }];
        }
        let id = taji_types::ids::mint("intent");
        sim.script(&id.to_string(), stadium::sim::Script::FillAfterPolls(1));
        let door = root.door(&row);
        (door.decide("buy", &[id], "buy", serde_json::json!({})))
            .await
            .expect("decided");
        let placed = door.place("buy", id, bracket).await.expect("placed");
        assert_eq!(placed.outcome, SubmitOutcome::Accepted { intent_id: id });
        until_filled(&root, id).await;
        let refused = door.cancel(id).await;
        assert_eq!(word(&refused), Some(DoorWord::Protective), "{refused:?}");
        assert!(!(rows_naming(&root, id).await).contains(&"CancelRequested"));
    }

    /// A row reads its own working orders; another seat's orders it never
    /// reads, and that seat's claims only on the underlyings the row lists.
    #[tokio::test]
    async fn an_armed_child_reads_no_other_owners_orders() {
        let dir = tempfile::tempdir().unwrap();
        let mut condor = breakout();
        condor.source = OrderSource::Seat("desk/condor".into());
        (condor.gate.position_limits).insert(
            stadium::gate::position_limit_key(ACCOUNT, "TSLA"),
            Decimal::TEN,
        );
        let root = rows_root(dir.path(), vec![breakout(), condor.clone()]).await;
        let row = armed();
        let other = Armed {
            seat: "desk/condor".into(),
            gate: condor.gate,
            ..armed()
        };
        let own = rests(&root, &row).await;
        let theirs = [
            rests_on(&root, &other, "F").await,
            rests_on(&root, &other, "TSLA").await,
        ];
        let facts = root.door(&row).facts().await.expect("facts");
        assert_eq!(facts.working, [own]);
        let read = format!("{facts:?}");
        for id in theirs {
            assert!(!read.contains(&id.to_string()), "{read}");
        }
        assert!(!read.contains("TSLA"), "{read}");
    }

    /// A feed resumes on a reopened journal from the mark its facts named;
    /// that mark's ordinal alone is refused.
    #[tokio::test]
    async fn a_feed_resumes_from_its_facts_across_a_reopen_and_a_bare_ordinal_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let row = armed();
        let first = rows_root(dir.path(), vec![breakout()]).await;
        rests(&first, &row).await;
        let through = first.door(&row).facts().await.expect("facts").through;
        first.quiesce().await;
        drop(first);
        let root = rows_root(dir.path(), vec![breakout()]).await;
        let mut feed = root.door(&row).feed(Some(through)).await.expect("resumed");
        let (mark, fact) = feed.next().await.expect("its halt state first");
        assert_eq!(mark, through);
        assert!(matches!(fact, crate::owner::Fact::Halt { .. }), "{fact:?}");
        let bare = Mark {
            n: through.n,
            at: None,
        };
        let refused = root.door(&row).feed(Some(bare)).await.err();
        assert!(
            matches!(refused, Some(TradingError::FeedMoved { .. })),
            "{refused:?}"
        );
    }

    /// A sim root on [`ACCOUNT`] on a virtual clock, booted with
    /// [`breakout`], and its sim; a pass has listed the venue.
    async fn sight_root(
        dir: &std::path::Path,
    ) -> (
        Arc<TradingRoot>,
        Arc<stadium::clock::VirtualClock>,
        Arc<stadium::sim::SimBroker>,
    ) {
        let (sim, ops) = crate::arms::sim_arm(None, None).unwrap();
        let clock = Arc::new(stadium::clock::VirtualClock::new(
            "2026-07-07T14:00:00Z".parse().unwrap(),
        ));
        let root = TradingRoot::boot_clocked(
            &TradingConfig {
                carry: Some(Carry::hub(Hub::quiet(tokio::runtime::Handle::current()))),
                seat_gates: vec![breakout()],
                ..sim_config(dir, ACCOUNT)
            },
            BTreeMap::from([(ACCOUNT.to_string(), ops)]),
            BTreeMap::new(),
            BTreeMap::new(),
            Arc::new(NotifyingJournal::in_memory()),
            stadium::clock::Clock::Virtual(clock.clone()),
        )
        .await
        .unwrap();
        root.sighted(ACCOUNT).await.expect("a pass");
        (root, clock, sim)
    }

    /// The passes begun on [`ACCOUNT`] once every task is idle: on a paused
    /// runtime the sleep ends only then.
    async fn passes(root: &TradingRoot) -> u64 {
        tokio::time::sleep(std::time::Duration::from_secs(1)).await;
        root.read_model().venue_held().begun(ACCOUNT)
    }

    /// A sight lists the venue's positions on the row's underlyings alone.
    #[tokio::test]
    async fn sight_lists_only_the_rows_underlyings() {
        use taji_brokerage::execution::InstrumentPosition;
        let dir = tempfile::tempdir().unwrap();
        let (root, clock, sim) = sight_root(dir.path()).await;
        let held = [("AMD", 3), ("F", -2), ("TSLA", 5)].map(|(id, qty)| InstrumentPosition {
            instrument_id: id.into(),
            side_quantity: Decimal::from(qty),
            avg_entry_price: Some(Decimal::ONE),
            current_price: None,
        });
        sim.set_positions(ACCOUNT, held.to_vec());
        clock.advance(SIGHT_REUSE.as_secs());
        let sight = root.door(&armed()).sight().await.expect("a sight");
        let mut listed: Vec<String> = (sight.positions.iter())
            .map(|p| instrument_underlying_key(&p.instrument))
            .collect();
        listed.sort();
        assert_eq!(listed, ["AMD", "F"], "{sight:?}");
        assert_eq!(sight.listed_at, clock.now());
    }

    /// Two sights asked together read one pass.
    #[tokio::test(start_paused = true)]
    async fn two_sights_at_once_run_one_pass() {
        let dir = tempfile::tempdir().unwrap();
        let (root, clock, _) = sight_root(dir.path()).await;
        clock.advance(SIGHT_REUSE.as_secs());
        let row = armed();
        let door = root.door(&row);
        let before = passes(&root).await;
        let (one, two) = tokio::join!(door.sight(), door.sight());
        assert_eq!(one.expect("a sight"), two.expect("a sight"));
        assert_eq!(passes(&root).await - before, 1);
    }

    /// A sight a second for 30 s runs a pass at 10, 20 and 30 s, the boot's
    /// pass answering the first ten.
    #[tokio::test(start_paused = true)]
    async fn a_sight_loop_runs_one_pass_per_ten_seconds() {
        let dir = tempfile::tempdir().unwrap();
        let (root, clock, _) = sight_root(dir.path()).await;
        let row = armed();
        let door = root.door(&row);
        let before = passes(&root).await;
        for _ in 0..=30 {
            let sight = door.sight().await.expect("a sight");
            assert!(clock.now().duration_since(sight.listed_at) < SIGHT_REUSE);
            clock.advance(1);
        }
        assert_eq!(passes(&root).await - before, 3);
    }

    /// A sim root on [`ACCOUNT`] over `hub`, booted with [`breakout`].
    async fn hub_root(dir: &std::path::Path, hub: Arc<Hub>) -> Arc<TradingRoot> {
        TradingRoot::boot(&TradingConfig {
            carry: Some(Carry::hub(hub)),
            seat_gates: vec![breakout()],
            ..sim_config(dir, ACCOUNT)
        })
        .await
        .expect("the sim arm boots")
    }

    /// One minute bars of `symbol`, warmed from `from`.
    fn minutes(symbol: &str, from: Option<i64>) -> BarsAsk {
        BarsAsk {
            symbol: crate::hub::fake::item(symbol),
            timeframe: Timeframe::OneMinute,
            from,
        }
    }

    /// A row declaring no bars is refused a bars read, and nothing is
    /// subscribed for it; a row declaring them is served.
    #[tokio::test]
    async fn an_undeclared_bars_read_is_refused_and_fetches_nothing() {
        use crate::hub::fake::{FakeStream, hub_over};
        let dir = tempfile::tempdir().unwrap();
        let vendor = FakeStream::new();
        let root = hub_root(dir.path(), hub_over(vendor.clone())).await;
        let undeclared = root.door(&armed()).bars(minutes("MSFT", Some(0)));
        assert_eq!(word(&undeclared), Some(DoorWord::NotGranted));
        let row = Armed {
            reads: vec![DataProduct::Bars],
            ..armed()
        };
        let _served = root.door(&row).bars(minutes("AAPL", None)).expect("served");
        let end = std::time::Instant::now() + taji_types::testing::HANG;
        while vendor.asked().is_empty() {
            assert!(std::time::Instant::now() < end, "never subscribed");
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        assert_eq!(vendor.asked(), [("AAPL".to_string(), Timeframe::OneMinute)]);
    }

    /// A row's bars carry its stream's lapse as a line.
    #[tokio::test]
    async fn bars_carry_a_lapsed_feed() {
        use crate::hub::fake::{FakeStream, hub_over};
        let dir = tempfile::tempdir().unwrap();
        let vendor = FakeStream::refusing("the key is not entitled to this feed");
        let root = hub_root(dir.path(), hub_over(vendor)).await;
        let row = Armed {
            reads: vec![DataProduct::Bars],
            ..armed()
        };
        let mut bars = root.door(&row).bars(minutes("AAPL", None)).expect("served");
        let line = tokio::time::timeout(taji_types::testing::HANG, bars.next())
            .await
            .expect("a line");
        assert!(
            matches!(&line, Some(BarsLine::State { bars: 1, state: BarsState::Lapsed, why })
                if why.contains("not entitled")),
            "{line:?}"
        );
    }

    /// A source a plugin's process serves, streaming over `.1`.
    struct ProcessBars(
        &'static crate::hub::plugin::Facts,
        Arc<dyn taji_brokerage::traits::LiveStream>,
    );

    #[async_trait::async_trait]
    impl crate::hub::plugin::Source for ProcessBars {
        fn facts(&self) -> &'static crate::hub::plugin::Facts {
            self.0
        }
        fn seat(&self, _: &crate::hub::plugin::Cx) -> Option<crate::hub::plugin::Seated> {
            Some(crate::hub::plugin::Seated {
                history: None,
                live: Some(self.1.clone()),
                kept: true,
            })
        }
        async fn probe(&self, _: &crate::hub::plugin::Cx) -> Option<crate::hub::plugin::Plan> {
            None
        }
        async fn read(
            &self,
            _: &crate::hub::plugin::Cx,
            _: &taji_plugin::vendor::Unit,
        ) -> Result<serde_json::Value, taji_plugin::vendor::VendorError> {
            unreachable!()
        }
    }

    /// A strategy decides orders on its bars, so a plugin's process,
    /// which streams them to a reader that acts on none, never feeds them.
    #[tokio::test(start_paused = true)]
    async fn a_strategys_bars_are_never_fed_by_a_plugins_process() {
        use crate::hub::fake::FakeStream;
        use crate::hub::plugin::Facts;
        use crate::hub::products::Span;
        use taji_brokerage::data_request::Access;
        static PROCESS: Facts = Facts {
            id: "strategy-process-bars",
            reads: &[(InstrumentClass::Equity, DataProduct::Bars, Span::Live)],
            live_access: &[(InstrumentClass::Equity, DataProduct::Bars, Access::Realtime)],
            process: true,
            ..Facts::NONE
        };
        let vendor = FakeStream::new();
        let mut vendors = crate::hub::Vendors::default();
        let live = vendor.clone();
        let source: Arc<dyn Fn() -> Arc<dyn crate::hub::plugin::Source> + Send + Sync> =
            Arc::new(move || Arc::new(ProcessBars(&PROCESS, live.clone())) as _);
        (vendors.add(vec![source], Vec::new(), Vec::new())).expect("registered");
        let process = taji_brokerage::ProviderId::from_wire(PROCESS.id).expect("registered");
        let hub = Hub::sourced(
            vec![(process, vendor.clone() as _)],
            vendors.seat().0,
            tokio::runtime::Handle::current(),
            crate::hub::store::Store::temp(),
        );
        crate::hub::fake::reseat(&hub, process);
        let aapl = crate::hub::fake::item("AAPL");
        let unacted = StreamAsk {
            product: DataProduct::Bars,
            symbols: vec![aapl.clone()],
            timeframe: Some(Timeframe::OneMinute),
            since_utc: None,
            session: None,
            words: BTreeMap::new(),
        };
        let dry = Policy {
            dry_run: true,
            ..Policy::default()
        };
        let served = hub
            .stream(&unacted, &dry)
            .expect("a reader that acts on nothing");
        assert_eq!(served.provider_of(&aapl), Some(process));
        let dir = tempfile::tempdir().unwrap();
        let root = hub_root(dir.path(), hub).await;
        let row = Armed {
            reads: vec![DataProduct::Bars],
            ..armed()
        };
        let mut bars = root.door(&row).bars(minutes("AAPL", None)).expect("served");
        let line = tokio::time::timeout(taji_types::testing::HANG, bars.next())
            .await
            .expect("a line");
        assert!(
            matches!(
                &line,
                Some(BarsLine::State {
                    bars: 1,
                    state: BarsState::Refused,
                    ..
                })
            ),
            "{line:?}"
        );
        assert!(vendor.asked().is_empty(), "{:?}", vendor.asked());
    }

    /// Facts of a plugin's process that holds stored 1m equity bars.
    static STORED_PROCESS: crate::hub::plugin::Facts = crate::hub::plugin::Facts {
        id: "strategy-process-stored",
        reads: &[(
            InstrumentClass::Equity,
            DataProduct::Bars,
            crate::hub::products::Span::History,
        )],
        bars_cap: Some(&taji_brokerage::data_request::ProviderCap {
            classes: &[InstrumentClass::Equity],
            intervals: &[taji_brokerage::Interval::OneMinute],
            first: &[],
            narrowed: &[],
            depth: &[],
            adjustments: &[taji_types::Adjustment::SplitSpinoff],
            volumeless: &[],
            cost: taji_brokerage::data_request::CostClass::Free,
            rate_per_min: 0,
            native: &[],
            clip_s: &[],
            basisless: false,
            forms_day: false,
        }),
        process: true,
        ..crate::hub::plugin::Facts::NONE
    };

    /// [`STORED_PROCESS`] leaves the process's table with the test.
    struct Retract;
    impl Drop for Retract {
        fn drop(&mut self) {
            let _ = crate::hub::plugin::swap(&[STORED_PROCESS.id], &[]);
        }
    }

    /// Five 1m AAPL bars from [`crate::hub::fake::MINUTE`] closing at
    /// `close`, held by `provider` through the minute after the last.
    fn hold(store: &crate::hub::store::Store, provider: taji_brokerage::ProviderId, close: f64) {
        hold_over(store, provider, close, 0..5, 6 * 60);
    }

    /// [`hold`] of the minutes `rows` counts from [`crate::hub::fake::MINUTE`],
    /// held `through` seconds past it.
    fn hold_over(
        store: &crate::hub::store::Store,
        provider: taji_brokerage::ProviderId,
        close: f64,
        rows: std::ops::Range<i64>,
        through: i64,
    ) {
        use crate::hub::fake::{MINUTE, minute_at, seed_off};
        use taji_brokerage::Interval;
        let rows: Vec<_> = rows.map(|n| minute_at(MINUTE + n * 60, close)).collect();
        let held = (MINUTE + through, taji_brokerage::EquitySession::Regular);
        let (item, minute) = (("AAPL", InstrumentClass::Equity), Interval::OneMinute);
        seed_off(store, provider, item, minute, &rows, held);
    }

    /// The lines of a row's AAPL bars warmed from [`crate::hub::fake::MINUTE`]
    /// over a store `seed` fills, up to the first state line, which closes them.
    async fn warmed(seed: impl FnOnce(&crate::hub::store::Store)) -> Vec<BarsLine> {
        let store = crate::hub::store::Store::temp();
        seed(&store);
        let hub = Hub::stored(Vec::new(), tokio::runtime::Handle::current(), store);
        hub.clock_at(crate::hub::fake::MINUTE + 5 * 60);
        let dir = tempfile::tempdir().unwrap();
        let root = hub_root(dir.path(), hub).await;
        let row = Armed {
            reads: vec![DataProduct::Bars],
            ..armed()
        };
        let from = Some(crate::hub::fake::MINUTE);
        let mut bars = root.door(&row).bars(minutes("AAPL", from)).expect("served");
        let mut lines = Vec::new();
        loop {
            let line = tokio::time::timeout(taji_types::testing::HANG, bars.next())
                .await
                .expect("a line")
                .expect("not ended");
            let state = matches!(line, BarsLine::State { .. });
            lines.push(line);
            if state {
                return lines;
            }
        }
    }

    /// A strategy decides orders on its stored bars too: a span only a
    /// plugin's process holds is `missing` to it, as a span the store lacks is.
    #[tokio::test]
    async fn a_strategys_stored_bars_are_never_a_plugins_process_bars() {
        let _table = crate::hub::plugin::TABLE.write().await;
        crate::hub::plugin::admit(&[&STORED_PROCESS]).expect("admitted");
        let _retract = Retract;
        let process = taji_brokerage::ProviderId::register(STORED_PROCESS.id).expect("an id");
        let alone = warmed(|store| hold(store, process, 666.0)).await;
        assert!(
            matches!(
                alone.as_slice(),
                [BarsLine::State { bars: 1, state: BarsState::Refused, why }] if why == "missing"
            ),
            "{alone:?}"
        );
        // A real provider's hold of the same span is still served.
        let alpaca = taji_brokerage::ProviderId::register("alpaca").expect("an id");
        let both = warmed(|store| {
            hold(store, process, 666.0);
            hold(store, alpaca, 100.0);
        })
        .await;
        let closes: Vec<Decimal> = (both.iter())
            .filter_map(|line| match line {
                BarsLine::Bar { bar, .. } => Some(bar.c),
                BarsLine::State { .. } => None,
            })
            .collect();
        assert_eq!(closes, [Decimal::from(100); 5], "{both:?}");
    }

    /// Each of `lines`' bars' minute past [`crate::hub::fake::MINUTE`], and
    /// each state line's `why`.
    fn told(lines: &[BarsLine]) -> Vec<Result<i64, String>> {
        (lines.iter())
            .map(|line| match line {
                BarsLine::Bar { bar, .. } => Ok((bar.t - crate::hub::fake::MINUTE) / 60),
                BarsLine::State { why, .. } => Err(why.clone()),
            })
            .collect()
    }

    /// A store held through the read's own instant, as a fetch leaves it,
    /// lacks nothing a closed bar could be in: every bar, and no `missing`.
    #[tokio::test]
    async fn a_store_held_through_now_gives_its_bars_and_lacks_nothing() {
        let alpaca = taji_brokerage::ProviderId::register("alpaca").expect("an id");
        let lines = warmed(|store| hold_over(store, alpaca, 100.0, 0..5, 5 * 60)).await;
        let (bars, rest) = lines.split_at(5.min(lines.len()));
        assert_eq!(told(bars), [0, 1, 2, 3, 4].map(Ok), "{lines:?}");
        assert!(!told(rest).contains(&Err("missing".into())), "{lines:?}");
    }

    /// A store holding none of the span gives `missing` alone, once.
    #[tokio::test]
    async fn a_store_lacking_the_start_gives_no_stored_bar() {
        let lines = warmed(|_| {}).await;
        assert_eq!(told(&lines), [Err("missing".into())], "{lines:?}");
    }

    /// A store that stops short of now gives the bars it holds whole, then
    /// says the rest is missing: the bar its span ends inside is not read.
    #[tokio::test]
    async fn a_store_short_of_now_gives_its_bars_then_says_missing() {
        let alpaca = taji_brokerage::ProviderId::register("alpaca").expect("an id");
        for (through, rows, held) in [(5 * 60 - 30, 5, 4), (3 * 60, 3, 3)] {
            let lines = warmed(|store| hold_over(store, alpaca, 100.0, 0..rows, through)).await;
            let mut want: Vec<_> = (0..held).map(Ok).collect();
            want.push(Err("missing".into()));
            assert_eq!(told(&lines), want, "held through {through}: {lines:?}");
        }
    }
}
