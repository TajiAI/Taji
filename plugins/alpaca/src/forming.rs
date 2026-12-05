//! A symbol's forming one-minute bar between its closes, sent
//! `is_closed: false` so a 5m candle moves inside the minute, as IBKR's
//! (`taji-ibkr/src/live.rs` `Minute`) and Massive's (`plugins/massive/src/live.rs`
//! `Forming`) do.
//!
//! The forming minute comes from Alpaca's `trades` channel — plus `quotes`
//! midpoints for crypto pairs (`https://docs.alpaca.markets/docs/real-time-crypto-pricing-data`,
//! fetched 2026-12-02): `updatedBars` is no forming bar, it re-sends an earlier
//! minute after the half-minute mark when a late print landed
//! (docs.alpaca.markets/docs/real-time-stock-pricing-data, 2026-10-20). What
//! seals a minute stays what sealed it before: a stock's is
//! [`AlpacaBarAggregator`](crate::aggregator::AlpacaBarAggregator)'s close at
//! the next minute's first print (Alpaca's own bar rules, matched to REST), a
//! pair's the vendor's `bars` minute, which folds the same trades and quote
//! midpoints. A tick for a sealed minute is dropped.
//!
//! A bar folded from trades never closes: every minute formed here gets its
//! own closed bar (a pair's vendor bar comes each minute, printed or not; a
//! stock's forming frame needs a print the aggregator's close then carries),
//! so the client answers `closes_every_bar` and the hub's relay drops a held
//! partial at a later window instead of promoting it.
//!
//! A new minute's forming bar is never held for the last minute's close
//! (2026-10-21: a held bar reads as lag): a pair's bar for
//! `M - 60` may land after `M`'s first frames, and every consumer (the hub's
//! fold, exits, marks, the window) takes a close for an earlier minute in
//! place. A bar past [`BAR_GRACE`] behind the next minute's first trade is
//! logged, delaying nothing. A stock's next minute follows its own close in
//! the same print. A redial starts the fold over and keeps what was sealed.
//! Frames within a minute are coalesced to one per [`FORMING_EVERY`]: a
//! stock's SIP tape prints hundreds a second; the session's tick sends what
//! was held.

use std::time::Duration;

use rust_decimal::Decimal;
use taji_plugin::vendor::brokerage::BarEvent;
use taji_plugin::vendor::types::{BarSnapshot, OHLCV, Timeframe};
use tokio::time::Instant;

/// The least time between two forming frames of one minute.
pub(crate) const FORMING_EVERY: Duration = Duration::from_millis(250);

/// When a pair's last vendor bar is logged late: it lands at the next turn
/// (2026-09-23, 2026-10-20), one a minute whether the pair printed or not.
pub(crate) const BAR_GRACE: Duration = Duration::from_secs(5);

pub(crate) struct Forming {
    symbol: String,
    /// The minute forming, with no vwap.
    fold: Option<OHLCV>,
    /// The newest sealed minute.
    closed: i64,
    /// The minute whose vendor bar is owed, since the next minute's first
    /// trade. Logged only.
    awaiting: Option<(i64, Instant)>,
    /// The awaited bar is past [`BAR_GRACE`], logged.
    overdue: bool,
    /// The fold moved since it was last sent.
    dirty: bool,
    sent_at: Option<Instant>,
    late_logged: bool,
}

impl Forming {
    pub(crate) fn new(symbol: &str) -> Self {
        Self {
            symbol: symbol.to_string(),
            fold: None,
            closed: i64::MIN,
            awaiting: None,
            overdue: false,
            dirty: false,
            sent_at: None,
            late_logged: false,
        }
    }

    /// Across a redial: the fold and its waits start over, the sealed minute
    /// stays sealed; what the throttle held goes out first.
    pub(crate) fn restart(&mut self) -> Option<BarEvent> {
        let held = self.flush();
        *self = Self {
            closed: self.closed,
            late_logged: self.late_logged,
            ..Self::new(&self.symbol)
        };
        held
    }

    /// The fold the throttle holds, sent now, before anything replaces or
    /// clears it: a pair's minute is sealed by the vendor's midpoint bar, so a
    /// print lost here may never reach an exit.
    fn flush(&mut self) -> Option<BarEvent> {
        if !self.dirty {
            return None;
        }
        self.dirty = false;
        let fold = self.fold?;
        Some(self.event(fold, false))
    }

    fn late(&mut self, minute: i64) -> bool {
        let late = minute <= self.closed;
        if late && !self.late_logged {
            self.late_logged = true;
            log::info!(
                "alpaca {}: a tick at {minute} for a sealed minute, dropped",
                self.symbol
            );
        }
        late
    }

    /// A pair's trade at `at` (UTC seconds) into its minute.
    pub(crate) fn trade(
        &mut self,
        at: i64,
        price: Decimal,
        size: Decimal,
        now: Instant,
    ) -> Vec<BarEvent> {
        self.step(at, price, size, now)
    }

