//! Streaming indicators: O(1) state per bar, the same call on a tick or a close.
//! Batch `compute` is a loop over the stream, so the chart, the SDK and the
//! kernel's instance store read one set of numbers. `NaN` is `na`.

use serde::de::DeserializeOwned;

use crate::Bars;

/// One bar. A tick is the forming bar's running state, a close its final one.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Bar {
    pub time: i64,
    pub open: f64,
    pub high: f64,
    pub low: f64,
    pub close: f64,
    pub volume: f64,
    /// The series' bar length in seconds, the intraday guard's input.
    pub span: i64,
    /// The trading day, `yyyymmdd`.
    pub date: f64,
    /// `0` premarket, `1` regular, `2` postmarket; NaN when unclassifiable.
    pub phase: f64,
    /// UTC seconds of the scheduled regular open of this bar's session; NaN unknown.
    pub regular_open: f64,
    /// This bar opens its session.
    pub opens: bool,
    /// The corporate events on this bar's session date, [`crate::anchor::Event::bit`]s.
    pub events: u8,
}

/// 16 sessions of 15m bars, 04:00–20:00 ET from 2024-01-19 to 2024-02-09 (EST,
/// no DST) across three weekends and a month edge: a reproducible walk in
/// cents, volume heavier in regular hours.
pub fn synthetic_15m() -> Vec<Bar> {
    let mut state = 0x2545_F491_4F6C_DD1D_u64;
    let mut rand = move || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        (state >> 11) as f64 / (1_u64 << 53) as f64
    };
    let cents = |x: f64| (x * 100.0).round() / 100.0;
    let days: [u32; 16] = [
        19, 22, 23, 24, 25, 26, 29, 30, 31, 32, 33, 36, 37, 38, 39, 40,
    ];
    let mut close = 100.0_f64;
    let mut out = Vec::new();
    for doy in days {
        let (month, day) = if doy > 31 { (2, doy - 31) } else { (1, doy) };
        // 2024-01-01 is day 19723; 04:00 EST is 09:00 UTC.
        let open_utc = (19_722 + i64::from(doy)) * 86_400 + 9 * 3_600;
        for k in 0..64 {
            let minute = 240 + 15 * k;
            let phase = if minute < 570 {
                0.0
            } else if minute < 960 {
                1.0
            } else {
                2.0
            };
            let open = close;
            close = cents((open + rand() * 0.8 - 0.4).max(1.0));
            out.push(Bar {
                time: open_utc + 900 * k,
                open,
                high: cents(open.max(close) + rand() * 0.3),
                low: cents(open.min(close) - rand() * 0.3),
                close,
                volume: ((if phase == 1.0 { 50_000.0 } else { 4_000.0 }) * (0.5 + rand())).round(),
                span: 900,
                date: f64::from(20_240_000 + month * 100 + day),
                phase,
                regular_open: ((19_722 + i64::from(doy)) * 86_400 + 52_200) as f64,
                opens: out.is_empty(),
                events: 0,
            });
        }
    }
    out
}

/// `Clone` whose `clone_from` copies field by field, so a restore reuses every
/// buffer (a derived `clone_from` clones and drops).
macro_rules! clone_fields {
    ($t:ty { $($f:tt),* }) => {
        impl Clone for $t {
            fn clone(&self) -> Self {
                Self { $($f: self.$f.clone()),* }
            }
            fn clone_from(&mut self, source: &Self) {
                $(self.$f.clone_from(&source.$f);)*
            }
        }
    };
}
pub(crate) use clone_fields;

/// An indicator as state. Buffers are sized in `new`, so `clone_from` (commit
/// and restore) allocates nothing.
pub trait Stream: Clone + Send {
    type Params: DeserializeOwned + Default;
    const OUTPUTS: &'static [&'static str];
    fn new(p: &Self::Params) -> Self;
    /// Advance by `bar` (and its source `src`), one value per output into `out`.
    fn next(&mut self, bar: &Bar, src: f64, out: &mut [f64]);
    /// Daily bars, each `[time, open, high, low, close, volume, date]`,
    /// handed before its `next` to a def that reads them
    /// ([`crate::defs::Def::reads_daily`]): for `Daily::Based` those closed by
    /// the coming bar's end and not by the bar before's (on the first bar,
    /// every one before it), oldest first; for `Daily::Prior` the trading day
    /// before the bar's, once closed, on every bar. Not called when none is
    /// handed; the batch path hands none.
    fn daily(&mut self, _rows: &[f64]) {}
    /// The symbol's tick at its last price, handed once before the first
    /// bar; NaN unknown.
    fn tick(&mut self, _mintick: f64) {}
    /// Its drawings now, as the wire's `drawings` JSON; `None` for none.
    fn drawings(&self) -> Option<String> {
        None
    }
}

