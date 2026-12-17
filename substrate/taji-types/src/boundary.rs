//! Canonical UTC bar-time boundaries.
//!
//! Defines `bar_start(time, timeframe)` — the *start* timestamp (Unix seconds,
//! UTC) of the bar period that `time` falls into. This is the authoritative
//! anchor for every timeframe; every bar produced by a data provider must
//! satisfy `bar.time == bar_start(bar.time, tf)`.
//!
//! Lives in `taji-types` so adapters in the brokerage crate can reference
//! it without a dependency cycle.

use crate::{BaseUnit, Timeframe};

/// Days from the Unix epoch (1970-01-01 Thu) to the first Monday (1970-01-05).
/// Anchor for `NW` (multi-week) period alignment.
pub const MONDAY_EPOCH_DAYS: i64 = 4;

/// Returns the start timestamp (Unix seconds, UTC) of the bar period that
/// `time` falls into.
///
/// For fixed-duration timeframes (1s through 4h): simple floor division.
/// For calendar-based timeframes (Daily, Weekly, Monthly, Yearly): UTC
/// calendar alignment. Daily = midnight UTC. Weekly = Monday 00:00 UTC.
/// Monthly = first of the month 00:00 UTC. Yearly = January 1, 00:00 UTC.
///
/// An intraday bar of a known instrument runs from its session's open
/// instead: [`bar_start_from`].
///
/// `Multi { count, unit }` extends the same anchoring logic to arbitrary
/// positive-integer multiples of the base unit:
/// - `Ns`/`Nm`/`Nh` floor-divide UTC seconds (Unix-epoch anchored).
/// - `ND` counts weekdays: every N weekdays from `MONDAY_EPOCH_DAYS`, a
///   weekend day joining the Friday before it.
/// - `NW` aligns to every Nth Monday from `MONDAY_EPOCH_DAYS` (1970-01-05).
/// - `NM` aligns to every Nth month from the Unix epoch month index
///   (so `2M` = Jan-Feb / Mar-Apr / …, `3M` = quarters Jan/Apr/Jul/Oct,
///   `6M` = semi-annual Jan/Jul).
/// - `NY` aligns to every Nth year from 1970 (so `2Y` = even years,
///   `5Y` = 1970/1975/.../2025/...).
pub fn bar_start(time: i64, timeframe: Timeframe) -> i64 {
    match timeframe {
        Timeframe::OneSecond
        | Timeframe::OneMinute
        | Timeframe::FiveMinute
        | Timeframe::FifteenMinute
        | Timeframe::ThirtyMinute
        | Timeframe::OneHour
        | Timeframe::FourHour => {
            let period = timeframe.seconds();
            time - time.rem_euclid(period)
        }
        Timeframe::Daily => time - time.rem_euclid(86400),
        Timeframe::Weekly => {
            // Monday 00:00 UTC. Unix epoch (1970-01-01) was a Thursday.
            // days_since_epoch mod 7: 0=Thu, 1=Fri, 2=Sat, 3=Sun, 4=Mon
            let days = time.div_euclid(86400);
            let day_of_week = days.rem_euclid(7); // 0=Thu
            let days_since_monday = (day_of_week + 3).rem_euclid(7); // shift so 0=Mon
            (days - days_since_monday) * 86400
        }
        Timeframe::Monthly => {
            let (year, month, _day) = days_to_ymd(time.div_euclid(86400));
            ymd_to_days(year, month, 1) * 86400
        }
        Timeframe::Yearly => {
            let (year, _month, _day) = days_to_ymd(time.div_euclid(86400));
            ymd_to_days(year, 1, 1) * 86400
        }
        Timeframe::Multi { count, unit } => bar_start_multi(time, count, unit),
    }
}

