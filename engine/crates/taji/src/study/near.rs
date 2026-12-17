//! The counted days most like today: each candidate period's features at its
//! entry bar ranked by penalised z-distance to the last bar's, one day per
//! session, each with its whole session's line and today's so far. Every
//! candidate is kept with the stored study ([`Pool`]), so a read ranks them
//! against today as it stands then ([`days`]).

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::Event;
use super::run::Measured;
use super::stat::Period;

/// The most days a card sets beside today.
pub const K: usize = 5;
/// Standard deviations within which a feature is matched.
pub const MATCH: f64 = 0.5;
/// What a missing or unmatchable feature adds to a distance, in standard deviations.
pub const PENALTY: f64 = 3.0;

/// The counted days most like today.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Near {
    /// The features' names in the spec's order: the order of every `features`.
    pub on: Vec<String>,
    /// Today, as of the last bar read.
    pub today: NearToday,
    /// At most K, one per session, most like today first.
    pub days: Vec<NearDay>,
    /// Every candidate `days` was ranked from: not served, kept in the
    /// stored study.
    #[serde(skip)]
    pub pool: Pool,
}

/// Every period a run could set beside today, and the first bar today's
/// features read from. No line: a day's is drawn again off its bars when it
/// enters the days, since every session's would multiply the stored study.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Pool {
    /// The start of the bar a read of today's features begins at: the session
    /// before today's, less the bars a trend looks back.
    pub from_utc: i64,
    /// In time order.
    pub candidates: Vec<Candidate>,
}

/// One period of a [`Pool`]: a [`NearDay`] before it is ranked.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Candidate {
    pub at: i64,
    pub open_utc: i64,
    pub features: Vec<Option<f64>>,
    pub hit: bool,
    pub points: f64,
}

/// Today's session so far.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct NearToday {
    /// Its session's first bar start: minute 0 of `line`.
    pub open_utc: i64,
    /// The last bar read's start.
    pub through_utc: i64,
    /// Its features at that bar; null unread.
    pub features: Vec<Option<f64>>,
    /// [minutes from open_utc, close less the anchor] per bar, first bar to the last read.
    pub line: Vec<[f64; 2]>,
}

/// One counted period most like today.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct NearDay {
    /// The period's entry bar start; with a `path` measure, `paths.lines` has it.
    pub at: i64,
    /// Its session's first bar start: minute 0 of `line`.
    pub open_utc: i64,
    /// Its features at the entry bar; null unread.
    pub features: Vec<Option<f64>>,
    /// Features within MATCH standard deviations of today's.
    pub matched: usize,
    /// Whether the period hit.
    pub hit: bool,
    /// Its move over the first horizon, price units from the entry close.
    pub points: f64,
    /// Its whole session, as NearToday's line.
    pub line: Vec<[f64; 2]>,
}

/// `candidates` (ascending by time) ranked against `today`: (index, matched),
/// best first, all of them: by matched, then distance, then fewer unread,
/// then the later. Missing data costs the most a real gap can, and breaks a
/// tie against itself, so it never ranks a day nearer.
#[must_use]
pub fn rank(candidates: &[Vec<f64>], today: &[f64]) -> Vec<(usize, usize)> {
    // (index, matched, squared distance, unread)
    let mut scored: Vec<(usize, usize, f64, usize)> =
        (0..candidates.len()).map(|i| (i, 0, 0.0, 0)).collect();
    for (j, &t) in today.iter().enumerate() {
        let finite: Vec<f64> = (candidates.iter().map(|c| c[j]))
            .filter(|x| x.is_finite())
            .collect();
        let n = finite.len() as f64;
        let mean = finite.iter().sum::<f64>() / n;
        let sd = (finite.iter().map(|x| (x - mean).powi(2)).sum::<f64>() / n).sqrt();
        for (i, matched, sum, unread) in &mut scored {
            let x = candidates[*i][j];
            *unread += usize::from(x.is_nan());
            let (hit, cost) = if x.is_nan() || t.is_nan() {
                (false, PENALTY)
            } else if finite.len() >= 2 && sd > 0.0 {
                let d = (x - t).abs() / sd;
                (d <= MATCH, d.min(PENALTY))
            } else if x == t {
                (true, 0.0)
            } else {
                (false, PENALTY)
            };
            *matched += usize::from(hit);
            *sum += cost * cost;
        }
    }
    scored.sort_by(|a, b| {
        (b.1.cmp(&a.1))
            .then(a.2.total_cmp(&b.2))
            .then(a.3.cmp(&b.3))
            .then(b.0.cmp(&a.0))
    });
    scored
        .into_iter()
        .map(|(i, matched, ..)| (i, matched))
        .collect()
}