/// A [`Stream`] behind a trait object: `working` takes every tick, `committed`
/// holds the last close.
pub trait Step: Send {
    fn next(&mut self, bar: &Bar, src: f64);
    /// `committed = working`.
    fn commit(&mut self);
    /// `working = committed`.
    fn restore(&mut self);
    /// The last `next`'s values, in `OUTPUTS` order.
    fn outputs(&self) -> &[f64];
    /// As [`Stream::daily`].
    fn daily(&mut self, _rows: &[f64]) {}
    /// As [`Stream::tick`].
    fn tick(&mut self, _mintick: f64) {}
    /// As [`Stream::drawings`].
    fn drawings(&self) -> Option<String> {
        None
    }
}

struct Stepper<S: Stream> {
    working: S,
    committed: S,
    out: Vec<f64>,
}

impl<S: Stream> Step for Stepper<S> {
    fn next(&mut self, bar: &Bar, src: f64) {
        self.working.next(bar, src, &mut self.out);
    }
    fn commit(&mut self) {
        self.committed.clone_from(&self.working);
    }
    fn restore(&mut self) {
        self.working.clone_from(&self.committed);
    }
    fn outputs(&self) -> &[f64] {
        &self.out
    }
    fn daily(&mut self, rows: &[f64]) {
        self.working.daily(rows);
    }
    fn tick(&mut self, mintick: f64) {
        self.working.tick(mintick);
        self.committed.tick(mintick);
    }
    fn drawings(&self) -> Option<String> {
        self.working.drawings()
    }
}

/// A fresh [`Step`] for stream `S` from its params JSON (unknown fields refused).
pub fn step<S: Stream + 'static>(params: &serde_json::Value) -> Result<Box<dyn Step>, String> {
    let p: S::Params = serde::Deserialize::deserialize(params).map_err(|e| e.to_string())?;
    let s = S::new(&p);
    Ok(Box::new(Stepper {
        committed: s.clone(),
        working: s,
        out: vec![f64::NAN; S::OUTPUTS.len()],
    }))
}

/// Batch: `S` over every bar and its source, one column per output. A column
/// `bars` does not hold reads NaN; `span` is the bars' median spacing, and only
/// row 0 can open its session.
#[must_use]
pub fn run<S: Stream>(bars: &Bars, src: &[f64], p: &S::Params) -> Vec<Vec<f64>> {
    let at = |s: &[f64], i: usize| s.get(i).copied().unwrap_or(f64::NAN);
    let span = crate::primitives::median_bar_spacing_secs(bars.time);
    let mut s = S::new(p);
    let mut cols = vec![Vec::with_capacity(src.len()); S::OUTPUTS.len()];
    let mut out = vec![f64::NAN; S::OUTPUTS.len()];
    for (i, &x) in src.iter().enumerate() {
        let bar = Bar {
            time: bars.time.get(i).copied().unwrap_or(0),
            open: at(bars.open, i),
            high: at(bars.high, i),
            low: at(bars.low, i),
            close: at(bars.close, i),
            volume: at(bars.volume, i),
            span,
            date: at(bars.session_date, i),
            phase: at(bars.session_phase, i),
            regular_open: at(bars.regular_open, i),
            opens: i == 0 && bars.opens_session,
            events: bars.events.get(i).copied().unwrap_or(0),
        };
        s.next(&bar, x, &mut out);
        for (col, &v) in cols.iter_mut().zip(&out) {
            col.push(v);
        }
    }
    cols
}

/// A [`Step`] from params JSON.
pub type Make = fn(&serde_json::Value) -> Result<Box<dyn Step>, String>;