    /// A pair's quote at `at` (UTC seconds) folded as `(bid + ask) / 2` with
    /// zero volume, matching Alpaca's crypto minute bars
    /// (`https://docs.alpaca.markets/docs/real-time-crypto-pricing-data`, fetched 2026-12-02).
    pub(crate) fn quote(
        &mut self,
        at: i64,
        bid: Decimal,
        ask: Decimal,
        now: Instant,
    ) -> Vec<BarEvent> {
        if bid <= Decimal::ZERO || ask <= Decimal::ZERO {
            return Vec::new();
        }
        self.step(at, (bid + ask) / Decimal::TWO, Decimal::ZERO, now)
    }

    fn step(&mut self, at: i64, price: Decimal, size: Decimal, now: Instant) -> Vec<BarEvent> {
        let minute = at - at.rem_euclid(60);
        if self.late(minute) {
            return Vec::new();
        }
        let mut out = Vec::new();
        if self.fold.is_some_and(|fold| fold.time < minute) {
            out.extend(self.flush());
        }
        match &mut self.fold {
            Some(fold) if fold.time == minute => {
                fold.high = fold.high.max(price);
                fold.low = fold.low.min(price);
                fold.close = price;
                fold.volume += size;
            }
            Some(fold) if fold.time > minute => return out,
            fold => {
                // The minute before this one is owed its bar: it was forming
                // here, or quiet, or on the wire before the subscribe.
                if minute - 60 > self.closed {
                    let since = self.awaiting.map_or(now, |(_, since)| since);
                    self.awaiting = Some((minute - 60, since));
                }
                *fold = Some(OHLCV {
                    time: minute,
                    open: price,
                    high: price,
                    low: price,
                    close: price,
                    volume: size,
                    vwap: None,
                    ..OHLCV::default()
                });
                self.sent_at = None;
            }
        }
        self.dirty = true;
        out.extend(self.release(now));
        out
    }

    /// A stock's minute as the aggregator holds it after a print.
    pub(crate) fn mirror(&mut self, bar: OHLCV, now: Instant) -> Vec<BarEvent> {
        if self.late(bar.time) || self.fold.as_ref() == Some(&bar) {
            return Vec::new();
        }
        let mut out = Vec::new();
        if self.fold.as_ref().is_none_or(|f| f.time != bar.time) {
            out.extend(self.flush());
            self.sent_at = None;
        }
        self.fold = Some(OHLCV { vwap: None, ..bar });
        self.dirty = true;
        out.extend(self.release(now));
        out
    }

    /// A closed minute, after what the throttle held of it; a later minute
    /// forming stays.
    pub(crate) fn seal(&mut self, bar: OHLCV, now: Instant) -> Vec<BarEvent> {
        let mut out = Vec::new();
        if self.fold.as_ref().is_some_and(|f| f.time <= bar.time) {
            out.extend(self.flush());
            self.fold = None;
        }
        out.push(self.event(bar, true));
        let heard_one = self.heard_one();
        self.closed = self.closed.max(bar.time);
        if let Some((minute, since)) = self.awaiting.filter(|(minute, _)| *minute <= bar.time) {
            if minute < bar.time && heard_one {
                log::warn!(
                    "alpaca {}: no bar for {minute} before {}; a minute forming then was dropped, never closed",
                    self.symbol,
                    bar.time
                );
            } else if self.overdue {
                log::info!(
                    "alpaca {}: the bar for {minute} landed {:?} after the next minute's first trade",
                    self.symbol,
                    now.duration_since(since)
                );
            }
            self.awaiting = None;
            self.overdue = false;
        }
        out
    }

    /// The session's tick: what the throttle held.
    pub(crate) fn tick(&mut self, now: Instant) -> Option<BarEvent> {
        if let Some((minute, since)) = self.awaiting
            && !self.overdue
            && now.duration_since(since) >= BAR_GRACE
            && self.heard_one()
        {
            self.overdue = true;
            log::warn!(
                "alpaca {}: no bar for {minute} after {BAR_GRACE:?}; the next minute forms meanwhile",
                self.symbol
            );
        }
        self.release(now)
    }

    /// Whether any minute has sealed: before one has, the bar awaited may
    /// have passed before the subscribe, so its absence is no news.
    fn heard_one(&self) -> bool {
        self.closed > i64::MIN
    }

    fn release(&mut self, now: Instant) -> Option<BarEvent> {
        if !self.dirty {
            return None;
        }
        if self
            .sent_at
            .is_some_and(|at| now.duration_since(at) < FORMING_EVERY)
        {
            return None;
        }
        let fold = self.fold?;
        self.dirty = false;
        self.sent_at = Some(now);
        Some(self.event(fold, false))
    }

    fn event(&self, bar: OHLCV, is_closed: bool) -> BarEvent {
        // A pair's volume stays fractional here, as its vendor bar's does.
        BarEvent::Live(BarSnapshot {
            symbol: self.symbol.clone(),
            timeframe: Timeframe::OneMinute,
            bar,
            is_closed,
        })
    }
}
