//! [`TsBarStream`] — the TradeStation [`LiveStream`] implementor.
//!
//! The vendor-neutral streaming surface `taji_brokerage` defines, served from
//! TradeStation's `/v3/marketdata/stream/barcharts` endpoint, so a consumer
//! holding an `Arc<dyn LiveStream>` need not know which vendor is behind it.
//!
//! # The two contracts this bridges, and where they disagree
//!
//! | | TradeStation ([`crate::barstream::BarEvent`]) | `taji_plugin::vendor::brokerage::BarEvent` |
//! |---|---|---|
//! | history | `Replay(Bar)`, one frame each | `Seam(Vec<OHLCV>)`, one batch |
//! | end of history | `HistoryBoundary(Bar)` — **a forming bar** | no equivalent |
//! | live | `Live(Bar)`, settled iff [`Bar::is_final`] | `Live(BarSnapshot { is_closed })` |
//! | correction | none — the vendor emits no retroactive amendment | `Updated(BarSnapshot)` |
//!
//! **The `Seam` invariant is enforced here rather than assumed.** `taji_brokerage`
//! requires every bar inside a `Seam` to be CLOSED. dxLink's relay does not honour
//! that — it buffers raw snapshots regardless of the flag and marks them all
//! closed on ingest, so a cold-subscribe burst can carry the currently
//! forming minute wearing a closed flag.
//!
//! This adapter has a strictly better input: TradeStation stamps `BarStatus` per
//! bar and it is authoritative, so **only [`Bar::is_final`] bars enter a `Seam`**
//! and the forming boundary frame is emitted as a `Live` with `is_closed: false`.
//! Downstream filters therefore have nothing to catch. Their belt-and-braces
//! remains correct and is deliberately not disturbed.
//!
//! # `from_time` is translated, not honoured
//!
//! `LiveStream::subscribe_bars` takes a backfill floor in epoch milliseconds.
//! TradeStation's stream endpoint has no such parameter — it takes `barsback`, a
//! COUNT ([`crate::barstream::stream_url`]). The floor is therefore converted to a
//! count of bar widths and clamped; see [`barsback_for`]. Two honest consequences,
//! stated rather than implied away:
//!
//! - The count spans BARS, not wall-clock. Asking for 180 bars while the venue is
//!   shut reaches back into prior sessions rather than returning 180 empty minutes.
//! - It is therefore a floor that can over-deliver, never under-deliver. Every
//!   consumer of this trait already de-duplicates by watermark (the replay burst
//!   repeats in full on every reconnect regardless), so over-delivery is inert.
//!
//! # The session gate is the caller's, and it is load-bearing
//!
//! The read deadline is what catches a half-open socket. Armed around the clock it
//! fires every night on any instrument with a scheduled close, and a consumer that
//! reconnects on each firing announces [`StreamStatus::Reconnecting`] all night
//! to a consumer entitled to read that as a broken feed. So the gate is
//! [`SessionGate::CallerManaged`] driven by a caller-supplied predicate, refreshed on a clock by
//! [`crate::barstream::next_batch_with_gate_refresh`] rather than only when a bar
//! arrives — a bar-driven refresh cannot re-arm a connection that is silent, which
//! is exactly the connection the deadline exists for.
//!
//! [`StreamSession::Always`] exists for genuinely continuous instruments and must
//! be chosen explicitly: there is no default, because both answers are wrong
//! somewhere and neither is safe to assume.

use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use rust_decimal::Decimal;
use taji_plugin::vendor::brokerage::InstrumentClass;
use taji_plugin::vendor::brokerage::Subject;
use taji_plugin::vendor::brokerage::bar_event::BarEvent as WireBarEvent;
use taji_plugin::vendor::brokerage::error::BrokerageError;
use taji_plugin::vendor::brokerage::stream_status::StreamStatus;
use taji_plugin::vendor::brokerage::traits::LiveStream;
use taji_plugin::vendor::types::{BarSnapshot, OHLCV, Timeframe, px};
use tokio::sync::broadcast;

use crate::bars::{Bar, MAX_INTRADAY_BARS};
use crate::barstream::{
    BarEvent as TsBarEvent, BarStreamSession, SessionGate, next_batch_with_gate_refresh, stream_url,
};
use crate::http::TsClient;
use crate::reconnect::{Action, ReconnectPolicy, Reconnector};
use crate::stamp::{BarUnit, Unit};

/// How often the session predicate is re-evaluated while the gate is DISARMED.
///
/// Only bounds how late a re-arm can be noticed on a silent connection; it never
/// interrupts an armed read (see [`next_batch_with_gate_refresh`]).
pub const GATE_REFRESH_INTERVAL: Duration = Duration::from_secs(30);

