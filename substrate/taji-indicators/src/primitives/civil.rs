//! Pure civil-date math on `yyyymmdd`-encoded `f64` (`session_date` is
//! encoded `yyyymmdd` as f64, exact in f64; month grouping is `÷ 100`;
//! weekday/week grouping needs this small civil-date helper).
//!
//! **No `chrono`** — this crate is a dependency-free leaf (see the LEAF
//! PURITY note in `Cargo.toml`); `chrono` appears only in `[dev-dependencies]`
//! to cross-check `weekday` against it in tests. `f64::NAN` / non-integral /
//! out-of-range inputs all resolve to `None` — the NaN-as-warm-up discipline
//! the rest of this crate already uses (`lib.rs` doc comment), applied to
//! civil dates instead of price series.
//!
//! Day-count arithmetic is Howard Hinnant's "days from civil" algorithm
//! (public domain; <http://howardhinnant.github.io/date_algorithms.html>),
//! implemented from first principles here and cross-checked against `chrono`
//! only in `#[cfg(test)]`. `taji_types::boundary` implements the same
//! algorithm independently (i64 epoch-days, not yyyymmdd f64) — the two
//! copies serve different callers (bar-boundary math vs. session-date
//! grouping) and intentionally aren't shared across the crate boundary.

/// Decompose a `yyyymmdd`-encoded `f64` into `(year, month, day)`.
///
/// `None` when `yyyymmdd` is NaN, infinite, not integral, or does not
/// encode a real calendar date (bad month/day, non-leap Feb 29, etc.).
#[must_use]
pub fn ymd(yyyymmdd: f64) -> Option<(i32, u32, u32)> {
    if !yyyymmdd.is_finite() || yyyymmdd.fract() != 0.0 {
        return None;
    }
    // f64 has 52 bits of mantissa — every yyyymmdd-shaped integer (at most
    // 8 digits) round-trips exactly through `as i64`.
    let n = yyyymmdd as i64;
    if !(10_000_101..=99_991_231).contains(&n) {
        return None;
    }
    let year = (n / 10_000) as i32;
    let month = ((n / 100) % 100) as u32;
    let day = (n % 100) as u32;
    if month == 0 || month > 12 {
        return None;
    }
    if day == 0 || day > days_in_month(year, month) {
        return None;
    }
    Some((year, month, day))
}

/// Days since the Unix epoch for a `yyyymmdd` date, `None` under the same
/// conditions as `ymd`.
#[must_use]
pub fn days(yyyymmdd: f64) -> Option<i64> {
    let (year, month, day) = ymd(yyyymmdd)?;
    Some(days_from_civil(year, month, day))
}

/// True iff `year` is a Gregorian leap year.
fn is_leap_year(year: i32) -> bool {
    (year % 4 == 0 && year % 100 != 0) || (year % 400 == 0)
}

/// Number of days in `(year, month)`. `month` must be `1..=12` (caller
/// invariant — both call sites validate the range first).
fn days_in_month(year: i32, month: u32) -> u32 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            if is_leap_year(year) {
                29
            } else {
                28
            }
        }
        _ => unreachable!("invariant: caller validates month is 1..=12 before calling"),
    }
}

/// Days since the Unix epoch (1970-01-01) for a valid `(year, month, day)`.
/// Howard Hinnant's "days from civil" algorithm.
fn days_from_civil(year: i32, month: u32, day: u32) -> i64 {
    let y = i64::from(if month <= 2 { year - 1 } else { year });
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400); // [0, 399]
    let m = i64::from(if month > 2 { month - 3 } else { month + 9 }); // [0, 11]
    let doy = (153 * m + 2) / 5 + i64::from(day) - 1; // [0, 365]
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy; // [0, 146096]
    era * 146_097 + doe - 719_468
}

