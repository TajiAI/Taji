//! `macd`: `ma(src, fast) − ma(src, slow)`, its `signal` MA and their difference; each MA an EMA or SMA.

use serde::{Deserialize, Serialize};

use crate::Bars;
use crate::stream::{self, Bar, Stream, clone_fields};
use crate::ta::Ma;

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Params {
    pub fast: u32,
    pub slow: u32,
    pub signal: u32,
    /// `"ema"` or `"sma"`.
    pub osc_ma_type: String,
    pub signal_ma_type: String,
}

impl Default for Params {
    fn default() -> Self {
        Self {
            fast: 12,
            slow: 26,
            signal: 9,
            osc_ma_type: "ema".into(),
            signal_ma_type: "ema".into(),
        }
    }
}

pub const OUTPUTS: &[&str] = &["hist", "macd", "signal"];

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
        let macd = self.fast.next(src, 0.0) - self.slow.next(src, 0.0);
        let signal = self.signal.next(macd, 0.0);
        out.copy_from_slice(&[macd - signal, macd, signal]);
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

    fn closes(n: usize) -> Vec<f64> {
        bars(n).iter().map(|b| b.close).collect()
    }

    #[test]
    fn each_ma_type_follows_its_own_batch_ma() {
        let src = closes(200);
        for (osc, sig) in [
            ("ema", "ema"),
            ("sma", "ema"),
            ("ema", "sma"),
            ("sma", "sma"),
        ] {
            let p = Params {
                osc_ma_type: osc.into(),
                signal_ma_type: sig.into(),
                ..Params::default()
            };
            let got = compute(&Bars::default(), &src, &p);
            let (f, s) = (ma_of(osc, &src, &[], 12), ma_of(osc, &src, &[], 26));
            let macd: Vec<f64> = f.iter().zip(&s).map(|(f, s)| f - s).collect();
            let signal = ma_of(sig, &macd, &[], 9);
            let hist: Vec<f64> = macd.iter().zip(&signal).map(|(m, s)| m - s).collect();
            close("hist", &got[0], &hist);
            close("macd", &got[1], &macd);
            close("signal", &got[2], &signal);
        }
    }

    #[test]
    fn an_sma_signal_over_leading_na_waits_for_length_real_macd_values() {
        let src = closes(60);
        for osc in ["ema", "sma"] {
            let p = Params {
                osc_ma_type: osc.into(),
                signal_ma_type: "sma".into(),
                ..Params::default()
            };
            let got = compute(&Bars::default(), &src, &p);
            let first = |col: &[f64]| col.iter().position(|v| !v.is_nan());
            assert_eq!(first(&got[1]), Some(25), "{osc}");
            assert_eq!(first(&got[2]), Some(33), "{osc}");
            assert_eq!(first(&got[0]), Some(33), "{osc}");
        }
    }
}
