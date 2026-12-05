//! The EWMA recurrence (`ta.rma`, adaptive-α, the `nz(prev)` idiom) and
//! `ta.ema`. `f64::NAN` is the warm-up sentinel (≙ `na`).

/// How the EWMA recurrence is seeded: `Sma` is `ta.rma`'s, `Zero` the
/// hand-rolled `nz(prev)`. `ta.ema` is [`ema`], not a seed of this recurrence.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum EwmaSeed {
    /// Bars `0..window-1` are NaN; `r[window-1] = mean(src[0..window])`;
    /// recurrence from `window`. Matches `ta.rma`'s SMA seed.
    Sma(usize),
    /// Bars before the first finite `src` index are `NaN`; from there, the
    /// recurrence's PREVIOUS state is treated as `0.0` whenever it doesn't
    /// exist yet — the `nz(prev, 0)` idiom (`prev := nz(prev[1]) + alpha *
    /// (src - nz(prev[1]))`). `Zero`'s first output is
    /// `alpha[k]*src[k] + (1-alpha[k])*0.0 = alpha[k]*src[k]`, a fraction of
    /// the first real input, not the raw input value. Matches PMO's
    /// `rocMA`/`pmoLine`/`signal` triple chain — none of
    /// the community indicators using this idiom re-seed with `src[k]`.
    Zero,
}

/// `r[i] = alpha[i]·src[i] + (1 − alpha[i])·r[i−1]`, seeded per `seed`.
///
/// `alpha` is a per-bar series so fixed-α (RMA) and adaptive-α (KAMA) share
/// one path; `alpha.len()` must equal `src.len()`.
/// Returns a `Vec<f64>` of `src.len()`, `f64::NAN` on warm-up bars. O(n): one
/// recurrence pass plus, for `Sma`, one `window`-wide seed scan.
#[must_use]
pub fn ewma(src: &[f64], alpha: &[f64], seed: EwmaSeed) -> Vec<f64> {
    debug_assert_eq!(src.len(), alpha.len(), "ewma: alpha must be per-bar");
    let n = src.len();
    let mut out = vec![f64::NAN; n];
    if n == 0 {
        return out;
    }
    let (start, seed_value) = match seed {
        EwmaSeed::Sma(window) => {
            if window == 0 {
                return out; // no seed window -> all NaN
            }
            // Skip LEADING NaNs (e.g. bare `ta.tr` is `na` at bar 0): seed the SMA
            // over the `window` values starting at the first finite index. NOTE:
            // leading-only — an interior NaN within that window would poison the
            // seed to NaN. Safe for `ta.tr`'s single-bar warm-up (finite after bar
            // 0, no interior gaps). For a fully-finite series the first finite index
            // is 0, so this is byte-identical to the un-skipped seed — zero drift.
            let Some(k) = src.iter().position(|v| v.is_finite()) else {
                return out; // no finite values -> all NaN
            };
            if k + window > n {
                return out; // cannot form the seed -> all NaN
            }
            (
                k + window - 1,
                src[k..k + window].iter().sum::<f64>() / window as f64,
            )
        }
        EwmaSeed::Zero => {
            // Skip LEADING NaNs (same convention as Sma), but seed
            // the recurrence's PREVIOUS state at 0.0, not src[k].
            let Some(k) = src.iter().position(|v| v.is_finite()) else {
                return out; // no finite values -> all NaN
            };
            (k, alpha[k] * src[k] + (1.0 - alpha[k]) * 0.0)
        }
    };
    out[start] = seed_value;
    let mut prev = seed_value;
    let mut ops = 0usize;
    for i in (start + 1)..n {
        prev = alpha[i] * src[i] + (1.0 - alpha[i]) * prev;
        out[i] = prev;
        ops += 1;
    }
    debug_assert!(ops <= n, "ewma must be single-pass O(n)");
    out
}

/// `ta.ema`: [`crate::stream::Ema`] over `src`, so the SMA of the first
/// `length` finite values, na before, an na source skipped whole.
#[must_use]
pub fn ema(src: &[f64], length: usize) -> Vec<f64> {
    let mut e = crate::stream::Ema::new(length);
    src.iter().map(|&x| e.next(x)).collect()
}

