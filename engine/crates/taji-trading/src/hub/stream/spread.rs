//! A `spread:` item's quotes upstream: one per spread key, on the first option
//! quoter in [`Hub::source`]'s order that streams every leg, the legs never
//! mixing providers. A provider that streams a spread as one instrument
//! ([`crate::hub::plugin::Facts::streams_spreads`]) streams it so; every other,
//! and one whose source declines it, is composed ([`Composed`]): each leg's
//! own quotes upstream, shared with any other reader of that contract, netted
//! on every leg update. A row's `last` is always null: no linked vendor serves
//! a complex-order print.

use std::collections::{BTreeMap, HashMap};
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Weak};

use taji_brokerage::intent::Leg;
use taji_brokerage::{
    DataProduct, EquitySession, Get, InstrumentClass, Missing, Policy, ProviderId, QuoteTick,
    ReadError, StreamAsk, Subject, Update,
};

use super::{Native, TickAsk, TickEvent, TickTx};
use crate::error::TradingError;
use crate::hub::{Hub, products};

/// A composed spread's legs' newest books, netted ([`taji_brokerage::spread::net_by`])
/// on each leg's update.
#[derive(Debug)]
pub struct Composed {
    symbol: String,
    legs: Vec<Leg>,
    provider: ProviderId,
    books: HashMap<String, QuoteTick>,
    /// The `Shut` last said, until a row goes out.
    said: Option<String>,
}

impl Composed {
    #[must_use]
    pub fn new(legs: &[Leg], provider: ProviderId) -> Self {
        Self {
            symbol: Subject::Spread(legs.to_vec()).key(),
            legs: legs.to_vec(),
            provider,
            books: HashMap::new(),
            said: None,
        }
    }

    /// The spread's event after a leg's `update`: its row once every leg's
    /// newest book is priced and uncrossed ([`crate::hub::priced`]), a leg
    /// asked with no bid counted at a 0.00 bid; a
    /// `Shut` naming a quoted leg that is not, once per reason, or the leg's
    /// source shutting; a leg's lapse or refusal the spread's, naming it (a
    /// plan refusal moves the spread to the next provider); else nothing (a
    /// leg not yet quoted).
    pub fn on(&mut self, update: Update) -> Option<TickEvent> {
        match update {
            Update::Quote(quote) => {
                self.books.insert(quote.symbol.clone(), quote);
                self.netted()
            }
            Update::Shut { symbol, reason, .. } => {
                self.books.remove(&symbol.key());
                let why = format!("{}: {reason}", symbol.key());
                self.said = Some(why.clone());
                Some(TickEvent::Shut(why))
            }
            Update::Lapsed { symbol, reason, .. } => Some(TickEvent::Lapsed(format!(
                "{}: its quotes lapsed: {reason}",
                symbol.key()
            ))),
            Update::Refused(Missing { symbol, error, .. }) => {
                let why = format!("{}: {}", symbol.key(), crate::hub::reason(&error));
                Some(match error {
                    ReadError::NotServed { .. } => TickEvent::PlanRefused(why),
                    error => TickEvent::Refused {
                        status: error.status(),
                        why,
                    },
                })
            }
            _ => None,
        }
    }

