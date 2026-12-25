//! The chart drawings' computed values and the brick box, one implementation
//! for the window, the agent and every plugin. Clean room from public
//! documentation (regression trend, anchored VWAP, volume profile, Renko). Bars with a
//! non-finite field are skipped.

use serde::Serialize;

use crate::primitives::{atr, tr_handle_na};

/// The Linear Regression Channel default: bands this many deviations off the base.
pub const REGRESSION_DEVIATION: f64 = 2.0;
pub const PROFILE_ROWS: usize = 24;
/// Share of the profile's volume the value area holds.
pub const VALUE_AREA: f64 = 0.70;
pub const BOX_ATR: usize = 14;

/// The least-squares line through the closes and its bands; each line is its price at the first and the last close.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Regression {
    pub base: [f64; 2],
    pub upper: [f64; 2],
    pub lower: [f64; 2],
    pub pearson_r: f64,
}

/// Standard deviation of the residuals, divisor n−1 as the channel's own (`periods = length − 1`).
#[must_use]
pub fn regression_sd(residuals: &[f64]) -> f64 {
    let squares: f64 = residuals.iter().map(|r| r * r).sum();
    (squares / residuals.len().saturating_sub(1).max(1) as f64).sqrt()
}

/// Least squares of `close` on x = 0..n−1, bands `deviation` × [`regression_sd`] off it; `None` under 2 closes.
/// Pearson's r is 0.0 when either variance is 0.
#[must_use]
pub fn regression(close: &[f64], deviation: f64) -> Option<Regression> {
    let ys: Vec<f64> = close.iter().copied().filter(|c| c.is_finite()).collect();
    let n = ys.len();
    if n < 2 {
        return None;
    }
    let nf = n as f64;
    let mean_x = (nf - 1.0) / 2.0;
    let mean_y = ys.iter().sum::<f64>() / nf;
    let (mut sxx, mut sxy, mut syy) = (0.0, 0.0, 0.0);
    for (i, y) in ys.iter().enumerate() {
        let (dx, dy) = (i as f64 - mean_x, y - mean_y);
        sxx += dx * dx;
        sxy += dx * dy;
        syy += dy * dy;
    }
    let slope = sxy / sxx;
    let at = |i: f64| mean_y + slope * (i - mean_x);
    let residuals: Vec<f64> = ys
        .iter()
        .enumerate()
        .map(|(i, y)| y - at(i as f64))
        .collect();
    let spread = deviation * regression_sd(&residuals);
    let line = |d: f64| [at(0.0) + d, at(nf - 1.0) + d];
    // A flat series' variance is rounding noise, not a variance.
    let flat = syy <= 1e-18 * (1.0 + mean_y * mean_y) * nf;
    Some(Regression {
        base: line(0.0),
        upper: line(spread),
        lower: line(-spread),
        pearson_r: if flat { 0.0 } else { sxy / (sxx * syy).sqrt() },
    })
}

/// Σ(hlc3·v)/Σv from the first bar on, per bar; `None` until volume has traded.
#[must_use]
pub fn anchored_vwap(high: &[f64], low: &[f64], close: &[f64], volume: &[f64]) -> Vec<Option<f64>> {
    let (mut pv, mut v) = (0.0, 0.0);
    (0..high.len().min(low.len()).min(close.len()).min(volume.len()))
        .map(|i| {
            let (h, l, c, vol) = (high[i], low[i], close[i], volume[i]);
            if [h, l, c, vol].iter().all(|x| x.is_finite()) {
                pv += (h + l + c) / 3.0 * vol;
                v += vol;
            }
            (v > 0.0).then_some(pv / v)
        })
        .collect()
}

/// Row `k` spans `[low + k·row_height, low + (k+1)·row_height]`; `poc` and `value_area` (inclusive) are rows.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Profile {
    pub low: f64,
    pub row_height: f64,
    pub up: Vec<f64>,
    pub down: Vec<f64>,
    pub poc: usize,
    pub poc_price: f64,
    pub value_area: [usize; 2],
    pub val: f64,
    pub vah: f64,
}