/// `ta.rma`: Wilder's `alpha = 1/length`, SMA-seeded. `length == 0` → all-NaN.
#[must_use]
pub fn rma(src: &[f64], length: usize) -> Vec<f64> {
    if length == 0 {
        return vec![f64::NAN; src.len()];
    }
    ewma(
        src,
        &vec![1.0 / length as f64; src.len()],
        EwmaSeed::Sma(length),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn approx(a: &[f64], b: &[f64]) {
        assert_eq!(a.len(), b.len(), "length");
        for (i, (x, y)) in a.iter().zip(b).enumerate() {
            if y.is_nan() {
                assert!(x.is_nan(), "i={i}: expected NaN, got {x}");
            } else {
                assert!((x - y).abs() < 1e-12, "i={i}: got {x}, want {y}");
            }
        }
    }

    #[test]
    fn sma_seed_nans_then_seeds_at_window_minus_one() {
        // window=2, alpha=0.5: out[0]=NaN; out[1]=mean(1,2)=1.5;
        // out[2]=0.5*3+0.5*1.5=2.25; out[3]=3.125; out[4]=4.0625.
        let src = [1.0, 2.0, 3.0, 4.0, 5.0];
        let out = ewma(&src, &[0.5; 5], EwmaSeed::Sma(2));
        approx(&out, &[f64::NAN, 1.5, 2.25, 3.125, 4.0625]);
    }

    #[test]
    fn sma_seed_window_longer_than_series_is_all_nan() {
        let out = ewma(&[1.0, 2.0], &[0.5; 2], EwmaSeed::Sma(5));
        approx(&out, &[f64::NAN, f64::NAN]);
    }

    #[test]
    fn sma_seed_skips_leading_nan() {
        // span like bare ta.tr: NaN at bar 0. window=2, alpha=0.5.
        // first finite k=1 -> seed at k+window-1=2 = mean(src[1],src[2])=mean(2,3)=2.5;
        // recur from 3: out[3]=0.5*4+0.5*2.5=3.25; out[4]=0.5*5+0.5*3.25=4.125.
        let src = [f64::NAN, 2.0, 3.0, 4.0, 5.0];
        let out = ewma(&src, &[0.5; 5], EwmaSeed::Sma(2));
        approx(&out, &[f64::NAN, f64::NAN, 2.5, 3.25, 4.125]);
    }

    #[test]
    fn empty_input_is_empty() {
        assert!(ewma(&[], &[], EwmaSeed::Sma(2)).is_empty());
    }

    #[test]
    fn ema_is_sma_seeded() {
        // alpha = 2/3: seed at bar 1 = mean(1, 2) = 1.5; 1.5 + 2/3·1.5 = 2.5; 3.5.
        let out = ema(&[1.0, 2.0, 3.0, 4.0], 2);
        approx(&out, &[f64::NAN, 1.5, 2.5, 3.5]);
    }

    #[test]
    fn ema_skips_an_na_source_whole() {
        // The seed is the mean of the first two finite values, 2 and 4; then 3 + 2/3·2.
        let out = ema(&[f64::NAN, 2.0, f64::NAN, 4.0, 5.0], 2);
        approx(&out, &[f64::NAN, f64::NAN, f64::NAN, 3.0, 13.0 / 3.0]);
    }

    #[test]
    fn ema_constant_series_from_the_seed() {
        let out = ema(&[5.0; 4], 3);
        approx(&out, &[f64::NAN, f64::NAN, 5.0, 5.0]);
    }

    #[test]
    fn ema_empty_input_is_empty() {
        assert!(ema(&[], 3).is_empty());
    }

    #[test]
    fn ema_length_zero_all_nan() {
        approx(&ema(&[1.0, 2.0], 0), &[f64::NAN, f64::NAN]);
    }

    #[test]
    fn zero_seed_is_alpha_times_first_value_no_carry() {
        // alpha=0.5: out[0] = 0.5*10.0 + 0.5*0.0 = 5.0.
        // out[1] = 0.5*20.0 + 0.5*5.0 = 12.5.
        let out = ewma(&[10.0, 20.0], &[0.5; 2], EwmaSeed::Zero);
        approx(&out, &[5.0, 12.5]);
    }

    #[test]
    fn zero_seed_skips_leading_nan_then_seeds_at_zero() {
        // src = [NaN, 10.0]: first finite k=1. out[1] = 0.5*10.0 + 0.5*0.0 = 5.0.
        let out = ewma(&[f64::NAN, 10.0], &[0.5; 2], EwmaSeed::Zero);
        approx(&out, &[f64::NAN, 5.0]);
    }

    #[test]
    fn zero_seed_empty_input_is_empty() {
        assert!(ewma(&[], &[], EwmaSeed::Zero).is_empty());
    }
}
