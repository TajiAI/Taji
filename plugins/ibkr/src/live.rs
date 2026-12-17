//! Live equity, option, dated-future, future-option, crypto and index 1m bars off
//! `reqRealTimeBars`: IB streams 5 s bars ([`crate::tws::realtime_what`]) in
//! the extended session (the hub's session gate filters), folded here into
//! the minute. One stream per symbol, shared by every subscriber; the Gateway
//! is dialled on the first subscribe, never at boot. Its status rail is the
//! Gateway's connectivity notices ([`crate::exec::connectivity`]); a 1101
//! ends it ([`crate::exec::data_lost`]).

use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use ibapi::market_data::TradingHours;
use ibapi::market_data::realtime::Bar as RealtimeBar;
use ibapi::notices::Notice;
use ibapi::subscriptions::SubscriptionItem;
use taji_plugin::vendor::brokerage::traits::LiveStream;
use taji_plugin::vendor::brokerage::{
    BarEvent, BrokerageError, InstrumentClass, StreamStatus, Subject,
};
use taji_plugin::vendor::types::{BarSnapshot, OHLCV, Timeframe, px};
use tokio::sync::{broadcast, mpsc};
use tokio::task::AbortHandle;

use crate::contract::listing;
use crate::probe::REFUSED;
use crate::{Frames, IbkrError, Tws, TwsFut};

/// The session a stream of the class opens on, dialled when first asked.
pub type Dial = Arc<dyn Fn(InstrumentClass) -> TwsFut<'static, Arc<dyn Tws>> + Send + Sync>;

/// Why a continuous future (`@ES`) streams nothing: IB streams a contract.
pub const NO_CONTINUOUS: &str =
    "ibkr streams no continuous future; search the root for its contracts";

/// Events one stream buffers per subscriber: one per 5 s bar.
const DEPTH: usize = 256;

/// How often a stream looks for a subscriber: one leaves by dropping its
/// receiver, which tells the stream nothing, and with no 5 s bar (a halt, a
/// weekend, a rolled contract) no send would fail.
const PRUNE: Duration = Duration::from_secs(5);

type Fut<'a, T> = Pin<Box<dyn Future<Output = Result<T, BrokerageError>> + Send + 'a>>;

type Held = HashMap<String, (broadcast::WeakSender<BarEvent>, AbortHandle)>;

/// Each symbol's status rail, made on its first ask: the relay subscribes
/// before the stream opens.
type Rails = Arc<Mutex<HashMap<String, broadcast::Sender<StreamStatus>>>>;

pub struct IbkrLive {
    dial: Dial,
    /// A weak sender per symbol: the fold's task holds the one strong one, so
    /// the stream's end closes the channel and every subscriber reads it.
    held: Arc<Mutex<Held>>,
    /// Why each symbol's last stream ended, in IB's words, until it reopens.
    ended: Arc<Mutex<HashMap<String, String>>>,
    rails: Rails,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

impl IbkrLive {
    #[must_use]
    pub fn new(dial: Dial) -> Self {
        Self {
            dial,
            held: Arc::default(),
            ended: Arc::default(),
            rails: Arc::default(),
        }
    }

    fn rail(&self, symbol: &str) -> broadcast::Sender<StreamStatus> {
        lock(&self.rails)
            .entry(symbol.to_string())
            .or_insert_with(|| broadcast::channel(8).0)
            .clone()
    }

    fn held(&self) -> MutexGuard<'_, Held> {
        lock(&self.held)
    }

    /// The symbol's running stream, if one is.
    fn joined(held: &Held, symbol: &str) -> Option<broadcast::Receiver<BarEvent>> {
        Some(held.get(symbol)?.0.upgrade()?.subscribe())
    }

