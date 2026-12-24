//! Bind-time history-floor decision: does a pane's bound indicator population
//! need MORE historical bars than the cold-load tail already carries?
//!
//! A 1m chart cold-loads a viewport and three more behind it — nowhere near enough to see N
//! prior trading sessions. The scroll-back (`older_wanted` in `kernel.rs`) waits for a pan, so a
//! ~10k-bar RVOL floor (11 sessions on 1m) would never produce unasked. This module
//! sizes a **need-sized** `LoadDeepHistory` request from the unmet floor, which the
//! kernel's turn sends through the scroll-back's own single-flight trigger
//! (`floor_wanted` in `kernel.rs`).
//!
//! **Session counting (documented choice):** `sessions_loaded` is
//! the cheap proxy — distinct ET-SHIFTED calendar dates among the pane's
//! loaded bar timestamps ([`distinct_et_sessions`]) — NOT the exchange-local
//! trading-day count the session resolver computes (that needs a
//! `SessionSpec` + O(days) boundary walk this pure fn deliberately avoids;
//! this orchestrator only decides HOW MANY MORE BARS to fetch).
//!
//! The proxy shifts every UTC timestamp back by a fixed 5 h (America/New_York
//! standard-time offset) before taking the calendar date, which maps the
//! entire ETH window (04:00-20:00 exchange-local) onto ONE shifted date
//! year-round: EDT (UTC-4) sessions run 08:00 UTC -> 24:00 UTC (same UTC
//! calendar day), which the -5h shift maps to 03:00 -> 19:00 (still one
//! shifted day); EST (UTC-5) sessions run 09:00 UTC -> 01:00 UTC next day
//! (crossing UTC midnight), which the -5h shift maps to 04:00 -> 20:00 (also
//! one shifted day). A plain UTC-calendar-date proxy gets EST sessions wrong
//! by exactly this midnight crossing — it would count 2 dates for a single
//! EST session's bars, OVER-counting `sessions_loaded` and making the floor
//! read as met prematurely. That is an UNDER-fetch risk no later turn can
//! self-correct: `history_floor_action` returns `None` once
//! `sessions_loaded >= floor`, so a floor that reads met early never
//! dispatches a `LoadDeepHistory` at all.
//!
//! This ET-shifted proxy is still an approximation for non-ET venues (a
//! future non-US-equities exchange would need its own offset). A
//! misclassification here degrades to at most one extra or one missed
//! advisory `LoadDeepHistory` round trip.

use taji_types::Timeframe;

/// Estimated bars per trading session (ETH: 04:00-20:00 = 16h) for the
/// intraday timeframes the history floors target. Daily+ timeframes have
/// no meaningful floor (a daily bar IS a session) — callers gate on
/// [`Timeframe::is_intraday`] before consulting this table, so it only needs
/// to answer for the six intraday variants. `Multi` intraday variants (an
/// exotic timeframe no floor targets) fall back to the coarsest
/// named estimate via integer bar-duration ratio, kept honest rather than
/// panicking or silently returning a wrong round number.
#[must_use]
pub fn estimated_bars_per_session(tf: Timeframe) -> u32 {
    match tf {
        Timeframe::OneMinute => 960,
        Timeframe::FiveMinute => 192,
        Timeframe::FifteenMinute => 64,
        Timeframe::ThirtyMinute => 32,
        Timeframe::OneHour => 16,
        Timeframe::FourHour => 4,
        // Daily+ and any other variant: no session-floor consumer targets
        // these paths (callers gate on `is_intraday`); derive a coarse
        // estimate from the ETH window (16h = 57_600s) rather than a bare
        // guess, so a future intraday `Multi` variant degrades gracefully.
        _ => {
            let secs = tf.seconds().max(1);
            u32::try_from((16 * 3600) / secs).unwrap_or(1).max(1)
        }
    }
}

