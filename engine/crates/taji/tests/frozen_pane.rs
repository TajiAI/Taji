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

#[test]
fn frozen_apply_reveals_with_window_and_forward_pad_on_chart() {
    let mut engine = ChartEngine::new(1000.0, 600.0);
    // Window: Mon..Wed (2 days). Pad = 2 days → anchor end ≈ Fri.
    let window = HistoricalWindow::new(MON, MON + 2 * DAY);
    let pad = frozen_pad_secs(window, Timeframe::Daily);
    assert_eq!(pad, 2 * DAY);

    // Load covers [start − pad, end + pad] — 2 weeks of bars around it.
    let bars = daily_bars(MON - 7 * DAY, 15);
    let outcome = apply_frozen_load(&mut engine, window, Timeframe::Daily, bars);

    match outcome {
        FrozenApplyOutcome::Revealed {
            anchor_start,
            anchor_end,
        } => {
            assert_eq!(
                anchor_start, window.start_utc,
                "anchored AT the window start"
            );
            assert_eq!(
                anchor_end,
                window.end_utc + pad,
                "the forward pad — the OUTCOME — is on-chart"
            );
        }
        FrozenApplyOutcome::Refused(e) => panic!("expected reveal, got refusal: {e}"),
    }
    // The engine's viewport actually moved to the exhibit (the seam applied,
    // not just validated): the visible bar range must cover the window's
    // bars, NOT the data tail (zoom_to_latest_day's anchor). Data extends
    // 5+ trading days past the anchor end, so a latest-day anchor would not
    // include MON.
    let (lo_idx, hi_idx) = {
        let bars_ref = engine.bars();
        let lo = bars_ref.partition_point(|b| b.time < window.start_utc) as u32;
        let hi = (bars_ref.partition_point(|b| b.time <= window.end_utc + pad) - 1) as u32;
        (lo, hi)
    };
    let [vis_start, vis_end] = engine.viewport_bar_range();
    assert!(
        vis_start <= lo_idx && vis_end >= hi_idx,
        "visible bar range [{vis_start}, {vis_end}] must cover the exhibit's \
         bar indices [{lo_idx}, {hi_idx}]"
    );
}

#[test]
fn frozen_apply_anchor_degrades_at_corpus_tail_never_past_data() {
    let mut engine = ChartEngine::new(1000.0, 600.0);
    // Window ends exactly at the last loaded bar — zero forward data (a
    // corpus-tail analog). The anchor end clamps to the last bar instead of
    // asking the seam for times past the data (which it would refuse).
    let bars = daily_bars(MON, 5); // Mon..Fri
    let last = bars.last().expect("non-empty").time;
    let window = HistoricalWindow::new(MON, last);
    let outcome = apply_frozen_load(&mut engine, window, Timeframe::Daily, bars);
    match outcome {
        FrozenApplyOutcome::Revealed { anchor_end, .. } => {
            assert_eq!(anchor_end, last, "anchor end clamps to the loaded extent");
        }
        FrozenApplyOutcome::Refused(e) => panic!("expected degraded reveal, got: {e}"),
    }
}

#[test]
fn frozen_apply_refusal_means_no_reveal_ordering_holds() {
    let mut engine = ChartEngine::new(1000.0, 600.0);
    // A window whose anchor span holds NO bars: bars all live AFTER the
    // window (loader bug shape / pathological gap). The seam must refuse —
    // and the outcome split is what keeps the pane skeletoned: `Refused`
    // callers never flip `Ready`, so a reveal at the wrong anchor is
    // unrepresentable in the handler.
    let bars = daily_bars(MON + 30 * DAY, 5);
    let window = HistoricalWindow::new(MON, MON + DAY);
    let outcome = apply_frozen_load(&mut engine, window, Timeframe::Daily, bars);
    match outcome {
        FrozenApplyOutcome::Refused(VisibleRangeError::OutOfExtent { .. }) => {}
        other => panic!("expected OutOfExtent refusal, got {other:?}"),
    }
}
