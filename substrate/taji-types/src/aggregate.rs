//! Period aggregation: downsample a finer-grained bar slice to a coarser
//! target timeframe. Pure function over canonical `OHLCV` values.
//!
//! Lives in `taji-types` so client-side callers (the main-thread chart
//! pipeline, which runs without the `live` feature in debug/static builds)
//! can consume it without pulling in polars + tokio.

use crate::{OHLCV, Timeframe, bar_start, bar_start_from};

/// Aggregate source bars into the target `Timeframe`.
///
/// Groups by the canonical period boundary returned by `bar_start(t, timeframe)`,
/// then applies OHLCV merge rules (open=first, high=max, low=min, close=last,
/// volume=sum). The boundaries are `bar_start`'s, weekday-counted for `ND`,
/// so a raw `floor(time / target_seconds)` grouping would land on the wrong
/// ones.
///
/// The source bars must be sorted by time ascending.
pub fn aggregate(bars: &[OHLCV], timeframe: Timeframe) -> Vec<OHLCV> {
    aggregate_from(bars, timeframe, |_| None)
}

/// [`aggregate`] with each bar's session open, `None` outside a session: an
/// intraday period runs from it ([`bar_start_from`]).
pub fn aggregate_from(
    bars: &[OHLCV],
    timeframe: Timeframe,
    mut open: impl FnMut(i64) -> Option<i64>,
) -> Vec<OHLCV> {
    if bars.is_empty() {
        return Vec::new();
    }

    // Sanity-check that the target period is at least as coarse as the source
    // interval. If not, log once — aggregation up-samples are a caller bug,
    // not something we can heal.
    if bars.len() >= 2 {
        let source_interval = bars[1].time - bars[0].time;
        let target_seconds = timeframe.seconds();
        if source_interval > 0 && target_seconds < source_interval {
            log::warn!(
                "aggregating into {timeframe} (~{target_seconds}s) \
                 from coarser source interval ({source_interval}s); result may be ragged"
            );
        }
    }

    let mut result: Vec<OHLCV> = Vec::new();

    for bar in bars {
        let period_start = open(bar.time).map_or_else(
            || bar_start(bar.time, timeframe),
            |open| bar_start_from(bar.time, timeframe, open),
        );

        match result.last_mut() {
            Some(current) if current.time == period_start => {
                current.merge_bar(bar);
            }
            _ => {
                result.push(OHLCV {
                    time: period_start,
                    ..*bar
                });
            }
        }
    }

    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::BaseUnit;

    fn d(v: f64) -> rust_decimal::Decimal {
        crate::px::from_f64(v).unwrap()
    }

    fn bar(time: i64, open: f64, high: f64, low: f64, close: f64, volume: f64) -> OHLCV {
        OHLCV {
            time,
            open: d(open),
            high: d(high),
            low: d(low),
            close: d(close),
            volume: d(volume),
            vwap: None,
            ..OHLCV::default()
        }
    }

    #[test]
    fn aggregate_3min_from_1min() {
        let bars = vec![
            bar(0, 10.0, 11.0, 9.5, 10.5, 100.0),
            bar(60, 10.5, 11.5, 10.0, 11.0, 150.0),
            bar(120, 11.0, 11.2, 10.8, 10.9, 80.0),
            bar(180, 10.9, 12.0, 10.5, 11.5, 200.0),
            bar(240, 11.5, 11.8, 11.0, 11.2, 120.0),
            bar(300, 11.2, 11.5, 10.8, 11.0, 90.0),
        ];

        let result = aggregate(&bars, Timeframe::multi(3, BaseUnit::Minute));

        assert_eq!(result.len(), 2);
        assert_eq!(result[0].time, 0);
        assert_eq!(result[0].open, d(10.0));
        assert_eq!(result[0].high, d(11.5));
        assert_eq!(result[0].low, d(9.5));
        assert_eq!(result[0].close, d(10.9));
        assert_eq!(result[0].volume, d(330.0));

        assert_eq!(result[1].time, 180);
        assert_eq!(result[1].open, d(10.9));
        assert_eq!(result[1].high, d(12.0));
        assert_eq!(result[1].low, d(10.5));
        assert_eq!(result[1].close, d(11.0));
        assert_eq!(result[1].volume, d(410.0));
    }

    #[test]
    fn aggregate_2h_from_1h_runs_from_the_session_open() {
        let open = 1705329000; // 2024-01-15 09:30 ET
        let bars = vec![
            bar(open, 100.0, 110.0, 95.0, 105.0, 1000.0),
            bar(open + 3600, 105.0, 112.0, 102.0, 108.0, 1200.0),
            bar(open + 7200, 108.0, 115.0, 106.0, 113.0, 900.0),
            bar(open + 10800, 113.0, 114.0, 110.0, 111.0, 800.0),
        ];

        let result = aggregate_from(&bars, Timeframe::multi(2, BaseUnit::Hour), |_| Some(open));

        assert_eq!(result.len(), 2);
        assert_eq!(result[1].time, open + 7200);
        assert_eq!(result[0].open, d(100.0));
        assert_eq!(result[0].high, d(112.0));
        assert_eq!(result[0].close, d(108.0));
        assert_eq!(result[0].volume, d(2200.0));
    }

    /// Volume and vwap fold exactly: f64 gave volume 0.6000000000000001 and
    /// vwap 100.02333333333333; rounding each merge gave 100.0233333334.
    #[test]
    fn aggregate_sums_volume_and_vwap_exactly() {
        let bars: Vec<OHLCV> = [(100.01, 0.1), (100.02, 0.2), (100.03, 0.3)]
            .into_iter()
            .zip(0..)
            .map(|((vwap, volume), i)| OHLCV {
                vwap: Some(d(vwap)),
                ..bar(60 * i, 100.0, 100.0, 100.0, 100.0, volume)
            })
            .collect();
        let result = aggregate(&bars, Timeframe::multi(3, BaseUnit::Minute));
        assert_eq!(result[0].volume, d(0.6));
        assert_eq!(
            result[0].vwap.map(|vwap| vwap.round_dp(10)),
            Some(d(100.0233333333))
        );
    }

    /// The first bar of a period keeps its counts, so the merges sum them.
    #[test]
    fn aggregate_sums_the_counts() {
        let bars: Vec<OHLCV> = (0..3)
            .map(|i| OHLCV {
                trade_count: Some(d(10.0)),
                up_volume: Some(d(6.0)),
                down_volume: Some(d(4.0)),
                ..bar(60 * i, 100.0, 100.0, 100.0, 100.0, 10.0)
            })
            .collect();
        let result = aggregate(&bars, Timeframe::multi(3, BaseUnit::Minute));
        assert_eq!(result[0].trade_count, Some(d(30.0)));
        assert_eq!(result[0].up_volume, Some(d(18.0)));
        assert_eq!(result[0].down_volume, Some(d(12.0)));
    }

    /// Run again as a child whose stderr is closed, which `eprintln!` panics on.
    #[test]
    fn heavy_a_coarser_source_aggregates_with_no_stderr() {
        use std::process::{Command, Stdio};
        const CHILD: &str = "NO_STDERR_CHILD";
        if std::env::var_os(CHILD).is_some() {
            // Ends once the parent has closed its end of stderr.
            std::io::read_to_string(std::io::stdin()).unwrap();
            let hours = [0, 3600].map(|time| bar(time, 1.0, 1.0, 1.0, 1.0, 1.0));
            assert_eq!(aggregate(&hours, Timeframe::OneMinute).len(), 2);
            return;
        }
        crate::stage::heavy("a test process");
        let name = "aggregate::tests::heavy_a_coarser_source_aggregates_with_no_stderr";
        let mut child = Command::new(std::env::current_exe().unwrap())
            .args([name, "--exact", "--nocapture"])
            .env(CHILD, "1")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        drop(child.stderr.take());
        drop(child.stdin.take());
        let out = child.wait_with_output().unwrap();
        let said = String::from_utf8_lossy(&out.stdout);
        assert!(out.status.success(), "{said}");
        assert!(said.contains("1 passed"), "{said}");
    }

    #[test]
    fn aggregate_empty() {
        assert!(aggregate(&[], Timeframe::multi(3, BaseUnit::Minute)).is_empty());
    }

    #[test]
    fn aggregate_single_bar() {
        let bars = vec![bar(60, 10.0, 11.0, 9.0, 10.5, 100.0)];
        let result = aggregate(&bars, Timeframe::multi(3, BaseUnit::Minute));
        assert_eq!(result.len(), 1);
        assert_eq!(result[0].close, d(10.5));
    }

    #[test]
    fn aggregate_partial_period() {
        // Only 2 bars in a 3-min period (incomplete)
        let bars = vec![
            bar(0, 10.0, 11.0, 9.5, 10.5, 100.0),
            bar(60, 10.5, 12.0, 10.0, 11.0, 150.0),
        ];

        let result = aggregate(&bars, Timeframe::multi(3, BaseUnit::Minute));
        assert_eq!(result.len(), 1);
        assert_eq!(result[0].open, d(10.0));
        assert_eq!(result[0].high, d(12.0));
        assert_eq!(result[0].low, d(9.5));
        assert_eq!(result[0].close, d(11.0));
        assert_eq!(result[0].volume, d(250.0));
    }

    #[test]
    fn aggregate_2_months_from_daily_anchors_jan_mar_may() {
        // Daily bars from 2024-01-01 to 2024-04-30. 2M aggregation should
        // produce two periods: Jan-Feb (start=2024-01-01) and Mar-Apr (start=2024-03-01).
        let jan1 = 1704067200; // 2024-01-01 00:00:00 UTC
        let mar1 = 1709251200; // 2024-03-01 00:00:00 UTC
        let mut bars = Vec::new();
        let mut t = jan1;
        let end = mar1 + 61 * 86400; // through 2024-04-30
        while t < end {
            bars.push(bar(t, 100.0, 101.0, 99.0, 100.5, 10.0));
            t += 86400;
        }

        let result = aggregate(&bars, Timeframe::multi(2, BaseUnit::Month));
        assert_eq!(result.len(), 2, "expected 2 bi-monthly periods");
        assert_eq!(result[0].time, jan1, "first 2M period starts Jan 1");
        assert_eq!(result[1].time, mar1, "second 2M period starts Mar 1");
    }
}
