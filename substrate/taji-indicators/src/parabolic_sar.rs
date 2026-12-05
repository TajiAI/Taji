//! `ta.sar`: Wilder's stop-and-reverse, clamped to the prior two bars' range; the stop under a long, over a short.

use serde::{Deserialize, Serialize};

use crate::Bars;
use crate::stream::{self, Bar, Stream, clone_fields};

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Params {
    pub start: f64,
    pub increment: f64,
    pub maximum: f64,
}

impl Default for Params {
    fn default() -> Self {
        Self {
            start: 0.02,
            increment: 0.02,
            maximum: 0.2,
        }
    }
}

pub const OUTPUTS: &[&str] = &["sar"];

#[derive(Debug)]
pub struct State {
    start: f64,
    increment: f64,
    maximum: f64,
    seen: usize,
    first_close: f64,
    /// The prior bar's high and low, then the one before.
    high1: f64,
    low1: f64,
    high2: f64,
    low2: f64,
    is_long: bool,
    sar: f64,
    ep: f64,
    af: f64,
}

clone_fields!(State {
    start,
    increment,
    maximum,
    seen,
    first_close,
    high1,
    low1,
    high2,
    low2,
    is_long,
    sar,
    ep,
    af
});

impl Stream for State {
    type Params = Params;
    const OUTPUTS: &'static [&'static str] = OUTPUTS;

    fn new(p: &Params) -> Self {
        Self {
            start: p.start,
            increment: p.increment,
            maximum: p.maximum,
            seen: 0,
            first_close: f64::NAN,
            high1: f64::NAN,
            low1: f64::NAN,
            high2: f64::NAN,
            low2: f64::NAN,
            is_long: false,
            sar: f64::NAN,
            ep: f64::NAN,
            af: p.start,
        }
    }

    /// Seeded on
    /// bar 1, which then steps and can reverse like any later bar.
    fn next(&mut self, bar: &Bar, _src: f64, out: &mut [f64]) {
        out.fill(f64::NAN);
        if self.seen > 0 {
            let mut first = self.seen == 1;
            if first {
                self.is_long = bar.close > self.first_close;
                (self.sar, self.ep) = if self.is_long {
                    (self.low1, bar.high)
                } else {
                    (self.high1, bar.low)
                };
                self.af = self.start;
            }
            self.sar += self.af * (self.ep - self.sar);
            if self.is_long && self.sar > bar.low {
                (first, self.is_long) = (true, false);
                (self.sar, self.ep) = (bar.high.max(self.ep), bar.low);
                self.af = self.start;
            } else if !self.is_long && self.sar < bar.high {
                (first, self.is_long) = (true, true);
                (self.sar, self.ep) = (bar.low.min(self.ep), bar.high);
                self.af = self.start;
            }
            let extreme = if self.is_long { bar.high } else { bar.low };
            let extends = if self.is_long {
                extreme > self.ep
            } else {
                extreme < self.ep
            };
            if !first && extends {
                self.ep = extreme;
                self.af = (self.af + self.increment).min(self.maximum);
            }
            // On bar 1 the bar before last is NaN, which `min` and `max` skip.
            self.sar = if self.is_long {
                self.sar.min(self.low1).min(self.low2)
            } else {
                self.sar.max(self.high1).max(self.high2)
            };
            out[0] = self.sar;
        } else {
            self.first_close = bar.close;
        }
        self.seen = self.seen.saturating_add(1);
        (self.high2, self.low2) = (self.high1, self.low1);
        (self.high1, self.low1) = (bar.high, bar.low);
    }
}

#[must_use]
pub fn compute(bars: &Bars, src: &[f64], p: &Params) -> Vec<Vec<f64>> {
    stream::run::<State>(bars, src, p)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bar_one_steps_and_can_reverse() {
        let mut s = State::new(&Params::default());
        let mut out = [0.0];
        let bars = [
            (10.0, 8.0, 9.0),
            (15.0, 7.0, 12.0),
            (13.0, 9.0, 10.0),
            (11.0, 6.0, 7.0),
            (9.0, 5.0, 6.0),
            (16.0, 10.0, 15.0),
        ];
        let got: Vec<f64> = bars
            .iter()
            .map(|&(high, low, close)| {
                let bar = Bar {
                    high,
                    low,
                    close,
                    ..Bar::default()
                };
                s.next(&bar, close, &mut out);
                out[0]
            })
            .collect();
        // Bar 1 closes up, so it seeds long at bar 0's low; the step lands over
        // bar 1's low and reverses short at bar 1's high.
        let want = [f64::NAN, 15.0, 15.0, 15.0, 14.64, 5.0];
        crate::stream::testkit::close("sar", &got, &want);
    }

    #[test]
    fn an_equal_close_on_bar_one_seeds_short() {
        let mut s = State::new(&Params::default());
        let mut out = [0.0];
        let got: Vec<f64> = [(10.0, 8.0, 9.0), (9.5, 8.5, 9.0), (9.4, 8.0, 8.2)]
            .iter()
            .map(|&(high, low, close)| {
                let bar = Bar {
                    high,
                    low,
                    close,
                    ..Bar::default()
                };
                s.next(&bar, close, &mut out);
                out[0]
            })
            .collect();
        // Short from bar 0's high: the step to 9.97 is clamped up to it.
        crate::stream::testkit::close("sar", &got, &[f64::NAN, 10.0, 10.0]);
    }
}
