//! When a seat's named alert fires: `(AlertFire, date) -> instant`.
//!
//! Pure. Every instant is derived from [`crate::calendar::SessionCalendar`] and
//! [`crate::calendar::et_wall_instant`], the same primitives the order path uses,
//! so half-day awareness falls out structurally rather than being remembered —
//! an early close moves a `BeforeSessionEnd` alert with it because the anchor IS
//! the session's own close.
//!
//! The venue owns WHEN an alert fires; the seat owns what it MEANS. The
//! clock lives in the caller (the runner's minute tick), which is what keeps a
//! simulated run able to pump the same functions from its own clock
//! rather than re-implementing them.

use jiff::ToSpan;

use crate::calendar::{SessionCalendar, et_wall_instant};

/// How far ahead [`next_fire`] will scan for a session day before refusing.
///
/// Bounded rather than unbounded, and the bound is loose on purpose: the longest
/// US market closure in living memory is well inside it, so exhausting this scan
/// means the calendar is wrong (an empty session table, a corrupt tzdb) rather
/// than that the market is shut. A refusal is then the correct answer and an
/// infinite loop would be the wrong one.
const MAX_SESSION_LOOKAHEAD_DAYS: u32 = 16;

/// When an alert fires, on session days only.
///
/// Four forms, and none reduces to another: an entry anchored to the CLOSE moves
/// on a half day, structurally; one anchored to a wall-clock ET time does not;
/// and a sweep that must re-fire while terminals are still arriving needs a
/// RECURRING one. A single "offset from open" form would silently mis-fire the
/// first two on every early close.
///
/// Not a free-form cron: a schedule the venue cannot reason about is a schedule
/// it cannot half-day-adjust.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields, tag = "kind", rename_all = "snake_case")]
pub enum AlertFire {
    /// `session_end - minutes`, on a session day. Half-day aware by
    /// construction: the anchor is the session's own close, so a 13:00 early
    /// close moves the fire with it. Negative `minutes` is AFTER the close.
    BeforeSessionEnd {
        /// Minutes before the session's close; negative is after it.
        minutes: i64,
    },
    /// Every `every_minutes`, from `session_end - minutes` until
    /// `session_end - until_before_session_end`, on a session day.
    ///
    /// [`Self::BeforeSessionEnd`]'s anchor with [`Self::EtWallRepeating`]'s
    /// cadence. Both offsets carry [`Self::BeforeSessionEnd`]'s sign convention,
    /// so `minutes = -1, until_before_session_end = -30` is close+1m through
    /// close+30m.
    BeforeSessionEndRepeating {
        /// Minutes before the session's close the first fire lands; negative is after it.
        minutes: i64,
        /// Minutes between fires, above 0.
        every_minutes: i64,
        /// Minutes before the session's close the last fire is at or before; negative is after it.
        until_before_session_end: i64,
    },
    /// A wall-clock ET time on a session day. Fixed against the clock, NOT
    /// against the close — use it only where that is what the seat means.
    EtWall {
        /// The ET wall-clock hour, 0 to 23.
        hour: i8,
        /// The ET wall-clock minute, 0 to 59.
        minute: i8,
    },
    /// Every `every_minutes`, from a wall-clock ET time until a close-anchored
    /// end.
    ///
    /// The two ends are anchored differently on purpose: the window opens when
    /// the seat acts, at a wall time, and ends where the position does —
    /// on a half day a wall-clock end would run three hours past a book that
    /// settled at 13:00. A window that is empty on a given date (an early close
    /// before `hour:minute`) simply has no fire that day, which is the same
    /// answer [`fire_instant`] gives for a non-session day.
    EtWallRepeating {
        /// The ET wall-clock hour of the first fire, 0 to 23.
        hour: i8,
        /// The ET wall-clock minute of the first fire, 0 to 59.
        minute: i8,
        /// Minutes between fires, above 0.
        every_minutes: i64,
        /// Minutes before the session's close the last fire is at or before; negative is after it.
        until_before_session_end: i64,
    },
}