    async fn open(&self, item: &Subject) -> Result<broadcast::Receiver<BarEvent>, IbkrError> {
        if matches!(item, Subject::Continuous { .. }) {
            return Err(IbkrError::NoContinuous(NO_CONTINUOUS.into()));
        }
        let class = item
            .class()
            .ok_or_else(|| IbkrError::Unsupported(format!("ibkr streams no {item}")))?;
        let symbol = item.key();
        if let Some(rx) = Self::joined(&self.held(), &symbol) {
            return Ok(rx);
        }
        let tws = (self.dial)(class).await?;
        let contract = listing(tws.as_ref(), item).await?.contract;
        let frames = tws.realtime_bars(contract, TradingHours::Extended).await?;
        let (notices, rail) = (tws.notice_stream().ok(), self.rail(&symbol));
        let (tx, rx) = broadcast::channel(DEPTH);
        let weak = tx.downgrade();
        lock(&self.ended).remove(&symbol);
        let (held, ended, name) = (self.held.clone(), self.ended.clone(), symbol.clone());
        let coin = class == InstrumentClass::Crypto;
        let task = tokio::spawn(async move {
            if let Some(why) = fold(&name, coin, frames, notices, &rail, &tx).await {
                lock(&ended).insert(name, why);
            }
            drop(tx);
            lock(&held).retain(|_, (weak, _)| weak.upgrade().is_some());
        })
        .abort_handle();
        let mut held = self.held();
        // A subscribe that raced this one and won keeps its stream.
        if let Some(rx) = Self::joined(&held, &symbol) {
            task.abort();
            return Ok(rx);
        }
        held.insert(symbol, (weak, task));
        Ok(rx)
    }
}

/// `frames` folded onto `tx` until the stream ends or a no-subscription
/// notice or a 1101 arrives, and why in IB's words; `None` when no subscriber
/// is left. Each other change of connectivity in `notices` goes to `rail`.
async fn fold(
    symbol: &str,
    coin: bool,
    mut frames: Frames<RealtimeBar>,
    mut notices: Option<mpsc::UnboundedReceiver<Notice>>,
    rail: &broadcast::Sender<StreamStatus>,
    tx: &broadcast::Sender<BarEvent>,
) -> Option<String> {
    let mut minute = Minute::new(symbol.to_string(), coin);
    let mut down = false;
    let mut sweep = tokio::time::interval_at(tokio::time::Instant::now() + PRUNE, PRUNE);
    loop {
        let notice = async {
            match notices.as_mut() {
                Some(rx) => rx.recv().await,
                None => std::future::pending().await,
            }
        };
        let why = tokio::select! {
            _ = sweep.tick() => {
                if tx.receiver_count() == 0 {
                    return None;
                }
                continue;
            }
            frame = frames.recv() => match frame {
                None => break,
                Some(Ok(SubscriptionItem::Data(bar))) => {
                    for event in minute.step(&bar) {
                        tx.send(event).ok()?;
                    }
                    continue;
                }
                Some(Ok(SubscriptionItem::Notice(n))) if REFUSED.contains(&n.code) => {
                    format!("{}: {}", n.code, n.message)
                }
                Some(Ok(SubscriptionItem::Notice(n))) => {
                    log::debug!("ibkr {symbol} realtime bars: {n}");
                    continue;
                }
                Some(Ok(SubscriptionItem::Gap(gap))) => {
                    log::debug!("ibkr {symbol} realtime bars: {gap:?}");
                    continue;
                }
                Some(Err(e)) => e.to_string(),
            },
            notice = notice => match notice {
                Some(n) if crate::exec::data_lost(n.code) => format!("{}: {}", n.code, n.message),
                Some(n) => {
                    if let Some(lost) = crate::exec::connectivity(n.code)
                        && lost.is_some() != down
                    {
                        down = lost.is_some();
                        let _ = rail.send(if down {
                            StreamStatus::Reconnecting
                        } else {
                            StreamStatus::Connected
                        });
                    }
                    continue;
                }
                None => {
                    notices = None;
                    continue;
                }
            },
        };
        log::warn!("ibkr {symbol} realtime bars ended: {why}");
        return Some(why);
    }
    Some("the Gateway ended the stream".into())
}

/// 5 s bars into their minute, stamped by its start in UTC seconds: an
/// in-progress bar per 5 s bar, the closed one on the `:55` bar or on the
/// first bar of a later minute. A bar for a minute already closed is dropped,
/// as is one ibapi's `f64`s cannot carry ([`px::from_f64`], [`px::count`]).
struct Minute {
    symbol: String,
    coin: bool,
    open: Option<OHLCV>,
    closed: Option<i64>,
    late_logged: bool,
}