/// The history-floor decision. Pure — no `App` state, no I/O.
///
/// Returns `Some(need_sized_bar_count)` — the number of ADDITIONAL bars to
/// request via the existing `LoadDeepHistory` command — only when
/// `max_floor` is `Some` (at least one bound indicator declares a floor) and
/// `sessions_loaded < floor` (the floor is genuinely unmet). Whether an ask is
/// in flight or the history has ended is the caller's gate, shared with the
/// scroll-back.
///
/// The returned count is `(floor - loaded) * bars_per_session`; the caller
/// raises it to its prefetch chunk.
#[must_use]
pub fn history_floor_action(
    sessions_loaded: u32,
    max_floor: Option<u32>,
    estimated_bars_per_session: u32,
) -> Option<u32> {
    let floor = max_floor?;
    if sessions_loaded >= floor {
        return None;
    }
    let missing_sessions = floor - sessions_loaded;
    Some(missing_sessions.saturating_mul(estimated_bars_per_session.max(1)))
}

/// `sessions_loaded` cheap proxy (documented choice, module doc):
/// the count of DISTINCT ET-SHIFTED calendar dates among `bar_times_utc_secs`
/// — each timestamp is shifted back by a fixed 5 h (America/New_York
/// standard-time / winter offset) before taking the UTC calendar date, which
/// maps the whole ETH session window (04:00-20:00 exchange-local, in EDT
/// *or* EST) onto one shifted date year-round (see module doc for the
/// EDT/EST worked cases). This is an ET-venue approximation — it does not
/// consult an exchange calendar or convert to a real zoned time, it only
/// corrects the single-session midnight-UTC-crossing miscount a plain UTC-
/// date proxy would make for the NY venue. Pure and O(n log n) (sort +
/// dedup). Empty input yields 0. Duplicate/unsorted input is handled
/// (callers pass raw bar-time slices, not pre-deduped).
#[must_use]
pub fn distinct_et_sessions(bar_times_utc_secs: &[i64]) -> u32 {
    const SECS_PER_DAY: i64 = 86_400;
    const ET_SHIFT_SECS: i64 = 5 * 3_600;
    let mut days: Vec<i64> = bar_times_utc_secs
        .iter()
        .map(|&t| (t - ET_SHIFT_SECS).div_euclid(SECS_PER_DAY))
        .collect();
    days.sort_unstable();
    days.dedup();
    u32::try_from(days.len()).unwrap_or(u32::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_floor_asks_for_its_missing_sessions_bars_and_nothing_once_met() {
        for (case, loaded, floor, per_session, want) in [
            ("8 of 11 sessions missing", 3, Some(11), 192, Some(1536)),
            ("one session missing", 10, Some(11), 960, Some(960)),
            ("met", 11, Some(11), 192, None),
            ("passed", 20, Some(11), 192, None),
            ("no floor", 3, None, 192, None),
        ] {
            assert_eq!(
                history_floor_action(loaded, floor, per_session),
                want,
                "{case}"
            );
        }
    }

    #[test]
    fn sessions_are_counted_by_et_shifted_day_not_by_bar_or_utc_date() {
        // An EST evening across UTC midnight, inside the one session of
        // 2025-12-15 (04:00-20:00 ET). Counted by UTC date it reads as two, so
        // a floor would read met early and never ask.
        let t0 = 1_765_839_600_i64; // 2025-12-15T23:00:00Z, 18:00 ET
        for (case, times, want) in [
            ("two days of bars", vec![0, 60, 120, 86_400, 86_460], 2),
            ("no bars", vec![], 0),
            (
                "unsorted, with a duplicate",
                vec![172_800, 0, 60, 172_800, 86_400],
                3,
            ),
            ("before 1970", vec![-1, -86_400, -86_401], 2),
            ("one winter evening", vec![t0, t0 + 3_600, t0 + 5_400], 1),
        ] {
            assert_eq!(distinct_et_sessions(&times), want, "{case}");
        }
    }

    #[test]
    fn estimated_bars_per_session_matches_the_documented_table() {
        assert_eq!(estimated_bars_per_session(Timeframe::OneMinute), 960);
        assert_eq!(estimated_bars_per_session(Timeframe::FiveMinute), 192);
        assert_eq!(estimated_bars_per_session(Timeframe::FifteenMinute), 64);
        assert_eq!(estimated_bars_per_session(Timeframe::ThirtyMinute), 32);
        assert_eq!(estimated_bars_per_session(Timeframe::OneHour), 16);
        assert_eq!(estimated_bars_per_session(Timeframe::FourHour), 4);
    }
}
