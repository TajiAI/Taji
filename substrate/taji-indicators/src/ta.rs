//! `taji_ta`'s streaming primitives at the path the ports name, held here
//! to the batch kernels in `primitives::{window, ewma}`.

pub use taji_ta::{
    Alma, Atr, Change, Cog, Correlation, CrossOver, CrossUnder, Cum, Ewma, Extreme, ExtremeBars,
    Hist, Hma, Linreg, Ma, Mad, Mom, PercentileNearestRank, Percentrank, Roc, Seed, Session, Stdev,
    Sum, Swma, Tr, Variance, Vwma, Wma,
};

#[cfg(test)]
mod tests {
    use super::*;
    use crate::primitives::{self as p, EwmaSeed};
    use crate::stream::testkit::{SIZES, bars, close};
    use crate::stream::{Bar, Ema};

    fn col(bs: &[Bar], f: fn(&Bar) -> f64) -> Vec<f64> {
        bs.iter().map(f).collect()
    }

    /// `got` equals `want` bit for bit, na where na.
    fn exact(label: &str, got: &[f64], want: &[f64]) {
        assert_eq!(got.len(), want.len(), "{label}: length");
        for (i, (g, w)) in got.iter().zip(want).enumerate() {
            let same = (g.is_nan() && w.is_nan()) || g.to_bits() == w.to_bits();
            assert!(same, "{label} i={i}: got {g}, want {w}");
        }
    }

    /// `bs.close` through `s`, compared with `want` bit for bit.
    fn one(label: &str, bs: &[Bar], want: &[f64], mut next: impl FnMut(f64) -> f64) {
        let got: Vec<f64> = bs.iter().map(|b| next(b.close)).collect();
        exact(label, &got, want);
    }

    /// `got` equals `want` to `tol` relative, na where na.
    fn within(label: &str, tol: f64, got: &[f64], want: &[f64]) {
        assert_eq!(got.len(), want.len(), "{label}: length");
        for (i, (g, w)) in got.iter().zip(want).enumerate() {
            if w.is_nan() {
                assert!(g.is_nan(), "{label} i={i}: got {g}, want na");
            } else {
                assert!(
                    (g - w).abs() <= tol * w.abs().max(1.0),
                    "{label} i={i}: got {g}, want {w}"
                );
            }
        }
    }

    fn each(f: impl Fn(&[Bar], &[f64])) {
        for n in SIZES {
            let bs = bars(n);
            let c = col(&bs, |b| b.close);
            f(&bs, &c);
        }
    }

    #[test]
    fn crosses_are_compared_exactly() {
        let mut over = CrossOver::new();
        let mut under = CrossUnder::new();
        assert!(!over.next(2.0, 1.0), "no previous bar");
        assert!(!under.next(0.0, 1.0));
        let mut over = CrossOver::new();
        let mut under = CrossUnder::new();
        over.next(1.0, 1.0);
        under.next(1.0, 1.0);
        assert!(over.next(2.0, 1.0), "tie then rise");
        assert!(under.next(0.0, 1.0), "tie then fall");
        assert!(!over.next(3.0, 1.0), "already above");
        assert!(!under.next(-1.0, 1.0), "already below");
        let mut over = CrossOver::new();
        over.next(0.0, 1.0);
        assert!(!over.next(1.0, 1.0), "equal is not above");
        let mut under = CrossUnder::new();
        under.next(2.0, 1.0);
        assert!(!under.next(1.0, 1.0), "equal is not below");
    }

    #[test]
    fn a_na_cross_input_is_false_and_the_next_bar_compares_normally() {
        let mut over = CrossOver::new();
        over.next(0.0, 1.0);
        assert!(!over.next(f64::NAN, 1.0));
        assert!(!over.next(2.0, 1.0), "previous bar was na");
        assert!(!over.next(3.0, 1.0));
        over.next(0.0, 1.0);
        assert!(over.next(2.0, 1.0), "normal after the na bar");
        let mut under = CrossUnder::new();
        under.next(2.0, 1.0);
        assert!(!under.next(0.0, f64::NAN));
        assert!(!under.next(0.0, 1.0), "previous bar was na");
        under.next(2.0, 1.0);
        assert!(under.next(0.0, 1.0));
    }

