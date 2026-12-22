//! Streaming forms of `taji-indicators`' batch kernels in
//! `primitives::{window, ewma}`, the blocks the ports compose. Each is sized
//! in `new` and takes one value per bar from `next`, na (`NaN`) until its
//! window is full. A zero window is always na; a zero lag (`Hist`, `Change`,
//! `Mom`, `Roc`) is the value itself. Windowed kernels are positional like
//! their batch twins (a `NaN` takes a slot), but for [`Wma`], [`Extreme`] and
//! [`Variance`], which follow the na rule as each says, and [`Hma`] and
//! [`Stdev`], built on them. An na source leaves [`Sma`], [`Ema`] and [`Rma`],
//! and the kernels built on them, untouched: `Sma` returns its last value,
//! `Ema` and `Rma` na.

use alloc::vec;
use alloc::vec::Vec;

use crate::clone_fields;
use crate::stream::{Ema, Rma, Sma};
use crate::variance::window_variance;

/// The last `cap` values, newest overwriting oldest.
#[derive(Debug)]
struct Ring {
    buf: Vec<f64>,
    pos: usize,
    count: usize,
}

clone_fields!(Ring { buf, pos, count });

impl Ring {
    fn new(cap: usize) -> Self {
        Self {
            buf: vec![f64::NAN; cap],
            pos: 0,
            count: 0,
        }
    }

    /// Stores `x`; returns the value it replaced, the one `cap` bars back.
    fn push(&mut self, x: f64) -> f64 {
        let cap = self.buf.len();
        if cap == 0 {
            return f64::NAN;
        }
        let old = core::mem::replace(&mut self.buf[self.pos], x);
        self.pos = (self.pos + 1) % cap;
        self.count = (self.count + 1).min(cap);
        old
    }

    fn full(&self) -> bool {
        self.count > 0 && self.count == self.buf.len()
    }

    /// Oldest first; the whole window once [`full`](Self::full).
    fn window(&self) -> impl DoubleEndedIterator<Item = f64> + Clone + '_ {
        let (newer, older) = self.buf.split_at(self.pos);
        older.iter().chain(newer).copied()
    }

    /// The value `k` bars before the newest; na before it exists.
    fn back(&self, k: usize) -> f64 {
        if k >= self.count {
            return f64::NAN;
        }
        let cap = self.buf.len();
        self.buf[(self.pos + cap - 1 - k) % cap]
    }
}

/// A value `n` bars back (`src[i-n]`); na for the first `n` bars. Bit-identical
/// to indexing the batch column.
#[derive(Debug)]
pub struct Hist(Ring);

clone_fields!(Hist { 0 });

impl Hist {
    #[must_use]
    pub fn new(n: usize) -> Self {
        Self(Ring::new(n + 1))
    }

    /// Pushes `x`; returns the value `n` bars before it.
    pub fn next(&mut self, x: f64) -> f64 {
        self.0.push(x);
        self.0.back(self.0.buf.len() - 1)
    }
}

/// `ta.change` and `ta.mom`, the same arithmetic: `src[i] − src[i−length]`.
#[derive(Debug)]
pub struct Change(Hist);

clone_fields!(Change { 0 });

pub type Mom = Change;

impl Change {
    #[must_use]
    pub fn new(length: usize) -> Self {
        Self(Hist::new(length))
    }

    pub fn next(&mut self, x: f64) -> f64 {
        x - self.0.next(x)
    }
}

/// `ta.crossover`: `a` rose through `b` this bar. Compared exactly (only
/// `series.*` carries a tolerance); na on either side is false.
#[derive(Debug)]
pub struct CrossOver {
    pa: f64,
    pb: f64,
}

clone_fields!(CrossOver { pa, pb });

impl Default for CrossOver {
    fn default() -> Self {
        Self::new()
    }
}

impl CrossOver {
    #[must_use]
    pub fn new() -> Self {
        Self {
            pa: f64::NAN,
            pb: f64::NAN,
        }
    }

    pub fn next(&mut self, a: f64, b: f64) -> bool {
        let hit = a > b && self.pa <= self.pb;
        self.pa = a;
        self.pb = b;
        hit
    }
}

