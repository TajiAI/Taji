//! Client-side 1-minute OHLCV aggregator for Alpaca SIP trade prints.
//!
//! Replicates Alpaca's documented bar-aggregation rules (condition-code
//! table from `https://docs.alpaca.markets/us/docs/market-data-faq.md`). Shared
//! between:
//!
//! 1. The live WS path: `LiveStream::subscribe_bars` runs every SIP trade
//!    print through this aggregator.
//! 2. The offline cross-reference check, which feeds
//!    REST `fetch_trades` output into this aggregator and diffs against
//!    REST `get_bars` to validate the rules.
//!
//! Time convention: SIP timestamps (`Trade::timestamp_ns`) are truncated
//! to the minute for the bucket key. Bar `time` = start-of-minute UTC
//! seconds, matching Alpaca's REST bar `t` semantics.

use rust_decimal::Decimal;
use taji_plugin::vendor::brokerage::Trade;
use taji_plugin::vendor::types::OHLCV;

/// Whether a single condition code permits OHLC and/or volume updates.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ConditionEffect {
    /// Trade contributes to open / close / high / low.
    pub updates_ohlc: bool,
    /// Trade contributes to volume.
    pub updates_volume: bool,
}

impl ConditionEffect {
    const ALL: Self = Self {
        updates_ohlc: true,
        updates_volume: true,
    };
    const VOLUME_ONLY: Self = Self {
        updates_ohlc: false,
        updates_volume: true,
    };
    const NONE: Self = Self {
        updates_ohlc: false,
        updates_volume: false,
    };
}

/// Look up the bar-aggregation effect of a single condition code.
///
/// Codes not in the table default to `ALL` (regular trade) — the
/// strictest-rule combinator below errs on the include side.
pub fn condition_effect(code: &str) -> ConditionEffect {
    match code {
        // ── Regular sales (no condition) and ohlc-eligible specials ──
        " " | "@" | "A" | "D" | "E" | "F" | "K" | "L" | "O" | "T" | "X" | "Y" | "5" | "6" => {
            ConditionEffect::ALL
        }
        // ── Volume-only ──
        "B" | "C" | "G" | "H" | "I" | "N" | "P" | "R" | "U" | "V" | "W" | "Z" | "4" | "7" => {
            ConditionEffect::VOLUME_ONLY
        }
        // ── No-update (official open/close marks, corrected close) ──
        "M" | "Q" | "9" => ConditionEffect::NONE,
        // Unknown — assume regular trade.
        _ => ConditionEffect::ALL,
    }
}

/// Combine multiple condition codes using Alpaca's strictest-rule policy:
/// if ANY condition disallows a field, that field is NOT updated.
///
/// Empty conditions = regular trade = all fields update.
pub fn combine_conditions(codes: &[String]) -> ConditionEffect {
    if codes.is_empty() {
        return ConditionEffect::ALL;
    }
    let mut effect = ConditionEffect::ALL;
    for c in codes {
        let e = condition_effect(c.as_str());
        effect.updates_ohlc &= e.updates_ohlc;
        effect.updates_volume &= e.updates_volume;
    }
    effect
}

/// Whether an equity print with `codes` sets the last sale: the table's
/// "updates last" column is its OHLC one for minute bars.
pub fn last_eligible(codes: &[String]) -> bool {
    combine_conditions(codes).updates_ohlc
}

/// Truncate epoch-nanoseconds to start-of-minute UTC seconds.
pub fn minute_bucket_secs(ts_ns: i64) -> i64 {
    let secs = ts_ns.div_euclid(1_000_000_000);
    secs - secs.rem_euclid(60)
}

/// Stateful 1-minute OHLCV aggregator. Feed trades in SIP-time order
/// (REST `sort=asc` guarantees this; live WS approximates it).
///
/// API:
/// - `ingest(&trade)` — process one trade. Returns the just-closed bar
///   if this trade advanced into a new minute.
/// - `forming()` — the in-flight bar so far, the live path's forming frame.
/// - `finish()` — emit the in-flight bar at end-of-feed.
pub struct AlpacaBarAggregator {
    current_bucket: Option<i64>,
    open: Decimal,
    high: Decimal,
    low: Decimal,
    close: Decimal,
    volume: u64,
    /// Running notional: Σ(price × size) for volume-eligible trades.
    /// Used to compute VWAP at bar close: `vwap = sum_pv / volume`.
    sum_pv: Decimal,
    has_ohlc: bool,
    /// SIP-ts (ns) of the most recent OHLC-eligible trade in the current
    /// bucket. Used for ordering invariant checks; not exposed.
    last_ohlc_ts_ns: i64,
    /// Late-trade counter: trades whose bucket key is strictly less than
    /// `current_bucket` are dropped (an emit can't be rolled back).
    late_trade_count: u64,
}

