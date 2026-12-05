// stadium/src/auction.rs
//! Pure, TOTAL MOC/MOO auction-instant assignment. Given an auction side
//! and the SUBMIT instant (the venue clock's `now()` at `place_order` — NEVER
//! the intent's `ref_price_asof`, memo Correction 1: keying off a caller-
//! supplied timestamp would hand the caller a time lever and let the sim fill
//! today's close while a live venue rejects), returns the UTC instant of the
//! auction the order joins, or `Refused` when the submit lands in the post-
//! cutoff / pre-reopen dead window.
//!
//! The cutoff and queue-reopen constants (venue-documented) are
//! `taji_brokerage::calendar`'s, shared by SimBroker's auction path. The cutoffs are DERIVED from the calendar's session open/close instants
//! (never a hardcoded 15:50 / 09:28), so a half-day (13:00 close -> 12:50
//! cutoff) and every DST shift fall out for free. **These windows are asserted
//! from the venue's docs, not yet from wire evidence** — the
//! live spike must verify the reject windows and the 19:00 queue-reopen against
//! the real paper endpoint before the real adapter is trusted.

use jiff::ToSpan;

use taji_brokerage::calendar::{
    AUCTION_QUEUE_REOPEN_HOUR, MOC_CUTOFF_BEFORE_CLOSE_MIN, MOO_CUTOFF_BEFORE_OPEN_MIN,
    et_wall_instant, is_session_day, session_end_utc, session_open_utc,
};

/// Calendar days to scan forward for the next session before giving up. A long
/// holiday weekend + the 4-day 9/11 closure fit comfortably inside this bound;
/// exhausting it is a can't-happen that returns a diagnostic `Refused` (keeps
/// the function total rather than panicking).
const MAX_SESSION_LOOKAHEAD_DAYS: u32 = 16;

/// Which end-of-day / start-of-day auction an order routes to.
pub enum AuctionSide {
    /// `Moc` — the closing cross (`cls`).
    Close,
    /// `Moo` — the opening cross (`opg`).
    Open,
}

/// The result of assigning a submit instant to an auction.
#[derive(Debug, Clone, PartialEq)]
pub enum AuctionAssignment {
    /// The order joins the auction that crosses at this UTC instant.
    At(jiff::Timestamp),
    /// The submit missed the cutoff and the queue has not yet reopened —
    /// fail-closed, exactly as the live venue rejects (`reason` is diagnostic).
    Refused { reason: String },
}

/// The America/New_York calendar date of a UTC instant (the "trading date" a
/// submit belongs to for cutoff/reopen reasoning).
pub fn et_date(instant: jiff::Timestamp) -> jiff::civil::Date {
    let tz = jiff::tz::TimeZone::get("America/New_York").expect("tzdb has America/New_York");
    instant.to_zoned_datetime(tz).date()
}

/// The UTC instant of `side`'s auction on `date` (None on a non-session day).
fn auction_instant(side: &AuctionSide, date: jiff::civil::Date) -> Option<jiff::Timestamp> {
    match side {
        AuctionSide::Close => session_end_utc(date),
        AuctionSide::Open => session_open_utc(date),
    }
}

/// The submit cutoff for `side`'s auction on `date` — DERIVED from the session
/// open/close, so a half-day's earlier close yields a 12:50 cutoff for free.
fn cutoff_instant(side: &AuctionSide, date: jiff::civil::Date) -> Option<jiff::Timestamp> {
    match side {
        AuctionSide::Close => session_end_utc(date)?
            .checked_sub(MOC_CUTOFF_BEFORE_CLOSE_MIN.minutes())
            .ok(),
        AuctionSide::Open => session_open_utc(date)?
            .checked_sub(MOO_CUTOFF_BEFORE_OPEN_MIN.minutes())
            .ok(),
    }
}