/// `m`'s counted days most like its last bar. `periods` are the kept periods
/// at the first horizon over `events`, `m`'s events with their group's entry
/// in the same order; `lined`, where set, the entries a path line has;
/// `back`, the bars before a session the features look.
#[must_use]
pub fn near(
    on: Vec<String>,
    m: &Measured,
    events: &[Event],
    periods: &[Period],
    lined: Option<&[i64]>,
    back: usize,
) -> Near {
    let last = m.starts.len() - 1;
    let (today_first, _) = session(m, last);
    // Each period's first event with an outcome there, its entry bar's session.
    let candidates: Vec<(&Period, usize, (usize, usize))> = (periods.iter())
        .filter(|period| lined.is_none_or(|lined| lined.contains(&period.at)))
        .filter_map(|period| {
            let i = (events.iter())
                .position(|event| event.at == period.at && event.outcomes[0].is_some())?;
            let e = m.starts.binary_search(&m.events[i].at).ok()?;
            Some((period, i, session(m, e)))
        })
        .filter(|(.., (first, _))| *first != today_first)
        .collect();
    let before = today_first.checked_sub(1).map_or(0, |e| session(m, e).0);
    let pool = Pool {
        from_utc: m.starts[before.saturating_sub(back)],
        candidates: (candidates.iter())
            .map(|&(period, i, (first, _))| Candidate {
                at: period.at,
                open_utc: m.starts[first],
                features: known(&m.features[i]),
                hit: period.hit,
                points: m.events[i].outcomes[0].map_or(0.0, |o| o.points),
            })
            .collect(),
    };
    let today = now(&m.starts, today_first, &m.line, &m.latest);
    let drawn = |open: i64| -> Result<Vec<[f64; 2]>, std::convert::Infallible> {
        let (first, end) = session(m, m.starts.partition_point(|&at| at < open));
        Ok(line(&m.starts, &m.line, first, end))
    };
    let Ok(days) = days(&pool, &today, drawn);
    Near {
        on,
        days,
        today,
        pool,
    }
}

/// The session holding bar `e` of `m`: its first bar and one past its last.
fn session(m: &Measured, e: usize) -> (usize, usize) {
    let s = m.sessions.partition_point(|&open| open <= m.starts[e]) - 1;
    let first = m.starts.partition_point(|&at| at < m.sessions[s]);
    let end = (m.sessions.get(s + 1)).map_or(m.starts.len(), |&next| {
        m.starts.partition_point(|&at| at < next)
    });
    (first, end)
}

/// Bars `first..end` of `line` (by bar, `starts` their starts) as minutes
/// from the first, its unread bars left out.
#[must_use]
pub fn line(starts: &[i64], line: &[f64], first: usize, end: usize) -> Vec<[f64; 2]> {
    (first..end)
        .filter(|&j| !line[j].is_nan())
        .map(|j| [(starts[j] - starts[first]) as f64 / 60.0, line[j]])
        .collect()
}

fn known(values: &[f64]) -> Vec<Option<f64>> {
    values.iter().map(|&v| (!v.is_nan()).then_some(v)).collect()
}

/// Today as of the last of `starts`, its session's first bar `first`: its
/// session so far off `line_of` (each bar's close less its anchor), its
/// features `latest`.
#[must_use]
pub fn now(starts: &[i64], first: usize, line_of: &[f64], latest: &[f64]) -> NearToday {
    let last = starts.len() - 1;
    NearToday {
        open_utc: starts[first],
        through_utc: starts[last],
        features: known(latest),
        line: line(starts, line_of, first, last + 1),
    }
}