/// One named instant a seat or a desk asked to be woken at.
///
/// The NAME is the asker's routing key, it comes back on the wake; the FIRE is
/// the schedule, resolved on `calendar`. The asker declares both because only
/// it knows what the instant MEANS, and only the calendar knows when an early
/// close moves it.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AlertDecl {
    pub name: String,
    pub fire: AlertFire,
    #[serde(default = "us_equities")]
    pub calendar: SessionCalendar,
}

fn us_equities() -> SessionCalendar {
    SessionCalendar::UsEquities
}

/// Which of `decls` are due at `now`: the first occurrence of each STRICTLY
/// after `since`, in `(instant, name)` order.
///
/// One occurrence per alert per pass, so a tick that woke late fires the next
/// one rather than every one it slept through, and `since` starting at boot
/// keeps an alert missed while Taji was down out of the queue. An alert whose
/// spec resolves on no session day is silently not due.
#[must_use]
pub fn due(
    decls: &[AlertDecl],
    since: jiff::Timestamp,
    now: jiff::Timestamp,
) -> Vec<(jiff::Timestamp, &str)> {
    let mut fired: Vec<(jiff::Timestamp, &str)> = decls
        .iter()
        .filter_map(|decl| {
            let at = next_fire(since, decl.fire, decl.calendar, &decl.name).ok()?;
            (at <= now).then_some((at, decl.name.as_str()))
        })
        .collect();
    fired.sort();
    fired
}

/// The instant `fire` lands on `date`, or `None` if `date` is not a session day.
///
/// Pure. Reads no clock — the date is supplied.
#[must_use]
pub fn fire_instant(
    fire: AlertFire,
    calendar: SessionCalendar,
    date: jiff::civil::Date,
) -> Option<jiff::Timestamp> {
    // Session days ONLY, and that gate applies to BOTH forms including
    // `EtWall`: a wall-clock alert is still a MARKET alert, and firing an
    // overnight flatten on a Sunday would ask a seat to trade a session that
    // does not exist.
    if !calendar.is_session_day(date) {
        return None;
    }
    match fire {
        // Anchored to the session's OWN close, so an early close moves it.
        // `checked_sub` rather than a bare subtraction: an absurd offset is a
        // config error, and it reads here as "no instant on this date" rather
        // than as a panic in a scheduler.
        AlertFire::BeforeSessionEnd { minutes } => calendar
            .session_end_utc(date)?
            .checked_sub(minutes.minutes())
            .ok(),
        // `et_wall_instant` resolves the ET civil time against
        // America/New_York, taking the EARLIER side of a DST-ambiguous hour.
        AlertFire::EtWall { hour, minute } => et_wall_instant(date, hour, minute),
        // The FIRST fire of the window; [`next_fire_on`] walks the rest. `None`
        // when the window is empty — an early close before the start time —
        // which reads identically to a non-session day.
        AlertFire::EtWallRepeating { hour, minute, .. } => {
            let start = et_wall_instant(date, hour, minute)?;
            let end = repeating_window_end(fire, calendar, date)?;
            (start <= end).then_some(start)
        }
        // The same first-fire answer with a CLOSE-anchored start, so a half day
        // carries the whole window with it rather than only its end.
        AlertFire::BeforeSessionEndRepeating { minutes, .. } => {
            let start = calendar
                .session_end_utc(date)?
                .checked_sub(minutes.minutes())
                .ok()?;
            let end = repeating_window_end(fire, calendar, date)?;
            (start <= end).then_some(start)
        }
    }
}

/// The close-anchored end of a repeating window on `date`, for either recurring
/// form.
fn repeating_window_end(
    fire: AlertFire,
    calendar: SessionCalendar,
    date: jiff::civil::Date,
) -> Option<jiff::Timestamp> {
    let until = match fire {
        AlertFire::EtWallRepeating {
            until_before_session_end,
            ..
        }
        | AlertFire::BeforeSessionEndRepeating {
            until_before_session_end,
            ..
        } => until_before_session_end,
        AlertFire::BeforeSessionEnd { .. } | AlertFire::EtWall { .. } => return None,
    };
    calendar
        .session_end_utc(date)?
        .checked_sub(until.minutes())
        .ok()
}

