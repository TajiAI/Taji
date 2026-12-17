//! Opening range: the running high/low of the first `minutes` of each session's regular hours, frozen after. The first session in the data, one without regular bars, and a session from its first unclassified (NaN-phase) bar on are NaN; daily+ bars are NaN.

use serde::{Deserialize, Serialize};

use crate::Bars;
use crate::stream::{self, Bar, Stream};
use crate::ta::Session;

/// One day, in seconds: the intraday-only guard.
const DAILY_PERIOD_SECS: i64 = 86_400;

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Params {
    pub minutes: u32,
}

impl Default for Params {
    fn default() -> Self {
        Self { minutes: 15 }
    }
}

pub const OUTPUTS: &[&str] = &["or_high", "or_low"];

#[derive(Clone, Debug)]
pub struct State {
    window_secs: i64,
    session: Session,
    /// The window's end, set at the session's first regular bar.
    window_end: Option<i64>,
    forming: bool,
    high: f64,
    low: f64,
}

impl Stream for State {
    type Params = Params;
    const OUTPUTS: &'static [&'static str] = OUTPUTS;

    fn new(p: &Params) -> Self {
        Self {
            window_secs: i64::from(p.minutes) * 60,
            session: Session::default(),
            window_end: None,
            forming: true,
            high: f64::NEG_INFINITY,
            low: f64::INFINITY,
        }
    }

    fn next(&mut self, bar: &Bar, _src: f64, out: &mut [f64]) {
        out.fill(f64::NAN);
        if bar.span >= DAILY_PERIOD_SECS {
            return;
        }
        let Some(opens) = self.session.next(bar.date, bar.phase) else {
            return;
        };
        if opens {
            (self.window_end, self.forming) = (None, true);
            (self.high, self.low) = (f64::NEG_INFINITY, f64::INFINITY);
        }
        // The first session may start mid-session in the data.
        if self.session.count == 1 || !self.session.clean {
            return;
        }
        let window_end = match self.window_end {
            Some(end) => end,
            None if bar.phase == 1.0 => *self.window_end.insert(bar.time + self.window_secs),
            None => return,
        };
        if self.forming && bar.time < window_end && bar.phase == 1.0 {
            self.high = self.high.max(bar.high);
            self.low = self.low.min(bar.low);
        } else {
            self.forming = false;
        }
        out[0] = self.high;
        out[1] = self.low;
    }
}

#[must_use]
pub fn compute(bars: &Bars, src: &[f64], p: &Params) -> Vec<Vec<f64>> {
    stream::run::<State>(bars, src, p)
}
