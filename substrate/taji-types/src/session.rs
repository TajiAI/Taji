//! Coarse session classification (`classify_session`) for an instant in
//! exchange-local time, and `DayBoundaries`, the UTC phase-boundary instants
//! of one trading day.
//!
//! Hours come from `UsEquitiesCalendar`: pre-market 04:00–09:30, regular
//! 09:30–16:00, after-hours 16:00–20:00, with half-days closing at 13:00 (RTH)
//! and 17:00 (ETH). Overnight 24-hour sessions are not modeled here: they
//! classify as `Closed`.

use chrono::{NaiveDate, Timelike};
use jiff::tz::TimeZone;

use crate::calendar::{ExchangeCalendar, MarketDay, UsEquitiesCalendar};

/// The four UTC phase-boundary instants for one exchange-local trading day.
///
/// `rth_open_utc`/`rth_close_utc` are `None` when the calendar hasn't
/// modeled RTH for this venue (`ExchangeCalendar::rth_bounds` returns
/// `None`) — the ETH legs still resolve independently. Both legs share the
/// same `date`, so on a normal trading day `eth_open_utc <= rth_open_utc <=
/// rth_close_utc <= eth_close_utc`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DayBoundaries {
    pub eth_open_utc: i64,
    pub rth_open_utc: Option<i64>,
    pub rth_close_utc: Option<i64>,
    pub eth_close_utc: i64,
}

/// ETH window: 04:00 inclusive, 20:00 exclusive, exchange-local.
const ETH_OPEN_HOUR: u32 = 4;
const ETH_CLOSE_HOUR: u32 = 20;
/// Regular trading hours start (09:30 ET) — boundary between PreMarket and Open.
const REGULAR_OPEN_HOUR: u32 = 9;
const REGULAR_OPEN_MINUTE: u32 = 30;
/// Regular trading hours end (16:00 ET) — boundary between Open and AfterHours.
const REGULAR_CLOSE_HOUR: u32 = 16;
/// Window around session boundaries that triggers `Session::Transition`. The
/// relay uses Open-class (conservative) policy in this window so a long-lived
/// subscription that crosses a boundary doesn't briefly cut over to a Closed
/// policy mid-emit.
const TRANSITION_WINDOW_SECS: i64 = 120;

/// Coarse session classification for an instant in time.
///
/// Variants are mutually exclusive. The classifier picks one per call.
///
/// Marked `#[non_exhaustive]` so adding a future variant is not a breaking
/// change for downstream `match` arms in other crates.
#[non_exhaustive]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Session {
    /// Regular trading hours (09:30–16:00 exchange-local, weekday; 09:30–13:00
    /// on NYSE half-days, per `rth_bounds`). Live tape flowing at full volume.
    Open,
    /// Pre-market extended hours (04:00–09:30 exchange-local, weekday). Live
    /// tape expected but thinner.
    PreMarket,
    /// After-hours extended hours (16:00–20:00 exchange-local, weekday; clipped
    /// to 13:00–17:00 on NYSE half-days — the RTH close moves to 13:00 and the
    /// ETH close to 17:00). Live tape expected but thinner.
    AfterHours,
    /// Outside ETH (weekday overnight past ETH close, all of weekend). No live
    /// tape coming. Reveal-gating treats parquet as the authoritative source
    /// for the most recent closed session.
    Closed,
    /// Within ±`TRANSITION_WINDOW_SECS` of a session boundary (04:00 / 09:30 /
    /// RTH-close / ETH-close exchange-local, weekday — the RTH close is 16:00
    /// on a full session, 13:00 on a half-day; the ETH close 20:00 / 17:00).
    /// Treated like `Open` for timing policy so a relay started just before a
    /// boundary still uses conservative settings.
    Transition,
    /// Exchange closed all day — full-calendar holiday (federal holiday,
    /// observed weekend-shifted holiday, or one-off closure per
    /// `UsEquitiesCalendar::HISTORICAL_CLOSURES`). Semantically equivalent
    /// to `Closed` for seam-relay timing, but kept as a
    /// distinct variant so telemetry can segregate "holiday cold load" from
    /// "weekend cold load".
    Holiday,
}

