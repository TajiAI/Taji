//! Relative volume at time: a session's cumulative volume at its elapsed time from the scheduled regular open over the mean of the prior clean sessions' (at most `length`; the chart's first only where it begins as early from its open as the next, as history can start part way into a session) at the same elapsed time, step-interpolated. No prior, a session from its first unclassified (NaN-phase) bar on, no scheduled open, a zero mean or daily+ bars are NaN.

use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::Bars;
use crate::stream::{self, Bar, Stream, clone_fields};
use crate::ta::Session;

/// One day, in seconds: the intraday-only guard.
const DAILY_PERIOD_SECS: i64 = 86_400;

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Params {
    pub length: u32,
}

impl Default for Params {
    fn default() -> Self {
        Self { length: 10 }
    }
}

pub const OUTPUTS: &[&str] = &["rvol"];

/// A session's cumulative volume, all phases, by bar time.
#[derive(Debug, Default)]
struct Curve {
    /// Its scheduled regular open, the elapsed-time anchor.
    rth: i64,
    points: Vec<(i64, f64)>,
}

clone_fields!(Curve { rth, points });

impl Curve {
    /// The cumulative volume at the greatest elapsed time `<= elapsed`, `0.0`
    /// before its first point: a step, never a linear interpolation.
    fn cum_at(&self, elapsed: i64) -> f64 {
        match self
            .points
            .partition_point(|&(t, _)| t - self.rth <= elapsed)
        {
            0 => 0.0,
            k => self.points[k - 1].1,
        }
    }
}

/// Today's buffer grows to a session's bar count once, then is reused; a
/// finished session becomes a shared prior, so commit and restore copy none.
#[derive(Debug)]
pub struct State {
    session: Session,
    /// The last `length` clean sessions with a regular bar, a ring.
    priors: Vec<Arc<Curve>>,
    pos: usize,
    count: usize,
    today: Curve,
    /// Today's scheduled regular open, from its first bar that carries one.
    rth: Option<i64>,
    /// Today has a regular bar.
    regular: bool,
}

clone_fields!(State {
    session,
    priors,
    pos,
    count,
    today,
    rth,
    regular
});

impl Stream for State {
    type Params = Params;
    const OUTPUTS: &'static [&'static str] = OUTPUTS;

    fn new(p: &Params) -> Self {
        Self {
            session: Session::default(),
            priors: (0..p.length).map(|_| Arc::default()).collect(),
            pos: 0,
            count: 0,
            today: Curve::default(),
            rth: None,
            regular: false,
        }
    }

    fn next(&mut self, bar: &Bar, _src: f64, out: &mut [f64]) {
        out[0] = f64::NAN;
        if bar.span >= DAILY_PERIOD_SECS {
            return;
        }
        let ended = self.session;
        let Some(opens) = self.session.next(bar.date, bar.phase) else {
            return;
        };
        let len = self.priors.len();
        if opens {
            let whole = |rth: i64| {
                let first = self.today.points.first();
                ended.count > 1
                    || first.is_some_and(|&(t, _)| {
                        (t - rth) as f64 <= bar.time as f64 - bar.regular_open
                    })
            };
            let prior = self.regular && ended.clean && len > 0;
            if let Some(rth) = self.rth.filter(|&rth| prior && whole(rth)) {
                self.priors[self.pos] = Arc::new(Curve {
                    rth,
                    points: self.today.points.clone(),
                });
                self.pos = (self.pos + 1) % len;
                self.count = (self.count + 1).min(len);
            }
            self.today.points.clear();
            (self.rth, self.regular) = (None, false);
        }
        let cum = self.today.points.last().map_or(0.0, |&(_, c)| c) + bar.volume;
        self.today.points.push((bar.time, cum));
        if self.rth.is_none() && bar.regular_open.is_finite() {
            self.rth = Some(bar.regular_open as i64);
        }
        self.regular |= bar.phase == 1.0;
        if !self.session.clean || self.count == 0 {
            return;
        }
        let newest = |k: usize| &self.priors[(self.pos + 2 * len - 1 - k) % len];
        let Some(rth) = self.rth else {
            return;
        };
        let elapsed = bar.time - rth;
        let sum: f64 = (0..self.count).map(|k| newest(k).cum_at(elapsed)).sum();
        let mean = sum / self.count as f64;
        if mean != 0.0 {
            out[0] = cum / mean;
        }
    }
}

