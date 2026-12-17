//! UTC bar-time invariant: enforcement + diagnostics for data providers.
//!
//! The canonical form for any bar timestamp is `bar_start(time, timeframe)`
//! — UTC seconds, aligned to the period's UTC boundary. Daily+ bars MUST
//! be at UTC midnight (or Monday/first-of-month/first-of-year UTC midnight).
//!
//! The chart engine assumes this invariant for dedup, period-floor identity
//! in `update_bar`, and the "daily date is just the UTC date component" rule
//! in the display layer. Provider adapters (REST, streaming,
//! file load) call `enforce_canonical` at their boundary so a misbehaving
//! upstream cannot silently corrupt downstream state.

use crate::{OHLCV, Timeframe, boundary::bar_start};

/// Classify a bar's timestamp relative to its expected canonical UTC boundary.
///
/// `EtMidnightEdt` and `EtMidnightEst` are recognized legacy patterns from
/// older stored data (midnight-ET stored as UTC). They
/// only apply to daily+ timeframes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TimestampFormat {
    /// Already on the canonical boundary — no conversion needed.
    CanonicalUtc,
    /// Daily+ only: bar at +4h offset (midnight ET during EDT).
    EtMidnightEdt,
    /// Daily+ only: bar at +5h offset (midnight ET during EST).
    EtMidnightEst,
    /// Non-canonical, no recognized pattern. Snapped via `bar_start` and logged.
    Unknown,
}

impl OHLCV {
    /// True iff `time` is on the canonical UTC boundary for `tf`.
    /// Same-day bars at different UTC offsets otherwise slip past duplicate-timestamp checks.
    pub fn is_canonical(&self, tf: Timeframe) -> bool {
        self.time == bar_start(self.time, tf)
    }
}

/// Failure mode from `validate_bars` — names the first violation encountered.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum ValidationError {
    /// `bars[i]` fails `is_structurally_valid` (bad OHLC inequality or
    /// negative volume).
    StructuralInvalid { index: usize, bar: Box<OHLCV> },
    /// `bars[i].time` is ≤ `bars[i-1].time` — non-ascending or duplicate.
    NotAscending {
        index: usize,
        prev_time: i64,
        this_time: i64,
    },
    /// `bars[i]` does not land on the canonical UTC boundary for `tf`.
    NotCanonical {
        index: usize,
        time: i64,
        timeframe: Timeframe,
    },
}

impl std::fmt::Display for ValidationError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::StructuralInvalid { index, bar } => write!(
                f,
                "bar[{index}] structurally invalid: time={} o={} h={} l={} c={} v={}",
                bar.time, bar.open, bar.high, bar.low, bar.close, bar.volume
            ),
            Self::NotAscending {
                index,
                prev_time,
                this_time,
            } => write!(
                f,
                "bar[{index}] time={} not strictly greater than prev={}",
                this_time, prev_time
            ),
            Self::NotCanonical {
                index,
                time,
                timeframe,
            } => write!(
                f,
                "bar[{index}] time={} not canonical for {}",
                time, timeframe
            ),
        }
    }
}

impl std::error::Error for ValidationError {}

/// Validate a bar slice for the three invariants downstream relies on:
/// 1. Each bar is structurally valid (`OHLCV::is_structurally_valid`).
/// 2. Timestamps are strictly ascending (no duplicates, no out-of-order).
/// 3. Every `time` is on the canonical UTC boundary for `tf`.
///
/// Fails fast on the first violation, naming the index and the rule that
/// broke. Designed for defensive callers that might be painting a cached
/// slice — if the slice fails this, the caller should treat the cache as
/// a miss, log a warning, and fetch fresh data instead of painting
/// garbage through the chart engine.
///
/// O(n) — single pass.
pub fn validate_bars(bars: &[OHLCV], tf: Timeframe) -> Result<(), ValidationError> {
    for (i, bar) in bars.iter().enumerate() {
        if !bar.is_structurally_valid() {
            return Err(ValidationError::StructuralInvalid {
                index: i,
                bar: Box::new(*bar),
            });
        }
        if !bar.is_canonical(tf) {
            return Err(ValidationError::NotCanonical {
                index: i,
                time: bar.time,
                timeframe: tf,
            });
        }
        if i > 0 && bar.time <= bars[i - 1].time {
            return Err(ValidationError::NotAscending {
                index: i,
                prev_time: bars[i - 1].time,
                this_time: bar.time,
            });
        }
    }
    Ok(())
}