/// `ta.crossunder`: `a` fell through `b` this bar.
#[derive(Debug)]
pub struct CrossUnder {
    pa: f64,
    pb: f64,
}

clone_fields!(CrossUnder { pa, pb });

impl Default for CrossUnder {
    fn default() -> Self {
        Self::new()
    }
}

impl CrossUnder {
    #[must_use]
    pub fn new() -> Self {
        Self {
            pa: f64::NAN,
            pb: f64::NAN,
        }
    }

    pub fn next(&mut self, a: f64, b: f64) -> bool {
        let hit = a < b && self.pa >= self.pb;
        self.pa = a;
        self.pb = b;
        hit
    }
}

/// `ta.roc`: `100·(x − base)/base`, na on a zero base.
#[derive(Debug)]
pub struct Roc(Hist);

clone_fields!(Roc { 0 });

impl Roc {
    #[must_use]
    pub fn new(length: usize) -> Self {
        Self(Hist::new(length))
    }

    pub fn next(&mut self, x: f64) -> f64 {
        let base = self.0.next(x);
        if base != 0.0 {
            100.0 * (x - base) / base
        } else {
            f64::NAN
        }
    }
}

/// `ta.wma`: the newest value weighs `period`, the oldest 1. An na bar reads
/// na and its slot holds the last finite value; na until `period` finite ones.
#[derive(Debug)]
pub struct Wma {
    ring: Ring,
    denom: f64,
    last: f64,
    finite: usize,
}

clone_fields!(Wma {
    ring,
    denom,
    last,
    finite
});

impl Wma {
    #[must_use]
    pub fn new(period: usize) -> Self {
        Self {
            ring: Ring::new(period),
            denom: (period * (period + 1) / 2) as f64,
            last: f64::NAN,
            finite: 0,
        }
    }

    pub fn next(&mut self, x: f64) -> f64 {
        // Slot filling and warm-up.
        if !x.is_finite() {
            self.ring.push(self.last);
            return f64::NAN;
        }
        self.ring.push(x);
        self.last = x;
        self.finite = self.finite.saturating_add(1);
        if !self.ring.full() || self.finite < self.ring.buf.len() {
            return f64::NAN;
        }
        let mut acc = 0.0;
        for (j, v) in self.ring.window().enumerate() {
            acc += (j + 1) as f64 * v;
        }
        acc / self.denom
    }
}

/// `ta.vwma`: `sma(src·volume)/sma(volume)`. A bar with an na source or volume
/// is skipped whole, so both windows stay aligned.
#[derive(Debug)]
pub struct Vwma {
    num: Sma,
    den: Sma,
}

clone_fields!(Vwma { num, den });

impl Vwma {
    #[must_use]
    pub fn new(length: usize) -> Self {
        Self {
            num: Sma::new(length),
            den: Sma::new(length),
        }
    }

    pub fn next(&mut self, src: f64, volume: f64) -> f64 {
        let pv = src * volume;
        if !pv.is_finite() || !volume.is_finite() {
            return f64::NAN;
        }
        self.num.next(pv) / self.den.next(volume)
    }
}

/// `ta.alma`: a Gaussian-weighted window, peak at `offset·(window−1)`
/// (un-floored), width `window/sigma`. A `sigma` of 0 is always na.
#[derive(Debug)]
pub struct Alma {
    ring: Ring,
    w: Vec<f64>,
    norm: f64,
}

clone_fields!(Alma { ring, w, norm });

impl Alma {
    #[must_use]
    pub fn new(window: usize, offset: f64, sigma: f64) -> Self {
        if window == 0 || sigma == 0.0 {
            return Self {
                ring: Ring::new(0),
                w: Vec::new(),
                norm: f64::NAN,
            };
        }
        let m = offset * (window - 1) as f64;
        let s = window as f64 / sigma;
        let w: Vec<f64> = (0..window)
            .map(|k| libm::exp(-sq(k as f64 - m) / (2.0 * s * s)))
            .collect();
        let norm = w.iter().sum();
        Self {
            ring: Ring::new(window),
            w,
            norm,
        }
    }

    pub fn next(&mut self, x: f64) -> f64 {
        self.ring.push(x);
        if !self.ring.full() {
            return f64::NAN;
        }
        let mut acc = 0.0;
        for (w, v) in self.w.iter().zip(self.ring.window()) {
            acc += w * v;
        }
        acc / self.norm
    }
}

