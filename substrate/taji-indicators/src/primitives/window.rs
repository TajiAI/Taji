//! Windowed kernels: moving averages (sma/wma/swma/alma/hma), population
//! variance/stdev, true range, and rolling extrema (highest/lowest).
//! `sma` slides an accumulator; the rest re-scan each window.
//! `f64::NAN` for the first `window-1` warm-up bars.

use super::ewma::{EwmaSeed, ewma};

/// Mean of `src[i-window+1 ..= i]` by a running sum; NaN for `i < window-1`
/// and while a non-finite value is in the window. O(n).
#[must_use]
pub fn sma(src: &[f64], window: usize) -> Vec<f64> {
    let mut out = vec![f64::NAN; src.len()];
    if window == 0 {
        return out;
    }
    let (mut sum, mut run) = (0.0_f64, 0usize);
    for (i, &x) in src.iter().enumerate() {
        if !x.is_finite() {
            (sum, run) = (0.0, 0);
            continue;
        }
        sum += x;
        if run == window {
            sum -= src[i - window];
        } else {
            run += 1;
        }
        if run == window {
            out[i] = sum / window as f64;
        }
    }
    out
}

/// Population variance over `src[i-window+1 ..= i]` (divisor `window`), each
/// window computed whole by [`window_variance`]; NaN for `i < window-1` and
/// while a non-finite value is in the window. O(n·window).
#[must_use]
pub fn variance(src: &[f64], window: usize) -> Vec<f64> {
    let mut out = vec![f64::NAN; src.len()];
    if window == 0 {
        return out;
    }
    for (i, w) in src.windows(window).enumerate() {
        if w.iter().all(|x| x.is_finite()) {
            out[i + window - 1] = window_variance(w.iter().copied());
        }
    }
    out
}

/// `ta.stdev` before its square root: `Σx²/n − (Σx/n)²` from
/// compensated sums, floored at 0: exact where plain sums and a
/// deviation loop drift.
pub(crate) fn window_variance(values: impl Iterator<Item = f64>) -> f64 {
    let (mut n, mut sum, mut squares) = (0.0, Neumaier::default(), Neumaier::default());
    for x in values {
        n += 1.0;
        sum.add(x);
        squares.add(x * x);
    }
    let mean = sum.total() / n;
    (squares.total() / n - mean * mean).max(0.0)
}

/// Neumaier's compensated sum.
#[derive(Default)]
struct Neumaier {
    sum: f64,
    comp: f64,
}

impl Neumaier {
    fn add(&mut self, x: f64) {
        let t = self.sum + x;
        self.comp += if self.sum.abs() >= x.abs() {
            (self.sum - t) + x
        } else {
            (x - t) + self.sum
        };
        self.sum = t;
    }

    fn total(&self) -> f64 {
        self.sum + self.comp
    }
}

/// Population standard deviation = `variance().sqrt()`; NaN warm-up.
#[must_use]
pub fn stdev(src: &[f64], window: usize) -> Vec<f64> {
    variance(src, window).into_iter().map(f64::sqrt).collect()
}

/// Linearly-weighted moving average (`ta.wma`): over `src[i-period+1 ..= i]` the
/// newest sample `src[i]` carries weight `period`, the oldest weight `1`; the
/// denominator is the triangular number `period·(period+1)/2`. NaN for
/// `i < period-1`. O(n·period).
#[must_use]
pub fn wma(src: &[f64], period: usize) -> Vec<f64> {
    let n = src.len();
    let mut out = vec![f64::NAN; n];
    if period == 0 {
        return out;
    }
    let denom = (period * (period + 1) / 2) as f64;
    for i in (period - 1)..n {
        let mut acc = 0.0;
        for j in 0..period {
            // j=0 is the oldest sample (weight 1); j=period-1 is src[i] (weight period).
            // Arithmetic: i + 1 + j - period avoids usize underflow (i >= period-1, so
            // i + 1 >= period, so i + 1 + j - period >= j >= 0).
            acc += (j + 1) as f64 * src[i + 1 + j - period];
        }
        out[i] = acc / denom;
    }
    out
}