fn bar_start_multi(time: i64, count: u16, unit: BaseUnit) -> i64 {
    debug_assert!(count > 0, "Timeframe::Multi count must be > 0");
    let n = count as i64;
    match unit {
        BaseUnit::Second | BaseUnit::Minute | BaseUnit::Hour => {
            let period = n * unit.seconds();
            time - time.rem_euclid(period)
        }
        BaseUnit::Day => {
            let days = time.div_euclid(86400);
            let dow = (days.rem_euclid(7) + 3).rem_euclid(7); // 0=Mon
            let week = (days - dow - MONDAY_EPOCH_DAYS).div_euclid(7);
            let ordinal = week * 5 + dow.min(4);
            let first = ordinal - ordinal.rem_euclid(n);
            (MONDAY_EPOCH_DAYS + first.div_euclid(5) * 7 + first.rem_euclid(5)) * 86400
        }
        BaseUnit::Week => {
            // Anchor at MONDAY_EPOCH_DAYS (first Monday after Unix epoch).
            let days = time.div_euclid(86400);
            let dow = (days.rem_euclid(7) + 3).rem_euclid(7); // 0=Mon
            let monday = days - dow;
            let wi = (monday - MONDAY_EPOCH_DAYS).div_euclid(7);
            let aligned = MONDAY_EPOCH_DAYS + (wi - wi.rem_euclid(n)) * 7;
            aligned * 86400
        }
        BaseUnit::Month => {
            let (y, m, _d) = days_to_ymd(time.div_euclid(86400));
            // Month-index since epoch; January 1970 = 0.
            let mi = (y - 1970) * 12 + (m as i64 - 1);
            let aligned = mi - mi.rem_euclid(n);
            let y2 = 1970 + aligned.div_euclid(12);
            let m2 = 1 + aligned.rem_euclid(12) as u32;
            ymd_to_days(y2, m2, 1) * 86400
        }
        BaseUnit::Year => {
            let (y, _m, _d) = days_to_ymd(time.div_euclid(86400));
            let yi = y - 1970;
            let aligned = 1970 + yi - yi.rem_euclid(n);
            ymd_to_days(aligned, 1, 1) * 86400
        }
    }
}

/// [`bar_start`] for a bar of a session that opened at `open`, at or before
/// `time`: an intraday bar counts its periods from the open
/// (`2h` from 09:30 = 09:30, 11:30, 13:30, 15:30, the last
/// cut short by the close).
pub fn bar_start_from(time: i64, timeframe: Timeframe, open: i64) -> i64 {
    if !timeframe.is_intraday() {
        return bar_start(time, timeframe);
    }
    let period = timeframe.seconds();
    open + (time - open).div_euclid(period) * period
}

/// Returns true iff `time` falls in a different bar period than `prev_time`.
pub fn crosses_boundary(prev_time: i64, time: i64, timeframe: Timeframe) -> bool {
    bar_start(prev_time, timeframe) != bar_start(time, timeframe)
}

/// Convert days since Unix epoch to (year, month, day).
/// Howard Hinnant's algorithm (public domain).
fn days_to_ymd(days: i64) -> (i64, u32, u32) {
    let z = days + 719468;
    let era = z.div_euclid(146097);
    let doe = z.rem_euclid(146097) as u32;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    (y, m, d)
}

