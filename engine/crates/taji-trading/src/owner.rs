//! The owner feed: a strategy's own fills, ends and position
//! adjustments on one account, and its halt state, each with the [`Mark`] a
//! reader resumes after across a restart or a rebuilt root.
//!
//! A mark counts rows in the account's stream rather than naming an
//! `EventId`, which a reopen renumbers: a journal file is only appended to, a
//! batch the fold refuses is never written, and a file whose roll-back failed
//! takes no later row, so a row keeps its place across a reopen. `at` is that
//! row's own stamp, so a stream lost or replaced and regrown past the mark is
//! refused rather than resumed at another row.

use std::collections::{BTreeMap, HashSet, VecDeque};
use std::sync::{Arc, Weak};

use serde::{Deserialize, Serialize};
use stadium::event::{AdjustmentBody, Event, EventId, EventKind};
use stadium::halt::{HaltScope, HaltTaxonomy, Holder};
use stadium::journal::Journal;
use stadium::projection::{Projections, instrument_underlying_key, source_key};
use taji_brokerage::intent::{Instrument, OrderSource};
use tokio::sync::{broadcast, watch};
use uuid::Uuid;

use crate::error::{TradingError, core};
use crate::journal::JournalAppend;
use crate::read_model::lists;
use crate::root::TradingRoot;

/// A place in one account's stream: after its first `n` rows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Mark {
    pub n: u64,
    /// Row `n`'s `ts`; `None` iff `n` is 0.
    pub at: Option<jiff::Timestamp>,
}

impl Mark {
    pub const START: Mark = Mark { n: 0, at: None };

    /// The mark after the first `n` of `rows`.
    pub(crate) fn of(rows: &[Event], n: usize) -> Mark {
        Mark {
            n: n as u64,
            at: n.checked_sub(1).map(|last| rows[last].ts),
        }
    }
}

/// One thing an [`OwnerFeed`] tells its source.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub enum Fact {
    /// A `LegFilled` row of one of the source's orders, its held exits'
    /// included.
    Filled(Event),
    /// An `OrderTerminated` row of one of them.
    Ended(Event),
    /// A `PositionAdjusted` row on a position the source owned as it was
    /// journaled.
    Adjusted(Event),
    /// The source's halt state now: the halt latched on it (a `Global` one
    /// included), every hold on it by holder, and the breaks a reconcile halt
    /// of it stands on among the underlyings its row lists.
    Halt {
        latched: Option<HaltTaxonomy>,
        held: BTreeMap<Holder, String>,
        breaks: Vec<Uuid>,
    },
}

/// [`TradingRoot::owner_feed`]: a source's facts on one account, in journal
/// order, each once. A fact's mark is the mark after its own row; a `Halt`'s
/// is the mark after the last row read before it, so it never passes a fact
/// still to come. It holds its root weakly and ends with it.
pub struct OwnerFeed {
    root: Weak<TradingRoot>,
    account: String,
    source: OrderSource,
    /// The source's intents and its held exits', from every row read.
    intents: HashSet<Uuid>,
    /// The account's rows read, folded: who owned a position an adjustment
    /// moves.
    fold: Projections,
    n: u64,
    last: Option<EventId>,
    last_at: Option<jiff::Timestamp>,
    /// The halt plane's version the last `Halt` read.
    halt_seen: u64,
    queue: VecDeque<(Mark, Fact)>,
    appends: broadcast::Receiver<JournalAppend>,
    halts: watch::Receiver<u64>,
    closed: watch::Receiver<bool>,
}

impl OwnerFeed {
    pub(crate) async fn open(
        root: &Arc<TradingRoot>,
        source: &OrderSource,
        account: &str,
        after: Mark,
    ) -> Result<Self, TradingError> {
        if root.handle(account).is_none() {
            return Err(TradingError::UnknownAccount(account.to_string()));
        }
        // Each before the read, so nothing journaled or changed after it is missed.
        let appends = root.subscribe();
        let mut halts = root.halts().changes();
        let closed = root.closed();
        let halt_seen = *halts.borrow_and_update();
        let rows = (root.journal().events_since(account, None))
            .await
            .map_err(core)?;
        let len = rows.len() as u64;
        if after.n > len {
            return Err(TradingError::FeedPastEnd {
                account: account.to_string(),
                after: after.n,
                len,
            });
        }
        let seen = after.n as usize;
        if Mark::of(&rows, seen) != after {
            return Err(TradingError::FeedMoved {
                account: account.to_string(),
                n: after.n,
            });
        }
        let mut feed = Self {
            root: Arc::downgrade(root),
            account: account.to_string(),
            source: source.clone(),
            intents: rows
                .iter()
                .filter_map(|row| own_intent(row, source))
                .collect(),
            fold: Projections::from_events(&rows[..seen]),
            n: after.n,
            last: seen.checked_sub(1).map(|last| rows[last].id),
            last_at: after.at,
            halt_seen,
            queue: VecDeque::from([(after, halt(root, source, account))]),
            appends,
            halts,
            closed,
        };
        feed.take(&rows[seen..]);
        Ok(feed)
    }