/// Arnaud-Legoux MA (`ta.alma`): a Gaussian-weighted window. `m = offset·
/// (window-1)` (offset multiplies window-1, NOT window; un-floored, `ta.alma`'s
/// default `floor = false`), `s = window/sigma`,
/// `w[k] = exp(-((k-m)²)/(2s²))`, normalized by `Σ w[k]`. NaN for `i < window-1`.
/// O(n·window).
#[must_use]
pub fn alma(src: &[f64], window: usize, offset: f64, sigma: f64) -> Vec<f64> {
    let n = src.len();
    let mut out = vec![f64::NAN; n];
    if window == 0 || window > n || sigma == 0.0 {
        return out;
    }
    // Un-floored peak offset (`ta.alma` default `floor = false`); a
    // fractional `m` shifts the Gaussian peak between bars; v4's `alma()`
    // floored by default.
    let m = offset * (window - 1) as f64;
    let s = window as f64 / sigma;
    let w: Vec<f64> = (0..window)
        .map(|k| (-((k as f64 - m).powi(2)) / (2.0 * s * s)).exp())
        .collect();
    let norm: f64 = w.iter().sum();
    for i in (window - 1)..n {
        let mut acc = 0.0;
        for k in 0..window {
            acc += w[k] * src[i - (window - 1) + k];
        }
        out[i] = acc / norm;
    }
    out
}

/// Hull MA: `wma(2·wma(src, period/2) − wma(src, period), floor(√period))`.
/// Composes the `wma` leaf — `half = period/2` (integer division), the final
/// length `sq = floor(√period)` (`math.floor`). NaN in `a` (warm-up of the inner
/// `wma`) makes `2·a[i] − b[i]` = NaN in `diff` without any explicit guard; the
/// outer `wma` then propagates those NaNs, widening the effective warm-up to
/// `(period - 1) + (sq - 1)` bars. O(n·period).
#[must_use]
pub fn hma(src: &[f64], period: usize) -> Vec<f64> {
    let n = src.len();
    if period == 0 {
        return vec![f64::NAN; n];
    }
    let half = period / 2;
    let sq = (period as f64).sqrt().floor() as usize;
    let a = wma(src, half);
    let b = wma(src, period);
    let diff: Vec<f64> = (0..n).map(|i| 2.0 * a[i] - b[i]).collect();
    wma(&diff, sq)
}

/// Symmetrically-weighted 4-tap MA (`ta.swma`): the fixed kernel `[1,2,2,1]/6`
/// over the last four samples. NaN for `i < 3`. Parameterless. O(n).
#[must_use]
pub fn swma(src: &[f64]) -> Vec<f64> {
    let n = src.len();
    let mut out = vec![f64::NAN; n];
    for i in 3..n {
        out[i] = (src[i - 3] + 2.0 * src[i - 2] + 2.0 * src[i - 1] + src[i]) / 6.0;
    }
    out
}

/// True range (`ta.tr`, bare = `ta.tr(false)`): `max(high-low, |high-close[-1]|,
/// |low-close[-1]|)`. **`NaN` at bar 0** — `ta.tr` is `na` with no prior
/// close (the Keltner warm-up depends on this — `useTrueRange` deliberately
/// wants the bare, na-at-bar-0 variant). `high`/`low`/`close` are per-bar
/// columns of equal length. O(n).
#[must_use]
pub fn tr(high: &[f64], low: &[f64], close: &[f64]) -> Vec<f64> {
    let n = high.len();
    debug_assert_eq!(low.len(), n, "tr: low column length");
    debug_assert_eq!(close.len(), n, "tr: close column length");
    let mut out = vec![f64::NAN; n];
    for i in 1..n {
        let hl = high[i] - low[i];
        let hc = (high[i] - close[i - 1]).abs();
        let lc = (low[i] - close[i - 1]).abs();
        out[i] = hl.max(hc).max(lc);
    }
    out
}

/// True range with `handle_na = true` semantics (`ta.tr(true)`):
/// identical to [`tr`] except bar 0 (no prior close) returns `high-low`
/// instead of `NaN`. `ta.atr` composes with this variant, not the bare
/// `ta.tr` (`handle_na`: "if true, and previous close is NaN then tr would be
/// calculated as current high-low"). A
/// consumer that composes an RMA over `tr()` (bare) instead of this variant
/// gets a materially different result, not just a shifted warm-up index: the
/// RMA's SMA seed either includes bar 0's `high-low` (this variant) or skips
/// it entirely (bare `tr`, whose `NaN` at bar 0 delays the seed window by one
/// bar) — and because RMA has unbounded memory, that seed difference decays
/// but never fully vanishes. `high`/`low`/`close` are per-bar columns of
/// equal length. O(n).
#[must_use]
pub fn tr_handle_na(high: &[f64], low: &[f64], close: &[f64]) -> Vec<f64> {
    let mut out = tr(high, low, close);
    if let (Some(&h0), Some(&l0), Some(first)) = (high.first(), low.first(), out.first_mut()) {
        *first = h0 - l0;
    }
    out
}

