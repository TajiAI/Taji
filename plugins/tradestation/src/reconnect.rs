//! The stream reconnect policy and gap tracker.
//!
//! # Reconnect is the steady state here, not the exception
//!
//! Measured stream lifetimes on `v3/marketdata/stream/barcharts` ran from **~2
//! minutes to ~33 minutes** with no fixed ceiling, and one termination came back
//! as `CURLE_PARTIAL_FILE` -- the connection dropped mid-body without the
//! terminating chunk, carrying zero error frames to explain itself. So a design
//! that treats disconnection as an incident would be in a permanent incident.
//!
//! That single observation drives the most important rule here: **a stream that
//! ends after delivering data is not a failure.** It reconnects immediately and
//! resets its backoff. Backoff is reserved for streams that fail *without*
//! producing anything, which is the signature of a real fault -- bad credentials,
//! a dead endpoint, a throttle. Conflating the two produces exponentially growing
//! blindness on a feed that is behaving exactly as the vendor built it. Backoff
//! never gives up: only an unrecoverable error stops the loop.
//!
//! # The read deadline exists because nothing below it will fire
//!
//! A half-open TCP connection was held open in an instrumented path: the client
//! received **nothing for 161 s and never errored**, while 241,326 bytes kept
//! arriving upstream. The socket stayed `ESTABLISHED`; a blocking read returned
//! neither data nor error. Keepalive is the only lower-layer probe and on macOS it
//! is off by default (`net.inet.tcp.always_keepalive = 0`) and two hours when on.
//!
//! # Why the deadline must be session-aware
//!
//! The tempting deadline -- "no bar for N minutes means dead" -- fires on healthy
//! streams, for two independent reasons that were both measured:
//!
//! - **Halts are clean gaps.** The 21:00–22:00Z CME halt returns *no bars at all*,
//!   not zero-volume padding: a 120-minute request spanning it yielded 60 bars with
//!   a 60-minute hole.
//! - **Quiet contracts skip minutes.** Over one 120-minute window the front month
//!   produced 120 bars and the deferred month produced 109.
//!
//! So the deadline is suspended outside the session, via a caller-supplied
//! predicate. It is a constructor argument rather than a documented obligation
//! because a rail that silently degrades to "always in session" is worse than no
//! rail: it fires spuriously every day at the halt, and gets muted.

use std::time::Duration;

use chrono::{DateTime, Utc};

use crate::bars::{Bar, Bound, GetBars};
use crate::error::TsError;
use crate::stamp::BarUnit;

/// What to do after a stream ends.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    /// Redial now. The stream was healthy and simply ended.
    ReconnectNow,
    /// Redial after waiting, and mint a fresh token first if `refresh_token`.
    ReconnectAfter {
        delay: Duration,
        refresh_token: bool,
    },
    /// Do not redial. The fault will reproduce.
    Stop { reason: String },
}

/// Tunables for the reconnect loop.
#[derive(Debug, Clone)]
pub struct ReconnectPolicy {
    /// Longest silence tolerated **while in session** before the stream is
    /// declared dead.
    ///
    /// Sized from the measured inter-frame gap on the front month, which ran
    /// p50 <1 s, p95 1 s, max 4 s across 720 frames in 203 s. 30 s is roughly
    /// seven times the observed worst case -- wide enough that ordinary quiet does
    /// not trip it, narrow enough that a half-open connection is caught in seconds
    /// rather than the 161 s that went unnoticed without one.
    pub read_deadline: Duration,
    pub base_backoff: Duration,
    pub max_backoff: Duration,
}

impl Default for ReconnectPolicy {
    fn default() -> Self {
        Self {
            read_deadline: Duration::from_secs(30),
            base_backoff: Duration::from_secs(1),
            max_backoff: Duration::from_secs(60),
        }
    }
}

/// Tracks consecutive failures and decides what happens next.
#[derive(Debug)]
pub struct Reconnector {
    policy: ReconnectPolicy,
    consecutive_failures: u32,
}

impl Reconnector {
    #[must_use]
    pub fn new(policy: ReconnectPolicy) -> Self {
        Self {
            policy,
            consecutive_failures: 0,
        }
    }

