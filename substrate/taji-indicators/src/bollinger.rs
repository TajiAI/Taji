//! Bollinger Bands: `ma(src, period) ± std_dev·σ`, σ the population deviation about the SMA whatever the MA.

use serde::{Deserialize, Serialize};

use crate::Bars;
use crate::stream::{self, Bar, Stream, clone_fields};
use crate::ta::{Ma, Stdev};

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Params {
    pub period: u32,
    pub ma_type: String,
    pub std_dev: f64,
}

impl Default for Params {
    fn default() -> Self {
        Self {
            period: 20,
            ma_type: "sma".into(),
            std_dev: 2.0,
        }
    }
}

pub const OUTPUTS: &[&str] = &["basis", "upper", "lower"];

#[derive(Debug)]
pub struct State {
    basis: Ma,
    sd: Stdev,
    std_dev: f64,
}

clone_fields!(State { basis, sd, std_dev });

impl Stream for State {
    type Params = Params;
    const OUTPUTS: &'static [&'static str] = OUTPUTS;

    fn new(p: &Params) -> Self {
        let period = p.period as usize;
        Self {
            basis: Ma::new(&p.ma_type, period),
            sd: Stdev::new(period),
            std_dev: p.std_dev,
        }
    }

    fn next(&mut self, bar: &Bar, src: f64, out: &mut [f64]) {
        let basis = self.basis.next(src, bar.volume);
        let width = self.std_dev * self.sd.next(src);
        out[0] = basis;
        out[1] = basis + width;
        out[2] = basis - width;
    }
}

#[must_use]
pub fn compute(bars: &Bars, src: &[f64], p: &Params) -> Vec<Vec<f64>> {
    stream::run::<State>(bars, src, p)
}