/// Broadcast depth for one subscription's bar events.
///
/// A slow consumer lags rather than blocks the reader. Every consumer of this
/// trait de-duplicates by watermark and treats `Lagged` as proof of life, so a lag
/// costs redundant bars, never a wrong one.
pub const BAR_CHANNEL_DEPTH: usize = 512;

/// Depth for the status channel. Transitions only, and they are rare.
pub const STATUS_CHANNEL_DEPTH: usize = 32;

/// When is the read deadline armed?
///
/// No `Default`, deliberately: [`SessionGate`]'s own doc is the reason — always-armed
/// fires every scheduled close, never-armed reproduces the half-open blindness the
/// deadline exists to catch.
#[derive(Clone)]
pub enum StreamSession {
    /// Armed at all times. Correct ONLY for an instrument with no scheduled close.
    Always,
    /// Armed while the predicate says the venue is open. The only correct choice
    /// for anything with a session — which includes every equity and every future.
    ///
    /// Called from the stream task, so it must be cheap and must not block. A
    /// calendar lookup is the intended shape.
    WhenOpen(Arc<dyn Fn() -> bool + Send + Sync>),
}

impl std::fmt::Debug for StreamSession {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            StreamSession::Always => f.write_str("StreamSession::Always"),
            StreamSession::WhenOpen(_) => f.write_str("StreamSession::WhenOpen(<predicate>)"),
        }
    }
}

impl StreamSession {
    fn is_open(&self) -> bool {
        match self {
            StreamSession::Always => true,
            StreamSession::WhenOpen(p) => p(),
        }
    }

    fn initial_gate(&self) -> SessionGate {
        match self {
            StreamSession::Always => SessionGate::AlwaysArmed,
            StreamSession::WhenOpen(p) => SessionGate::CallerManaged { in_session: p() },
        }
    }
}

/// Tunables for one [`TsBarStream`].
#[derive(Clone, Debug)]
pub struct TsBarStreamConfig {
    /// History requested on every connect. The vendor serves it before any live
    /// frame, and repeats it in full on every reconnect, so this is a
    /// continuity cushion for the consumer's watermark — not a backfill mechanism.
    pub connect_replay_bars: u32,
    /// Ceiling on the [`barsback_for`] translation of `from_time`.
    pub max_replay_bars: u32,
    pub session: StreamSession,
    pub policy: ReconnectPolicy,
}

impl TsBarStreamConfig {
    /// A config for an instrument with a session, which is the normal case.
    #[must_use]
    pub fn for_session(is_open: Arc<dyn Fn() -> bool + Send + Sync>) -> Self {
        Self {
            connect_replay_bars: 5,
            max_replay_bars: 1_440,
            session: StreamSession::WhenOpen(is_open),
            policy: ReconnectPolicy::default(),
        }
    }
}

/// Translate `LiveStream`'s epoch-millisecond backfill floor into TradeStation's
/// `barsback` COUNT.
///
/// Returns `default_bars` when `from_time` is absent or is not in the past.
/// Clamped to `1..=max_bars` and hard-capped at [`MAX_INTRADAY_BARS`], because the
/// vendor refuses anything larger and a refusal here would be a connect failure
/// rather than a smaller burst.
#[must_use]
pub fn barsback_for(
    from_time_ms: Option<i64>,
    now_ms: i64,
    bar_width_secs: i64,
    default_bars: u32,
    max_bars: u32,
) -> u32 {
    let ceiling = max_bars.clamp(1, MAX_INTRADAY_BARS);
    let Some(from) = from_time_ms else {
        return default_bars.clamp(1, ceiling);
    };
    let elapsed_ms = now_ms.saturating_sub(from);
    if elapsed_ms <= 0 || bar_width_secs <= 0 {
        return default_bars.clamp(1, ceiling);
    }
    let width_ms = bar_width_secs.saturating_mul(1_000);
    // Round UP: a floor that lands mid-bar still needs that bar. Written out
    // rather than `div_ceil`, which is unstable for `i64` on this toolchain.
    let bars = (elapsed_ms + width_ms - 1) / width_ms;
    let bars = u32::try_from(bars).unwrap_or(u32::MAX);
    bars.clamp(1, ceiling)
}

/// The [`Timeframe`] values this vendor's minute-bar stream can serve.
///
/// Loud on anything else: a silent fallback to one minute would subscribe a
/// consumer to a different instrument-time than it asked for, and every bar would
/// look plausible.
fn bar_unit_for(tf: Timeframe) -> Result<(BarUnit, i64), BrokerageError> {
    let (interval, secs) = match tf {
        Timeframe::OneMinute => (1u32, 60i64),
        Timeframe::FiveMinute => (5, 300),
        Timeframe::FifteenMinute => (15, 900),
        Timeframe::ThirtyMinute => (30, 1_800),
        Timeframe::OneHour => (60, 3_600),
        other => {
            return Err(BrokerageError::Provider(format!(
                "TradeStation bar stream does not serve {other:?}: this adapter maps only the \
                 intraday minute intervals (1m/5m/15m/30m/1h). A daily series is a REST GetBars \
                 call, not a stream."
            )));
        }
    };
    Ok((
        BarUnit {
            interval,
            unit: Unit::Minute,
        },
        secs,
    ))
}

