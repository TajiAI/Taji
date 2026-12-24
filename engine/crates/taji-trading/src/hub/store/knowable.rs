//! When a bar becomes knowable, and where a tail of bars starts: the session
//! rules a backtest's reads and the kernel's hub share.

use taji_brokerage::calendar::{self, SessionCalendar};
use taji_brokerage::{EquitySession, InstrumentClass};
use taji_types::{OHLCV, Timeframe, bar_start};

/// The UTC second a `timeframe` bar of the `class` item `symbol` opening at `t` is knowable.
/// An intraday bar at its end, `t + timeframe.seconds()`, or the close of its
/// `session` ([`crate::hub::chart_session`]) where that cuts it short: its
/// minutes are that session's, so its last closes by then. A bar of a day or
/// coarser (its `t` a UTC midnight, `taji_types::bar_start`) at the session
/// close of the last trading date its bucket holds (a future's its Globex
/// session's); a symbol with no calendar, or a bucket with no session, at the
/// next bucket's start.
#[must_use]
pub fn bar(
    timeframe: Timeframe,
    symbol: &str,
    class: InstrumentClass,
    session: EquitySession,
    t: i64,
) -> i64 {
    if timeframe.is_intraday() {
        return intraday(
            timeframe,
            t,
            crate::hub::chart_session(symbol, class, session, t),
        );
    }
    let start = bar_start(t, timeframe);
    let Some(first) = utc_date(start) else {
        return t + timeframe.seconds();
    };
    let mut close = None;
    for date in first.series(jiff::Span::new().days(1)).take(40_000) {
        let midnight = utc_midnight(date);
        if bar_start(midnight, timeframe) != start {
            return close.unwrap_or(midnight);
        }
        if let Some(end) = session_close(symbol, class, date) {
            close = Some(end);
        }
    }
    close.unwrap_or(t + timeframe.seconds())
}

/// The UTC second `date`'s session of the `class` item `symbol` ends: an
/// equity's regular close (early closes included), an index's ten minutes
/// on and an index or ETF option's fifteen ([`calendar::close_lag`]), a future's Globex
/// session's (its early halt included). `None` on a day with none and for
/// a symbol with no calendar.
#[must_use]
pub fn session_close(symbol: &str, class: InstrumentClass, date: jiff::civil::Date) -> Option<i64> {
    let cal = SessionCalendar::of_class(class, symbol)?;
    let close = match cal.globex() {
        Some(_) => calendar::hours(cal, date)?.1,
        None => {
            cal.session_lagging(date, calendar::close_lag(class, symbol))?
                .close
        }
    };
    Some(close.as_second())
}

/// [`bar`] of an intraday bar opening at `t` whose
/// [`crate::hub::chart_session`] is `span` (`None` outside one), for a caller
/// holding the session across a run of bars.
#[must_use]
pub fn intraday(timeframe: Timeframe, t: i64, span: Option<(i64, i64)>) -> i64 {
    let end = t + timeframe.seconds();
    span.map_or(end, |(_, close)| end.min(close))
}

/// [`bar`] of each bar it is handed, an intraday one's
/// [`crate::hub::chart_session`] held across calls, so a run of bars inside
/// one session costs one calendar read.
pub fn stamps(
    timeframe: Timeframe,
    symbol: &str,
    class: InstrumentClass,
    session: EquitySession,
) -> impl FnMut(i64) -> i64 + '_ {
    let mut held: Option<(i64, i64)> = None;
    move |t| {
        if !timeframe.is_intraday() {
            return bar(timeframe, symbol, class, session, t);
        }
        if !held.is_some_and(|(open, close)| (open..close).contains(&t)) {
            held = crate::hub::chart_session(symbol, class, session, t);
        }
        intraday(timeframe, t, held)
    }
}

/// Where a tail of `symbol` ending at `to` and cut at `at` counts back from:
/// `to`, else the start of the bar holding `to - 1` where `at` does not know
/// it yet. The bar before that one is knowable by its own start.
#[must_use]
pub fn tail_end(
    timeframe: Timeframe,
    symbol: &str,
    class: InstrumentClass,
    session: EquitySession,
    to: i64,
    at: i64,
) -> i64 {
    let start = if timeframe.is_intraday() {
        crate::hub::bar_start(symbol, class, session, to - 1, timeframe)
    } else {
        bar_start(to - 1, timeframe)
    };
    if bar(timeframe, symbol, class, session, start) <= at {
        to
    } else {
        start
    }
}