    #[must_use]
    pub fn policy(&self) -> &ReconnectPolicy {
        &self.policy
    }

    #[must_use]
    pub fn consecutive_failures(&self) -> u32 {
        self.consecutive_failures
    }

    /// A stream ended. `live_frames` is how many frames it produced **from the LIVE
    /// phase** -- see [`crate::barstream::BarStreamSession::live_delivered`].
    ///
    /// The count is the whole discriminator, and it is deliberately "did it ever
    /// work" rather than "did it work for long enough": one live bar before the
    /// drop has proved the credentials, the endpoint and the entitlement all work.
    ///
    /// # It must NOT be the total frame count
    ///
    /// Every connect replays a history burst before the first live frame, so a
    /// total-frame discriminator is constant-true for any connect that opens at
    /// all: `consecutive_failures` resets every time and the exponential backoff
    /// below never engages. A stream that opens, replays and dies then spins at
    /// full speed; `only_live_frames_count_as_progress_so_the_backoff_can_engage`
    /// pins the fix.
    pub fn on_stream_end(&mut self, live_frames: u64, err: Option<&TsError>) -> Action {
        if live_frames > 0 {
            self.consecutive_failures = 0;
            return Action::ReconnectNow;
        }
        if let Some(e) = err
            && !e.is_recoverable()
        {
            return Action::Stop {
                reason: format!("unrecoverable: {e}"),
            };
        }
        self.consecutive_failures += 1;
        // A 401 arrives as a control frame on an HTTP 200 stream, so the token has
        // to be renewed before redialling or the next connect repeats it exactly.
        let refresh_token = matches!(
            err,
            Some(TsError::StreamControl {
                status: Some(401),
                ..
            })
        );
        let shift = self.consecutive_failures.saturating_sub(1).min(16);
        let delay = self
            .policy
            .base_backoff
            .saturating_mul(1u32 << shift)
            .min(self.policy.max_backoff);
        Action::ReconnectAfter {
            delay,
            refresh_token,
        }
    }

    /// Reset after a clean, productive session.
    pub fn reset(&mut self) {
        self.consecutive_failures = 0;
    }
}

/// Tracks the last settled bar so a reconnect can refill exactly the gap.
///
/// The watermark advances on **final bars only**. A forming bar's timestamp would
/// advance it to a minute that has not finished, and the refill would then skip
/// that minute's settled value forever -- the silent one-bar loss, arriving by a
/// different road than the bound arithmetic.
#[derive(Debug, Default, Clone)]
pub struct GapTracker {
    watermark: Option<DateTime<Utc>>,
}

impl GapTracker {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// The last settled bar's archive-convention stamp.
    #[must_use]
    pub fn watermark(&self) -> Option<DateTime<Utc>> {
        self.watermark
    }

    /// Observe a bar. Only final bars advance the watermark, and it never moves
    /// backwards -- the replay burst on every reconnect re-delivers bars already
    /// seen, and a monotonic watermark is what makes that harmless.
    pub fn observe(&mut self, bar: &Bar) {
        if !bar.is_final() {
            return;
        }
        self.watermark = Some(match self.watermark {
            Some(w) if w >= bar.ts => w,
            _ => bar.ts,
        });
    }

    /// Should this bar be passed downstream, or is it a replay of settled history?
    #[must_use]
    pub fn is_new(&self, bar: &Bar) -> bool {
        match self.watermark {
            Some(w) => bar.ts > w,
            None => true,
        }
    }

    /// The request that refills `(watermark, up_to]`, or `None` if there is no
    /// watermark yet (cold start -- the caller wants `BarsBack` instead).
    ///
    /// Uses [`Bound::Window`] rather than `barsback` deliberately: the window is
    /// idempotent and independent of "now", so a retry fetches the same bars,
    /// whereas the same `barsback` slides. `up_to` is inclusive and in archive
    /// convention; over-requesting is harmless because the watermark drops what is
    /// already held.
    #[must_use]
    pub fn gap_fill(&self, symbol: &str, unit: BarUnit, up_to: DateTime<Utc>) -> Option<GetBars> {
        let w = self.watermark?;
        if up_to <= w {
            return None;
        }
        Some(GetBars {
            symbol: symbol.to_string(),
            unit,
            // `start = w` re-requests the watermark bar itself. That is one
            // deliberate bar of overlap: it costs nothing (the guard drops it) and
            // it means an off-by-one in either direction still covers the gap,
            // rather than leaving a hole that nothing downstream could detect.
            bound: Bound::Window {
                start: w,
                end: up_to,
            },
            session_template: None,
        })
    }