/// HMA: `wma(2·wma(src, period/2) − wma(src, period), floor(√period))`,
/// `period/2` truncated as `ta.wma` takes a fractional length.
#[derive(Debug)]
pub struct Hma {
    half: Wma,
    full: Wma,
    smooth: Wma,
}

clone_fields!(Hma { half, full, smooth });

impl Hma {
    #[must_use]
    pub fn new(period: usize) -> Self {
        let sq = if period == 0 {
            0
        } else {
            libm::floor(libm::sqrt(period as f64)) as usize
        };
        Self {
            half: Wma::new(period / 2),
            full: Wma::new(period),
            smooth: Wma::new(sq),
        }
    }

    pub fn next(&mut self, x: f64) -> f64 {
        let diff = 2.0 * self.half.next(x) - self.full.next(x);
        self.smooth.next(diff)
    }
}

/// `ta.swma`: the fixed kernel `[1,2,2,1]/6` over the last four values.
#[derive(Debug)]
pub struct Swma(Ring);

clone_fields!(Swma { 0 });

impl Default for Swma {
    fn default() -> Self {
        Self::new()
    }
}

impl Swma {
    #[must_use]
    pub fn new() -> Self {
        Self(Ring::new(4))
    }

    pub fn next(&mut self, x: f64) -> f64 {
        self.0.push(x);
        if !self.0.full() {
            return f64::NAN;
        }
        (self.0.back(3) + 2.0 * self.0.back(2) + 2.0 * self.0.back(1) + self.0.back(0)) / 6.0
    }
}

/// `ta.highest` / `ta.lowest` over the last `period` finite values, from the
/// `period`-th bar on; an na bar carries the last value.
#[derive(Debug)]
pub struct Extreme {
    ring: Ring,
    high: bool,
    bars: usize,
    value: f64,
}

clone_fields!(Extreme {
    ring,
    high,
    bars,
    value
});

impl Extreme {
    #[must_use]
    pub fn highest(period: usize) -> Self {
        Self::new(period, true)
    }

    #[must_use]
    pub fn lowest(period: usize) -> Self {
        Self::new(period, false)
    }

    fn new(period: usize, high: bool) -> Self {
        Self {
            ring: Ring::new(period),
            high,
            bars: 0,
            value: f64::NAN,
        }
    }

    pub fn next(&mut self, x: f64) -> f64 {
        self.bars = self.bars.saturating_add(1);
        // Carry, window and warm-up.
        if !x.is_finite() {
            return self.value;
        }
        self.ring.push(x);
        if self.bars < self.ring.buf.len() {
            return f64::NAN;
        }
        let (init, pick): (f64, fn(f64, f64) -> f64) = if self.high {
            (f64::NEG_INFINITY, f64::max)
        } else {
            (f64::INFINITY, f64::min)
        };
        let m = self
            .ring
            .window()
            .filter(|v| v.is_finite())
            .fold(init, pick);
        self.value = if m == init { f64::NAN } else { m };
        self.value
    }
}

/// `ta.highestbars` / `ta.lowestbars`: the offset (≤ 0) to the extreme, a tie
/// resolving to the newest; na while any value in the window is na.
#[derive(Debug)]
pub struct ExtremeBars {
    ring: Ring,
    high: bool,
}

clone_fields!(ExtremeBars { ring, high });

impl ExtremeBars {
    #[must_use]
    pub fn highest(length: usize) -> Self {
        Self {
            ring: Ring::new(length),
            high: true,
        }
    }

    #[must_use]
    pub fn lowest(length: usize) -> Self {
        Self {
            ring: Ring::new(length),
            high: false,
        }
    }

    pub fn next(&mut self, x: f64) -> f64 {
        self.ring.push(x);
        if !self.ring.full() || self.ring.window().any(f64::is_nan) {
            return f64::NAN;
        }
        let mut best = (0, f64::NAN);
        for (r, v) in self.ring.window().enumerate() {
            let better = r == 0 || if self.high { v >= best.1 } else { v <= best.1 };
            if better {
                best = (r, v);
            }
        }
        best.0 as f64 - (self.ring.buf.len() as f64 - 1.0)
    }
}

