//! Frozen historical-window pane apply tests.
//!
//! Pins the load-bearing reveal sequencing of `taji::frozen::apply_frozen_load` (the
//! `UserEvent::FrozenWindowLoaded` handler's engine core): data AND the exhibit anchor are both
//! final BEFORE the caller may flip the pane to `Ready` — the no-stale-reveal /
//! no-viewport-snap invariants expressed as the `Revealed` / `Refused` outcome split.

use taji::frozen::{FrozenApplyOutcome, apply_frozen_load, frozen_pad_secs};
use taji_chart::{ChartEngine, VisibleRangeError};
use taji_types::{HistoricalWindow, OHLCV, Timeframe};

fn d(v: f64) -> rust_decimal::Decimal {
    taji_types::px::from_f64(v).unwrap()
}

const DAY: i64 = 86_400;
/// 2024-01-08 (Mon) 00:00 UTC.
const MON: i64 = 1_704_672_000;

/// One daily bar per TRADING day from `start` for `n` bars (weekends skipped
/// via a 5-on / 2-off cadence — canonical-enough for viewport math).
fn daily_bars(start: i64, n: usize) -> Vec<OHLCV> {
    let mut out = Vec::with_capacity(n);
    let mut t = start;
    let mut weekday = 0; // start on a Monday
    while out.len() < n {
        out.push(OHLCV {
            time: t,
            open: d(10.0),
            high: d(11.0),
            low: d(9.0),
            close: d(10.5),
            volume: d(1000.0),
            vwap: None,
            ..OHLCV::default()
        });
        weekday = (weekday + 1) % 5;
        t += if weekday == 0 { 3 * DAY } else { DAY };
    }
    out
}

/// `Refused` callers never flip `Ready`, so a reveal at the wrong anchor is
/// unrepresentable in the handler.
#[test]
fn a_frozen_load_reveals_its_window_with_the_forward_pad_or_refuses() {
    // Mon..Wed (2 days). Pad = 2 days → anchor end ≈ Fri.
    let two_days = HistoricalWindow::new(MON, MON + 2 * DAY);
    assert_eq!(frozen_pad_secs(two_days, Timeframe::Daily), 2 * DAY);
    let tail = daily_bars(MON, 5); // Mon..Fri
    let last = tail.last().expect("non-empty").time;
    for (case, window, bars, anchor) in [
        (
            // [start − pad, end + pad] — 2 weeks of bars around it.
            "bars past the forward pad",
            two_days,
            daily_bars(MON - 7 * DAY, 15),
            Some((MON, MON + 2 * DAY + 2 * DAY)),
        ),
        (
            // Zero forward data (a corpus-tail analog): the anchor end clamps
            // to the last bar instead of asking the seam for times past the
            // data (which it would refuse).
            "a window ending at the last loaded bar",
            HistoricalWindow::new(MON, last),
            tail,
            Some((MON, last)),
        ),
        (
            // Loader bug shape / pathological gap: the seam must refuse.
            "bars all after the window",
            HistoricalWindow::new(MON, MON + DAY),
            daily_bars(MON + 30 * DAY, 5),
            None,
        ),
    ] {
        let mut engine = ChartEngine::new(1000.0, 600.0);
        let outcome = apply_frozen_load(&mut engine, window, Timeframe::Daily, bars);
        let (start, end) = match (outcome, anchor) {
            (
                FrozenApplyOutcome::Revealed {
                    anchor_start,
                    anchor_end,
                },
                Some(anchor),
            ) => {
                assert_eq!((anchor_start, anchor_end), anchor, "{case}");
                anchor
            }
            (FrozenApplyOutcome::Refused(VisibleRangeError::OutOfExtent { .. }), None) => continue,
            (other, anchor) => panic!("{case}: expected {anchor:?}, got {other:?}"),
        };
        // The visible bar range covers the window's bars.
        let bars = engine.bars();
        let lo_idx = bars.partition_point(|b| b.time < start) as u32;
        let hi_idx = (bars.partition_point(|b| b.time <= end) - 1) as u32;
        let [vis_start, vis_end] = engine.viewport_bar_range();
        assert!(
            vis_start <= lo_idx && vis_end >= hi_idx,
            "{case}: visible bar range [{vis_start}, {vis_end}] must cover the exhibit's \
             bar indices [{lo_idx}, {hi_idx}]"
        );
    }
}