/// Convert (year, month, day) to days since Unix epoch.
/// Howard Hinnant's algorithm (public domain).
fn ymd_to_days(year: i64, month: u32, day: u32) -> i64 {
    let y = if month <= 2 { year - 1 } else { year };
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400) as u32;
    let m = if month > 2 { month - 3 } else { month + 9 };
    let doy = (153 * m + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe as i64 - 719468
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_minute_boundary() {
        let time = 1705312367; // 2024-01-15 10:32:47 UTC
        let start = bar_start(time, Timeframe::OneMinute);
        assert_eq!(start % 60, 0);
        assert!(start <= time);
        assert!(time - start < 60);
    }

    #[test]
    fn five_minute_boundary() {
        let time = 1705312367;
        let start = bar_start(time, Timeframe::FiveMinute);
        assert_eq!(start % 300, 0);
        assert!(start <= time);
        assert!(time - start < 300);
    }

    #[test]
    fn fifteen_minute_boundary() {
        let time = 1705312367;
        let start = bar_start(time, Timeframe::FifteenMinute);
        assert_eq!(start % 900, 0);
    }

    #[test]
    fn thirty_minute_boundary() {
        let time = 1705312367;
        let start = bar_start(time, Timeframe::ThirtyMinute);
        assert_eq!(start % 1800, 0);
    }

    #[test]
    fn one_hour_boundary() {
        let time = 1705312367;
        let start = bar_start(time, Timeframe::OneHour);
        assert_eq!(start % 3600, 0);
    }

    #[test]
    fn four_hour_boundary() {
        let time = 1705312367;
        let start = bar_start(time, Timeframe::FourHour);
        assert_eq!(start % 14400, 0);
    }

    #[test]
    fn daily_boundary_is_midnight_utc() {
        let time = 1705312367;
        let start = bar_start(time, Timeframe::Daily);
        assert_eq!(start % 86400, 0);
        assert!(start <= time);
        assert!(time - start < 86400);
    }

    #[test]
    fn weekly_boundary_is_monday_00_utc() {
        let monday_midnight = 1705276800; // 2024-01-15 00:00:00 UTC = Monday
        let wednesday = monday_midnight + 2 * 86400 + 3600;
        assert_eq!(bar_start(wednesday, Timeframe::Weekly), monday_midnight);
        let sunday = monday_midnight + 6 * 86400 + 7200;
        assert_eq!(bar_start(sunday, Timeframe::Weekly), monday_midnight);
        assert_eq!(
            bar_start(monday_midnight, Timeframe::Weekly),
            monday_midnight
        );
    }

    #[test]
    fn monthly_boundary_is_first_of_month() {
        let time = 1705312367; // 2024-01-15 10:32:47 UTC
        let start = bar_start(time, Timeframe::Monthly);
        assert_eq!(start, 1704067200); // 2024-01-01 00:00:00 UTC
    }

    #[test]
    fn monthly_boundary_feb_leap_year() {
        let feb29 = 1709208000; // 2024-02-29 12:00:00 UTC
        let start = bar_start(feb29, Timeframe::Monthly);
        assert_eq!(start, 1706745600); // 2024-02-01 00:00:00 UTC
    }

    #[test]
    fn yearly_boundary_is_jan_1_utc() {
        let mid_year = 1709208000; // 2024-02-29
        let start = bar_start(mid_year, Timeframe::Yearly);
        assert_eq!(start, 1704067200); // 2024-01-01 00:00:00 UTC
    }

    #[test]
    fn crosses_boundary_minute() {
        let t1 = 1705312319; // last second of one minute
        let t2 = 1705312320; // first second of next minute
        assert!(crosses_boundary(t1, t2, Timeframe::OneMinute));
    }

    #[test]
    fn crosses_boundary_day() {
        let t1 = 1705363199; // 2024-01-15 23:59:59
        let t2 = 1705363200; // 2024-01-16 00:00:00
        assert!(crosses_boundary(t1, t2, Timeframe::Daily));
    }

    #[test]
    fn ymd_roundtrip() {
        for days in [0i64, 1, 365, 10000, 18000, 19724] {
            let (y, m, d) = days_to_ymd(days);
            assert_eq!(
                ymd_to_days(y, m, d),
                days,
                "roundtrip failed for days={days}"
            );
        }
    }

    #[test]
    fn known_dates() {
        assert_eq!(days_to_ymd(0), (1970, 1, 1));
        assert_eq!(ymd_to_days(2024, 1, 1), 19723);
        assert_eq!(ymd_to_days(2024, 2, 29), 19782);
    }

    // ── Multi { count, unit } ────────────────────────────────────────────

    #[test]
    fn bar_start_multi_minutes_and_hours_floor_utc_seconds() {
        let t = 1705312367; // 2024-01-15 09:52:47 UTC
        assert_eq!(
            bar_start(t, Timeframe::multi(7, BaseUnit::Minute)) % (7 * 60),
            0
        );
        assert_eq!(
            bar_start(t, Timeframe::multi(2, BaseUnit::Hour)),
            1705305600
        ); // 08:00
    }

    #[test]
    fn bar_start_from_counts_periods_from_the_open() {
        let open = 1705329000; // 2024-01-15 09:30 ET (14:30 UTC)
        let seven = Timeframe::multi(7, BaseUnit::Minute);
        assert_eq!(bar_start_from(open, seven, open), open);
        assert_eq!(bar_start_from(open + 13 * 60, seven, open), open + 7 * 60);
        // 16:00 ET falls in the bar from 15:55.
        assert_eq!(
            bar_start_from(open + 390 * 60, seven, open),
            open + 385 * 60
        );
        assert_eq!(
            bar_start_from(open + 3 * 3600, Timeframe::FourHour, open),
            open
        );
        assert_eq!(bar_start_from(open, Timeframe::Daily, open), 1705276800);
    }

    #[test]
    fn a_seconds_bar_floors_to_its_period_and_counts_from_the_open() {
        let five = Timeframe::from_word("5s").unwrap();
        let t = 1705312367; // 2024-01-15 09:52:47 UTC
        assert_eq!(bar_start(t, five), 1705312365);
        assert_eq!(bar_start(t, Timeframe::from_word("1s").unwrap()), t);
        let open = 1705329001;
        assert_eq!(bar_start_from(open + 7, five, open), open + 5);
        assert_eq!(bar_start_from(open + 4, five, open), open);
    }

    #[test]
    fn bar_start_multi_days_count_weekdays() {
        let day = |y, m, d| ymd_to_days(y, m, d) * 86400;
        let two = Timeframe::multi(2, BaseUnit::Day);
        // Weekday ordinals from 1970-01-05: 2024-01-16 (Tue) is even, so Tue+Wed
        // pair, then Thu+Fri, the Saturday joining them, then Mon+Tue.
        assert_eq!(bar_start(day(2024, 1, 17), two), day(2024, 1, 16));
        assert_eq!(bar_start(day(2024, 1, 19), two), day(2024, 1, 18));
        assert_eq!(bar_start(day(2024, 1, 20), two), day(2024, 1, 18));
        assert_eq!(bar_start(day(2024, 1, 23), two), day(2024, 1, 22));
    }

    #[test]
    fn bar_start_multi_weeks_aligns_to_monday_epoch() {
        // 2024-01-15 is a Monday. 2W from MONDAY_EPOCH_DAYS:
        // weeks since 1970-01-05 to 2024-01-15 = (19737-4)/7 = 2819,
        // 2819 mod 2 = 1, so the 2W period starts the prior Monday: 2024-01-08.
        let t = 1705276800 + 86400; // 2024-01-16 (Tue)
        let expected = 1704672000; // 2024-01-08 00:00:00 UTC (Mon)
        assert_eq!(bar_start(t, Timeframe::multi(2, BaseUnit::Week)), expected);
    }

    #[test]
    fn bar_start_multi_months_aligns_jan_mar_may() {
        // 2024-04-15 → 2M period = Mar-Apr → start = 2024-03-01.
        let t = 1713182400; // 2024-04-15 12:00:00 UTC
        let expected = ymd_to_days(2024, 3, 1) * 86400;
        assert_eq!(bar_start(t, Timeframe::multi(2, BaseUnit::Month)), expected);
    }

    #[test]
    fn bar_start_multi_quarters_aligns_jan_apr_jul_oct() {
        // 2024-05-15 → 3M period = Apr-Jun → start = 2024-04-01.
        let t = ymd_to_days(2024, 5, 15) * 86400;
        let expected = ymd_to_days(2024, 4, 1) * 86400;
        assert_eq!(bar_start(t, Timeframe::multi(3, BaseUnit::Month)), expected);
    }

    #[test]
    fn bar_start_multi_semiannual_aligns_jan_jul() {
        // 2024-09-15 → 6M period = Jul-Dec → start = 2024-07-01.
        let t = ymd_to_days(2024, 9, 15) * 86400;
        let expected = ymd_to_days(2024, 7, 1) * 86400;
        assert_eq!(bar_start(t, Timeframe::multi(6, BaseUnit::Month)), expected);
    }

    #[test]
    fn bar_start_multi_years_aligns_to_even_years() {
        // 2025 mid-year → 2Y period covers 2024-2025 → start = 2024-01-01.
        let t = ymd_to_days(2025, 6, 15) * 86400;
        let expected = ymd_to_days(2024, 1, 1) * 86400;
        assert_eq!(bar_start(t, Timeframe::multi(2, BaseUnit::Year)), expected);
    }

    #[test]
    fn bar_start_multi_canonicalizes_to_named_variants() {
        // Multi { 1, Day } via constructor → Daily; bar_start matches.
        let t = 1705312367;
        assert_eq!(
            bar_start(t, Timeframe::multi(1, BaseUnit::Day)),
            bar_start(t, Timeframe::Daily)
        );
        assert_eq!(
            bar_start(t, Timeframe::multi(5, BaseUnit::Minute)),
            bar_start(t, Timeframe::FiveMinute)
        );
    }
}