/// Assign a submit instant to the auction it joins, or `Refused`.
///
/// Rules (venue-documented): a submit on a session day in
/// `[cutoff, 19:00 ET)` is `Refused` (cutoff missed, queue not yet reopened —
/// fail-closed at the EXACT cutoff, inclusive lower bound). Otherwise the order
/// joins the earliest session whose cutoff is still strictly ahead of `submit`
/// (pre-cutoff -> today; at/after 19:00 ET, or a non-session day -> the next
/// session).
pub fn assign_auction(side: AuctionSide, submit: jiff::Timestamp) -> AuctionAssignment {
    let d0 = et_date(submit);

    // Refuse ONLY in the post-cutoff / pre-reopen dead window on a SESSION day.
    // Inclusive lower bound (`submit >= cutoff`) is the fail-closed choice: a
    // submit AT the cutoff instant is already too late, so a late `cls` can
    // never silently fill (the sim-vs-live divergence hazard the venue clock
    // guards against).
    if is_session_day(d0)
        && let Some(cutoff) = cutoff_instant(&side, d0)
        && let Some(reopen) = et_wall_instant(d0, AUCTION_QUEUE_REOPEN_HOUR, 0)
        && submit >= cutoff
        && submit < reopen
    {
        return AuctionAssignment::Refused {
            reason: format!(
                "submit {submit} is in the post-cutoff/pre-reopen dead window [{cutoff}, {reopen}) for {d0}"
            ),
        };
    }

    // Join the earliest session whose cutoff is still ahead of the submit.
    let mut d = d0;
    for _ in 0..MAX_SESSION_LOOKAHEAD_DAYS {
        if is_session_day(d)
            && let Some(cutoff) = cutoff_instant(&side, d)
            && cutoff > submit
            && let Some(at) = auction_instant(&side, d)
        {
            return AuctionAssignment::At(at);
        }
        d = match d.tomorrow() {
            Ok(next) => next,
            Err(_) => break,
        };
    }
    AuctionAssignment::Refused {
        reason: format!(
            "no session auction found within {MAX_SESSION_LOOKAHEAD_DAYS} days of {submit}"
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ts(s: &str) -> jiff::Timestamp {
        s.parse().expect("valid RFC3339")
    }

    // ── MOC (Close) ─────────────────────────────────────────────────────────

    // 2026-07-06 is a Monday FullSession (EDT, UTC-4): open 09:30 ET = 13:30Z,
    // close 16:00 ET = 20:00Z, cls cutoff 15:50 ET = 19:50Z, reopen 19:00 ET =
    // 23:00Z.
    #[test]
    fn moc_pre_cutoff_joins_todays_close() {
        // 15:48 ET = 19:48Z, before the 15:50 cutoff -> today's 20:00Z close.
        assert_eq!(
            assign_auction(AuctionSide::Close, ts("2026-07-06T19:48:00Z")),
            AuctionAssignment::At(ts("2026-07-06T20:00:00Z"))
        );
    }

    #[test]
    fn moc_at_exact_cutoff_is_refused_fail_closed() {
        // 15:50:00 ET = 19:50:00Z, the exact cutoff -> Refused (inclusive lower).
        assert!(matches!(
            assign_auction(AuctionSide::Close, ts("2026-07-06T19:50:00Z")),
            AuctionAssignment::Refused { .. }
        ));
        // One second before the cutoff still joins today's close.
        assert_eq!(
            assign_auction(AuctionSide::Close, ts("2026-07-06T19:49:59Z")),
            AuctionAssignment::At(ts("2026-07-06T20:00:00Z"))
        );
    }

    #[test]
    fn moc_in_dead_window_is_refused() {
        // 15:51 ET = 19:51Z, in [19:50Z, 23:00Z) -> Refused.
        assert!(matches!(
            assign_auction(AuctionSide::Close, ts("2026-07-06T19:51:00Z")),
            AuctionAssignment::Refused { .. }
        ));
    }

    #[test]
    fn moc_after_1900_joins_next_session_close() {
        // 19:01 ET = 23:01Z, at/after the 23:00Z reopen -> next session (Tue
        // 2026-07-07) close = 20:00Z on the 7th.
        assert_eq!(
            assign_auction(AuctionSide::Close, ts("2026-07-06T23:01:00Z")),
            AuctionAssignment::At(ts("2026-07-07T20:00:00Z"))
        );
    }

    #[test]
    fn moc_1859_vs_1900_boundary() {
        // 18:59:59 ET = 22:59:59Z, still in the dead window -> Refused.
        assert!(matches!(
            assign_auction(AuctionSide::Close, ts("2026-07-06T22:59:59Z")),
            AuctionAssignment::Refused { .. }
        ));
        // 19:00:00 ET = 23:00:00Z, queue reopened -> next session close.
        assert_eq!(
            assign_auction(AuctionSide::Close, ts("2026-07-06T23:00:00Z")),
            AuctionAssignment::At(ts("2026-07-07T20:00:00Z"))
        );
    }

    // ── MOO (Open) ──────────────────────────────────────────────────────────

    #[test]
    fn moo_same_day_before_cutoff() {
        // 08:00 ET = 12:00Z, before the 09:28 cutoff -> same-day 09:30 open =
        // 13:30Z.
        assert_eq!(
            assign_auction(AuctionSide::Open, ts("2026-07-06T12:00:00Z")),
            AuctionAssignment::At(ts("2026-07-06T13:30:00Z"))
        );
    }

    #[test]
    fn moo_at_exact_cutoff_is_refused() {
        // 09:28:00 ET = 13:28:00Z, exact cutoff -> Refused.
        assert!(matches!(
            assign_auction(AuctionSide::Open, ts("2026-07-06T13:28:00Z")),
            AuctionAssignment::Refused { .. }
        ));
        // 09:29 ET = 13:29Z, in the dead window -> Refused.
        assert!(matches!(
            assign_auction(AuctionSide::Open, ts("2026-07-06T13:29:00Z")),
            AuctionAssignment::Refused { .. }
        ));
    }

    #[test]
    fn moo_after_1900_joins_next_session_open() {
        // 20:00 ET on the 6th = 2026-07-07T00:00:00Z, at/after 23:00Z reopen ->
        // next session (Tue 2026-07-07) open = 13:30Z on the 7th.
        assert_eq!(
            assign_auction(AuctionSide::Open, ts("2026-07-07T00:00:00Z")),
            AuctionAssignment::At(ts("2026-07-07T13:30:00Z"))
        );
    }

    // ── Half-day (12:50 cls cutoff, DERIVED not hardcoded) ──────────────────

    #[test]
    fn moc_half_day_cutoff_is_1250() {
        // 2026-11-27 is the day after Thanksgiving (EarlyClose, EST UTC-5):
        // close 13:00 ET = 18:00Z, cls cutoff 12:50 ET = 17:50Z.
        // 12:49 ET = 17:49Z, before the 12:50 cutoff -> today's 18:00Z close.
        assert_eq!(
            assign_auction(AuctionSide::Close, ts("2026-11-27T17:49:00Z")),
            AuctionAssignment::At(ts("2026-11-27T18:00:00Z"))
        );
        // 12:51 ET = 17:51Z, past the 12:50 cutoff -> Refused (the earlier
        // half-day close moved the cutoff, purely from the calendar).
        assert!(matches!(
            assign_auction(AuctionSide::Close, ts("2026-11-27T17:51:00Z")),
            AuctionAssignment::Refused { .. }
        ));
    }

    // ── Weekend + non-session submits ───────────────────────────────────────

    #[test]
    fn weekend_submit_joins_next_trading_day() {
        // Sat 2026-07-11 -> next trading day Mon 2026-07-13 (2026-07-13 is a
        // FullSession). cls -> 20:00Z close on the 13th.
        assert_eq!(
            assign_auction(AuctionSide::Close, ts("2026-07-11T18:00:00Z")),
            AuctionAssignment::At(ts("2026-07-13T20:00:00Z"))
        );
        // opg -> 13:30Z open on the 13th.
        assert_eq!(
            assign_auction(AuctionSide::Open, ts("2026-07-11T18:00:00Z")),
            AuctionAssignment::At(ts("2026-07-13T13:30:00Z"))
        );
    }

    // ── DST awareness (the auction instant tracks the ET offset) ────────────

    #[test]
    fn dst_offset_differs_across_the_year() {
        // Winter (EST, UTC-5): 2026-01-05 Mon, 16:00 ET = 21:00Z.
        assert_eq!(
            assign_auction(AuctionSide::Close, ts("2026-01-05T14:00:00Z")),
            AuctionAssignment::At(ts("2026-01-05T21:00:00Z"))
        );
        // Summer (EDT, UTC-4): 2026-07-06 Mon, 16:00 ET = 20:00Z.
        assert_eq!(
            assign_auction(AuctionSide::Close, ts("2026-07-06T13:00:00Z")),
            AuctionAssignment::At(ts("2026-07-06T20:00:00Z"))
        );
    }

    #[test]
    fn dst_transition_week_close_is_correct() {
        // Mon 2026-03-09, the session after spring-forward (Sun 2026-03-08):
        // EDT (UTC-4), 16:00 ET = 20:00Z. A pre-cutoff submit joins that close.
        assert_eq!(
            assign_auction(AuctionSide::Close, ts("2026-03-09T13:00:00Z")),
            AuctionAssignment::At(ts("2026-03-09T20:00:00Z"))
        );
        // Mon 2026-11-02, the session after fall-back (Sun 2026-11-01): EST
        // (UTC-5), 16:00 ET = 21:00Z.
        assert_eq!(
            assign_auction(AuctionSide::Close, ts("2026-11-02T14:00:00Z")),
            AuctionAssignment::At(ts("2026-11-02T21:00:00Z"))
        );
    }
}
