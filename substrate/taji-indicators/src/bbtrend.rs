//! BBTrend: `(|short lower − long lower| − |short upper − long upper|) / short basis · 100` of two Bollinger Bands of close.

use serde::{Deserialize, Serialize};

use crate::Bars;
use crate::bollinger;
use crate::stream::{self, Bar, Stream, clone_fields};

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Params {
    pub short_length: u32,
    pub long_length: u32,
    pub std_dev: f64,
}

impl Default for Params {
    fn default() -> Self {
        Self {
            short_length: 20,
            long_length: 50,
            std_dev: 2.0,
        }
    }
}

pub const OUTPUTS: &[&str] = &["bbtrend"];

#[derive(Debug)]
pub struct State {
    short: bollinger::State,
    long: bollinger::State,
}

clone_fields!(State { short, long });

impl Stream for State {
    type Params = Params;
    const OUTPUTS: &'static [&'static str] = OUTPUTS;

    fn new(p: &Params) -> Self {
        let bands = |period| {
            bollinger::State::new(&bollinger::Params {
                period,
                ma_type: "sma".into(),
                std_dev: p.std_dev,
            })
        };
        Self {
            short: bands(p.short_length),
            long: bands(p.long_length),
        }
    }

    fn next(&mut self, bar: &Bar, _src: f64, out: &mut [f64]) {
        let (mut s, mut l) = ([f64::NAN; 3], [f64::NAN; 3]);
        self.short.next(bar, bar.close, &mut s);
        self.long.next(bar, bar.close, &mut l);
        out[0] = ((s[2] - l[2]).abs() - (s[1] - l[1]).abs()) / s[0] * 100.0;
    }
}

#[must_use]
pub fn compute(bars: &Bars, src: &[f64], p: &Params) -> Vec<Vec<f64>> {
    stream::run::<State>(bars, src, p)
}
