//! The host session classifier: per-bar `date`, `phase`, scheduled regular
//! open and session-open flag, from [`Sessions::classify`], and a bar's end
//! instant, from [`Sessions::bar_end`].
//!
//! Each item's sessions follow its own `taji_brokerage::calendar` and the
//! chart's view ([`SessionSpec::viewed`]); [`Calendars`] holds one
//! [`Sessions`] per item and view. A symbol with no calendar trades around
//! the clock and its sessions are UTC days. [`Sessions`] caches each New York date's boundaries and
//! holds the last date's trading days with the span of UTC seconds that
//! date covers, so bars in time order cost three time zone conversions and
//! three hash lookups per date, not per bar.
//!
//! # Encoding
//!
//! `NaN` is the sole "unclassifiable" encoding on this native lane (no
//! separate `valid` flag — NaN in the f64 column is canonical in
//! both lanes). `date` is `yyyymmdd` as f64;
//! `phase` is `0.0` premarket / `1.0` regular / `2.0` postmarket.
//! A bar time past jiff's year 9999 is unclassifiable too, and its
//! [`Sessions::bar_end`] is unclipped.
//!
//! # Algorithm
//!
//! 1. The bar period is the span passed to `classify`.
//! 2. **Daily+ branch** (`span >= 86_400`): `date` is a direct UTC-date read
//!    of `time` (the canonical-bar invariant places daily+ timestamps at UTC
//!    midnight of the session date — see `taji_chart::time_format`), `phase`
//!    is `1.0`, `regular_open` is `NaN` and `opens` is true. No calendar or
//!    timezone lookup needed.
//! 3. **No calendar:** `date` is the UTC date of `time`, `phase` is `1.0`,
//!    `regular_open` is `NaN`, `opens` is true when `time` is a UTC midnight.
//! 4. **Intraday branch:** the trading days of the bar's New York date and its
//!    neighbours (±1 day, reaching over the weekend on a calendar that trades
//!    through it) are looked up through the cache. A day's ETH window is
//!    `calendar::hours` (on a Globex calendar it opens the evening before; in
//!    the equity 24h view it is `calendar::h24`, opening at 20:00 ET the
//!    evening before) and its RTH window `SessionCalendar::session`, closing
//!    [`SessionSpec::lag`] later (an index's 16:10).
//!    - `date` is the trading day whose ETH window
//!      `[eth_open_utc, eth_close_utc)` intersects the bar's covered span
//!      `[time, time + span)`; where two do (a wide bar across a Globex
//!      maintenance hour) the strictly larger overlap wins, the earlier day on
//!      a tie. No intersection ⇒ NaN `date`, `phase` and `regular_open`, and
//!      `opens` false.
//!    - `phase` clips the bar's span to the matched day's ETH window, then
//!      classifies the clipped span against the RTH legs: entirely pre-RTH ⇒
//!      `0.0`, entirely within RTH ⇒ `1.0`, entirely post-RTH ⇒ `2.0`,
//!      straddling a boundary (or RTH not modeled for this venue) ⇒ `NaN` —
//!      `date` stays valid either way.
//!    - `regular_open` is the matched day's scheduled RTH open in UTC seconds,
//!      `NaN` when RTH is not modeled.
//!    - `opens` is true when the bar's span holds the matched day's ETH open.

use std::collections::HashMap;

use jiff::civil::Date;
use jiff::tz::TimeZone;
use jiff::{Timestamp, ToSpan};
use taji_brokerage::EquitySession;
use taji_brokerage::calendar::{self, CloseLag, SessionCalendar};
use taji_types::session::DayBoundaries;
use taji_types::{BaseUnit, Timeframe};

/// Threshold (seconds) at or above which the classifier takes the daily+
/// branch (direct UTC-date read, no tz/calendar lookup). `86_400` = one day.
const DAILY_PERIOD_THRESHOLD_SECS: i64 = 86_400;

/// The calendar a symbol's sessions follow; `None` trades around the clock,
/// its sessions UTC days. `view` is the chart's, as
/// `EquitySession::for_bars` reduces it. `lag` is how long its regular
/// session runs past the calendar's (`calendar::close_lag`: an index's,
/// an index or ETF option's).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SessionSpec {
    pub calendar: Option<SessionCalendar>,
    pub view: EquitySession,
    pub lag: CloseLag,
}

impl SessionSpec {
    pub const US: SessionSpec = SessionSpec {
        calendar: Some(SessionCalendar::UsEquities),
        view: EquitySession::Regular,
        lag: CloseLag::NONE,
    };

    /// `item`'s calendar, for comparing calendars across symbols.
    #[must_use]
    pub fn of_item(item: &taji_brokerage::Subject) -> SessionSpec {
        SessionSpec::viewed(item, EquitySession::Regular)
    }

    /// An index has one session, whatever view is asked.
    #[must_use]
    pub fn viewed(item: &taji_brokerage::Subject, view: EquitySession) -> SessionSpec {
        let view = if item.class() == Some(taji_brokerage::InstrumentClass::Index) {
            EquitySession::Regular
        } else {
            view
        };
        SessionSpec {
            calendar: SessionCalendar::of_item(item),
            view,
            lag: item.class().map_or(CloseLag::NONE, |class| {
                calendar::close_lag(class, &item.key())
            }),
        }
    }
}

/// One bar's session fields, see the module doc for the encoding.
#[derive(Debug, Clone, Copy)]
pub struct Session {
    pub date: f64,
    pub phase: f64,
    pub regular_open: f64,
    pub opens: bool,
}