/// Classify the instant `now_utc_secs` into a `Session` for the given exchange.
///
/// Calendar-aware:
/// full holidays (July 4, Christmas, etc.) short-circuit to `Session::Holiday`;
/// half-days shrink BOTH session-close boundaries, each read from
/// `UsEquitiesCalendar` rather than hardcoded:
/// - the RTH close from 16:00 to 13:00 (`rth_bounds`), so 13:00–16:00 on an
///   early-close day classifies as `AfterHours`, not `Open`; and
/// - the ETH close from 20:00 to 17:00 (`eth_bounds`), so 17:00–20:00
///   classifies as `Closed`, not `AfterHours`.
pub fn classify_session(now_utc_secs: i64, exchange_tz: &TimeZone) -> Session {
    let Ok(ts) = jiff::Timestamp::from_second(now_utc_secs) else {
        return Session::Closed;
    };
    let local = ts.to_zoned_datetime(exchange_tz.clone());
    let local_date = local.date();
    let Some(today) = NaiveDate::from_ymd_opt(
        i32::from(local_date.year()),
        u32::from(local_date.month().unsigned_abs()),
        u32::from(local_date.day().unsigned_abs()),
    ) else {
        return Session::Closed;
    };
    // Calendar check — weekend and full-holiday classifications short-circuit
    // before any hour-minute arithmetic. Half-days fall through but surface
    // their shortened ETH close via `eth_close_hour` below.
    let eth_close_hour = match UsEquitiesCalendar::INSTANCE.classify(today) {
        MarketDay::Holiday => return Session::Holiday,
        MarketDay::Weekend => return Session::Closed,
        MarketDay::FullSession => ETH_CLOSE_HOUR,
        MarketDay::EarlyClose { eth_close } => eth_close.hour(),
    };
    // The Open→AfterHours boundary is the RTH close, read from the calendar
    // (16:00 on a full session, 13:00 on an NYSE early-close day) rather than
    // the hardcoded 16:00 `REGULAR_CLOSE_HOUR`. On a half-day the regular
    // session genuinely ends at 13:00, so 13:00–16:00 is AfterHours, not Open.
    // `rth_bounds` returns `Some` for every day reaching here (Holiday/Weekend
    // already returned above); the `REGULAR_CLOSE_HOUR` fallback only guards a
    // future venue that models ETH but not RTH.
    //
    // Every `classify_session` consumer sees 13:00–16:00 ET on NYSE half-days
    // as `AfterHours`, not `Open`: regular trading has genuinely closed.
    let (regular_close_hour, regular_close_minute) = UsEquitiesCalendar::INSTANCE
        .rth_bounds(today)
        .map_or((REGULAR_CLOSE_HOUR, 0), |(_open, close)| {
            (close.hour(), close.minute())
        });
    // Boundary check: within TRANSITION_WINDOW_SECS of any of the four weekday
    // boundaries (today's 04:00 / 09:30 / RTH-close / ETH-close). On half-days
    // the RTH-close boundary is 13:00 and the ETH-close boundary is 17:00,
    // rather than 16:00 / 20:00.
    let boundaries: [(u32, u32); 4] = [
        (ETH_OPEN_HOUR, 0),
        (REGULAR_OPEN_HOUR, REGULAR_OPEN_MINUTE),
        (regular_close_hour, regular_close_minute),
        (eth_close_hour, 0),
    ];
    for (h, m) in boundaries {
        let Ok(time) = jiff::civil::Time::new(h as i8, m as i8, 0, 0) else {
            continue;
        };
        let Ok(boundary_dt) = exchange_tz
            .to_ambiguous_zoned_datetime(local_date.to_datetime(time))
            .unambiguous()
        else {
            continue;
        };
        if (now_utc_secs - boundary_dt.timestamp().as_second()).abs() <= TRANSITION_WINDOW_SECS {
            return Session::Transition;
        }
    }
    let h = u32::from(local.hour().unsigned_abs());
    let m = u32::from(local.minute().unsigned_abs());
    let minutes = h * 60 + m;
    let regular_open_min = REGULAR_OPEN_HOUR * 60 + REGULAR_OPEN_MINUTE;
    let regular_close_min = regular_close_hour * 60 + regular_close_minute;
    let eth_open_min = ETH_OPEN_HOUR * 60;
    let eth_close_min = eth_close_hour * 60;
    if minutes >= eth_open_min && minutes < regular_open_min {
        Session::PreMarket
    } else if minutes >= regular_open_min && minutes < regular_close_min {
        Session::Open
    } else if minutes >= regular_close_min && minutes < eth_close_min {
        Session::AfterHours
    } else {
        Session::Closed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ny() -> TimeZone {
        TimeZone::get("America/New_York").unwrap()
    }

    fn et_secs(year: i16, month: i8, day: i8, hour: i8, min: i8) -> i64 {
        jiff::civil::date(year, month, day)
            .at(hour, min, 0, 0)
            .in_tz("America/New_York")
            .unwrap()
            .timestamp()
            .as_second()
    }

    // ── classify_session ────────────────────────────────────────────────

    #[test]
    fn classify_session_open_midmorning() {
        // Tuesday 10:30 ET — solid Open.
        assert_eq!(
            classify_session(et_secs(2026, 4, 14, 10, 30), &ny()),
            Session::Open
        );
    }

    #[test]
    fn classify_session_pre_market() {
        // Tuesday 06:00 ET — PreMarket (between 04:00 and 09:30, both >2 min away).
        assert_eq!(
            classify_session(et_secs(2026, 4, 14, 6, 0), &ny()),
            Session::PreMarket
        );
    }

    #[test]
    fn classify_session_after_hours() {
        // Tuesday 18:00 ET — AfterHours (between 16:00 and 20:00).
        assert_eq!(
            classify_session(et_secs(2026, 4, 14, 18, 0), &ny()),
            Session::AfterHours
        );
    }

    #[test]
    fn classify_session_closed_overnight() {
        // Tuesday 22:00 ET — Closed (post-20:00 weekday).
        assert_eq!(
            classify_session(et_secs(2026, 4, 14, 22, 0), &ny()),
            Session::Closed
        );
    }

    #[test]
    fn classify_session_closed_weekend() {
        // Sunday 12:00 ET.
        assert_eq!(
            classify_session(et_secs(2026, 4, 19, 12, 0), &ny()),
            Session::Closed
        );
    }

    #[test]
    fn classify_session_transition_at_open() {
        // Tuesday 09:31 ET — within 2 min of 09:30 boundary.
        assert_eq!(
            classify_session(et_secs(2026, 4, 14, 9, 31), &ny()),
            Session::Transition
        );
    }

    #[test]
    fn classify_session_transition_at_eth_open() {
        // Tuesday 04:00 ET — exactly at boundary.
        assert_eq!(
            classify_session(et_secs(2026, 4, 14, 4, 0), &ny()),
            Session::Transition
        );
    }

    #[test]
    fn classify_session_transition_at_eth_close() {
        // Tuesday 19:59 ET — within 2 min of 20:00 boundary.
        assert_eq!(
            classify_session(et_secs(2026, 4, 14, 19, 59), &ny()),
            Session::Transition
        );
    }

    #[test]
    fn classify_session_just_past_close_is_closed() {
        // Tuesday 20:03 ET — past Transition window of 20:00, into Closed.
        assert_eq!(
            classify_session(et_secs(2026, 4, 14, 20, 3), &ny()),
            Session::Closed
        );
    }

    // ── Calendar-aware classification ──────────────────────────────────

    #[test]
    fn classify_session_holiday_mid_morning() {
        // Memorial Day 2026 (Mon May 25) at 10:30 ET — full-holiday.
        assert_eq!(
            classify_session(et_secs(2026, 5, 25, 10, 30), &ny()),
            Session::Holiday
        );
    }

    #[test]
    fn classify_session_july_4_2026_observed_friday_is_holiday() {
        // Jul 4 2026 falls Sat → observed Friday Jul 3.
        assert_eq!(
            classify_session(et_secs(2026, 7, 3, 12, 0), &ny()),
            Session::Holiday
        );
    }

    #[test]
    fn classify_session_half_day_post_17_is_closed() {
        // Day after Thanksgiving 2026 at 18:00 ET — half-day closes at 17:00.
        assert_eq!(
            classify_session(et_secs(2026, 11, 27, 18, 0), &ny()),
            Session::Closed
        );
    }

    #[test]
    fn classify_session_half_day_transition_at_17() {
        // Day after Thanksgiving 2026 at 17:00 ET — within Transition window.
        assert_eq!(
            classify_session(et_secs(2026, 11, 27, 16, 59), &ny()),
            Session::Transition
        );
    }

    // ── Half-day RTH-close narrowing ────────────────────────
    // On an NYSE early-close day the regular session ends at 13:00, so the
    // Open→AfterHours boundary moves from 16:00 to 13:00. 2025-11-28 is the
    // day-after-Thanksgiving half-day (EST); Thanksgiving 2025 was Nov 27.

    #[test]
    fn classify_session_half_day_after_rth_close_is_after_hours() {
        // 13:30 ET — 30 min past the half-day RTH close.
        assert_eq!(
            classify_session(et_secs(2025, 11, 28, 13, 30), &ny()),
            Session::AfterHours
        );
    }

    #[test]
    fn classify_session_half_day_mid_rth_is_open() {
        // 11:00 ET — solidly inside the 09:30–13:00 regular window, clear of
        // every ±120 s boundary sliver.
        assert_eq!(
            classify_session(et_secs(2025, 11, 28, 11, 0), &ny()),
            Session::Open
        );
    }

    #[test]
    fn classify_session_half_day_transition_centers_on_1300() {
        // 12:59 ET — within the ±120 s window of the half-day 13:00 RTH-close boundary.
        assert_eq!(
            classify_session(et_secs(2025, 11, 28, 12, 59), &ny()),
            Session::Transition
        );
    }

    #[test]
    fn classify_session_half_day_after_eth_close_is_closed() {
        // 18:00 ET — past the 17:00 half-day ETH close (and its transition
        // window). Confirms the ETH-close leg still holds.
        assert_eq!(
            classify_session(et_secs(2025, 11, 28, 18, 0), &ny()),
            Session::Closed
        );
    }

    #[test]
    fn classify_session_full_day_1330_is_open_unchanged() {
        // Contrast: 13:30 ET on an ordinary full session (Wed 2025-11-26, the
        // day before Thanksgiving) stays `Open` — the RTH close is still 16:00
        // there. Confirms the narrowing applies ONLY early-close days.
        assert_eq!(
            classify_session(et_secs(2025, 11, 26, 13, 30), &ny()),
            Session::Open
        );
    }
}