impl Default for AlpacaBarAggregator {
    fn default() -> Self {
        Self::new()
    }
}

impl AlpacaBarAggregator {
    pub fn new() -> Self {
        Self {
            current_bucket: None,
            open: Decimal::ZERO,
            high: Decimal::ZERO,
            low: Decimal::ZERO,
            close: Decimal::ZERO,
            volume: 0,
            sum_pv: Decimal::ZERO,
            has_ohlc: false,
            last_ohlc_ts_ns: 0,
            late_trade_count: 0,
        }
    }

    pub fn late_trade_count(&self) -> u64 {
        self.late_trade_count
    }

    /// Process one trade. Returns the just-closed bar if this trade
    /// crossed a minute boundary.
    pub fn ingest(&mut self, t: &Trade) -> Option<OHLCV> {
        // Trades flagged "incorrect" or "canceled" via Alpaca's `u` field
        // are retracted prints — they contribute to neither OHLC nor volume.
        // (Empirically validated 2026-05-12; explains 20/20 vol mismatches
        //  across 7 RTH days of QQQ SIP data.)
        if let Some(u) = t.update_status.as_deref()
            && matches!(u, "incorrect" | "canceled")
        {
            return None;
        }
        let bucket = minute_bucket_secs(t.timestamp_ns);

        let mut emitted = None;
        match self.current_bucket {
            None => {
                self.current_bucket = Some(bucket);
            }
            Some(cur) if bucket > cur => {
                emitted = self.close_current();
                self.current_bucket = Some(bucket);
            }
            Some(cur) if bucket < cur => {
                self.late_trade_count += 1;
                return None;
            }
            Some(_) => {} // same bucket, fall through
        }

        let effect = combine_conditions(&t.conditions);

        if effect.updates_ohlc {
            if !self.has_ohlc {
                self.open = t.price;
                self.high = t.price;
                self.low = t.price;
                self.has_ohlc = true;
            } else {
                if t.price > self.high {
                    self.high = t.price;
                }
                if t.price < self.low {
                    self.low = t.price;
                }
            }
            self.close = t.price;
            self.last_ohlc_ts_ns = t.timestamp_ns;
        }

        if effect.updates_volume {
            self.volume += t.size;
            // VWAP follows the volume gate (industry convention: all
            // volume-eligible prints contribute to the notional sum,
            // regardless of whether they update OHLC).
            self.sum_pv += t.price * Decimal::from(t.size);
        }

        emitted
    }

    /// The in-flight bucket as it stands, without its vwap; none before its
    /// first OHLC-eligible print.
    pub fn forming(&self) -> Option<OHLCV> {
        let time = self.current_bucket.filter(|_| self.has_ohlc)?;
        Some(OHLCV {
            time,
            open: self.open,
            high: self.high,
            low: self.low,
            close: self.close,
            volume: Decimal::from(self.volume),
            vwap: None,
            ..OHLCV::default()
        })
    }

    /// Force-close the in-flight bucket. Returns the final bar if any.
    pub fn finish(&mut self) -> Option<OHLCV> {
        self.close_current()
    }

    fn close_current(&mut self) -> Option<OHLCV> {
        let bucket = self.current_bucket.take()?;
        // Skip volume-only buckets (no OHLC-eligible trade ever arrived).
        // Alpaca's behavior here is undocumented; if the cross-reference
        // shows Alpaca emitting bars for volume-only minutes (carrying
        // forward prior close as o/h/l/c), revisit. For liquid US ETFs
        // during RTH this case effectively does not occur.
        let bar = if self.has_ohlc {
            Some(OHLCV {
                time: bucket,
                open: self.open,
                high: self.high,
                low: self.low,
                close: self.close,
                volume: Decimal::from(self.volume),
                // Rounded once to the Arrow `DEC` scale.
                vwap: (self.volume > 0)
                    .then(|| (self.sum_pv / Decimal::from(self.volume)).round_dp(10)),
                ..OHLCV::default()
            })
        } else {
            None
        };
        self.open = Decimal::ZERO;
        self.high = Decimal::ZERO;
        self.low = Decimal::ZERO;
        self.close = Decimal::ZERO;
        self.volume = 0;
        self.sum_pv = Decimal::ZERO;
        self.has_ohlc = false;
        self.last_ohlc_ts_ns = 0;
        bar
    }
}