/// `rows` but a bar whose bucket a past `reach` ends inside: neither closed
/// nor the clock's forming bar. A minute past by `now` is whole, so `reach`
/// counts to the end of its minute once that has passed.
#[must_use]
pub fn whole(
    timeframe: Timeframe,
    symbol: &str,
    class: InstrumentClass,
    session: EquitySession,
    mut rows: Vec<OHLCV>,
    reach: i64,
    now: i64,
) -> Vec<OHLCV> {
    let mut known = stamps(timeframe, symbol, class, session);
    rows.retain(|row| kept(timeframe, row.time, || known(row.time), reach, now));
    rows
}

/// Whether [`whole`] keeps the bar opening at `time`, `known` its
/// knowable stamp ([`stamps`]), asked only where `reach` alone cannot say.
#[must_use]
pub fn kept(
    timeframe: Timeframe,
    time: i64,
    known: impl FnOnce() -> i64,
    reach: i64,
    now: i64,
) -> bool {
    if reach >= now {
        return true;
    }
    let minute = (reach + 59).div_euclid(60) * 60;
    let reach = if minute <= now { minute } else { reach };
    // An intraday bar is knowable by its end at the latest: only the tail
    // past `reach` reads the calendar.
    (timeframe.is_intraday() && time + timeframe.seconds() <= reach) || known() <= reach
}

/// Where a tail of `limit` bars of `symbol` at `timeframe` ending before `to`
/// starts, counted off its session calendar: a daily one the `limit`-th
/// session back (`ND` counts `N` a bar), an intraday one the sessions back
/// whose bars, counted from each open to its real close (regular, a
/// future's RTH, or extended per `session`, an option's [`calendar::option_extended`]),
/// sum to `limit`; a forex pair's
/// intraday one counts its forex days' hours ([`calendar::forex_hours`]), the
/// weekend not among them. A crypto pair's intraday tail is `limit` bars of
/// clock time; a grouped one (coarser than `D`) with no calendar, and a bar a
/// week or coarser, `limit` whole buckets before the one holding `to - 1`. A
/// grouped tail starts on a bucket boundary, so its oldest bar is whole.
/// Sessions a symbol missed are not counted out: the tail answers what is held.
#[must_use]
pub fn tail_start(
    symbol: &str,
    class: InstrumentClass,
    timeframe: Timeframe,
    session: EquitySession,
    limit: usize,
    to: i64,
) -> i64 {
    let tf = timeframe.seconds();
    let limit = i64::try_from(limit).unwrap_or(i64::MAX);
    let clock = to.saturating_sub(limit.saturating_mul(tf));
    let grouped = !timeframe.is_intraday() && timeframe != Timeframe::Daily;
    // `to`'s own bucket may be the forming one a cut read drops, so one more
    // is traversed; the tail's limit trims the spare.
    let buckets = || (0..=limit).fold(to, |s, _| bar_start(s - 1, timeframe));
    let cal = SessionCalendar::of_class(class, symbol);
    // A pair has no calendar: its intraday tail walks its forex days' hours.
    let forex = class == InstrumentClass::Forex && timeframe.is_intraday();
    if cal.is_none() && !forex {
        return if grouped { buckets() } else { clock };
    }
    if tf >= 7 * 86_400 {
        return buckets();
    }
    let Some(last) = jiff::Timestamp::from_second(to)
        .ok()
        .and_then(|t| t.in_tz("America/New_York").ok())
        .and_then(|t| t.date().tomorrow().ok())
    else {
        return clock;
    };
    // An index has one session, whatever view is asked.
    let regular = (session == EquitySession::Regular || class == InstrumentClass::Index)
        && cal.is_some_and(|cal| {
            cal == SessionCalendar::UsEquities || class == InstrumentClass::Future
        });
    let lag = calendar::close_lag(class, symbol);
    let secs = |s: calendar::Session| (s.open.as_second(), s.close.as_second());
    let mut need = if timeframe.is_intraday() {
        limit
    } else {
        limit.saturating_mul(tf / 86_400)
    };
    let mut earliest = to;
    for date in last.series(jiff::Span::new().days(-1)).take(40_000) {
        let span = match cal {
            None => calendar::forex_hours(date).map(secs),
            Some(cal) if !timeframe.is_intraday() => {
                let stamp = utc_midnight(date);
                (stamp < to && cal.is_session_day(date)).then_some((stamp, stamp + 1))
            }
            Some(cal) if regular => cal.session_lagging(date, lag).map(secs),
            Some(_) if class == InstrumentClass::Option => calendar::option_extended(symbol, date)
                .map(|(open, close)| (open.as_second(), close.as_second())),
            Some(cal) => calendar::hours(cal, date)
                .map(|(open, close)| (open.as_second(), close.as_second())),
        };
        let Some((open, close)) = span else { continue };
        let end = close.min(to);
        if end <= open {
            continue;
        }
        earliest = open;
        let bars = if timeframe.is_intraday() {
            (end - open + tf - 1) / tf
        } else {
            1
        };
        if bars >= need {
            earliest = open + (bars - need) * tf;
            break;
        }
        need -= bars;
    }
    if grouped {
        bar_start(earliest, timeframe)
    } else {
        earliest
    }
}

