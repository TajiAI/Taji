//! Percentage volume oscillator: `100·(ma(volume, fast) − ma(volume, slow))/ma(volume, slow)`, its signal and their difference.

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
    /// `"EMA"` or `"SMA"`.
    pub osc_type: String,
    pub signal_type: String,
}

impl Default for Params {
    fn default() -> Self {
        Self {
            fast: 12,
            slow: 26,
            signal: 9,
            osc_type: "EMA".into(),
            signal_type: "EMA".into(),
        }
    }
}

pub const OUTPUTS: &[&str] = &["hist", "pvo", "signal"];

/// `"SMA"`, else the EMA.
fn ma(kind: &str, length: u32) -> Ma {
    Ma::new(if kind == "SMA" { "sma" } else { "ema" }, length as usize)
}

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
            fast: ma(&p.osc_type, p.fast),
            slow: ma(&p.osc_type, p.slow),
            signal: ma(&p.signal_type, p.signal),
        }
    }

    fn next(&mut self, bar: &Bar, _src: f64, out: &mut [f64]) {
        let (f, s) = (
            self.fast.next(bar.volume, 0.0),
            self.slow.next(bar.volume, 0.0),
        );
        let pvo = if s == 0.0 {
            f64::NAN
        } else {
            100.0 * (f - s) / s
        };
        let signal = self.signal.next(pvo, 0.0);
        (out[0], out[1], out[2]) = (pvo - signal, pvo, signal);
    }
}

#[must_use]
pub fn compute(bars: &Bars, src: &[f64], p: &Params) -> Vec<Vec<f64>> {
    stream::run::<State>(bars, src, p)
}