/// Rolling window maximum (`ta.highest`): max of `src[i-period+1 ..= i]`; `NaN`
/// for `i < period-1`. NaN inputs are ignored (`na` is skipped); an all-NaN or
/// empty window yields `NaN`. O(n·period).
#[must_use]
pub fn highest(src: &[f64], period: usize) -> Vec<f64> {
    let n = src.len();
    let mut out = vec![f64::NAN; n];
    if period == 0 {
        return out;
    }
    for i in (period - 1)..n {
        let m = src[i + 1 - period..=i]
            .iter()
            .copied()
            .filter(|v| v.is_finite())
            .fold(f64::NEG_INFINITY, f64::max);
        out[i] = if m == f64::NEG_INFINITY { f64::NAN } else { m };
    }
    out
}

/// Rolling window minimum (`ta.lowest`): min of `src[i-period+1 ..= i]`; `NaN`
/// for `i < period-1`. NaN inputs ignored; all-NaN/empty window → `NaN`. O(n·period).
#[must_use]
pub fn lowest(src: &[f64], period: usize) -> Vec<f64> {
    let n = src.len();
    let mut out = vec![f64::NAN; n];
    if period == 0 {
        return out;
    }
    for i in (period - 1)..n {
        let m = src[i + 1 - period..=i]
            .iter()
            .copied()
            .filter(|v| v.is_finite())
            .fold(f64::INFINITY, f64::min);
        out[i] = if m == f64::INFINITY { f64::NAN } else { m };
    }
    out
}

/// `ta.highestbars(src, length)` — offset (≤ 0, in bars) from the current
/// bar back to the highest value over the trailing `length`-bar window. `0.0` =
/// current bar is the max; `-k` = max is `k` bars back. Ties resolve to the
/// MOST RECENT occurrence (offset closest to 0). NaN until `length` bars exist;
/// NaN if any window value is NaN. `length == 0` → all-NaN.
#[must_use]
pub fn highestbars(src: &[f64], length: usize) -> Vec<f64> {
    let n = src.len();
    let mut out = vec![f64::NAN; n];
    if length == 0 {
        return out;
    }
    for i in (length - 1)..n {
        let window = &src[i + 1 - length..=i];
        if window.iter().any(|v| v.is_nan()) {
            continue;
        }
        let mut best = 0usize;
        for (r, &v) in window.iter().enumerate() {
            if v >= window[best] {
                best = r;
            }
        }
        out[i] = best as f64 - (length as f64 - 1.0);
    }
    out
}

/// `ta.lowestbars(src, length)` — offset (≤ 0, in bars) from the current
/// bar back to the lowest value over the trailing `length`-bar window. `0.0` =
/// current bar is the min; `-k` = min is `k` bars back. Ties resolve to the
/// MOST RECENT occurrence (offset closest to 0). NaN until `length` bars exist;
/// NaN if any window value is NaN. `length == 0` → all-NaN.
#[must_use]
pub fn lowestbars(src: &[f64], length: usize) -> Vec<f64> {
    let n = src.len();
    let mut out = vec![f64::NAN; n];
    if length == 0 {
        return out;
    }
    for i in (length - 1)..n {
        let window = &src[i + 1 - length..=i];
        if window.iter().any(|v| v.is_nan()) {
            continue;
        }
        let mut best = 0usize;
        for (r, &v) in window.iter().enumerate() {
            if v <= window[best] {
                best = r;
            }
        }
        out[i] = best as f64 - (length as f64 - 1.0);
    }
    out
}

/// Bar-over-bar difference (`ta.change`): `src[i] - src[i-length]`. `NaN` for
/// `i < length`. O(n).
#[must_use]
pub fn change(src: &[f64], length: usize) -> Vec<f64> {
    let n = src.len();
    let mut out = vec![f64::NAN; n];
    for i in length..n {
        out[i] = src[i] - src[i - length];
    }
    out
}

/// Momentum (`ta.mom`): `src[i] - src[i-length]` — identical arithmetic to
/// [`change`], kept as its own function for indicator call-site clarity.
/// `NaN` for `i < length`. O(n).
#[must_use]
pub fn mom(src: &[f64], length: usize) -> Vec<f64> {
    let n = src.len();
    let mut out = vec![f64::NAN; n];
    for i in length..n {
        out[i] = src[i] - src[i - length];
    }
    out
}

