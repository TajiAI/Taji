//! `ta.vwma`: `sma(src·volume, period) / sma(volume, period)`; a zero-volume window is NaN.

use serde::{Deserialize, Serialize};

use crate::Bars;
use crate::stream::{self, Bar, Stream, clone_fields};
use crate::ta;

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Params {
    pub period: u32,
}

impl Default for Params {
    fn default() -> Self {
        Self { period: 20 }
    }
}

pub const OUTPUTS: &[&str] = &["vwma"];

#[derive(Debug)]
pub struct State(ta::Vwma);

clone_fields!(State { 0 });

impl Stream for State {
    type Params = Params;
    const OUTPUTS: &'static [&'static str] = OUTPUTS;

    fn new(p: &Params) -> Self {
        Self(ta::Vwma::new(p.period as usize))
    }

    fn next(&mut self, bar: &Bar, src: f64, out: &mut [f64]) {
        out[0] = self.0.next(src, bar.volume);
    }
}

#[must_use]
pub fn compute(bars: &Bars, src: &[f64], p: &Params) -> Vec<Vec<f64>> {
    stream::run::<State>(bars, src, p)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stream::testkit::close;

    #[test]
    fn it_weights_the_source_not_the_close() {
        let bars = Bars {
            close: &[1.0, 2.0, 3.0],
            volume: &[1.0, 1.0, 2.0],
            ..Bars::default()
        };
        let got = compute(&bars, &[10.0, 20.0, 30.0], &Params { period: 2 });
        close("vwma", &got[0], &[f64::NAN, 15.0, 80.0 / 3.0]);
    }
}
