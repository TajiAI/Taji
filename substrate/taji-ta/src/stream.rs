//! The moving averages every other primitive seeds from, and RSI. `NaN` is `na`.

use alloc::vec;
use alloc::vec::Vec;

use crate::clone_fields;
use crate::variance::Neumaier;

/// A non-finite source is na: it returns the last value and leaves the state
/// untouched, so the window covers the last `length` finite values. A window
/// of one value throughout answers that value exactly.
#[derive(Debug)]
pub struct Sma {
    ring: Vec<f64>,
    pos: usize,
    count: usize,
    sum: f64,
    comp: f64,
    /// How many of the newest values equal the newest, up to the length.
    run: usize,
    value: f64,
}

clone_fields!(Sma {
    ring,
    pos,
    count,
    sum,
    comp,
    run,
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
            run: 0,
            value: f64::NAN,
        }
    }

    pub fn next(&mut self, x: f64) -> f64 {
        let len = self.ring.len();
        // The SMA carries over an na bar.
        if !x.is_finite() || len == 0 {
            return self.value;
        }
        let newest = self.ring[(self.pos + len - 1) % len];
        self.run = if self.count > 0 && x == newest {
            (self.run + 1).min(len)
        } else {
            1
        };
        let full = self.count == len;
        let old = if full { self.ring[self.pos] } else { 0.0 };
        self.ring[self.pos] = x;
        self.pos = (self.pos + 1) % len;
        if !full {
            self.count += 1;
        }
        if self.pos == 0 {
            // The ring holds the window oldest first: re-baseline the rolling
            // sum from it, so its rounding cannot accumulate.
            let mut sum = Neumaier::default();
            self.ring.iter().for_each(|&v| sum.add(v));
            (self.sum, self.comp) = (sum.total(), 0.0);
        } else {
            // Kahan-compensated rolling sum.
            self.add(x);
            if full {
                self.add(-old);
            }
        }
        if self.count == len {
            self.value = if self.run == len {
                x
            } else {
                self.sum / len as f64
            };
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
        let p = core::mem::replace(&mut self.prev, x);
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
mod tests {
    use super::*;

    /// A seeded xorshift in [0, 1).
    fn xorshift() -> impl FnMut() -> f64 {
        let mut state = 0x9E37_79B9_7F4A_7C15_u64;
        move || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (state >> 11) as f64 / (1_u64 << 53) as f64
        }
    }

    #[test]
    fn every_window_of_three_zeros_is_exactly_zero() {
        let mut rand = xorshift();
        let mut sma = Sma::new(3);
        let (mut windows, mut off) = (0, 0);
        for i in 0..3_000 {
            let x = if i % 10 < 3 { 0.0 } else { rand() * 45.0 };
            let v = sma.next(x);
            if i % 10 == 2 {
                windows += 1;
                off += usize::from(v.to_bits() != 0.0_f64.to_bits());
            }
        }
        assert_eq!((windows, off), (300, 0));
    }

    #[test]
    fn a_flat_window_answers_its_value_bit_for_bit() {
        let mut rand = xorshift();
        for (length, flat) in [(3, 0.1), (7, 182.03), (20, 1e-7)] {
            let mut sma = Sma::new(length);
            for _ in 0..50 {
                sma.next(rand() * 45.0);
            }
            let mut v = f64::NAN;
            for _ in 0..length {
                v = sma.next(flat);
            }
            assert_eq!(v.to_bits(), flat.to_bits(), "length {length}");
        }
    }

    /// A burst of values near 1e9 every 5,000 bars leaves rounding in a rolling
    /// sum that only the re-baseline clears once the burst leaves the window.
    #[test]
    fn a_million_bars_stay_within_1e_12_of_a_compensated_window_sum() {
        const LENGTH: usize = 50;
        let mut rand = xorshift();
        let mut sma = Sma::new(LENGTH);
        let mut window = alloc::collections::VecDeque::with_capacity(LENGTH);
        for i in 0..1_000_000 {
            let x = if i % 5_000 < 100 {
                1e9 + rand() * 1e9
            } else {
                rand() * 45.0
            };
            let v = sma.next(x);
            if window.len() == LENGTH {
                window.pop_front();
            }
            window.push_back(x);
            if window.len() == LENGTH {
                let mut sum = Neumaier::default();
                window.iter().for_each(|&x| sum.add(x));
                let want = sum.total() / LENGTH as f64;
                assert!(
                    (v - want).abs() <= 1e-12 * want,
                    "bar {i}: got {v}, want {want}"
                );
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
}