/// Rate of change (`ta.roc`): `100·(src[i] - src[i-length]) / src[i-length]`.
/// `NaN` for `i < length` OR when the base `src[i-length] == 0.0` (zero-base
/// guard — percent change is undefined against a zero base). O(n).
#[must_use]
pub fn roc(src: &[f64], length: usize) -> Vec<f64> {
    let n = src.len();
    let mut out = vec![f64::NAN; n];
    for i in length..n {
        let base = src[i - length];
        if base != 0.0 {
            out[i] = 100.0 * (src[i] - base) / base;
        }
    }
    out
}

/// Sign of a scalar (`math.sign`): `1.0` / `0.0` / `-1.0`; `NaN` input →
/// `NaN`. Scalar helper, not a windowed kernel.
#[must_use]
pub fn sign(x: f64) -> f64 {
    if x.is_nan() {
        f64::NAN
    } else if x > 0.0 {
        1.0
    } else if x < 0.0 {
        -1.0
    } else {
        0.0
    }
}

/// Mean absolute deviation about the trailing-window SMA (CCI's denominator
/// basis): for `i >= window-1`, `sma_i = mean(src[i-window+1 ..= i])`, then
/// `mean(|src[j] - sma_i|)` over that same window. `NaN` for `i < window-1`.
/// O(n·window).
#[must_use]
pub fn mad(src: &[f64], window: usize) -> Vec<f64> {
    let n = src.len();
    let mut out = vec![f64::NAN; n];
    if window == 0 {
        return out;
    }
    for i in (window - 1)..n {
        let w = &src[i + 1 - window..=i];
        let sma_i = w.iter().sum::<f64>() / window as f64;
        out[i] = w.iter().map(|&v| (v - sma_i).abs()).sum::<f64>() / window as f64;
    }
    out
}

/// Rolling window sum (`math.sum`): sum of `src[i-window+1 ..= i]`.
/// `NaN` for `i < window-1` OR when the window contains any `NaN` (plain-sum
/// propagates — matching `sma`/`wma`/`variance`, NOT `highest`/`lowest`'s
/// na-skip fold). O(n·window).
#[must_use]
pub fn sum(src: &[f64], window: usize) -> Vec<f64> {
    let n = src.len();
    let mut out = vec![f64::NAN; n];
    if window == 0 {
        return out;
    }
    for i in (window - 1)..n {
        out[i] = src[i + 1 - window..=i].iter().sum();
    }
    out
}

/// Wilder's ATR (`ta.atr`): `ewma(tr_handle_na(high,low,close), 1/period,
/// EwmaSeed::Sma(period))`. `ta.atr` composes with `ta.tr(true)`, NOT the bare
/// `ta.tr`. Because `tr_handle_na` is finite at bar 0, the `Sma(period)` seed
/// includes it — ATR's first-valid bar is `period-1`, not `period`.
/// `period == 0` -> all-NaN. O(n).
#[must_use]
pub fn atr(high: &[f64], low: &[f64], close: &[f64], period: usize) -> Vec<f64> {
    let true_range = tr_handle_na(high, low, close);
    let n = true_range.len();
    if period == 0 {
        return vec![f64::NAN; n];
    }
    let alpha = vec![1.0 / period as f64; n];
    ewma(&true_range, &alpha, EwmaSeed::Sma(period))
}

/// John Ehlers' "Center of Gravity" (`ta.cog`) — the weighted center of mass
/// of the trailing `window`-bar price series: weight `(k+1)` for `k` bars
/// back from the current bar (`k=0` = current bar, heaviest weight
/// `window`). `cog[i] = -Σ_{k=0}^{window-1} (k+1)·src[i-k] /
/// Σ_{k=0}^{window-1} src[i-k]`. Matches `ta.cog` exactly (verified against Ehlers' 2002 original
/// EasyLanguage — same
/// indexing, same weight, same sign, same denominator; no lead/offset is
/// applied to the output, unlike a secondary/unrelated (length+1)/2 lead
/// claim sometimes conflated with this indicator in retail literature).
/// Denominator-zero guard (`sum == 0.0` → `NaN`, the `x/0 -> na` rule,
/// same convention as `roc`/Fisher). `NaN` for `i < window-1`. O(n·window).
#[must_use]
pub fn cog(src: &[f64], window: usize) -> Vec<f64> {
    let n = src.len();
    let mut out = vec![f64::NAN; n];
    if window == 0 {
        return out;
    }
    for i in (window - 1)..n {
        let mut num = 0.0;
        let mut denom = 0.0;
        for k in 0..window {
            let price = src[i - k];
            num += (k + 1) as f64 * price;
            denom += price;
        }
        out[i] = if denom == 0.0 { f64::NAN } else { -num / denom };
    }
    out
}

