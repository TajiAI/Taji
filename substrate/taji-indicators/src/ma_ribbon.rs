//! Moving average ribbon: four moving averages, each its own kind (`sma`, `ema`, `rma`, `wma`, `vwma`), source and length; an unticked one is na.

use serde::{Deserialize, Serialize};

use crate::Bars;
use crate::defs::Source;
use crate::stream::{self, Bar, Stream, clone_fields};
use crate::ta::Ma;

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Params {
    pub show_ma1: bool,
    pub ma1_type: String,
    pub ma1_source: String,
    pub ma1_length: u32,
    pub show_ma2: bool,
    pub ma2_type: String,
    pub ma2_source: String,
    pub ma2_length: u32,
    pub show_ma3: bool,
    pub ma3_type: String,
    pub ma3_source: String,
    pub ma3_length: u32,
    pub show_ma4: bool,
    pub ma4_type: String,
    pub ma4_source: String,
    pub ma4_length: u32,
}

impl Default for Params {
    fn default() -> Self {
        let (sma, close) = ("sma".to_string(), "close".to_string());
        Self {
            show_ma1: true,
            ma1_type: sma.clone(),
            ma1_source: close.clone(),
            ma1_length: 20,
            show_ma2: true,
            ma2_type: sma.clone(),
            ma2_source: close.clone(),
            ma2_length: 50,
            show_ma3: true,
            ma3_type: sma.clone(),
            ma3_source: close.clone(),
            ma3_length: 100,
            show_ma4: true,
            ma4_type: sma,
            ma4_source: close,
            ma4_length: 200,
        }
    }
}

pub const OUTPUTS: &[&str] = &["ma1", "ma2", "ma3", "ma4"];

/// One MA of the ribbon: `None` when unticked.
#[derive(Debug)]
struct Slot(Option<(Ma, Source)>);

clone_fields!(Slot { 0 });

impl Slot {
    fn new(show: bool, kind: &str, source: &str, length: u32) -> Self {
        // The schema's enum keeps an unknown word out.
        let source = Source::from_word(source).unwrap_or(Source::Close);
        Self(show.then(|| (Ma::new(kind, length as usize), source)))
    }

    fn next(&mut self, bar: &Bar) -> f64 {
        self.0
            .as_mut()
            .map_or(f64::NAN, |(ma, source)| ma.next(source.of(bar), bar.volume))
    }
}

#[derive(Debug)]
pub struct State([Slot; 4]);

clone_fields!(State { 0 });

impl Stream for State {
    type Params = Params;
    const OUTPUTS: &'static [&'static str] = OUTPUTS;

    fn new(p: &Params) -> Self {
        Self([
            Slot::new(p.show_ma1, &p.ma1_type, &p.ma1_source, p.ma1_length),
            Slot::new(p.show_ma2, &p.ma2_type, &p.ma2_source, p.ma2_length),
            Slot::new(p.show_ma3, &p.ma3_type, &p.ma3_source, p.ma3_length),
            Slot::new(p.show_ma4, &p.ma4_type, &p.ma4_source, p.ma4_length),
        ])
    }

    fn next(&mut self, bar: &Bar, _src: f64, out: &mut [f64]) {
        for (slot, o) in self.0.iter_mut().zip(out) {
            *o = slot.next(bar);
        }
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
    fn an_unticked_ma_is_na_and_each_reads_its_own_source() {
        let (high, close) = ([4.0, 6.0, 8.0], [1.0, 2.0, 3.0]);
        let bars = Bars {
            high: &high,
            close: &close,
            ..Bars::default()
        };
        let p = Params {
            ma1_length: 2,
            ma2_length: 2,
            ma2_source: "high".into(),
            show_ma3: false,
            ..Params::default()
        };
        let got = compute(&bars, &close, &p);
        assert_eq!(got[0][1..], [1.5, 2.5]);
        assert_eq!(got[1][1..], [5.0, 7.0]);
        assert!(got[2].iter().all(|v| v.is_nan()));
    }
}