/// Population variance (divisor `window`) of the last `window` finite values,
/// each window computed whole ([`window_variance`]); an
/// na bar carries the last value.
#[derive(Debug)]
pub struct Variance {
    ring: Ring,
    value: f64,
}

clone_fields!(Variance { ring, value });

impl Variance {
    #[must_use]
    pub fn new(window: usize) -> Self {
        Self {
            ring: Ring::new(window),
            value: f64::NAN,
        }
    }

    pub fn next(&mut self, x: f64) -> f64 {
        // Carry and window, as `ta.stdev` shows.
        if !x.is_finite() {
            return self.value;
        }
        self.ring.push(x);
        if self.ring.full() {
            self.value = window_variance(self.ring.window());
        }
        self.value
    }
}

/// `ta.stdev`: the square root of [`Variance`].
#[derive(Debug)]
pub struct Stdev(Variance);

clone_fields!(Stdev { 0 });

impl Stdev {
    #[must_use]
    pub fn new(window: usize) -> Self {
        Self(Variance::new(window))
    }

    pub fn next(&mut self, x: f64) -> f64 {
        libm::sqrt(self.0.next(x))
    }
}

/// `ta.tr`: `max(high−low, |high−close[1]|, |low−close[1]|)`. Bare, bar 0 is
/// na; with `handle_na` it is `high−low`.
#[derive(Debug)]
pub struct Tr {
    handle_na: bool,
    first: bool,
    prev_close: f64,
}

clone_fields!(Tr {
    handle_na,
    first,
    prev_close
});

impl Tr {
    #[must_use]
    pub fn new(handle_na: bool) -> Self {
        Self {
            handle_na,
            first: true,
            prev_close: f64::NAN,
        }
    }

    pub fn next(&mut self, high: f64, low: f64, close: f64) -> f64 {
        let first = core::mem::replace(&mut self.first, false);
        let prev = core::mem::replace(&mut self.prev_close, close);
        if first {
            return if self.handle_na { high - low } else { f64::NAN };
        }
        (high - low)
            .max((high - prev).abs())
            .max((low - prev).abs())
    }
}

/// How [`Ewma`] starts: the SMA of the first `n` values (na before, as
/// [`Ema`] and [`Rma`]), or `prev = 0` from the first value (`nz(prev)`).
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Seed {
    Sma(usize),
    Zero,
}

/// `r = α·x + (1 − α)·r[1]` with `α` given per bar. A non-finite `x` returns
/// na and leaves the state alone, and so does a non-finite `α` once seeded.
#[derive(Debug)]
pub struct Ewma {
    seed: Option<Sma>,
    value: f64,
}

clone_fields!(Ewma { seed, value });

impl Ewma {
    #[must_use]
    pub fn new(seed: Seed) -> Self {
        Self {
            seed: match seed {
                Seed::Sma(n) => Some(Sma::new(n)),
                Seed::Zero => None,
            },
            value: f64::NAN,
        }
    }

    pub fn next(&mut self, x: f64, alpha: f64) -> f64 {
        if !x.is_finite() {
            return f64::NAN;
        }
        // The seed averages the first `n` values whatever `alpha` is, like batch.
        if self.value.is_nan()
            && let Some(sma) = &mut self.seed
        {
            self.value = sma.next(x);
            return self.value;
        }
        if !alpha.is_finite() {
            return f64::NAN;
        }
        let prev = if self.value.is_nan() { 0.0 } else { self.value };
        self.value = alpha * x + (1.0 - alpha) * prev;
        self.value
    }
}

/// `ta.atr`: the [`Rma`] of `tr(handle_na)`, as the built-in `atr` averages.
#[derive(Debug)]
pub struct Atr {
    tr: Tr,
    avg: Rma,
}

clone_fields!(Atr { tr, avg });

impl Atr {
    #[must_use]
    pub fn new(period: usize) -> Self {
        Self {
            tr: Tr::new(true),
            avg: Rma::new(period),
        }
    }

    pub fn next(&mut self, high: f64, low: f64, close: f64) -> f64 {
        let tr = self.tr.next(high, low, close);
        self.avg.next(tr)
    }
}