/// Running total (`ta.cum`): a non-finite value adds nothing. O(n).
#[must_use]
pub fn cum(src: &[f64]) -> Vec<f64> {
    let mut total = 0.0;
    src.iter()
        .map(|&x| {
            if x.is_finite() {
                total += x;
            }
            total
        })
        .collect()
}

/// Least-squares line through `src[i-window+1 ..= i]` read `offset` bars back
/// from its newest point (`ta.linreg`): `intercept + slope·(window − 1 − offset)`,
/// `x` 0 at the oldest bar. NaN for `i < window-1`. O(n·window).
#[must_use]
pub fn linreg(src: &[f64], window: usize, offset: i64) -> Vec<f64> {
    let n = src.len();
    let mut out = vec![f64::NAN; n];
    if window == 0 {
        return out;
    }
    let w = window as f64;
    let mean_x = (w - 1.0) / 2.0;
    let var_x: f64 = (0..window).map(|k| (k as f64 - mean_x).powi(2)).sum();
    for i in (window - 1)..n {
        let ys = &src[i + 1 - window..=i];
        let mean_y = ys.iter().sum::<f64>() / w;
        let cov: f64 = ys
            .iter()
            .enumerate()
            .map(|(k, y)| (k as f64 - mean_x) * (y - mean_y))
            .sum();
        let slope = if var_x == 0.0 { 0.0 } else { cov / var_x };
        let intercept = mean_y - slope * mean_x;
        out[i] = intercept + slope * (w - 1.0 - offset as f64);
    }
    out
}

/// Percent of the `window` previous values at or below the current one
/// (`ta.percentrank`). NaN for `i < window` and on a non-finite current value;
/// a non-finite previous value is not at or below it. O(n·window).
#[must_use]
pub fn percentrank(src: &[f64], window: usize) -> Vec<f64> {
    let n = src.len();
    let mut out = vec![f64::NAN; n];
    if window == 0 {
        return out;
    }
    for i in window..n {
        if !src[i].is_finite() {
            continue;
        }
        let at_or_below = src[i - window..i].iter().filter(|&&v| v <= src[i]).count();
        out[i] = 100.0 * at_or_below as f64 / window as f64;
    }
    out
}

/// Pearson correlation of `a` and `b` over the trailing `window` (`ta.correlation`);
/// NaN for `i < window-1`, on a flat window, and while a non-finite value is in it.
/// O(n·window).
#[must_use]
pub fn correlation(a: &[f64], b: &[f64], window: usize) -> Vec<f64> {
    let n = a.len();
    let mut out = vec![f64::NAN; n];
    if window == 0 {
        return out;
    }
    let w = window as f64;
    for i in (window - 1)..n {
        let (xs, ys) = (&a[i + 1 - window..=i], &b[i + 1 - window..=i]);
        let mx = xs.iter().sum::<f64>() / w;
        let my = ys.iter().sum::<f64>() / w;
        let (mut sxy, mut sxx, mut syy) = (0.0, 0.0, 0.0);
        for (x, y) in xs.iter().zip(ys) {
            sxy += (x - mx) * (y - my);
            sxx += (x - mx).powi(2);
            syy += (y - my).powi(2);
        }
        let den = (sxx * syy).sqrt();
        if den > 0.0 {
            out[i] = sxy / den;
        }
    }
    out
}