/// A non-finite source is na: it returns the last value and leaves the state
/// untouched, so the window covers the last `length` finite values.
#[derive(Debug)]
pub struct Sma {
    ring: Vec<f64>,
    pos: usize,
    count: usize,
    sum: f64,
    comp: f64,
    value: f64,
}

clone_fields!(Sma {
    ring,
    pos,
    count,
    sum,
    comp,
    value
});

impl Sma {
    #[must_use]
    pub fn new(length: usize) -> Self {
        Self {
            ring: vec![0.0; length],
            pos: 0,
            count: 0,
            sum: 0.0,
            comp: 0.0,
            value: f64::NAN,
        }
    }

    pub fn next(&mut self, x: f64) -> f64 {
        let len = self.ring.len();
        // The SMA carries over an na bar.
        if !x.is_finite() || len == 0 {
            return self.value;
        }
        let full = self.count == len;
        let old = if full { self.ring[self.pos] } else { 0.0 };
        self.ring[self.pos] = x;
        self.pos = (self.pos + 1) % len;
        if !full {
            self.count += 1;
        }
        // Kahan-compensated rolling sum; it is not re-baselined.
        self.add(x);
        if full {
            self.add(-old);
        }
        if self.count == len {
            self.value = self.sum / len as f64;
        }
        self.value
    }

    fn add(&mut self, v: f64) {
        let y = v - self.comp;
        let t = self.sum + y;
        self.comp = t - self.sum - y;
        self.sum = t;
    }
}

/// Seeded with the SMA of its first `length` values, na before, then `prev + α(x − prev)` (PyneCore `lib/ta.py` ema).
/// A non-finite source is na and skipped whole, as in [`Sma`].
#[derive(Debug)]
pub struct Ema {
    length: usize,
    alpha: f64,
    seed: Sma,
    value: f64,
}

clone_fields!(Ema {
    length,
    alpha,
    seed,
    value
});

impl Ema {
    #[must_use]
    pub fn new(length: usize) -> Self {
        Self {
            length,
            alpha: 2.0 / (length as f64 + 1.0),
            seed: Sma::new(length),
            value: f64::NAN,
        }
    }

    pub fn next(&mut self, x: f64) -> f64 {
        if !x.is_finite() || self.length == 0 {
            return f64::NAN;
        }
        if self.length == 1 {
            self.value = x;
        } else if self.value.is_nan() {
            self.value = self.seed.next(x);
        } else {
            self.value += self.alpha * (x - self.value);
        }
        self.value
    }
}

/// Wilder's `(prev·(n−1) + x)/n`, SMA-seeded like [`Ema`].
#[derive(Debug)]
pub struct Rma {
    length: usize,
    seed: Sma,
    value: f64,
}

clone_fields!(Rma {
    length,
    seed,
    value
});

impl Rma {
    #[must_use]
    pub fn new(length: usize) -> Self {
        Self {
            length,
            seed: Sma::new(length),
            value: f64::NAN,
        }
    }

    pub fn next(&mut self, x: f64) -> f64 {
        if x.is_nan() || self.length == 0 {
            return f64::NAN;
        }
        if self.value.is_nan() {
            self.value = self.seed.next(x);
        } else {
            self.value = (self.value * (self.length as f64 - 1.0) + x) / self.length as f64;
        }
        self.value
    }
}

/// Each side is zeroed under 1e-10 and saturates, down side first
/// (PyneCore `lib/ta.py` rsi), so a flat series reads 100.
#[derive(Debug)]
pub struct Rsi {
    prev: f64,
    up: Rma,
    down: Rma,
}

clone_fields!(Rsi { prev, up, down });

impl Rsi {
    #[must_use]
    pub fn new(length: usize) -> Self {
        Self {
            prev: f64::NAN,
            up: Rma::new(length),
            down: Rma::new(length),
        }
    }

    pub fn next(&mut self, x: f64) -> f64 {
        // `change` is na on an na bar and the bar after, which add no up or
        // down.
        let p = std::mem::replace(&mut self.prev, x);
        if x.is_nan() {
            return f64::NAN;
        }
        if p.is_nan() {
            return f64::NAN;
        }
        let u = self.up.next((x - p).max(0.0));
        let d = self.down.next((p - x).max(0.0));
        if d <= 1e-10 {
            100.0
        } else if u <= 1e-10 {
            0.0
        } else {
            100.0 - 100.0 / (1.0 + u / d)
        }
    }
}