/// Population mean absolute deviation about the window's mean (CCI's divisor).
#[derive(Debug)]
pub struct Mad(Ring);

clone_fields!(Mad { 0 });

impl Mad {
    #[must_use]
    pub fn new(window: usize) -> Self {
        Self(Ring::new(window))
    }

    pub fn next(&mut self, x: f64) -> f64 {
        self.0.push(x);
        if !self.0.full() {
            return f64::NAN;
        }
        let n = self.0.buf.len() as f64;
        let mean = self.0.window().sum::<f64>() / n;
        self.0.window().map(|v| (v - mean).abs()).sum::<f64>() / n
    }
}

/// `math.sum`: the window's sum, na while any value in it is.
#[derive(Debug)]
pub struct Sum(Ring);

clone_fields!(Sum { 0 });

impl Sum {
    #[must_use]
    pub fn new(window: usize) -> Self {
        Self(Ring::new(window))
    }

    pub fn next(&mut self, x: f64) -> f64 {
        self.0.push(x);
        if !self.0.full() {
            return f64::NAN;
        }
        self.0.window().sum()
    }
}

/// `ta.cog`: `−Σ(k+1)·x[k] / Σx[k]` over the window, `k` bars back; na on a
/// zero denominator.
#[derive(Debug)]
pub struct Cog(Ring);

clone_fields!(Cog { 0 });

impl Cog {
    #[must_use]
    pub fn new(window: usize) -> Self {
        Self(Ring::new(window))
    }

    pub fn next(&mut self, x: f64) -> f64 {
        self.0.push(x);
        if !self.0.full() {
            return f64::NAN;
        }
        let (mut num, mut denom) = (0.0, 0.0);
        for (k, price) in self.0.window().rev().enumerate() {
            num += (k + 1) as f64 * price;
            denom += price;
        }
        if denom == 0.0 { f64::NAN } else { -num / denom }
    }
}

/// `ta.cum`: the running total; a non-finite value adds nothing.
#[derive(Debug, Default)]
pub struct Cum {
    total: f64,
}

clone_fields!(Cum { total });

impl Cum {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    pub fn next(&mut self, x: f64) -> f64 {
        if x.is_finite() {
            self.total += x;
        }
        self.total
    }
}

/// `ta.linreg`: the least-squares line over the window, read `offset` bars
/// back from its newest point.
#[derive(Debug)]
pub struct Linreg {
    ring: Ring,
    offset: f64,
    mean_x: f64,
    var_x: f64,
}

clone_fields!(Linreg {
    ring,
    offset,
    mean_x,
    var_x
});

impl Linreg {
    #[must_use]
    pub fn new(window: usize, offset: i64) -> Self {
        let mean_x = (window as f64 - 1.0) / 2.0;
        Self {
            ring: Ring::new(window),
            offset: offset as f64,
            mean_x,
            var_x: (0..window).map(|k| sq(k as f64 - mean_x)).sum(),
        }
    }

    pub fn next(&mut self, x: f64) -> f64 {
        self.ring.push(x);
        if !self.ring.full() {
            return f64::NAN;
        }
        let w = self.ring.buf.len() as f64;
        let mean_y = self.ring.window().sum::<f64>() / w;
        let cov: f64 = self
            .ring
            .window()
            .enumerate()
            .map(|(k, y)| (k as f64 - self.mean_x) * (y - mean_y))
            .sum();
        let slope = if self.var_x == 0.0 {
            0.0
        } else {
            cov / self.var_x
        };
        let intercept = mean_y - slope * self.mean_x;
        intercept + slope * (w - 1.0 - self.offset)
    }
}

/// `ta.percentrank`: the percent of the `window` previous values at or below
/// the current one, na on a non-finite current value; a non-finite previous
/// value is not at or below it.
#[derive(Debug)]
pub struct Percentrank {
    ring: Ring,
    window: usize,
}

clone_fields!(Percentrank { ring, window });

impl Percentrank {
    #[must_use]
    pub fn new(window: usize) -> Self {
        Self {
            ring: Ring::new(if window == 0 { 0 } else { window + 1 }),
            window,
        }
    }