/// `SPLIT_OVERLAP`: a bar's volume spread over the rows its high–low covers in proportion to overlap, a flat bar
/// into its row. No vendor publishes how one bar's volume spreads across rows.
fn split_overlap(
    into: &mut [f64],
    low: f64,
    row_height: f64,
    bar_low: f64,
    bar_high: f64,
    volume: f64,
) {
    let last = into.len() - 1;
    let row_of = |price: f64| (((price - low) / row_height).floor().max(0.0) as usize).min(last);
    if bar_high <= bar_low {
        into[row_of(bar_low)] += volume;
        return;
    }
    for (k, slot) in into
        .iter_mut()
        .enumerate()
        .take(row_of(bar_high) + 1)
        .skip(row_of(bar_low))
    {
        let overlap = bar_high.min(low + (k + 1) as f64 * row_height)
            - bar_low.max(low + k as f64 * row_height);
        if overlap > 0.0 {
            *slot += volume * overlap / (bar_high - bar_low);
        }
    }
}

/// The volume by price of the bars, up volume where close ≥ open. With a `tick`, the Number-of-rows
/// layout: rows of `max(1, ceil(range/rows/tick))` ticks, as many as cover the range (never more than `rows`); else `rows` equal rows.
/// `None` with no bars or no volume.
#[must_use]
#[allow(clippy::too_many_arguments)]
pub fn volume_profile(
    open: &[f64],
    high: &[f64],
    low: &[f64],
    close: &[f64],
    volume: &[f64],
    rows: usize,
    tick: Option<f64>,
    area: f64,
) -> Option<Profile> {
    let n = open
        .len()
        .min(high.len())
        .min(low.len())
        .min(close.len())
        .min(volume.len());
    let bars: Vec<usize> = (0..n)
        .filter(|&i| {
            [open[i], high[i], low[i], close[i], volume[i]]
                .iter()
                .all(|x| x.is_finite())
        })
        .collect();
    let lo = bars.iter().map(|&i| low[i]).fold(f64::INFINITY, f64::min);
    let hi = bars
        .iter()
        .map(|&i| high[i])
        .fold(f64::NEG_INFINITY, f64::max);
    if bars.is_empty() || rows == 0 {
        return None;
    }
    let range = hi - lo;
    let (row_height, count) = match tick.filter(|t| *t > 0.0) {
        _ if range <= 0.0 => (tick.filter(|t| *t > 0.0).unwrap_or(1.0), 1),
        Some(t) => {
            // In whole ticks, so no float noise ceils an exact multiple up a tick; rounded up, since a
            // row rounded down would need a row past `rows` to cover the range.
            let ticks = ((range / t).round() as usize).max(1);
            let per = ticks.div_ceil(rows).max(1);
            (per as f64 * t, ticks.div_ceil(per))
        }
        None => (range / rows as f64, rows),
    };
    let (mut up, mut down) = (vec![0.0; count], vec![0.0; count]);
    for &i in &bars {
        let into = if close[i] >= open[i] {
            &mut up
        } else {
            &mut down
        };
        split_overlap(into, lo, row_height, low[i], high[i], volume[i]);
    }
    let rows: Vec<f64> = up.iter().zip(&down).map(|(u, d)| u + d).collect();
    let (poc, [a, b]) = value_area(&rows, area)?;
    Some(Profile {
        low: lo,
        row_height,
        up,
        down,
        poc,
        poc_price: lo + (poc as f64 + 0.5) * row_height,
        value_area: [a, b],
        val: lo + a as f64 * row_height,
        vah: lo + (b + 1) as f64 * row_height,
    })
}

/// The busiest row (the lowest on a tie) and the value area's first and last rows: from the busiest, add the
/// larger neighbour (equal: the one nearer the busiest, then above) while the area holds at most `area` of the
/// volume; the first that would exceed it ends the area. `None` with no volume.
#[must_use]
pub fn value_area(rows: &[f64], area: f64) -> Option<(usize, [usize; 2])> {
    let total: f64 = rows.iter().sum();
    if rows.is_empty() || total <= 0.0 {
        return None;
    }
    let count = rows.len();
    let at = |k: isize| {
        if k >= 0 && (k as usize) < count {
            rows[k as usize]
        } else {
            -1.0
        }
    };
    let mut poc = 0;
    for k in 1..count {
        if rows[k] > rows[poc] {
            poc = k;
        }
    }
    let target = area * total;
    let (mut a, mut b, mut held) = (poc, poc, rows[poc]);
    while a > 0 || b < count - 1 {
        let (above, below) = (at(b as isize + 1), at(a as isize - 1));
        let up = above > below || (above == below && b + 1 - poc <= poc - a.saturating_sub(1));
        let next = if up { above } else { below };
        if held + next > target {
            break;
        }
        held += next;
        if up {
            b += 1;
        } else {
            a -= 1;
        }
    }
    Some((poc, [a, b]))
}

