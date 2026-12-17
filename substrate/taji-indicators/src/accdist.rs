//! `ta.accdist`: the running total of each bar's money-flow volume, `((2·close − low − high)/(high − low))·volume`, 0 on a flat bar.

use serde::{Deserialize, Serialize};

use crate::Bars;
use crate::stream::{self, Bar, Stream, clone_fields};

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Params {}

pub const OUTPUTS: &[&str] = &["accdist"];

/// One bar's money-flow volume, the summand of [`State`] and Chaikin money flow.
#[must_use]
pub fn money_flow_volume(bar: &Bar) -> f64 {
    let (h, l, c) = (bar.high, bar.low, bar.close);
    if (c == h && c == l) || h == l {
        0.0
    } else {
        (2.0 * c - l - h) / (h - l) * bar.volume
    }
}

#[derive(Debug)]
pub struct State(crate::ta::Cum);

clone_fields!(State { 0 });

impl Stream for State {
    type Params = Params;
    const OUTPUTS: &'static [&'static str] = OUTPUTS;

    fn new(_: &Params) -> Self {
        Self(crate::ta::Cum::new())
    }

    fn next(&mut self, bar: &Bar, _src: f64, out: &mut [f64]) {
        out[0] = self.0.next(money_flow_volume(bar));
    }
}

#[must_use]
pub fn compute(bars: &Bars, src: &[f64], p: &Params) -> Vec<Vec<f64>> {
    stream::run::<State>(bars, src, p)
}
