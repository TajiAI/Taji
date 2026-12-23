//! The chase: a bounded reprice walk the kernel runs on a working limit or
//! spread for every client alike (ticket, MCP, seat), started by
//! [`TradingRoot::place_as`](crate::TradingRoot) after the venue's ack on a
//! venue whose `supports_replace` is not `No`. One task per order, keyed by
//! intent id: every `every_secs` the price moves `step` toward `cap`, on the
//! instrument's tick grid, through the actor's replace; a venue that cannot
//! move the order now, or the order's own session shut at the root's clock,
//! holds the walk at its price, noted, until the next interval. It ends
//! on a fill, a cancel, a client's reprice, a venue refusal (its words in the
//! note), a replace whose outcome is unknown, or one interval past the cap
//! under `then: cancel`, never while the session is shut. A partial fill ends
//! it resting at its last price, `then: cancel` included: no order is
//! repriced or cancelled by the walk after a fill of its own. Under `then: cross`
//! a spread, one interval past the cap and each interval after, is replaced
//! to its legs' natural off their `spread:` stream ([`Exits::net_now`]), as
//! the backtest crosses; no quote rests it, noted, until the next. Another
//! kind rests at the cap, noted. Clock-driven: a quiet quote stream changes
//! nothing. A reboot of the root inside the process carries it
//! ([`Chases::resume`]); a relaunch reads `ended` ([`relaunched`]).

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use rust_decimal::Decimal;
use stadium::actor::{CancelOutcome, ReplaceOutcome, StadiumHandle};
use stadium::clock::Clock;
use stadium::event::TerminalState;
use stadium::projection::underlying_key;
use taji_brokerage::facts::Ticks;
use taji_brokerage::intent::{ChaseEnd, NetPrice, OrderKind};
use taji_brokerage::spread::NetQuote;
use taji_brokerage::{EquitySession, InstrumentClass};
use taji_types::Timeframe;
use uuid::Uuid;

use crate::commands::replace_request;
use crate::config::Chased;
use crate::exits::Exits;
use crate::model::filled_qty;
use crate::read_model::ReadModel;

/// One chase as `orders/<id>` shows it: `price` and `cap` in the order's
/// own words.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize, schemars::JsonSchema)]
pub struct ChaseState {
    /// Where the walk has the order now.
    pub price: Decimal,
    /// How many steps it has taken.
    pub steps: u32,
    /// The price the walk stops at.
    pub cap: Decimal,
    /// When the next step is asked, an RFC 3339 instant.
    #[schemars(with = "Option<String>")]
    pub next_at: Option<jiff::Timestamp>,
    pub state: ChaseStage,
    /// Why the walk ended or holds, `null` while it walks.
    pub note: Option<String>,
}

impl ChaseState {
    fn end(&mut self, note: &str) {
        self.state = ChaseStage::Ended;
        self.next_at = None;
        self.note = Some(format!("chase ended: {note}"));
    }

    /// As `orders/<id>` serves it: ended once its order is `terminal`, which
    /// a walk resting at its cap has no task left to see.
    #[must_use]
    pub(crate) fn of_order(mut self, terminal: Option<TerminalState>) -> Self {
        if let Some(terminal) = terminal
            && self.state != ChaseStage::Ended
        {
            self.end(&ended_by(terminal));
        }
        self
    }
}

fn ended_by(terminal: TerminalState) -> String {
    format!("{terminal:?}").to_lowercase()
}

/// Where a chase stands: walking toward its cap, resting at it, or ended.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize, schemars::JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum ChaseStage {
    Chasing,
    AtCap,
    Ended,
}

/// One chase: its order's account, where it stands, and its task.
struct Walk {
    account: String,
    state: ChaseState,
    task: Option<tokio::task::AbortHandle>,
}

/// Every chase this root runs, and its task.
pub(crate) struct Chases {
    rows: Mutex<HashMap<Uuid, Walk>>,
    /// The root's: a step's instant is read off it, and a step held while its
    /// order's session is shut at it.
    clock: Clock,
}

impl Chases {
    pub(crate) fn on(clock: Clock) -> Self {
        Self {
            rows: Mutex::default(),
            clock,
        }
    }

