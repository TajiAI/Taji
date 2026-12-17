//! Williams alligator: Wilder's SMMA of hl2 over three lengths, each drawn its offset bars
//! later, or earlier when negative (`Def::offsets`); the stream and `compute` emit them unshifted.

use serde::{Deserialize, Serialize};

use crate::Bars;
use crate::stream::{self, Bar, Rma, Stream, clone_fields};

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Params {
    pub jaw_length: u32,
    pub teeth_length: u32,
    pub lips_length: u32,
    pub jaw_offset: i32,
    pub teeth_offset: i32,
    pub lips_offset: i32,
}

impl Default for Params {
    fn default() -> Self {
        Self {
            jaw_length: 13,
            teeth_length: 8,
            lips_length: 5,
            jaw_offset: 8,
            teeth_offset: 5,
            lips_offset: 3,
        }
    }
}

pub const OUTPUTS: &[&str] = &["jaw", "teeth", "lips"];

#[derive(Debug)]
pub struct State {
    jaw: Rma,
    teeth: Rma,
    lips: Rma,
}

clone_fields!(State { jaw, teeth, lips });

impl Stream for State {
    type Params = Params;
    const OUTPUTS: &'static [&'static str] = OUTPUTS;

    fn new(p: &Params) -> Self {
        Self {
            jaw: Rma::new(p.jaw_length as usize),
            teeth: Rma::new(p.teeth_length as usize),
            lips: Rma::new(p.lips_length as usize),
        }
    }

    fn next(&mut self, bar: &Bar, _src: f64, out: &mut [f64]) {
        let hl2 = (bar.high + bar.low) / 2.0;
        out[0] = self.jaw.next(hl2);
        out[1] = self.teeth.next(hl2);
        out[2] = self.lips.next(hl2);
    }
}

#[must_use]
pub fn offsets(p: &Params) -> Vec<i32> {
    vec![p.jaw_offset, p.teeth_offset, p.lips_offset]
}

#[must_use]
pub fn compute(bars: &Bars, src: &[f64], p: &Params) -> Vec<Vec<f64>> {
    stream::run::<State>(bars, src, p)
}