    /// The next fact, waiting for one; `None` once the root is quiesced or
    /// gone, when the reader resumes on the next root from its last mark.
    pub async fn next(&mut self) -> Option<(Mark, Fact)> {
        loop {
            if let Some(fact) = self.queue.pop_front() {
                return Some(fact);
            }
            if *self.closed.borrow() {
                return None;
            }
            tokio::select! {
                heard = self.appends.recv() => match heard {
                    Ok(append) if !append.accounts.contains(&self.account) => continue,
                    // A wake either way: the read below starts at the last row read.
                    Ok(_) | Err(broadcast::error::RecvError::Lagged(_)) => {}
                    Err(broadcast::error::RecvError::Closed) => return None,
                },
                moved = self.halts.changed() => moved.ok()?,
                open = self.closed.changed() => {
                    open.ok()?;
                    continue;
                }
            }
            let root = self.root.upgrade()?;
            let rows = match root.journal().events_since(&self.account, self.last).await {
                Ok(rows) => rows,
                Err(e) => {
                    log::warn!("the owner feed of {}: {e}", self.account);
                    return None;
                }
            };
            self.take(&rows);
            // After the rows: a halt read now is sent after every fact before it.
            let version = *self.halts.borrow_and_update();
            if version != self.halt_seen {
                self.halt_seen = version;
                let mark = Mark {
                    n: self.n,
                    at: self.last_at,
                };
                (self.queue).push_back((mark, halt(&root, &self.source, &self.account)));
            }
        }
    }

    /// Read `rows`, the next of the stream, queueing the source's facts.
    fn take(&mut self, rows: &[Event]) {
        let key = source_key(&self.source);
        for row in rows {
            self.intents.extend(own_intent(row, &self.source));
            let fact = match &row.kind {
                EventKind::LegFilled { intent_id, .. } if self.intents.contains(intent_id) => {
                    Some(Fact::Filled(row.clone()))
                }
                EventKind::OrderTerminated { intent_id, .. }
                    if self.intents.contains(intent_id) =>
                {
                    Some(Fact::Ended(row.clone()))
                }
                EventKind::PositionAdjusted { body, .. }
                    if moves_own(&self.fold, &self.account, &key, body) =>
                {
                    Some(Fact::Adjusted(row.clone()))
                }
                _ => None,
            };
            self.fold.apply(row);
            self.n += 1;
            self.last = Some(row.id);
            self.last_at = Some(row.ts);
            if let Some(fact) = fact {
                let mark = Mark {
                    n: self.n,
                    at: self.last_at,
                };
                self.queue.push_back((mark, fact));
            }
        }
    }
}

/// The intent `row` journals for `source` or for an exit Taji holds for it.
fn own_intent(row: &Event, source: &OrderSource) -> Option<Uuid> {
    let EventKind::IntentReceived { intent } = &row.kind else {
        return None;
    };
    let own = intent.source == *source
        || matches!(&intent.source, OrderSource::Exit(owner) if **owner == *source);
    own.then_some(intent.intent_id)
}

/// Whether `body` moves a position `key` owns on `account` in `fold`, the
/// rows before it.
fn moves_own(fold: &Projections, account: &str, key: &str, body: &AdjustmentBody) -> bool {
    let owned =
        |instrument: &Instrument| fold.owner_of_instrument(account, instrument) == Some(key);
    match body {
        AdjustmentBody::LegOffset { instrument, .. }
        | AdjustmentBody::VenueAdopted { instrument, .. }
        | AdjustmentBody::Split { instrument, .. } => owned(instrument),
        AdjustmentBody::ComboSettlement { legs, .. } => {
            legs.iter().any(|leg| owned(&leg.instrument))
        }
    }
}