/// The first instant `fire` lands on `date` STRICTLY AFTER `now`, or `None`.
///
/// Split out from [`next_fire`] because for a recurring arm "the fire on this
/// date" is not one instant. The two single-instant arms are [`fire_instant`]
/// filtered by `> now`.
fn next_fire_on(
    fire: AlertFire,
    calendar: SessionCalendar,
    date: jiff::civil::Date,
    now: jiff::Timestamp,
) -> Option<jiff::Timestamp> {
    let every_minutes = match fire {
        AlertFire::EtWallRepeating { every_minutes, .. }
        | AlertFire::BeforeSessionEndRepeating { every_minutes, .. } => every_minutes,
        AlertFire::BeforeSessionEnd { .. } | AlertFire::EtWall { .. } => {
            return fire_instant(fire, calendar, date).filter(|i| *i > now);
        }
    };
    let start = fire_instant(fire, calendar, date)?;
    let end = repeating_window_end(fire, calendar, date)?;
    if now < start {
        return Some(start);
    }
    // A non-positive cadence would make this loop forever.
    if every_minutes <= 0 {
        return None;
    }
    // STRICTLY after `now`: a target equal to `now` would re-fire the instant it
    // fired. Computed rather than iterated so a window that opened hours ago
    // costs one division.
    let elapsed = (now.as_second() - start.as_second()).max(0);
    let period = every_minutes * 60;
    let next = start
        .checked_add(((elapsed / period) + 1).saturating_mul(period).seconds())
        .ok()?;
    (next <= end).then_some(next)
}

/// The first instant `fire` lands on STRICTLY AFTER `now`, scanning forward over
/// session days.
///
/// Strictly after, never at-or-after, and that is load-bearing: the caller
/// recomputes the next target from the clock immediately after firing, so an
/// at-or-after boundary would re-fire the instant it just fired, forever, inside
/// one wall-clock second.
///
/// # Errors
/// No session day inside [`MAX_SESSION_LOOKAHEAD_DAYS`] carries a fire after
/// `now`. `label` names the alert in the refusal.
pub fn next_fire(
    now: jiff::Timestamp,
    fire: AlertFire,
    calendar: SessionCalendar,
    label: &str,
) -> Result<jiff::Timestamp, String> {
    let mut date = now.to_zoned_datetime(ny_tz()).date();
    for _ in 0..MAX_SESSION_LOOKAHEAD_DAYS {
        if let Some(instant) = next_fire_on(fire, calendar, date, now) {
            return Ok(instant);
        }
        date = date
            .tomorrow()
            .map_err(|e| format!("alert {label:?}: date overflow past {date}: {e}"))?;
    }
    // TWO causes, and naming only the second sends a reader to the tzdb for a
    // typo. The FIRST is far likelier and is the one that can be fixed: a `fire`
    // that resolves on no date at all — an `EtWall` hour outside 0-23 or minute
    // outside 0-59 (`et_wall_instant` returns None for both), or a
    // `BeforeSessionEnd` offset large enough to underflow the session's own
    // close. Both read downstream as "no instant on this date", which after 16
    // dates is indistinguishable from a calendar that answered nothing.
    Err(format!(
        "alert {label:?} ({fire:?}): no session day with a fire after {now} within \
         {MAX_SESSION_LOOKAHEAD_DAYS} days. Check the fire spec FIRST -- an et_wall hour outside \
         0-23 or minute outside 0-59, or a before_session_end offset longer than the session, \
         lands on no date at all. If the spec is sound, the market is not closed this long, so \
         read it as a calendar the venue cannot see (empty session table, bad tzdb), not a holiday"
    ))
}

