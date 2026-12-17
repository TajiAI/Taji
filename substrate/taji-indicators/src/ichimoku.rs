//! Ichimoku: tenkan, kijun, chikou (the close) drawn `displacement − 1` bars back and the senkou
//! spans and the Kumo lines as far forward (`Def::offsets`); the stream and `compute` emit all seven unshifted.

use serde::{Deserialize, Serialize};

use crate::Bars;
use crate::stream::{self, Bar, Stream, clone_fields};
use crate::ta::Extreme;

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Params {
    pub conversion_length: u32,
    pub base_length: u32,
    pub leading_span_b_length: u32,
    pub displacement: u32,
}

impl Default for Params {
    fn default() -> Self {
        Self {
            conversion_length: 9,
            base_length: 26,
            leading_span_b_length: 52,
            displacement: 26,
        }
    }
}

pub const OUTPUTS: &[&str] = &[
    "tenkan",
    "kijun",
    "chikou",
    "senkou_a",
    "senkou_b",
    "kumo_upper",
    "kumo_lower",
];

/// `(highest(high) + lowest(low))/2` over a window.
#[derive(Debug)]
struct Mid {
    high: Extreme,
    low: Extreme,
}

clone_fields!(Mid { high, low });

impl Mid {
    fn new(length: u32) -> Self {
        Self {
            high: Extreme::highest(length as usize),
            low: Extreme::lowest(length as usize),
        }
    }

    fn next(&mut self, bar: &Bar) -> f64 {
        (self.high.next(bar.high) + self.low.next(bar.low)) / 2.0
    }
}

#[derive(Debug)]
pub struct State {
    tenkan: Mid,
    kijun: Mid,
    span_b: Mid,
}

clone_fields!(State {
    tenkan,
    kijun,
    span_b
});

impl Stream for State {
    type Params = Params;
    const OUTPUTS: &'static [&'static str] = OUTPUTS;

    fn new(p: &Params) -> Self {
        Self {
            tenkan: Mid::new(p.conversion_length),
            kijun: Mid::new(p.base_length),
            span_b: Mid::new(p.leading_span_b_length),
        }
    }

    fn next(&mut self, bar: &Bar, _src: f64, out: &mut [f64]) {
        let tenkan = self.tenkan.next(bar);
        let kijun = self.kijun.next(bar);
        out[0] = tenkan;
        out[1] = kijun;
        out[2] = bar.close;
        let (a, b) = ((tenkan + kijun) / 2.0, self.span_b.next(bar));
        out[3] = a;
        out[4] = b;
        // `a > b ? a : b` and `a < b ? a : b`: a NaN compares false and yields `b`.
        out[5] = if a > b { a } else { b };
        out[6] = if a < b { a } else { b };
    }
}

/// Chikou draws `displacement − 1` bars behind, the leads as far ahead.
#[must_use]
pub fn offsets(p: &Params) -> Vec<i32> {
    let d = i32::try_from(p.displacement).unwrap_or(i32::MAX) - 1;
    vec![0, 0, -d, d, d, d, d]
}

#[must_use]
pub fn compute(bars: &Bars, src: &[f64], p: &Params) -> Vec<Vec<f64>> {
    stream::run::<State>(bars, src, p)
}