    #[test]
    fn windowed_averages_equal_batch_bit_for_bit() {
        each(|bs, c| {
            // 3 and 7: √period is fractional and floor differs from round.
            for period in [1, 2, 3, 7, 9, 20, 50] {
                let mut s = Wma::new(period);
                one("wma", bs, &p::wma(c, period), |x| s.next(x));
                let mut s = Hma::new(period);
                one("hma", bs, &p::hma(c, period), |x| s.next(x));
                let mut s = Alma::new(period, 0.85, 6.0);
                one("alma", bs, &p::alma(c, period, 0.85, 6.0), |x| s.next(x));
            }
            let mut s = Swma::new();
            one("swma", bs, &p::swma(c), |x| s.next(x));
        });
    }

    #[test]
    fn extremes_equal_batch_bit_for_bit() {
        each(|bs, c| {
            for period in [1, 5, 14, 60] {
                let mut s = Extreme::highest(period);
                one("highest", bs, &p::highest(c, period), |x| s.next(x));
                let mut s = Extreme::lowest(period);
                one("lowest", bs, &p::lowest(c, period), |x| s.next(x));
                let mut s = ExtremeBars::highest(period);
                one("highestbars", bs, &p::highestbars(c, period), |x| s.next(x));
                let mut s = ExtremeBars::lowest(period);
                one("lowestbars", bs, &p::lowestbars(c, period), |x| s.next(x));
            }
        });
    }

    #[test]
    fn variance_and_stdev_equal_batch_bit_for_bit() {
        each(|bs, c| {
            for window in [1, 2, 20, 100] {
                let mut s = Variance::new(window);
                one("variance", bs, &p::variance(c, window), |x| s.next(x));
                let mut s = Stdev::new(window);
                one("stdev", bs, &p::stdev(c, window), |x| s.next(x));
            }
        });
    }

    #[test]
    fn lags_equal_batch_bit_for_bit() {
        each(|bs, c| {
            for length in [0, 1, 7, 30] {
                let mut s = Change::new(length);
                one("change", bs, &p::change(c, length), |x| s.next(x));
                let mut s = Mom::new(length);
                one("mom", bs, &p::mom(c, length), |x| s.next(x));
                let mut s = Roc::new(length);
                one("roc", bs, &p::roc(c, length), |x| s.next(x));
            }
        });
    }

    #[test]
    fn hist_is_the_value_n_bars_back() {
        let mut h = Hist::new(2);
        let got: Vec<f64> = [1.0, 2.0, 3.0, 4.0].iter().map(|&x| h.next(x)).collect();
        exact("hist", &got, &[f64::NAN, f64::NAN, 1.0, 2.0]);
    }

    #[test]
    fn window_sums_equal_batch_bit_for_bit() {
        each(|bs, c| {
            for window in [1, 3, 20, 55] {
                let mut s = Sum::new(window);
                one("sum", bs, &p::sum(c, window), |x| s.next(x));
                let mut s = Mad::new(window);
                one("mad", bs, &p::mad(c, window), |x| s.next(x));
                let mut s = Cog::new(window);
                one("cog", bs, &p::cog(c, window), |x| s.next(x));
                let mut s = Linreg::new(window, 0);
                one("linreg", bs, &p::linreg(c, window, 0), |x| s.next(x));
                let mut s = Linreg::new(window, 3);
                one("linreg off", bs, &p::linreg(c, window, 3), |x| s.next(x));
            }
            let mut s = Cum::new();
            one("cum", bs, &p::cum(c), |x| s.next(x));
        });
    }

    #[test]
    fn rank_correlation_and_percentile_equal_batch_bit_for_bit() {
        each(|bs, c| {
            let v = col(bs, |b| b.volume);
            for window in [1, 5, 20] {
                let mut s = Percentrank::new(window);
                one("percentrank", bs, &p::percentrank(c, window), |x| s.next(x));
                let mut s = Correlation::new(window);
                let got: Vec<f64> = c.iter().zip(&v).map(|(&a, &b)| s.next(a, b)).collect();
                exact("correlation", &got, &p::correlation(c, &v, window));
                for pct in [0.0, 25.0, 50.0, 99.0, 100.0] {
                    let mut s = PercentileNearestRank::new(window, pct);
                    let want = p::percentile_nearest_rank(c, window, pct);
                    one("percentile", bs, &want, |x| s.next(x));
                }
            }
        });
    }