/// `bar` of `item`; `None`, logged, for a negative figure.
fn to_ohlcv(bar: &Bar, item: &Subject) -> Option<OHLCV> {
    let coin = item.class() == Some(InstrumentClass::Crypto);
    let count = |n: Decimal| {
        px::count("tradestation", n, coin)
            .map_err(|e| log::warn!("tradestation {item}: bar dropped: {e}"))
            .ok()
    };
    let volume = count(bar.volume)?;
    let stated = |n: Option<Decimal>| match n {
        Some(n) => count(n).map(Some),
        None => Some(None),
    };
    Some(OHLCV {
        time: bar.ts.timestamp(),
        open: bar.open,
        high: bar.high,
        low: bar.low,
        close: bar.close,
        volume,
        // The vendor's bar payload carries no VWAP field. `None` is the honest
        // answer and is what every other non-VWAP source reports.
        vwap: None,
        trade_count: stated(bar.total_ticks)?,
        up_volume: stated(bar.up_volume)?,
        down_volume: stated(bar.down_volume)?,
    })
}

fn to_snapshot(bar: &Bar, item: &Subject, tf: Timeframe) -> Option<BarSnapshot> {
    Some(BarSnapshot {
        symbol: item.key(),
        timeframe: tf,
        bar: to_ohlcv(bar, item)?,
        is_closed: bar.is_final(),
    })
}

/// Accumulates the replay burst so it can be emitted as ONE closed-only `Seam`.
#[derive(Default)]
struct SeamBuffer {
    bars: Vec<OHLCV>,
}

impl SeamBuffer {
    /// Add a replayed bar. **Non-final bars are refused**, which is what keeps the
    /// `Seam`-is-closed-only invariant true at the source.
    fn push(&mut self, bar: &Bar, item: &Subject) {
        if bar.is_final() {
            self.bars.extend(to_ohlcv(bar, item));
        }
    }

    /// Emit and reset. Sorted and deduped by timestamp, as the invariant requires —
    /// the vendor serves the burst in order, so this is a cheap assertion of a
    /// property rather than a repair of a known defect.
    fn take(&mut self) -> Option<WireBarEvent> {
        if self.bars.is_empty() {
            return None;
        }
        let mut bars = std::mem::take(&mut self.bars);
        bars.sort_by_key(|b| b.time);
        bars.dedup_by_key(|b| b.time);
        Some(WireBarEvent::Seam(bars))
    }
}

/// The TradeStation [`LiveStream`] implementor.
///
/// One instance can carry many subscriptions; each owns its own connection, task
/// and broadcast channel, and each symbol its own status channel: one shared
/// across thousands of streams tells every relay of every other's redial.
pub struct TsBarStream {
    client: Arc<TsClient>,
    cfg: TsBarStreamConfig,
    status: Mutex<HashMap<Subject, broadcast::Sender<StreamStatus>>>,
    subs: Mutex<HashMap<(Subject, Timeframe), tokio::task::JoinHandle<()>>>,
}

impl std::fmt::Debug for TsBarStream {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // Never render token or credential material.
        f.debug_struct("TsBarStream")
            .field("caller", &self.client.caller())
            .field("session", &self.cfg.session)
            .finish_non_exhaustive()
    }
}

impl TsBarStream {
    /// Build a stream over an existing client.
    ///
    /// The client MUST NOT carry a total-request timeout: `reqwest`'s `timeout`
    /// bounds connect + send + **full response body**, and a bar stream's body
    /// never completes, so a REST-shaped client tears the connection down mid-session.
    #[must_use]
    pub fn new(client: Arc<TsClient>, cfg: TsBarStreamConfig) -> Self {
        Self {
            client,
            cfg,
            status: Mutex::new(HashMap::new()),
            subs: Mutex::new(HashMap::new()),
        }
    }

    /// `item`'s status channel, opened on first ask.
    fn status_tx(&self, item: &Subject) -> broadcast::Sender<StreamStatus> {
        self.status
            .lock()
            .expect("TsBarStream status mutex poisoned")
            .entry(item.clone())
            .or_insert_with(|| broadcast::channel(STATUS_CHANNEL_DEPTH).0)
            .clone()
    }