    fn netted(&mut self) -> Option<TickEvent> {
        let mut books = Vec::with_capacity(self.legs.len());
        let mut waiting = false;
        for leg in &self.legs {
            let id = leg.instrument.id();
            let Some(book) = self.books.get(&id) else {
                waiting = true;
                continue;
            };
            // The per-contract sources state a zero bid as none; the venue's
            // own net counts it 0.00, and so does this.
            let zeroed =
                (book.bid_price.is_none() && book.ask_price.is_some()).then(|| QuoteTick {
                    bid_price: Some(rust_decimal::Decimal::ZERO),
                    ..book.clone()
                });
            let book = zeroed.as_ref().unwrap_or(book);
            match crate::hub::priced(book) {
                Some(priced) => books.push((leg.instrument.clone(), priced, book.delayed)),
                None => {
                    let why = match (book.bid_price, book.ask_price) {
                        (_, None) => "no ask",
                        (Some(bid), Some(ask)) if bid > ask => "crossed",
                        _ => "a delayed book of unknown age",
                    };
                    let why = format!("{id}: {why}");
                    if self.said.as_ref() == Some(&why) {
                        return None;
                    }
                    self.said = Some(why.clone());
                    return Some(TickEvent::Shut(why));
                }
            }
        }
        // A leg not yet quoted holds the row back, unsaid.
        if waiting {
            return None;
        }
        let net = taji_brokerage::spread::net_by(&self.legs, |instrument| {
            (books.iter()).find_map(|(of, (bid, ask, at), _)| {
                (of == instrument).then_some((*bid, *ask, Some(*at)))
            })
        })?;
        // Delayed if any leg is, live only if every leg says so.
        let delayed = if (books.iter()).any(|(.., delayed)| *delayed == Some(true)) {
            Some(true)
        } else {
            (books.iter())
                .all(|(.., delayed)| *delayed == Some(false))
                .then_some(false)
        };
        self.said = None;
        Some(TickEvent::Quote(QuoteTick {
            volume: None,
            day: None,
            symbol: self.symbol.clone(),
            class: InstrumentClass::Option,
            provider: self.provider,
            bid_price: Some(net.bid),
            ask_price: Some(net.ask),
            bid_size: None,
            ask_size: None,
            ts_event: (net.ts).and_then(|ts| i64::try_from(ts.as_nanosecond()).ok()),
            ts_init: crate::hub::now_ns(),
            delayed,
            halted: None,
            session: None,
        }))
    }
}

impl Hub {
    /// The provider `legs` stream on: the first of the first leg's
    /// [`Hub::source`] order that streams every leg.
    ///
    /// # Errors
    /// A leg's refusal, naming it; `NotServed` where no one provider streams
    /// every leg.
    pub(super) fn spread_source(
        &self,
        legs: &[Leg],
        policy: &Policy,
    ) -> Result<ProviderId, ReadError> {
        let now = taji_types::clock::now().as_second();
        let orders = (legs.iter())
            .map(|leg| {
                let item = Subject::Instrument(leg.instrument.clone());
                let read = Get::new(DataProduct::Quotes, vec![item.clone()], now);
                let class = leg.instrument.class();
                self.source(&read, products::Span::Live, class, policy)
                    .map_err(|error| match error {
                        ReadError::NotServed {
                            product,
                            class,
                            skipped,
                            reason,
                            tried,
                        } => ReadError::NotServed {
                            product,
                            class,
                            skipped,
                            reason: format!("{item}: {reason}"),
                            tried,
                        },
                        error => error,
                    })
            })
            .collect::<Result<Vec<_>, _>>()?;
        let (first, rest) = orders.split_first().ok_or_else(|| ReadError::BadAsk {
            reason: "a spread takes legs".into(),
        })?;
        (first.iter().copied())
            .find(|p| rest.iter().all(|order| order.contains(p)))
            .ok_or_else(|| ReadError::NotServed {
                tried: Vec::new(),
                product: DataProduct::Quotes,
                class: Some(InstrumentClass::Option),
                skipped: Vec::new(),
                reason: format!(
                    "{}: no one provider streams every leg",
                    Subject::Spread(legs.to_vec())
                ),
            })
    }

