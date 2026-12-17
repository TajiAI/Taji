//! A series' gaps: the spans of `[from, newest vouched instant)` no source
//! vouches for. History vouches what the store holds; the stream vouches the
//! minutes it was connected through. A minute without a bar inside a vouched
//! span had no trade, so no calendar is read here.

use super::store;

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

#[cfg(test)]
mod tests {
    use super::*;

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
}
