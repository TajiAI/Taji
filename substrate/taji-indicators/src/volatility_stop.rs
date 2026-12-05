//! Volatility stop: a trailing stop `multiplier·atr` from the source's extreme since the trend began, below it while
//! long and above it while short, flipping when the source crosses it; one column, plotted from the first bar.

use serde::{Deserialize, Serialize};

use crate::Bars;
use crate::stream::{self, Bar, Stream, clone_fields};
use crate::ta::{Atr, Tr};

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Params {
    pub length: u32,
    pub multiplier: f64,
}

impl Default for Params {
    fn default() -> Self {
        Self {
            length: 20,
            multiplier: 2.0,
        }
    }
}

pub const OUTPUTS: &[&str] = &["stop"];

#[derive(Debug)]
pub struct State {
    multiplier: f64,
    atr: Atr,
    /// The bar's own true range, the stop's distance until the ATR fills; na on the first bar.
    range: Tr,
    uptrend: bool,
    /// The source's high since the trend turned up, or its low since it turned down; NaN before the first source.
    extreme: f64,
    stop: f64,
}

clone_fields!(State {
    multiplier,
    atr,
    range,
    uptrend,
    extreme,
    stop
});

impl Stream for State {
    type Params = Params;
    const OUTPUTS: &'static [&'static str] = OUTPUTS;

    fn new(p: &Params) -> Self {
        Self {
            multiplier: p.multiplier,
            atr: Atr::new(p.length as usize),
            range: Tr::new(false),
            uptrend: true,
            extreme: f64::NAN,
            stop: f64::NAN,
        }
    }

    fn next(&mut self, bar: &Bar, src: f64, out: &mut [f64]) {
        out.fill(f64::NAN);
        let scaled = self.atr.next(bar.high, bar.low, bar.close) * self.multiplier;
        let range = self.range.next(bar.high, bar.low, bar.close);
        if src.is_nan() {
            return;
        }
        let distance = if scaled.is_nan() { range } else { scaled };
        let started = !self.extreme.is_nan();
        self.extreme = if self.uptrend {
            self.extreme.max(src)
        } else {
            self.extreme.min(src)
        };
        let candidate = if self.uptrend {
            self.extreme - distance
        } else {
            self.extreme + distance
        };
        // A long stop only rises and a short one only falls; with no stop or
        // no distance yet it sits on the source.
        self.stop = if self.stop.is_nan() || candidate.is_nan() {
            src
        } else if self.uptrend {
            self.stop.max(candidate)
        } else {
            self.stop.min(candidate)
        };
        // The difference, not `src >= stop`: an infinite source on an equal stop is no uptrend.
        let uptrend = src - self.stop >= 0.0;
        if started && uptrend != self.uptrend {
            self.extreme = src;
            self.stop = if uptrend {
                src - distance
            } else {
                src + distance
            };
        }
        self.uptrend = uptrend;
        out[0] = self.stop;
    }
}

#[must_use]
pub fn compute(bars: &Bars, src: &[f64], p: &Params) -> Vec<Vec<f64>> {
    stream::run::<State>(bars, src, p)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(p: &Params, rows: &[(f64, f64, f64)]) -> Vec<f64> {
        let mut s = State::new(p);
        let mut out = [0.0];
        rows.iter()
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
            .collect()
    }

    #[test]
    fn it_starts_at_the_source_then_trails_by_the_true_range_while_atr_is_na() {
        let p = Params {
            length: 4,
            multiplier: 2.0,
        };
        let stops = run(
            &p,
            &[(11.0, 9.0, 10.0), (13.0, 11.0, 12.0), (15.0, 12.0, 14.0)],
        );
        assert_eq!(stops[0], 10.0, "the first stop is the source");
        // bar 1: tr = max(2, 3, 1) = 3 stands in for atr·2; max 12 - 3 = 9 is under 10.
        assert_eq!(stops[1], 10.0);
        // bar 2: tr = max(3, 3, 0) = 3; max 14 - 3 = 11 ratchets over 10.
        assert_eq!(stops[2], 11.0);
    }

    #[test]
    fn it_flips_on_a_source_under_the_stop_and_recomputes_it_that_bar() {
        let p = Params {
            length: 2,
            multiplier: 1.0,
        };
        // tr = 2, 2 (atr(2) = 2 from bar 1), then a drop: tr = 8 on bar 2, atr = 5.
        let stops = run(
            &p,
            &[(11.0, 9.0, 10.0), (12.0, 10.0, 11.0), (11.0, 3.0, 4.0)],
        );
        assert_eq!(stops[0], 10.0);
        // bar 1: atr 2; max 11 - 2 = 9 under 10; the stop stays 10; 11 - 10 >= 0 is up.
        assert_eq!(stops[1], 10.0);
        // bar 2: the up stop stays 10; 4 - 10 < 0 flips: min 4 + atr 5.
        assert_eq!(stops[2], 9.0);
    }

    #[test]
    fn a_source_equal_to_the_stop_is_an_uptrend() {
        let p = Params {
            length: 2,
            multiplier: 1.0,
        };
        let mut s = State::new(&p);
        let mut out = [0.0];
        let bar = Bar {
            high: 10.0,
            low: 10.0,
            close: 10.0,
            ..Bar::default()
        };
        for _ in 0..3 {
            s.next(&bar, 10.0, &mut out);
            assert_eq!(out[0], 10.0);
            assert!(s.uptrend);
        }
    }
}