    /// `ask`'s spread on `provider` onto `tx`, and whether natively: the
    /// vendor's own stream ([`super::super::plugin::Source::open_spread`])
    /// where it streams spreads, else composed ([`composed`]), as where its
    /// source declines (`NoSource`).
    pub(super) fn open_spread(
        &self,
        ask: &TickAsk,
        legs: &[Leg],
        provider: ProviderId,
        tx: TickTx,
    ) -> Result<(tokio::task::AbortHandle, Native), TradingError> {
        if (self.plugin(provider)).is_ok_and(|source| source.facts().streams_spreads) {
            let native: Native = Arc::new(AtomicBool::new(true));
            match self.native_spread(ask, legs, provider, tx.clone(), &native) {
                Err(TradingError::NoSource(why)) => {
                    log::info!("hub: {} composed on {}: {why}", ask.asked, provider.wire());
                }
                opened => return opened.map(|task| (task, native)),
            }
        }
        let task = (self.runtime)
            .spawn(composed(self.me.clone(), legs.to_vec(), provider, tx))
            .abort_handle();
        Ok((task, Arc::new(AtomicBool::new(false))))
    }

    /// `p`'s own stream of `legs`, or the test's fake source.
    fn native_spread(
        &self,
        ask: &TickAsk,
        legs: &[Leg],
        p: ProviderId,
        tx: TickTx,
        native: &Native,
    ) -> Result<tokio::task::AbortHandle, TradingError> {
        #[cfg(any(test, feature = "test-support"))]
        if (self.ticks.fake.lock())
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .is_some()
        {
            return self.source_ticks(ask, p, tx);
        }
        Ok((self.plugin(p)?).open_spread(&self.cx(p), ask, legs, tx, native.clone())?)
    }
}