impl Session {
    /// A bar the classifier cannot place: every field `NaN`.
    const UNCLASSIFIED: Session = Session {
        date: f64::NAN,
        phase: f64::NAN,
        regular_open: f64::NAN,
        opens: false,
    };
}

/// An incremental classifier: one [`Session`] per `(time, span)`, with each
/// New York date's boundaries computed once.
#[derive(Debug)]
pub struct Sessions {
    spec: SessionSpec,
    ny: TimeZone,
    days: HashMap<Date, Option<DayBoundaries>>,
    /// The last [`Self::rows`] answer and the UTC seconds `[from, to)` its
    /// New York date covers.
    last: Option<(i64, i64, [Option<DayRow>; 3])>,
}

/// One [`Sessions`] per item and view, made on first use.
#[derive(Default)]
pub struct Calendars(HashMap<(taji_brokerage::Subject, EquitySession), Sessions>);

impl Calendars {
    pub fn of(&mut self, item: &taji_brokerage::Subject, view: EquitySession) -> &mut Sessions {
        self.0
            .entry((item.clone(), view))
            .or_insert_with(|| Sessions::new(SessionSpec::viewed(item, view)))
    }
}

impl Sessions {
    #[must_use]
    pub fn new(spec: SessionSpec) -> Self {
        Self {
            spec,
            ny: TimeZone::get("America/New_York").expect("tzdb has America/New_York"),
            days: HashMap::new(),
            last: None,
        }
    }

    /// The session fields of the bar opening at `time` (unix seconds) and
    /// covering `[time, time + span)`.
    pub fn classify(&mut self, time: i64, span: i64) -> Session {
        if span >= DAILY_PERIOD_THRESHOLD_SECS {
            let Some(date) = utc_date(time) else {
                return Session::UNCLASSIFIED;
            };
            return Session {
                date: yyyymmdd(date),
                phase: 1.0,
                regular_open: f64::NAN,
                opens: true,
            };
        }
        if self.spec.calendar.is_none() {
            let Some(date) = utc_date(time) else {
                return Session::UNCLASSIFIED;
            };
            return Session {
                date: yyyymmdd(date),
                phase: 1.0,
                regular_open: f64::NAN,
                opens: time.rem_euclid(DAILY_PERIOD_THRESHOLD_SECS) == 0,
            };
        }

        let span_end = time + span;
        match find_matching_day(&self.rows(time), time, span_end) {
            Some(row) => Session {
                date: row.date_yyyymmdd,
                phase: classify_phase(row.bounds, time, span_end),
                regular_open: row.bounds.rth_open_utc.map_or(f64::NAN, |t| t as f64),
                opens: time <= row.bounds.eth_open_utc && row.bounds.eth_open_utc < span_end,
            },
            None => Session::UNCLASSIFIED,
        }
    }

    /// When the bar opening at `time` on `tf` closes: unix seconds.
    ///
    /// An intraday bar ends at `time + tf` clipped at the close of the session
    /// window holding `time` (in this [`Sessions`]'s view: the whole window in
    /// `Extended` and `H24`, else RTH, else ETH where RTH is absent); outside every window, or
    /// with no calendar, unclipped. A daily or coarser bar ends at the close of
    /// its period's last trading day, the extended close in those views
    /// (a daily close on an ETH chart turns on the day's last
    /// extended bar), else the regular one;
    /// with no trading day in the period, unclipped; with no calendar, the UTC
    /// midnight after the period.
    pub fn bar_end(&mut self, time: i64, tf: Timeframe) -> i64 {
        let view = self.spec.view;
        let plain = time + tf.seconds();
        if tf.is_intraday() {
            return self
                .window_close(time)
                .map_or(plain, |close| plain.min(close));
        }
        let Some((count, unit)) = period(tf) else {
            return plain;
        };
        let Some(first) = utc_date(time) else {
            return plain;
        };
        let after = match unit {
            BaseUnit::Day => first.checked_add(count.days()),
            BaseUnit::Week => first.checked_add((count * 7).days()),
            BaseUnit::Month => first.first_of_month().checked_add(count.months()),
            BaseUnit::Year => first.first_of_year().checked_add(count.years()),
            _ => return plain,
        };
        let Ok(after) = after else { return plain };
        let Some(cal) = self.spec.calendar else {
            return after
                .to_zoned_datetime(TimeZone::UTC)
                .map_or(plain, |midnight| midnight.timestamp().as_second());
        };
        let mut day = after.yesterday().ok();
        while let Some(d) = day.filter(|d| *d >= first) {
            if let Some(close) = day_close(cal, d, view, self.spec.lag) {
                return close.as_second();
            }
            day = d.yesterday().ok();
        }
        plain
    }

    /// The close of the session window holding `time`, see [`Self::bar_end`].
    fn window_close(&mut self, time: i64) -> Option<i64> {
        let whole = whole_window(self.spec.view);
        for row in &self.rows(time) {
            let Some(row) = row else { continue };
            let b = row.bounds;
            let (open, close) = match (whole, b.rth_open_utc, b.rth_close_utc) {
                (false, Some(open), Some(close)) => (open, close),
                _ => (b.eth_open_utc, b.eth_close_utc),
            };
            if open <= time && time < close {
                return Some(close);
            }
        }
        None
    }

