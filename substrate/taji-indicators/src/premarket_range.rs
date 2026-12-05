//! Premarket range: each session's running premarket high/low, frozen from the open. The first session in the data, one without premarket bars, and a session from its first unclassified (NaN-phase) bar on are NaN; daily+ bars are NaN.

use serde::{Deserialize, Serialize};

use crate::Bars;
use crate::stream::{self, Bar, Stream};
use crate::ta::Session;

/// One day, in seconds: the intraday-only guard.
const DAILY_PERIOD_SECS: i64 = 86_400;

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Params {}

pub const OUTPUTS: &[&str] = &["pm_high", "pm_low"];

#[derive(Clone, Debug)]
pub struct State {
    session: Session,
    started: bool,
    forming: bool,
    high: f64,
    low: f64,
}

impl Stream for State {
    type Params = Params;
    const OUTPUTS: &'static [&'static str] = OUTPUTS;

    fn new(_p: &Params) -> Self {
        Self {
            session: Session::default(),
            started: false,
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
            (self.started, self.forming) = (false, true);
            (self.high, self.low) = (f64::NEG_INFINITY, f64::INFINITY);
        }
        if self.session.count == 1 || !self.session.clean {
            return;
        }
        self.started |= bar.phase == 0.0;
        if !self.started {
            return;
        }
        if self.forming && bar.phase == 0.0 {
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
