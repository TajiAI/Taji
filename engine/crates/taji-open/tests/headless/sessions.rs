//! `taji.sessions` over `fake`'s bars: each day opens 100.00 and closes
//! 100.01 (high 100.05) and its first 1m bar, at 09:30 ET, opens 100.30, so
//! every session gaps 0.29 above its prior close, outside its range. A row
//! per session with a first bar, each absent until that bar has closed.

use jiff::civil::Date;
use taji_brokerage::calendar::{SessionCalendar, sessions};

use super::reference::{Table, table};
use super::*;

pub const COVERS: &[(&str, fn())] = &[];

/// The UTC second `date` starts.
fn utc(date: Date) -> i64 {
    let at = date.to_zoned_datetime(jiff::tz::TimeZone::UTC).unwrap();
    at.timestamp().as_second()
}

#[test]
fn sessions_answer_the_gap_once_its_first_bar_closes() {
    let kernel = boot();
    let (from, to) = (
        jiff::civil::date(2026, 11, 2),
        jiff::civil::date(2026, 11, 14),
    );
    // A read at `at` ends there: a later `to` is a lookahead.
    let read = |at: Option<i64>| {
        let path = match at {
            None => format!("from={}&to={}", utc(from), utc(to)),
            Some(at) => format!("from={}&to={at}&at={at}", utc(from)),
        };
        table(
            &kernel,
            &format!("/get/taji.sessions?symbols=equity:FAKE&{path}"),
        )
    };

    let all = read(None);
    let days = sessions(SessionCalendar::UsEquities, from, to);
    let opens = |t: &Table| -> Vec<i64> {
        (0..t.len())
            .map(|i| t.cell("ts_utc", i).parse().unwrap())
            .collect()
    };
    assert_eq!(
        opens(&all),
        days.iter().map(|s| s.open.as_second()).collect::<Vec<_>>()
    );
    for i in 0..all.len() {
        let gap: f64 = all.cell("gap_pct", i).parse().unwrap();
        assert!((gap - 0.29 / 100.01 * 100.0).abs() < 1e-9, "gap_pct {gap}");
        assert_eq!(all.cell("outside", i), "above");
    }

    // The last session's first 1m bar ends a minute after its open.
    let last = days[days.len() - 1].open.as_second();
    let end = last + 60;
    assert!(!opens(&read(Some(end - 1))).contains(&last));
    assert!(opens(&read(Some(end))).contains(&last));
}