pub(crate) fn utc_date(t: i64) -> Option<jiff::civil::Date> {
    Some(
        jiff::Timestamp::from_second(t)
            .ok()?
            .to_zoned_datetime(jiff::tz::TimeZone::UTC)
            .date(),
    )
}

pub(crate) fn utc_midnight(date: jiff::civil::Date) -> i64 {
    date.to_zoned_datetime(jiff::tz::TimeZone::UTC)
        .map_or(i64::MIN, |z| z.timestamp().as_second())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A bar is knowable once its last session closes, never at a clock length: a
    /// session's last intraday bucket, cut short by the close, at that close, and
    /// a grouped bar at its last session's. A day with no session, a pair's and a
    /// whole bucket end by the clock; a future's day is its Globex session.
    #[test]
    fn a_bar_is_knowable_at_its_last_sessions_close() {
        use EquitySession::{Pre, Regular};
        use InstrumentClass::{Crypto, Equity, Future};
        use Timeframe::{Daily, Monthly, Multi, OneHour, OneMinute, Weekly, Yearly};
        const DAY: i64 = 86_400;
        let two_hours = Multi {
            count: 2,
            unit: taji_types::BaseUnit::Hour,
        };
        let two_days = Multi {
            count: 2,
            unit: taji_types::BaseUnit::Day,
        };
        let (jan1, jan2) = (1_704_067_200, 1_704_153_600);
        let (jul3, jul5) = (1_719_964_800, 1_720_137_600);
        let (jan2_1530, jan2_close) = (1_704_227_400, 1_704_229_200);
        let (jul3_1230, jul3_close) = (1_720_024_200, 1_720_026_000);
        let jan2_open = jan2_1530 - 6 * 3600;
        let globex_close = jan2 + 22 * 3_600; // 17:00 EST
        let (thu4, fri5) = (1_704_326_400, 1_704_412_800);
        let pair = bar_start(fri5, two_days);
        assert!(
            pair == thu4 || pair == fri5,
            "the bucket starts the 4th or 5th"
        );
        for (case, tf, symbol, class, session, time, known) in [
            (
                "a full day, 16:00 ET",
                Daily,
                "AAPL",
                Equity,
                Regular,
                jan2,
                jan2_close,
            ),
            (
                "a half day, 13:00",
                Daily,
                "AAPL",
                Equity,
                Regular,
                jul3,
                jul3_close,
            ),
            (
                "the session after a holiday",
                Daily,
                "AAPL",
                Equity,
                Regular,
                jul5,
                1_720_209_600,
            ),
            (
                "the holiday, a day on",
                Daily,
                "AAPL",
                Equity,
                Regular,
                jul5 - DAY,
                jul5,
            ),
            (
                "a pair's day",
                Daily,
                "BTC/USD",
                Crypto,
                Regular,
                jan2,
                jan2 + DAY,
            ),
            (
                "a minute",
                OneMinute,
                "AAPL",
                Equity,
                Regular,
                1_704_205_800,
                1_704_205_800 + 60,
            ),
            (
                "a future's day",
                Daily,
                "ESH24",
                Future,
                Regular,
                jan2,
                globex_close,
            ),
            (
                "a future's week, at Friday's",
                Weekly,
                "ESH24",
                Future,
                Regular,
                jan1,
                globex_close + 3 * DAY,
            ),
            (
                "15:30's hour",
                OneHour,
                "AAPL",
                Equity,
                Regular,
                jan2_1530,
                jan2_close,
            ),
            (
                "15:30's two hours",
                two_hours,
                "AAPL",
                Equity,
                Regular,
                jan2_1530,
                jan2_close,
            ),
            (
                "a half day's 12:30 hour",
                OneHour,
                "AAPL",
                Equity,
                Regular,
                jul3_1230,
                jul3_close,
            ),
            (
                "a whole hour",
                OneHour,
                "AAPL",
                Equity,
                Regular,
                jan2_1530 - 3600,
                jan2_1530,
            ),
            (
                "a pre-market 09:00 hour, at the open",
                OneHour,
                "AAPL",
                Equity,
                Pre,
                jan2_open - 1800,
                jan2_open,
            ),
            (
                "January, at the 31st's close",
                Monthly,
                "AAPL",
                Equity,
                Regular,
                jan1,
                1_706_734_800,
            ),
            (
                "2023, at December 29's, the 30th and 31st a weekend",
                Yearly,
                "AAPL",
                Equity,
                Regular,
                1_672_531_200,
                1_703_883_600,
            ),
            (
                "two days holding a Friday and its weekend",
                two_days,
                "AAPL",
                Equity,
                Regular,
                pair,
                1_704_488_400,
            ),
            (
                "a pair's January, at Feb 1 00:00 UTC",
                Monthly,
                "BTC/USD",
                Crypto,
                Regular,
                jan1,
                jan1 + 31 * DAY,
            ),
        ] {
            assert_eq!(bar(tf, symbol, class, session, time), known, "{case}");
        }
    }

    /// [`stamps`] and [`whole`] answer bar for bar as [`bar`] per bar does,
    /// over 2024-07-01..09 (the 3rd's 13:00 ET close, the 4th's holiday): an
    /// equity in every session, an option, a future and a pair, intraday and
    /// daily, each [`whole`] cut at the early close, mid-session, inside the
    /// holiday and before a minute ends.
    #[test]
    fn per_session_stamps_match_per_bar_ones() {
        use EquitySession::{Extended, H24, Post, Pre, Regular};
        use InstrumentClass::{Crypto, Equity, Future, Option};
        let (from, to) = (1_719_792_000, 1_720_483_200);
        let items = [
            ("AAPL", Equity, Regular),
            ("AAPL", Equity, Extended),
            ("AAPL", Equity, Pre),
            ("AAPL", Equity, Post),
            ("AAPL", Equity, H24),
            ("AAPL240719C00200000", Option, Regular),
            ("ESU24", Future, Regular),
            ("BTC/USD", Crypto, Regular),
        ];
        let early_close: i64 = 1_720_026_000;
        let reaches = [
            early_close,
            early_close - 1_799,
            1_720_009_830,
            1_720_098_000,
            1_720_200_000,
        ];
        for (symbol, class, session) in items {
            for tf in [
                Timeframe::OneMinute,
                Timeframe::FiveMinute,
                Timeframe::OneHour,
                Timeframe::Daily,
            ] {
                let step = if tf.is_intraday() { 60 } else { 86_400 };
                let rows: Vec<OHLCV> = (from..to)
                    .step_by(step)
                    .map(|time| OHLCV {
                        time,
                        ..OHLCV::default()
                    })
                    .collect();
                let per_bar: Vec<i64> = (rows.iter())
                    .map(|row| bar(tf, symbol, class, session, row.time))
                    .collect();
                let mut known = stamps(tf, symbol, class, session);
                for (row, stamp) in rows.iter().zip(&per_bar) {
                    assert_eq!(
                        known(row.time),
                        *stamp,
                        "{symbol} {session:?} {tf} {}",
                        row.time
                    );
                }
                for reach in reaches {
                    for now in [reach + 30, reach + 3_600] {
                        let minute = (reach + 59).div_euclid(60) * 60;
                        let cut = if minute <= now { minute } else { reach };
                        let per_bar: Vec<i64> = (rows.iter().zip(&per_bar))
                            .filter(|(_, stamp)| **stamp <= cut)
                            .map(|(row, _)| row.time)
                            .collect();
                        let held: Vec<i64> =
                            whole(tf, symbol, class, session, rows.clone(), reach, now)
                                .iter()
                                .map(|row| row.time)
                                .collect();
                        assert_eq!(held, per_bar, "{symbol} {session:?} {tf} {reach} {now}");
                    }
                }
            }
        }
    }

    /// A tail counts its bars back over the sessions its instrument trades. A
    /// grouped one starts on a bucket boundary, so its oldest bar is whole; a
    /// forex pair's counts Sun 17:00 to Fri 17:00 New York, no weekend; an index's
    /// counts to its 16:10 close whatever session is asked, an index or ETF
    /// option's to 16:15 and a single stock's option's to 16:00; an option's
    /// extended session is 07:30 to 16:15 ET.
    #[test]
    fn a_tail_counts_back_over_its_instruments_sessions() {
        use EquitySession::{Extended, H24, Post, Regular};
        use InstrumentClass::{Crypto, Equity, Forex, Index, Option};
        use Timeframe::{FiveMinute, Monthly, OneHour, OneMinute, Weekly};
        let et = |day, hour, minute| {
            calendar::et_wall_instant(jiff::civil::date(2026, 11, day), hour, minute)
                .expect("a wall time")
                .as_second()
        };
        // Wed 2026-10-14 19:00 UTC, and the Monday four weeks before its week.
        let (oct14, sep14) = (1_792_004_400, 1_789_344_000);
        // Mon 2026-11-09 09:00 EST: 16 hours since Sunday's open.
        let monday = 1_794_232_800;
        let friday_9 = monday - 3 * 86_400;
        let (spx, spxw) = ("$SPX", "SPXW261106C07000000");
        let (spy, aapl) = ("SPY261106C00700000", "AAPL261106C00200000");
        for (symbol, class, tf, session, limit, to, start) in [
            ("AAPL", Equity, Weekly, Regular, 4, oct14, sep14),
            ("BTC/USD", Crypto, Weekly, Regular, 4, oct14, sep14),
            // October 2021.
            ("AAPL", Equity, Monthly, Regular, 60, oct14, 1_633_046_400),
            (
                "EUR/USD",
                Forex,
                OneHour,
                Regular,
                16,
                monday,
                monday - 16 * 3_600,
            ),
            ("EUR/USD", Forex, OneHour, Regular, 24, monday, friday_9),
            (
                "EUR/USD",
                Forex,
                OneHour,
                Regular,
                48,
                monday,
                friday_9 - 24 * 3_600,
            ),
            (
                spx,
                Index,
                FiveMinute,
                Regular,
                1,
                et(5, 16, 10),
                et(5, 16, 5),
            ),
            (
                spx,
                Index,
                FiveMinute,
                Extended,
                1,
                et(5, 17, 0),
                et(5, 16, 5),
            ),
            (spx, Index, FiveMinute, H24, 1, et(5, 17, 0), et(5, 16, 5)),
            (spx, Index, FiveMinute, Post, 1, et(5, 17, 0), et(5, 16, 5)),
            (
                spxw,
                Option,
                FiveMinute,
                Regular,
                1,
                et(5, 16, 15),
                et(5, 16, 10),
            ),
            (
                spy,
                Option,
                FiveMinute,
                Regular,
                1,
                et(5, 16, 15),
                et(5, 16, 10),
            ),
            (
                aapl,
                Option,
                FiveMinute,
                Regular,
                1,
                et(5, 16, 15),
                et(5, 15, 55),
            ),
            (
                spy,
                Option,
                OneMinute,
                Extended,
                120,
                et(5, 9, 30),
                et(5, 7, 30),
            ),
            (
                spy,
                Option,
                OneMinute,
                Extended,
                135,
                et(5, 9, 30),
                et(4, 16, 0),
            ),
            (
                aapl,
                Option,
                OneMinute,
                Extended,
                120,
                et(5, 9, 30),
                et(5, 7, 30),
            ),
            (
                aapl,
                Option,
                OneMinute,
                Extended,
                135,
                et(5, 9, 30),
                et(4, 16, 0),
            ),
        ] {
            assert_eq!(
                tail_start(symbol, class, tf, session, limit, to),
                start,
                "{limit} {tf} of {symbol}, {session:?}"
            );
        }
        let two_days = Timeframe::Multi {
            count: 2,
            unit: taji_types::BaseUnit::Day,
        };
        let start = tail_start("AAPL", Equity, two_days, Regular, 10, oct14);
        assert_eq!(start, bar_start(start, two_days), "a whole 2D bucket");
    }
}