    pub fn next(&mut self, x: f64) -> f64 {
        self.ring.push(x);
        if !self.ring.full() || !x.is_finite() {
            return f64::NAN;
        }
        let at_or_below = self
            .ring
            .window()
            .take(self.window)
            .filter(|&v| v <= x)
            .count();
        100.0 * at_or_below as f64 / self.window as f64
    }
}

/// `ta.correlation`: Pearson over the window; na on a flat one.
#[derive(Debug)]
pub struct Correlation {
    a: Ring,
    b: Ring,
}

clone_fields!(Correlation { a, b });

impl Correlation {
    #[must_use]
    pub fn new(window: usize) -> Self {
        Self {
            a: Ring::new(window),
            b: Ring::new(window),
        }
    }

    pub fn next(&mut self, a: f64, b: f64) -> f64 {
        self.a.push(a);
        self.b.push(b);
        if !self.a.full() {
            return f64::NAN;
        }
        let w = self.a.buf.len() as f64;
        let mx = self.a.window().sum::<f64>() / w;
        let my = self.b.window().sum::<f64>() / w;
        let (mut sxy, mut sxx, mut syy) = (0.0, 0.0, 0.0);
        for (x, y) in self.a.window().zip(self.b.window()) {
            sxy += (x - mx) * (y - my);
            sxx += sq(x - mx);
            syy += sq(y - my);
        }
        let den = libm::sqrt(sxx * syy);
        if den > 0.0 { sxy / den } else { f64::NAN }
    }
}

/// `ta.percentile_nearest_rank`: non-finite values are left out; na on a
/// window with none finite.
#[derive(Debug)]
pub struct PercentileNearestRank {
    ring: Ring,
    pct: f64,
    sorted: Vec<f64>,
}

/// `sorted` is scratch: a clone gets its own buffer and a restore copies none.
impl Clone for PercentileNearestRank {
    fn clone(&self) -> Self {
        Self {
            ring: self.ring.clone(),
            pct: self.pct,
            sorted: Vec::with_capacity(self.ring.buf.len()),
        }
    }

    fn clone_from(&mut self, source: &Self) {
        self.ring.clone_from(&source.ring);
        self.pct = source.pct;
    }
}

impl PercentileNearestRank {
    #[must_use]
    pub fn new(window: usize, pct: f64) -> Self {
        Self {
            ring: Ring::new(window),
            pct,
            sorted: Vec::with_capacity(window),
        }
    }

    pub fn next(&mut self, x: f64) -> f64 {
        self.ring.push(x);
        if !self.ring.full() {
            return f64::NAN;
        }
        self.sorted.clear();
        self.sorted
            .extend(self.ring.window().filter(|v| v.is_finite()));
        if self.sorted.is_empty() {
            return f64::NAN;
        }
        self.sorted.sort_by(f64::total_cmp);
        let len = self.sorted.len();
        let rank = libm::ceil((self.pct / 100.0) * len as f64).max(1.0) as usize;
        self.sorted[rank.min(len) - 1]
    }
}

/// `primitives::ma_of` as state: `"sma"`, `"ema"`, `"rma"`, `"wma"` or
/// `"vwma"`; any other word is always na.
#[derive(Debug)]
pub enum Ma {
    Sma(Sma),
    Ema(Ema),
    Rma(Rma),
    Wma(Wma),
    Vwma(Vwma),
    Unknown,
}

impl Clone for Ma {
    fn clone(&self) -> Self {
        match self {
            Self::Sma(s) => Self::Sma(s.clone()),
            Self::Ema(s) => Self::Ema(s.clone()),
            Self::Rma(s) => Self::Rma(s.clone()),
            Self::Wma(s) => Self::Wma(s.clone()),
            Self::Vwma(s) => Self::Vwma(s.clone()),
            Self::Unknown => Self::Unknown,
        }
    }

    fn clone_from(&mut self, source: &Self) {
        match (&mut *self, source) {
            (Self::Sma(a), Self::Sma(b)) => a.clone_from(b),
            (Self::Ema(a), Self::Ema(b)) => a.clone_from(b),
            (Self::Rma(a), Self::Rma(b)) => a.clone_from(b),
            (Self::Wma(a), Self::Wma(b)) => a.clone_from(b),
            (Self::Vwma(a), Self::Vwma(b)) => a.clone_from(b),
            _ => *self = source.clone(),
        }
    }
}

