//! Connors RSI: the mean of `rsi(close, rsi_length)`, `rsi(streak, updown_length)` and `percentrank(roc(close, 1), roc_length)`.

use serde::{Deserialize, Serialize};

use crate::Bars;
use crate::stream::{self, Bar, Stream, clone_fields};
use crate::ta::{Percentrank, Roc};

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Params {
    pub rsi_length: u32,
    pub updown_length: u32,
    pub roc_length: u32,
}

impl Default for Params {
    fn default() -> Self {
        Self {
            rsi_length: 3,
            updown_length: 2,
            roc_length: 100,
        }
    }
}

pub const OUTPUTS: &[&str] = &["crsi"];

/// The signed run of closes rising (+) or falling (−), 0 on an unchanged one.
/// Bar 0 is −1: Comparisons with the missing prior close are false.
#[derive(Debug)]
struct Streak {
    prev: f64,
    run: f64,
}

clone_fields!(Streak { prev, run });

impl Streak {
    fn next(&mut self, close: f64) -> f64 {
        let prev = std::mem::replace(&mut self.prev, close);
        self.run = if close == prev {
            0.0
        } else if close > prev {
            if self.run <= 0.0 { 1.0 } else { self.run + 1.0 }
        } else if self.run >= 0.0 {
            -1.0
        } else {
            self.run - 1.0
        };
        self.run
    }
}

#[derive(Debug)]
pub struct State {
    rsi: stream::Rsi,
    streak: Streak,
    streak_rsi: stream::Rsi,
    roc: Roc,
    rank: Percentrank,
}

clone_fields!(State {
    rsi,
    streak,
    streak_rsi,
    roc,
    rank
});

impl Stream for State {
    type Params = Params;
    const OUTPUTS: &'static [&'static str] = OUTPUTS;

    fn new(p: &Params) -> Self {
        Self {
            rsi: stream::Rsi::new(p.rsi_length as usize),
            streak: Streak {
                prev: f64::NAN,
                run: 0.0,
            },
            streak_rsi: stream::Rsi::new(p.updown_length as usize),
            roc: Roc::new(1),
            rank: Percentrank::new(p.roc_length as usize),
        }
    }

    fn next(&mut self, bar: &Bar, _src: f64, out: &mut [f64]) {
        let a = self.rsi.next(bar.close);
        let b = self.streak_rsi.next(self.streak.next(bar.close));
        let c = self.rank.next(self.roc.next(bar.close));
        out[0] = (a + b + c) / 3.0;
    }
}

#[must_use]
pub fn compute(bars: &Bars, src: &[f64], p: &Params) -> Vec<Vec<f64>> {
    stream::run::<State>(bars, src, p)
}
