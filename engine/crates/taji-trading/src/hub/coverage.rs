//! A series' gaps: the spans of `[from, newest vouched instant)` no source
//! vouches for. History vouches what the store holds; the stream vouches the
//! minutes it was connected through. A minute without a bar inside a vouched
//! span had no trade, so [`gaps`] reads no calendar; [`suspect`] reads it for
//! a dense series, whose silence is a hole the vouching missed.

use std::collections::BTreeSet;

use taji_brokerage::InstrumentClass;
use taji_brokerage::calendar::SessionCalendar;
use taji_types::Timeframe;

use super::store::knowable::{utc_date, utc_midnight};
use super::{On, store};

/// The share of its expected bars, in percent, a series shows to be dense.
const DENSE_PCT: usize = 95;

/// The fewest expected bars a series is judged dense by.
const JUDGED: usize = 60;

/// The step an intraday walk takes outside a session: every session opens on it.
const OFF_STEP: i64 = 900;

/// `[from, through)` less what `held` and `stream` vouch, cut at the newest
/// instant either vouches: a quiet tip is no gap.
#[must_use]
pub fn gaps(
    held: &[(i64, i64)],
    stream: &[(i64, i64)],
    from: i64,
    through: i64,
) -> Vec<(i64, i64)> {
    let vouched = held
        .iter()
        .chain(stream)
        .filter(|(start, end)| start < end)
        .fold(Vec::new(), |all, &span| store::union(&all, span));
    let through = vouched.last().map_or(from, |&(_, end)| end.min(through));
    let mut gaps = Vec::new();
    let mut at = from;
    for &(start, end) in &vouched {
        if start >= through {
            break;
        }
        if start > at {
            gaps.push((at, start));
        }
        at = at.max(end);
    }
    gaps
}

/// The runs of `on`'s `tf` bars its session calendar expects inside `vouched`
/// between the first and last of `shown` (bar starts) that `shown` lacks:
/// three bars or more below 5m, one at 5m and above, one session at D/W/M.
/// A thin series ([`dense`]) has none: its silence is quiet trading.
#[must_use]
pub fn suspect(
    shown: &[i64],
    vouched: &[(i64, i64)],
    on: On<'_>,
    tf: Timeframe,
) -> Vec<(i64, i64)> {
    let shown: BTreeSet<i64> = shown.iter().copied().collect();
    let (Some(&lo), Some(&hi)) = (shown.first(), shown.last()) else {
        return Vec::new();
    };
    let vouched = vouched
        .iter()
        .filter(|(start, end)| start < end)
        .fold(Vec::new(), |all, &span| store::union(&all, span));
    let inside = |t: i64| {
        let i = vouched.partition_point(|&(_, end)| end <= t);
        vouched.get(i).is_some_and(|&(start, _)| start <= t)
    };
    let expected: Vec<(i64, i64)> = expected(on, tf, lo, hi)
        .into_iter()
        .filter(|&(start, _)| inside(start))
        .collect();
    let present = expected
        .iter()
        .filter(|(start, _)| shown.contains(start))
        .count();
    if !dense(expected.len(), present) {
        return Vec::new();
    }
    let least = if tf.is_intraday() && tf.seconds() < 300 {
        3
    } else {
        1
    };
    let mut runs = Vec::new();
    let mut run: Option<(i64, i64, usize)> = None;
    let mut close = |run: Option<(i64, i64, usize)>| {
        if let Some((from, to, _)) = run.filter(|&(_, _, bars)| bars >= least) {
            runs.push((from, to));
        }
    };
    for &(start, end) in &expected {
        if shown.contains(&start) {
            close(run.take());
            continue;
        }
        run = match run {
            Some((from, to, bars)) if to == start => Some((from, end, bars + 1)),
            other => {
                close(other);
                Some((start, end, 1))
            }
        };
    }
    close(run);
    runs
}

/// Whether a series showing `present` of its `expected` bars is dense: at
/// least [`DENSE_PCT`] of them, of [`JUDGED`] expected or more.
pub(crate) fn dense(expected: usize, present: usize) -> bool {
    expected >= JUDGED && present * 100 >= expected * DENSE_PCT
}