/// Convenience: aggregate an entire sorted trade slice into a vec of bars.
pub fn aggregate_all(trades: &[Trade]) -> Vec<OHLCV> {
    let mut agg = AlpacaBarAggregator::new();
    let mut bars = Vec::new();
    for t in trades {
        if let Some(b) = agg.ingest(t) {
            bars.push(b);
        }
    }
    if let Some(b) = agg.finish() {
        bars.push(b);
    }
    bars
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(v: f64) -> Decimal {
        taji_plugin::vendor::types::px::from_f64(v).unwrap()
    }

    fn mk_trade(ts_ns: i64, px: f64, sz: u64, conds: &[&str]) -> Trade {
        Trade {
            timestamp_ns: ts_ns,
            exchange: 'V',
            price: d(px),
            size: sz,
            conditions: conds.iter().map(|s| s.to_string()).collect(),
            tape: 'C',
            update_status: None,
        }
    }

    fn mk_trade_with_u(ts_ns: i64, px: f64, sz: u64, conds: &[&str], u: &str) -> Trade {
        let mut t = mk_trade(ts_ns, px, sz, conds);
        t.update_status = Some(u.to_string());
        t
    }

    /// The vwap is the exact notional over volume at `DEC`'s 10 dp; f64 gave
    /// 100.02380952380952.
    #[test]
    fn the_vwap_is_exact() {
        let bars = aggregate_all(&[
            mk_trade(T0 + 1, 100.01, 3, &["@"]),
            mk_trade(T0 + 2, 100.02, 7, &["@"]),
            mk_trade(T0 + 3, 100.03, 11, &["@"]),
        ]);
        assert_eq!(bars[0].vwap, Some(d(100.0238095238)));
    }

    #[test]
    fn incorrect_and_canceled_trades_excluded_from_ohlc_and_volume() {
        let bars = aggregate_all(&[
            mk_trade(T0 + 1, 100.0, 100, &["@"]),
            // A "canceled" trade in the middle — should be entirely ignored.
            mk_trade_with_u(T0 + 2, 999.99, 999, &["@"], "canceled"),
            // An "incorrect" trade — also ignored regardless of conditions.
            mk_trade_with_u(T0 + 3, 0.01, 50_000, &["@", "7", "V"], "incorrect"),
            mk_trade(T0 + 4, 101.0, 100, &["@"]),
        ]);
        assert_eq!(bars.len(), 1);
        let b = &bars[0];
        assert_eq!(b.open, d(100.0));
        assert_eq!(b.high, d(101.0), "canceled 999.99 must NOT set high");
        assert_eq!(b.low, d(100.0), "incorrect 0.01 must NOT set low");
        assert_eq!(b.close, d(101.0));
        assert_eq!(
            b.volume,
            d(200.0),
            "canceled+incorrect must NOT contribute volume"
        );
    }

    const M1: i64 = 60_000_000_000; // one minute in ns
    const T0: i64 = 1_715_000_000 * 1_000_000_000;

    #[test]
    fn condition_table_ohlc_volume() {
        assert_eq!(condition_effect("@"), ConditionEffect::ALL);
        assert_eq!(condition_effect(" "), ConditionEffect::ALL);
        assert_eq!(condition_effect("I"), ConditionEffect::VOLUME_ONLY);
        assert_eq!(condition_effect("B"), ConditionEffect::VOLUME_ONLY);
        assert_eq!(condition_effect("M"), ConditionEffect::NONE);
        assert_eq!(condition_effect("Q"), ConditionEffect::NONE);
        assert_eq!(condition_effect("9"), ConditionEffect::NONE);
    }

    #[test]
    fn strictest_rule_combinator() {
        // @ alone → all updates.
        assert_eq!(combine_conditions(&["@".into()]), ConditionEffect::ALL);
        // @ + I → volume-only (I blocks ohlc).
        assert_eq!(
            combine_conditions(&["@".into(), "I".into()]),
            ConditionEffect::VOLUME_ONLY
        );
        // @ + M → none (M blocks volume too).
        assert_eq!(
            combine_conditions(&["@".into(), "M".into()]),
            ConditionEffect::NONE
        );
        // Empty → all (regular trade).
        assert_eq!(combine_conditions(&[]), ConditionEffect::ALL);
    }

    #[test]
    fn single_bucket_regular_trades() {
        let bars = aggregate_all(&[
            mk_trade(T0 + 1, 100.00, 100, &["@"]),
            mk_trade(T0 + 2, 100.50, 200, &["@"]),
            mk_trade(T0 + 3, 99.80, 50, &["@"]),
            mk_trade(T0 + 4, 100.10, 300, &["@"]),
        ]);
        assert_eq!(bars.len(), 1);
        let b = &bars[0];
        assert_eq!(b.open, d(100.00));
        assert_eq!(b.high, d(100.50));
        assert_eq!(b.low, d(99.80));
        assert_eq!(b.close, d(100.10));
        assert_eq!(b.volume, d(650.0));
    }

    #[test]
    fn odd_lot_does_not_affect_ohlc_but_does_volume() {
        let bars = aggregate_all(&[
            mk_trade(T0 + 1, 100.00, 100, &["@"]), // regular: sets open
            mk_trade(T0 + 2, 999.99, 10, &["I"]),  // odd lot: only volume
            mk_trade(T0 + 3, 100.50, 100, &["@"]), // regular: high+close
        ]);
        assert_eq!(bars.len(), 1);
        let b = &bars[0];
        assert_eq!(b.open, d(100.00));
        assert_eq!(b.high, d(100.50), "odd lot's 999.99 must NOT set high");
        assert_eq!(b.low, d(100.00));
        assert_eq!(b.close, d(100.50));
        assert_eq!(b.volume, d(210.0)); // 100 + 10 + 100
    }

    #[test]
    fn multi_condition_strictest_rule() {
        // ["@","I"] → I blocks ohlc → volume-only.
        let bars = aggregate_all(&[
            mk_trade(T0 + 1, 100.00, 100, &["@"]),
            mk_trade(T0 + 2, 999.99, 20, &["@", "I"]),
            mk_trade(T0 + 3, 100.50, 100, &["@"]),
        ]);
        assert_eq!(bars[0].high, d(100.50));
        assert_eq!(bars[0].volume, d(220.0));
    }

    #[test]
    fn cross_minute_emits_closed_bar() {
        let bars = aggregate_all(&[
            mk_trade(T0 + 1, 100.00, 100, &["@"]),
            mk_trade(T0 + 30 * 1_000_000_000, 101.00, 100, &["@"]),
            // Cross into minute 2:
            mk_trade(T0 + M1 + 1, 102.00, 100, &["@"]),
            mk_trade(T0 + M1 + 30 * 1_000_000_000, 103.00, 100, &["@"]),
        ]);
        assert_eq!(bars.len(), 2);
        assert_eq!(bars[0].open, d(100.00));
        assert_eq!(bars[0].close, d(101.00));
        assert_eq!(bars[0].volume, d(200.0));
        assert_eq!(bars[1].open, d(102.00));
        assert_eq!(bars[1].close, d(103.00));
        assert_eq!(bars[1].volume, d(200.0));
        // Bar times are start-of-minute.
        assert_eq!(bars[1].time - bars[0].time, 60);
    }

    #[test]
    fn late_trade_is_dropped() {
        let mut agg = AlpacaBarAggregator::new();
        let _ = agg.ingest(&mk_trade(T0 + 1, 100.0, 100, &["@"]));
        let emitted = agg.ingest(&mk_trade(T0 + M1 + 1, 101.0, 100, &["@"]));
        assert!(emitted.is_some(), "crossing minute emits");
        // Now feed a trade dated to bucket 0 — must be dropped.
        let dropped = agg.ingest(&mk_trade(T0 + 30 * 1_000_000_000, 99.0, 999, &["@"]));
        assert!(dropped.is_none());
        assert_eq!(agg.late_trade_count(), 1);
        // And the in-flight bucket (minute 1) is unaffected.
        let last = agg.finish().expect("emits second bar");
        assert_eq!(last.close, d(101.0));
        assert_eq!(last.volume, d(100.0));
    }

    #[test]
    fn volume_only_minute_emits_no_bar() {
        // A minute with only odd-lot trades has no OHLC-eligible trade.
        // Per current policy we skip emitting (see close_current() comment).
        let bars = aggregate_all(&[
            mk_trade(T0 + 1, 100.0, 10, &["I"]),
            mk_trade(T0 + 2, 100.5, 10, &["I"]),
        ]);
        assert!(bars.is_empty());
    }

    #[test]
    fn bucket_alignment_is_minute_start() {
        // SIP-ts at 14:52:28.500 → bucket 14:52:00.
        let t_ns = 14_000 * 60 * 1_000_000_000 + 28 * 1_000_000_000 + 500_000_000;
        let bucket = minute_bucket_secs(t_ns);
        assert_eq!(bucket, 14_000 * 60);
        assert_eq!(bucket % 60, 0);
    }
}