/// Snap a single bar to the canonical UTC boundary, returning the detected
/// source format for diagnostics. The bar's `time` is mutated in place.
///
/// For daily+ timeframes, also detects ET-midnight (EDT/EST) patterns so a
/// legacy parquet file or a regressed REST adapter is handled gracefully.
pub fn normalize_to_utc(bar: &mut OHLCV, tf: Timeframe) -> TimestampFormat {
    let canonical = bar_start(bar.time, tf);
    if bar.time == canonical {
        return TimestampFormat::CanonicalUtc;
    }

    let offset_secs = bar.time - canonical;
    let format = classify_offset(offset_secs, tf);
    bar.time = canonical;
    format
}

fn classify_offset(offset_secs: i64, tf: Timeframe) -> TimestampFormat {
    match tf {
        Timeframe::Daily | Timeframe::Weekly | Timeframe::Monthly | Timeframe::Yearly => {
            match offset_secs {
                14400 => TimestampFormat::EtMidnightEdt, // +4h
                18000 => TimestampFormat::EtMidnightEst, // +5h
                _ => TimestampFormat::Unknown,
            }
        }
        _ => TimestampFormat::Unknown,
    }
}

/// Per-call diagnostic from a normalization sweep. Counts of each
/// detected format. `total_non_canonical()` and `is_all_canonical()` are
/// the predicates callers usually want.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct NormalizeReport {
    pub canonical: usize,
    pub edt_midnight: usize,
    pub est_midnight: usize,
    pub unknown: usize,
}

impl NormalizeReport {
    pub fn is_all_canonical(self) -> bool {
        self.edt_midnight == 0 && self.est_midnight == 0 && self.unknown == 0
    }

    pub fn total_non_canonical(self) -> usize {
        self.edt_midnight + self.est_midnight + self.unknown
    }

    fn record(&mut self, fmt: TimestampFormat) {
        match fmt {
            TimestampFormat::CanonicalUtc => self.canonical += 1,
            TimestampFormat::EtMidnightEdt => self.edt_midnight += 1,
            TimestampFormat::EtMidnightEst => self.est_midnight += 1,
            TimestampFormat::Unknown => self.unknown += 1,
        }
    }
}

/// Snap every bar in `bars` to its canonical UTC boundary. Returns the
/// per-call format distribution. NEVER panics; never logs unless
/// `Unknown` formats appear (those indicate provider drift, log::warn).
///
/// Use this on hot streaming paths where a single misaligned snapshot must
/// not bring down the reader (e.g. a streaming relay). Use `enforce_canonical`
/// on batched ingest paths (REST historicals, parquet load) where we want
/// debug builds to fail loudly so tests catch regressions immediately.
pub fn snap_canonical(bars: &mut [OHLCV], tf: Timeframe, source: &str) -> NormalizeReport {
    let mut report = NormalizeReport::default();
    for bar in bars.iter_mut() {
        report.record(normalize_to_utc(bar, tf));
    }
    if report.unknown > 0 {
        log::warn!(
            "{source}: snapped {tf:?} bars with unknown anchor (Canonical={}, EdtMidnight={}, \
             EstMidnight={}, Unknown={}). Unknown indicates provider drift — investigate.",
            report.canonical,
            report.edt_midnight,
            report.est_midnight,
            report.unknown
        );
    }
    report
}