    fn spawn_subscription(
        &self,
        item: Subject,
        tf: Timeframe,
        unit: BarUnit,
        barsback: u32,
        tx: broadcast::Sender<WireBarEvent>,
    ) -> tokio::task::JoinHandle<()> {
        let client = self.client.clone();
        let status_tx = self.status_tx(&item);
        let session = self.cfg.session.clone();
        let policy = self.cfg.policy.clone();
        tokio::spawn(async move {
            run_subscription(
                client, item, tf, unit, barsback, session, policy, tx, status_tx,
            )
            .await;
        })
    }
}

/// One subscription's connect / read / reconnect loop.
#[allow(clippy::too_many_arguments)]
async fn run_subscription(
    client: Arc<TsClient>,
    item: Subject,
    tf: Timeframe,
    unit: BarUnit,
    barsback: u32,
    session: StreamSession,
    policy: ReconnectPolicy,
    tx: broadcast::Sender<WireBarEvent>,
    status_tx: broadcast::Sender<StreamStatus>,
) {
    let mut reconnector = Reconnector::new(policy);
    loop {
        let url = match subscription_url(&item, unit, barsback) {
            Ok(u) => u,
            Err(e) => {
                // Local refusal: the URL cannot become valid by retrying.
                log::error!("ts bar stream {item}: refusing to connect: {e}");
                let _ = status_tx.send(StreamStatus::Disconnected);
                return;
            }
        };
        #[cfg(test)]
        let url = client.v3_url(url.strip_prefix(&crate::v3_url("")).unwrap_or(&url));

        let resp = match client.get_stream(&url).await {
            Ok(r) => {
                let _ = status_tx.send(StreamStatus::Connected);
                r
            }
            Err(e) => {
                // A connect that never opened delivered nothing, which is exactly
                // the input the policy needs to tell "ended" from "never worked".
                match reconnector.on_stream_end(0, Some(&e)) {
                    Action::Stop { reason } => {
                        log::error!("ts bar stream {item}: stopping: {reason} (last error: {e})");
                        let _ = status_tx.send(StreamStatus::Disconnected);
                        return;
                    }
                    action => {
                        if !announce_and_wait(action, &status_tx, &item).await {
                            return;
                        }
                        continue;
                    }
                }
            }
        };

        let mut stream = BarStreamSession::new(
            resp,
            unit,
            reconnector.policy().read_deadline,
            session.initial_gate(),
        );
        let mut seam = SeamBuffer::default();
        let stream_err = loop {
            match next_batch_with_gate_refresh(&mut stream, GATE_REFRESH_INTERVAL, || {
                session.is_open()
            })
            .await
            {
                Ok(None) => break None,
                Err(e) => break Some(e),
                Ok(Some(events)) => {
                    if !forward(&events, &item, tf, &mut seam, &tx) {
                        // Every receiver is gone. The consumer has stopped caring;
                        // holding the socket open would be a leak, not resilience.
                        log::info!("ts bar stream {item}: no receivers left, stopping");
                        return;
                    }
                }
            }
        };

        // A burst that never reached its boundary still has to go out: the
        // consumer's watermark is what makes a partial replay harmless, and
        // withholding it would silently widen a gap.
        if let Some(ev) = seam.take()
            && tx.send(ev).is_err()
        {
            log::info!("ts bar stream {item}: no receivers left, stopping");
            return;
        }

        if let Some(e) = &stream_err {
            log::warn!("ts bar stream {item}: stream ended: {e}");
        }
        match reconnector.on_stream_end(stream.live_delivered(), stream_err.as_ref()) {
            Action::Stop { reason } => {
                log::error!("ts bar stream {item}: stopping: {reason}");
                let _ = status_tx.send(StreamStatus::Disconnected);
                return;
            }
            action => {
                if !announce_and_wait(action, &status_tx, &item).await {
                    return;
                }
            }
        }
    }
}

/// The stream URL for `item`, every session: one upstream per item that each
/// consumer cuts to its own. The v3 spec (read 2026-09-30): `sessiontemplate`
/// extends intraday bars past the regular session, an option's by its own
/// `USOptPreAndPost` (2026-12-01; `USEQ24Hour` serves an option its regular
/// session alone), and this stream is intraday only ([`bar_unit_for`]).
fn subscription_url(item: &Subject, unit: BarUnit, barsback: u32) -> crate::error::Result<String> {
    use crate::bars::SessionTemplate;
    let template = match item.class() {
        Some(InstrumentClass::Option) => SessionTemplate::UsOptPreAndPost,
        _ => SessionTemplate::Useq24Hour,
    };
    stream_url(item, unit, barsback, Some(template))
}

