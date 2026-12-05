//! Chaikin oscillator: `ema(accdist, fast) − ema(accdist, slow)`.

use serde::{Deserialize, Serialize};

use crate::Bars;
use crate::accdist::money_flow_volume;
use crate::stream::{self, Bar, Stream, clone_fields};
use crate::ta::Cum;

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Params {
    pub fast: u32,
    pub slow: u32,
}

impl Default for Params {
    fn default() -> Self {
        Self { fast: 3, slow: 10 }
    }
}

pub const OUTPUTS: &[&str] = &["osc"];

#[derive(Debug)]
pub struct State {
    ad: Cum,
    fast: stream::Ema,
    slow: stream::Ema,
}

clone_fields!(State { ad, fast, slow });

impl Stream for State {
    type Params = Params;
    const OUTPUTS: &'static [&'static str] = OUTPUTS;

    fn new(p: &Params) -> Self {
        Self {
            ad: Cum::new(),
            fast: stream::Ema::new(p.fast as usize),
            slow: stream::Ema::new(p.slow as usize),
        }
    }

    fn next(&mut self, bar: &Bar, _src: f64, out: &mut [f64]) {
        let ad = self.ad.next(money_flow_volume(bar));
        out[0] = self.fast.next(ad) - self.slow.next(ad);
    }
}

#[must_use]
pub fn compute(bars: &Bars, src: &[f64], p: &Params) -> Vec<Vec<f64>> {
    stream::run::<State>(bars, src, p)
}