/// The ET zone every session boundary is expressed in.
///
/// `expect` rather than a fallible return: a build whose tzdb has no
/// `America/New_York` cannot compute a single market instant correctly, so
/// continuing past it would mean scheduling against silently wrong times.
fn ny_tz() -> jiff::tz::TimeZone {
    jiff::tz::TimeZone::get("America/New_York").expect("tzdb has America/New_York")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 2026-08-03 is a Monday, a full session. 2026-08-08 is a Saturday.
    const MONDAY: jiff::civil::Date = jiff::civil::date(2026, 8, 3);
    const SATURDAY: jiff::civil::Date = jiff::civil::date(2026, 8, 8);

    /// NYSE-bound spellings of the two primitives: these tests are about the
    /// SCHEDULER (anchoring, the strict forward scan), not about which calendar
    /// it uses. The calendar's own behaviour is asserted in `calendar`'s tests.
    fn fire_instant_nyse(fire: AlertFire, date: jiff::civil::Date) -> Option<jiff::Timestamp> {
        fire_instant(fire, SessionCalendar::UsEquities, date)
    }

    fn next_fire_nyse(
        now: jiff::Timestamp,
        fire: AlertFire,
        label: &str,
    ) -> Result<jiff::Timestamp, String> {
        next_fire(now, fire, SessionCalendar::UsEquities, label)
    }

    fn session_end_utc(date: jiff::civil::Date) -> Option<jiff::Timestamp> {
        SessionCalendar::UsEquities.session_end_utc(date)
    }

    fn ts(s: &str) -> jiff::Timestamp {
        s.parse().expect("a valid timestamp")
    }

    /// The first date after `MONDAY` whose close is not 16:00 ET, found by its
    /// OBSERVABLE property rather than by matching a calendar classification —
    /// so the assertion is against the close the scheduler will really use.
    fn first_early_close() -> jiff::civil::Date {
        (1..=365)
            .filter_map(|n| {
                let d = MONDAY.checked_add((n as i64).days()).ok()?;
                let close_et = session_end_utc(d)?.to_zoned_datetime(ny_tz()).time();
                (close_et.hour() != 16).then_some(d)
            })
            .next()
            .expect("the calendar has at least one early close in the next year")
    }

    // ── AlertFire::EtWallRepeating ────────────────────────────────────────

    /// 14:45 ET every minute until close+2m.
    fn repeating_tick() -> AlertFire {
        AlertFire::EtWallRepeating {
            hour: 14,
            minute: 45,
            every_minutes: 1,
            until_before_session_end: -2,
        }
    }

    #[test]
    fn a_repeating_fire_walks_its_window_a_period_at_a_time() {
        let first =
            fire_instant_nyse(repeating_tick(), MONDAY).expect("a session day has a first fire");
        assert_eq!(first, ts("2026-08-03T18:45:00Z"), "14:45 ET");

        // Strictly forward, one period per step -- the property `next_fire`'s
        // whole contract rests on, and the one a naive `>=` boundary would
        // break into an infinite re-fire.
        let second = next_fire_nyse(first, repeating_tick(), "tick").expect("a second fire");
        assert_eq!(second, ts("2026-08-03T18:46:00Z"));
        let third = next_fire_nyse(second, repeating_tick(), "tick").expect("a third fire");
        assert_eq!(third, ts("2026-08-03T18:47:00Z"));
    }

    /// The oversleep case, and it must NOT replay the backlog: the caller
    /// re-arms from `now`, so a tick that woke late gets the next occurrence,
    /// never every missed one.
    #[test]
    fn a_late_wake_lands_on_the_next_period_not_the_backlog() {
        let late = ts("2026-08-03T19:30:20Z"); // 15:30:20 ET, mid-window, off-cadence
        let next = next_fire_nyse(late, repeating_tick(), "tick").expect("a fire");
        assert_eq!(next, ts("2026-08-03T19:31:00Z"));
    }

    /// The END is close-anchored, so it moves with the session. A wall-clock end
    /// would run past a half day's close by three hours.
    #[test]
    fn the_window_ends_two_minutes_after_the_close_and_then_jumps_to_the_next_session() {
        let close = session_end_utc(MONDAY).expect("Monday is a session");
        let last_in_window = close + 2.minutes();
        let at =
            next_fire_nyse(last_in_window - 1.minute(), repeating_tick(), "tick").expect("a fire");
        assert_eq!(at, last_in_window);
        // The one after it is TOMORROW's window start, not `close + 3m`.
        let after = next_fire_nyse(last_in_window, repeating_tick(), "tick").expect("a fire");
        assert!(
            after > close,
            "the next fire must leave this session entirely, got {after}"
        );
        assert_eq!(
            after.to_zoned_datetime(ny_tz()).hour(),
            14,
            "it is the next session's 14:45"
        );
        assert_eq!(after.to_zoned_datetime(ny_tz()).minute(), 45);
    }

    /// A window whose start is past its own end has NO fire — the early-close
    /// shape. It must read exactly like a non-session day rather than firing
    /// once at a nonsense instant.
    #[test]
    fn an_empty_window_has_no_fire_at_all() {
        let empty = AlertFire::EtWallRepeating {
            // 15:55 ET start against a 16:02 end is fine; 16:30 is past it.
            hour: 16,
            minute: 30,
            every_minutes: 1,
            until_before_session_end: -2,
        };
        assert_eq!(fire_instant_nyse(empty, MONDAY), None);
        // And a scan finds nothing on ANY session day, so it refuses rather
        // than looping.
        assert!(next_fire_nyse(ts("2026-08-03T12:00:00Z"), empty, "empty").is_err());
    }

    #[test]
    fn a_repeating_fire_does_not_fire_on_a_non_session_day() {
        assert_eq!(fire_instant_nyse(repeating_tick(), SATURDAY), None);
    }

    // ── AlertFire::BeforeSessionEndRepeating ──────────────────────────────

    /// close+1m through close+30m, once a minute. BOTH ends are close-anchored,
    /// which is the only thing that separates it from the arm above.
    fn cls_sweep_tick() -> AlertFire {
        AlertFire::BeforeSessionEndRepeating {
            minutes: -1,
            every_minutes: 1,
            until_before_session_end: -30,
        }
    }

    #[test]
    fn a_close_anchored_repeating_fire_opens_a_minute_after_the_cross_and_walks_to_close_plus_30() {
        let close = session_end_utc(MONDAY).expect("Monday is a session");
        let first = fire_instant_nyse(cls_sweep_tick(), MONDAY).expect("a first fire");
        assert_eq!(first, close + 1.minute());
        let second = next_fire_nyse(first, cls_sweep_tick(), "sweep").expect("a second fire");
        assert_eq!(second, close + 2.minutes());
        // The last occurrence inside the window is close+30m...
        let last = next_fire_nyse(close + 29.minutes(), cls_sweep_tick(), "sweep").expect("a fire");
        assert_eq!(last, close + 30.minutes());
        // ...and the one after it leaves this session entirely.
        let after = next_fire_nyse(last, cls_sweep_tick(), "sweep").expect("a fire");
        assert!(after > close + 30.minutes(), "got {after}");
        assert_ne!(after.to_zoned_datetime(ny_tz()).date(), MONDAY);
    }

    /// BOTH ends move with the close, which is the whole reason this arm exists
    /// rather than an `EtWallRepeating` with a 16:01 start: on a 13:00 half day
    /// the sweep runs 13:01-13:30.
    #[test]
    fn an_early_close_moves_both_ends_of_a_close_anchored_window() {
        let early = first_early_close();
        let close = session_end_utc(early).expect("an early close is still a session");
        assert_eq!(
            fire_instant_nyse(cls_sweep_tick(), early),
            Some(close + 1.minute())
        );
        let last = next_fire_nyse(close + 29.minutes(), cls_sweep_tick(), "sweep").expect("a fire");
        assert_eq!(last, close + 30.minutes());
    }

    #[test]
    fn a_close_anchored_repeating_fire_does_not_fire_on_a_non_session_day() {
        assert_eq!(fire_instant_nyse(cls_sweep_tick(), SATURDAY), None);
    }

    #[test]
    fn a_non_session_day_has_no_fire_in_either_form() {
        assert_eq!(
            fire_instant_nyse(AlertFire::BeforeSessionEnd { minutes: 12 }, SATURDAY),
            None
        );
        // The EtWall form too. A wall-clock alert is still a MARKET alert.
        assert_eq!(
            fire_instant_nyse(
                AlertFire::EtWall {
                    hour: 19,
                    minute: 5
                },
                SATURDAY
            ),
            None
        );
    }

    #[test]
    fn before_session_end_is_anchored_to_the_close() {
        let close = session_end_utc(MONDAY).expect("Monday is a session");
        let fire = fire_instant_nyse(AlertFire::BeforeSessionEnd { minutes: 12 }, MONDAY)
            .expect("a session day has a fire");
        // `Timestamp - Timestamp` yields a `SignedDuration`.
        assert_eq!((close - fire).as_secs(), 12 * 60);
    }

    /// The property that makes this form worth having as its own variant: on a
    /// half day the fire MOVES, because the anchor is the session's own close.
    #[test]
    fn an_early_close_moves_a_before_session_end_fire_with_it() {
        let early = first_early_close();
        let full_fire =
            fire_instant_nyse(AlertFire::BeforeSessionEnd { minutes: 12 }, MONDAY).unwrap();
        let early_fire =
            fire_instant_nyse(AlertFire::BeforeSessionEnd { minutes: 12 }, early).unwrap();

        let full_et = full_fire.to_zoned_datetime(ny_tz()).time();
        let early_et = early_fire.to_zoned_datetime(ny_tz()).time();
        assert_ne!(
            (full_et.hour(), full_et.minute()),
            (early_et.hour(), early_et.minute()),
            "an early close must move the fire; if these match, the anchor has silently become a \
             wall-clock time and every half day fires 3 hours after the close"
        );
        assert_eq!(early_et.hour(), 12, "a 13:00 half day fires 12:48 ET");
        assert_eq!(early_et.minute(), 48);
        let early_close = session_end_utc(early).unwrap();
        assert_eq!((early_close - early_fire).as_secs(), 12 * 60);
    }

    /// STRICTLY after. The caller recomputes from the clock right after firing,
    /// so an at-or-after boundary re-fires the same instant forever inside one
    /// wall-clock second.
    #[test]
    fn next_fire_is_strictly_after_now_even_standing_exactly_on_it() {
        let fire = AlertFire::BeforeSessionEnd { minutes: 12 };
        let on_it = fire_instant_nyse(fire, MONDAY).unwrap();
        let next = next_fire_nyse(on_it, fire, "TEST").expect("must find the following session");
        assert!(
            next > on_it,
            "standing exactly on a fire must yield the NEXT one, got {next}"
        );
    }

    #[test]
    fn next_fire_skips_the_weekend_rather_than_firing_on_it() {
        // Friday evening, after that day's fire has passed.
        let friday_late = ts("2026-08-07T21:00:00Z");
        let next = next_fire_nyse(
            friday_late,
            AlertFire::EtWall {
                hour: 19,
                minute: 5,
            },
            "TEST",
        )
        .expect("must find Monday");
        let weekday = next.to_zoned_datetime(ny_tz()).date().weekday();
        assert!(
            !matches!(
                weekday,
                jiff::civil::Weekday::Saturday | jiff::civil::Weekday::Sunday
            ),
            "a fire landed on {weekday:?}"
        );
    }

    /// Today's fire if it is still ahead — not tomorrow's. A scheduler that
    /// always skipped to the next day would miss every alert on the day the
    /// process booted.
    #[test]
    fn next_fire_returns_todays_instant_when_it_is_still_upcoming() {
        let fire = AlertFire::BeforeSessionEnd { minutes: 12 };
        let todays = fire_instant_nyse(fire, MONDAY).unwrap();
        let an_hour_before = todays - 1.hour();
        assert_eq!(
            next_fire_nyse(an_hour_before, fire, "TEST").unwrap(),
            todays
        );
    }

    /// The wire spelling.
    #[test]
    fn the_serde_spelling_is_kind_tagged_snake_case() {
        let cases = [
            (
                AlertFire::BeforeSessionEnd { minutes: 1 },
                serde_json::json!({"kind": "before_session_end", "minutes": 1}),
            ),
            (
                AlertFire::EtWall {
                    hour: 13,
                    minute: 55,
                },
                serde_json::json!({"kind": "et_wall", "hour": 13, "minute": 55}),
            ),
            (
                AlertFire::BeforeSessionEndRepeating {
                    minutes: -1,
                    every_minutes: 1,
                    until_before_session_end: -30,
                },
                serde_json::json!({
                    "kind": "before_session_end_repeating",
                    "minutes": -1, "every_minutes": 1, "until_before_session_end": -30,
                }),
            ),
            (
                AlertFire::EtWallRepeating {
                    hour: 14,
                    minute: 45,
                    every_minutes: 1,
                    until_before_session_end: -2,
                },
                serde_json::json!({
                    "kind": "et_wall_repeating",
                    "hour": 14, "minute": 45, "every_minutes": 1, "until_before_session_end": -2,
                }),
            ),
        ];
        for (fire, wire) in cases {
            assert_eq!(serde_json::to_value(fire).expect("serializes"), wire);
            assert_eq!(
                serde_json::from_value::<AlertFire>(wire.clone()).expect("decodes"),
                fire
            );
        }
        assert!(
            serde_json::from_value::<AlertFire>(
                serde_json::json!({"kind": "before_session_end", "minutes": 1, "extra": 0})
            )
            .is_err(),
            "an unknown field is a refusal, never a silently dropped schedule"
        );
    }

    /// An alert fires once, on the clock rather than on a bar, and never twice.
    /// `minutes = -2` lands two minutes AFTER the close, which is past the window
    /// any bar arrives in.
    #[test]
    fn an_alert_fires_once_after_the_close_and_never_again() {
        // Tuesday 2026-09-15, a full session: 16:00 ET is 20:00 UTC.
        let close: jiff::Timestamp = "2026-09-15T20:00:00Z".parse().expect("an instant");
        let settle = AlertDecl {
            name: "SETTLE".to_string(),
            calendar: SessionCalendar::UsEquities,
            fire: AlertFire::BeforeSessionEnd { minutes: -2 },
        };
        let alerts = [settle];
        let minute = jiff::SignedDuration::from_mins(1);

        // A tick a minute before it is due fires nothing...
        assert!(
            due(&alerts, close, close + minute).is_empty(),
            "16:01 is before a 16:02 fire"
        );
        // ...the tick that crosses it fires it once, at the instant it was
        // scheduled for and not at the tick's own clock...
        assert_eq!(
            due(&alerts, close + minute, close + 2 * minute),
            vec![(close + 2 * minute, "SETTLE")]
        );
        // ...and no later tick fires it again, all the way past the next session's
        // own fire being scheduled.
        assert!(
            due(&alerts, close + 2 * minute, close + 3 * minute).is_empty(),
            "an alert fires once per occurrence"
        );
    }

    /// Two alerts due in one pass come out in instant order, so the flatten that
    /// precedes a settle is dispatched first.
    #[test]
    fn simultaneous_alerts_drain_in_instant_order() {
        let close: jiff::Timestamp = "2026-09-15T20:00:00Z".parse().expect("an instant");
        let alerts = [
            AlertDecl {
                name: "SETTLE".to_string(),
                calendar: SessionCalendar::UsEquities,
                fire: AlertFire::BeforeSessionEnd { minutes: -2 },
            },
            AlertDecl {
                name: "FLAT".to_string(),
                calendar: SessionCalendar::UsEquities,
                fire: AlertFire::BeforeSessionEnd { minutes: 1 },
            },
        ];
        let names: Vec<&str> = due(
            &alerts,
            close - jiff::SignedDuration::from_mins(5),
            close + jiff::SignedDuration::from_mins(5),
        )
        .into_iter()
        .map(|(_, name)| name)
        .collect();
        assert_eq!(names, ["FLAT", "SETTLE"]);
    }
}