/// The nearest-rank `pct` percentile of `src[i-window+1 ..= i]`
/// (`ta.percentile_nearest_rank`), non-finite values left out; NaN for
/// `i < window-1` and on a window with none finite. O(n·window·log window).
#[must_use]
pub fn percentile_nearest_rank(src: &[f64], window: usize, pct: f64) -> Vec<f64> {
    let n = src.len();
    let mut out = vec![f64::NAN; n];
    if window == 0 {
        return out;
    }
    for i in (window - 1)..n {
        let mut xs: Vec<f64> = src[i + 1 - window..=i]
            .iter()
            .copied()
            .filter(|v| v.is_finite())
            .collect();
        if xs.is_empty() {
            continue;
        }
        xs.sort_by(f64::total_cmp);
        let rank = ((pct / 100.0) * xs.len() as f64).ceil().max(1.0) as usize;
        out[i] = xs[rank.min(xs.len()) - 1];
    }
    out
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
    fn sma_window_three() {
        // out[0]=NaN, out[1]=NaN, out[2]=mean(1,2,3)=2, out[3]=3, out[4]=4.
        let out = sma(&[1.0, 2.0, 3.0, 4.0, 5.0], 3);
        approx(&out, &[f64::NAN, f64::NAN, 2.0, 3.0, 4.0]);
    }

    #[test]
    fn variance_population_divisor_is_window() {
        // window=3 over [2,4,6]: mean=4; var=((−2)²+0²+2²)/3 = 8/3.
        let out = variance(&[2.0, 4.0, 6.0], 3);
        approx(&out, &[f64::NAN, f64::NAN, 8.0 / 3.0]);
    }

    #[test]
    fn stdev_is_sqrt_variance() {
        let out = stdev(&[2.0, 4.0, 6.0], 3);
        approx(&out, &[f64::NAN, f64::NAN, (8.0_f64 / 3.0).sqrt()]);
    }

    #[test]
    fn window_longer_than_series_all_nan() {
        approx(&sma(&[1.0, 2.0], 5), &[f64::NAN, f64::NAN]);
    }

    #[test]
    fn wma_weights_newest_heaviest() {
        // period=3 over [1,2,3,4]: weights (1,2,3)/6.
        // i=2: (1·1 + 2·2 + 3·3)/6 = 14/6; i=3: (1·2 + 2·3 + 3·4)/6 = 20/6.
        let out = wma(&[1.0, 2.0, 3.0, 4.0], 3);
        approx(&out, &[f64::NAN, f64::NAN, 14.0 / 6.0, 20.0 / 6.0]);
    }

    #[test]
    fn wma_window_longer_than_series_all_nan() {
        approx(&wma(&[1.0, 2.0], 5), &[f64::NAN, f64::NAN]);
    }

    #[test]
    fn swma_fixed_four_tap() {
        // i<3 → NaN; i=3: (1 + 2·2 + 2·3 + 4)/6 = 15/6; i=4: (2 + 2·3 + 2·4 + 5)/6 = 21/6.
        let out = swma(&[1.0, 2.0, 3.0, 4.0, 5.0]);
        approx(
            &out,
            &[f64::NAN, f64::NAN, f64::NAN, 15.0 / 6.0, 21.0 / 6.0],
        );
    }

    #[test]
    fn hma_composes_wma() {
        // period=4: half=2, sq=floor(√4)=2. diff = 2·wma(src,2) − wma(src,4),
        // then wma(diff,2). Cross-check against a hand-rolled composition.
        let src = [1.0, 2.0, 3.0, 4.0, 5.0, 6.0];
        let a = wma(&src, 2);
        let b = wma(&src, 4);
        let diff: Vec<f64> = (0..src.len()).map(|i| 2.0 * a[i] - b[i]).collect();
        let expected = wma(&diff, 2);
        approx(&hma(&src, 4), &expected);
    }

    #[test]
    fn alma_warmup_then_gaussian_weighted() {
        // window=3, offset=0.85, sigma=6.0. m = 0.85·2 = 1.7 (un-floored,
        // default floor=false); s = 3/6 = 0.5. w[k] = exp(-((k-1.7)²)/(2·0.25)) =
        // exp(-((k-1.7)²)/0.5) for k=0,1,2 (k=0→oldest bar, k=2→current).
        let out = alma(&[1.0, 2.0, 3.0, 4.0], 3, 0.85, 6.0);
        assert!(out[0].is_nan() && out[1].is_nan(), "i<window-1 NaN");
        let m = 1.7_f64;
        let w = |k: f64| (-((k - m).powi(2)) / 0.5).exp();
        let (w0, w1, w2) = (w(0.0), w(1.0), w(2.0));
        let norm = w0 + w1 + w2;
        // i=2 over [1,2,3]: (w0·1 + w1·2 + w2·3)/norm.
        let want2 = (w0 * 1.0 + w1 * 2.0 + w2 * 3.0) / norm;
        assert!(
            (out[2] - want2).abs() < 1e-12,
            "i=2 got {} want {want2}",
            out[2]
        );
        // i=3 over [2,3,4]: (w0·2 + w1·3 + w2·4)/norm.
        let want3 = (w0 * 2.0 + w1 * 3.0 + w2 * 4.0) / norm;
        assert!(
            (out[3] - want3).abs() < 1e-12,
            "i=3 got {} want {want3}",
            out[3]
        );
    }

    #[test]
    fn tr_is_nan_at_bar_zero_then_max_of_three() {
        let high = [10.0, 12.0, 11.0];
        let low = [9.0, 8.0, 10.0];
        let close = [9.5, 11.0, 10.5];
        // i=1: max(12-8=4, |12-9.5|=2.5, |8-9.5|=1.5)=4. i=2: max(11-10=1, |11-11|=0, |10-11|=1)=1.
        let out = tr(&high, &low, &close);
        approx(&out, &[f64::NAN, 4.0, 1.0]);
    }

    #[test]
    fn highest_lowest_rolling_window() {
        let src = [3.0, 1.0, 4.0, 1.0, 5.0];
        approx(&highest(&src, 2), &[f64::NAN, 3.0, 4.0, 4.0, 5.0]);
        approx(&lowest(&src, 2), &[f64::NAN, 1.0, 1.0, 1.0, 1.0]);
    }

    #[test]
    fn highest_window_longer_than_series_all_nan() {
        approx(&highest(&[1.0, 2.0], 5), &[f64::NAN, f64::NAN]);
    }

    #[test]
    fn highest_lowest_ignore_nan_in_window() {
        // A NaN in the window is ignored; an all-NaN window yields NaN.
        approx(&highest(&[1.0, f64::NAN], 2), &[f64::NAN, 1.0]);
        approx(&lowest(&[1.0, f64::NAN], 2), &[f64::NAN, 1.0]);
        approx(&highest(&[f64::NAN, f64::NAN], 2), &[f64::NAN, f64::NAN]);
        approx(&lowest(&[f64::NAN, f64::NAN], 2), &[f64::NAN, f64::NAN]);
    }

    #[test]
    fn lowest_window_longer_than_series_all_nan() {
        approx(&lowest(&[1.0, 2.0], 5), &[f64::NAN, f64::NAN]);
    }

    #[test]
    fn highest_lowest_period_zero_all_nan() {
        approx(
            &highest(&[1.0, 2.0, 3.0], 0),
            &[f64::NAN, f64::NAN, f64::NAN],
        );
        approx(
            &lowest(&[1.0, 2.0, 3.0], 0),
            &[f64::NAN, f64::NAN, f64::NAN],
        );
    }

    #[test]
    fn change_is_bar_over_bar_difference() {
        approx(
            &change(&[1.0, 3.0, 2.0, 6.0], 1),
            &[f64::NAN, 2.0, -1.0, 4.0],
        );
    }

    #[test]
    fn mom_matches_n_back_difference() {
        approx(
            &mom(&[1.0, 3.0, 2.0, 6.0], 2),
            &[f64::NAN, f64::NAN, 1.0, 3.0],
        );
    }

    #[test]
    fn roc_is_percent_change_and_guards_zero_base() {
        approx(
            &roc(&[2.0, 4.0, 0.0, 5.0], 1),
            &[f64::NAN, 100.0, -100.0, f64::NAN],
        );
    }

    #[test]
    fn sign_is_minus_one_zero_one() {
        assert_eq!(sign(-3.0), -1.0);
        assert_eq!(sign(0.0), 0.0);
        assert_eq!(sign(2.5), 1.0);
        assert!(sign(f64::NAN).is_nan());
    }

    #[test]
    fn mad_is_mean_abs_deviation_about_sma() {
        approx(&mad(&[1.0, 3.0], 2), &[f64::NAN, 1.0]);
    }

    #[test]
    fn highestbars_offset_to_most_recent_max() {
        // length=3: i=2 window=[1,3,2] max at r=1 -> offset 1-2=-1;
        // i=3 window=[3,2,5] max at r=2 -> offset 0; i=4 window=[2,5,4]
        // max at r=1 -> offset -1.
        approx(
            &highestbars(&[1.0, 3.0, 2.0, 5.0, 4.0], 3),
            &[f64::NAN, f64::NAN, -1.0, 0.0, -1.0],
        );
    }

    #[test]
    fn lowestbars_offset_to_most_recent_min() {
        approx(
            &lowestbars(&[5.0, 3.0, 4.0, 1.0, 2.0], 3),
            &[f64::NAN, f64::NAN, -1.0, 0.0, -1.0],
        );
    }

    #[test]
    fn highestbars_lowestbars_tie_resolves_most_recent() {
        // All-equal window: the most recent occurrence (offset 0) wins the tie.
        let hb = highestbars(&[5.0, 5.0, 5.0], 3);
        let lb = lowestbars(&[5.0, 5.0, 5.0], 3);
        assert_eq!(hb[2], 0.0, "highestbars tie resolves to most recent");
        assert_eq!(lb[2], 0.0, "lowestbars tie resolves to most recent");
    }

    #[test]
    fn highestbars_nan_in_window_propagates_nan() {
        let out = highestbars(&[f64::NAN, 2.0, 3.0], 2);
        assert!(out[1].is_nan(), "NaN in window -> NaN result");
    }

    #[test]
    fn highestbars_length_zero_all_nan() {
        approx(&highestbars(&[1.0, 2.0], 0), &[f64::NAN, f64::NAN]);
    }

    #[test]
    fn sum_window_three() {
        // out[2] = 1+2+3 = 6; out[3] = 2+3+4 = 9.
        let out = sum(&[1.0, 2.0, 3.0, 4.0], 3);
        approx(&out, &[f64::NAN, f64::NAN, 6.0, 9.0]);
    }

    #[test]
    fn sum_propagates_nan_across_whole_window() {
        // A NaN anywhere in the window poisons the whole window's sum (unlike highest/lowest).
        let out = sum(&[1.0, f64::NAN, 3.0], 2);
        assert!(out[1].is_nan(), "window [1,NaN] -> NaN");
        assert!(out[2].is_nan(), "window [NaN,3] -> NaN");
    }

    #[test]
    fn sum_window_zero_all_nan() {
        approx(&sum(&[1.0, 2.0], 0), &[f64::NAN, f64::NAN]);
    }

    #[test]
    fn atr_first_valid_at_period_minus_one_not_period() {
        // tr_handle_na[0] is finite (high[0]-low[0],
        // ta.tr(true) semantics), so the Sma(period) seed lands at index
        // period-1, NOT period (as the bare ta.tr would give).
        let high = [10.0, 12.0, 11.0, 13.0, 14.0];
        let low = [9.0, 8.0, 10.0, 11.0, 12.0];
        let close = [9.5, 11.0, 10.5, 12.0, 13.0];
        let out = atr(&high, &low, &close, 2);
        assert!(out[0].is_nan(), "warm-up before bar period-1=1");
        assert!(out[1].is_finite(), "first-valid at bar `period-1`=1");
    }

    #[test]
    fn atr_bar_zero_seed_uses_high_minus_low_not_nan() {
        // Hand-derived: tr_handle_na = [h0-l0, max(...), ...] = [1.0, 3.5] for
        // this fixture (tr[1] = max(12-8, |12-9.5|, |8-9.5|) = max(4,2.5,1.5)=4.0).
        // Sma(2) seed at index 1 = mean(1.0, 4.0) = 2.5.
        let high = [10.0, 12.0];
        let low = [9.0, 8.0];
        let close = [9.5, 11.0];
        let out = atr(&high, &low, &close, 2);
        assert!((out[1] - 2.5).abs() < 1e-12, "seed got {}", out[1]);
    }

    #[test]
    fn atr_period_zero_all_nan() {
        let high = [10.0, 12.0];
        let low = [9.0, 8.0];
        let close = [9.5, 11.0];
        approx(&atr(&high, &low, &close, 0), &[f64::NAN, f64::NAN]);
    }

    #[test]
    fn cog_matches_hand_derived_weighted_center() {
        // window=3 over [1,2,3]: k=0 price=src[2]=3 weight1; k=1 price=src[1]=2
        // weight2; k=2 price=src[0]=1 weight3. num=3+4+3=10. denom=3+2+1=6.
        // cog = -10/6.
        let out = cog(&[1.0, 2.0, 3.0], 3);
        assert!(out[0].is_nan() && out[1].is_nan(), "i<window-1 NaN");
        assert!((out[2] - (-10.0 / 6.0)).abs() < 1e-12, "got {}", out[2]);
    }

    #[test]
    fn cog_denominator_zero_is_nan() {
        // A window summing to exactly zero (e.g. [1.0, -1.0]) hits the x/0->na rule.
        let out = cog(&[1.0, -1.0], 2);
        assert!(
            out[1].is_nan(),
            "zero-sum window -> NaN, not a panic or Inf"
        );
    }

    #[test]
    fn cog_window_zero_all_nan() {
        approx(&cog(&[1.0, 2.0], 0), &[f64::NAN, f64::NAN]);
    }

    #[test]
    fn cog_window_longer_than_series_all_nan() {
        approx(&cog(&[1.0, 2.0], 5), &[f64::NAN, f64::NAN]);
    }
}
