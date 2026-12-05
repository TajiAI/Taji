//! Seasonals, the details tab: each of the last `years` years' daily
//! closes as the change since the year's first held close, against the share of
//! the year gone. The figure behind `GET /read/seasonals`.

use std::collections::BTreeMap;

use jiff::Timestamp;
use jiff::tz::TimeZone;
use rust_decimal::Decimal;
use schemars::JsonSchema;
use serde::Serialize;
use taji_types::OHLCV;

/// One calendar year (UTC) of closes.
#[derive(Debug, Clone, PartialEq, Serialize, JsonSchema)]
pub struct Year {
    /// The calendar year (UTC).
    pub year: i16,
    /// The year `now` is in.
    pub current: bool,
    /// `[x, pct]`: `x` the share of the year gone (0 at Jan 1, 1 at the next),
    /// `pct` the change since the year's first close, percent, six places.
    pub points: Vec<(f64, String)>,
}

fn year_start(year: i16) -> i64 {
    jiff::civil::date(year, 1, 1)
        .to_zoned_datetime(TimeZone::UTC)
        .expect("Jan 1 exists")
        .timestamp()
        .as_second()
}

/// The daily bars `years` years need, `[from, to)`: Jan 1 UTC of `years - 1`
/// years back to the end of today.
#[must_use]
pub fn span(now: i64, years: usize) -> (i64, i64) {
    let this =
        Timestamp::from_second(now).map_or(1970, |t| t.to_zoned_datetime(TimeZone::UTC).year());
    let back = i16::try_from(years).map_or(i16::MAX, |years| years - 1);
    (
        year_start(this - back),
        now.div_euclid(86_400) * 86_400 + 86_400,
    )
}