/// `source`'s halt state on `account` now.
fn halt(root: &TradingRoot, source: &OrderSource, account: &str) -> Fact {
    let key = source_key(source);
    let gate = root.advisory_gate();
    let listed: HashSet<Uuid> = (root.read_model().breaks(account).into_iter())
        .filter(|b| {
            gate.row(source).is_some_and(|row| {
                Instrument::of_symbol(&b.instrument)
                    .is_some_and(|i| lists(row, account, &instrument_underlying_key(&i)))
            })
        })
        .map(|b| b.break_id)
        .collect();
    let halts = root.halts();
    Fact::Halt {
        latched: (halts.blocking(&HaltScope::Source(key.clone()))).map(|(_, taxonomy)| taxonomy),
        held: halts.held(&key),
        breaks: (root.read_model().break_halt(source, Some(account)))
            .unwrap_or_default()
            .into_iter()
            .filter(|id| listed.contains(id))
            .collect(),
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use rust_decimal::Decimal;
    use stadium::event::{AdjustmentBody, EventKind, NewEvent, TerminalSource, TerminalState};
    use taji_brokerage::EquitySession;
    use taji_brokerage::FillSource;
    use taji_brokerage::intent::{Exec, Instrument, OrderIntent, OrderKind, Side, Tif};
    use taji_types::testing::until_async;

    use super::*;
    use crate::config::{AccountConfig, Arm, Carry, TradingConfig};
    use crate::hub::Hub;
    use crate::root::tests::{ACCOUNT, breakout, rows_root, sim_config};

    /// [`breakout`]'s seat.
    const SEAT: &str = "desk/breakout";

    fn ours() -> OrderSource {
        OrderSource::Seat(SEAT.into())
    }

    fn exit_of(source: &OrderSource) -> OrderSource {
        OrderSource::Exit(Box::new(source.clone()))
    }

    fn row(kind: EventKind) -> NewEvent {
        NewEvent::new(ACCOUNT, taji_types::clock::now(), kind)
    }

    /// `source`'s acked market order to `side` `qty` of `symbol` under a new
    /// id: the id and its two rows.
    fn placed(source: &OrderSource, symbol: &str, side: Side, qty: i64) -> (Uuid, [NewEvent; 2]) {
        let id = taji_types::ids::mint("intent");
        let intent = OrderIntent {
            hedge_ref: None,
            intent_id: id,
            account: ACCOUNT.to_string(),
            source: source.clone(),
            ref_price: Decimal::ONE_HUNDRED,
            ref_price_asof: taji_types::clock::now(),
            kind: OrderKind::Order {
                instrument: Instrument::Equity {
                    symbol: symbol.into(),
                },
                side,
                qty: Decimal::from(qty),
                entry: Some(Exec::Market),
                exits: vec![],
                tif: Tif::Day,
                session: EquitySession::Regular,
                notional: None,
                effect: None,
                constraints: None,
                chase: None,
            },
        };
        let acked = EventKind::OrderAcked {
            native_id: None,
            intent_id: id,
            broker: "sim".into(),
            order_id: format!("o-{id}"),
        };
        (id, [row(EventKind::IntentReceived { intent }), row(acked)])
    }

    /// `id`'s execution `exec`: `qty` of `symbol` to `side` at 100.
    fn filled(id: Uuid, symbol: &str, side: Side, qty: i64, exec: &str) -> NewEvent {
        row(EventKind::LegFilled {
            intent_id: id,
            broker: "sim".into(),
            order_id: format!("o-{id}"),
            instrument_id: symbol.into(),
            side,
            price: Decimal::ONE_HUNDRED,
            quantity: Decimal::from(qty),
            fee: None,
            fee_in_kind: None,
            execution_id: format!("e-{id}-{exec}"),
            fill_source: FillSource::BrokerWire,
            role: None,
            tranche: None,
        })
    }

    /// `id` filled whole.
    fn ended(id: Uuid) -> NewEvent {
        row(EventKind::OrderTerminated {
            intent_id: id,
            order_id: format!("o-{id}"),
            state: TerminalState::Filled,
            terminal_source: TerminalSource::BrokerWire,
            broker: "sim".into(),
            why: None,
        })
    }

    /// `source`'s order to `side` `qty` `symbol`, filled whole in one
    /// execution: its four rows.
    fn round(source: &OrderSource, symbol: &str, side: Side, qty: i64) -> Vec<NewEvent> {
        let (id, rows) = placed(source, symbol, side, qty);
        let mut rows = rows.to_vec();
        rows.push(filled(id, symbol, side, qty, "1"));
        rows.push(ended(id));
        rows
    }

    /// A person's offset of `delta` on `symbol`'s position.
    fn offset(symbol: &str, delta: i64) -> NewEvent {
        row(EventKind::PositionAdjusted {
            source: TerminalSource::HumanReported,
            reason: "counted".into(),
            adjustment_id: format!("operator:position:{symbol}"),
            body: AdjustmentBody::LegOffset {
                instrument_id: symbol.into(),
                instrument: Instrument::Equity {
                    symbol: symbol.into(),
                },
                quantity_delta: Decimal::from(delta),
            },
        })
    }

    async fn seed(root: &TradingRoot, rows: &[NewEvent]) {
        root.seed(rows).await.expect("the journal takes the rows");
    }

    async fn rows_of(root: &TradingRoot) -> Vec<Event> {
        (root.read_model().events(ACCOUNT))
            .await
            .expect("the stream reads")
    }

    async fn feed(root: &Arc<TradingRoot>, after: Mark) -> OwnerFeed {
        (root.owner_feed(&ours(), ACCOUNT, after))
            .await
            .expect("the feed opens")
    }

    /// The feed's next fact, waited for up to a minute.
    async fn next(feed: &mut OwnerFeed) -> (Mark, Fact) {
        tokio::time::timeout(Duration::from_secs(60), feed.next())
            .await
            .expect("a fact within a minute")
            .expect("the feed is open")
    }

    /// The feed's next `count` facts that are not its halt state.
    async fn facts(feed: &mut OwnerFeed, count: usize) -> Vec<(Mark, Fact)> {
        let mut facts = Vec::new();
        while facts.len() < count {
            let fact = next(feed).await;
            if !matches!(fact.1, Fact::Halt { .. }) {
                facts.push(fact);
            }
        }
        facts
    }

    /// A fact as a reopen keeps it: its mark, its arm and its row's kind (a
    /// reopen renumbers ids and restamps commits).
    fn shown((mark, fact): &(Mark, Fact)) -> (Mark, &'static str, EventKind) {
        match fact {
            Fact::Filled(e) => (*mark, "filled", e.kind.clone()),
            Fact::Ended(e) => (*mark, "ended", e.kind.clone()),
            Fact::Adjusted(e) => (*mark, "adjusted", e.kind.clone()),
            Fact::Halt { .. } => panic!("a halt is state, not a row"),
        }
    }

    fn kinds(facts: &[(Mark, Fact)]) -> Vec<EventKind> {
        facts.iter().map(|f| shown(f).2).collect()
    }

    /// The root [`rows_root`] boots, over `carry`.
    async fn carried(dir: &std::path::Path, carry: Carry) -> Arc<TradingRoot> {
        TradingRoot::boot(&TradingConfig {
            carry: Some(carry),
            seat_gates: vec![breakout()],
            ..sim_config(dir, ACCOUNT)
        })
        .await
        .expect("the sim arm boots")
    }

    /// Each fill is delivered once, in journal order, its mark the row's own
    /// place; a fill the journal dedupes is not delivered again.
    #[tokio::test(flavor = "multi_thread")]
    async fn the_feed_delivers_each_fill_once_in_order() {
        let dir = tempfile::tempdir().unwrap();
        let root = rows_root(dir.path(), vec![breakout()]).await;
        let mut feed = feed(&root, Mark::START).await;
        let (id, rows) = placed(&ours(), "AMD", Side::Buy, 3);
        seed(&root, &rows).await;
        let fills: Vec<NewEvent> = ["1", "2", "3"]
            .map(|exec| filled(id, "AMD", Side::Buy, 1, exec))
            .into();
        seed(&root, &fills[..1]).await;
        seed(&root, &fills[1..2]).await;
        seed(&root, &[fills[2].clone(), ended(id)]).await;

        let got = facts(&mut feed, 4).await;
        let want: Vec<EventKind> = fills.iter().map(|f| f.kind.clone()).collect();
        assert_eq!(kinds(&got[..3]), want);
        assert!(matches!(got[3].1, Fact::Ended(_)), "{:?}", got[3]);
        let rows = rows_of(&root).await;
        for (mark, _) in &got {
            assert_eq!(*mark, Mark::of(&rows, mark.n as usize));
        }
        assert!(got.windows(2).all(|w| w[0].0.n < w[1].0.n), "{got:?}");

        seed(&root, &fills[1..2]).await;
        let later = round(&ours(), "AMD", Side::Buy, 1);
        seed(&root, &later).await;
        let after = facts(&mut feed, 1).await;
        assert_eq!(kinds(&after), [later[2].kind.clone()]);
    }

    /// A feed resumed on a root reopened over the same files from a mark
    /// taken on the first delivers the rest, none again and none missed, then
    /// what the second root journals.
    #[tokio::test(flavor = "multi_thread")]
    async fn the_feed_resumes_from_its_ordinal_across_a_reopen() {
        let dir = tempfile::tempdir().unwrap();
        let first = rows_root(dir.path(), vec![breakout()]).await;
        let mut on_first = feed(&first, Mark::START).await;
        let (id, rows) = placed(&ours(), "AMD", Side::Buy, 2);
        seed(&first, &rows).await;
        seed(&first, &[filled(id, "AMD", Side::Buy, 1, "1")]).await;
        seed(&first, &[filled(id, "AMD", Side::Buy, 1, "2"), ended(id)]).await;
        seed(&first, &round(&ours(), "AMD", Side::Sell, 2)).await;
        let all = facts(&mut on_first, 5).await;
        let resume = all[1].0;
        first.quiesce().await;
        drop((on_first, first));

        let second = rows_root(dir.path(), vec![breakout()]).await;
        let mut on_second = feed(&second, resume).await;
        let (mark, halt) = next(&mut on_second).await;
        assert!(matches!(halt, Fact::Halt { .. }), "{halt:?}");
        assert_eq!(mark, resume);
        let rest = facts(&mut on_second, 3).await;
        assert_eq!(
            rest.iter().map(shown).collect::<Vec<_>>(),
            all[2..].iter().map(shown).collect::<Vec<_>>()
        );
        let later = round(&ours(), "AMD", Side::Buy, 1);
        seed(&second, &later).await;
        let more = facts(&mut on_second, 1).await;
        assert_eq!(kinds(&more), [later[2].kind.clone()]);
        assert!(more[0].0.n > all[4].0.n, "{more:?}");
    }

    /// A hold on the source is sent as it lands, and its release after it.
    #[tokio::test(flavor = "multi_thread")]
    async fn the_feed_sends_a_hold_and_its_release() {
        let dir = tempfile::tempdir().unwrap();
        let root = rows_root(dir.path(), vec![breakout()]).await;
        let mut feed = feed(&root, Mark::START).await;
        let (_, first) = next(&mut feed).await;
        assert_eq!(
            first,
            Fact::Halt {
                latched: None,
                held: BTreeMap::new(),
                breaks: vec![],
            }
        );

        (root.hold(SEAT, Holder::Person, "stop"))
            .await
            .expect("held");
        loop {
            if let (_, Fact::Halt { held, .. }) = next(&mut feed).await
                && held.get(&Holder::Person).map(String::as_str) == Some("stop")
            {
                break;
            }
        }
        assert!(root.release(SEAT, Holder::Person).await);
        loop {
            if let (_, Fact::Halt { held, .. }) = next(&mut feed).await
                && held.is_empty()
            {
                break;
            }
        }
    }

    /// Another seat's, a person's rows and an adjustment of another owner's
    /// position are skipped though they count in the marks; the source's held
    /// exit's rows and an adjustment of its own position are its own.
    #[tokio::test(flavor = "multi_thread")]
    async fn the_feed_skips_another_sources_rows() {
        let dir = tempfile::tempdir().unwrap();
        let root = rows_root(dir.path(), vec![breakout()]).await;
        let mut feed = feed(&root, Mark::START).await;
        let other = OrderSource::Seat("desk/other".into());
        seed(&root, &round(&other, "MSFT", Side::Buy, 2)).await;
        seed(&root, &round(&OrderSource::Human, "QQQ", Side::Buy, 5)).await;
        let bought = round(&ours(), "AMD", Side::Buy, 2);
        seed(&root, &bought).await;
        seed(&root, &[offset("MSFT", -1)]).await;
        seed(&root, &[offset("AMD", -1)]).await;
        let sold = round(&exit_of(&ours()), "AMD", Side::Sell, 1);
        seed(&root, &sold).await;

        let got = facts(&mut feed, 5).await;
        assert_eq!(
            got.iter().map(|f| shown(f).1).collect::<Vec<_>>(),
            ["filled", "ended", "adjusted", "filled", "ended"]
        );
        assert_eq!(
            kinds(&got),
            [
                bought[2].kind.clone(),
                bought[3].kind.clone(),
                offset("AMD", -1).kind,
                sold[2].kind.clone(),
                sold[3].kind.clone(),
            ]
        );
        let rows = rows_of(&root).await;
        for fact in &got {
            let (mark, _, kind) = shown(fact);
            assert_eq!(rows[mark.n as usize - 1].kind, kind);
        }
    }

    /// A mark past the stream's rows is refused, naming the mark and the
    /// stream's length.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_feed_past_the_streams_end_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let root = rows_root(dir.path(), vec![breakout()]).await;
        seed(&root, &round(&ours(), "AMD", Side::Buy, 1)).await;
        let len = rows_of(&root).await.len() as u64;
        let past = Mark {
            n: len + 1,
            at: Some(taji_types::clock::now()),
        };
        let refused = root.owner_feed(&ours(), ACCOUNT, past).await.err();
        assert!(
            matches!(
                &refused,
                Some(TradingError::FeedPastEnd { account, after, len: l })
                    if account == ACCOUNT && *after == len + 1 && *l == len
            ),
            "{refused:?}"
        );
    }

    /// A fill after the mark of an order placed before it is the source's.
    #[tokio::test(flavor = "multi_thread")]
    async fn the_feed_names_a_fill_whose_intent_precedes_its_cursor() {
        let dir = tempfile::tempdir().unwrap();
        let root = rows_root(dir.path(), vec![breakout()]).await;
        let (id, rows) = placed(&ours(), "AMD", Side::Buy, 1);
        seed(&root, &rows).await;
        let rows = rows_of(&root).await;
        let after = Mark::of(&rows, rows.len());
        let fill = filled(id, "AMD", Side::Buy, 1, "1");
        seed(&root, std::slice::from_ref(&fill)).await;

        let mut feed = feed(&root, after).await;
        let got = facts(&mut feed, 1).await;
        assert_eq!(kinds(&got), [fill.kind]);
        assert_eq!(got[0].0.n, after.n + 1);
    }

    /// The halt state a feed opens with carries the mark it opened after,
    /// not the mark of the stream's last row.
    #[tokio::test(flavor = "multi_thread")]
    async fn the_first_halt_carries_the_cursor_not_the_streams_end() {
        let dir = tempfile::tempdir().unwrap();
        let root = rows_root(dir.path(), vec![breakout()]).await;
        let first = round(&ours(), "AMD", Side::Buy, 1);
        seed(&root, &first).await;
        let second = round(&ours(), "AMD", Side::Buy, 1);
        seed(&root, &second).await;
        let rows = rows_of(&root).await;
        let after = Mark::of(&rows, rows.len() - second.len());

        let mut feed = feed(&root, after).await;
        let (mark, halt) = next(&mut feed).await;
        assert!(matches!(halt, Fact::Halt { .. }), "{halt:?}");
        assert_eq!(mark, after);
        assert_ne!(mark, Mark::of(&rows, rows.len()));
        let got = facts(&mut feed, 2).await;
        assert_eq!(
            kinds(&got),
            [second[2].kind.clone(), second[3].kind.clone()]
        );
    }

    /// A hold landing after a fill the feed has not yet delivered is sent
    /// after that fill, its mark no further than the fill's.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_halt_never_carries_a_mark_past_an_undelivered_fill() {
        let dir = tempfile::tempdir().unwrap();
        let root = rows_root(dir.path(), vec![breakout()]).await;
        let mut feed = feed(&root, Mark::START).await;
        next(&mut feed).await;
        let bought = round(&ours(), "AMD", Side::Buy, 1);
        seed(&root, &bought).await;
        (root.hold(SEAT, Holder::Person, "stop"))
            .await
            .expect("held");

        let mut got = Vec::new();
        while !got
            .iter()
            .any(|(_, f): &(Mark, Fact)| matches!(f, Fact::Halt { held, .. } if !held.is_empty()))
        {
            got.push(next(&mut feed).await);
        }
        let held = got.len() - 1;
        let delivered: Vec<&(Mark, Fact)> = got
            .iter()
            .filter(|(_, f)| !matches!(f, Fact::Halt { .. }))
            .collect();
        assert_eq!(
            delivered.len(),
            2,
            "the fill and its end before the hold: {got:?}"
        );
        for (i, (mark, fact)) in got.iter().enumerate() {
            if matches!(fact, Fact::Halt { .. }) {
                assert!(
                    got[i..]
                        .iter()
                        .all(|(later, f)| { matches!(f, Fact::Halt { .. }) || later.n > mark.n }),
                    "a halt at {mark:?} before a fact it passes: {got:?}"
                );
            }
        }
        assert!(got[held].0.n >= delivered[1].0.n, "{got:?}");
    }

    /// More appends than the notification ring holds, none read until the
    /// last: every fill is still delivered, in order.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_lagged_feed_misses_no_row() {
        let dir = tempfile::tempdir().unwrap();
        let root = rows_root(dir.path(), vec![breakout()]).await;
        // The boot pass ended before any fill: one landing among them journals
        // the sim's missing position between two, and the marks skip it.
        until_async("the boot pass seated", || {
            root.read_model().venue_held().as_of(ACCOUNT).is_some()
        })
        .await;
        let mut feed = feed(&root, Mark::START).await;
        next(&mut feed).await;
        let (id, rows) = placed(&ours(), "AMD", Side::Buy, 300);
        seed(&root, &rows).await;
        let fills: Vec<NewEvent> = (0..300)
            .map(|n| filled(id, "AMD", Side::Buy, 1, &n.to_string()))
            .collect();
        for fill in &fills {
            seed(&root, std::slice::from_ref(fill)).await;
        }

        let got = facts(&mut feed, 300).await;
        assert_eq!(
            kinds(&got),
            fills.iter().map(|f| f.kind.clone()).collect::<Vec<_>>()
        );
        assert!(got.windows(2).all(|w| w[1].0.n == w[0].0.n + 1), "{got:?}");
    }

    /// An account the root does not bring up, or a quiesced root's, is
    /// refused.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_feed_on_an_account_not_brought_up_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let root = rows_root(dir.path(), vec![breakout()]).await;
        let refused = root.owner_feed(&ours(), "nobody", Mark::START).await.err();
        assert!(
            matches!(&refused, Some(TradingError::UnknownAccount(a)) if a == "nobody"),
            "{refused:?}"
        );
        root.quiesce().await;
        let refused = root.owner_feed(&ours(), ACCOUNT, Mark::START).await.err();
        assert!(
            matches!(&refused, Some(TradingError::UnknownAccount(a)) if a == ACCOUNT),
            "{refused:?}"
        );
    }

    /// A mark taken on a stream whose file was then lost, the stream
    /// regrown past it, is refused as moved, never resumed at another row.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_feed_resumed_on_a_replaced_stream_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let first = rows_root(dir.path(), vec![breakout()]).await;
        seed(&first, &round(&ours(), "AMD", Side::Buy, 1)).await;
        let rows = rows_of(&first).await;
        let taken = Mark::of(&rows, rows.len());
        first.quiesce().await;
        drop(first);
        let file = sim_config(dir.path(), ACCOUNT).journal_path(ACCOUNT);
        std::fs::remove_file(&file).expect("the journal file is removed");

        let second = rows_root(dir.path(), vec![breakout()]).await;
        while (rows_of(&second).await.len() as u64) < taken.n + 1 {
            seed(&second, &round(&ours(), "AMD", Side::Buy, 1)).await;
        }
        let refused = second.owner_feed(&ours(), ACCOUNT, taken).await.err();
        assert!(
            matches!(
                &refused,
                Some(TradingError::FeedMoved { account, n }) if account == ACCOUNT && *n == taken.n
            ),
            "{refused:?}"
        );
    }

    /// A reseat ends the old root's feed; one opened on the new root from
    /// the last mark the old one sent delivers the new root's rows, none of
    /// the old again.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_feed_ends_on_a_reseat_and_resumes_on_the_next_root_with_no_repeat_or_gap() {
        let dir = tempfile::tempdir().unwrap();
        let quiet = Carry::hub(Hub::quiet(tokio::runtime::Handle::current()));
        let first = carried(dir.path(), quiet).await;
        let mut on_first = feed(&first, Mark::START).await;
        seed(&first, &round(&ours(), "AMD", Side::Buy, 1)).await;
        seed(&first, &round(&ours(), "AMD", Side::Sell, 1)).await;
        let sent = facts(&mut on_first, 4).await;
        let resume = sent[3].0;
        let carry = first.carry();
        first.quiesce().await;
        let ended = tokio::time::timeout(Duration::from_secs(60), on_first.next()).await;
        assert!(
            matches!(ended, Ok(None)),
            "the feed ends at the reseat: {ended:?}"
        );

        let second = carried(dir.path(), carry).await;
        drop(first);
        let later = round(&ours(), "AMD", Side::Buy, 1);
        seed(&second, &later).await;
        let mut on_second = feed(&second, resume).await;
        let (mark, halt) = next(&mut on_second).await;
        assert!(matches!(halt, Fact::Halt { .. }), "{halt:?}");
        assert_eq!(mark, resume);
        let got = facts(&mut on_second, 2).await;
        assert_eq!(kinds(&got), [later[2].kind.clone(), later[3].kind.clone()]);
    }

    /// A feed whose root is dropped ends.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_dropped_root_ends_its_feed() {
        let dir = tempfile::tempdir().unwrap();
        let root = rows_root(dir.path(), vec![breakout()]).await;
        let mut feed = feed(&root, Mark::START).await;
        next(&mut feed).await;
        drop(root);
        let ended = tokio::time::timeout(Duration::from_secs(60), feed.next()).await;
        assert!(matches!(ended, Ok(None)), "{ended:?}");
    }

    /// A feed opened from [`crate::read_model::Facts::through`] delivers
    /// the first fact `facts` did not read, and none it did.
    #[tokio::test(flavor = "multi_thread")]
    async fn facts_through_resumes_the_feed_with_no_gap() {
        let dir = tempfile::tempdir().unwrap();
        let root = rows_root(dir.path(), vec![breakout()]).await;
        let (id, rows) = placed(&ours(), "AMD", Side::Buy, 2);
        seed(&root, &rows).await;
        seed(&root, &[filled(id, "AMD", Side::Buy, 1, "1")]).await;
        let read = (root.read_model().facts(ACCOUNT, &ours(), &breakout().gate))
            .await
            .expect("the facts read");

        let mut feed = feed(&root, read.through).await;
        let second = filled(id, "AMD", Side::Buy, 1, "2");
        seed(&root, std::slice::from_ref(&second)).await;
        let got = facts(&mut feed, 1).await;
        assert_eq!(kinds(&got), [second.kind]);
        assert_eq!(got[0].0.n, read.through.n + 1);
    }

    /// An account whose name sorts before [`ACCOUNT`]'s, and one after.
    const BEFORE: &str = "a_paper_xxxx";
    const AFTER: &str = "z_paper_xxxx";

    /// A sim root on [`ACCOUNT`] and `other` over the files in `dir`.
    async fn beside(dir: &std::path::Path, other: &str) -> Arc<TradingRoot> {
        let mut config = TradingConfig {
            carry: Some(Carry::hub(Hub::quiet(tokio::runtime::Handle::current()))),
            seat_gates: vec![breakout()],
            ..sim_config(dir, ACCOUNT)
        };
        config.accounts.push(AccountConfig {
            account: other.to_string(),
            arm: Arm::Sim,
            hash: String::new(),
            tail: String::new(),
        });
        TradingRoot::boot(&config).await.expect("the sim arms boot")
    }

    /// `event` journaled on `account`, an intent it carries placed there.
    fn on(account: &str, event: &NewEvent) -> NewEvent {
        let kind = match &event.kind {
            EventKind::IntentReceived { intent } => EventKind::IntentReceived {
                intent: OrderIntent {
                    account: account.to_string(),
                    ..intent.clone()
                },
            },
            kind => kind.clone(),
        };
        NewEvent::new(account, event.ts, kind)
    }

    /// The intent id `rows` opens with.
    fn intent_of(rows: &[NewEvent]) -> Uuid {
        match &rows[0].kind {
            EventKind::IntentReceived { intent } => intent.intent_id,
            kind => panic!("not an intent: {kind:?}"),
        }
    }

    /// An intent id of [`ACCOUNT`]'s sent to another account, and one of the
    /// other's sent to [`ACCOUNT`], are each refused: a reopen, whichever
    /// account sorts first, keeps every row in its place, so a feed resumed
    /// from any mark sent before it sends the same facts at the same marks.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_feed_resumes_after_a_cross_account_intent_id_was_refused() {
        for other in [BEFORE, AFTER] {
            let dir = tempfile::tempdir().unwrap();
            let first = beside(dir.path(), other).await;
            let mut on_first = feed(&first, Mark::START).await;
            let mine = round(&ours(), "AMD", Side::Buy, 1);
            seed(&first, &mine).await;
            let (_, theirs) = placed(&ours(), "AMD", Side::Buy, 1);
            let theirs: Vec<NewEvent> = theirs.iter().map(|e| on(other, e)).collect();
            seed(&first, &theirs).await;
            for (to, reused, holder) in [(other, &mine[0], ACCOUNT), (ACCOUNT, &theirs[0], other)] {
                let refused = first.seed(&[on(to, reused)]).await;
                let id = intent_of(std::slice::from_ref(reused));
                assert!(
                    matches!(
                        &refused,
                        Err(stadium::JournalError::IntentIdOnAnotherStream { intent_id, stream_id })
                            if *intent_id == id && stream_id == holder
                    ),
                    "{other}: {refused:?}"
                );
            }
            let later = round(&ours(), "AMD", Side::Sell, 1);
            seed(&first, &later).await;
            let live = facts(&mut on_first, 4).await;
            first.quiesce().await;
            drop((on_first, first));

            let second = beside(dir.path(), other).await;
            assert!(second.handle(other).is_some(), "{other} is up");
            for i in 0..=live.len() {
                let after = i.checked_sub(1).map_or(Mark::START, |last| live[last].0);
                let mut resumed = feed(&second, after).await;
                let rest = facts(&mut resumed, live.len() - i).await;
                assert_eq!(
                    rest.iter().map(shown).collect::<Vec<_>>(),
                    live[i..].iter().map(shown).collect::<Vec<_>>(),
                    "{other}: resumed after {after:?}"
                );
            }
        }
    }

    /// A batch refused on a disk that will not truncate it leaves a fill
    /// [`ACCOUNT`]'s fold never held, and the account takes no later row:
    /// the reopened feed sends that fill once, after every fact sent before
    /// it, and every fact sent before at its own mark.
    #[cfg(target_os = "linux")]
    #[tokio::test(flavor = "multi_thread")]
    async fn a_feed_resumes_after_a_failed_roll_back() {
        use std::io::{Read, Seek, SeekFrom, Write};
        let dir = tempfile::tempdir().unwrap();
        let path = |account: &str| sim_config(dir.path(), account).journal_path(account);
        let first = beside(dir.path(), AFTER).await;
        let mut on_first = feed(&first, Mark::START).await;
        let (id, rows) = placed(&ours(), "AMD", Side::Buy, 3);
        seed(&first, &rows).await;
        let fills: Vec<NewEvent> = ["1", "2", "3"]
            .map(|exec| filled(id, "AMD", Side::Buy, 1, exec))
            .into();
        seed(&first, &fills[..1]).await;
        // ACCOUNT's file as a sealed memfd: it grows, and never shrinks back.
        let sealed: std::fs::File =
            rustix::fs::memfd_create("journal", rustix::fs::MemfdFlags::ALLOW_SEALING)
                .expect("a memfd")
                .into();
        (&sealed)
            .write_all(&std::fs::read(path(ACCOUNT)).expect("the file"))
            .expect("its lines");
        rustix::fs::fcntl_add_seals(&sealed, rustix::fs::SealFlags::SHRINK).expect("sealed");
        let journal = first.journal();
        journal.swap_file(ACCOUNT, sealed.try_clone().expect("a handle"));
        // A read-only handle in AFTER's place: its write fails after ACCOUNT's landed.
        let unwritable = std::fs::File::open(path(AFTER)).expect("the other file");
        journal.swap_file(AFTER, unwritable);

        let refused = first
            .seed(&[fills[1].clone(), on(AFTER, &offset("MSFT", 1))])
            .await;
        assert!(
            matches!(refused, Err(stadium::JournalError::Backend(_))),
            "{refused:?}"
        );
        let later = first.seed(&fills[2..]).await;
        assert!(
            matches!(later, Err(stadium::JournalError::Unavailable(_))),
            "{later:?}"
        );
        let live = facts(&mut on_first, 1).await;
        assert_eq!(kinds(&live), [fills[0].kind.clone()]);
        assert_eq!(rows_of(&first).await.len() as u64, live[0].0.n);
        first.quiesce().await;
        drop((on_first, first));
        let mut held = Vec::new();
        (&sealed).seek(SeekFrom::Start(0)).expect("rewound");
        (&sealed).read_to_end(&mut held).expect("its lines");
        std::fs::write(path(ACCOUNT), held).expect("the file as the memfd holds it");

        let second = beside(dir.path(), AFTER).await;
        let mut resumed = feed(&second, live[0].0).await;
        let (mark, halt) = next(&mut resumed).await;
        assert!(matches!(halt, Fact::Halt { .. }), "{halt:?}");
        assert_eq!(mark, live[0].0);
        let left = facts(&mut resumed, 1).await;
        assert_eq!(kinds(&left), [fills[1].kind.clone()]);
        assert_eq!(left[0].0.n, live[0].0.n + 1);
        let mut whole = feed(&second, Mark::START).await;
        assert_eq!(
            facts(&mut whole, 2)
                .await
                .iter()
                .map(shown)
                .collect::<Vec<_>>(),
            [&live[0], &left[0]].map(shown)
        );
        seed(&second, &fills[2..]).await;
        let resent = facts(&mut resumed, 1).await;
        assert_eq!(kinds(&resent), [fills[2].kind.clone()]);
        let rows = rows_of(&second).await;
        assert_eq!(resent[0].0, Mark::of(&rows, resent[0].0.n as usize));
        assert!(resent[0].0.n > left[0].0.n, "{resent:?}");
    }
}
