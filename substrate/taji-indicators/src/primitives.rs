//! Pure-`f64` indicator math primitives. `f64::NAN` is the universal warm-up
//! sentinel (≙ `na`).

pub mod civil;
mod ewma;
mod window;

pub use ewma::{EwmaSeed, ema, ewma, rma};
pub(crate) use window::window_variance;
pub use window::{
    alma, atr, change, cog, correlation, cum, highest, highestbars, hma, linreg, lowest,
    lowestbars, mad, mom, percentile_nearest_rank, percentrank, roc, sign, sma, stdev, sum, swma,
    tr, tr_handle_na, variance, wma,
};

/// The moving-average picker: `"sma"`, `"ema"`, `"rma"`, `"wma"` or
/// `"vwma"` (weighted by `volume`) of `src` over `length`; any other word, all NaN.
#[must_use]
pub fn ma_of(kind: &str, src: &[f64], volume: &[f64], length: usize) -> Vec<f64> {
    match kind {
        "sma" => sma(src, length),
        "ema" => ema(src, length),
        "rma" => rma(src, length),
        "wma" => wma(src, length),
        "vwma" => {
            let pv: Vec<f64> = src.iter().zip(volume).map(|(s, v)| s * v).collect();
            let (num, den) = (sma(&pv, length), sma(volume, length));
            num.iter().zip(&den).map(|(n, d)| n / d).collect()
        }
        _ => vec![f64::NAN; src.len()],
    }
}

/// Median of positive consecutive-`time` deltas: an intraday-only guard's bar
/// period. `times.len() < 2` returns `0`, no evidence to block on.
#[must_use]
pub fn median_bar_spacing_secs(times: &[i64]) -> i64 {
    let mut deltas: Vec<i64> = times
        .windows(2)
        .map(|w| w[1] - w[0])
        .filter(|&d| d > 0)
        .collect();
    if deltas.is_empty() {
        return 0;
    }
    deltas.sort_unstable();
    deltas[deltas.len() / 2]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn median_bar_spacing_of_regular_60s_bars_is_60() {
        let times: Vec<i64> = (0..10).map(|i| 1_700_000_000 + i * 60).collect();
        assert_eq!(median_bar_spacing_secs(&times), 60);
    }

    #[test]
    fn median_bar_spacing_fewer_than_two_times_is_zero() {
        assert_eq!(median_bar_spacing_secs(&[]), 0);
        assert_eq!(median_bar_spacing_secs(&[1_700_000_000]), 0);
    }
}
