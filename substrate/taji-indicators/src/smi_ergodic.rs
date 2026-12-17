//! SMI ergodic indicator: `ta.tsi(close, short, long)` (a ratio in [−1, 1]) and its EMA signal.

use serde::{Deserialize, Serialize};

use crate::Bars;
use crate::stream::{self, Bar, Ema, Stream, clone_fields};
use crate::ta::Change;

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Params {
    pub long_length: u32,
    pub short_length: u32,
    pub signal_length: u32,
}

impl Default for Params {
    fn default() -> Self {
        Self {
            long_length: 20,
            short_length: 5,
            signal_length: 5,
        }
    }
}

pub const OUTPUTS: &[&str] = &["smi", "signal"];

#[derive(Debug)]
pub struct State {
    change: Change,
    num_long: Ema,
    num_short: Ema,
    den_long: Ema,
    den_short: Ema,
    signal: Ema,
}

clone_fields!(State {
    change,
    num_long,
    num_short,
    den_long,
    den_short,
    signal
});

impl Stream for State {
    type Params = Params;
    const OUTPUTS: &'static [&'static str] = OUTPUTS;

    fn new(p: &Params) -> Self {
        let (long, short) = (p.long_length as usize, p.short_length as usize);
        Self {
            change: Change::new(1),
            num_long: Ema::new(long),
            num_short: Ema::new(short),
            den_long: Ema::new(long),
            den_short: Ema::new(short),
            signal: Ema::new(p.signal_length as usize),
        }
    }

    fn next(&mut self, bar: &Bar, _src: f64, out: &mut [f64]) {
        let pc = self.change.next(bar.close);
        let num = self.num_short.next(self.num_long.next(pc));
        let den = self.den_short.next(self.den_long.next(pc.abs()));
        let smi = if den == 0.0 { f64::NAN } else { num / den };
        out.copy_from_slice(&[smi, self.signal.next(smi)]);
    }
}

#[must_use]
pub fn compute(bars: &Bars, src: &[f64], p: &Params) -> Vec<Vec<f64>> {
    stream::run::<State>(bars, src, p)
}
