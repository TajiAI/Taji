//! Supertrend (Olivier Seban): bands `factor·atr` above and below the bar's midpoint, each ratcheting toward price;
//! the line rides the upper band in a downtrend and the lower band in an uptrend, switching when the close crosses
//! the band it rides. `body_middle`, `(open + close) / 2` from the second bar, is the edge of the two trend fills.

use serde::{Deserialize, Serialize};

use crate::Bars;
use crate::stream::{self, Bar, Stream, clone_fields};
use crate::ta::Atr;

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Params {
    pub factor: f64,
    pub atr_length: u32,
}

impl Default for Params {
    fn default() -> Self {
        Self {
            factor: 3.0,
            atr_length: 10,
        }
    }
}

pub const OUTPUTS: &[&str] = &["uptrend", "downtrend", "body_middle"];

#[derive(Debug)]
pub struct State {
    factor: f64,
    atr: Atr,
    started: bool,
    last_close: f64,
    /// The last bar's bands; NaN until the ATR fills.
    upper: f64,
    lower: f64,
    /// Riding the upper band; a series opens in a downtrend.
    falling: bool,
}

clone_fields!(State {
    factor,
    atr,
    started,
    last_close,
    upper,
    lower,
    falling
});

impl Stream for State {
    type Params = Params;
    const OUTPUTS: &'static [&'static str] = OUTPUTS;

    fn new(p: &Params) -> Self {
        Self {
            factor: p.factor,
            atr: Atr::new(p.atr_length as usize),
            started: false,
            last_close: f64::NAN,
            upper: f64::NAN,
            lower: f64::NAN,
            falling: true,
        }
    }

    fn next(&mut self, bar: &Bar, _src: f64, out: &mut [f64]) {
        out.fill(f64::NAN);
        if std::mem::replace(&mut self.started, true) {
            out[2] = (bar.open + bar.close) / 2.0;
        }
        let atr = self.atr.next(bar.high, bar.low, bar.close);
        let last_close = std::mem::replace(&mut self.last_close, bar.close);
        if !atr.is_finite() {
            return;
        }
        let mid = (bar.high + bar.low) / 2.0;
        let (fresh_upper, fresh_lower) = (mid + self.factor * atr, mid - self.factor * atr);
        // The upper band only falls and the lower only rises, until the last close breaks through
        // one; then, and on the first band, it restarts at the fresh band.
        let first = self.upper.is_nan();
        let upper = if first || fresh_upper < self.upper || last_close > self.upper {
            fresh_upper
        } else {
            self.upper
        };
        let lower = if first || fresh_lower > self.lower || last_close < self.lower {
            fresh_lower
        } else {
            self.lower
        };
        if !first {
            self.falling = if self.falling {
                bar.close <= upper
            } else {
                bar.close < lower
            };
        }
        if self.falling {
            out[1] = upper;
        } else {
            out[0] = lower;
        }
        (self.upper, self.lower) = (upper, lower);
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
    fn it_starts_down_on_its_first_atr_bar() {
        let mut s = State::new(&Params {
            factor: 1.0,
            atr_length: 2,
        });
        let mut out = [0.0; 3];
        let mut step = |high, low, close| {
            let bar = Bar {
                high,
                low,
                close,
                ..Bar::default()
            };
            s.next(&bar, close, &mut out);
            out
        };
        let opening = step(10.0, 8.0, 9.0);
        assert!(
            opening.iter().all(|v| v.is_nan()),
            "the first bar is na throughout"
        );
        let first = step(11.0, 9.0, 10.0);
        assert!(first[0].is_nan(), "no uptrend on the first ATR bar");
        assert_eq!(first[1], 12.0, "hl2 + atr: the upper band");
        assert_eq!(
            first[2], 5.0,
            "(open + close) / 2 with the default open of 0"
        );
        let flipped = step(15.0, 12.0, 14.5);
        assert_eq!(flipped[0], 10.0, "a close over the upper band turns it up");
        assert!(flipped[1].is_nan());
    }
}
