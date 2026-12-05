//! `ppo`: `100 · (ma(fast) − ma(slow)) / ma(slow)`, NaN on a zero slow MA; its signal MA and their difference.

use crate::Bars;
use crate::stream::{self, Bar, Stream, clone_fields};
use crate::ta::Ma;

pub use crate::macd::Params;

pub const OUTPUTS: &[&str] = &["hist", "ppo", "signal"];

#[derive(Debug)]
pub struct State {
    fast: Ma,
    slow: Ma,
    signal: Ma,
}

clone_fields!(State { fast, slow, signal });

impl Stream for State {
    type Params = Params;
    const OUTPUTS: &'static [&'static str] = OUTPUTS;

    fn new(p: &Params) -> Self {
        Self {
            fast: Ma::new(&p.osc_ma_type, p.fast as usize),
            slow: Ma::new(&p.osc_ma_type, p.slow as usize),
            signal: Ma::new(&p.signal_ma_type, p.signal as usize),
        }
    }

    fn next(&mut self, _bar: &Bar, src: f64, out: &mut [f64]) {
        let (fast, slow) = (self.fast.next(src, 0.0), self.slow.next(src, 0.0));
        let ppo = if slow == 0.0 || slow.is_nan() {
            f64::NAN
        } else {
            100.0 * (fast - slow) / slow
        };
        let signal = self.signal.next(ppo, 0.0);
        out.copy_from_slice(&[ppo - signal, ppo, signal]);
    }
}

#[must_use]
pub fn compute(bars: &Bars, src: &[f64], p: &Params) -> Vec<Vec<f64>> {
    stream::run::<State>(bars, src, p)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::primitives::ma_of;
    use crate::stream::testkit::{bars, close};

    #[test]
    fn ppo_is_percent_of_the_slow_ma_and_a_zero_slow_is_na() {
        let src: Vec<f64> = bars(120).iter().map(|b| b.close).collect();
        for (osc, sig) in [("ema", "ema"), ("sma", "sma")] {
            let p = Params {
                osc_ma_type: osc.into(),
                signal_ma_type: sig.into(),
                ..Params::default()
            };
            let got = compute(&Bars::default(), &src, &p);
            let (f, s) = (ma_of(osc, &src, &[], 12), ma_of(osc, &src, &[], 26));
            let ppo: Vec<f64> = f.iter().zip(&s).map(|(f, s)| 100.0 * (f - s) / s).collect();
            let signal = ma_of(sig, &ppo, &[], 9);
            let hist: Vec<f64> = ppo.iter().zip(&signal).map(|(p, s)| p - s).collect();
            close("hist", &got[0], &hist);
            close("ppo", &got[1], &ppo);
            close("signal", &got[2], &signal);
        }
        let got = compute(&Bars::default(), &[0.0; 40], &Params::default());
        assert!(got.iter().flatten().all(|v| v.is_nan()));
    }
}