#[cfg(test)]
pub(crate) mod testkit {
    use super::Bar;

    /// A reproducible random walk of `n` bars, a few with a run of equal closes.
    pub fn bars(n: usize) -> Vec<Bar> {
        let mut state = 0x9E37_79B9_7F4A_7C15_u64;
        let mut rand = move || {
            state = state
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            (state >> 11) as f64 / (1_u64 << 53) as f64
        };
        let mut price = 100.0_f64;
        (0..n)
            .map(|i| {
                if i % 97 < 90 {
                    price = (price + rand() * 4.0 - 2.0).max(1.0);
                }
                Bar {
                    time: 1_700_000_000 + i as i64 * 60,
                    open: price,
                    high: price + rand(),
                    low: price - rand(),
                    close: price,
                    volume: (100.0 + rand() * 9900.0).round(),
                    span: 60,
                    date: f64::NAN,
                    phase: f64::NAN,
                    regular_open: f64::NAN,
                    opens: false,
                    events: 0,
                }
            })
            .collect()
    }

    pub const SIZES: [usize; 5] = [50, 250, 1000, 5000, 25000];

    /// `got` equals `want` to 1e-12 relative, na where na.
    pub fn close(label: &str, got: &[f64], want: &[f64]) {
        assert_eq!(got.len(), want.len(), "{label}: length");
        for (i, (g, w)) in got.iter().zip(want).enumerate() {
            if w.is_nan() {
                assert!(g.is_nan(), "{label} i={i}: got {g}, want na");
            } else {
                assert!(
                    (g - w).abs() <= 1e-12 * w.abs().max(1.0),
                    "{label} i={i}: got {g}, want {w}"
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::testkit::{SIZES, bars};
    use super::*;

    const CASES: [(&str, &str); 4] = [
        ("ema", r#"{"period": 9}"#),
        ("rsi", r#"{"length": 14}"#),
        ("volume", r#"{"ma_length": 5}"#),
        ("volume", "{}"),
    ];

    fn batch(name: &str, params: &str, bs: &[Bar]) -> Vec<Vec<f64>> {
        let col = |f: fn(&Bar) -> f64| bs.iter().map(f).collect::<Vec<f64>>();
        let time: Vec<i64> = bs.iter().map(|b| b.time).collect();
        let (open, high, low) = (col(|b| b.open), col(|b| b.high), col(|b| b.low));
        let (close, volume) = (col(|b| b.close), col(|b| b.volume));
        let bars = Bars {
            time: &time,
            open: &open,
            high: &high,
            low: &low,
            close: &close,
            volume: &volume,
            ..Bars::default()
        };
        let params: serde_json::Value = serde_json::from_str(params).unwrap();
        (crate::defs::by_name(name).unwrap().compute)(&bars, &close, &params).unwrap()
    }

    fn make(name: &str, params: &str) -> Box<dyn Step> {
        let make = crate::defs::by_name(name).unwrap().make;
        make(&serde_json::from_str(params).unwrap()).unwrap()
    }

    #[test]
    fn a_step_run_is_the_batch_bit_for_bit() {
        for (name, params) in CASES {
            let bs = bars(300);
            let want = batch(name, params, &bs);
            let mut step = make(name, params);
            for (i, b) in bs.iter().enumerate() {
                step.restore();
                step.next(b, b.close);
                step.commit();
                for (o, &v) in step.outputs().iter().enumerate() {
                    assert_eq!(v.to_bits(), want[o][i].to_bits(), "{name} out {o} i={i}");
                }
            }
        }
    }

    #[test]
    fn ticks_then_close_is_the_close() {
        for (name, params) in CASES {
            let bs = bars(300);
            let want = batch(name, params, &bs);
            let mut step = make(name, params);
            for (i, b) in bs.iter().enumerate() {
                for k in [0.25, 0.5, 0.75] {
                    let tick = Bar {
                        close: b.open + (b.close - b.open) * k + 3.0,
                        high: b.high + 3.0,
                        volume: b.volume * k,
                        ..*b
                    };
                    step.restore();
                    step.next(&tick, tick.close);
                }
                step.restore();
                step.next(b, b.close);
                step.commit();
                for (o, &v) in step.outputs().iter().enumerate() {
                    assert_eq!(v.to_bits(), want[o][i].to_bits(), "{name} out {o} i={i}");
                }
            }
        }
    }

    #[test]
    fn a_prefix_is_the_full_run() {
        for (name, params) in CASES {
            let bs = bars(SIZES[2]);
            let full = batch(name, params, &bs);
            for n in SIZES.into_iter().filter(|&n| n < bs.len()) {
                for (col, f) in batch(name, params, &bs[..n]).iter().zip(&full) {
                    let same = col.iter().zip(f).all(|(a, b)| a.to_bits() == b.to_bits());
                    assert!(same, "{name} prefix {n}");
                }
            }
        }
    }

    #[test]
    fn clone_from_reuses_the_buffers() {
        let mut a = Rsi::new(14);
        let b = a.clone();
        let (up, down) = (a.up.seed.ring.as_ptr(), a.down.seed.ring.as_ptr());
        for x in [1.0, 2.0, 1.5] {
            a.next(x);
        }
        a.clone_from(&b);
        assert_eq!(
            (a.up.seed.ring.as_ptr(), a.down.seed.ring.as_ptr()),
            (up, down)
        );
    }

    #[test]
    fn an_na_source_leaves_state_untouched() {
        let mut ema = Ema::new(3);
        let mut with_gaps = Ema::new(3);
        for x in [1.0, 2.0, 4.0, 7.0, 3.0] {
            let want = ema.next(x);
            assert!(with_gaps.next(f64::NAN).is_nan());
            assert_eq!(with_gaps.next(x).to_bits(), want.to_bits());
        }
    }

    #[test]
    fn an_infinite_source_is_skipped_by_ema() {
        let mut ema = Ema::new(2);
        let mut with_inf = Ema::new(2);
        for x in [1.0, 3.0, 4.0, 10.0] {
            let want = ema.next(x);
            assert!(with_inf.next(f64::INFINITY).is_nan());
            assert!(with_inf.next(f64::NEG_INFINITY).is_nan());
            assert_eq!(with_inf.next(x).to_bits(), want.to_bits());
        }
    }

    const N: f64 = f64::NAN;
    /// The na probe's pattern at length 3: holes at bars 1 and 4.
    const HOLES: [f64; 7] = [1.0, N, 4.0, 9.0, N, 3.0, 2.0];

    #[test]
    fn an_na_source_carries_the_sma_over_its_last_non_na_values() {
        let mut sma = Sma::new(3);
        let got: Vec<f64> = HOLES.iter().map(|&x| sma.next(x)).collect();
        let (a, b) = (14.0 / 3.0, 16.0 / 3.0);
        super::testkit::close("sma", &got, &[N, N, N, a, a, b, a]);
    }

    #[test]
    fn an_infinite_source_cannot_poison_the_sum() {
        let mut sma = Sma::new(2);
        sma.next(1.0);
        assert!(sma.next(f64::INFINITY).is_nan());
        assert!(sma.next(f64::NEG_INFINITY).is_nan());
        assert_eq!(sma.next(3.0), 2.0);
        assert_eq!(sma.next(5.0), 4.0);
    }

    #[test]
    fn an_na_source_or_its_previous_bar_adds_no_rsi_change() {
        let mut rsi = Rsi::new(2);
        let got: Vec<f64> = [1.0, 2.0, N, 4.0, 3.0, 5.0]
            .iter()
            .map(|&x| rsi.next(x))
            .collect();
        // Changes at bars 1 (+1), 4 (−1) and 5 (+2): seeded at bar 4.
        super::testkit::close("rsi", &got, &[N, N, N, N, 50.0, 100.0 - 100.0 / 6.0]);
    }

    #[test]
    fn length_zero_is_all_na() {
        assert!(Sma::new(0).next(1.0).is_nan());
        assert!(Ema::new(0).next(1.0).is_nan());
        assert!(Rma::new(0).next(1.0).is_nan());
        assert!(Rsi::new(0).next(1.0).is_nan());
    }
}