/// `bars` (daily, ascending) grouped by UTC year, newest year first, at most
/// `years`. A close that is not a price (zero or less) is skipped, never zero.
#[must_use]
pub fn seasonals(bars: &[OHLCV], now: i64, years: usize) -> Vec<Year> {
    let year_of = |t: i64| {
        Timestamp::from_second(t)
            .ok()
            .map(|t| t.to_zoned_datetime(TimeZone::UTC).year())
    };
    let mut by: BTreeMap<i16, Vec<&OHLCV>> = BTreeMap::new();
    for bar in bars.iter().filter(|bar| bar.close > Decimal::ZERO) {
        if let Some(year) = year_of(bar.time) {
            by.entry(year).or_default().push(bar);
        }
    }
    let this = year_of(now);
    by.into_iter()
        .rev()
        .take(years)
        .map(|(year, held)| {
            let (start, end) = (year_start(year), year_start(year + 1));
            let base = held[0].close;
            let points = held
                .iter()
                .map(|bar| {
                    let mut pct = ((bar.close - base) * Decimal::ONE_HUNDRED / base).round_dp(6);
                    pct.rescale(6);
                    (
                        (bar.time - start) as f64 / (end - start) as f64,
                        pct.to_string(),
                    )
                })
                .collect();
            Year {
                year,
                current: Some(year) == this,
                points,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn day(y: i16, m: i8, d: i8, close: i64) -> OHLCV {
        let close = Decimal::from(close);
        OHLCV {
            time: jiff::civil::date(y, m, d)
                .at(14, 30, 0, 0)
                .to_zoned_datetime(TimeZone::UTC)
                .unwrap()
                .timestamp()
                .as_second(),
            open: close,
            high: close,
            low: close,
            close,
            volume: Decimal::ONE,
            vwap: None,
            ..OHLCV::default()
        }
    }

    fn at(y: i16, m: i8, d: i8) -> i64 {
        jiff::civil::date(y, m, d)
            .at(20, 0, 0, 0)
            .to_zoned_datetime(TimeZone::UTC)
            .unwrap()
            .timestamp()
            .as_second()
    }

    fn pcts(year: &Year) -> Vec<&str> {
        year.points.iter().map(|(_, v)| v.as_str()).collect()
    }

    #[test]
    fn the_span_runs_from_january_of_the_oldest_year_to_the_end_of_today() {
        let (from, to) = span(at(2026, 10, 21), 3);
        assert_eq!(from, year_start(2024));
        assert_eq!(to, at(2026, 10, 22) - 20 * 3_600);
    }

    #[test]
    fn a_partial_first_year_starts_at_its_first_close_at_zero() {
        let bars = [
            day(2024, 6, 3, 100),
            day(2024, 6, 4, 110),
            day(2025, 1, 2, 50),
            day(2025, 1, 3, 55),
        ];
        let years = seasonals(&bars, at(2025, 1, 3), 3);
        let first = years.iter().find(|one| one.year == 2024).unwrap();
        let x = (bars[0].time - year_start(2024)) as f64 / (366.0 * 86_400.0);
        assert!((first.points[0].0 - x).abs() < 1e-9);
        assert_eq!(pcts(first), ["0.000000", "10.000000"]);
    }

    #[test]
    fn a_leap_year_spans_its_366_days() {
        let bars = [day(2024, 1, 2, 1), day(2024, 12, 31, 2)];
        let [leap] = &seasonals(&bars, at(2024, 12, 31), 3)[..] else {
            panic!("one year")
        };
        assert!((leap.points[1].0 - (365.0 + 14.5 / 24.0) / 366.0).abs() < 1e-9);
    }

    #[test]
    fn unpriced_closes_are_skipped_never_zero() {
        let bars = [
            day(2026, 1, 2, 100),
            day(2026, 1, 5, 0),
            day(2026, 3, 2, 120),
        ];
        let years = seasonals(&bars, at(2026, 3, 2), 3);
        assert_eq!(pcts(&years[0]), ["0.000000", "20.000000"]);
    }

    #[test]
    fn under_the_cap_gives_the_years_there_are_newest_first() {
        let bars = [
            day(2025, 4, 1, 1),
            day(2025, 4, 2, 2),
            day(2026, 4, 1, 1),
            day(2026, 4, 2, 1),
        ];
        let years: Vec<i16> = seasonals(&bars, at(2026, 4, 2), 3)
            .iter()
            .map(|one| one.year)
            .collect();
        assert_eq!(years, [2026, 2025]);
    }

    #[test]
    fn only_the_newest_years_are_kept() {
        let bars = [
            day(2023, 2, 1, 1),
            day(2024, 2, 1, 1),
            day(2025, 2, 1, 1),
            day(2026, 2, 1, 1),
        ];
        let years: Vec<i16> = seasonals(&bars, at(2026, 2, 1), 3)
            .iter()
            .map(|one| one.year)
            .collect();
        assert_eq!(years, [2026, 2025, 2024]);
    }

    #[test]
    fn a_single_close_is_the_years_start_and_the_current_year() {
        let bars = [day(2025, 7, 1, 1), day(2025, 7, 2, 2), day(2026, 1, 2, 3)];
        let years = seasonals(&bars, at(2026, 1, 2), 3);
        assert_eq!(years[0].points.len(), 1);
        assert!((years[0].points[0].0 - (14.5 / 24.0 + 1.0) / 365.0).abs() < 1e-9);
        assert_eq!(pcts(&years[0]), ["0.000000"]);
        assert!(years[0].current);
        assert!(!years[1].current);
    }

    #[test]
    fn the_newest_year_is_current_only_when_it_is_this_utc_year() {
        let bars = [day(2025, 7, 1, 1), day(2025, 7, 2, 2)];
        assert!(
            !seasonals(&bars, at(2026, 1, 2), 3)
                .iter()
                .any(|one| one.current)
        );
    }

    #[test]
    fn a_fall_is_negative_and_a_hair_rounds_to_six_places() {
        let mut bars = [day(2026, 1, 2, 3), day(2026, 1, 5, 2)];
        assert_eq!(
            pcts(&seasonals(&bars, at(2026, 1, 5), 3)[0]),
            ["0.000000", "-33.333333"]
        );
        bars[0].close = Decimal::new(100_000_000, 6);
        bars[1].close = Decimal::new(1_000_000_001, 7);
        assert_eq!(pcts(&seasonals(&bars, at(2026, 1, 5), 3)[0])[1], "0.000000");
    }
}