    /// The na probe's pattern at length 3: holes at bars 1 and 4.
    #[test]
    fn na_holes_follow_the_na_rule() {
        const N: f64 = f64::NAN;
        let holes = [1.0, N, 4.0, 9.0, N, 3.0, 2.0];
        let over = |next: &mut dyn FnMut(f64) -> f64| -> Vec<f64> {
            holes.iter().map(|&x| next(x)).collect()
        };
        let mut s = Wma::new(3);
        close(
            "wma",
            &over(&mut |x| s.next(x)),
            &[N, N, N, 6.0, N, 6.0, 3.5],
        );
        let mut s = Extreme::highest(3);
        close(
            "highest",
            &over(&mut |x| s.next(x)),
            &[N, N, 4.0, 9.0, 9.0, 9.0, 9.0],
        );
        let mut s = Extreme::lowest(3);
        close(
            "lowest",
            &over(&mut |x| s.next(x)),
            &[N, N, 1.0, 1.0, 1.0, 3.0, 2.0],
        );
        let var = [N, N, N, 98.0 / 9.0, 98.0 / 9.0, 186.0 / 27.0, 258.0 / 27.0];
        // half Wma(1) = holes; full Wma(3) as above; floor(√3) = 1, so Wma(1) of 2·half − full.
        let mut s = Hma::new(3);
        close(
            "hma",
            &over(&mut |x| s.next(x)),
            &[N, N, N, 12.0, N, 0.0, 0.5],
        );
        let mut s = Variance::new(3);
        close("variance", &over(&mut |x| s.next(x)), &var);
        let mut s = Stdev::new(3);
        let sd: Vec<f64> = var.iter().map(|v| v.sqrt()).collect();
        close("stdev", &over(&mut |x| s.next(x)), &sd);
    }

    #[test]
    fn nan_gaps_are_positional_like_batch() {
        let bs = bars(1000);
        let mut c = col(&bs, |b| b.close);
        for i in (0..c.len()).filter(|i| i % 37 == 5 || i % 211 == 0) {
            c[i] = f64::NAN;
        }
        let w = 12;
        let mut s = Alma::new(w, 0.85, 6.0);
        one("alma", &gapped(&bs, &c), &p::alma(&c, w, 0.85, 6.0), |x| {
            s.next(x)
        });
        let mut s = Swma::new();
        one("swma", &gapped(&bs, &c), &p::swma(&c), |x| s.next(x));
        let mut s = ExtremeBars::highest(w);
        one(
            "highestbars",
            &gapped(&bs, &c),
            &p::highestbars(&c, w),
            |x| s.next(x),
        );
        let mut s = Change::new(w);
        one("change", &gapped(&bs, &c), &p::change(&c, w), |x| s.next(x));
        let mut s = Roc::new(w);
        one("roc", &gapped(&bs, &c), &p::roc(&c, w), |x| s.next(x));
        let mut s = Sum::new(w);
        one("sum", &gapped(&bs, &c), &p::sum(&c, w), |x| s.next(x));
        let mut s = Mad::new(w);
        one("mad", &gapped(&bs, &c), &p::mad(&c, w), |x| s.next(x));
        let mut s = Cog::new(w);
        one("cog", &gapped(&bs, &c), &p::cog(&c, w), |x| s.next(x));
        let mut s = Linreg::new(w, 0);
        one("linreg", &gapped(&bs, &c), &p::linreg(&c, w, 0), |x| {
            s.next(x)
        });
        let mut s = Percentrank::new(w);
        one(
            "percentrank",
            &gapped(&bs, &c),
            &p::percentrank(&c, w),
            |x| s.next(x),
        );
        let mut s = PercentileNearestRank::new(w, 70.0);
        let want = p::percentile_nearest_rank(&c, w, 70.0);
        one("percentile", &gapped(&bs, &c), &want, |x| s.next(x));
        let v = col(&bs, |b| b.volume);
        let mut s = Correlation::new(w);
        let got: Vec<f64> = c.iter().zip(&v).map(|(&a, &b)| s.next(a, b)).collect();
        exact("correlation", &got, &p::correlation(&c, &v, w));
    }

    /// `bs` with `c` as its closes, so `one` feeds the gapped series.
    fn gapped(bs: &[Bar], c: &[f64]) -> Vec<Bar> {
        bs.iter()
            .zip(c)
            .map(|(b, &close)| Bar { close, ..*b })
            .collect()
    }

