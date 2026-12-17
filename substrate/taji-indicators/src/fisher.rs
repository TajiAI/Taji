//! Fisher transform of `src` (hl2) over `length`, and its one-bar-lagged trigger.

use serde::{Deserialize, Serialize};

use crate::Bars;
use crate::stream::{self, Bar, Stream, clone_fields};
use crate::ta::Extreme;

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Params {
    pub length: u32,
}

impl Default for Params {
    fn default() -> Self {
        Self { length: 9 }
    }
}

pub const OUTPUTS: &[&str] = &["fisher", "trigger"];

#[derive(Debug)]
pub struct State {
    high: Extreme,
    low: Extreme,
    /// `nz(value[1], 0)`, the clamped value.
    prev_value: f64,
    /// `nz(fish[1], 0)`.
    prev_fish: f64,
    /// `fish[1]`, na before bar 1 and through warm-up: the trigger.
    last_fish: f64,
}

clone_fields!(State {
    high,
    low,
    prev_value,
    prev_fish,
    last_fish
});

impl Stream for State {
    type Params = Params;
    const OUTPUTS: &'static [&'static str] = OUTPUTS;

    fn new(p: &Params) -> Self {
        let length = p.length as usize;
        Self {
            high: Extreme::highest(length),
            low: Extreme::lowest(length),
            prev_value: 0.0,
            prev_fish: 0.0,
            last_fish: f64::NAN,
        }
    }

    fn next(&mut self, _bar: &Bar, src: f64, out: &mut [f64]) {
        let (hh, ll) = (self.high.next(src), self.low.next(src));
        let range = hh - ll;
        // `x/0 -> na`; a NaN range (warm-up) also falls through to NaN.
        let raw = if range == 0.0 {
            f64::NAN
        } else {
            (src - ll) / range - 0.5
        };
        let v1 = 0.66 * raw + 0.67 * self.prev_value;
        let value = if v1 > 0.99 {
            0.999
        } else if v1 < -0.99 {
            -0.999
        } else {
            v1
        };
        let fish = 0.5 * libm::log((1.0 + value) / (1.0 - value)) + 0.5 * self.prev_fish;
        out[0] = fish;
        out[1] = self.last_fish;
        self.prev_value = if value.is_finite() { value } else { 0.0 };
        self.prev_fish = if fish.is_finite() { fish } else { 0.0 };
        self.last_fish = fish;
    }
}

#[must_use]
pub fn compute(bars: &Bars, src: &[f64], p: &Params) -> Vec<Vec<f64>> {
    stream::run::<State>(bars, src, p)
}