/// A box on the tick, never below one tick; with no tick, at 2 significant figures.
#[must_use]
pub fn snap_box(b: f64, tick: Option<f64>) -> f64 {
    match tick.filter(|t| *t > 0.0) {
        None => format!("{b:.1e}").parse().unwrap_or(b),
        Some(t) => {
            let places = t.to_string().split_once('.').map_or(0, |(_, d)| d.len());
            let snapped = (b / t).round().max(1.0) * t;
            format!("{snapped:.places$}").parse().unwrap_or(snapped)
        }
    }
}

/// A computed box (ATR, Percentage LTP) rounded to a multiple of half its decade (6.6 → 6.5,
/// 0.43 → 0.45, 2,380 → 2,500; 1% of 778 → 8), then to the tick.
#[must_use]
pub fn round_box(b: f64, tick: Option<f64>) -> f64 {
    let half = libm::pow(10.0, libm::log10(b).floor()) / 2.0;
    let stepped = (b / half).round().max(1.0) * half;
    snap_box(format!("{stepped:.11e}").parse().unwrap_or(stepped), tick)
}

/// Wilder's ATR(14) over the bars, last value, as [`round_box`]; 0 with no bars. Under 14 bars the seed is the mean
/// of the true ranges there are.
#[must_use]
pub fn atr_box(high: &[f64], low: &[f64], close: &[f64], tick: Option<f64>) -> f64 {
    let keep: Vec<usize> = (0..high.len().min(low.len()).min(close.len()))
        .filter(|&i| [high[i], low[i], close[i]].iter().all(|x| x.is_finite()))
        .collect();
    let pick = |s: &[f64]| keep.iter().map(|&i| s[i]).collect::<Vec<f64>>();
    let (h, l, c) = (pick(high), pick(low), pick(close));
    if c.is_empty() {
        return 0.0;
    }
    let last = atr(&h, &l, &c, BOX_ATR)
        .last()
        .copied()
        .filter(|v| v.is_finite())
        .unwrap_or_else(|| {
            let tr = tr_handle_na(&h, &l, &c);
            tr.iter().sum::<f64>() / tr.len() as f64
        });
    if last > 0.0 {
        round_box(last, tick)
    } else {
        snap_box(tick.unwrap_or(c[0] / 100.0), tick)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close_to(a: f64, b: f64) {
        assert!((a - b).abs() < 1e-9, "{a} != {b}");
    }

    #[test]
    fn a_regression_fits_the_closes_with_bands_off_the_n_minus_one_sd() {
        // Residuals -0.3, 0.9, -0.9, 0.3: the channel divides by n−1, so sd = √0.6 (the window's √0.45 was n).
        let r = regression(&[1.0, 3.0, 2.0, 4.0], REGRESSION_DEVIATION).unwrap();
        let sd = 0.6f64.sqrt();
        for (got, want) in r.base.iter().zip([1.3, 3.7]) {
            close_to(*got, want);
        }
        close_to(r.upper[0], 1.3 + 2.0 * sd);
        close_to(r.upper[1], 3.7 + 2.0 * sd);
        close_to(r.lower[0], 1.3 - 2.0 * sd);
        close_to(r.pearson_r, 0.8);
        assert!(regression(&[1.0], 2.0).is_none() && regression(&[], 2.0).is_none());
    }

    #[test]
    fn a_flat_regression_has_r_zero() {
        // `pearsonR` is 0 when either variance is 0; the window's was null.
        assert_eq!(regression(&[5.0, 5.0, 5.0], 2.0).unwrap().pearson_r, 0.0);
        assert_eq!(regression(&[0.1, 0.1, 0.1], 2.0).unwrap().pearson_r, 0.0);
    }

    #[test]
    fn the_sd_divides_by_n_minus_one() {
        close_to(regression_sd(&[-0.3, 0.9, -0.9, 0.3]), 0.6f64.sqrt());
        close_to(regression_sd(&[1.0, -1.0]), 2f64.sqrt());
    }

    #[test]
    fn an_anchored_vwap_is_cumulative_hlc3_by_volume_and_none_until_volume() {
        let v = anchored_vwap(&[3.0, 6.0], &[3.0, 6.0], &[3.0, 6.0], &[0.0, 2.0]);
        assert_eq!(v, vec![None, Some(6.0)]);
        let v = anchored_vwap(&[3.0, 6.0], &[3.0, 6.0], &[3.0, 6.0], &[1.0, 2.0]);
        assert_eq!(v, vec![Some(3.0), Some(5.0)]);
    }

    /// A bar from `low` to `high` that closes up (else down), as parallel columns.
    struct Cols([Vec<f64>; 5]);
    impl Cols {
        fn new(bars: &[(f64, f64, f64, bool)]) -> Self {
            let mut c: [Vec<f64>; 5] = Default::default();
            for &(l, h, v, up) in bars {
                let (o, cl) = if up { (l, h) } else { (h, l) };
                for (col, x) in c.iter_mut().zip([o, h, l, cl, v]) {
                    col.push(x);
                }
            }
            Cols(c)
        }
        fn profile(&self, rows: usize, tick: Option<f64>) -> Option<Profile> {
            let [o, h, l, c, v] = &self.0;
            volume_profile(o, h, l, c, v, rows, tick, VALUE_AREA)
        }
    }

    #[test]
    fn a_bar_spanning_rows_splits_its_volume_by_overlap() {
        // Rows of 1 over 0–4: the second bar covers row 1 a quarter, row 2 half, row 3 a quarter.
        let p = Cols::new(&[
            (0.0, 1.0, 10.0, true),
            (1.5, 3.5, 100.0, true),
            (3.0, 4.0, 10.0, true),
        ])
        .profile(4, None)
        .unwrap();
        assert_eq!(p.up, vec![10.0, 25.0, 50.0, 35.0]);
        let mut row = [0.0; 4];
        split_overlap(&mut row, 0.0, 1.0, 1.5, 3.5, 100.0);
        assert_eq!(row, [0.0, 25.0, 50.0, 25.0]);
    }

    #[test]
    fn up_when_the_close_is_at_or_above_the_open_else_down() {
        let mut cols = Cols::new(&[(0.0, 4.0, 40.0, false)]);
        for (col, x) in cols.0.iter_mut().zip([2.0, 2.0, 2.0, 2.0, 5.0]) {
            col.push(x);
        }
        let p = cols.profile(4, None).unwrap();
        assert_eq!(p.down, vec![10.0; 4]);
        assert_eq!(p.up, vec![0.0, 0.0, 5.0, 0.0]);
    }

    #[test]
    fn the_poc_is_the_fullest_row_the_lower_on_a_tie() {
        let tie = Cols::new(&[
            (0.0, 1.0, 5.0, true),
            (1.0, 2.0, 50.0, true),
            (2.0, 3.0, 50.0, true),
            (3.0, 4.0, 5.0, true),
        ]);
        assert_eq!(tie.profile(4, None).unwrap().poc, 1);
        let p = Cols::new(&[
            (0.0, 1.0, 5.0, true),
            (1.0, 2.0, 10.0, true),
            (2.0, 3.0, 50.0, true),
            (3.0, 4.0, 5.0, true),
        ])
        .profile(4, None)
        .unwrap();
        assert_eq!((p.poc, p.poc_price), (2, 2.5));
    }

    #[test]
    fn the_value_area_grows_toward_the_larger_neighbour_and_stops_before_exceeding() {
        // 10, 20, 40, 15, 15 of 100: POC row 2 (40), 20 below (60), then 15 above would make 75: over 70, so it stops.
        let p = Cols::new(&[
            (0.0, 1.0, 10.0, true),
            (1.0, 2.0, 20.0, true),
            (2.0, 3.0, 40.0, true),
            (3.0, 4.0, 15.0, true),
            (4.0, 5.0, 15.0, true),
        ])
        .profile(5, None)
        .unwrap();
        assert_eq!((p.value_area, p.val, p.vah), ([1, 2], 1.0, 3.0));
        // Equal neighbours at equal distance take the one above: 60 + 15 reaches 75.
        let tie = Cols::new(&[
            (0.0, 1.0, 10.0, true),
            (1.0, 2.0, 15.0, true),
            (2.0, 3.0, 60.0, true),
            (3.0, 4.0, 15.0, true),
        ]);
        let [o, h, l, c, v] = &tie.0;
        let p = volume_profile(o, h, l, c, v, 4, None, 0.75).unwrap();
        assert_eq!((p.value_area, p.val, p.vah), ([2, 3], 2.0, 4.0));
        // At 70 the first neighbour would exceed it: the area is the POC alone.
        assert_eq!(tie.profile(4, None).unwrap().value_area, [2, 2]);
    }

    #[test]
    fn equal_neighbours_take_the_one_closer_to_the_poc() {
        // 5, 10, 40, 30, 10, 5: the POC (row 2) takes 30 above, then rows 1 and 4 tie at 10 and row 1 is nearer.
        let cols = Cols::new(&[
            (0.0, 1.0, 5.0, true),
            (1.0, 2.0, 10.0, true),
            (2.0, 3.0, 40.0, true),
            (3.0, 4.0, 30.0, true),
            (4.0, 5.0, 10.0, true),
            (5.0, 6.0, 5.0, true),
        ]);
        let [o, h, l, c, v] = &cols.0;
        let p = volume_profile(o, h, l, c, v, 6, None, 0.8).unwrap();
        assert_eq!(p.value_area, [1, 3]);
    }

    #[test]
    fn no_bars_or_no_volume_is_none() {
        assert!(Cols::new(&[]).profile(4, None).is_none());
        assert!(
            Cols::new(&[(0.0, 1.0, 0.0, true)])
                .profile(4, None)
                .is_none()
        );
        assert!(
            volume_profile(
                &[f64::NAN],
                &[1.0],
                &[0.0],
                &[1.0],
                &[5.0],
                4,
                None,
                VALUE_AREA
            )
            .is_none()
        );
    }

    #[test]
    fn a_tick_sizes_the_rows_in_ticks_as_many_as_cover_the_range() {
        // Range 1.00 over 24 rows at tick 0.01: ceil(4.17) = 5 ticks, 0.05 a row, 20 rows.
        let p = Cols::new(&[(10.0, 10.5, 1.0, true), (10.5, 11.0, 1.0, true)])
            .profile(PROFILE_ROWS, Some(0.01))
            .unwrap();
        close_to(p.row_height, 0.05);
        assert_eq!(p.up.len(), 20);
        let none = Cols::new(&[(10.0, 10.5, 1.0, true), (10.5, 11.0, 1.0, true)])
            .profile(PROFILE_ROWS, None)
            .unwrap();
        assert_eq!(none.up.len(), 24);
    }

    #[test]
    fn a_profile_row_rounds_up_to_the_tick_so_the_rows_stay_within_the_count() {
        // AAPL 1D 2026-09-01..10-21: range/24 = 1.5904 reads a row of 1.60 over 24 rows; round gave
        // 1.59 and needed a 25th row.
        let (lo, hi, tick) = (310.0, 348.17, 0.01);
        let p = Cols::new(&[(lo, 330.0, 1.0, true), (330.0, hi, 1.0, false)])
            .profile(PROFILE_ROWS, Some(tick))
            .unwrap();
        let ticks = (hi - lo) / PROFILE_ROWS as f64 / tick;
        assert_ne!(ticks.round(), ticks.ceil());
        close_to(p.row_height, ticks.ceil() * tick);
        assert!(p.up.len() <= PROFILE_ROWS, "{} rows", p.up.len());
        assert_eq!(p.up.len(), p.down.len());
        close_to(p.low, lo);
        assert!(p.low + p.up.len() as f64 * p.row_height >= hi - 1e-9);
        assert!(p.low + (p.up.len() - 1) as f64 * p.row_height < hi);
        close_to(p.row_height, 1.60);
        assert_eq!(p.up.len(), 24);
    }

    /// The profile over one up bar from `lo` to `hi`, its row height and row count.
    fn rows_of(lo: f64, hi: f64, tick: f64) -> (f64, usize) {
        let p = Cols::new(&[(lo, hi, 1.0, true)])
            .profile(PROFILE_ROWS, Some(tick))
            .unwrap();
        assert!(p.low + p.up.len() as f64 * p.row_height >= hi - tick / 2.0);
        (p.row_height, p.up.len())
    }

    #[test]
    fn a_whole_number_of_rows_in_ticks_stays_at_24_at_a_high_price() {
        // 96 ticks at 1e-4 on 100,000: 4-tick rows × 24, not a float's 96.0000001 ceiled to 5 × 20.
        let (height, count) = rows_of(100_000.0, 100_000.009_6, 1e-4);
        close_to(height, 4e-4);
        assert_eq!(count, 24);
    }

    #[test]
    fn a_whole_number_of_rows_in_ticks_stays_at_24_on_a_fine_tick() {
        // Tick 1e-8: 96 and 144 ticks are 24 rows, never 25.
        for (lo, n) in [(0.5, 96.0), (10.0, 144.0)] {
            let (height, count) = rows_of(lo, lo + n * 1e-8, 1e-8);
            assert!((height / 1e-8 - n / 24.0).abs() < 1e-6, "{height}");
            assert_eq!(count, 24);
        }
    }

    #[test]
    fn a_range_under_24_ticks_is_one_tick_rows() {
        let (height, count) = rows_of(10.0, 10.07, 0.01);
        close_to(height, 0.01);
        assert_eq!(count, 7);
    }

    #[test]
    fn the_box_rounds_on_half_decades_then_the_tick() {
        let rounded = |atr: f64| round_box(atr, Some(0.0001));
        for (atr, want) in [
            (6.6, 6.5),
            (7.4, 7.5),
            (0.43, 0.45),
            (0.0068, 0.007),
            (98.0, 100.0),
            (2380.0, 2500.0),
        ] {
            close_to(rounded(atr), want);
        }
        // 1% of a price at 780 reads 8; never below one tick.
        close_to(round_box(7.8, Some(0.01)), 8.0);
        close_to(round_box(0.0004, Some(1.0)), 1.0);
        close_to(snap_box(0.3333, None), 0.33);
        close_to(snap_box(0.33, Some(0.25)), 0.25);
    }

    #[test]
    fn atr_box_is_the_atr_rounded() {
        let n = 30;
        let (high, low, close) = (vec![100.0 + 1.0 / 3.0; n], vec![100.0; n], vec![100.0; n]);
        close_to(atr_box(&high, &low, &close, Some(0.25)), 0.25);
        close_to(atr_box(&high, &low, &close, None), 0.35);
        close_to(atr_box(&high, &low, &close, Some(1.0)), 1.0);
        let want = atr(&high, &low, &close, BOX_ATR).last().copied().unwrap();
        close_to(want, 1.0 / 3.0);
        // The window's cases: a constant true range of 6.6 … 2380 reads as the legend.
        for (range, want) in [
            (6.6, 6.5),
            (7.4, 7.5),
            (0.43, 0.45),
            (0.0068, 0.007),
            (98.0, 100.0),
            (2380.0, 2500.0),
        ] {
            let high = vec![100.0 + range; n];
            close_to(atr_box(&high, &low, &close, Some(0.0001)), want);
        }
    }

    #[test]
    fn atr_box_is_wilders_last_value_not_the_mean_true_range() {
        // 14 true ranges of 1 then 14 of 10: Wilder's ATR 6.81 rounds to 7, the mean 5.5 would stay 5.5.
        let high: Vec<f64> = (0..28)
            .map(|i| 100.0 + if i < 14 { 1.0 } else { 10.0 })
            .collect();
        let (low, close) = (vec![100.0; 28], vec![100.0; 28]);
        close_to(
            atr(&high, &low, &close, BOX_ATR).last().copied().unwrap(),
            6.8109822080212705,
        );
        close_to(atr_box(&high, &low, &close, Some(0.01)), 7.0);
    }

    #[test]
    fn atr_box_answers_under_a_seed_and_falls_back_on_a_flat_tape() {
        close_to(
            atr_box(&[101.0; 3], &[100.0; 3], &[100.0; 3], Some(0.01)),
            1.0,
        );
        assert_eq!(atr_box(&[], &[], &[], Some(0.01)), 0.0);
        close_to(
            atr_box(&[100.0; 20], &[100.0; 20], &[100.0; 20], Some(0.05)),
            0.05,
        );
        close_to(atr_box(&[100.0; 20], &[100.0; 20], &[100.0; 20], None), 1.0);
    }
}
