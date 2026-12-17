//! Median: the rolling median of the source, `± mult·atr` bands, and the median's EMA.

use serde::{Deserialize, Serialize};

use crate::Bars;
use crate::stream::{self, Bar, Ema, Stream, clone_fields};
use crate::ta::{Atr, PercentileNearestRank};

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Params {
    pub length: u32,
    pub atr_length: u32,
    pub atr_mult: u32,
}

impl Default for Params {
    fn default() -> Self {
        Self {
            length: 3,
            atr_length: 14,
            atr_mult: 2,
        }
    }
}

pub const OUTPUTS: &[&str] = &["median", "upper", "lower", "median_ema"];

#[derive(Debug)]
pub struct State {
    median: PercentileNearestRank,
    range: Atr,
    ema: Ema,
    mult: f64,
}

clone_fields!(State {
    median,
    range,
    ema,
    mult
});

impl Stream for State {
    type Params = Params;
    const OUTPUTS: &'static [&'static str] = OUTPUTS;

    fn new(p: &Params) -> Self {
        Self {
            median: PercentileNearestRank::new(p.length as usize, 50.0),
            range: Atr::new(p.atr_length as usize),
            ema: Ema::new(p.length as usize),
            mult: f64::from(p.atr_mult),
        }
    }

    fn next(&mut self, bar: &Bar, src: f64, out: &mut [f64]) {
        let median = self.median.next(src);
        let range = self.range.next(bar.high, bar.low, bar.close);
        out[0] = median;
        out[1] = median + self.mult * range;
        out[2] = median - self.mult * range;
        out[3] = self.ema.next(median);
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
    fn the_median_ema_starts_a_length_after_the_median() {
        let src: Vec<f64> = (0..20).map(|i| f64::from(i % 4)).collect();
        let bars = Bars {
            high: &src,
            low: &src,
            close: &src,
            ..Bars::default()
        };
        let p = Params {
            length: 3,
            ..Params::default()
        };
        let got = compute(&bars, &src, &p);
        assert_eq!(got[0].iter().position(|v| !v.is_nan()), Some(2));
        assert_eq!(got[3].iter().position(|v| !v.is_nan()), Some(4));
    }

    #[test]
    fn an_even_window_takes_the_nearest_rank_not_the_mean_of_the_middles() {
        let src = [1.0, 2.0, 3.0, 10.0];
        let bars = Bars {
            high: &src,
            low: &src,
            close: &src,
            ..Bars::default()
        };
        let p = Params {
            length: 4,
            ..Params::default()
        };
        assert_eq!(compute(&bars, &src, &p)[0][3], 2.0);
    }
}