    #[test]
    fn true_range_and_atr_equal_batch() {
        each(|bs, _| {
            let (h, l, c) = (
                col(bs, |b| b.high),
                col(bs, |b| b.low),
                col(bs, |b| b.close),
            );
            let mut bare = Tr::new(false);
            let got: Vec<f64> = bs
                .iter()
                .map(|b| bare.next(b.high, b.low, b.close))
                .collect();
            exact("tr", &got, &p::tr(&h, &l, &c));
            let mut na = Tr::new(true);
            let got: Vec<f64> = bs.iter().map(|b| na.next(b.high, b.low, b.close)).collect();
            exact("tr(true)", &got, &p::tr_handle_na(&h, &l, &c));
            for period in [1, 14, 50] {
                let mut atr = Atr::new(period);
                let got: Vec<f64> = bs
                    .iter()
                    .map(|b| atr.next(b.high, b.low, b.close))
                    .collect();
                exact("atr", &got, &p::atr(&h, &l, &c, period));
            }
        });
    }

    #[test]
    fn atr_and_the_batch_atr_equal_the_built_in_bit_for_bit() {
        let bs = crate::stream::synthetic_15m();
        let (h, l, c) = (
            col(&bs, |b| b.high),
            col(&bs, |b| b.low),
            col(&bs, |b| b.close),
        );
        let bars = crate::Bars {
            high: &h,
            low: &l,
            close: &c,
            ..crate::Bars::default()
        };
        let params = crate::atr::Params::default();
        let built_in = &crate::atr::compute(&bars, &c, &params)[0];
        let mut atr = Atr::new(params.period);
        let got: Vec<f64> = bs
            .iter()
            .map(|b| atr.next(b.high, b.low, b.close))
            .collect();
        exact("ta::Atr", &got, built_in);
        exact("atr", &p::atr(&h, &l, &c, params.period), built_in);
    }

    #[test]
    fn zero_seeded_ewma_equals_batch_bit_for_bit() {
        each(|_, c| {
            let alpha: Vec<f64> = (0..c.len()).map(|i| 0.05 + (i % 7) as f64 * 0.1).collect();
            let mut s = Ewma::new(Seed::Zero);
            let got: Vec<f64> = c.iter().zip(&alpha).map(|(&x, &a)| s.next(x, a)).collect();
            exact("ewma zero", &got, &p::ewma(c, &alpha, EwmaSeed::Zero));
        });
    }

    #[test]
    fn sma_seeded_ewma_equals_ema_and_batch() {
        each(|_, c| {
            for n in [1, 2, 9, 26] {
                let alpha = 2.0 / (n as f64 + 1.0);
                let mut s = Ewma::new(Seed::Sma(n));
                let mut ema = Ema::new(n);
                let got: Vec<f64> = c.iter().map(|&x| s.next(x, alpha)).collect();
                let want: Vec<f64> = c.iter().map(|&x| ema.next(x)).collect();
                close("ewma sma vs stream::Ema", &got, &want);
                let mut s = Ewma::new(Seed::Sma(n));
                let alpha = vec![1.0 / n as f64; c.len()];
                let got: Vec<f64> = c.iter().map(|&x| s.next(x, alpha[0])).collect();
                close("ewma sma vs batch rma", &got, &p::rma(c, n));
            }
        });
    }

    #[test]
    fn an_na_source_leaves_ewma_untouched() {
        for seed in [Seed::Zero, Seed::Sma(3)] {
            let mut clean = Ewma::new(seed);
            let mut gapped = Ewma::new(seed);
            for x in [1.0, 2.0, 4.0, 7.0, 3.0] {
                let want = clean.next(x, 0.4);
                assert!(gapped.next(f64::NAN, 0.4).is_nan());
                assert_eq!(gapped.next(x, 0.4).to_bits(), want.to_bits());
            }
        }
    }

    #[test]
    fn an_na_alpha_does_not_drop_seed_bars() {
        let src = [1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0];
        let alpha = [f64::NAN, f64::NAN, 0.5, 0.5, 0.5, 0.5, 0.5];
        let mut s = Ewma::new(Seed::Sma(2));
        let got: Vec<f64> = src
            .iter()
            .zip(&alpha)
            .map(|(&x, &a)| s.next(x, a))
            .collect();
        exact("seed", &got, &p::ewma(&src, &alpha, EwmaSeed::Sma(2)));
        assert_eq!(got[1], 1.5);
    }

    #[test]
    fn an_na_alpha_leaves_a_seeded_ewma_untouched() {
        for seed in [Seed::Zero, Seed::Sma(2)] {
            let mut clean = Ewma::new(seed);
            let mut gapped = Ewma::new(seed);
            for x in [1.0, 2.0, 4.0, 7.0, 3.0] {
                let want = clean.next(x, 0.4);
                assert_eq!(gapped.next(x, 0.4).to_bits(), want.to_bits());
            }
            let want = clean.next(5.0, 0.4);
            assert!(gapped.next(99.0, f64::NAN).is_nan());
            assert_eq!(gapped.next(5.0, 0.4).to_bits(), want.to_bits());
        }
    }