    /// The trading days of `time`'s New York date and its neighbours, none for
    /// a time past jiff's range; on a
    /// calendar open over the weekend, the neighbours skip it (Friday
    /// evening's bar is Monday's session).
    fn rows(&mut self, time: i64) -> [Option<DayRow>; 3] {
        use jiff::civil::Weekday::{Saturday, Sunday};
        if let Some((from, to, rows)) = self.last
            && from <= time
            && time < to
        {
            return rows;
        }
        let Ok(at) = Timestamp::from_second(time) else {
            return [None; 3];
        };
        let local = at.to_zoned_datetime(self.ny.clone()).date();
        let weekend = self
            .spec
            .calendar
            .and_then(SessionCalendar::globex)
            .is_some_and(|g| g.weekend.is_some());
        let step = |by: i64| {
            let mut date = local.checked_add(by.days()).ok()?;
            while weekend && matches!(date.weekday(), Saturday | Sunday) {
                date = date.checked_add(by.days()).ok()?;
            }
            Some(date)
        };
        let rows = [step(-1), Some(local), step(1)].map(|date| {
            let date = date?;
            self.boundaries(date).map(|bounds| DayRow {
                bounds,
                date_yyyymmdd: yyyymmdd(date),
            })
        });
        let midnight = |date: Date| {
            date.to_zoned_datetime(self.ny.clone())
                .ok()
                .map(|z| z.timestamp().as_second())
        };
        if let (Some(from), Some(to)) = (midnight(local), local.tomorrow().ok().and_then(midnight))
        {
            self.last = Some((from, to, rows));
        }
        rows
    }

    fn boundaries(&mut self, date: Date) -> Option<DayBoundaries> {
        let cal = self.spec.calendar?;
        *self.days.entry(date).or_insert_with(|| {
            let (eth_open, eth_close) = match (cal, self.spec.view) {
                (SessionCalendar::UsEquities, EquitySession::H24) => calendar::h24(date)?,
                _ => calendar::hours(cal, date)?,
            };
            let rth = cal.session_lagging(date, self.spec.lag);
            Some(DayBoundaries {
                eth_open_utc: eth_open.as_second(),
                rth_open_utc: rth.map(|s| s.open.as_second()),
                rth_close_utc: rth.map(|s| s.close.as_second()),
                eth_close_utc: eth_close.as_second(),
            })
        })
    }
}

/// A daily-or-coarser timeframe as a count of one calendar unit.
fn period(tf: Timeframe) -> Option<(i64, BaseUnit)> {
    match tf {
        Timeframe::Daily => Some((1, BaseUnit::Day)),
        Timeframe::Weekly => Some((1, BaseUnit::Week)),
        Timeframe::Monthly => Some((1, BaseUnit::Month)),
        Timeframe::Yearly => Some((1, BaseUnit::Year)),
        Timeframe::Multi { count, unit } => Some((i64::from(count), unit)),
        _ => None,
    }
}

/// Whether every bar on `chart` lies inside one bar on `higher`, both of one
/// symbol on calendar `spec`, `regular` its chart a regular-hours one. Intraday
/// bars count from their session's open and end by its close (with no calendar
/// both floor UTC epoch seconds), so `higher` nests the chart when a whole
/// number of chart bars spans it; a day is whole sessions, but a regular-hours
/// daily bar holds no extended-hours bar; a week straddles months.
#[must_use]
pub fn nests(spec: SessionSpec, chart: Timeframe, higher: Timeframe, regular: bool) -> bool {
    match (chart.is_intraday(), higher.is_intraday()) {
        (true, true) => higher.seconds() % chart.seconds() == 0,
        (true, false) => match spec.calendar {
            None => DAILY_PERIOD_THRESHOLD_SECS % chart.seconds() == 0,
            Some(cal) => regular || cal.globex().is_some(),
        },
        (false, true) => false,
        (false, false) => {
            let (Some((c, cu)), Some((h, hu))) = (period(chart), period(higher)) else {
                return false;
            };
            match (cu, hu) {
                (BaseUnit::Day, BaseUnit::Day)
                | (BaseUnit::Week, BaseUnit::Week)
                | (BaseUnit::Month, BaseUnit::Month)
                | (BaseUnit::Year, BaseUnit::Year) => h % c == 0,
                (BaseUnit::Day, BaseUnit::Week | BaseUnit::Month | BaseUnit::Year) => c == 1,
                (BaseUnit::Month, BaseUnit::Year) => 12 * h % c == 0,
                _ => false,
            }
        }
    }
}

/// Whether `view` holds the whole trading window rather than the regular one.
fn whole_window(view: EquitySession) -> bool {
    matches!(view, EquitySession::Extended | EquitySession::H24)
}

/// `date`'s close: the extended close in a whole-window view or on a Globex
/// calendar, else the RTH close. `None` on a day the calendar does not trade.
fn day_close(
    cal: SessionCalendar,
    date: Date,
    view: EquitySession,
    lag: CloseLag,
) -> Option<Timestamp> {
    if whole_window(view) || cal.globex().is_some() {
        calendar::hours(cal, date).map(|(_, close)| close)
    } else {
        cal.session_lagging(date, lag).map(|s| s.close)
    }
}

/// The UTC calendar date of a unix-seconds timestamp (no timezone conversion —
/// direct UTC date read per the canonical-bar invariant); `None` past jiff's
/// range, which bar times (i64 microseconds) can exceed.
fn utc_date(time_utc_secs: i64) -> Option<Date> {
    Some(
        Timestamp::from_second(time_utc_secs)
            .ok()?
            .to_zoned_datetime(TimeZone::UTC)
            .date(),
    )
}

