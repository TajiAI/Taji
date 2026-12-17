//! The hand-written TSI (not `ta.tsi`, the −1..1 form of `smi_ergodic`): `100·ema(ema(Δsrc, long), short) / ema(ema(|Δsrc|, long), short)`, NaN on a flat window; its signal.

use serde::{Deserialize, Serialize};

use crate::Bars;
use crate::stream::{self, Bar, Ema, Stream, clone_fields};
use crate::ta::Change;

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Params {
    pub long: u32,
    pub short: u32,
    pub signal: u32,
}

impl Default for Params {
    fn default() -> Self {
        Self {
            long: 25,
            short: 13,
            signal: 13,
        }
    }
}

pub const OUTPUTS: &[&str] = &["tsi", "signal"];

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
        let (long, short) = (p.long as usize, p.short as usize);
        Self {
            change: Change::new(1),
            num_long: Ema::new(long),
            num_short: Ema::new(short),
            den_long: Ema::new(long),
            den_short: Ema::new(short),
            signal: Ema::new(p.signal as usize),
        }
    }

    fn next(&mut self, _bar: &Bar, src: f64, out: &mut [f64]) {
        let pc = self.change.next(src);
        let num = self.num_short.next(self.num_long.next(pc));
        let den = self.den_short.next(self.den_long.next(pc.abs()));
        let tsi = if den.is_nan() || den == 0.0 {
            f64::NAN
        } else {
            100.0 * num / den
        };
        out.copy_from_slice(&[tsi, self.signal.next(tsi)]);
    }
}

#[must_use]
pub fn compute(bars: &Bars, src: &[f64], p: &Params) -> Vec<Vec<f64>> {
    stream::run::<State>(bars, src, p)
}