impl Ma {
    #[must_use]
    pub fn new(kind: &str, length: usize) -> Self {
        match kind {
            "sma" => Self::Sma(Sma::new(length)),
            "ema" => Self::Ema(Ema::new(length)),
            "rma" => Self::Rma(Rma::new(length)),
            "wma" => Self::Wma(Wma::new(length)),
            "vwma" => Self::Vwma(Vwma::new(length)),
            _ => Self::Unknown,
        }
    }

    /// `volume` weighs only the VWMA.
    pub fn next(&mut self, src: f64, volume: f64) -> f64 {
        match self {
            Self::Sma(s) => s.next(src),
            Self::Ema(s) => s.next(src),
            Self::Rma(s) => s.next(src),
            Self::Wma(s) => s.next(src),
            Self::Vwma(s) => s.next(src, volume),
            Self::Unknown => f64::NAN,
        }
    }
}

/// The session a bar belongs to: a run of bars with one finite `date`. A bar
/// without one belongs to none and ends the run.
#[derive(Clone, Copy, Debug, Default)]
pub struct Session {
    date: f64,
    open: bool,
    /// Sessions begun so far, 1 in the first.
    pub count: usize,
    /// Every phase in the session so far is known: neither NaN nor a written
    /// indicator's -1.
    pub clean: bool,
}

impl Session {
    /// `None` when the bar is in no session, else whether it opens one.
    pub fn next(&mut self, date: f64, phase: f64) -> Option<bool> {
        if !date.is_finite() {
            self.open = false;
            return None;
        }
        let opens = !(self.open && date == self.date);
        if opens {
            (self.date, self.open, self.clean) = (date, true, true);
            self.count += 1;
        }
        self.clean &= phase >= 0.0;
        Some(opens)
    }
}

/// `x²` as one product, which `primitives::window`'s batch kernels share: unoptimized, std's `powi(2)` is the
/// C runtime's `pow` on x86_64-pc-windows-msvc, which can round otherwise.
fn sq(x: f64) -> f64 {
    x * x
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clone_from_reuses_the_buffers() {
        let mut a = Hma::new(16);
        let b = a.clone();
        let ptrs = |h: &Hma| {
            [
                h.half.ring.buf.as_ptr(),
                h.full.ring.buf.as_ptr(),
                h.smooth.ring.buf.as_ptr(),
            ]
        };
        let before = ptrs(&a);
        for x in [1.0, 2.0, 1.5, 4.0, 3.0] {
            a.next(x);
        }
        a.clone_from(&b);
        assert_eq!(ptrs(&a), before);

        let mut p = PercentileNearestRank::new(32, 50.0);
        let q = p.clone();
        assert!(q.sorted.capacity() >= 32 && q.sorted.is_empty());
        let (ring, sorted) = (p.ring.buf.as_ptr(), p.sorted.as_ptr());
        for x in 0..40 {
            p.next(f64::from(x));
        }
        p.clone_from(&q);
        assert_eq!((p.ring.buf.as_ptr(), p.sorted.as_ptr()), (ring, sorted));

        let ptr = |m: &Ma| match m {
            Ma::Wma(w) => w.ring.buf.as_ptr(),
            _ => panic!("not a WMA"),
        };
        for kind in ["wma", "vwma", "sma", "ema", "rma"] {
            let mut m = Ma::new(kind, 8);
            for i in 0..20 {
                m.next(f64::from(i) + 1.0, 2.0);
            }
            let saved = m.clone();
            let mut want = saved.clone();
            for i in 0..5 {
                m.next(f64::from(i) * 3.0, 1.0);
            }
            m.clone_from(&saved);
            for i in 0..5 {
                let x = f64::from(i) * 7.0 + 1.0;
                let (got, want) = (m.next(x, 3.0), want.next(x, 3.0));
                assert!(got.is_finite());
                assert_eq!(got.to_bits(), want.to_bits(), "{kind}");
            }
        }
        let mut m = Ma::new("wma", 8);
        let before = ptr(&m);
        let saved = m.clone();
        for i in 0..20 {
            m.next(f64::from(i), 1.0);
        }
        m.clone_from(&saved);
        assert_eq!(ptr(&m), before);
    }
}