/// `pool`'s candidates ranked against `today`'s features: at most [`K`],
/// one per session, none of today's, most like it first, each with its
/// session's line as `drawn` draws the session opening then.
///
/// # Errors
/// `drawn`'s.
pub fn days<E>(
    pool: &Pool,
    today: &NearToday,
    mut drawn: impl FnMut(i64) -> Result<Vec<[f64; 2]>, E>,
) -> Result<Vec<NearDay>, E> {
    let read = |features: &[Option<f64>]| -> Vec<f64> {
        features.iter().map(|v| v.unwrap_or(f64::NAN)).collect()
    };
    let candidates: Vec<&Candidate> = (pool.candidates.iter())
        .filter(|c| c.open_utc != today.open_utc)
        .collect();
    let features: Vec<Vec<f64>> = candidates.iter().map(|c| read(&c.features)).collect();
    let mut days: Vec<NearDay> = Vec::new();
    for (i, matched) in rank(&features, &read(&today.features)) {
        let c = candidates[i];
        if days.iter().any(|day| day.open_utc == c.open_utc) {
            continue;
        }
        days.push(NearDay {
            at: c.at,
            open_utc: c.open_utc,
            features: c.features.clone(),
            matched,
            hit: c.hit,
            points: c.points,
            line: drawn(c.open_utc)?,
        });
        if days.len() == K {
            break;
        }
    }
    Ok(days)
}

/// `near`'s line on a card.
#[must_use]
pub fn text(near: &Near) -> String {
    if near.days.is_empty() {
        return "No counted day to set beside today.".to_owned();
    }
    let days: Vec<String> = (near.days.iter())
        .map(|day| {
            format!(
                "{} ({} of {}, {:+.2})",
                super::card::date(day.open_utc),
                day.matched,
                near.on.len(),
                day.points
            )
        })
        .collect();
    let hits = near.days.iter().filter(|day| day.hit).count();
    format!(
        "Most like today on {}: {}; {hits} of {} hit.",
        near.on.join(", "),
        days.join("; "),
        near.days.len()
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rank_orders_by_matched_then_distance_then_the_later() {
        // sd ≈ 1.02: within 0.5 sd of 2 are the 2s alone; 1 and 3 tie, the later first.
        let candidates = vec![vec![0.0], vec![1.0], vec![2.0], vec![3.0], vec![2.0]];
        assert_eq!(
            rank(&candidates, &[2.0]),
            [(4, 1), (2, 1), (3, 0), (1, 0), (0, 0)]
        );
    }

    #[test]
    fn a_feature_with_no_spread_matches_only_its_equal() {
        let candidates = vec![vec![5.0, 1.0], vec![5.0, 2.0], vec![5.0, 3.0]];
        // Feature 0 has sd 0: 5 matches 5 at no cost, so all match it.
        let ranked = rank(&candidates, &[5.0, 2.0]);
        assert_eq!(ranked[0], (1, 2));
        let off = rank(&candidates, &[4.0, 2.0]);
        assert_eq!(off[0], (1, 1));
    }

    #[test]
    fn a_day_missing_a_feature_never_ranks_above_an_equal_day_that_has_it() {
        // The earlier day has the feature; the later, else identical, lacks it.
        let candidates = vec![vec![1.0, 10.0], vec![1.0, f64::NAN], vec![3.0, 30.0]];
        let ranked = rank(&candidates, &[1.0, 15.0]);
        let place = |i: usize| ranked.iter().position(|&(c, _)| c == i).unwrap();
        assert!(place(0) < place(1), "{ranked:?}");
        // Today's value far off costs the penalty, as missing does: the tie goes to the read day.
        let far = rank(&candidates, &[1.0, 1e9]);
        let place = |i: usize| far.iter().position(|&(c, _)| c == i).unwrap();
        assert!(place(0) < place(1), "{far:?}");
    }
}