    /// Stops every walk: a task holds its root's `Chases`, so the root's drop
    /// calls this.
    pub(crate) fn abort_all(&self) {
        for walk in self.lock().values_mut() {
            if let Some(task) = walk.task.take() {
                task.abort();
            }
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<Uuid, Walk>> {
        self.rows
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    pub(crate) fn get(&self, id: Uuid) -> Option<ChaseState> {
        self.lock().get(&id).map(|walk| walk.state.clone())
    }

    /// Every row, for the root that replaces this one.
    pub(crate) fn chased(&self) -> Chased {
        Chased(
            (self.lock().iter())
                .map(|(id, walk)| (*id, walk.account.clone(), walk.state.clone()))
                .collect(),
        )
    }

    /// Ends `id`'s walk, if one is running, with `note`.
    pub(crate) fn end(&self, id: Uuid, note: &str) {
        if let Some(walk) = self.lock().get_mut(&id)
            && walk.state.state != ChaseStage::Ended
        {
            if let Some(task) = walk.task.take() {
                task.abort();
            }
            walk.state.end(note);
        }
    }

    /// `send`'s answer, or `None` once `id`'s walk has ended. Under the lock
    /// [`Self::end`] takes, so a step reaches the actor's mailbox before the
    /// client's reprice or cancel that ends the walk, or not at all: the
    /// abort alone lands only at the task's next await.
    fn unless_ended<T>(&self, id: Uuid, send: impl FnOnce() -> T) -> Option<T> {
        let rows = self.lock();
        let walk = rows.get(&id)?;
        (walk.state.state != ChaseStage::Ended).then(send)
    }

    fn next_at(&self, every: std::time::Duration) -> Option<jiff::Timestamp> {
        (self.clock.now())
            .checked_add(jiff::SignedDuration::try_from(every).ok()?)
            .ok()
    }

    fn set(&self, id: Uuid, edit: impl FnOnce(&mut ChaseState)) {
        if let Some(walk) = self.lock().get_mut(&id) {
            edit(&mut walk.state);
        }
    }

    /// The rows `chased` holds whose order `read_model` reads on its
    /// account: one `chasing` or `at_cap` with a next step, on an order still
    /// working, walks on from its price, steps and stage at that step (at
    /// once where it is past); every other reads as it was left.
    pub(crate) fn resume(
        self: &Arc<Self>,
        chased: Chased,
        handle: impl Fn(&str) -> Option<StadiumHandle>,
        read_model: &Arc<ReadModel>,
        exits: &Arc<Exits>,
    ) {
        for (id, account, state) in chased.0 {
            let Some(view) = read_model.order(&account, id) else {
                continue;
            };
            let walking = state.state != ChaseStage::Ended
                && state.next_at.is_some()
                && view.terminal.is_none();
            match handle(&account).filter(|_| walking) {
                Some(handle) => self.walk(
                    handle,
                    Arc::clone(read_model),
                    Arc::clone(exits),
                    account,
                    id,
                    view.intent.kind,
                    state,
                ),
                None => {
                    let walk = Walk {
                        account,
                        state,
                        task: None,
                    };
                    self.lock().insert(id, walk);
                }
            }
        }
    }

    /// Walks `kind`'s chase on `account`'s actor; nothing for an unchased kind.
    pub(crate) fn start(
        self: &Arc<Self>,
        handle: StadiumHandle,
        read_model: Arc<ReadModel>,
        exits: Arc<Exits>,
        account: String,
        id: Uuid,
        kind: OrderKind,
    ) {
        let (Some(chase), Some((start, _, _))) = (kind.chase(), kind.chase_start()) else {
            return;
        };
        let first = ChaseState {
            price: start,
            steps: 0,
            cap: chase.cap,
            next_at: self.next_at(every(chase)),
            state: ChaseStage::Chasing,
            note: None,
        };
        self.walk(handle, read_model, exits, account, id, kind, first);
    }

    /// Walks `kind`'s chase from `from`, its first step at `from.next_at`.
    #[allow(clippy::too_many_arguments)]
    fn walk(
        self: &Arc<Self>,
        handle: StadiumHandle,
        read_model: Arc<ReadModel>,
        exits: Arc<Exits>,
        account: String,
        id: Uuid,
        kind: OrderKind,
        from: ChaseState,
    ) {
        let Some(chase) = kind.chase().cloned() else {
            return;
        };
        let every = every(&chase);
        let ticks = kind.chase_ticks();
        let mut wait = (from.next_at)
            .and_then(|at| at.duration_since(self.clock.now()).try_into().ok())
            .unwrap_or_default();
        let (mut price, mut capped) = (from.price, from.state == ChaseStage::AtCap);
        let held = format!("held: {} session shut", underlying_key(&kind));
        let chases = Arc::clone(self);
        // Inserted under the lock that the task's first edit takes, so the
        // task never runs before its row exists.
        let mut rows = self.lock();
        let walker = account.clone();
        let task = tokio::spawn(async move {
            // Dropped on every end, a return or an abort alike.
            let _crossing = Uncross(Arc::clone(&exits), id);
            let cross = chase.then == ChaseEnd::Cross && matches!(kind, OrderKind::Spread { .. });
            loop {
                tokio::time::sleep(std::mem::replace(&mut wait, every)).await;
                let view = read_model.order(&walker, id);
                if let Some((state, _)) = view.as_ref().and_then(|v| v.terminal) {
                    return chases.end(id, &ended_by(state));
                }
                if view.as_ref().is_some_and(|v| filled_qty(v) > Decimal::ZERO) {
                    return chases.end(id, &format!("filled in part; resting at {price}"));
                }
                if shut(&kind, chases.clock.now()) {
                    chases.set(id, |state| {
                        state.next_at = chases.next_at(every);
                        state.note = Some(held.clone());
                    });
                    continue;
                }
                let next = if !capped {
                    toward(price, chase.cap, chase.step, ticks.as_ref())
                } else if cross {
                    match exits.net_now(id, kind.legs()).map(|q| natural(&kind, &q)) {
                        Ok(px) if px == price => {
                            chases.set(id, |state| {
                                state.next_at = chases.next_at(every);
                                state.note = None;
                            });
                            continue;
                        }
                        Ok(px) => px,
                        Err(why) => {
                            chases.set(id, |state| {
                                state.next_at = chases.next_at(every);
                                state.note = Some(format!("no net quote: {why}"));
                            });
                            continue;
                        }
                    }
                } else {
                    // `then: cancel`, one interval past the cap.
                    let sent = match handle.reserve().await {
                        Ok(slot) => chases.unless_ended(id, || slot.cancel(id, "chase: at cap")),
                        Err(e) => return chases.end(id, &format!("cancel at cap: {e}")),
                    };
                    let Some(sent) = sent else { return };
                    let note = match sent.await {
                        Ok(CancelOutcome::Canceled) => "cancelled at cap".to_string(),
                        Ok(other) => format!("cancel at cap: {other:?}"),
                        Err(e) => format!("cancel at cap: {e}"),
                    };
                    chases.end(id, &note);
                    return;
                };
                let mut req = match replace_request(&kind, None, next) {
                    Ok(req) => req,
                    Err(e) => return chases.end(id, &e.to_string()),
                };
                req.source = view.map(|v| v.intent.source);
                let sent = match handle.reserve().await {
                    Ok(slot) => chases.unless_ended(id, || slot.replace(id, req, "chase")),
                    Err(e) => return chases.end(id, &format!("{e}; resting at {price}")),
                };
                let Some(sent) = sent else { return };
                match sent.await {
                    Ok(ReplaceOutcome::Replaced { .. }) => {
                        price = next;
                        capped |= next == chase.cap;
                        let rests = capped && chase.then != ChaseEnd::Cancel && !cross;
                        chases.set(id, |state| {
                            state.price = next;
                            state.steps += 1;
                            state.state = if capped {
                                ChaseStage::AtCap
                            } else {
                                ChaseStage::Chasing
                            };
                            state.next_at = (!rests).then(|| chases.next_at(every)).flatten();
                            state.note = (rests && chase.then == ChaseEnd::Cross).then(|| {
                                "then: cross runs live on a spread only; resting at cap".into()
                            });
                        });
                        if rests {
                            return;
                        }
                    }
                    Ok(ReplaceOutcome::AlreadyTerminal(state)) => {
                        return chases.end(id, &ended_by(state));
                    }
                    // By the order's state, as a venue holding it `accepted`
                    // outside regular hours: the next interval asks again.
                    Ok(ReplaceOutcome::NotReplaceable { detail }) => {
                        chases.set(id, |state| {
                            state.next_at = chases.next_at(every);
                            state.note = Some(format!("not replaceable now: {detail}"));
                        });
                    }
                    Ok(ReplaceOutcome::NotReplaced { reason }) => {
                        return chases.end(id, &format!("{reason}; resting at {price}"));
                    }
                    // The venue may have moved the order: no price is known.
                    Ok(ReplaceOutcome::Unresolved { reason }) => return chases.end(id, &reason),
                    Err(e) => return chases.end(id, &format!("{e}; resting at {price}")),
                }
            }
        });
        let walk = Walk {
            account,
            state: from,
            task: Some(task.abort_handle()),
        };
        rows.insert(id, walk);
    }
}

fn every(chase: &taji_brokerage::intent::Chase) -> std::time::Duration {
    std::time::Duration::from_secs(u64::from(chase.every_secs))
}

/// Whether `kind`'s own session is shut at `now`, as the exits judge a print:
/// an equity's the session it names, any other class's its calendar's (a
/// future's Globex, an option's regular).
fn shut(kind: &OrderKind, now: jiff::Timestamp) -> bool {
    let instrument = kind.instrument();
    let class = instrument.class();
    let session = match class {
        InstrumentClass::Equity => kind.session(),
        _ => EquitySession::default_for(class, Timeframe::OneMinute),
    };
    crate::hub::chart_session(&instrument.id(), class, session, now.as_second()).is_none()
}

/// Releases a chase's spread stream when its walk ends ([`Exits::uncross`]).
struct Uncross(Arc<Exits>, Uuid);

impl Drop for Uncross {
    fn drop(&mut self) {
        self.0.uncross(self.1);
    }
}

/// The price that crosses `kind`'s legs now, in the order's own words: their
/// ask, negated on a credit.
fn natural(kind: &OrderKind, quote: &NetQuote) -> Decimal {
    match kind {
        OrderKind::Spread {
            net: NetPrice::Credit(_),
            ..
        } => -quote.ask,
        _ => quote.ask,
    }
}

/// One `step` from `at` toward `cap`, never past it, on `ticks`' grid where
/// Taji knows one: snapped back toward `at` at the price's own tick, or one
/// tick on where that tick is wider than the step. The walk's sign is
/// decided here alone.
#[must_use]
pub(crate) fn toward(at: Decimal, cap: Decimal, step: Decimal, ticks: Option<&Ticks>) -> Decimal {
    let up = cap > at;
    let raw = if up {
        (at + step).min(cap)
    } else {
        (at - step).max(cap)
    };
    let Some(ticks) = ticks else {
        return raw;
    };
    let tick = ticks.at(raw);
    let on = if up {
        (raw / tick).floor() * tick
    } else {
        (raw / tick).ceil() * tick
    };
    match (on == at, up) {
        (false, _) => on,
        (true, true) => (on + tick).min(cap),
        (true, false) => (on - tick).max(cap),
    }
}

/// A chased order a relaunch found still working: the walk did not survive.
#[must_use]
pub(crate) fn relaunched(kind: &OrderKind, resting: Option<Decimal>) -> Option<ChaseState> {
    let chase = kind.chase()?;
    let (start, _, _) = kind.chase_start()?;
    let price = resting.map_or(start, |px| px.abs());
    Some(ChaseState {
        price,
        steps: 0,
        cap: chase.cap,
        next_at: None,
        state: ChaseStage::Ended,
        note: Some(format!("chase ended: relaunch; resting at {price}")),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_walk_steps_toward_its_cap_and_stops_there() {
        let d = |c: i64| Decimal::new(c, 2);
        assert_eq!(toward(d(120), d(145), d(10), None), d(130));
        assert_eq!(toward(d(140), d(145), d(10), None), d(145));
        assert_eq!(toward(d(120), d(95), d(10), None), d(110));
        assert_eq!(toward(d(100), d(95), d(10), None), d(95));
    }

    /// On the penny ladder a 0.02 walk up crosses 3 onto the nickel and a
    /// walk down off it, never off the grid and never past the cap.
    #[test]
    fn a_walk_keeps_to_its_ladder_across_a_rung() {
        let d = |c: i64| Decimal::new(c, 2);
        let penny = Ticks::penny();
        let walk = |mut at, cap| {
            let mut seen = vec![];
            while at != cap {
                at = toward(at, cap, d(2), Some(&penny));
                seen.push(at);
            }
            seen
        };
        assert_eq!(walk(d(296), d(310)), [298, 300, 305, 310].map(d));
        assert_eq!(walk(d(310), d(296)), [305, 300, 298, 296].map(d));
    }

    #[test]
    fn a_relaunch_reads_a_chase_ended_at_its_resting_price() {
        let d = |c: i64| Decimal::new(c, 2);
        let kind = OrderKind::Order {
            instrument: taji_brokerage::Instrument::Equity {
                symbol: "AMD".into(),
            },
            side: taji_brokerage::Side::Buy,
            qty: Decimal::ONE,
            entry: Some(taji_brokerage::intent::Exec::Limit(d(120))),
            exits: vec![],
            tif: taji_brokerage::intent::Tif::Day,
            session: taji_brokerage::capabilities::EquitySession::Regular,
            notional: None,
            effect: None,
            constraints: None,
            chase: Some(taji_brokerage::intent::Chase {
                every_secs: 5,
                step: d(5),
                cap: d(145),
                then: ChaseEnd::Hold,
            }),
        };
        let state = relaunched(&kind, Some(d(130))).expect("chased");
        assert_eq!(state.state, ChaseStage::Ended);
        assert_eq!(
            state.note.as_deref(),
            Some("chase ended: relaunch; resting at 1.30")
        );
    }
}