/// Each `[start, end)` of the `tf` bars `on`'s calendar expects starting in
/// `[lo, hi]`: an intraday one inside its [`super::chart_session`], counted from
/// its open and cut at its close; a D/W/M one per bucket of session days,
/// ending after its last; none for a class with no calendar but crypto's.
pub(crate) fn expected(
    (symbol, class, session): On<'_>,
    tf: Timeframe,
    lo: i64,
    hi: i64,
) -> Vec<(i64, i64)> {
    let mut bars = Vec::new();
    if tf.is_intraday() {
        let step = tf.seconds();
        let mut t = lo;
        while t <= hi {
            let Some((open, close)) = super::chart_session(symbol, class, session, t) else {
                t += OFF_STEP - t.rem_euclid(OFF_STEP);
                continue;
            };
            let from = lo.max(open);
            let mut start = open + (from - open + step - 1).div_euclid(step) * step;
            while start < close && start <= hi {
                bars.push((start, (start + step).min(close)));
                start += step;
            }
            t = close;
        }
        return bars;
    }
    let cal = SessionCalendar::of_class(class, symbol);
    let crypto = class == InstrumentClass::Crypto;
    let (Some(first), Some(last)) = (utc_date(lo), utc_date(hi)) else {
        return bars;
    };
    if cal.is_none() && !crypto {
        return bars;
    }
    for date in first
        .series(jiff::Span::new().days(1))
        .take_while(|date| *date <= last)
    {
        if !(crypto || cal.is_some_and(|cal| cal.is_session_day(date))) {
            continue;
        }
        let day = utc_midnight(date);
        let start = taji_types::bar_start(day, tf);
        match bars.last_mut() {
            Some((at, end)) if *at == start => *end = day + 86_400,
            _ => bars.push((start, day + 86_400)),
        }
    }
    bars
}

#[cfg(test)]
mod tests {
    use taji_brokerage::EquitySession;

    use super::*;

    const AAPL: On<'static> = ("AAPL", InstrumentClass::Equity, EquitySession::Regular);

    /// 09:31 ET Tuesday 2026-09-15.
    const MINUTE: i64 = 1_789_479_060;

    fn at(utc: &str) -> i64 {
        utc.parse::<jiff::Timestamp>()
            .expect("an instant")
            .as_second()
    }

    #[test]
    fn an_empty_minute_between_stream_bars_is_no_gap() {
        // Bars at MINUTE and MINUTE + 120: the stream vouched the minute between.
        let held = [(MINUTE - 3_600, MINUTE)];
        let stream = [(MINUTE, MINUTE + 180)];
        assert_eq!(
            gaps(&held, &stream, MINUTE - 3_600, MINUTE + 180),
            Vec::new()
        );
    }

    #[test]
    fn a_quiet_tip_is_no_gap() {
        let held = [(MINUTE - 3_600, MINUTE)];
        let stream = [(MINUTE, MINUTE + 60)];
        assert_eq!(
            gaps(&held, &stream, MINUTE - 3_600, MINUTE + 3_600),
            Vec::new()
        );
    }

    /// A Regular-session read from Friday to Monday is held whole: the vendor
    /// answered the weekend, which has no minutes.
    #[test]
    fn a_regular_session_across_a_weekend_is_no_gap() {
        let (friday, monday) = (at("2026-09-18T13:30:00Z"), at("2026-09-21T13:30:00Z"));
        let held = [(friday, monday)];
        let stream = [(monday, monday + 1_800)];
        assert_eq!(gaps(&held, &stream, friday, monday + 1_800), Vec::new());
    }

    #[test]
    fn what_nothing_vouches_is_a_gap() {
        let held = [(MINUTE - 3_600, MINUTE)];
        let stream = [(MINUTE + 120, MINUTE + 180), (MINUTE + 300, MINUTE + 300)];
        assert_eq!(
            gaps(&held, &stream, MINUTE - 7_200, MINUTE + 3_600),
            vec![(MINUTE - 7_200, MINUTE - 3_600), (MINUTE, MINUTE + 120)],
            "an empty span vouches nothing",
        );
    }

    /// The `step` bar starts of `[open, close)`.
    fn bars(open: &str, close: &str, step: i64) -> Vec<i64> {
        (at(open)..at(close))
            .step_by(usize::try_from(step).expect("a step"))
            .collect()
    }

    #[test]
    fn thanksgiving_expects_no_bars_and_the_day_after_closes_at_one() {
        let mut shown = bars("2026-11-25T14:30:00Z", "2026-11-25T21:00:00Z", 60);
        shown.extend(bars("2026-11-27T14:30:00Z", "2026-11-27T18:00:00Z", 60));
        shown.extend(bars("2026-11-30T14:30:00Z", "2026-11-30T21:00:00Z", 60));
        let vouched = [(at("2026-11-25T14:30:00Z"), at("2026-11-30T21:00:00Z"))];
        assert_eq!(
            suspect(&shown, &vouched, AAPL, Timeframe::OneMinute),
            Vec::new()
        );
        shown.retain(|&t| !(at("2026-11-27T17:57:00Z")..at("2026-11-27T18:00:00Z")).contains(&t));
        assert_eq!(
            suspect(&shown, &vouched, AAPL, Timeframe::OneMinute),
            vec![(at("2026-11-27T17:57:00Z"), at("2026-11-27T18:00:00Z"))],
        );
    }