    /// Drop all state. Called when the consumer cannot prove continuity.
    pub fn reset(&mut self) {
        self.watermark = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bars::{BarStatus, Phase};
    use chrono::TimeZone;

    fn d(v: f64) -> rust_decimal::Decimal {
        taji_plugin::vendor::types::px::from_f64(v).unwrap()
    }

    fn t(h: u32, m: u32) -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 7, 29, h, m, 0).unwrap()
    }

    fn bar(h: u32, m: u32, status: BarStatus) -> Bar {
        Bar {
            ts: t(h, m),
            open: d(1.0),
            high: d(1.0),
            low: d(1.0),
            close: d(1.0),
            volume: d(1.0),
            total_ticks: None,
            up_volume: None,
            down_volume: None,
            status,
            phase: Phase::Live,
            is_end_of_history: false,
        }
    }

    /// The central lesson of the lifetime measurement: streams die every few
    /// minutes after working perfectly, and that must not accumulate backoff.
    #[test]
    fn a_stream_that_delivered_data_reconnects_immediately_and_clears_backoff() {
        let mut r = Reconnector::new(ReconnectPolicy::default());
        r.on_stream_end(0, None);
        r.on_stream_end(0, None);
        assert_eq!(r.consecutive_failures(), 2);
        assert_eq!(r.on_stream_end(500, None), Action::ReconnectNow);
        assert_eq!(
            r.consecutive_failures(),
            0,
            "a productive stream is not a failure"
        );
    }

    #[test]
    fn a_stream_that_produced_nothing_backs_off_exponentially_and_is_capped() {
        let mut r = Reconnector::new(ReconnectPolicy::default());
        let mut delays = Vec::new();
        for _ in 0..8 {
            if let Action::ReconnectAfter { delay, .. } = r.on_stream_end(0, None) {
                delays.push(delay);
            }
        }
        assert_eq!(delays[0], Duration::from_secs(1));
        assert_eq!(delays[1], Duration::from_secs(2));
        assert_eq!(delays[2], Duration::from_secs(4));
        assert!(delays.iter().all(|d| *d <= Duration::from_secs(60)));
        assert!(delays.windows(2).all(|w| w[0] <= w[1]), "must be monotonic");
    }

    #[test]
    fn a_401_control_frame_forces_a_token_refresh_before_redialling() {
        let mut r = Reconnector::new(ReconnectPolicy::default());
        let e = TsError::StreamControl {
            status: Some(401),
            message: "expired".into(),
        };
        match r.on_stream_end(0, Some(&e)) {
            Action::ReconnectAfter { refresh_token, .. } => assert!(refresh_token),
            other => panic!("expected a delayed reconnect with a refresh, got {other:?}"),
        }
    }

    #[test]
    fn an_unrecoverable_error_stops_instead_of_looping() {
        let mut r = Reconnector::new(ReconnectPolicy::default());
        let e = TsError::InvalidRequest("barsback=0".into());
        assert!(matches!(r.on_stream_end(0, Some(&e)), Action::Stop { .. }));
    }

    #[test]
    fn empty_connects_never_give_up() {
        let mut r = Reconnector::new(ReconnectPolicy::default());
        let stalled = TsError::StreamStalled { elapsed_secs: 30 };
        for _ in 0..1000 {
            assert!(matches!(
                r.on_stream_end(0, Some(&stalled)),
                Action::ReconnectAfter { delay, .. } if delay <= Duration::from_secs(60)
            ));
        }
    }

    #[test]
    fn only_settled_bars_advance_the_watermark() {
        let mut g = GapTracker::new();
        g.observe(&bar(18, 5, BarStatus::Open));
        assert_eq!(
            g.watermark(),
            None,
            "a forming bar must not advance the watermark"
        );
        g.observe(&bar(18, 5, BarStatus::Closed));
        assert_eq!(g.watermark(), Some(t(18, 5)));
    }

    #[test]
    fn the_watermark_never_moves_backwards_under_replay() {
        let mut g = GapTracker::new();
        g.observe(&bar(18, 10, BarStatus::Closed));
        // The reconnect burst re-delivers 200 older bars.
        for m in 0..10 {
            g.observe(&bar(18, m, BarStatus::Closed));
        }
        assert_eq!(g.watermark(), Some(t(18, 10)));
    }

    #[test]
    fn replayed_bars_are_recognised_as_already_held() {
        let mut g = GapTracker::new();
        g.observe(&bar(18, 10, BarStatus::Closed));
        assert!(
            !g.is_new(&bar(18, 10, BarStatus::Closed)),
            "the boundary bar is not new"
        );
        assert!(!g.is_new(&bar(18, 3, BarStatus::Closed)));
        assert!(g.is_new(&bar(18, 11, BarStatus::Closed)));
    }

    #[test]
    fn gap_fill_requests_an_exact_window_that_overlaps_the_watermark_by_one_bar() {
        let mut g = GapTracker::new();
        g.observe(&bar(18, 10, BarStatus::Closed));
        let req = g
            .gap_fill("NQU26", BarUnit::one_minute(), t(18, 20))
            .unwrap();
        let url = req.url().unwrap();
        // firstdate = the watermark itself. Because the bound is EXCLUSIVE, this
        // returns 18:11 onward -- the first bar actually missing.
        assert!(url.contains("firstdate=2026-07-29T18:10:00Z"), "{url}");
        assert!(url.contains("lastdate=2026-07-29T18:21:00Z"), "{url}");
        assert!(
            !url.contains("barsback"),
            "gap fill must be idempotent, not now-relative"
        );
    }

    #[test]
    fn there_is_no_gap_to_fill_when_nothing_has_advanced() {
        let mut g = GapTracker::new();
        g.observe(&bar(18, 10, BarStatus::Closed));
        assert!(
            g.gap_fill("NQU26", BarUnit::one_minute(), t(18, 10))
                .is_none()
        );
    }

    #[test]
    fn a_cold_start_has_no_window_to_request() {
        let g = GapTracker::new();
        assert!(
            g.gap_fill("NQU26", BarUnit::one_minute(), t(18, 10))
                .is_none()
        );
    }

    /// The replay burst must not read as progress, or the backoff cannot engage.
    ///
    /// A stream that connects, serves its 5-bar history burst and dies delivers
    /// frames on every attempt. Under the old total-frame discriminator that reset
    /// `consecutive_failures` every time, so the exponential backoff never armed —
    /// the relay spun at full speed, firing a REST gap fill each turn against a
    /// vendor that had asked for less request load. Counting only LIVE frames makes
    /// the same sequence back off.
    #[test]
    fn only_live_frames_count_as_progress_so_the_backoff_can_engage() {
        let mut r = Reconnector::new(ReconnectPolicy::default());

        // Three connects that each replayed and died: zero LIVE frames apiece.
        let mut delays = Vec::new();
        for _ in 0..3 {
            match r.on_stream_end(0, None) {
                Action::ReconnectAfter { delay, .. } => delays.push(delay),
                other => panic!("a connect with no live frame must back off, got {other:?}"),
            }
        }
        assert_eq!(r.consecutive_failures(), 3);
        assert!(
            delays.windows(2).all(|w| w[1] > w[0]),
            "and the backoff must actually grow: {delays:?}"
        );

        // One live frame is progress, and clears the count.
        let mut r = Reconnector::new(ReconnectPolicy::default());
        assert!(matches!(
            r.on_stream_end(0, None),
            Action::ReconnectAfter { .. }
        ));
        assert_eq!(r.consecutive_failures(), 1);
        assert!(matches!(r.on_stream_end(1, None), Action::ReconnectNow));
        assert_eq!(
            r.consecutive_failures(),
            0,
            "one live bar proves the connect worked"
        );
    }
}
