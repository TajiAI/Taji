//! # taji: write a chart indicator in Rust
//!
//! An indicator is one struct that holds all of its state, derives `Clone`,
//! and implements [`Indicator`]. Taji calls [`Indicator::new`] to learn what
//! the indicator declares, then [`Indicator::next`] once per bar, oldest
//! first. Start every source with `use taji::*;` and end it with
//! `taji::export!(YourType);`.
//!
//! `na` is `f64::NAN` ([`NA`]). A plot you do not set on a bar is na there.
//!
//! **The same value everywhere.** Taji's kernel on any system and a native
//! build of the same source give the same value for every output, and na
//! where na, for code that does not observe a NaN's sign or payload or
//! depend on the machine. Outside that promise: `copysign`,
//! `is_sign_negative`, `is_sign_positive`, `signum`, `to_bits` and
//! `total_cmp` applied to a NaN; `cfg!(target_arch)`, `usize::BITS` and
//! `core::arch`; and a pointer's address (`as usize`, `.addr()`).

#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;
#[cfg(test)]
extern crate std;

/// An enum each of whose variants is one word of the drawings JSON.
macro_rules! words {
    ($(#[$m:meta])* $name:ident { $($(#[$vm:meta])* $v:ident = $w:literal,)* }) => {
        $(#[$m])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum $name {
            $($(#[$vm])* $v,)*
        }

        impl $name {
            pub(crate) const fn word(self) -> &'static str {
                match self {
                    $($name::$v => $w,)*
                }
            }
        }
    };
}

mod bar;
mod color;
mod declare;
mod draw;
mod feeds;
pub mod math;
pub mod near;
mod out;
mod panels;
#[doc(hidden)]
pub mod rt;
mod table;
pub mod text;

pub use alloc::boxed::Box;
pub use alloc::format;
pub use alloc::string::{String, ToString};
pub use alloc::vec;
pub use alloc::vec::Vec;
pub use bar::{Bar, Ctx};
pub use color::Color;
pub use declare::{
    At, Caps, Declare, Fill, Glyph, Kind, Ohlc, OhlcPlot, Painted, Pane, Plot, Shape, Styled, Unit,
};
pub use draw::{
    Align, Boxed, Dash, Extend, Label, LabelStyle, Line, LineStyle, Mark, Point, Polyline, Size,
    VAlign, XLoc, YLoc,
};
pub use feeds::{
    Anchor, Asof, BarsSpec, BoolColumn, Column, Event, EventNumber, Events, ListColumn,
    NumberColumn, Ohlcv, Product, ProductSpec, Series, Source, Syminfo, WordValue,
};
pub use math::Float;
pub use out::Out;
pub use panels::{BarsCategory, BarsPanel, Card, CardValue, Pill, Tone};
pub use table::{Cell, Position, TableId, TableOpts};

/// Taji's `ta` primitives: moving averages, RSI, highest/lowest, standard
/// deviation, true range and more. Each is a struct you build once in
/// [`Indicator::new`], keep as a field, and step once per bar with `next`.
pub mod ta {
    pub use taji_ta::{
        Alma, Atr, Change, Cog, Correlation, CrossOver, CrossUnder, Cum, Ema, Ewma, Extreme,
        ExtremeBars, Hist, Hma, Linreg, Ma, Mad, Mom, PercentileNearestRank, Percentrank, Rma, Roc,
        Rsi, Seed, Session, Sma, Stdev, Sum, Swma, Tr, Variance, Vwma, Wma,
    };
}

/// A strategy module's ABI: the [`strategy::Batch`] the kernel hands it and
/// the [`strategy::Turn`] it answers.
pub use taji_strategy_abi as strategy;

/// na: a missing value. Every `ta` primitive returns it while it warms up.
pub const NA: f64 = f64::NAN;

/// True when `x` is na (`NaN`).
#[must_use]
pub fn na(x: f64) -> bool {
    x.is_nan()
}

/// `x`, or `y` when `x` is na (Pine's `nz`).
#[must_use]
pub fn nz(x: f64, y: f64) -> f64 {
    if x.is_nan() { y } else { x }
}

/// `x`, or `prev` when `x` is na (Pine's `fixnan`): keep the last value in
/// a field, `self.last = fixnan(x, self.last)`, na at first.
#[must_use]
pub fn fixnan(x: f64, prev: f64) -> f64 {
    nz(x, prev)
}

/// A written indicator.
///
/// The struct is the indicator's whole state. Taji rolls a forming bar back
/// with `Clone::clone_from`, so every value that must survive from one bar
/// to the next is a field, and nothing else (no `static`, `Cell`, `RefCell`
/// or `Rc`).
pub trait Indicator: Clone + 'static {
    /// The indicator's name, 1 to 64 characters.
    const NAME: &'static str;
    /// Where it draws: [`Pane::Price`] (over the candles) or [`Pane::Own`]
    /// (a pane below).
    const PANE: Pane;
    /// How many drawings of each kind it keeps.
    const CAPS: Caps = Caps::DEFAULT;
    /// Declare inputs, plots, levels, fills and data on `d`, build the `ta`
    /// primitives, and return the starting state.
    fn new(d: &mut Declare) -> Self;
    /// Runs once per bar, oldest first. Write this bar's values with
    /// [`Out::set`].
    fn next(&mut self, bar: &Bar, ctx: &Ctx<'_>, out: &mut Out<'_>);
}

/// Names the type Taji runs. Write it once, after the `impl Indicator`:
/// `taji::export!(MyIndicator);`
#[macro_export]
macro_rules! export {
    ($t:ty) => {
        // The shim names this `pub` type, never the author's, which need not be `pub`.
        #[doc(hidden)]
        pub struct __TajiIndicator($t);
        // Every item below goes through `AUTHOR`, so a mistake answers once, at the author's line.
        impl __TajiIndicator {
            const AUTHOR: $crate::rt::Exported<$t> = $crate::rt::exported::<$t>();
        }
        impl ::core::clone::Clone for __TajiIndicator {
            fn clone(&self) -> Self {
                Self((Self::AUTHOR.clone)(&self.0))
            }
            fn clone_from(&mut self, source: &Self) {
                (Self::AUTHOR.clone_from)(&mut self.0, &source.0)
            }
        }
        // So rustc never offers this type to an author whose own is not an `Indicator`.
        #[diagnostic::do_not_recommend]
        impl $crate::Indicator for __TajiIndicator {
            const NAME: &'static str = Self::AUTHOR.name;
            const PANE: $crate::Pane = Self::AUTHOR.pane;
            const CAPS: $crate::Caps = Self::AUTHOR.caps;
            fn new(d: &mut $crate::Declare) -> Self {
                Self((Self::AUTHOR.new)(d))
            }
            fn next(
                &mut self,
                bar: &$crate::Bar,
                ctx: &$crate::Ctx<'_>,
                out: &mut $crate::Out<'_>,
            ) {
                (Self::AUTHOR.next)(&mut self.0, bar, ctx, out)
            }
        }
    };
}
