//! The variance of one window, shared with `taji-indicators`' batch `variance`.

/// `ta.stdev` before its square root, in two passes: the mean from a
/// compensated sum, then the compensated sum of `(x − mean)²`, over `n`.
/// `Σx²/n − mean²` cancels at price magnitudes.
pub fn window_variance(values: impl Iterator<Item = f64> + Clone) -> f64 {
    let (mut n, mut sum) = (0.0, Neumaier::default());
    for x in values.clone() {
        n += 1.0;
        sum.add(x);
    }
    let mean = sum.total() / n;
    let mut squares = Neumaier::default();
    for x in values {
        squares.add((x - mean) * (x - mean));
    }
    squares.total() / n
}

/// Neumaier's compensated sum.
#[derive(Default)]
pub(crate) struct Neumaier {
    sum: f64,
    comp: f64,
}

impl Neumaier {
    pub(crate) fn add(&mut self, x: f64) {
        let t = self.sum + x;
        self.comp += if self.sum.abs() >= x.abs() {
            (self.sum - t) + x
        } else {
            (x - t) + self.sum
        };
        self.sum = t;
    }

    pub(crate) fn total(&self) -> f64 {
        self.sum + self.comp
    }
}

#[cfg(test)]
mod tests {
    use alloc::vec::Vec;

    use super::window_variance;

    /// A seeded walk of prices near 182 in integer hundredths, every step a cent or more.
    fn cents(n: usize) -> Vec<i64> {
        let mut state = 0x2545_F491_4F6C_DD1D_u64;
        let mut price = 18_200_i64;
        (0..n)
            .map(|_| {
                state ^= state << 13;
                state ^= state >> 7;
                state ^= state << 17;
                let step = (state % 4) as i64 + 1;
                price += if state & 1 << 40 == 0 { step } else { -step };
                price
            })
            .collect()
    }

    #[test]
    fn a_window_of_cent_prices_is_within_1e_12_of_its_exact_variance() {
        let prices = cents(2_000);
        // A shorter window spans a few cents, where rounding the cents to binary
        // already moves its variance by more than 1e-12.
        for window in [20, 50, 200] {
            for w in prices.windows(window) {
                let n = window as i128;
                let (sum, squares) = w.iter().fold((0_i128, 0_i128), |(s, q), &x| {
                    (s + i128::from(x), q + i128::from(x) * i128::from(x))
                });
                // n²·variance = nΣx² − (Σx)², exact in hundredths squared.
                let exact = (n * squares - sum * sum) as f64 / (n * n) as f64 / 10_000.0;
                let got = window_variance(w.iter().map(|&x| x as f64 / 100.0));
                assert!(
                    (got - exact).abs() <= 1e-12 * exact,
                    "window {window} ending {}: got {got}, want {exact}",
                    w[window - 1]
                );
            }
        }
    }
}
