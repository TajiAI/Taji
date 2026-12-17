//! Envelope: an SMA (or EMA) basis and the bands `percent` above and below it.

use serde::{Deserialize, Serialize};

use crate::Bars;
use crate::stream::{self, Bar, Stream, clone_fields};
use crate::ta::Ma;

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Params {
    pub length: u32,
    pub percent: f64,
    pub exponential: bool,
}

impl Default for Params {
    fn default() -> Self {
        Self {
            length: 20,
            percent: 10.0,
            exponential: false,
        }
    }
}

pub const OUTPUTS: &[&str] = &["basis", "upper", "lower"];

#[derive(Debug)]
pub struct State {
    basis: Ma,
    k: f64,
}

clone_fields!(State { basis, k });

impl Stream for State {
    type Params = Params;
    const OUTPUTS: &'static [&'static str] = OUTPUTS;

    fn new(p: &Params) -> Self {
        let kind = if p.exponential { "ema" } else { "sma" };
        Self {
            basis: Ma::new(kind, p.length as usize),
            k: p.percent / 100.0,
        }
    }

    fn next(&mut self, _bar: &Bar, src: f64, out: &mut [f64]) {
        let basis = self.basis.next(src, f64::NAN);
        out[0] = basis;
        out[1] = basis * (1.0 + self.k);
        out[2] = basis * (1.0 - self.k);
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
    fn an_ema_basis_starts_at_the_sma_seed() {
        let src: Vec<f64> = (0..10).map(f64::from).collect();
        let p = Params {
            length: 4,
            percent: 10.0,
            exponential: true,
        };
        let got = compute(&Bars::default(), &src, &p);
        assert_eq!(got[0].iter().position(|v| !v.is_nan()), Some(3));
        assert_eq!(got[0][3], 1.5);
        assert!((got[1][3] - 1.65).abs() < 1e-12 && (got[2][3] - 1.35).abs() < 1e-12);
    }
}
