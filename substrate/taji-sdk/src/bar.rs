use crate::feeds::Reads;

/// One bar. Prices and volume are `f64`. A release may add a field, so a
/// script reads one and builds none.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
#[non_exhaustive]
pub struct Bar {
    /// UTC seconds of the bar's open (not milliseconds).
    pub time: i64,
    pub open: f64,
    pub high: f64,
    pub low: f64,
    pub close: f64,
    pub volume: f64,
    /// The trading day (session date) the bar belongs to, as `yyyymmdd`,
    /// e.g. `20240304.0`; na when unknown.
    pub date: f64,
    /// `0` premarket, `1` regular hours, `2` postmarket; `-1` when unknown.
    pub phase: i32,
}

impl Bar {
    /// `(high + low) / 2`
    #[must_use]
    pub fn hl2(&self) -> f64 {
        (self.high + self.low) / 2.0
    }
    /// `(high + low + close) / 3`, the typical price
    #[must_use]
    pub fn hlc3(&self) -> f64 {
        (self.high + self.low + self.close) / 3.0
    }
    /// `(open + high + low + close) / 4`
    #[must_use]
    pub fn ohlc4(&self) -> f64 {
        (self.open + self.high + self.low + self.close) / 4.0
    }
}

/// Where `next` is in the series, and what it reads beyond its bar: a
/// fed input ([`Ctx::source`], [`Ctx::starts`]), a `data` entry
/// ([`Ctx::last`], [`Ctx::event`], [`Ctx::number`] and their siblings) and
/// [`Ctx::syminfo`].
#[derive(Clone, Copy)]
pub struct Ctx<'a> {
    /// The bar's index, 0 on the first bar.
    pub index: usize,
    /// True on the first bar (`index == 0`).
    pub first: bool,
    /// True when the bar is closed; false on a forming bar's tick, whose
    /// state Taji rolls back before the next tick or the close.
    pub closed: bool,
    /// True on a bar that arrived live, after the history.
    pub live: bool,
    /// True on the newest bar: the history's last and every live one.
    pub last: bool,
    pub(crate) reads: Reads<'a>,
}