/// Announce `Reconnecting` and honour any backoff. `false` means stop.
async fn announce_and_wait(
    action: Action,
    status_tx: &broadcast::Sender<StreamStatus>,
    item: &Subject,
) -> bool {
    let _ = status_tx.send(StreamStatus::Reconnecting);
    match action {
        Action::ReconnectNow => true,
        Action::ReconnectAfter {
            delay,
            refresh_token,
        } => {
            log::info!(
                "ts bar stream {item}: reconnecting in {:?}{}",
                delay,
                if refresh_token {
                    " (with a fresh token)"
                } else {
                    ""
                }
            );
            // The token is minted by `TsClient` on the next request; the 401
            // retry covers a token the server rejects, so there is nothing to
            // force here beyond the wait.
            tokio::time::sleep(delay).await;
            true
        }
        Action::Stop { .. } => false,
    }
}

/// Map one vendor batch onto the wire contract. `false` means every receiver is gone.
fn forward(
    events: &[TsBarEvent],
    item: &Subject,
    tf: Timeframe,
    seam: &mut SeamBuffer,
    tx: &broadcast::Sender<WireBarEvent>,
) -> bool {
    for ev in events {
        match ev {
            // History accumulates; closed-only, enforced inside `push`.
            TsBarEvent::Replay(bar) => seam.push(bar, item),
            // The boundary ends the burst AND is itself a forming bar. Flush
            // first so ordering is preserved, then emit it as the in-progress
            // `Live` it actually is -- never as a settled seam member.
            TsBarEvent::HistoryBoundary(bar) => {
                if let Some(batch) = seam.take()
                    && tx.send(batch).is_err()
                {
                    return false;
                }
                if let Some(snap) = to_snapshot(bar, item, tf)
                    && tx.send(WireBarEvent::Live(snap)).is_err()
                {
                    return false;
                }
            }
            // A live frame can arrive with no boundary before it (a connect that
            // asked for no history, or a vendor that omits the marker), so flush
            // defensively rather than assuming the boundary ran.
            TsBarEvent::Live(bar) => {
                if let Some(batch) = seam.take()
                    && tx.send(batch).is_err()
                {
                    return false;
                }
                if let Some(snap) = to_snapshot(bar, item, tf)
                    && tx.send(WireBarEvent::Live(snap)).is_err()
                {
                    return false;
                }
            }
        }
    }
    true
}

impl LiveStream for TsBarStream {
    fn subscribe_bars(
        &self,
        item: &Subject,
        timeframe: Timeframe,
        from_time: Option<i64>,
    ) -> Pin<
        Box<
            dyn Future<Output = Result<broadcast::Receiver<WireBarEvent>, BrokerageError>>
                + Send
                + '_,
        >,
    > {
        let item = item.clone();
        Box::pin(async move {
            let (unit, secs) = bar_unit_for(timeframe)?;
            let now_ms = taji_plugin::clock::now().as_millisecond();
            let barsback = barsback_for(
                from_time,
                now_ms,
                secs,
                self.cfg.connect_replay_bars,
                self.cfg.max_replay_bars,
            );

            // Validate the URL BEFORE handing back a receiver: a caller that gets
            // `Ok(rx)` is entitled to assume a connection is being attempted, and a
            // symbol this vendor cannot spell must be a subscribe-time refusal
            // rather than a channel that never speaks.
            stream_url(&item, unit, barsback, None)
                .map_err(|e| BrokerageError::Provider(format!("bar-stream URL for {item}: {e}")))?;

            let (tx, rx) = broadcast::channel(BAR_CHANNEL_DEPTH);
            let handle = self.spawn_subscription(item.clone(), timeframe, unit, barsback, tx);
            let mut subs = self.subs.lock().expect("TsBarStream subs mutex poisoned");
            // Replacing an existing subscription aborts the old task; leaving both
            // running would double-deliver into two channels off one symbol.
            if let Some(prev) = subs.insert((item, timeframe), handle) {
                prev.abort();
            }
            Ok(rx)
        })
    }

    fn unsubscribe(
        &self,
        item: &Subject,
        timeframe: Timeframe,
    ) -> Pin<Box<dyn Future<Output = Result<(), BrokerageError>> + Send + '_>> {
        let item = item.clone();
        Box::pin(async move {
            let handle = {
                let mut subs = self.subs.lock().expect("TsBarStream subs mutex poisoned");
                subs.remove(&(item, timeframe))
            };
            // A no-op when the subscription does not exist, per the trait contract.
            if let Some(h) = handle {
                h.abort();
            }
            Ok(())
        })
    }

    fn stream_status_rx(&self, item: &Subject) -> Option<broadcast::Receiver<StreamStatus>> {
        Some(self.status_tx(item).subscribe())
    }
}

