//! McGinley dynamic: `mg[1] + (close − mg[1]) / (length·(close/mg[1])⁴)`, started at `ta.ema(close, length)`.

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
        Self { length: 14 }
    }
}

pub const OUTPUTS: &[&str] = &["mg"];

#[derive(Debug)]
pub struct State {
    len: f64,
    ema: Ema,
    prev: f64,
}

clone_fields!(State { len, ema, prev });

impl Stream for State {
    type Params = Params;
    const OUTPUTS: &'static [&'static str] = OUTPUTS;

    fn new(p: &Params) -> Self {
        Self {
            len: f64::from(p.length),
            ema: Ema::new(p.length as usize),
            prev: f64::NAN,
        }
    }

    fn next(&mut self, bar: &Bar, _src: f64, out: &mut [f64]) {
        let c = bar.close;
        let e = self.ema.next(c);
        self.prev = if self.prev.is_nan() {
            e
        } else {
            self.prev + (c - self.prev) / (self.len * (c / self.prev).powi(4))
        };
        out[0] = self.prev;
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
    fn starts_at_the_ema_seed() {
        let close = [10.0, 12.0, 14.0, 16.0, 18.0];
        let bars = Bars {
            close: &close,
            ..Bars::default()
        };
        let got = compute(&bars, &close, &Params { length: 3 }).remove(0);
        assert_eq!(got.iter().position(|v| !v.is_nan()), Some(2));
        assert_eq!(got[2], 12.0);
    }
}