    #[test]
    fn the_cme_daily_break_expects_no_bars() {
        let es = ("ESZ26", InstrumentClass::Future, EquitySession::Extended);
        let mut shown = bars("2026-12-15T20:00:00Z", "2026-12-15T22:00:00Z", 60);
        shown.extend(bars("2026-12-15T23:00:00Z", "2026-12-16T00:00:00Z", 60));
        let vouched = [(at("2026-12-15T20:00:00Z"), at("2026-12-16T00:00:00Z"))];
        assert_eq!(
            suspect(&shown, &vouched, es, Timeframe::OneMinute),
            Vec::new()
        );
    }

    #[test]
    fn a_thin_series_has_no_suspect_run() {
        let session = bars("2026-12-16T14:30:00Z", "2026-12-16T21:00:00Z", 60);
        let shown: Vec<i64> = session
            .iter()
            .copied()
            .step_by(5)
            .flat_map(|t| [t, t + 60])
            .collect();
        let vouched = [(session[0], at("2026-12-16T21:00:00Z"))];
        assert_eq!(
            suspect(&shown, &vouched, AAPL, Timeframe::OneMinute),
            Vec::new()
        );
    }

    #[test]
    fn a_dense_series_missing_three_minutes_has_one_suspect_run() {
        let session = bars("2026-12-16T14:30:00Z", "2026-12-16T21:00:00Z", 60);
        let vouched = [(session[0], at("2026-12-16T21:00:00Z"))];
        let hole = (session[100], session[103]);
        let shown: Vec<i64> = session
            .iter()
            .copied()
            .filter(|t| !(hole.0..hole.1).contains(t))
            .collect();
        assert_eq!(
            suspect(&shown, &vouched, AAPL, Timeframe::OneMinute),
            vec![hole]
        );
        let two: Vec<i64> = session
            .iter()
            .copied()
            .filter(|t| !(session[100]..session[102]).contains(t))
            .collect();
        assert_eq!(
            suspect(&two, &vouched, AAPL, Timeframe::OneMinute),
            Vec::new(),
            "two minutes is no run"
        );
        let unvouched = [(session[0], hole.0), (hole.1, at("2026-12-16T21:00:00Z"))];
        assert_eq!(
            suspect(&shown, &unvouched, AAPL, Timeframe::OneMinute),
            Vec::new(),
            "what nothing vouched is a gap's"
        );
        let fives = bars("2026-12-16T14:30:00Z", "2026-12-17T21:00:00Z", 300)
            .into_iter()
            .filter(|&t| {
                super::super::chart_session(
                    "AAPL",
                    InstrumentClass::Equity,
                    EquitySession::Regular,
                    t,
                )
                .is_some()
            })
            .filter(|&t| t != session[100])
            .collect::<Vec<_>>();
        assert_eq!(
            suspect(
                &fives,
                &[(session[0], at("2026-12-17T21:00:00Z"))],
                AAPL,
                Timeframe::FiveMinute
            ),
            vec![(session[100], session[105])],
            "one 5m bar is a run",
        );
    }

    #[test]
    fn a_daily_series_missing_a_session_has_one_suspect_run() {
        let holidays =
            ["2026-06-19", "2026-07-03", "2026-09-07"].map(|d| at(&format!("{d}T00:00:00Z")));
        let missing = at("2026-08-12T00:00:00Z");
        let days = bars("2026-06-01T00:00:00Z", "2026-10-01T00:00:00Z", 86_400);
        let weekday = |t: &i64| (t.div_euclid(86_400) + 3).rem_euclid(7) < 5;
        let sessions: Vec<i64> = days
            .into_iter()
            .filter(weekday)
            .filter(|t| !holidays.contains(t))
            .collect();
        let vouched = [(sessions[0], at("2026-10-01T00:00:00Z"))];
        assert_eq!(
            suspect(&sessions, &vouched, AAPL, Timeframe::Daily),
            Vec::new()
        );
        let shown: Vec<i64> = sessions.into_iter().filter(|&t| t != missing).collect();
        assert_eq!(
            suspect(&shown, &vouched, AAPL, Timeframe::Daily),
            vec![(missing, missing + 86_400)],
        );
    }
}