impl Minute {
    fn new(symbol: String, coin: bool) -> Self {
        Self {
            coin,
            symbol,
            open: None,
            closed: None,
            late_logged: false,
        }
    }

    fn step(&mut self, bar: &RealtimeBar) -> Vec<BarEvent> {
        let at = bar.date.unix_timestamp();
        let start = at - at.rem_euclid(60);
        if self.closed.is_some_and(|closed| start <= closed) {
            if !self.late_logged {
                self.late_logged = true;
                log::info!(
                    "ibkr {}: a 5 s bar at {at} for a closed minute, dropped",
                    self.symbol
                );
            }
            return Vec::new();
        }
        // IB sends -1 where a bar has no volume: none, read 0.
        let read = [
            bar.open,
            bar.high,
            bar.low,
            bar.close,
            bar.volume.filter(|v| *v >= 0.0).unwrap_or(0.0),
        ]
        .map(px::from_f64);
        let [Some(o), Some(h), Some(l), Some(c), Some(v)] = read else {
            log::warn!(
                "ibkr {}: a 5 s bar at {at} is no price, dropped",
                self.symbol
            );
            return Vec::new();
        };
        let v = match px::count("ibkr", v, self.coin) {
            Ok(v) => v,
            Err(e) => {
                log::warn!("ibkr {}: a 5 s bar at {at} dropped: {e}", self.symbol);
                return Vec::new();
            }
        };
        let mut out = Vec::new();
        if self.open.as_ref().is_some_and(|open| open.time < start) {
            out.extend(self.close());
        }
        let open = self.open.get_or_insert(OHLCV {
            time: start,
            open: o,
            high: h,
            low: l,
            close: c,
            volume: rust_decimal::Decimal::ZERO,
            vwap: None,
            ..OHLCV::default()
        });
        open.high = open.high.max(h);
        open.low = open.low.min(l);
        open.close = c;
        open.volume += v;
        let open = *open;
        if at - start == 55 {
            out.extend(self.close());
        } else {
            out.push(self.event(open, false));
        }
        out
    }

    fn close(&mut self) -> Option<BarEvent> {
        let bar = self.open.take()?;
        self.closed = Some(bar.time);
        Some(self.event(bar, true))
    }

    fn event(&self, bar: OHLCV, is_closed: bool) -> BarEvent {
        BarEvent::Live(BarSnapshot {
            symbol: self.symbol.clone(),
            timeframe: Timeframe::OneMinute,
            bar,
            is_closed,
        })
    }
}

impl LiveStream for IbkrLive {
    fn subscribe_bars(
        &self,
        item: &Subject,
        timeframe: Timeframe,
        _from_time: Option<i64>,
    ) -> Fut<'_, broadcast::Receiver<BarEvent>> {
        let item = item.clone();
        Box::pin(async move {
            if timeframe != Timeframe::OneMinute {
                return Err(BrokerageError::Unsupported(format!(
                    "ibkr streams 1m bars, not {timeframe}"
                )));
            }
            Ok(self.open(&item).await?)
        })
    }

    fn ended(&self, item: &Subject) -> Option<String> {
        lock(&self.ended).get(&item.key()).cloned()
    }

    fn stream_status_rx(&self, item: &Subject) -> Option<broadcast::Receiver<StreamStatus>> {
        Some(self.rail(&item.key()).subscribe())
    }

    // The hub calls it with the continuous key it subscribed, never the
    // contract held here: a stream ends by `fold`'s sweep once its last
    // subscriber drops.
    fn unsubscribe(&self, item: &Subject, timeframe: Timeframe) -> Fut<'_, ()> {
        if timeframe == Timeframe::OneMinute
            && let Some((_, task)) = self.held().remove(&item.key())
        {
            task.abort();
        }
        Box::pin(async { Ok(()) })
    }
}

#[cfg(test)]
mod tests {