/// Slice helper for batched ingest paths (REST historicals, parquet load).
///
/// Debug builds panic only on UNKNOWN format drift — that's a genuine
/// "provider misbehaving" signal tests should catch. Known-legacy formats
/// (EdtMidnight / EstMidnight from older stored data) are healed silently
/// and logged at debug level: they are EXPECTED while such data exists, not a
/// regression. Panicking on them prevented debug builds from loading it.
///
/// Release builds never panic; they heal + log like `snap_canonical`.
///
/// For streaming hot paths use `snap_canonical` instead — a debug panic in
/// a tokio worker would tear down the reader for every subscriber.
pub fn enforce_canonical(bars: &mut [OHLCV], tf: Timeframe, source: &str) {
    let report = snap_canonical(bars, tf, source);
    if report.is_all_canonical() {
        return;
    }

    debug_assert!(
        report.unknown == 0,
        "{source} emitted {} {tf:?} bars with unknown timestamp format \
         (Canonical={}, EdtMidnight={}, EstMidnight={}, Unknown={}) — \
         this indicates provider drift, investigate",
        report.total_non_canonical(),
        report.canonical,
        report.edt_midnight,
        report.est_midnight,
        report.unknown
    );

    // Known-legacy snap is not alarming. snap_canonical already warned on
    // Unknown; this adds a debug-level summary for the legitimate case.
    if report.unknown == 0 {
        log::debug!(
            "{source}: snapped {tf:?} bars (Canonical={}, EdtMidnight={}, EstMidnight={})",
            report.canonical,
            report.edt_midnight,
            report.est_midnight
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(v: f64) -> rust_decimal::Decimal {
        crate::px::from_f64(v).unwrap()
    }

    fn bar_at(t: i64) -> OHLCV {
        OHLCV {
            time: t,
            open: d(1.0),
            high: d(1.0),
            low: d(1.0),
            close: d(1.0),
            volume: d(1.0),
            vwap: None,
            ..OHLCV::default()
        }
    }

    #[test]
    fn is_canonical_true_for_aligned_bars() {
        let utc_midnight = 1776211200; // 2026-04-13 00:00:00 UTC
        let bar = bar_at(utc_midnight);
        assert!(bar.is_canonical(Timeframe::Daily));
    }

    #[test]
    fn is_canonical_false_for_et_midnight_edt() {
        let et_midnight_edt = 1776211200 + 4 * 3600; // 2026-04-13 04:00:00 UTC
        let bar = bar_at(et_midnight_edt);
        assert!(!bar.is_canonical(Timeframe::Daily));
    }

    #[test]
    fn is_canonical_false_for_et_midnight_est() {
        let et_midnight_est = 1735776000 + 5 * 3600; // 2025-01-02 05:00:00 UTC
        let bar = bar_at(et_midnight_est);
        assert!(!bar.is_canonical(Timeframe::Daily));
    }

    #[test]
    fn normalize_recognizes_edt_midnight() {
        let mut bar = bar_at(1776211200 + 4 * 3600);
        let fmt = normalize_to_utc(&mut bar, Timeframe::Daily);
        assert_eq!(fmt, TimestampFormat::EtMidnightEdt);
        assert_eq!(bar.time, 1776211200); // snapped to UTC midnight
    }

    #[test]
    fn normalize_recognizes_est_midnight() {
        let mut bar = bar_at(1735776000 + 5 * 3600);
        let fmt = normalize_to_utc(&mut bar, Timeframe::Daily);
        assert_eq!(fmt, TimestampFormat::EtMidnightEst);
        assert_eq!(bar.time, 1735776000);
    }

    #[test]
    fn normalize_canonical_passes_through() {
        let mut bar = bar_at(1776211200);
        let fmt = normalize_to_utc(&mut bar, Timeframe::Daily);
        assert_eq!(fmt, TimestampFormat::CanonicalUtc);
        assert_eq!(bar.time, 1776211200);
    }

    #[test]
    fn normalize_unknown_offset_snaps_to_canonical() {
        let mut bar = bar_at(1776211200 + 6 * 3600); // +6h, never seen anywhere
        let fmt = normalize_to_utc(&mut bar, Timeframe::Daily);
        assert_eq!(fmt, TimestampFormat::Unknown);
        assert_eq!(bar.time, 1776211200);
    }

    #[test]
    fn normalize_intraday_misalignment_is_unknown() {
        // Intraday off-grid bars (e.g. a 5m bar 30s late) classify as Unknown.
        let mut bar = bar_at(1776211230); // :30 instead of :00
        let fmt = normalize_to_utc(&mut bar, Timeframe::FiveMinute);
        assert_eq!(fmt, TimestampFormat::Unknown);
        assert_eq!(bar.time, 1776211200);
    }

    #[test]
    fn classifier_table_daily() {
        let utc = 1776211200; // 2026-04-13 UTC midnight
        // (offset_secs, expected_format)
        let cases = [
            (0i64, TimestampFormat::CanonicalUtc),
            (14400, TimestampFormat::EtMidnightEdt),
            (18000, TimestampFormat::EtMidnightEst),
            (3600, TimestampFormat::Unknown),
        ];
        for (offset, expected) in cases {
            let mut bar = bar_at(utc + offset);
            let fmt = normalize_to_utc(&mut bar, Timeframe::Daily);
            assert_eq!(fmt, expected, "offset={offset}");
            assert_eq!(bar.time, utc, "offset={offset} should snap to UTC");
        }
    }

    #[test]
    fn enforce_canonical_no_op_on_canonical_input() {
        // Pure canonical input should not panic in debug mode.
        let mut bars = vec![bar_at(1776211200), bar_at(1776297600)];
        enforce_canonical(&mut bars, Timeframe::Daily, "test");
        assert_eq!(bars[0].time, 1776211200);
        assert_eq!(bars[1].time, 1776297600);
    }

    #[cfg(debug_assertions)]
    #[test]
    #[should_panic(expected = "unknown timestamp format")]
    fn enforce_canonical_panics_on_unknown_drift_in_debug() {
        // Unknown format (not +4h / +5h) = genuine provider drift;
        // debug builds must fail loudly so tests catch it.
        let mut bars = vec![bar_at(1776211200 + 1234)]; // random offset
        enforce_canonical(&mut bars, Timeframe::Daily, "test");
    }

    #[test]
    fn enforce_canonical_snaps_known_legacy_without_panic() {
        // EDT-midnight (+4h) and EST-midnight (+5h) are EXPECTED from
        // older stored data. Both debug and release must heal silently —
        // panicking prevented debug builds from loading it.
        let mut bars = vec![
            bar_at(1776211200 + 4 * 3600), // EDT midnight
            bar_at(1776211200 + 5 * 3600), // EST midnight
        ];
        enforce_canonical(&mut bars, Timeframe::Daily, "test");
        assert_eq!(bars[0].time, 1776211200);
        assert_eq!(bars[1].time, 1776211200);
    }

    #[cfg(not(debug_assertions))]
    #[test]
    fn enforce_canonical_snaps_unknown_in_release() {
        // Release-mode behavior on unknown drift: snap, log, continue.
        let mut bars = vec![bar_at(1776211200 + 1234)];
        enforce_canonical(&mut bars, Timeframe::Daily, "test");
        assert_eq!(bars[0].time, 1776211200);
    }

    // ── structural validity ──

    fn valid_bar(t: i64) -> OHLCV {
        OHLCV {
            time: t,
            open: d(100.0),
            high: d(110.0),
            low: d(95.0),
            close: d(105.0),
            volume: d(1_000.0),
            vwap: None,
            ..OHLCV::default()
        }
    }

    #[test]
    fn is_structurally_valid_accepts_healthy_bar() {
        assert!(valid_bar(0).is_structurally_valid());
    }

    #[test]
    fn is_structurally_valid_rejects_open_above_high() {
        let mut b = valid_bar(0);
        b.open = d(200.0);
        assert!(!b.is_structurally_valid());
    }

    #[test]
    fn is_structurally_valid_rejects_close_below_low() {
        let mut b = valid_bar(0);
        b.close = d(50.0);
        assert!(!b.is_structurally_valid());
    }

    #[test]
    fn is_structurally_valid_rejects_low_above_high() {
        let mut b = valid_bar(0);
        b.low = d(999.0);
        assert!(!b.is_structurally_valid());
    }

    #[test]
    fn is_structurally_valid_rejects_negative_volume() {
        let mut b = valid_bar(0);
        b.volume = d(-1.0);
        assert!(!b.is_structurally_valid());
    }

    // ── validate_bars ──

    #[test]
    fn validate_bars_accepts_canonical_ascending_healthy_slice() {
        let bars = vec![valid_bar(0), valid_bar(86_400), valid_bar(2 * 86_400)];
        assert!(validate_bars(&bars, Timeframe::Daily).is_ok());
    }

    #[test]
    fn validate_bars_rejects_structural_invalid() {
        let mut bars = vec![valid_bar(0), valid_bar(86_400)];
        bars[1].low = d(9_999.0);
        let err = validate_bars(&bars, Timeframe::Daily).unwrap_err();
        match err {
            ValidationError::StructuralInvalid { index, .. } => assert_eq!(index, 1),
            other => panic!("expected StructuralInvalid, got {other:?}"),
        }
    }

    #[test]
    fn validate_bars_rejects_non_ascending() {
        let bars = vec![valid_bar(86_400), valid_bar(0)];
        let err = validate_bars(&bars, Timeframe::Daily).unwrap_err();
        match err {
            ValidationError::NotAscending {
                index,
                prev_time,
                this_time,
            } => {
                assert_eq!(index, 1);
                assert_eq!(prev_time, 86_400);
                assert_eq!(this_time, 0);
            }
            other => panic!("expected NotAscending, got {other:?}"),
        }
    }

    #[test]
    fn validate_bars_rejects_duplicate_timestamp() {
        let bars = vec![valid_bar(0), valid_bar(0)];
        let err = validate_bars(&bars, Timeframe::Daily).unwrap_err();
        matches!(err, ValidationError::NotAscending { .. });
    }

    #[test]
    fn validate_bars_rejects_non_canonical() {
        // A daily bar at 04:00 UTC is NOT canonical (daily is UTC midnight).
        let bars = vec![valid_bar(14_400)];
        let err = validate_bars(&bars, Timeframe::Daily).unwrap_err();
        match err {
            ValidationError::NotCanonical { index, .. } => assert_eq!(index, 0),
            other => panic!("expected NotCanonical, got {other:?}"),
        }
    }

    #[test]
    fn validate_bars_empty_slice_is_ok() {
        assert!(validate_bars(&[], Timeframe::Daily).is_ok());
    }
}