/// `date` as `yyyymmdd`, the session date bars and indicators carry.
#[must_use]
pub fn yyyymmdd(date: Date) -> f64 {
    f64::from(date.year()) * 10_000.0 + f64::from(date.month()) * 100.0 + f64::from(date.day())
}

/// One trading day's boundary instants plus its own New York calendar date.
#[derive(Debug, Clone, Copy)]
struct DayRow {
    bounds: DayBoundaries,
    date_yyyymmdd: f64,
}

/// Find the trading day (within `days`) whose ETH window intersects
/// `[span_start, span_end)`. Two can intersect only on a Globex calendar,
/// where a wide bar crosses the hour between one day's close and the next
/// open; the strictly larger overlap wins and an exact tie keeps the
/// earliest-found day.
fn find_matching_day(days: &[Option<DayRow>; 3], span_start: i64, span_end: i64) -> Option<DayRow> {
    let mut best: Option<(DayRow, i64)> = None;
    for row in days {
        let Some(row) = *row else { continue };
        let overlap_start = span_start.max(row.bounds.eth_open_utc);
        let overlap_end = span_end.min(row.bounds.eth_close_utc);
        if overlap_start < overlap_end {
            let overlap = overlap_end - overlap_start;
            if best.is_none_or(|(_, held)| overlap > held) {
                best = Some((row, overlap));
            }
        }
    }
    best.map(|(row, _)| row)
}