/// Inverse of `days_from_civil` — `(year, month, day)` for a given day
/// count since the Unix epoch.
fn civil_from_days(days: i64) -> (i32, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097); // [0, 146096]
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365; // [0, 399]
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100); // [0, 365]
    let mp = (5 * doy + 2) / 153; // [0, 11]
    let day = (doy - (153 * mp + 2) / 5 + 1) as u32; // [1, 31]
    let month = (if mp < 10 { mp + 3 } else { mp - 9 }) as u32; // [1, 12]
    let year = (if month <= 2 { y + 1 } else { y }) as i32;
    (year, month, day)
}

pub(crate) fn ymd_to_yyyymmdd(year: i32, month: u32, day: u32) -> f64 {
    f64::from(year) * 10_000.0 + f64::from(month) * 100.0 + f64::from(day)
}

/// Day of the week for a `yyyymmdd`-encoded date. `0 = Monday … 6 = Sunday`.
///
/// `None` under the same conditions as `ymd`.
#[must_use]
pub fn weekday(yyyymmdd: f64) -> Option<u32> {
    let (year, month, day) = ymd(yyyymmdd)?;
    let days = days_from_civil(year, month, day);
    // The Unix epoch (1970-01-01) was a Thursday (Mon=0 → Thu=3).
    Some((days.rem_euclid(7) + 3).rem_euclid(7) as u32)
}

/// Days since the Unix epoch of the first Monday–Friday date on or after
/// `yyyymmdd`; `None` under the same conditions as `ymd`.
#[must_use]
pub fn first_weekday(yyyymmdd: f64) -> Option<i64> {
    Some(days(yyyymmdd)? + [0, 0, 0, 0, 0, 2, 1][weekday(yyyymmdd)? as usize])
}

/// The Monday of the week containing `yyyymmdd`, as a `yyyymmdd` `f64`.
///
/// Not ISO week-NUMBERING (no week-of-year count) — just the Monday anchor
/// of the calendar week the date falls in, per the week-grouping
/// need. Correctly crosses year boundaries (e.g. `2026-01-02` Friday →
/// `2025-12-29` Monday).
///
/// `None` under the same conditions as `ymd`.
#[must_use]
pub fn week_anchor(yyyymmdd: f64) -> Option<f64> {
    let (year, month, day) = ymd(yyyymmdd)?;
    let days = days_from_civil(year, month, day);
    let dow = (days.rem_euclid(7) + 3).rem_euclid(7); // 0 = Monday
    let monday_days = days - dow;
    let (y, m, d) = civil_from_days(monday_days);
    Some(ymd_to_yyyymmdd(y, m, d))
}

