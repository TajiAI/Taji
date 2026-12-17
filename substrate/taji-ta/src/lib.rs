//! The streaming `ta` primitives: each a struct sized in `new` that takes one
//! value per bar from `next`, `NaN` the `na`. `no_std` on `alloc` with `libm`
//! its one dependency, so the same code builds into `taji-indicators`'
//! built-ins and, for wasm32, into a written indicator; `sqrt`, `floor`,
//! `ceil` and `exp` are `libm`'s, so both give the same bits.

#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

mod stream;
mod ta;
mod variance;

pub use stream::{Ema, Rma, Rsi, Sma};
pub use ta::{
    Alma, Atr, Change, Cog, Correlation, CrossOver, CrossUnder, Cum, Ewma, Extreme, ExtremeBars,
    Hist, Hma, Linreg, Ma, Mad, Mom, PercentileNearestRank, Percentrank, Roc, Seed, Session, Stdev,
    Sum, Swma, Tr, Variance, Vwma, Wma,
};
#[doc(hidden)]
pub use variance::window_variance;

/// `Clone` whose `clone_from` copies field by field, so a restore reuses every
/// buffer (a derived `clone_from` clones and drops).
#[doc(hidden)]
#[macro_export]
macro_rules! clone_fields {
    ($t:ty { $($f:tt),* }) => {
        impl ::core::clone::Clone for $t {
            fn clone(&self) -> Self {
                Self { $($f: self.$f.clone()),* }
            }
            fn clone_from(&mut self, source: &Self) {
                $(self.$f.clone_from(&source.$f);)*
            }
        }
    };
}