/// Classify a bar's ETH-clipped span against a trading day's RTH legs.
/// `NaN` when RTH isn't modeled for this venue (both legs `None`) or the
/// clipped span straddles a phase boundary.
fn classify_phase(day: DayBoundaries, span_start: i64, span_end: i64) -> f64 {
    let (Some(rth_open), Some(rth_close)) = (day.rth_open_utc, day.rth_close_utc) else {
        return f64::NAN;
    };

    let clip_start = span_start.max(day.eth_open_utc);
    let clip_end = span_end.min(day.eth_close_utc);

    if clip_start >= clip_end {
        // The bar's span doesn't actually overlap this day's ETH window —
        // `find_matching_day` should never hand us a non-overlapping day.
        return f64::NAN;
    }

    if clip_end <= rth_open {
        0.0
    } else if clip_start >= rth_open && clip_end <= rth_close {
        1.0
    } else if clip_start >= rth_close {
        2.0
    } else {
        // Straddles a phase boundary — date stays valid, phase does not.
        f64::NAN
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use EquitySession::{Extended, H24, Regular};
    use chrono::{Datelike, NaiveDate, NaiveTime, Timelike};

    fn ny_secs(day: NaiveDate, time: NaiveTime) -> i64 {
        jiff::civil::date(day.year() as i16, day.month() as i8, day.day() as i8)
            .at(time.hour() as i8, time.minute() as i8, 0, 0)
            .in_tz("America/New_York")
            .unwrap()
            .timestamp()
            .as_second()
    }

    fn et_secs(year: i32, month: u32, day: u32, hour: u32, min: u32) -> i64 {
        let day = NaiveDate::from_ymd_opt(year, month, day).unwrap();
        ny_secs(day, NaiveTime::from_hms_opt(hour, min, 0).unwrap())
    }

    fn us_spec() -> SessionSpec {
        SessionSpec::US
    }

    fn ymd_f64(y: i32, m: u32, d: u32) -> f64 {
        f64::from(y) * 10_000.0 + f64::from(m) * 100.0 + f64::from(d)
    }

    fn utc_secs(y: i32, m: u32, d: u32, h: u32, min: u32) -> i64 {
        NaiveDate::from_ymd_opt(y, m, d)
            .unwrap()
            .and_hms_opt(h, min, 0)
            .unwrap()
            .and_utc()
            .timestamp()
    }

    /// A [`Session`]'s date, phase, regular open and `opens`, `NaN` read as `None`.
    type Read = (Option<f64>, Option<f64>, Option<f64>, bool);

    const NOWHERE: Read = (None, None, None, false);

    fn read(s: Session) -> Read {
        let number = |x: f64| (!x.is_nan()).then_some(x);
        (
            number(s.date),
            number(s.phase),
            number(s.regular_open),
            s.opens,
        )
    }

    /// A bar of the trading day `(y, m, d)`, whose regular session opens 09:30 ET.
    fn of_day((y, m, d): (i32, u32, u32), phase: Option<f64>, opens: bool) -> Read {
        let regular_open = et_secs(y, m, d, 9, 30) as f64;
        (Some(ymd_f64(y, m, d)), phase, Some(regular_open), opens)
    }

    /// One `Sessions` a span, held from day to day, the second before the first.
    #[test]
    fn each_bar_of_a_day_reads_its_date_its_phase_and_the_scheduled_open() {
        for span in [60, 300, 900, 1800] {
            let mut sessions = Sessions::new(us_spec());
            for (case, day, rth_close, eth_close) in [
                ("a Tuesday", (2026, 4, 14), 16, 20),
                ("a half day", (2025, 11, 28), 13, 17),
                ("the Monday after spring forward", (2026, 3, 9), 16, 20),
                ("the Monday after fall back", (2026, 11, 2), 16, 20),
            ] {
                let at = |hour, min| et_secs(day.0, day.1, day.2, hour, min);
                let (first, regular) = (at(4, 0), at(9, 30));
                let (rth_close, eth_close) = (at(rth_close, 0), at(eth_close, 0));
                for i in 0..16 * 3600 / span {
                    let time = first + i * span;
                    let phase = if time < regular {
                        0.0
                    } else if time < rth_close {
                        1.0
                    } else {
                        2.0
                    };
                    let want = if time < eth_close {
                        of_day(day, Some(phase), i == 0)
                    } else {
                        NOWHERE
                    };
                    let got = read(sessions.classify(time, span));
                    assert_eq!(got, want, "{case}, {span}s bar {i}");
                }
                assert!(
                    sessions.classify(first, span).opens,
                    "{case}, {span}s: back at the first bar"
                );
            }
        }
    }

    #[test]
    fn an_intraday_bar_reads_the_trading_day_its_span_meets_and_none_where_none_does() {
        const TUESDAY: (i32, u32, u32) = (2026, 4, 14);
        const FRIDAY: (i32, u32, u32) = (2026, 4, 10);
        const MONDAY: (i32, u32, u32) = (2026, 4, 13);
        let tuesday = |hour, min| et_secs(2026, 4, 14, hour, min);
        let friday_last = et_secs(2026, 4, 10, 19, 59);
        let monday_first = et_secs(2026, 4, 13, 4, 0);
        let half_day = |hour, min| et_secs(2025, 11, 28, hour, min);
        for (case, spec, span, bars) in [
            (
                "a lone bar in regular hours",
                us_spec(),
                60,
                &[(tuesday(10, 0), of_day(TUESDAY, Some(1.0), false))][..],
            ),
            (
                "bars either side of a weekend",
                us_spec(),
                60,
                &[
                    (friday_last - 120, of_day(FRIDAY, Some(2.0), false)),
                    (friday_last - 60, of_day(FRIDAY, Some(2.0), false)),
                    (friday_last, of_day(FRIDAY, Some(2.0), false)),
                    (monday_first, of_day(MONDAY, Some(0.0), true)),
                    (monday_first + 60, of_day(MONDAY, Some(0.0), false)),
                    (monday_first + 120, of_day(MONDAY, Some(0.0), false)),
                ],
            ),
            (
                "an hour across the regular open, no one phase",
                us_spec(),
                3600,
                &[
                    (tuesday(8, 0), of_day(TUESDAY, Some(0.0), false)),
                    (tuesday(9, 0), of_day(TUESDAY, None, false)),
                    (tuesday(10, 0), of_day(TUESDAY, Some(1.0), false)),
                ],
            ),
            (
                "an hour that holds the 04:00 open",
                us_spec(),
                3600,
                &[(tuesday(3, 30), of_day(TUESDAY, Some(0.0), true))],
            ),
            (
                "four hours from 08:00 UTC, an hour before the 04:00 EST open",
                us_spec(),
                4 * 3600,
                &[
                    (
                        et_secs(2026, 1, 20, 3, 0),
                        of_day((2026, 1, 20), Some(0.0), true),
                    ),
                    (
                        et_secs(2026, 1, 20, 7, 0),
                        of_day((2026, 1, 20), None, false),
                    ),
                ],
            ),
            (
                "09:30 ET in UTC before and after spring forward",
                us_spec(),
                60,
                &[
                    (
                        et_secs(2024, 3, 8, 10, 0),
                        (
                            Some(ymd_f64(2024, 3, 8)),
                            Some(1.0),
                            Some(utc_secs(2024, 3, 8, 14, 30) as f64),
                            false,
                        ),
                    ),
                    (
                        et_secs(2024, 3, 11, 4, 0),
                        (
                            Some(ymd_f64(2024, 3, 11)),
                            Some(0.0),
                            Some(utc_secs(2024, 3, 11, 13, 30) as f64),
                            true,
                        ),
                    ),
                ],
            ),
            (
                "a half day past its 17:00 close",
                us_spec(),
                5400,
                &[
                    (half_day(17, 0), NOWHERE),
                    (half_day(18, 30), NOWHERE),
                    (half_day(19, 59), NOWHERE),
                ],
            ),
            (
                "Memorial Day",
                us_spec(),
                60,
                &[(et_secs(2026, 5, 25, 10, 30), NOWHERE)],
            ),
            (
                "a Saturday",
                us_spec(),
                60,
                &[(et_secs(2026, 4, 18, 12, 0), NOWHERE)],
            ),
            (
                "a Globex future's Sunday evening, Monday's session",
                spec("future:ESZ26"),
                300,
                &[
                    (
                        et_secs(2026, 10, 18, 18, 0),
                        of_day((2026, 10, 19), Some(0.0), true),
                    ),
                    (
                        et_secs(2026, 10, 18, 18, 5),
                        of_day((2026, 10, 19), Some(0.0), false),
                    ),
                ],
            ),
            (
                "CME bitcoin's Friday evening, open since 17:02 as Monday's session",
                spec("continuous:MBT.c.0"),
                3600,
                &[(
                    et_secs(2026, 10, 23, 18, 0),
                    of_day((2026, 10, 26), Some(0.0), false),
                )],
            ),
        ] {
            let mut sessions = Sessions::new(spec);
            for (i, &(time, want)) in bars.iter().enumerate() {
                assert_eq!(read(sessions.classify(time, span)), want, "{case}: bar {i}");
            }
        }
    }

    #[test]
    fn a_daily_or_wider_bar_and_a_24_hour_symbols_bar_read_their_utc_date_and_phase_one() {
        for (case, spec, span, bars) in [
            (
                "daily",
                us_spec(),
                86_400,
                &[((2026, 4, 14), 0, true), ((2026, 4, 15), 0, true)][..],
            ),
            (
                "weekly",
                us_spec(),
                7 * 86_400,
                &[
                    ((2026, 4, 6), 0, true),
                    ((2026, 4, 13), 0, true),
                    ((2026, 4, 20), 0, true),
                    ((2026, 4, 27), 0, true),
                ],
            ),
            (
                "hourly, around the clock",
                spec("crypto:BTC/USD"),
                3600,
                &[((2026, 10, 22), 0, true), ((2026, 10, 22), 1, false)],
            ),
        ] {
            let mut sessions = Sessions::new(spec);
            for &((y, m, d), hour, opens) in bars {
                assert_eq!(
                    read(sessions.classify(utc_secs(y, m, d, hour, 0), span)),
                    (Some(ymd_f64(y, m, d)), Some(1.0), None, opens),
                    "{case}: {y}-{m}-{d} {hour}:00Z"
                );
            }
        }
    }

    // ── Per-symbol calendars ─────────────────────────────────────────────

    #[test]
    fn calendars_keep_one_sessions_per_item() {
        let mut calendars = Calendars::default();
        let time = utc_secs(2026, 10, 18, 22, 0); // Sun 18:00 EDT
        let mut of = |item: &str| {
            let item: taji_brokerage::Subject = item.parse().expect(item);
            calendars.of(&item, Regular).classify(time, 300).date
        };
        assert_eq!(of("future:ESZ26"), ymd_f64(2026, 10, 19));
        assert!(of("equity:AAPL").is_nan());
        assert_eq!(of("crypto:BTC/USD"), ymd_f64(2026, 10, 18));
    }

    /// An index's regular hours run to 16:10 ET, an index or ETF option's to
    /// 16:15, a single stock's option's to 16:00: the 16:00 bar is regular
    /// where its session still holds it, post where not.
    #[test]
    fn a_late_close_is_regular_to_its_own_close() {
        let phase = |item: &str, hour, minute| {
            let mut sessions = Sessions::new(spec(item));
            sessions
                .classify(et_secs(2026, 11, 5, hour, minute), 300)
                .phase
        };
        assert_eq!(phase("index:$SPX", 16, 5), 1.0);
        assert_eq!(phase("index:$SPX", 16, 10), 2.0);
        assert_eq!(phase("option:SPXW261106C07000000", 16, 10), 1.0);
        assert_eq!(phase("option:SPY261106C00700000", 16, 10), 1.0);
        assert_eq!(phase("option:SPY261106C00700000", 16, 15), 2.0);
        assert_eq!(phase("option:AAPL261106C00200000", 16, 0), 2.0);
        assert_eq!(phase("equity:AAPL", 16, 0), 2.0);
        let day = utc_secs(2026, 11, 5, 0, 0);
        assert_eq!(
            end_of("index:$SPX", day, Timeframe::Daily, Regular),
            et_secs(2026, 11, 5, 16, 10)
        );
        assert_eq!(
            end_of("option:SPXW261106C07000000", day, Timeframe::Daily, Regular),
            et_secs(2026, 11, 5, 16, 15)
        );
        assert_eq!(
            end_of(
                "index:$SPX",
                utc_secs(2025, 12, 24, 0, 0),
                Timeframe::Daily,
                Regular
            ),
            et_secs(2025, 12, 24, 13, 0),
            "an equity half day"
        );
        for view in [Extended, H24] {
            let mut sessions =
                Sessions::new(SessionSpec::viewed(&"index:$SPX".parse().unwrap(), view));
            assert_eq!(
                sessions.classify(et_secs(2026, 11, 5, 16, 5), 300).phase,
                1.0
            );
            assert_eq!(
                sessions.bar_end(utc_secs(2026, 11, 5, 0, 0), Timeframe::Daily),
                et_secs(2026, 11, 5, 16, 10),
                "{view:?}"
            );
        }
        assert_eq!(
            end_of("index:$SPX", et_secs(2026, 11, 5, 16, 5), M5, Regular),
            et_secs(2026, 11, 5, 16, 10)
        );
    }

    // ── bar_end ──────────────────────────────────────────────────────────

    fn spec(item: &str) -> SessionSpec {
        SessionSpec::of_item(&item.parse().expect("an item"))
    }

    const M5: Timeframe = Timeframe::FiveMinute;
    const H1: Timeframe = Timeframe::OneHour;

    fn end_of(item: &str, time: i64, tf: Timeframe, view: EquitySession) -> i64 {
        let spec = SessionSpec::viewed(&item.parse().expect("an item"), view);
        Sessions::new(spec).bar_end(time, tf)
    }

    #[test]
    fn an_intraday_bar_ends_at_its_span_or_its_session_windows_close() {
        let tue = |hour, min| et_secs(2026, 10, 20, hour, min);
        let early = |hour, min| et_secs(2026, 11, 27, hour, min);
        let (saturday, midnight) = (et_secs(2026, 10, 17, 12, 0), utc_secs(2026, 10, 22, 0, 0));
        let (stock, crude) = ("equity:AAPL", "future:CLZ26");
        for (case, item, time, tf, view, want) in [
            (
                "24h, the last extended hour",
                stock,
                tue(19, 0),
                H1,
                H24,
                tue(20, 0),
            ),
            (
                "24h, into the night",
                stock,
                tue(20, 0),
                H1,
                H24,
                tue(21, 0),
            ),
            (
                "24h, across 16:00",
                stock,
                tue(15, 30),
                H1,
                H24,
                tue(16, 30),
            ),
            (
                "regular, across 16:00",
                stock,
                tue(15, 30),
                H1,
                Regular,
                tue(16, 0),
            ),
            (
                "regular, up to 16:00",
                stock,
                tue(15, 55),
                M5,
                Regular,
                tue(16, 0),
            ),
            (
                "regular, inside",
                stock,
                tue(10, 0),
                H1,
                Regular,
                tue(11, 0),
            ),
            (
                "an early close, 5m",
                stock,
                early(12, 55),
                M5,
                Regular,
                early(13, 0),
            ),
            (
                "an early close, 1h",
                stock,
                early(12, 30),
                H1,
                Regular,
                early(13, 0),
            ),
            (
                "an early extended close",
                stock,
                early(16, 55),
                M5,
                Extended,
                early(17, 0),
            ),
            (
                "the extended close",
                stock,
                tue(19, 55),
                M5,
                Extended,
                tue(20, 0),
            ),
            (
                "after hours in the regular view",
                stock,
                tue(17, 0),
                H1,
                Regular,
                tue(18, 0),
            ),
            ("a Saturday", stock, saturday, H1, Extended, saturday + 3600),
            (
                "crude's 16:15 regular close",
                crude,
                tue(16, 0),
                H1,
                Regular,
                tue(16, 15),
            ),
            (
                "crude's Globex close",
                crude,
                tue(16, 0),
                H1,
                Extended,
                tue(17, 0),
            ),
            (
                "around the clock",
                "crypto:BTC/USD",
                midnight,
                H1,
                Regular,
                midnight + 3600,
            ),
            (
                "the close in UTC the Monday after spring forward",
                stock,
                et_secs(2026, 3, 9, 15, 55),
                M5,
                Regular,
                utc_secs(2026, 3, 9, 20, 0),
            ),
        ] {
            assert_eq!(end_of(item, time, tf, view), want, "{case}");
        }
    }

    #[test]
    fn the_equity_24_hour_day_opens_at_2000_and_dates_the_night_to_the_next_session() {
        let view = |v| Sessions::new(SessionSpec::viewed(&"equity:AAPL".parse().unwrap(), v));
        // Sunday 2026-10-18 20:00 ET opens Monday's 24h day.
        let night = et_secs(2026, 10, 18, 20, 0);
        let h24 = view(H24).classify(night, 300);
        assert_eq!(h24.date, ymd_f64(2026, 10, 19));
        assert_eq!(h24.phase, 0.0);
        assert!(h24.opens);
        let small_hours = view(H24).classify(et_secs(2026, 10, 19, 3, 55), 300);
        assert_eq!(small_hours.date, ymd_f64(2026, 10, 19));
        assert!(!small_hours.opens);
        let four = view(H24).classify(et_secs(2026, 10, 19, 4, 0), 300);
        assert_eq!(four.date, ymd_f64(2026, 10, 19));
        assert!(!four.opens);
        // The extended view has no bar there; it opens at 04:00.
        assert!(view(Extended).classify(night, 300).date.is_nan());
        assert!(
            view(Extended)
                .classify(et_secs(2026, 10, 19, 4, 0), 300)
                .opens
        );
        // Monday 19:55 is Monday's, 20:00 opens Tuesday's.
        let mon = view(H24).classify(et_secs(2026, 10, 19, 19, 55), 300);
        assert_eq!(mon.date, ymd_f64(2026, 10, 19));
        let tue = view(H24).classify(et_secs(2026, 10, 19, 20, 0), 300);
        assert_eq!(tue.date, ymd_f64(2026, 10, 20));
        assert!(tue.opens);
        // Friday night belongs to no session.
        assert!(
            view(H24)
                .classify(et_secs(2026, 10, 23, 20, 0), 300)
                .date
                .is_nan()
        );
    }

    #[test]
    fn a_daily_or_coarser_bar_ends_at_its_periods_last_close_or_unclipped_with_none() {
        use Timeframe::{Daily, Monthly, Weekly, Yearly};
        let two_days = Timeframe::multi(2, BaseUnit::Day);
        let utc = |y, m, d| utc_secs(y, m, d, 0, 0);
        let thursday = |hour| et_secs(2026, 4, 2, hour, 0);
        let (stock, coin) = ("equity:AAPL", "crypto:BTC/USD");
        for (case, item, time, tf, view, want) in [
            (
                "a day",
                stock,
                utc(2026, 4, 2),
                Daily,
                Regular,
                thursday(16),
            ),
            (
                "a day, extended",
                stock,
                utc(2026, 4, 2),
                Daily,
                Extended,
                thursday(20),
            ),
            // Good Friday 2026-04-03 is shut: the week ends Thursday.
            (
                "a short week",
                stock,
                utc(2026, 3, 30),
                Weekly,
                Regular,
                thursday(16),
            ),
            (
                "a short week, extended",
                stock,
                utc(2026, 3, 30),
                Weekly,
                Extended,
                thursday(20),
            ),
            (
                "a month",
                stock,
                utc(2025, 12, 1),
                Monthly,
                Regular,
                et_secs(2025, 12, 31, 16, 0),
            ),
            (
                "a year",
                stock,
                utc(2025, 1, 1),
                Yearly,
                Regular,
                et_secs(2025, 12, 31, 16, 0),
            ),
            (
                "two days",
                stock,
                utc(2026, 4, 1),
                two_days,
                Regular,
                thursday(16),
            ),
            (
                "a Globex week",
                "future:CLZ26",
                utc(2026, 10, 19),
                Weekly,
                Regular,
                et_secs(2026, 10, 23, 17, 0),
            ),
            (
                "a Saturday, no trading day",
                stock,
                utc(2026, 4, 4),
                Daily,
                Regular,
                utc(2026, 4, 4) + 86_400,
            ),
            (
                "a 24-hour day",
                coin,
                utc(2026, 10, 22),
                Daily,
                Regular,
                utc(2026, 10, 23),
            ),
            (
                "a 24-hour month",
                coin,
                utc(2026, 2, 1),
                Monthly,
                Regular,
                utc(2026, 3, 1),
            ),
        ] {
            assert_eq!(end_of(item, time, tf, view), want, "{case}");
        }
    }

    #[test]
    fn nests_by_the_calendar() {
        let tf = |w: &str| Timeframe::from_word(w).unwrap();
        let none = SessionSpec {
            calendar: None,
            view: Regular,
            lag: CloseLag::NONE,
        };
        let globex = spec("future:CLZ26");
        for (spec, chart, higher, regular, want) in [
            (us_spec(), "5m", "1h", true, true),
            (us_spec(), "7m", "1h", true, false),
            (us_spec(), "1h", "1h", true, true),
            (us_spec(), "2h", "1h", true, false),
            (us_spec(), "5m", "D", true, true),
            (us_spec(), "7m", "W", true, true),
            (us_spec(), "5m", "D", false, false),
            (globex, "5m", "D", false, true),
            (none, "4h", "D", true, true),
            (none, "7m", "D", true, false),
            (us_spec(), "D", "1h", true, false),
            (us_spec(), "D", "W", true, true),
            (us_spec(), "D", "D", true, true),
            (us_spec(), "2D", "W", true, false),
            (us_spec(), "W", "M", true, false),
            (us_spec(), "W", "2W", true, true),
            (us_spec(), "M", "3M", true, true),
            (us_spec(), "M", "Y", true, true),
            (us_spec(), "5M", "Y", true, false),
        ] {
            assert_eq!(
                nests(spec, tf(chart), tf(higher), regular),
                want,
                "{chart} in {higher}, regular {regular}"
            );
        }
    }

    /// One `Sessions` held across bars, as a pass holds it, answers every
    /// bar's session and end as a fresh one does, bit for bit: in time order
    /// over two DST Mondays, a half day, a holiday and weekends, from 1m to
    /// 4h bars on a stock, a Globex future and a CME coin, and stepping back.
    #[test]
    fn a_held_sessions_answers_each_bar_as_a_fresh_one() {
        let mut times: Vec<i64> = [(2026, 3, 6), (2026, 11, 2), (2026, 11, 26), (2026, 11, 27)]
            .into_iter()
            .flat_map(|(y, m, d)| {
                let start = utc_secs(y, m, d, 0, 0) - 3 * 86_400;
                (0..6 * 288).map(move |i| start + i * 300)
            })
            .collect();
        times.extend([utc_secs(2026, 11, 27, 18, 0), utc_secs(2026, 3, 9, 13, 30)]);
        for (item, view) in ["equity:AAPL", "future:ESZ26", "crypto:BTC/USD"]
            .into_iter()
            .flat_map(|item| [Regular, Extended, H24].map(|view| (item, view)))
        {
            let spec = SessionSpec::viewed(&item.parse().expect("an item"), view);
            let mut held = Sessions::new(spec);
            for tf in [
                Timeframe::OneMinute,
                Timeframe::FiveMinute,
                Timeframe::OneHour,
                Timeframe::FourHour,
            ] {
                let span = tf.seconds();
                for &time in &times {
                    let fresh = Sessions::new(spec).classify(time, span);
                    let got = held.classify(time, span);
                    let bits = |s: Session| {
                        (
                            s.date.to_bits(),
                            s.phase.to_bits(),
                            s.regular_open.to_bits(),
                            s.opens,
                        )
                    };
                    assert_eq!(bits(got), bits(fresh), "{item} {view:?} {span} {time}");
                    assert_eq!(
                        held.bar_end(time, tf),
                        Sessions::new(spec).bar_end(time, tf),
                        "{item} {view:?} {span} {time}"
                    );
                }
            }
        }
    }

    /// A bar time past jiff's year 9999 is a bar the classifier cannot place, not a panic.
    #[test]
    fn a_bar_time_past_year_9999_is_unclassifiable_not_a_panic() {
        let past = i64::MAX / 1_000_000;
        let nan = |s: Session| s.date.is_nan() && s.phase.is_nan() && s.regular_open.is_nan();
        for (spec, span) in [
            (us_spec(), 60),
            (us_spec(), DAILY_PERIOD_THRESHOLD_SECS),
            (
                SessionSpec {
                    calendar: None,
                    ..us_spec()
                },
                60,
            ),
            (
                SessionSpec {
                    calendar: None,
                    ..us_spec()
                },
                DAILY_PERIOD_THRESHOLD_SECS,
            ),
        ] {
            let mut sessions = Sessions::new(spec);
            let got = sessions.classify(past, span);
            assert!(nan(got) && !got.opens, "{spec:?} {span}: {got:?}");
            assert!(nan(sessions.classify(-past, span)), "{spec:?} {span}");
            for tf in [M5, Timeframe::Daily] {
                assert_eq!(
                    sessions.bar_end(past, tf),
                    past + tf.seconds(),
                    "{spec:?} {tf:?}"
                );
            }
        }
    }
}