/// The first-of-month anchor for `yyyymmdd`, as a `yyyymmdd` `f64` (i.e.
/// `yyyymm01`).
///
/// `None` under the same conditions as `ymd`.
#[must_use]
pub fn month_anchor(yyyymmdd: f64) -> Option<f64> {
    let (year, month, _day) = ymd(yyyymmdd)?;
    Some(ymd_to_yyyymmdd(year, month, 1))
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Datelike;

    // ── ymd ──────────────────────────────────────────────────────────────

    #[test]
    fn ymd_round_trips_ordinary_date() {
        assert_eq!(
            ymd(2026.0 * 10_000.0 + 4.0 * 100.0 + 14.0),
            Some((2026, 4, 14))
        );
    }

    #[test]
    fn ymd_round_trips_via_literal() {
        assert_eq!(ymd(20_260_414.0), Some((2026, 4, 14)));
    }

    #[test]
    fn ymd_leap_day_2024_is_valid() {
        assert_eq!(ymd(20_240_229.0), Some((2024, 2, 29)));
    }

    #[test]
    fn ymd_non_leap_feb_29_is_none() {
        assert_eq!(ymd(20_250_229.0), None);
    }

    #[test]
    fn ymd_nan_is_none() {
        assert_eq!(ymd(f64::NAN), None);
    }

    #[test]
    fn ymd_infinite_is_none() {
        assert_eq!(ymd(f64::INFINITY), None);
        assert_eq!(ymd(f64::NEG_INFINITY), None);
    }

    #[test]
    fn ymd_non_integral_is_none() {
        assert_eq!(ymd(20_260_414.5), None);
    }

    #[test]
    fn ymd_garbage_out_of_range_is_none() {
        assert_eq!(ymd(0.0), None);
        assert_eq!(ymd(-1.0), None);
        assert_eq!(ymd(1.0), None);
        assert_eq!(ymd(99_999_999.0), None);
    }

    #[test]
    fn ymd_invalid_month_is_none() {
        assert_eq!(ymd(20_261_314.0), None); // month 13
        assert_eq!(ymd(20_260_014.0), None); // month 00
    }

    #[test]
    fn ymd_invalid_day_is_none() {
        assert_eq!(ymd(20_260_431.0), None); // April has 30 days
        assert_eq!(ymd(20_260_400.0), None); // day 00
    }

    // ── weekday ──────────────────────────────────────────────────────────

    #[test]
    fn weekday_known_monday_is_zero() {
        // 2026-04-13 is a Monday.
        assert_eq!(weekday(20_260_413.0), Some(0));
    }

    #[test]
    fn weekday_known_sunday_is_six() {
        // 2026-04-19 is a Sunday.
        assert_eq!(weekday(20_260_419.0), Some(6));
    }

    #[test]
    fn weekday_nan_is_none() {
        assert_eq!(weekday(f64::NAN), None);
    }

    #[test]
    fn weekday_cross_check_against_chrono_sampled_range() {
        // Every 13th day from 1990-01-01 to 2035-12-31 (coprime-ish stride
        // over a 46-year span — samples every month/weekday combination
        // many times over, incl. multiple leap-year cycles).
        let start = chrono::NaiveDate::from_ymd_opt(1990, 1, 1).unwrap();
        let end = chrono::NaiveDate::from_ymd_opt(2035, 12, 31).unwrap();
        let mut d = start;
        let mut checked = 0;
        while d <= end {
            let yyyymmdd =
                f64::from(d.year()) * 10_000.0 + f64::from(d.month()) * 100.0 + f64::from(d.day());
            // chrono::Weekday: Mon=0 via `num_days_from_monday()`.
            let expected = d.weekday().num_days_from_monday();
            assert_eq!(
                weekday(yyyymmdd),
                Some(expected),
                "mismatch at {d} (yyyymmdd={yyyymmdd})"
            );
            checked += 1;
            d += chrono::Duration::days(13);
        }
        assert!(checked > 1000, "sanity: sampled range should be large");
    }

    // ── week_anchor ──────────────────────────────────────────────────────

    #[test]
    fn week_anchor_mid_week_date() {
        // 2026-04-14 is a Tuesday; its Monday is 2026-04-13.
        assert_eq!(week_anchor(20_260_414.0), Some(20_260_413.0));
    }

    #[test]
    fn week_anchor_on_monday_is_itself() {
        assert_eq!(week_anchor(20_260_413.0), Some(20_260_413.0));
    }

    #[test]
    fn week_anchor_crosses_year_boundary() {
        // 2026-01-02 is a Friday; its Monday is 2025-12-29 (previous year).
        assert_eq!(week_anchor(20_260_102.0), Some(20_251_229.0));
    }

    #[test]
    fn week_anchor_nan_is_none() {
        assert_eq!(week_anchor(f64::NAN), None);
    }

    // ── month_anchor ─────────────────────────────────────────────────────

    #[test]
    fn month_anchor_mid_month_date() {
        assert_eq!(month_anchor(20_260_414.0), Some(20_260_401.0));
    }

    #[test]
    fn month_anchor_on_first_is_itself() {
        assert_eq!(month_anchor(20_260_401.0), Some(20_260_401.0));
    }

    #[test]
    fn month_anchor_leap_day() {
        assert_eq!(month_anchor(20_240_229.0), Some(20_240_201.0));
    }

    #[test]
    fn month_anchor_december_stays_in_year() {
        assert_eq!(month_anchor(20_251_231.0), Some(20_251_201.0));
    }

    #[test]
    fn month_anchor_nan_is_none() {
        assert_eq!(month_anchor(f64::NAN), None);
    }

    #[test]
    fn month_anchor_garbage_is_none() {
        assert_eq!(month_anchor(0.0), None);
    }
}