    fn it(text: &str) -> taji_plugin::vendor::brokerage::Subject {
        text.parse().expect("an item")
    }
    use std::sync::atomic::{AtomicUsize, Ordering};

    use ibapi::contracts::{Contract, ContractDetails};
    use time::OffsetDateTime;

    use super::*;
    use crate::fake::FakeTws;
    use crate::tws::synthesized;

    /// 2026-09-29 13:30:00 UTC, 09:30 ET.
    const OPEN: i64 = 1_790_688_600;

    fn bar(at: i64, close: f64) -> RealtimeBar {
        RealtimeBar {
            date: OffsetDateTime::from_unix_timestamp(at).unwrap(),
            open: close,
            high: close + 1.0,
            low: close - 1.0,
            close,
            volume: Some(10.0),
            wap: Some(close),
            count: Some(1),
        }
    }

    /// `(stamp, closed, close, volume)`.
    fn snap(event: &BarEvent) -> (i64, bool, f64, f64) {
        match event {
            BarEvent::Live(s) => (
                s.bar.time,
                s.is_closed,
                px::to_f64(s.bar.close),
                px::to_f64(s.bar.volume),
            ),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn twelve_bars_close_one_minute_on_the_55_bar() {
        let mut minute = Minute::new("AAPL".into(), false);
        let events: Vec<_> = (0..12)
            .flat_map(|n| minute.step(&bar(OPEN + 5 * n, 100.0 + n as f64)))
            .map(|e| snap(&e))
            .collect();
        assert_eq!(events.len(), 12);
        assert!(
            events[..11]
                .iter()
                .all(|&(t, closed, ..)| t == OPEN && !closed)
        );
        assert_eq!(events[11], (OPEN, true, 111.0, 120.0));
        let closed = minute_of(&mut Minute::new("AAPL".into(), false));
        assert_eq!(
            closed,
            OHLCV {
                time: OPEN,
                open: rust_decimal::Decimal::from(100),
                high: rust_decimal::Decimal::from(112),
                low: rust_decimal::Decimal::from(99),
                close: rust_decimal::Decimal::from(111),
                volume: rust_decimal::Decimal::from(120),
                vwap: None,
                ..OHLCV::default()
            }
        );
        let next: Vec<_> = minute.step(&bar(OPEN + 60, 5.0)).iter().map(snap).collect();
        assert_eq!(next, [(OPEN + 60, false, 5.0, 10.0)]);
    }

    /// A 5 s bar reads its price exactly; a share's fractional volume rounds,
    /// a coin's keeps it, and IB's -1 (no volume) reads 0.
    #[test]
    fn a_5s_bar_reads_exactly_and_a_share_is_whole() {
        let with = |symbol: &str, close: f64, volume: f64| {
            Minute::new(symbol.into(), symbol.contains('/'))
                .step(&RealtimeBar {
                    volume: Some(volume),
                    ..bar(OPEN, close)
                })
                .iter()
                .map(|e| match e {
                    BarEvent::Live(s) => (s.bar.close.to_string(), s.bar.volume.to_string()),
                    other => panic!("{other:?}"),
                })
                .collect::<Vec<_>>()
        };
        assert_eq!(
            with("AAPL", 1_234.567_890_1, 10.0),
            [("1234.5678901".to_string(), "10".to_string())]
        );
        assert_eq!(with("AAPL", 100.0, 10.5)[0].1, "10");
        assert_eq!(with("BTC/USD", 100.0, 0.5)[0].1, "0.5");
        assert_eq!(with("AAPL", 100.0, -1.0)[0].1, "0");
    }

    /// The closed bar of twelve 5 s bars at 100, 101, … 111.
    fn minute_of(minute: &mut Minute) -> OHLCV {
        let events: Vec<_> = (0..12)
            .flat_map(|n| minute.step(&bar(OPEN + 5 * n, 100.0 + n as f64)))
            .collect();
        match events.last() {
            Some(BarEvent::Live(s)) if s.is_closed => s.bar,
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn a_missed_55_is_closed_by_the_next_minute_and_a_late_bar_is_dropped() {
        let mut minute = Minute::new("AAPL".into(), false);
        minute.step(&bar(OPEN, 1.0));
        minute.step(&bar(OPEN + 50, 2.0));
        let events: Vec<_> = minute
            .step(&bar(OPEN + 120, 3.0))
            .iter()
            .map(snap)
            .collect();
        assert_eq!(
            events,
            [(OPEN, true, 2.0, 20.0), (OPEN + 120, false, 3.0, 10.0)]
        );
        assert!(
            minute.step(&bar(OPEN + 55, 9.0)).is_empty(),
            "a closed minute"
        );
        assert!(minute.step(&bar(OPEN + 5, 9.0)).is_empty());
    }

    fn aapl() -> ContractDetails {
        ContractDetails {
            contract: Contract::stock("AAPL").build(),
            ..ContractDetails::default()
        }
    }

    /// A live stream over `fake`, counting its dials.
    fn over(fake: &Arc<FakeTws>) -> (IbkrLive, Arc<AtomicUsize>) {
        let dials = Arc::new(AtomicUsize::new(0));
        let (tws, count) = (fake.clone(), dials.clone());
        let live = IbkrLive::new(Arc::new(move |_| {
            count.fetch_add(1, Ordering::SeqCst);
            let tws: Arc<dyn Tws> = tws.clone();
            Box::pin(async move { Ok(tws) })
        }));
        (live, dials)
    }

    #[tokio::test]
    async fn the_gateway_is_dialled_on_the_first_subscribe_and_the_stream_shared() {
        let fake = Arc::new(FakeTws::default());
        fake.details(vec![aapl()]);
        let (live, dials) = over(&fake);
        assert_eq!(dials.load(Ordering::SeqCst), 0, "building dials nothing");
        let mut first = live
            .subscribe_bars(&it("equity:aapl"), Timeframe::OneMinute, None)
            .await
            .unwrap();
        let mut second = live
            .subscribe_bars(&it("equity:AAPL"), Timeframe::OneMinute, None)
            .await
            .unwrap();
        assert_eq!(dials.load(Ordering::SeqCst), 1);
        assert_eq!(
            *fake.streams.lock().unwrap(),
            ["realtime_bars AAPL Extended TRADES"]
        );
        assert!(fake.push_bar(Ok(SubscriptionItem::Data(bar(OPEN + 55, 1.0)))));
        for rx in [&mut first, &mut second] {
            assert_eq!(snap(&rx.recv().await.unwrap()), (OPEN, true, 1.0, 10.0));
        }
        assert!(matches!(
            live.subscribe_bars(&it("equity:AAPL"), Timeframe::FiveMinute, None)
                .await,
            Err(BrokerageError::Unsupported(_))
        ));
        live.unsubscribe(&it("equity:AAPL"), Timeframe::OneMinute)
            .await
            .unwrap();
        assert!(matches!(
            first.recv().await,
            Err(broadcast::error::RecvError::Closed)
        ));
    }

    /// A no-subscription notice ends the stream, and the next subscribe opens
    /// a fresh one.
    #[tokio::test]
    async fn a_refusal_ends_the_stream() {
        let fake = Arc::new(FakeTws::default());
        fake.details(vec![aapl()]);
        let (live, _) = over(&fake);
        let mut rx = live
            .subscribe_bars(&it("equity:AAPL"), Timeframe::OneMinute, None)
            .await
            .unwrap();
        let mut refused = synthesized(354);
        refused.message = "Requested market data is not subscribed.".into();
        fake.push_bar(Ok(SubscriptionItem::Notice(refused)));
        assert!(matches!(
            rx.recv().await,
            Err(broadcast::error::RecvError::Closed)
        ));
        assert_eq!(
            live.ended(&it("equity:aapl")).as_deref(),
            Some("354: Requested market data is not subscribed.")
        );
        while !live.held().is_empty() {
            tokio::task::yield_now().await;
        }
        let _again = live
            .subscribe_bars(&it("equity:AAPL"), Timeframe::OneMinute, None)
            .await
            .unwrap();
        assert_eq!(fake.streams.lock().unwrap().len(), 2);
        assert_eq!(
            live.ended(&it("equity:AAPL")),
            None,
            "a reopened stream clears it"
        );
    }

    /// A stream whose last subscriber left ends on its own: no 5 s bar need
    /// arrive for the stream to notice, as in a halt or over a weekend.
    #[tokio::test(start_paused = true)]
    async fn a_stream_whose_last_subscriber_left_ends_without_a_frame() {
        let fake = Arc::new(FakeTws::default());
        fake.details(vec![aapl()]);
        let (live, _) = over(&fake);
        let rx = live
            .subscribe_bars(&it("equity:AAPL"), Timeframe::OneMinute, None)
            .await
            .unwrap();
        drop(rx);
        tokio::time::sleep(std::time::Duration::from_secs(6)).await;
        for _ in 0..4 {
            tokio::task::yield_now().await;
        }
        assert!(live.held().is_empty(), "the held entry goes");
        assert!(
            !fake.push_bar(Ok(SubscriptionItem::Data(bar(OPEN, 1.0)))),
            "the realtime channel is closed"
        );
    }

    /// An option streams the same 5 s bars on its OPT contract.
    #[tokio::test]
    async fn an_option_streams_on_its_contract() {
        let fake = Arc::new(FakeTws::default());
        fake.details(vec![ContractDetails {
            contract: crate::contract::contract_of(
                &it("option:AAPL 261218C330"),
                taji_plugin::vendor::brokerage::EquitySession::Regular,
            )
            .unwrap(),
            ..ContractDetails::default()
        }]);
        let (live, _) = over(&fake);
        let mut rx = live
            .subscribe_bars(&it("option:AAPL 261218C330"), Timeframe::OneMinute, None)
            .await
            .unwrap();
        assert_eq!(
            fake.details_asked.lock().unwrap()[0].security_type,
            Some(ibapi::contracts::SecurityType::Option)
        );
        assert!(fake.push_bar(Ok(SubscriptionItem::Data(bar(OPEN + 55, 2.0)))));
        assert_eq!(snap(&rx.recv().await.unwrap()), (OPEN, true, 2.0, 10.0));
    }

    /// A dated future streams on its contract, dialled for its class; a
    /// continuous one is refused before any dial.
    #[tokio::test]
    async fn a_dated_future_streams_and_a_continuous_one_is_refused() {
        let fake = Arc::new(FakeTws::default());
        fake.details(vec![ContractDetails {
            contract: crate::contract::contract_of(
                &it("future:MNQZ26"),
                taji_plugin::vendor::brokerage::EquitySession::Regular,
            )
            .unwrap(),
            ..ContractDetails::default()
        }]);
        let classes = Arc::new(Mutex::new(Vec::new()));
        let (tws, seen) = (fake.clone(), classes.clone());
        let live = IbkrLive::new(Arc::new(move |class| {
            lock(&seen).push(class);
            let tws: Arc<dyn Tws> = tws.clone();
            Box::pin(async move { Ok(tws) })
        }));
        for front in ["@MNQ", "MNQ1!"] {
            let refused = live
                .subscribe_bars(
                    &crate::contract::untyped(front).unwrap(),
                    Timeframe::OneMinute,
                    None,
                )
                .await
                .unwrap_err();
            assert!(
                matches!(&refused, BrokerageError::NoContinuous(why) if why == NO_CONTINUOUS),
                "{refused:?}"
            );
        }
        assert!(lock(&classes).is_empty(), "no dial for a refusal");
        let mut rx = live
            .subscribe_bars(&it("future:MNQZ26"), Timeframe::OneMinute, None)
            .await
            .unwrap();
        assert_eq!(*lock(&classes), [InstrumentClass::Future]);
        assert_eq!(
            *fake.streams.lock().unwrap(),
            ["realtime_bars MNQ Extended TRADES"]
        );
        assert!(fake.push_bar(Ok(SubscriptionItem::Data(bar(OPEN + 55, 3.0)))));
        assert_eq!(snap(&rx.recv().await.unwrap()), (OPEN, true, 3.0, 10.0));
    }

    /// A future option's 5 s bars are TRADES on its own contract, folded as
    /// a future's.
    #[tokio::test]
    async fn a_future_option_streams_trades() {
        let fake = Arc::new(FakeTws::default());
        let (live, _) = over(&fake);
        let item = it("future_option:NQZ26 C28750");
        fake.details(vec![ContractDetails {
            contract: crate::contract::contract_of(
                &item,
                taji_plugin::vendor::brokerage::EquitySession::Regular,
            )
            .unwrap(),
            ..ContractDetails::default()
        }]);
        let mut rx = live
            .subscribe_bars(&item, Timeframe::OneMinute, None)
            .await
            .unwrap();
        assert_eq!(
            *fake.streams.lock().unwrap(),
            ["realtime_bars NQ Extended TRADES"]
        );
        assert!(fake.push_bar(Ok(SubscriptionItem::Data(bar(OPEN + 55, 3.0)))));
        assert_eq!(snap(&rx.recv().await.unwrap()), (OPEN, true, 3.0, 10.0));
    }

    /// A pair's 5 s bars are AGGTRADES, folded into every minute, midnight
    /// included; an index's are TRADES.
    #[tokio::test]
    async fn a_pair_streams_aggtrades_and_an_index_trades() {
        let fake = Arc::new(FakeTws::default());
        let (live, _) = over(&fake);
        for (symbol, streamed) in [
            ("BTC/USD", "realtime_bars BTC Extended AGGTRADES"),
            ("$SPX.X", "realtime_bars SPX Extended TRADES"),
        ] {
            fake.details(vec![ContractDetails {
                contract: crate::contract::contract_of(
                    &crate::contract::untyped(symbol).unwrap(),
                    taji_plugin::vendor::brokerage::EquitySession::Regular,
                )
                .unwrap(),
                ..ContractDetails::default()
            }]);
            live.subscribe_bars(
                &crate::contract::untyped(symbol).unwrap(),
                Timeframe::OneMinute,
                None,
            )
            .await
            .unwrap();
            assert_eq!(fake.streams.lock().unwrap().last().unwrap(), streamed);
        }
    }

    /// IB's request-less connectivity notices are the stream's status: 1100
    /// is a re-dial, 1102 its end; a repeat or a farm notice says nothing
    /// new. A 1101 ends the stream in IB's words: IB lost its market data and
    /// resumes no subscription unasked, so the hub's reopen subscribes again.
    #[tokio::test]
    async fn connectivity_notices_are_the_streams_status() {
        use taji_plugin::vendor::brokerage::StreamStatus::{Connected, Reconnecting};
        let fake = Arc::new(FakeTws::default());
        fake.details(vec![aapl()]);
        let (live, _) = over(&fake);
        let item = it("equity:AAPL");
        let mut status = live.stream_status_rx(&item).expect("a status rail");
        let mut rx = live
            .subscribe_bars(&item, Timeframe::OneMinute, None)
            .await
            .unwrap();
        for code in [2104, 1100, 1100, 1102, 1100, 1101] {
            fake.push_notice(code);
        }
        let within = std::time::Duration::from_secs(5);
        let mut seen = Vec::new();
        for _ in 0..3 {
            let next = tokio::time::timeout(within, status.recv());
            seen.push(next.await.expect("a status").expect("the rail"));
        }
        assert_eq!(seen, [Reconnecting, Connected, Reconnecting]);
        let end = tokio::time::timeout(within, rx.recv()).await;
        assert!(
            matches!(end, Ok(Err(broadcast::error::RecvError::Closed))),
            "{end:?}"
        );
        assert_eq!(live.ended(&item).as_deref(), Some("1101: "));
    }

    #[tokio::test]
    async fn a_failed_dial_is_the_subscribes_error() {
        let live = IbkrLive::new(Arc::new(|_| {
            Box::pin(async { Err(IbkrError::Unreachable("no answer".into())) })
        }));
        assert!(matches!(
            live.subscribe_bars(&it("equity:AAPL"), Timeframe::OneMinute, None)
                .await,
            Err(BrokerageError::Network(_))
        ));
    }
}
