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
//! 1. The bar period is the span passed to `classify`; for a slice it is the
//!    median of positive consecutive-`time` deltas (a single bar, or no
//!    positive deltas at all, defaults to 60 s — arbitrary but harmless: the
//!    daily+ branch only triggers at `period >= 86_400`, so a 60 s default
//!    never misclassifies a lone bar into the daily branch).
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
    /// Fallback bar period (seconds) when the median-delta inference can't
    /// produce one (empty-deltas / single-bar fixture). Arbitrary but harmless —
    /// see module doc point 1.
    const DEFAULT_PERIOD_SECS: i64 = 60;

    /// The host-resolved per-bar context columns, parallel to the input bars.
    /// `NaN` marks a bar the resolver could not classify.
    #[derive(Debug, Clone, PartialEq)]
    struct SessionColumns {
        date: Vec<f64>,
        phase: Vec<f64>,
        regular_open: Vec<f64>,
    }

    /// Resolve the session columns for every bar in `bars`, at the period
    /// inferred from their spacing.
    fn resolve_session_columns(bars: &[Bar], spec: &SessionSpec) -> SessionColumns {
        let period = infer_period_secs(bars);
        let mut sessions = Sessions::new(*spec);
        let mut cols = SessionColumns {
            date: Vec::with_capacity(bars.len()),
            phase: Vec::with_capacity(bars.len()),
            regular_open: Vec::with_capacity(bars.len()),
        };
        for bar in bars {
            let s = sessions.classify(bar.time, period);
            cols.date.push(s.date);
            cols.phase.push(s.phase);
            cols.regular_open.push(s.regular_open);
        }
        cols
    }

    /// Median of positive consecutive-`time` deltas; `DEFAULT_PERIOD_SECS` when
    /// there are none (single bar, or a degenerate fixture with no forward
    /// progress).
    fn infer_period_secs(bars: &[Bar]) -> i64 {
        let mut deltas: Vec<i64> = bars
            .windows(2)
            .map(|w| w[1].time - w[0].time)
            .filter(|&d| d > 0)
            .collect();
        if deltas.is_empty() {
            return DEFAULT_PERIOD_SECS;
        }
        deltas.sort_unstable();
        deltas[deltas.len() / 2]
    }
    use super::*;
    use EquitySession::{Extended, H24, Regular};
    use chrono::{Datelike, NaiveDate, NaiveTime, Timelike};
    use taji_chart_objects::Bar;
    use taji_types::calendar::{ExchangeCalendar, MarketDay, UsEquitiesCalendar};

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

    fn bar(time: i64) -> Bar {
        Bar {
            time,
            open: 1.0,
            high: 1.0,
            low: 1.0,
            close: 1.0,
            volume: 1.0,
        }
    }

    fn us_spec() -> SessionSpec {
        SessionSpec::US
    }

    fn ymd_f64(y: i32, m: u32, d: u32) -> f64 {
        f64::from(y) * 10_000.0 + f64::from(m) * 100.0 + f64::from(d)
    }

    // ── Empty / degenerate ───────────────────────────────────────────────

    #[test]
    fn empty_bars_yields_empty_columns() {
        let cols = resolve_session_columns(&[], &us_spec());
        assert!(cols.date.is_empty());
        assert!(cols.phase.is_empty());
    }

    #[test]
    fn single_bar_defaults_to_60s_period_and_classifies() {
        // Tuesday 10:00 ET — solid RTH, single 1m-shaped bar.
        let bars = vec![bar(et_secs(2026, 4, 14, 10, 0))];
        let cols = resolve_session_columns(&bars, &us_spec());
        assert_eq!(cols.date[0], ymd_f64(2026, 4, 14));
        assert_eq!(cols.phase[0], 1.0);
    }

    // ── 1m full EDT day ────────────────────────────────────────────────────

    #[test]
    fn full_1m_day_all_bars_classify_with_correct_phase_transitions() {
        // Tuesday 2026-04-14 (EDT) — one bar every minute from 04:00 to
        // 19:59 ET inclusive (last bar of the session).
        let start = et_secs(2026, 4, 14, 4, 0);
        let bars: Vec<Bar> = (0..(16 * 60)).map(|i| bar(start + i * 60)).collect();
        let cols = resolve_session_columns(&bars, &us_spec());

        for (i, b) in bars.iter().enumerate() {
            assert_eq!(
                cols.date[i],
                ymd_f64(2026, 4, 14),
                "bar {i} at time {} should classify to 2026-04-14",
                b.time
            );
        }

        // Phase transitions exactly at 09:30 and 16:00 ET.
        let premarket_open_idx = 0usize; // 04:00 ET
        let last_premarket_idx = ((9 * 60 + 30) - 4 * 60) - 1; // bar at 09:29
        let rth_open_idx = last_premarket_idx + 1; // bar at 09:30
        let last_rth_idx = ((16 * 60) - 4 * 60) - 1; // bar at 15:59
        let post_open_idx = last_rth_idx + 1; // bar at 16:00
        let last_post_idx = bars.len() - 1; // bar at 19:59

        assert_eq!(cols.phase[premarket_open_idx], 0.0);
        assert_eq!(cols.phase[last_premarket_idx], 0.0);
        assert_eq!(cols.phase[rth_open_idx], 1.0);
        assert_eq!(cols.phase[last_rth_idx], 1.0);
        assert_eq!(cols.phase[post_open_idx], 2.0);
        assert_eq!(cols.phase[last_post_idx], 2.0);
    }

    // ── DST transitions ──────────────────────────────────────────────────

    #[test]
    fn dst_spring_forward_monday_classifies_correctly() {
        // Monday 2026-03-09 — first trading day after spring-forward (EDT).
        let start = et_secs(2026, 3, 9, 4, 0);
        let bars: Vec<Bar> = (0..(16 * 60)).map(|i| bar(start + i * 60)).collect();
        let cols = resolve_session_columns(&bars, &us_spec());
        for d in &cols.date {
            assert_eq!(*d, ymd_f64(2026, 3, 9));
        }
        // Spot-check phase at a known RTH bar (10:30 ET).
        let idx = ((10 * 60 + 30) - 4 * 60) as usize;
        assert_eq!(cols.phase[idx], 1.0);
    }

    #[test]
    fn dst_fall_back_monday_classifies_correctly() {
        // Monday 2026-11-02 — first trading day after fall-back (EST).
        let start = et_secs(2026, 11, 2, 4, 0);
        let bars: Vec<Bar> = (0..(16 * 60)).map(|i| bar(start + i * 60)).collect();
        let cols = resolve_session_columns(&bars, &us_spec());
        for d in &cols.date {
            assert_eq!(*d, ymd_f64(2026, 11, 2));
        }
        let idx = ((10 * 60 + 30) - 4 * 60) as usize;
        assert_eq!(cols.phase[idx], 1.0);
    }

    // ── Half-day ─────────────────────────────────────────────────────────

    #[test]
    fn half_day_phase_transitions_at_13_00_et() {
        // 2025-11-28 — day after Thanksgiving, half-day. RTH 09:30-13:00 ET,
        // ETH 04:00-17:00 ET.
        let start = et_secs(2025, 11, 28, 4, 0);
        // One bar per minute from 04:00 to 16:59 ET inclusive (13 hours).
        let bars: Vec<Bar> = (0..(13 * 60)).map(|i| bar(start + i * 60)).collect();
        let cols = resolve_session_columns(&bars, &us_spec());

        let last_rth_idx = ((13 * 60) - 4 * 60) - 1; // bar at 12:59
        let post_open_idx = last_rth_idx + 1; // bar at 13:00
        assert_eq!(cols.phase[last_rth_idx], 1.0);
        assert_eq!(cols.phase[post_open_idx], 2.0);

        // Every bar in [04:00, 17:00) classifies (both columns valid).
        for (i, d) in cols.date.iter().enumerate() {
            assert!(!d.is_nan(), "bar {i} date should classify on a half-day");
            assert!(
                !cols.phase[i].is_nan(),
                "bar {i} phase should classify on a half-day (no boundary-straddling bar exists \
                 in a 1m series)"
            );
        }
    }

    #[test]
    fn half_day_bars_outside_eth_window_are_unclassifiable() {
        // Bars 17:00-20:00 ET on the half-day don't exist upstream, but if
        // constructed they fall outside ETH (close is 17:00 exclusive) and
        // must classify to NaN on both columns.
        let bars = vec![
            bar(et_secs(2025, 11, 28, 17, 0)),
            bar(et_secs(2025, 11, 28, 18, 30)),
            bar(et_secs(2025, 11, 28, 19, 59)),
        ];
        let cols = resolve_session_columns(&bars, &us_spec());
        for i in 0..bars.len() {
            assert!(cols.date[i].is_nan(), "bar {i} date should be NaN");
            assert!(cols.phase[i].is_nan(), "bar {i} phase should be NaN");
        }
    }

    // ── Holiday + weekend gaps ───────────────────────────────────────────

    #[test]
    fn holiday_bar_is_unclassifiable() {
        // Memorial Day 2026 (Mon May 25) at 10:30 ET — full holiday, no
        // trading day exists.
        let bars = vec![bar(et_secs(2026, 5, 25, 10, 30))];
        let cols = resolve_session_columns(&bars, &us_spec());
        assert!(cols.date[0].is_nan());
        assert!(cols.phase[0].is_nan());
    }

    #[test]
    fn weekend_bar_is_unclassifiable() {
        // Saturday 2026-04-18.
        let bars = vec![bar(et_secs(2026, 4, 18, 12, 0))];
        let cols = resolve_session_columns(&bars, &us_spec());
        assert!(cols.date[0].is_nan());
        assert!(cols.phase[0].is_nan());
    }

    #[test]
    fn trading_days_only_bars_skip_weekend_gap_cleanly() {
        // A realistic 1m series: several bars at the Friday close, then
        // several bars at the following Monday's open, with a weekend gap
        // in between. Most deltas are 60s (so the median period is 60s,
        // not the one huge cross-weekend delta) — the gap must not corrupt
        // either neighbor's classification.
        let friday_last = et_secs(2026, 4, 10, 19, 59);
        let monday_first = et_secs(2026, 4, 13, 4, 0);
        let bars = vec![
            bar(friday_last - 120),
            bar(friday_last - 60),
            bar(friday_last),
            bar(monday_first),
            bar(monday_first + 60),
            bar(monday_first + 120),
        ];
        let cols = resolve_session_columns(&bars, &us_spec());
        assert_eq!(cols.date[2], ymd_f64(2026, 4, 10));
        assert_eq!(cols.phase[2], 2.0);
        assert_eq!(cols.date[3], ymd_f64(2026, 4, 13));
        assert_eq!(cols.phase[3], 0.0);
    }

    // ── 1h EDT straddle ──────────────────────────────────────────────────

    #[test]
    fn one_hour_bar_straddling_rth_open_is_phase_nan_date_valid() {
        // 13:00 UTC = 09:00-10:00 ET (EDT, UTC-4) on Tue 2026-04-14 — this
        // 1h bar straddles the 09:30 RTH-open boundary.
        let straddle_utc = et_secs(2026, 4, 14, 9, 0);
        let before = straddle_utc - 3600; // 08:00-09:00 ET, clean premarket
        let after = straddle_utc + 3600; // 10:00-11:00 ET, clean RTH
        let bars = vec![bar(before), bar(straddle_utc), bar(after)];
        let cols = resolve_session_columns(&bars, &us_spec());

        // Straddling bar: phase NaN, date valid.
        assert!(
            !cols.date[1].is_nan(),
            "straddling bar's date must stay valid"
        );
        assert_eq!(cols.date[1], ymd_f64(2026, 4, 14));
        assert!(cols.phase[1].is_nan(), "straddling bar's phase must be NaN");

        // Neighbors classify cleanly.
        assert_eq!(cols.phase[0], 0.0);
        assert_eq!(cols.phase[2], 1.0);
    }

    // ── 4h EST session-date case ─────────────────────────────────────────

    #[test]
    fn four_hour_bar_covering_pre_rth_span_gets_valid_date() {
        // A UTC-aligned 4h bucket on a January (EST, UTC-5) trading day: the
        // 08:00 UTC bar covers [08:00, 12:00) UTC = [03:00, 07:00) ET —
        // entirely premarket, and it OPENS before the 04:00 ET ETH open
        // (03:00 ET). The covered-instant rule: the bar's
        // [time, time+period) span still overlaps the ETH window
        // [04:00, 20:00) ET, so `session_date` resolves to that trading day
        // even though the bar's own open precedes ETH open. Two 4h-spaced
        // bars so period inference picks up the 4h (14 400 s) delta.
        let jan_day = NaiveDate::from_ymd_opt(2026, 1, 20).unwrap(); // Tuesday, full session
        assert!(matches!(
            UsEquitiesCalendar::INSTANCE.classify(jan_day),
            MarketDay::FullSession
        ));
        let eth_open_utc = et_secs(2026, 1, 20, 4, 0);
        // 08:00 UTC = 03:00 ET (EST) — one hour before ETH open.
        let bar_start_utc = eth_open_utc - 3600;
        let bars = vec![bar(bar_start_utc), bar(bar_start_utc + 4 * 3600)];
        let cols = resolve_session_columns(&bars, &SessionSpec::US);
        assert!(
            !cols.date[0].is_nan(),
            "covered-instant rule: bar overlapping the ETH window classifies to that day"
        );
        assert_eq!(cols.date[0], ymd_f64(2026, 1, 20));
        // Clipped span is [04:00, 07:00) ET — entirely pre-RTH.
        assert_eq!(cols.phase[0], 0.0);
    }

    // ── Daily branch ─────────────────────────────────────────────────────

    #[test]
    fn daily_bars_resolve_utc_date_and_phase_one() {
        // Canonical daily bar: UTC midnight of the session date.
        use chrono::NaiveDate;
        let d1 = NaiveDate::from_ymd_opt(2026, 4, 14).unwrap();
        let d2 = NaiveDate::from_ymd_opt(2026, 4, 15).unwrap();
        let t1 = d1.and_hms_opt(0, 0, 0).unwrap().and_utc().timestamp();
        let t2 = d2.and_hms_opt(0, 0, 0).unwrap().and_utc().timestamp();
        let bars = vec![bar(t1), bar(t2)];
        let cols = resolve_session_columns(&bars, &us_spec());
        assert_eq!(cols.date[0], ymd_f64(2026, 4, 14));
        assert_eq!(cols.date[1], ymd_f64(2026, 4, 15));
        assert_eq!(cols.phase[0], 1.0);
        assert_eq!(cols.phase[1], 1.0);
    }

    #[test]
    fn weekly_daily_branch_median_delta_over_86400_takes_daily_path() {
        // Weekly-shaped bars (7-day deltas) must also take the daily+
        // branch — no calendar/tz lookup, direct UTC-date read.
        use chrono::NaiveDate;
        let d0 = NaiveDate::from_ymd_opt(2026, 4, 6).unwrap();
        let times: Vec<i64> = (0..4)
            .map(|i| {
                (d0 + chrono::Duration::days(i * 7))
                    .and_hms_opt(0, 0, 0)
                    .unwrap()
                    .and_utc()
                    .timestamp()
            })
            .collect();
        let bars: Vec<Bar> = times.iter().map(|&t| bar(t)).collect();
        let cols = resolve_session_columns(&bars, &us_spec());
        assert!(cols.phase.iter().all(|&p| p == 1.0));
        assert_eq!(cols.date[0], ymd_f64(2026, 4, 6));
    }

    // ── Property: every in-ETH bar on ≤30m classifies both columns ───────

    #[test]
    fn property_every_in_eth_bar_classifies_on_1m_5m_15m_30m_across_multiday_fixture() {
        // Multi-day fixture spanning an ordinary day + a half-day, at each
        // of the four timeframes. Every bar fully inside the ETH window (no
        // period straddles a boundary at these granularities except 09:30
        // is bar-aligned on all of 1/5/15/30m) must classify both columns.
        for period_secs in [60i64, 300, 900, 1800] {
            for (y, m, d) in [(2026, 4, 14), (2025, 11, 28)] {
                let day = NaiveDate::from_ymd_opt(y, m, d).unwrap();
                let (eth_open, eth_close) = UsEquitiesCalendar::INSTANCE
                    .eth_bounds(day)
                    .expect("trading day has ETH bounds");
                let open_utc = ny_secs(day, eth_open);
                let close_utc = ny_secs(day, eth_close);
                let mut bars = Vec::new();
                let mut t = open_utc;
                while t + period_secs <= close_utc {
                    bars.push(bar(t));
                    t += period_secs;
                }
                let cols = resolve_session_columns(&bars, &us_spec());
                for (i, b) in bars.iter().enumerate() {
                    assert!(
                        !cols.date[i].is_nan(),
                        "period={period_secs}s day={y}-{m}-{d} bar {i} at {} date should classify",
                        b.time
                    );
                    assert!(
                        !cols.phase[i].is_nan(),
                        "period={period_secs}s day={y}-{m}-{d} bar {i} at {} phase should \
                         classify (09:30/13:00/16:00 are bar-aligned at ≤30m)",
                        b.time
                    );
                }
            }
        }
    }

    // ── Performance shape (cheap) ────────────────────────────────────────

    #[test]
    fn resolver_completes_on_20k_synthetic_1m_bars_without_panicking() {
        // ~20k 1m bars ≈ ~14 trading days; walk forward minute-by-minute
        // from a known trading-day open, skipping nothing (weekends will
        // simply produce NaN runs, exercising the cursor advance).
        let start = et_secs(2026, 4, 14, 4, 0);
        let bars: Vec<Bar> = (0..20_000).map(|i| bar(start + i * 60)).collect();
        let cols = resolve_session_columns(&bars, &us_spec());
        assert_eq!(cols.date.len(), bars.len());
        assert_eq!(cols.phase.len(), bars.len());
        // Sanity: at least the first bar (a known trading day) classifies.
        assert!(!cols.date[0].is_nan());
        assert_eq!(cols.phase[0], 0.0);
    }

    // ── Sessions::classify ───────────────────────────────────────────────

    fn utc_secs(y: i32, m: u32, d: u32, h: u32, min: u32) -> i64 {
        NaiveDate::from_ymd_opt(y, m, d)
            .unwrap()
            .and_hms_opt(h, min, 0)
            .unwrap()
            .and_utc()
            .timestamp()
    }

    fn same(a: f64, b: f64) -> bool {
        a.to_bits() == b.to_bits() || (a.is_nan() && b.is_nan())
    }

    /// `classify` bar by bar at `span` equals the columns the slice resolver
    /// infers from the same bars.
    fn assert_classify_matches_columns(bars: &[Bar], span: i64, what: &str) {
        let cols = resolve_session_columns(bars, &us_spec());
        let mut sessions = Sessions::new(us_spec());
        for (i, b) in bars.iter().enumerate() {
            let s = sessions.classify(b.time, span);
            assert!(same(s.date, cols.date[i]), "{what} bar {i} date");
            assert!(same(s.phase, cols.phase[i]), "{what} bar {i} phase");
            assert!(
                same(s.regular_open, cols.regular_open[i]),
                "{what} bar {i} regular_open"
            );
        }
    }

    fn session_bars(day: (i32, u32, u32), span: i64, count: i64) -> Vec<Bar> {
        let start = et_secs(day.0, day.1, day.2, 4, 0);
        (0..count).map(|i| bar(start + i * span)).collect()
    }

    #[test]
    fn classify_equals_the_columns_on_the_property_fixture() {
        for span in [60i64, 300, 900, 1800] {
            let mut bars = Vec::new();
            for day in [(2026, 4, 14), (2025, 11, 28)] {
                bars.extend(session_bars(day, span, 16 * 3600 / span));
            }
            assert_classify_matches_columns(&bars, span, &format!("{span}s"));
        }
    }

    #[test]
    fn classify_equals_the_columns_on_both_dst_mondays_the_half_day_and_the_1h_straddle() {
        for day in [(2026, 3, 9), (2026, 11, 2), (2025, 11, 28)] {
            let bars = session_bars(day, 60, 16 * 60);
            assert_classify_matches_columns(&bars, 60, &format!("{day:?}"));
        }
        let straddle = et_secs(2026, 4, 14, 9, 0);
        let bars = vec![bar(straddle - 3600), bar(straddle), bar(straddle + 3600)];
        assert_classify_matches_columns(&bars, 3600, "1h straddle");
    }

    #[test]
    fn classify_across_a_weekend_gap_matches_the_columns() {
        let friday = et_secs(2026, 4, 10, 19, 58);
        let monday = et_secs(2026, 4, 13, 4, 0);
        let bars = vec![bar(friday), bar(friday + 60), bar(monday), bar(monday + 60)];
        assert_classify_matches_columns(&bars, 60, "weekend");
    }

    #[test]
    fn regular_open_follows_the_dst_shift() {
        let mut sessions = Sessions::new(us_spec());
        // Friday 2024-03-08 is EST: 09:30 ET = 14:30Z. Monday 03-11 is EDT: 13:30Z.
        let friday = sessions.classify(et_secs(2024, 3, 8, 10, 0), 60);
        assert_eq!(friday.regular_open, utc_secs(2024, 3, 8, 14, 30) as f64);
        let monday = sessions.classify(et_secs(2024, 3, 11, 4, 0), 60);
        assert_eq!(monday.regular_open, utc_secs(2024, 3, 11, 13, 30) as f64);
    }

    #[test]
    fn opens_only_on_the_eth_open_bar() {
        let mut sessions = Sessions::new(us_spec());
        let bars = session_bars((2026, 4, 14), 900, 16 * 4);
        let opens: Vec<usize> = bars
            .iter()
            .enumerate()
            .filter(|(_, b)| sessions.classify(b.time, 900).opens)
            .map(|(i, _)| i)
            .collect();
        assert_eq!(opens, vec![0]);
        assert!(sessions.classify(et_secs(2026, 4, 14, 4, 0), 900).opens);
    }

    #[test]
    fn opens_on_a_wide_bar_that_holds_the_eth_open() {
        let mut sessions = Sessions::new(us_spec());
        // 03:00-04:00 ET bar does not hold 04:00; 03:30-04:30 does.
        let s = sessions.classify(et_secs(2026, 4, 14, 3, 30), 3600);
        assert!(s.opens);
        assert_eq!(s.date, ymd_f64(2026, 4, 14));
    }

    #[test]
    fn unclassifiable_bar_is_all_nan_and_does_not_open() {
        let s = Sessions::new(us_spec()).classify(et_secs(2026, 4, 18, 12, 0), 60);
        assert!(s.date.is_nan() && s.phase.is_nan() && s.regular_open.is_nan());
        assert!(!s.opens);
    }

    #[test]
    fn daily_bars_open_with_phase_one_and_no_regular_open() {
        let s = Sessions::new(us_spec()).classify(utc_secs(2026, 4, 14, 0, 0), 86_400);
        assert_eq!(s.date, ymd_f64(2026, 4, 14));
        assert_eq!(s.phase, 1.0);
        assert!(s.regular_open.is_nan());
        assert!(s.opens);
    }

    // ── Per-symbol calendars ─────────────────────────────────────────────

    #[test]
    fn a_globex_symbols_sunday_evening_bar_opens_monday() {
        let mut sessions = Sessions::new(spec("future:ESZ26"));
        let first = sessions.classify(et_secs(2026, 10, 18, 18, 0), 300);
        assert_eq!(first.date, ymd_f64(2026, 10, 19));
        assert!(first.opens);
        assert!(!sessions.classify(et_secs(2026, 10, 18, 18, 5), 300).opens);
    }

    /// CME bitcoin trades over the weekend as Monday's session, opening
    /// Friday 17:02 ET.
    #[test]
    fn a_cme_crypto_friday_evening_bar_is_mondays() {
        let mut sessions = Sessions::new(spec("continuous:MBT.c.0"));
        let friday = sessions.classify(et_secs(2026, 10, 23, 18, 0), 3600);
        assert_eq!(friday.date, ymd_f64(2026, 10, 26));
    }

    #[test]
    fn a_24_hour_symbol_has_utc_day_sessions() {
        let mut sessions = Sessions::new(spec("crypto:BTC/USD"));
        let midnight = sessions.classify(utc_secs(2026, 10, 22, 0, 0), 3600);
        assert_eq!(midnight.date, ymd_f64(2026, 10, 22));
        assert!(midnight.opens);
        let later = sessions.classify(utc_secs(2026, 10, 22, 1, 0), 3600);
        assert_eq!(later.date, ymd_f64(2026, 10, 22));
        assert_eq!(later.phase, 1.0);
        assert!(later.regular_open.is_nan());
        assert!(!later.opens);
    }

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
    fn a_24_hour_bar_ends_at_the_next_hour_through_the_night() {
        let seven = et_secs(2026, 10, 20, 19, 0);
        assert_eq!(
            end_of("equity:AAPL", seven, H1, H24),
            et_secs(2026, 10, 20, 20, 0)
        );
        let eight = et_secs(2026, 10, 20, 20, 0);
        assert_eq!(
            end_of("equity:AAPL", eight, H1, H24),
            et_secs(2026, 10, 20, 21, 0)
        );
        let before_close = et_secs(2026, 10, 20, 15, 30);
        assert_eq!(
            end_of("equity:AAPL", before_close, H1, H24),
            et_secs(2026, 10, 20, 16, 30)
        );
        assert_eq!(
            end_of("equity:AAPL", before_close, H1, Regular),
            et_secs(2026, 10, 20, 16, 0)
        );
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
    fn an_intraday_bar_ends_at_the_regular_close() {
        let close = et_secs(2026, 10, 20, 16, 0);
        assert_eq!(
            end_of("equity:AAPL", et_secs(2026, 10, 20, 15, 55), M5, Regular),
            close
        );
        assert_eq!(
            end_of("equity:AAPL", et_secs(2026, 10, 20, 15, 30), H1, Regular),
            close
        );
        let inside = et_secs(2026, 10, 20, 10, 0);
        assert_eq!(end_of("equity:AAPL", inside, H1, Regular), inside + 3600);
    }

    #[test]
    fn an_early_close_clips_regular_and_extended_bars() {
        let day = |h, m| et_secs(2026, 11, 27, h, m);
        assert_eq!(end_of("equity:AAPL", day(12, 55), M5, Regular), day(13, 0));
        assert_eq!(end_of("equity:AAPL", day(12, 30), H1, Regular), day(13, 0));
        assert_eq!(end_of("equity:AAPL", day(16, 55), M5, Extended), day(17, 0));
    }

    #[test]
    fn an_extended_bar_ends_at_the_extended_close() {
        let time = et_secs(2026, 10, 20, 19, 55);
        assert_eq!(
            end_of("equity:AAPL", time, M5, Extended),
            et_secs(2026, 10, 20, 20, 0)
        );
    }

    #[test]
    fn a_bar_outside_every_window_is_unclipped() {
        let time = et_secs(2026, 10, 20, 17, 0);
        assert_eq!(end_of("equity:AAPL", time, H1, Regular), time + 3600);
        let weekend = et_secs(2026, 10, 17, 12, 0);
        assert_eq!(end_of("equity:AAPL", weekend, H1, Extended), weekend + 3600);
    }

    /// Extended, at the Globex close; regular, at crude's 16:15 regular close.
    #[test]
    fn a_globex_bar_ends_at_its_globex_close() {
        let time = et_secs(2026, 10, 20, 16, 0);
        assert_eq!(
            end_of("future:CLZ26", time, H1, Regular),
            et_secs(2026, 10, 20, 16, 15)
        );
        assert_eq!(
            end_of("future:CLZ26", time, H1, Extended),
            et_secs(2026, 10, 20, 17, 0)
        );
    }

    #[test]
    fn a_24_hour_bar_is_unclipped() {
        let time = utc_secs(2026, 10, 22, 0, 0);
        assert_eq!(end_of("crypto:BTC/USD", time, H1, Regular), time + 3600);
    }

    #[test]
    fn the_5m_bar_before_the_close_follows_dst() {
        let time = et_secs(2026, 3, 9, 15, 55);
        assert_eq!(time, utc_secs(2026, 3, 9, 19, 55));
        assert_eq!(
            end_of("equity:AAPL", time, M5, Regular),
            utc_secs(2026, 3, 9, 20, 0)
        );
    }

    #[test]
    fn a_daily_or_coarser_bar_ends_at_its_periods_last_close() {
        let thursday = utc_secs(2026, 4, 2, 0, 0);
        let (close, extended) = (et_secs(2026, 4, 2, 16, 0), et_secs(2026, 4, 2, 20, 0));
        assert_eq!(
            end_of("equity:AAPL", thursday, Timeframe::Daily, Regular),
            close
        );
        assert_eq!(
            end_of("equity:AAPL", thursday, Timeframe::Daily, Extended),
            extended
        );
        // Good Friday 2026-04-03 is shut: the week ends Thursday.
        let week = utc_secs(2026, 3, 30, 0, 0);
        assert_eq!(
            end_of("equity:AAPL", week, Timeframe::Weekly, Regular),
            close
        );
        assert_eq!(
            end_of("equity:AAPL", week, Timeframe::Weekly, Extended),
            extended
        );
        let month = utc_secs(2025, 12, 1, 0, 0);
        assert_eq!(
            end_of("equity:AAPL", month, Timeframe::Monthly, Regular),
            et_secs(2025, 12, 31, 16, 0)
        );
        let year = utc_secs(2025, 1, 1, 0, 0);
        assert_eq!(
            end_of("equity:AAPL", year, Timeframe::Yearly, Regular),
            et_secs(2025, 12, 31, 16, 0)
        );
        let two_days = Timeframe::multi(2, BaseUnit::Day);
        assert_eq!(
            end_of("equity:AAPL", utc_secs(2026, 4, 1, 0, 0), two_days, Regular),
            close
        );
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

    #[test]
    fn a_globex_period_ends_at_the_last_globex_close() {
        let week = utc_secs(2026, 10, 19, 0, 0);
        assert_eq!(
            end_of("future:CLZ26", week, Timeframe::Weekly, Regular),
            et_secs(2026, 10, 23, 17, 0)
        );
    }

    #[test]
    fn a_period_with_no_trading_day_is_unclipped_and_a_24_hour_one_ends_at_midnight() {
        let saturday = utc_secs(2026, 4, 4, 0, 0);
        assert_eq!(
            end_of("equity:AAPL", saturday, Timeframe::Daily, Regular),
            saturday + 86_400
        );
        let day = utc_secs(2026, 10, 22, 0, 0);
        assert_eq!(
            end_of("crypto:BTC/USD", day, Timeframe::Daily, Regular),
            utc_secs(2026, 10, 23, 0, 0)
        );
        assert_eq!(
            end_of(
                "crypto:BTC/USD",
                utc_secs(2026, 2, 1, 0, 0),
                Timeframe::Monthly,
                Regular
            ),
            utc_secs(2026, 3, 1, 0, 0)
        );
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