    /// The batch `sma` slides an uncompensated sum, which drifts from the
    /// compensated [`Sma`] by up to about 2e-11 relative over 25,000 bars (vwma, length 1); 1e-11 fails
    /// and 1e-10 is the smallest power of ten that passes.
    const RUNNING_SUM: f64 = 1e-10;

    #[test]
    fn vwma_and_ma_kinds_equal_batch() {
        each(|bs, c| {
            let v = col(bs, |b| b.volume);
            for length in [1, 5, 20] {
                let mut s = Vwma::new(length);
                let got: Vec<f64> = c.iter().zip(&v).map(|(&x, &w)| s.next(x, w)).collect();
                within("vwma", RUNNING_SUM, &got, &p::ma_of("vwma", c, &v, length));
                for kind in ["sma", "rma", "wma", "vwma"] {
                    let mut s = Ma::new(kind, length);
                    let got: Vec<f64> = c.iter().zip(&v).map(|(&x, &w)| s.next(x, w)).collect();
                    let tol = if kind == "wma" || kind == "rma" {
                        1e-12
                    } else {
                        RUNNING_SUM
                    };
                    within(kind, tol, &got, &p::ma_of(kind, c, &v, length));
                }
                let mut s = Ma::new("ema", length);
                let mut ema = Ema::new(length);
                let got: Vec<f64> = c.iter().map(|&x| s.next(x, 0.0)).collect();
                let want: Vec<f64> = c.iter().map(|&x| ema.next(x)).collect();
                exact("EMA", &got, &want);
            }
            let mut s = Ma::new("hma", 5);
            assert!(c.iter().all(|&x| s.next(x, 1.0).is_nan()));
        });
    }

    #[test]
    fn wma_is_bit_identical_through_ma() {
        let bs = bars(500);
        let c = col(&bs, |b| b.close);
        let mut s = Ma::new("wma", 9);
        let got: Vec<f64> = c.iter().map(|&x| s.next(x, 0.0)).collect();
        exact("WMA", &got, &p::ma_of("wma", &c, &[], 9));
    }

    #[test]
    fn length_zero_is_all_na() {
        assert!(Wma::new(0).next(1.0).is_nan());
        assert!(Vwma::new(0).next(1.0, 1.0).is_nan());
        assert!(Alma::new(0, 0.85, 6.0).next(1.0).is_nan());
        assert!(Alma::new(9, 0.85, 0.0).next(1.0).is_nan());
        assert!(Hma::new(0).next(1.0).is_nan());
        assert!(Extreme::highest(0).next(1.0).is_nan());
        assert!(ExtremeBars::lowest(0).next(1.0).is_nan());
        assert!(Variance::new(0).next(1.0).is_nan());
        assert!(Stdev::new(0).next(1.0).is_nan());
        assert!(Sum::new(0).next(1.0).is_nan());
        assert!(Mad::new(0).next(1.0).is_nan());
        assert!(Cog::new(0).next(1.0).is_nan());
        assert!(Linreg::new(0, 0).next(1.0).is_nan());
        assert!(Percentrank::new(0).next(1.0).is_nan());
        assert!(Correlation::new(0).next(1.0, 1.0).is_nan());
        assert!(PercentileNearestRank::new(0, 50.0).next(1.0).is_nan());
        assert!(Atr::new(0).next(2.0, 1.0, 1.5).is_nan());
        assert!(Ewma::new(Seed::Sma(0)).next(1.0, 0.5).is_nan());
        assert!(Ma::new("sma", 0).next(1.0, 1.0).is_nan());
    }

    #[test]
    fn a_session_is_a_same_date_run_and_a_gap_ends_it() {
        let mut s = Session::default();
        let bars = [
            (1.0, 0.0),
            (1.0, 1.0),
            (2.0, 0.0),
            (f64::NAN, 1.0),
            (2.0, f64::NAN),
            (2.0, 1.0),
            (3.0, -1.0),
        ];
        let got: Vec<_> = bars
            .iter()
            .map(|&(d, p)| (s.next(d, p), s.count, s.clean))
            .collect();
        assert_eq!(
            got,
            [
                (Some(true), 1, true),
                (Some(false), 1, true),
                (Some(true), 2, true),
                (None, 2, true),
                (Some(true), 3, false),
                (Some(false), 3, false),
                (Some(true), 4, false),
            ]
        );
    }
}