#[must_use]
pub fn compute(bars: &Bars, src: &[f64], p: &Params) -> Vec<Vec<f64>> {
    stream::run::<State>(bars, src, p)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::primitives::civil;

    /// Identical volume per slot on 15m bars, 04:00 to 20:00 ET, Wed
    /// 2024-03-06 to Tue 03-12: DST began on Sun 03-10, moving the open from
    /// 14:30Z to 13:30Z. Wed 03-06 is the first session and serves as a prior:
    /// Thu reads it alone, Fri the two it holds.
    #[test]
    fn a_session_after_a_dst_change_reads_its_own_open() {
        let (mut time, mut volume, mut date, mut phase, mut open) =
            (vec![], vec![], vec![], vec![], vec![]);
        for d in [
            20_240_306_u32,
            20_240_307,
            20_240_308,
            20_240_311,
            20_240_312,
        ] {
            let day = civil::days(f64::from(d)).unwrap() * 86_400;
            let utc_hour = if d < 20_240_310 { 14 } else { 13 };
            for k in 0..64_i64 {
                let minute = 240 + 15 * k;
                time.push(day + utc_hour * 3_600 + 1_800 + (minute - 570) * 60);
                volume.push(100.0 + k as f64);
                date.push(f64::from(d));
                phase.push(match minute {
                    ..570 => 0.0,
                    570..960 => 1.0,
                    _ => 2.0,
                });
                open.push((day + utc_hour * 3_600 + 1_800) as f64);
            }
        }
        let bars = Bars {
            time: &time,
            volume: &volume,
            session_date: &date,
            session_phase: &phase,
            regular_open: &open,
            ..Bars::default()
        };
        let rvol = &compute(&bars, &volume, &Params { length: 2 })[0];
        assert!(rvol[..64].iter().all(|v| v.is_nan()));
        for (i, v) in rvol[64..].iter().enumerate() {
            assert!((v - 1.0).abs() < 1e-12, "bar {}: {v}", i + 64);
        }
    }

    /// History that begins part way into a session, in its premarket or its
    /// regular hours, reads as if it began at the next one: the missing
    /// morning never counts as none traded. One that begins with the session
    /// serves as a prior.
    #[test]
    fn a_first_session_begun_part_way_in_is_no_prior() {
        let run = |bars: &[Bar]| {
            let (mut s, mut out) = (State::new(&Params::default()), [0.0]);
            bars.iter()
                .map(|b| {
                    s.next(b, b.close, &mut out);
                    out[0].to_bits()
                })
                .collect::<Vec<_>>()
        };
        let all = stream::synthetic_15m();
        let next = all.iter().position(|b| b.date != all[0].date).unwrap();
        assert!(f64::from_bits(run(&all)[next]).is_finite());
        for from in [1, next / 2] {
            assert!(
                run(&all[from..])[next - from..] == run(&all[next..]),
                "{from}"
            );
        }
    }

    /// Commit and restore (`clone_from`) share the priors, never copy them.
    #[test]
    fn a_restore_shares_the_priors() {
        let mut a = State::new(&Params { length: 2 });
        a.priors[0] = Curve {
            rth: 0,
            points: vec![(0, 1.0)],
        }
        .into();
        let mut b = State::new(&Params { length: 2 });
        b.clone_from(&a);
        assert_eq!(a.priors[0].points.as_ptr(), b.priors[0].points.as_ptr());
    }
}