impl Drop for TsBarStream {
    fn drop(&mut self) {
        // Tasks hold `Arc<TsClient>`, not `&self`, so they would outlive this
        // struct and keep sockets open against a consumer that has gone away.
        if let Ok(subs) = self.subs.lock() {
            for h in subs.values() {
                h.abort();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn it(text: &str) -> Subject {
        text.parse().expect("an item")
    }
    use crate::bars::{BarStatus, Phase};
    use chrono::{DateTime, Utc};
    use rust_decimal::Decimal;

    #[test]
    fn every_intraday_stream_asks_every_session() {
        let url = |text| subscription_url(&it(text), BarUnit::one_minute(), 5).unwrap();
        assert!(url("equity:AAPL").ends_with("&sessiontemplate=USEQ24Hour"));
        assert!(url("future:MNQZ26").ends_with("&sessiontemplate=USEQ24Hour"));
        assert!(url("option:SPY261203C00739000").ends_with("&sessiontemplate=USOptPreAndPost"));
    }

    fn bar(ts_secs: i64, status: BarStatus, phase: Phase, boundary: bool) -> Bar {
        Bar {
            ts: DateTime::<Utc>::from_timestamp(ts_secs, 0).expect("valid ts"),
            open: Decimal::ONE,
            high: Decimal::TWO,
            low: Decimal::new(5, 1),
            close: Decimal::new(15, 1),
            volume: Decimal::TEN,
            total_ticks: None,
            up_volume: None,
            down_volume: None,
            status,
            phase,
            is_end_of_history: boundary,
        }
    }

    #[test]
    fn a_daily_timeframe_is_refused_rather_than_silently_served_as_minutes() {
        let e = bar_unit_for(Timeframe::Daily).expect_err("daily is not a stream");
        assert!(
            format!("{e}").contains("GetBars"),
            "the refusal must name the alternative: {e}"
        );
        // The intraday intervals it DOES serve map to Minute units.
        for tf in [
            Timeframe::OneMinute,
            Timeframe::FiveMinute,
            Timeframe::FifteenMinute,
            Timeframe::ThirtyMinute,
            Timeframe::OneHour,
        ] {
            let (u, secs) = bar_unit_for(tf).expect("an intraday interval");
            assert_eq!(u.unit, Unit::Minute);
            assert_eq!(
                i64::from(u.interval) * 60,
                secs,
                "width must match the interval for {tf:?}"
            );
        }
    }

    /// The invariant the whole adapter exists to hold: `Seam` is closed-only.
    /// A forming bar reaching a seam is the dxLink defect this vendor lets us avoid.
    #[test]
    fn a_forming_bar_can_never_enter_a_seam() {
        let mut seam = SeamBuffer::default();
        seam.push(
            &bar(60, BarStatus::Closed, Phase::Replay, false),
            &it("equity:AAPL"),
        );
        seam.push(
            &bar(120, BarStatus::Open, Phase::Replay, false),
            &it("equity:AAPL"),
        );
        seam.push(
            &bar(180, BarStatus::Closed, Phase::Replay, false),
            &it("equity:AAPL"),
        );
        let Some(WireBarEvent::Seam(bars)) = seam.take() else {
            panic!("expected a seam");
        };
        assert_eq!(
            bars.iter().map(|b| b.time).collect::<Vec<_>>(),
            vec![60, 180],
            "the BarStatus::Open bar must have been dropped, not carried as settled"
        );
        assert!(seam.take().is_none(), "taking must reset the buffer");
    }

    #[test]
    fn a_seam_is_sorted_and_deduped_as_the_wire_contract_requires() {
        let mut seam = SeamBuffer::default();
        for t in [180, 60, 120, 60] {
            seam.push(
                &bar(t, BarStatus::Closed, Phase::Replay, false),
                &it("equity:AAPL"),
            );
        }
        let Some(WireBarEvent::Seam(bars)) = seam.take() else {
            panic!("expected a seam")
        };
        assert_eq!(
            bars.iter().map(|b| b.time).collect::<Vec<_>>(),
            vec![60, 120, 180]
        );
    }

    /// The boundary frame carries `BarStatus: Open`. Emitting it as a settled bar
    /// is what stores a truncated minute as final.
    #[test]
    fn the_history_boundary_is_emitted_as_an_in_progress_live_after_the_seam() {
        let (tx, mut rx) = broadcast::channel(16);
        let mut seam = SeamBuffer::default();
        let events = vec![
            TsBarEvent::Replay(bar(60, BarStatus::Closed, Phase::Replay, false)),
            TsBarEvent::Replay(bar(120, BarStatus::Closed, Phase::Replay, false)),
            TsBarEvent::HistoryBoundary(bar(180, BarStatus::Open, Phase::Replay, true)),
        ];
        assert!(forward(
            &events,
            &it("equity:SPY"),
            Timeframe::OneMinute,
            &mut seam,
            &tx
        ));

        match rx.try_recv().expect("the seam first") {
            WireBarEvent::Seam(bars) => {
                assert_eq!(
                    bars.iter().map(|b| b.time).collect::<Vec<_>>(),
                    vec![60, 120]
                );
            }
            other => panic!("expected the seam before the boundary, got {other:?}"),
        }
        match rx.try_recv().expect("then the boundary") {
            WireBarEvent::Live(s) => {
                assert_eq!(s.bar.time, 180);
                assert!(
                    !s.is_closed,
                    "the boundary frame is a FORMING bar, never settled"
                );
                assert_eq!(s.symbol, "SPY");
                assert_eq!(s.timeframe, Timeframe::OneMinute);
            }
            other => panic!("expected a Live boundary, got {other:?}"),
        }
    }

    #[test]
    fn a_live_frame_is_settled_only_when_the_vendor_says_closed() {
        let (tx, mut rx) = broadcast::channel(16);
        let mut seam = SeamBuffer::default();
        let events = vec![
            TsBarEvent::Live(bar(240, BarStatus::Closed, Phase::Live, false)),
            TsBarEvent::Live(bar(300, BarStatus::Open, Phase::Live, false)),
        ];
        assert!(forward(
            &events,
            &it("equity:SPY"),
            Timeframe::OneMinute,
            &mut seam,
            &tx
        ));
        let closed = rx.try_recv().expect("first live");
        let forming = rx.try_recv().expect("second live");
        assert!(matches!(closed, WireBarEvent::Live(s) if s.is_closed && s.bar.time == 240));
        assert!(matches!(forming, WireBarEvent::Live(s) if !s.is_closed && s.bar.time == 300));
    }

    /// A live frame with no boundary before it must still flush pending history,
    /// or the burst would be reordered behind it.
    #[test]
    fn a_live_frame_flushes_pending_history_before_itself() {
        let (tx, mut rx) = broadcast::channel(16);
        let mut seam = SeamBuffer::default();
        let events = vec![
            TsBarEvent::Replay(bar(60, BarStatus::Closed, Phase::Replay, false)),
            TsBarEvent::Live(bar(120, BarStatus::Closed, Phase::Live, false)),
        ];
        assert!(forward(
            &events,
            &it("equity:SPY"),
            Timeframe::OneMinute,
            &mut seam,
            &tx
        ));
        assert!(
            matches!(rx.try_recv().expect("seam first"), WireBarEvent::Seam(b) if b.len() == 1)
        );
        assert!(
            matches!(rx.try_recv().expect("live second"), WireBarEvent::Live(s) if s.bar.time == 120)
        );
    }

    #[test]
    fn forward_reports_when_every_receiver_is_gone() {
        let (tx, rx) = broadcast::channel(16);
        drop(rx);
        let mut seam = SeamBuffer::default();
        let events = vec![TsBarEvent::Live(bar(
            60,
            BarStatus::Closed,
            Phase::Live,
            false,
        ))];
        assert!(
            !forward(
                &events,
                &it("equity:SPY"),
                Timeframe::OneMinute,
                &mut seam,
                &tx
            ),
            "a dead channel must stop the loop rather than spin holding a socket"
        );
    }

    /// Two subscriptions, one redialing: only its own status rail hears
    /// `Reconnecting`; the other's hears nothing.
    #[tokio::test]
    async fn a_redial_is_told_only_to_its_own_symbol() {
        use wiremock::matchers::{method, path};
        use wiremock::{Mock, MockServer, ResponseTemplate};
        let server = MockServer::start().await;
        // An empty body ends at once with no live frame: a redial.
        Mock::given(method("GET"))
            .and(path("/v3/marketdata/stream/barcharts/AAA"))
            .respond_with(ResponseTemplate::new(200))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/v3/marketdata/stream/barcharts/BBB"))
            .respond_with(ResponseTemplate::new(200).set_delay(Duration::from_secs(60)))
            .mount(&server)
            .await;
        let mut tokens =
            crate::auth::TokenStore::new(crate::test_login("tok"), reqwest::Client::new());
        tokens.seed_for_test(Duration::from_secs(1200));
        let client = TsClient::new(
            "status-test",
            tokens,
            Arc::new(crate::ratelimit::RateLimits::new()),
        )
        .with_test_base(server.uri());
        let stream = TsBarStream::new(
            Arc::new(client),
            TsBarStreamConfig::for_session(Arc::new(|| true)),
        );
        let mut a = stream.stream_status_rx(&it("equity:AAA")).unwrap();
        let mut b = stream.stream_status_rx(&it("equity:BBB")).unwrap();
        let _bars_a = stream
            .subscribe_bars(&it("equity:AAA"), Timeframe::OneMinute, None)
            .await
            .unwrap();
        let _bars_b = stream
            .subscribe_bars(&it("equity:BBB"), Timeframe::OneMinute, None)
            .await
            .unwrap();
        tokio::time::timeout(Duration::from_secs(10), async {
            while a.recv().await.unwrap() != StreamStatus::Reconnecting {}
        })
        .await
        .expect("AAA redials");
        assert_eq!(
            b.try_recv(),
            Err(broadcast::error::TryRecvError::Empty),
            "BBB heard AAA's status"
        );
    }

    #[test]
    fn barsback_translates_a_time_floor_into_a_clamped_count() {
        let now = 1_800_000_000_000i64;
        // 10 minutes back at a 1-minute width.
        assert_eq!(barsback_for(Some(now - 600_000), now, 60, 5, 1_440), 10);
        // Rounds UP: a floor landing mid-bar still needs that bar.
        assert_eq!(barsback_for(Some(now - 601_000), now, 60, 5, 1_440), 11);
        // Absent floor -> the configured default.
        assert_eq!(barsback_for(None, now, 60, 5, 1_440), 5);
        // A future floor is not a negative count.
        assert_eq!(barsback_for(Some(now + 600_000), now, 60, 5, 1_440), 5);
        // Clamped by the caller's ceiling...
        assert_eq!(barsback_for(Some(0), now, 60, 5, 1_440), 1_440);
        // ...and by the vendor's, which the caller cannot exceed.
        assert_eq!(
            barsback_for(Some(0), now, 60, 5, u32::MAX),
            MAX_INTRADAY_BARS
        );
        // Never zero: the vendor refuses barsback=0.
        assert_eq!(barsback_for(Some(now - 1), now, 60, 5, 1_440), 1);
    }

    #[test]
    fn the_session_gate_seeds_from_the_predicate_and_has_no_default() {
        let open = StreamSession::WhenOpen(Arc::new(|| true));
        assert_eq!(
            open.initial_gate(),
            SessionGate::CallerManaged { in_session: true }
        );
        let shut = StreamSession::WhenOpen(Arc::new(|| false));
        assert_eq!(
            shut.initial_gate(),
            SessionGate::CallerManaged { in_session: false }
        );
        assert_eq!(
            StreamSession::Always.initial_gate(),
            SessionGate::AlwaysArmed
        );
    }

    /// A stream frame reads its price exactly past f64; a share's fractional
    /// volume rounds, a coin's keeps it.
    #[test]
    fn a_frame_reads_exactly_and_a_share_is_whole() {
        let read = |item: &str, volume: &str| {
            let frame = serde_json::json!({
                "High": "1234.56789012345678", "Low": "1234.56789012345678",
                "Open": "1234.56789012345678", "Close": "1234.56789012345678",
                "TimeStamp": "2026-09-30T18:00:00Z", "TotalVolume": volume,
                "IsRealtime": true, "IsEndOfHistory": false, "BarStatus": "Closed",
            });
            to_ohlcv(
                &Bar::from_json(&frame, BarUnit::one_minute()).unwrap(),
                &it(item),
            )
        };
        let bar = read("equity:AAPL", "100").expect("a whole share count");
        assert_eq!(bar.close.to_string(), "1234.56789012345678");
        assert_eq!(
            read("equity:AAPL", "10.5").unwrap().volume,
            Decimal::from(10)
        );
        assert_eq!(
            read("crypto:BTC/USD", "0.25").unwrap().volume,
            Decimal::new(25, 2)
        );
    }

    /// The minute bar of `bars::tests::wire_bar` streamed as each live class's.
    #[test]
    fn a_streamed_bar_fills_what_facts_declares() {
        use taji_plugin::vendor::brokerage::DataProduct;
        let bar = Bar::from_json(&crate::bars::tests::wire_bar(), BarUnit::one_minute()).unwrap();
        for item in [
            "equity:AAPL",
            "future:MNQZ26",
            "index:$SPX.X",
            "option:SPY261203C00739000",
            "crypto:BTC/USD",
            "future_option:NQZ26 C30750",
        ] {
            let item = it(item);
            let row = to_ohlcv(&bar, &item).expect("a bar");
            let class = item.class().expect("a class");
            crate::source::tests::holds(class, DataProduct::Bars, &[row]);
        }
    }

    #[test]
    fn a_bar_carries_no_vendor_vwap_and_says_so() {
        let o = to_ohlcv(
            &bar(60, BarStatus::Closed, Phase::Live, false),
            &it("equity:AAPL"),
        )
        .unwrap();
        assert_eq!(
            o.vwap, None,
            "the vendor serves no VWAP; None is the honest answer"
        );
        assert_eq!(o.time, 60);
        assert_eq!(o.close, Decimal::new(15, 1));
    }
}
