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
    fn unmet_and_idle_yields_need_sized_count() {
        // floor 11, loaded 3, 192 bars/session (5m) → (11-3)*192 = 1536.
        assert_eq!(history_floor_action(3, Some(11), 192), Some(1536));
    }

    #[test]
    fn floor_met_yields_none() {
        assert_eq!(history_floor_action(11, Some(11), 192), None);
        assert_eq!(history_floor_action(20, Some(11), 192), None);
    }

    #[test]
    fn no_floor_yields_none() {
        assert_eq!(history_floor_action(3, None, 192), None);
    }

    #[test]
    fn missing_one_session_multiplies_correctly() {
        assert_eq!(history_floor_action(10, Some(11), 960), Some(960));
    }

    #[test]
    fn distinct_et_sessions_counts_shifted_calendar_days_not_bars() {
        // Three bars on shifted-day -1, two on shifted-day 0 (86_400s later)
        // → 2 distinct shifted days, not 5 (the bar count). Same distinct
        // count as the plain-UTC proxy would give for these particular
        // timestamps — the -5h shift only changes classification for bars
        // that straddle the shifted boundary differently (see the EST-
        // winter-evening fixture below for that case).
        let times = [0, 60, 120, 86_400, 86_460];
        assert_eq!(distinct_et_sessions(&times), 2);
    }

    #[test]
    fn distinct_et_sessions_handles_empty_and_unsorted_input() {
        assert_eq!(distinct_et_sessions(&[]), 0);
        // Unsorted + duplicate timestamps still dedupe correctly.
        let times = [172_800, 0, 60, 172_800, 86_400];
        assert_eq!(distinct_et_sessions(&times), 3);
    }

    #[test]
    fn distinct_et_sessions_handles_negative_timestamps() {
        // Pre-1970 timestamps (not realistic for this app, but div_euclid must
        // not panic or misclassify around the epoch boundary). Shifted by
        // -5h before div_euclid: -1 → shifted-day -1; -86_400 → shifted-day
        // -2; -86_401 → shifted-day -2 — same distinct count (2) as the
        // unshifted proxy for this fixture.
        let times = [-1, -86_400, -86_401];
        assert_eq!(distinct_et_sessions(&times), 2);
    }

    #[test]
    fn distinct_et_sessions_est_winter_evening_single_session_not_double_counted() {
        // EST (America/New_York, UTC-5, no DST) winter
        // evening bars that straddle UTC midnight but stay within ONE ET
        // trading session (04:00-20:00 ET). Concrete date: 2025-12-15 (EST).
        //   t0 = 2025-12-15T23:00:00Z = 18:00 ET Dec 15
        //   t1 = 2025-12-16T00:00:00Z = 19:00 ET Dec 15 (crosses UTC midnight)
        //   t2 = 2025-12-16T00:30:00Z = 19:30 ET Dec 15 (still pre-20:00 close)
        // All three bars belong to the SAME ET session (Dec 15). A
        // plain-UTC-calendar-date proxy would put t0 on UTC date 2025-12-15
        // and t1/t2 on UTC date 2025-12-16 — reporting 2 distinct "sessions"
        // for one real session (the exact over-count the module doc warns
        // about: `sessions_loaded` reads met early, `history_floor_action`
        // returns `None`, and no retrigger exists to correct a request that
        // was never sent, since a `None` dispatch never retriggers). The
        // ET-shifted proxy must report 1.
        let t0 = 1_765_839_600_i64; // 2025-12-15T23:00:00Z
        let t1 = t0 + 3_600; // 2025-12-16T00:00:00Z
        let t2 = t0 + 5_400; // 2025-12-16T00:30:00Z
        let times = [t0, t1, t2];
        assert_eq!(distinct_et_sessions(&times), 1);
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
