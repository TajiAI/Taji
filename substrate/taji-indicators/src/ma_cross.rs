//! Moving average crossover: a short and a long SMA of close, and the short one where they cross.

use serde::{Deserialize, Serialize};

use crate::Bars;
use crate::stream::{self, Bar, Sma, Stream, clone_fields};
use crate::ta::{CrossOver, CrossUnder};

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Params {
    pub short_length: u32,
    pub long_length: u32,
}

impl Default for Params {
    fn default() -> Self {
        Self {
            short_length: 9,
            long_length: 21,
        }
    }
}

pub const OUTPUTS: &[&str] = &["short", "long", "cross"];

#[derive(Debug)]
pub struct State {
    short: Sma,
    long: Sma,
    over: CrossOver,
    under: CrossUnder,
}

clone_fields!(State {
    short,
    long,
    over,
    under
});

impl Stream for State {
    type Params = Params;
    const OUTPUTS: &'static [&'static str] = OUTPUTS;

    fn new(p: &Params) -> Self {
        Self {
            short: Sma::new(p.short_length as usize),
            long: Sma::new(p.long_length as usize),
            over: CrossOver::new(),
            under: CrossUnder::new(),
        }
    }

    fn next(&mut self, bar: &Bar, _src: f64, out: &mut [f64]) {
        let (short, long) = (self.short.next(bar.close), self.long.next(bar.close));
        // Both detectors read every bar: each keeps the previous pair.
        let crossed = self.over.next(short, long) | self.under.next(short, long);
        out[0] = short;
        out[1] = long;
        out[2] = if crossed { short } else { f64::NAN };
    }
}

#[must_use]
pub fn compute(bars: &Bars, src: &[f64], p: &Params) -> Vec<Vec<f64>> {
    stream::run::<State>(bars, src, p)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cross_is_the_short_ma_where_the_two_cross_either_way() {
        let close = [5.0, 4.0, 3.0, 2.0, 3.0, 4.0, 5.0, 4.0, 3.0, 2.0];
        let bars = Bars {
            close: &close,
            ..Bars::default()
        };
        let p = Params {
            short_length: 1,
            long_length: 3,
        };
        let got = compute(&bars, &close, &p);
        // Short 3 rises over long 2.67 at bar 4, 4 falls under 4.33 at bar 7.
        let hits: Vec<(usize, f64)> = got[2]
            .iter()
            .enumerate()
            .filter(|(_, v)| !v.is_nan())
            .map(|(i, v)| (i, *v))
            .collect();
        assert_eq!(hits, [(4, 3.0), (7, 4.0)]);
    }
}
