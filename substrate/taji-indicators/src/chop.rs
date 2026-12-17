//! Choppiness index: `100·log10(Σ true range / (highest high − lowest low)) / log10(length)` over `length`.

use serde::{Deserialize, Serialize};

use crate::Bars;
use crate::stream::{self, Bar, Stream, clone_fields};
use crate::ta::{Extreme, Sum, Tr};

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Params {
    pub length: u32,
}

impl Default for Params {
    fn default() -> Self {
        Self { length: 14 }
    }
}

pub const OUTPUTS: &[&str] = &["chop"];

#[derive(Debug)]
pub struct State {
    scale: f64,
    tr: Tr,
    total: Sum,
    high: Extreme,
    low: Extreme,
}

clone_fields!(State {
    scale,
    tr,
    total,
    high,
    low
});

impl Stream for State {
    type Params = Params;
    const OUTPUTS: &'static [&'static str] = OUTPUTS;

    fn new(p: &Params) -> Self {
        let len = p.length as usize;
        Self {
            scale: libm::log10(len as f64),
            // `ta.atr(1)` is the true range itself, `high − low` on bar 0.
            tr: Tr::new(true),
            total: Sum::new(len),
            high: Extreme::highest(len),
            low: Extreme::lowest(len),
        }
    }

    fn next(&mut self, bar: &Bar, _src: f64, out: &mut [f64]) {
        let total = self.total.next(self.tr.next(bar.high, bar.low, bar.close));
        let range = self.high.next(bar.high) - self.low.next(bar.low);
        out[0] = if self.scale == 0.0 {
            f64::NAN
        } else {
            100.0 * libm::log10(total / range) / self.scale
        };
    }
}

#[must_use]
pub fn compute(bars: &Bars, src: &[f64], p: &Params) -> Vec<Vec<f64>> {
    stream::run::<State>(bars, src, p)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stream::testkit::bars;

    #[test]
    fn length_one_divides_by_log10_of_one_and_is_never_a_value() {
        let mut s = State::new(&Params { length: 1 });
        let mut out = [0.0];
        for bar in bars(40) {
            s.next(&bar, bar.close, &mut out);
            assert!(out[0].is_nan(), "{}", out[0]);
        }
    }
}
