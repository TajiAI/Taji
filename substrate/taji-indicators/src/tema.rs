//! Triple exponential moving average: `3·(e1 − e2) + e3` of cascaded EMAs of close.

use serde::{Deserialize, Serialize};

use crate::Bars;
use crate::stream::{self, Bar, Ema, Stream, clone_fields};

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

pub const OUTPUTS: &[&str] = &["tema"];

#[derive(Debug)]
pub struct State {
    e1: Ema,
    e2: Ema,
    e3: Ema,
}

clone_fields!(State { e1, e2, e3 });

impl Stream for State {
    type Params = Params;
    const OUTPUTS: &'static [&'static str] = OUTPUTS;

    fn new(p: &Params) -> Self {
        let len = p.length as usize;
        Self {
            e1: Ema::new(len),
            e2: Ema::new(len),
            e3: Ema::new(len),
        }
    }

    fn next(&mut self, bar: &Bar, _src: f64, out: &mut [f64]) {
        let e1 = self.e1.next(bar.close);
        let e2 = self.e2.next(e1);
        out[0] = 3.0 * (e1 - e2) + self.e3.next(e2);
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
    fn first_value_at_three_lengths_minus_three() {
        let close: Vec<f64> = (0..20).map(|i| f64::from(i % 5)).collect();
        let bars = Bars {
            close: &close,
            ..Bars::default()
        };
        let got = compute(&bars, &close, &Params { length: 4 }).remove(0);
        assert_eq!(got.iter().position(|v| !v.is_nan()), Some(9));
    }
}