/// Each leg's quotes on `provider` held ([`Hub::stream`], pinned), [`Composed`]'s
/// events sent onto `tx` until a leg ends them; an abort drops the legs' holds.
pub(crate) async fn composed(hub: Weak<Hub>, legs: Vec<Leg>, provider: ProviderId, tx: TickTx) {
    let ask = StreamAsk {
        product: DataProduct::Quotes,
        symbols: (legs.iter())
            .map(|leg| Subject::Instrument(leg.instrument.clone()))
            .collect(),
        timeframe: None,
        since_utc: None,
        session: Some(EquitySession::H24),
        words: BTreeMap::new(),
    };
    // Each consumer's own policy judges the spread's rows.
    let policy = Policy {
        provider: Some(provider),
        ..crate::hub::quote_policy()
    };
    let opened = match hub.upgrade() {
        Some(hub) => hub.stream(&ask, &policy),
        None => return,
    };
    let mut feed = match opened {
        Ok(feed) => feed,
        Err(error) => {
            let _ = tx.send(TickEvent::Refused {
                status: error.status(),
                why: crate::hub::reason(&error).to_string(),
            });
            return;
        }
    };
    let mut composed = Composed::new(&legs, provider);
    while let Some(update) = feed.recv().await {
        let event = composed.on(update);
        let end = matches!(
            event,
            Some(TickEvent::Lapsed(_) | TickEvent::Refused { .. } | TickEvent::PlanRefused(_))
        );
        if let Some(event) = event
            && (tx.send(event).is_err() || end)
        {
            return;
        }
    }
    let _ = tx.send(TickEvent::Lapsed("the legs' upstreams ended".into()));
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use rust_decimal::Decimal;
    use taji_brokerage::{InstrumentClass, ProviderId, ReadError, StreamAsk, TradeTick, Update};

    use super::super::{Feed, TickEvent, TickTx, quote_tick};
    use crate::hub::Hub;
    use crate::hub::tests::{FakeStream, settle};

    const LONG: &str = "AAPL261218C00330000";
    const SHORT: &str = "AAPL261218C00340000";

    /// Each open's item key, provider and sender, in order.
    type Opens = Arc<Mutex<Vec<(String, ProviderId, TickTx)>>>;

    /// A hub linked to `providers` whose every tick upstream is a task holding
    /// its sender, recorded in `Opens`, until aborted.
    fn faked(providers: &[ProviderId]) -> (Arc<Hub>, Opens) {
        let hub = Hub::new(
            (providers.iter())
                .map(|p| {
                    (
                        *p,
                        FakeStream::new() as Arc<dyn taji_brokerage::traits::LiveStream>,
                    )
                })
                .collect(),
            tokio::runtime::Handle::current(),
        );
        let opens: Opens = Arc::default();
        let held = opens.clone();
        *hub.ticks.fake.lock().expect("the fake") = Some(Arc::new(move |ask, provider, tx| {
            held.lock()
                .expect("the opens")
                .push((ask.symbol(), provider, tx.clone()));
            Ok(tokio::spawn(async move {
                let _held = tx;
                std::future::pending::<()>().await;
            })
            .abort_handle())
        }));
        (hub, opens)
    }

    fn spread() -> String {
        format!("spread:buy:1:{LONG},sell:1:{SHORT}")
    }

    fn open(hub: &Arc<Hub>, item: &str) -> Result<Feed, ReadError> {
        let ask = StreamAsk {
            product: taji_brokerage::DataProduct::Quotes,
            symbols: vec![item.parse().expect("an item")],
            timeframe: None,
            since_utc: None,
            session: Some(taji_brokerage::EquitySession::H24),
            words: std::collections::BTreeMap::new(),
        };
        hub.stream(&ask, &crate::hub::quote_policy())
    }

    /// The keys opened, in order.
    fn keys(opens: &Opens) -> Vec<String> {
        (opens.lock().expect("the opens").iter())
            .map(|(key, ..)| key.clone())
            .collect()
    }

    /// `event` onto `key`'s newest upstream.
    fn send(opens: &Opens, key: &str, event: TickEvent) {
        let opens = opens.lock().expect("the opens");
        let (.., tx) = (opens.iter().rev())
            .find(|(k, ..)| k == key)
            .expect("an upstream opened");
        tx.send(event).expect("a consumer holds it");
    }

    fn book(key: &str, bid: Option<i64>, ask: Option<i64>, at: i64) -> TickEvent {
        let price = |cents: i64| Decimal::new(cents, 2);
        TickEvent::Quote(
            quote_tick(
                (key, InstrumentClass::Option, taji_ibkr::provider()),
                [bid.map(price), ask.map(price), None, None],
                (Some(at), at),
                None,
            )
            .expect("a side"),
        )
    }

    /// Each update the feed has heard once `done` holds of them: events reach
    /// it in the order sent, so what `done` waits for is the last thing sent
    /// and nothing an earlier event made is missing.
    async fn drained(feed: &mut Feed, done: impl Fn(&[Update]) -> bool) -> Vec<Update> {
        let mut heard = Vec::new();
        settle("the compose task ran", || {
            heard.extend(feed.drain());
            done(&heard)
        })
        .await;
        heard
    }

    /// `done` for `n` nets.
    fn nets_of(n: usize) -> impl Fn(&[Update]) -> bool {
        move |updates| nets(updates).len() >= n
    }

    fn lapsed(updates: &[Update]) -> bool {
        updates.iter().any(|u| matches!(u, Update::Lapsed { .. }))
    }

    fn shut(updates: &[Update]) -> bool {
        updates.iter().any(|u| matches!(u, Update::Shut { .. }))
    }

    /// The net quotes among `updates`: bid, ask, `ts_event`.
    fn nets(updates: &[Update]) -> Vec<(Decimal, Decimal, Option<i64>)> {
        (updates.iter())
            .filter_map(|update| match update {
                Update::Quote(q) => Some((q.bid_price?, q.ask_price?, q.ts_event)),
                _ => None,
            })
            .collect()
    }

    /// A spread's feed, once its legs opened.
    async fn composed(hub: &Arc<Hub>, opens: &Opens) -> Feed {
        let feed = open(hub, &spread()).expect("served");
        settle("both legs opened", || keys(opens).len() == 2).await;
        feed
    }

    /// Both legs priced: buy 5.00/5.20 at 10, sell 2.00/2.10 at 20.
    fn priced(opens: &Opens) {
        send(opens, LONG, book(LONG, Some(500), Some(520), 10));
        send(opens, SHORT, book(SHORT, Some(200), Some(210), 20));
    }

    /// A spread a source composes through its `Cx` holds the hub only weakly
    /// while it streams: the hub drops with its last outside handle.
    #[tokio::test]
    async fn a_spread_composed_through_a_cx_keeps_no_hub_alive() {
        let (hub, opens) = faked(&[taji_ibkr::provider()]);
        let taji_brokerage::Subject::Spread(legs) = spread().parse().expect("a spread") else {
            panic!("a spread");
        };
        let cx = hub.cx(taji_ibkr::provider());
        let (tx, _rx) = crate::hub::tick_channel(16);
        let task = tokio::spawn(async move { cx.composed(legs, tx).await });
        settle("both legs opened", || keys(&opens).len() == 2).await;
        let held = Arc::downgrade(&hub);
        drop(hub);
        assert!(
            held.upgrade().is_none(),
            "the composed spread holds the hub"
        );
        task.abort();
    }

    #[tokio::test]
    async fn a_composed_spread_nets_each_leg_tick_once_every_leg_is_priced() {
        let (hub, opens) = faked(&[taji_ibkr::provider()]);
        let mut feed = composed(&hub, &opens).await;
        assert_eq!(keys(&opens), [LONG, SHORT]);
        assert_eq!(feed.native(&spread().parse().unwrap()), Some(false));
        send(&opens, LONG, book(LONG, Some(500), Some(520), 10));
        send(&opens, SHORT, book(SHORT, Some(200), Some(210), 20));
        let d = |cents| Decimal::new(cents, 2);
        // At the older leg's time, and no row before it: the leg unquoted.
        assert_eq!(
            nets(&drained(&mut feed, nets_of(1)).await),
            [(d(290), d(320), Some(10))]
        );
        send(&opens, LONG, book(LONG, Some(510), Some(520), 30));
        let updates = drained(&mut feed, nets_of(1)).await;
        assert_eq!(nets(&updates), [(d(300), d(320), Some(20))]);
        let Update::Quote(row) = &updates[0] else {
            panic!("{updates:?}")
        };
        assert_eq!(row.symbol, spread().trim_start_matches("spread:"));
        assert_eq!(row.class, InstrumentClass::Option);
    }

    /// No vendor prints a complex order: a leg's trade is never the spread's,
    /// so its row's `last` stays null; the leg's lapse is, naming it, after the
    /// row its prices make, even where it is queued right behind them.
    #[tokio::test]
    async fn a_legs_trade_is_never_the_spreads_and_its_lapse_is_naming_the_leg() {
        for (case, leg, traded) in [
            ("the long's trade, then its lapse", LONG, true),
            ("the short's trade, then its lapse", SHORT, true),
            ("a lapse right behind the prices", SHORT, false),
        ] {
            eprintln!("case: {case}");
            let (hub, opens) = faked(&[taji_ibkr::provider()]);
            let mut feed = composed(&hub, &opens).await;
            priced(&opens);
            let mut updates = Vec::new();
            if traded {
                updates.extend(drained(&mut feed, nets_of(1)).await);
                let trade = TradeTick {
                    symbol: leg.into(),
                    class: InstrumentClass::Option,
                    provider: taji_ibkr::provider(),
                    price: Decimal::new(510, 2),
                    size: Some(Decimal::ONE),
                    exchange: None,
                    conditions: Vec::new(),
                    ts_event: Some(30),
                    ts_init: 30,
                    delayed: None,
                    last_eligible: None,
                    aggressor: None,
                    off_exchange: None,
                    bid: None,
                    ask: None,
                    side: None,
                };
                send(&opens, leg, TickEvent::Trade(trade));
            }
            // The lapse follows the trade on its leg's upstream: a trade the spread carried would be heard before it.
            send(&opens, leg, TickEvent::Lapsed("closed".into()));
            updates.extend(drained(&mut feed, lapsed).await);
            assert_eq!(nets(&updates).len(), 1, "{case}");
            assert!(
                updates
                    .iter()
                    .all(|u| matches!(u, Update::Quote(_) | Update::Lapsed { .. })),
                "{case}: {updates:?}"
            );
            assert!(
                matches!(updates.last(), Some(Update::Lapsed { reason, .. })
                    if *reason == format!("{leg}: its quotes lapsed: closed")),
                "{case}: {updates:?}"
            );
        }
    }

    #[tokio::test]
    async fn a_plain_leg_and_two_consumers_of_the_spread_share_one_upstream_per_leg() {
        let (hub, opens) = faked(&[taji_ibkr::provider()]);
        let mut leg = open(&hub, &format!("option:{LONG}")).expect("served");
        let mut first = open(&hub, &spread()).expect("served");
        settle("the short leg opened", || keys(&opens).len() == 2).await;
        assert_eq!(keys(&opens), [LONG, SHORT]);
        let mut second = open(&hub, &spread()).expect("served");
        priced(&opens);
        for (who, feed) in [
            ("the leg", &mut leg),
            ("the first", &mut first),
            ("the second", &mut second),
        ] {
            eprintln!("case: {who}");
            assert_eq!(nets(&drained(feed, nets_of(1)).await).len(), 1, "{who}");
        }
        assert_eq!(keys(&opens), [LONG, SHORT], "one upstream per leg");
    }

    /// A leg with no ask, or crossed, shuts the spread naming the leg, before
    /// a row or after one; live again once re-priced.
    #[tokio::test]
    async fn a_leg_with_no_ask_or_crossed_shuts_the_spread_naming_it() {
        let (hub, opens) = faked(&[taji_ibkr::provider()]);
        let mut feed = composed(&hub, &opens).await;
        send(&opens, LONG, book(LONG, Some(500), None, 10));
        send(&opens, SHORT, book(SHORT, Some(200), Some(210), 20));
        let updates = drained(&mut feed, shut).await;
        assert!(
            matches!(&updates[..], [Update::Shut { reason, .. }] if *reason == format!("{LONG}: no ask")),
            "one-sided before a row: {updates:?}"
        );
        send(&opens, LONG, book(LONG, Some(500), Some(520), 30));
        assert_eq!(nets(&drained(&mut feed, nets_of(1)).await).len(), 1);
        send(&opens, SHORT, book(SHORT, Some(220), Some(210), 40));
        send(&opens, SHORT, book(SHORT, Some(200), None, 50));
        send(&opens, SHORT, book(SHORT, Some(200), Some(210), 60));
        let updates = drained(&mut feed, nets_of(1)).await;
        let (nets, shuts): (Vec<_>, Vec<_>) =
            updates.iter().partition(|u| matches!(u, Update::Quote(_)));
        assert!(
            matches!(&shuts[..], [Update::Shut { reason, .. }] if *reason == format!("{SHORT}: crossed")),
            "{updates:?}"
        );
        assert_eq!(nets.len(), 1, "live again");
    }

    /// A leg that cannot price is said once per reason, not on every tick.
    #[test]
    fn an_unpriced_leg_is_said_once_per_reason() {
        let Ok(taji_brokerage::Subject::Spread(legs)) = spread().parse() else {
            panic!("a spread")
        };
        let mut spread = super::Composed::new(&legs, taji_ibkr::provider());
        let mut on = |key, bid, ask| match book(key, bid, ask, 1) {
            TickEvent::Quote(quote) => spread.on(Update::Quote(quote)),
            _ => unreachable!(),
        };
        let said = |event: Option<TickEvent>| match event {
            Some(TickEvent::Shut(why)) => Some(why),
            Some(TickEvent::Quote(_)) => Some("a row".into()),
            _ => None,
        };
        assert_eq!(
            said(on(LONG, Some(500), None)),
            Some(format!("{LONG}: no ask"))
        );
        assert_eq!(said(on(LONG, Some(510), None)), None, "the same reason");
        assert_eq!(
            said(on(LONG, Some(530), Some(520))),
            Some(format!("{LONG}: crossed"))
        );
        assert_eq!(
            said(on(LONG, Some(500), Some(520))),
            None,
            "the short unquoted"
        );
        assert_eq!(said(on(SHORT, Some(200), Some(210))), Some("a row".into()));
        assert_eq!(
            said(on(SHORT, Some(220), Some(210))),
            Some(format!("{SHORT}: crossed"))
        );
    }

    /// A leg asked with no bid nets at a 0.00 bid, as TradeStation's own net
    /// does: an iron condor whose long call wing bids none and asks 0.05 is
    /// `1.25 - 0.40 + 0.20 - 0.00` on its credit side (its native fixture,
    /// `taji_tradestation::quotes`); a leg with no ask holds the row, said.
    #[test]
    fn a_leg_asked_with_no_bid_nets_at_zero() {
        let [p7560, p7510, c7620, c7670] = [
            "SPXW261218P07560000",
            "SPXW261218P07510000",
            "SPXW261218C07620000",
            "SPXW261218C07670000",
        ];
        let condor = format!("spread:sell:1:{p7560},buy:1:{p7510},sell:1:{c7620},buy:1:{c7670}");
        let Ok(taji_brokerage::Subject::Spread(legs)) = condor.parse() else {
            panic!("a spread")
        };
        let mut spread = super::Composed::new(&legs, taji_ibkr::provider());
        let mut on = |key, bid, ask| match book(key, bid, ask, 1) {
            TickEvent::Quote(quote) => spread.on(Update::Quote(quote)),
            _ => unreachable!(),
        };
        on(p7560, Some(120), Some(125));
        on(p7510, Some(40), Some(45));
        on(c7620, Some(15), Some(20));
        let net = |event: Option<TickEvent>| match event {
            Some(TickEvent::Quote(row)) => (row.bid_price, row.ask_price),
            other => panic!("a row: {other:?}"),
        };
        assert_eq!(
            net(on(c7670, None, Some(5))),
            (Some(Decimal::new(-105, 2)), Some(Decimal::new(-85, 2)))
        );
        assert!(
            matches!(on(c7670, Some(0), None), Some(TickEvent::Shut(why)) if why == format!("{c7670}: no ask"))
        );
    }

    /// A leg the spread's provider refuses moves the whole spread to the
    /// next provider, every leg with it.
    #[tokio::test]
    async fn legs_from_two_providers_never_mix() {
        let (hub, opens) = faked(&[taji_schwab::provider(), taji_ibkr::provider()]);
        let mut feed = composed(&hub, &opens).await;
        let first = opens.lock().expect("the opens")[0].1;
        send(&opens, SHORT, TickEvent::PlanRefused("not entitled".into()));
        // The spread moves as its consumer reads the refusal.
        settle("both legs reopened", || {
            let _ = feed.drain();
            keys(&opens).len() == 4
        })
        .await;
        let providers: Vec<ProviderId> = (opens.lock().expect("the opens").iter())
            .map(|(_, provider, _)| *provider)
            .collect();
        assert!(providers[..2].iter().all(|p| *p == first), "{providers:?}");
        assert!(providers[2..].iter().all(|p| *p != first), "{providers:?}");
        assert_eq!(Some(feed.provider()), providers.last().copied());
    }

    #[tokio::test]
    async fn a_tradestation_spread_is_one_native_upstream() {
        let (hub, opens) = faked(&[taji_tradestation::provider()]);
        let feed = open(&hub, &spread()).expect("served");
        assert_eq!(keys(&opens), [spread().trim_start_matches("spread:")]);
        assert_eq!(feed.native(&spread().parse().unwrap()), Some(true));
    }
}
