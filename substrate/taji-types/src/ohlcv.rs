use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};

/// A single OHLCV bar. Time is Unix seconds (not milliseconds).
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct OHLCV {
    /// Unix seconds — which candle
    pub time: i64,
    pub open: Decimal,
    pub high: Decimal,
    pub low: Decimal,
    pub close: Decimal,
    /// Whole but a coin's: a vendor parse rounds a fractional share or
    /// contract ([`crate::px::count`]).
    pub volume: Decimal,
    /// Volume-weighted average price for the bar period. `Some` when the
    /// data source provides it (a REST bar's `vw`, a streaming candle's
    /// `vwap`, or computed from raw ticks). `None` for sources that don't
    /// provide VWAP (daily index history, some REST historicals, synthetic
    /// test bars).
    #[serde(default)]
    pub vwap: Option<Decimal>,
    /// Trades in the bar, where the vendor states it. A whole count, as volume.
    #[serde(default)]
    pub trade_count: Option<Decimal>,
    /// Volume traded on upticks, where the vendor states it; never derived.
    #[serde(default)]
    pub up_volume: Option<Decimal>,
    /// Volume traded on downticks, where the vendor states it; never derived.
    #[serde(default)]
    pub down_volume: Option<Decimal>,
}

/// `(a·va + b·vb) / (va + vb)`, unrounded: the hub rounds a vendor bar's
/// vwap half to even to the store's 9 places as it takes it in.
/// `None` on a zero total or past `Decimal`'s range.
fn weighted(a: Decimal, va: Decimal, b: Decimal, vb: Decimal) -> Option<Decimal> {
    let total = va.checked_add(vb)?;
    if total.is_zero() {
        return None;
    }
    let pv = a.checked_mul(va)?.checked_add(b.checked_mul(vb)?)?;
    pv.checked_div(total)
}

/// `a + b` where both are stated, else `None`.
fn sum(a: Option<Decimal>, b: Option<Decimal>) -> Option<Decimal> {
    a?.checked_add(b?)
}

impl OHLCV {
    /// Create a new bar from the first tick in a period.
    /// A single tick at price P is a degenerate VWAP: `vwap = Some(P)`.
    pub fn from_tick(tick: &Tick, bar_time: i64) -> Self {
        Self {
            time: bar_time,
            open: tick.price,
            high: tick.price,
            low: tick.price,
            close: tick.price,
            volume: tick.volume,
            vwap: Some(tick.price),
            trade_count: None,
            up_volume: None,
            down_volume: None,
        }
    }

    /// Merge a tick into this bar. Updates high, low, close, volume, and
    /// VWAP: `vwap_new = (vwap_old * vol_old + price * size) / (vol_old + size)`.
    ///
    /// Open and time are untouched — they belong to the first tick in the period.
    pub fn merge_tick(&mut self, tick: &Tick) {
        self.high = self.high.max(tick.price);
        self.low = self.low.min(tick.price);
        self.close = tick.price;
        let prev = self.vwap.unwrap_or(tick.price);
        if let Some(vwap) = weighted(prev, self.volume, tick.price, tick.volume) {
            self.vwap = Some(vwap);
        }
        self.volume += tick.volume;
        self.trade_count = None;
        self.up_volume = None;
        self.down_volume = None;
    }

    /// Merge another bar into this one. Used for LOD aggregation
    /// (e.g. merging 1min bars into a 5min bar).
    ///
    /// VWAP is re-aggregated using the weighted-sum formula:
    /// `vwap_new = (vwap_a * vol_a + vwap_b * vol_b) / (vol_a + vol_b)`.
    /// If either bar lacks VWAP, the merged result is `None` — we don't
    /// fabricate a weighted average from incomplete information. The count
    /// and the up and down volume sum the same way: only where both bars
    /// state them.
    pub fn merge_bar(&mut self, other: &OHLCV) {
        debug_assert!(
            other.time >= self.time,
            "merge_bar: other bar precedes self"
        );
        self.high = self.high.max(other.high);
        self.low = self.low.min(other.low);
        self.close = other.close;
        self.vwap = match (self.vwap, other.vwap) {
            (Some(a), Some(b)) => weighted(a, self.volume, b, other.volume),
            _ => None,
        };
        self.volume += other.volume;
        self.trade_count = sum(self.trade_count, other.trade_count);
        self.up_volume = sum(self.up_volume, other.up_volume);
        self.down_volume = sum(self.down_volume, other.down_volume);
    }

    /// True if the OHLC relationships are internally consistent.
    ///
    /// Invariants (high school options-chain definition of OHLC): open,
    /// close must both sit between low and high, and volume is
    /// non-negative. Does NOT check timestamp alignment — use
    /// `is_canonical(tf)` for that.
    pub fn is_structurally_valid(&self) -> bool {
        self.low <= self.high
            && self.low <= self.open
            && self.open <= self.high
            && self.low <= self.close
            && self.close <= self.high
            && self.volume >= Decimal::ZERO
    }
}

/// A streaming tick — a single trade event.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Tick {
    pub time: i64,
    pub price: Decimal,
    pub volume: Decimal,
}

/// Base time unit for arbitrary-multiple timeframes (`Timeframe::Multi`).
///
/// Used when a user requests a non-canonical period like `5s`, `2m`, `7m`, `2h`,
/// `12h`, `2D`, `3D`, `2W`, `3M`, `6M`, `2Y`. Each variant is exactly one
/// dxFeed period type and has a stable suffix for both display (`"D"`,
/// uppercase) and the dxFeed wire format
/// (`"d"`, lowercase per dxFeed Aggregation Periods spec).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[non_exhaustive]
pub enum BaseUnit {
    Second,
    Minute,
    Hour,
    Day,
    Week,
    Month,
    Year,
}

impl BaseUnit {
    /// User-facing single-character suffix (D/W/M/Y
    /// uppercase for calendar periods, s/m/h lowercase for sub-daily).
    pub const fn suffix(self) -> &'static str {
        match self {
            BaseUnit::Second => "s",
            BaseUnit::Minute => "m",
            BaseUnit::Hour => "h",
            BaseUnit::Day => "D",
            BaseUnit::Week => "W",
            BaseUnit::Month => "M",
            BaseUnit::Year => "Y",
        }
    }

    /// dxFeed wire-format suffix (lowercase per dxFeed Aggregation Periods spec;
    /// `mo` for month so it doesn't collide with `m` for minute).
    pub const fn dxfeed_suffix(self) -> &'static str {
        match self {
            BaseUnit::Second => "s",
            BaseUnit::Minute => "m",
            BaseUnit::Hour => "h",
            BaseUnit::Day => "d",
            BaseUnit::Week => "w",
            BaseUnit::Month => "mo",
            BaseUnit::Year => "y",
        }
    }

    /// Approximate seconds per unit. Month/Year are calendar-variable —
    /// the value here is used for ordering and rough duration math only;
    /// authoritative period boundaries come from `bar_start` which uses
    /// calendar arithmetic.
    pub const fn seconds(self) -> i64 {
        match self {
            BaseUnit::Second => 1,
            BaseUnit::Minute => 60,
            BaseUnit::Hour => 3600,
            BaseUnit::Day => 86_400,
            BaseUnit::Week => 604_800,
            BaseUnit::Month => 2_592_000, // ≈30 days
            BaseUnit::Year => 31_536_000, // ≈365 days
        }
    }
}

/// [`Timeframe::from_word`]'s grammar in one line, for a refusal to name.
pub const INTERVAL_WORDS: &str = "Ns seconds (1-59), Nm minutes (1-1439, no whole hour), Nh (1-24), D or ND (2-365), W or NW (2-52), M or NM (2-12), Y";

/// Canonical timeframes for LOD aggregation.
/// 1-second is the lowest persisted granularity.
///
/// Named variants are the 11 canonical LOD levels users see most often.
/// `Multi { count, unit }` covers every other positive-integer multiple of a
/// `BaseUnit` (`5s`, `2m`, `7m`, `2h`, `12h`, `2D`, `3W`, `6M`, `2Y`, …) — see
/// `Timeframe::multi` for the canonicalizing constructor that ensures
/// `multi(1, Minute)` returns `OneMinute` (single canonical representation).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Timeframe {
    OneSecond,
    OneMinute,
    FiveMinute,
    FifteenMinute,
    ThirtyMinute,
    OneHour,
    FourHour,
    Daily,
    Weekly,
    Monthly,
    Yearly,
    /// Arbitrary-multiple timeframe. Construct via `Timeframe::multi(count, unit)`
    /// to ensure canonicalization (single representation for the named-variant cases).
    Multi {
        count: u16,
        unit: BaseUnit,
    },
}

/// Price-adjustment basis requested from a historical-data provider.
///
/// The pipeline persists `SplitSpinoff` (splits + spin-offs applied, cash
/// dividends NOT). `Raw` (unadjusted prints) and `Split` (split-only) exist so the
/// pre-2016 boundary re-adjustment can recover the authoritative cumulative
/// corporate-action factor `F_auth = split_close / raw_close` at a shared
/// anchor bar — same bar, two bases, so there is zero market-move confound.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Adjustment {
    /// Unadjusted prints exactly as traded.
    Raw,
    /// Split-adjusted only (no spin-off, no dividend).
    Split,
    /// Splits + spin-offs applied; cash dividends NOT. The pipeline's
    /// persisted basis.
    SplitSpinoff,
    /// Splits + spin-offs + cash dividends all applied (a provider's fully
    /// dividend-adjusted basis, applied at the source).
    /// Used by the `div_adjusted_bars_fetcher` 2016+ base build to source
    /// adjusted OHLC directly from the provider instead of recomputing it via
    /// `dividend_factor_curve`.
    SplitDividendSpinoff,
}

/// The 11 canonical LOD levels, ordered from finest to coarsest.
pub const CANONICAL_TIMEFRAMES: [Timeframe; 11] = [
    Timeframe::OneSecond,
    Timeframe::OneMinute,
    Timeframe::FiveMinute,
    Timeframe::FifteenMinute,
    Timeframe::ThirtyMinute,
    Timeframe::OneHour,
    Timeframe::FourHour,
    Timeframe::Daily,
    Timeframe::Weekly,
    Timeframe::Monthly,
    Timeframe::Yearly,
];

impl Timeframe {
    /// Duration of one bar in seconds.
    ///
    /// For Month/Year multiples, the returned value is an approximation
    /// (30/365 days). Authoritative period boundaries come from `bar_start`
    /// which uses calendar arithmetic.
    pub fn seconds(&self) -> i64 {
        match self {
            Self::OneSecond => 1,
            Self::OneMinute => 60,
            Self::FiveMinute => 300,
            Self::FifteenMinute => 900,
            Self::ThirtyMinute => 1800,
            Self::OneHour => 3600,
            Self::FourHour => 14400,
            Self::Daily => 86400,
            Self::Weekly => 604800,
            Self::Monthly => 2592000,
            Self::Yearly => 31536000,
            Self::Multi { count, unit } => *count as i64 * unit.seconds(),
        }
    }

    /// True iff this timeframe spans a period shorter than a full trading day.
    ///
    /// Intraday bars (1s … 4h, and `Multi` variants with a sub-day unit) have
    /// a timestamp that falls inside a specific session — 09:35 ET, 14:00 ET,
    /// etc. — so session filters (ETH, RTH) are meaningful for them.
    ///
    /// Daily+ bars (D / W / M / Y and `Multi` variants with Day+ units) have
    /// a canonical UTC-midnight anchor that is a *label*, not a clock time.
    /// Applying a session-hour filter to them is a category error: UTC
    /// midnight maps to 20:00 ET in EDT (excluded) but 19:00 ET in EST
    /// (included), causing DST-dependent silent data loss in streaming
    /// and REST daily paths. Each provider's streaming and REST daily path guards its ETH filter on this method.
    pub const fn is_intraday(&self) -> bool {
        match self {
            Self::OneSecond
            | Self::OneMinute
            | Self::FiveMinute
            | Self::FifteenMinute
            | Self::ThirtyMinute
            | Self::OneHour
            | Self::FourHour => true,
            Self::Daily | Self::Weekly | Self::Monthly | Self::Yearly => false,
            Self::Multi { unit, .. } => {
                matches!(unit, BaseUnit::Second | BaseUnit::Minute | BaseUnit::Hour)
            }
        }
    }

    /// Construct a `Timeframe` from a count and base unit, canonicalizing
    /// to one of the named variants when the (count, unit) pair matches.
    /// Use this in preference to building `Multi { .. }` directly so that
    /// equality and pattern-matching against named variants works.
    ///
    /// Examples:
    /// - `Timeframe::multi(1, BaseUnit::Minute) == Timeframe::OneMinute`
    /// - `Timeframe::multi(5, BaseUnit::Minute) == Timeframe::FiveMinute`
    /// - `Timeframe::multi(2, BaseUnit::Minute) == Timeframe::Multi { count: 2, unit: BaseUnit::Minute }`
    pub const fn multi(count: u16, unit: BaseUnit) -> Self {
        match (count, unit) {
            (1, BaseUnit::Second) => Self::OneSecond,
            (1, BaseUnit::Minute) => Self::OneMinute,
            (5, BaseUnit::Minute) => Self::FiveMinute,
            (15, BaseUnit::Minute) => Self::FifteenMinute,
            (30, BaseUnit::Minute) => Self::ThirtyMinute,
            (1, BaseUnit::Hour) => Self::OneHour,
            (4, BaseUnit::Hour) => Self::FourHour,
            (1, BaseUnit::Day) => Self::Daily,
            (1, BaseUnit::Week) => Self::Weekly,
            (1, BaseUnit::Month) => Self::Monthly,
            (1, BaseUnit::Year) => Self::Yearly,
            _ => Self::Multi { count, unit },
        }
    }

    /// An interval word, down to the second, in [`Display`](std::fmt::Display)'s
    /// spelling and no other (`7` or `1D` is `None`, `7m` and `D` are not):
    /// `Ns` seconds (1-59, a whole minute is no word), `Nm` minutes (1-1440, a
    /// whole hour reads as hours), `Nh` hours (1-24), `ND` days (1-365), `NW`
    /// weeks (1-52), `NM` months (1-12), `N` omitted on `D`/`W`/`M` meaning 1,
    /// and Taji's `Y`. Lowercase `m` is minutes, uppercase `M` months; the
    /// interval box's uppercase `S`, ticks (`T`) and ranges (`R`) are `None`.
    /// The limits are the largest counts the interval box takes.
    pub fn from_word(word: &str) -> Option<Self> {
        Self::parse_word(word).filter(|tf| tf.to_string() == word)
    }

    /// The grammar alone: [`from_word`](Self::from_word) also holds the word to
    /// `Display`'s spelling of what it reads (`60m` is `1h`, `1D` is `D`).
    fn parse_word(word: &str) -> Option<Self> {
        if word == "Y" {
            return Some(Self::Yearly);
        }
        let split = word
            .find(|c: char| !c.is_ascii_digit())
            .unwrap_or(word.len());
        let (digits, suffix) = word.split_at(split);
        if digits.is_empty() && suffix.is_empty() {
            return None;
        }
        let count: u32 = if digits.is_empty() {
            1
        } else {
            digits.parse().ok()?
        };
        let (unit, max) = match suffix {
            "s" if !digits.is_empty() => (BaseUnit::Second, 59),
            "m" if !digits.is_empty() => (BaseUnit::Minute, 1440),
            "h" if !digits.is_empty() => (BaseUnit::Hour, 24),
            "D" => (BaseUnit::Day, 365),
            "W" => (BaseUnit::Week, 52),
            "M" => (BaseUnit::Month, 12),
            _ => return None,
        };
        if !(1..=max).contains(&count) {
            return None;
        }
        let count = u16::try_from(count).ok()?;
        Some(match unit {
            BaseUnit::Minute if count % 60 == 0 => Self::multi(count / 60, BaseUnit::Hour),
            unit => Self::multi(count, unit),
        })
    }
}

impl Serialize for Timeframe {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for Timeframe {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let word = <std::borrow::Cow<'de, str>>::deserialize(d)?;
        Self::from_word(&word).ok_or_else(|| {
            serde::de::Error::custom(format!("timeframe {word:?}: {INTERVAL_WORDS}"))
        })
    }
}

impl std::fmt::Display for Timeframe {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::OneSecond => f.write_str("1s"),
            Self::OneMinute => f.write_str("1m"),
            Self::FiveMinute => f.write_str("5m"),
            Self::FifteenMinute => f.write_str("15m"),
            Self::ThirtyMinute => f.write_str("30m"),
            Self::OneHour => f.write_str("1h"),
            Self::FourHour => f.write_str("4h"),
            Self::Daily => f.write_str("D"),
            Self::Weekly => f.write_str("W"),
            Self::Monthly => f.write_str("M"),
            Self::Yearly => f.write_str("Y"),
            Self::Multi { count, unit } => write!(f, "{}{}", count, unit.suffix()),
        }
    }
}

/// A frozen historical time window — UTC seconds, inclusive on both ends.
///
/// The canonical "this pane shows [start, end], frozen" vocabulary, shared by
/// every layer that names a frozen evidence pane: `taji-chart`'s
/// `ChartBinding.window` (where it joins the binding identity AND its
/// `key()`, so live→frozen and frozen→frozen rebinds mechanically regress the
/// skeleton — no-stale-reveal by construction), `taji-chart-objects`'
/// `PaneViewSnapshot.window` (so checkpoint restore rebinds frozen panes
/// faithfully), and the agent tool DTOs. One type everywhere — the
/// `DeskId`/`TurnId` precedent; defining per-crate twins would invite
/// mapping drift at every seam.
///
/// The contract is **source-agnostic**: "load the authoritative bars for this
/// range", whatever store serves them.
///
/// Serialized snake_case (`start_utc` / `end_utc`) — the agent wire shape and
/// the boundary-snapshot vocabulary agree by construction.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct HistoricalWindow {
    /// Window start, UTC seconds (inclusive).
    pub start_utc: i64,
    /// Window end, UTC seconds (inclusive). Always ≥ `start_utc` for windows
    /// admitted through the agent ingest gate; constructors do not enforce it
    /// (defensive consumers normalize).
    pub end_utc: i64,
}

impl HistoricalWindow {
    #[must_use]
    pub fn new(start_utc: i64, end_utc: i64) -> Self {
        Self { start_utc, end_utc }
    }

    /// Window length in seconds (saturating; an inverted window reads 0).
    #[must_use]
    pub fn len_secs(&self) -> i64 {
        (self.end_utc - self.start_utc).max(0)
    }
}

/// A metered bar snapshot pushed from server to client.
/// Full OHLCV replacement — dropped updates are harmless (self-healing).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BarSnapshot {
    pub symbol: String,
    pub timeframe: Timeframe,
    pub bar: OHLCV,
    /// true = bar is finalized (append to history). false = bar is in-progress (overwrite current).
    pub is_closed: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(v: f64) -> Decimal {
        crate::px::from_f64(v).unwrap()
    }

    /// A bar's ticks weigh its vwap unrounded; the `DEC` write rounds it once
    /// (2.3333333333). f64 gave 2.3333333333333335; rounding every tick gave
    /// 2.3333333334.
    #[test]
    fn ticks_weigh_the_vwap_unrounded() {
        let tick = |price: i64| Tick {
            time: 0,
            price: Decimal::from(price),
            volume: Decimal::from(price),
        };
        let mut bar = OHLCV::from_tick(&tick(1), 0);
        bar.merge_tick(&tick(2));
        bar.merge_tick(&tick(3));
        assert_eq!(
            bar.vwap.map(|vwap| vwap.round_dp(10)),
            Some(Decimal::new(23_333_333_333, 10))
        );
    }

    /// Serde and `Display` speak one word set: `D` and `7m` round-trip, `1D`
    /// and `7` are none.
    #[test]
    fn serde_words_are_the_display_words() {
        for tf in CANONICAL_TIMEFRAMES
            .into_iter()
            .chain([2, 7, 90].map(|count| Timeframe::multi(count, BaseUnit::Minute)))
            .chain([
                Timeframe::multi(3, BaseUnit::Hour),
                Timeframe::multi(2, BaseUnit::Day),
            ])
        {
            let word = serde_json::to_value(tf).unwrap();
            assert_eq!(word, serde_json::json!(tf.to_string()));
            assert_eq!(serde_json::from_value::<Timeframe>(word).unwrap(), tf);
        }
        for word in ["7m", "3h", "2D", "D"] {
            let tf: Timeframe = serde_json::from_str(&format!("\"{word}\"")).unwrap();
            assert_eq!(serde_json::to_string(&tf).unwrap(), format!("\"{word}\""));
        }
        for refused in ["7", "1D", "3H", "1Y", "1W", "1M", "60m", "1d"] {
            let err = serde_json::from_value::<Timeframe>(serde_json::json!(refused));
            assert!(
                err.unwrap_err().to_string().contains(INTERVAL_WORDS),
                "{refused}"
            );
        }
    }

    #[test]
    fn from_word_reads_display_words_only() {
        let word = |w: &str| Timeframe::from_word(w).map(|tf| tf.to_string());
        for w in [
            "1m", "7m", "4h", "3h", "24h", "D", "2D", "365D", "W", "2W", "M", "3M", "12M", "Y",
        ] {
            assert_eq!(word(w).as_deref(), Some(w), "{w}");
        }
        for w in [
            "7", "60", "240", "1440", "3H", "1D", "1W", "1M", "1Y", "1d", "60m", "1440m", "30S",
            "S", "1T", "10R", "", "0", "0m", "1441m", "25h", "366D", "53W", "13M", "2Y", "h", "1x",
            " 5m",
        ] {
            assert_eq!(word(w), None, "{w}");
        }
    }

    /// `Ns` reads 1 to 59 seconds, lowercase; a whole minute, `0s` and the
    /// interval box's uppercase `S` are none.
    #[test]
    fn from_word_reads_seconds() {
        for n in 1..=59 {
            let word = format!("{n}s");
            let tf = Timeframe::from_word(&word).expect(&word);
            assert_eq!(tf.to_string(), word);
            assert_eq!(tf.seconds(), i64::from(n));
            assert!(tf.is_intraday(), "{word}");
            let json = serde_json::to_value(tf).unwrap();
            assert_eq!(serde_json::from_value::<Timeframe>(json).unwrap(), tf);
        }
        assert_eq!(
            Timeframe::from_word("1s"),
            Some(Timeframe::multi(1, BaseUnit::Second))
        );
        assert_eq!(Timeframe::from_word("1s"), Some(Timeframe::OneSecond));
        assert_eq!(CANONICAL_TIMEFRAMES[0], Timeframe::OneSecond);
        for w in ["0s", "60s", "90s", "S", "s", "1S", "5S", "05s"] {
            assert_eq!(Timeframe::from_word(w), None, "{w}");
        }
    }

    #[test]
    fn is_intraday_classifies_named_variants() {
        assert!(Timeframe::OneMinute.is_intraday());
        assert!(Timeframe::FiveMinute.is_intraday());
        assert!(Timeframe::FifteenMinute.is_intraday());
        assert!(Timeframe::ThirtyMinute.is_intraday());
        assert!(Timeframe::OneHour.is_intraday());
        assert!(Timeframe::FourHour.is_intraday());
        assert!(!Timeframe::Daily.is_intraday());
        assert!(!Timeframe::Weekly.is_intraday());
        assert!(!Timeframe::Monthly.is_intraday());
        assert!(!Timeframe::Yearly.is_intraday());
    }

    #[test]
    fn is_intraday_classifies_multi_variants_by_unit() {
        // Sub-day units are intraday regardless of count.
        assert!(
            Timeframe::Multi {
                count: 2,
                unit: BaseUnit::Minute
            }
            .is_intraday()
        );
        assert!(
            Timeframe::Multi {
                count: 7,
                unit: BaseUnit::Minute
            }
            .is_intraday()
        );
        assert!(
            Timeframe::Multi {
                count: 3,
                unit: BaseUnit::Hour
            }
            .is_intraday()
        );
        // Day+ units are NOT intraday — UTC-midnight anchors are labels, not times.
        assert!(
            !Timeframe::Multi {
                count: 2,
                unit: BaseUnit::Day
            }
            .is_intraday()
        );
        assert!(
            !Timeframe::Multi {
                count: 3,
                unit: BaseUnit::Week
            }
            .is_intraday()
        );
        assert!(
            !Timeframe::Multi {
                count: 6,
                unit: BaseUnit::Month
            }
            .is_intraday()
        );
        assert!(
            !Timeframe::Multi {
                count: 2,
                unit: BaseUnit::Year
            }
            .is_intraday()
        );
    }

    #[test]
    fn ohlcv_from_tick() {
        let tick = Tick {
            time: 1000,
            price: d(185.50),
            volume: d(100.0),
        };
        let bar = OHLCV::from_tick(&tick, 960); // bar_time = period start
        assert_eq!(bar.time, 960);
        assert_eq!(bar.open, d(185.50));
        assert_eq!(bar.high, d(185.50));
        assert_eq!(bar.low, d(185.50));
        assert_eq!(bar.close, d(185.50));
        assert_eq!(bar.volume, d(100.0));
        assert_eq!(bar.vwap, Some(d(185.50))); // single tick = price
    }

    #[test]
    fn ohlcv_merge_tick_updates_high() {
        let mut bar = OHLCV {
            time: 960,
            open: d(185.00),
            high: d(185.50),
            low: d(184.80),
            close: d(185.30),
            volume: d(500.0),
            vwap: Some(d(185.20)),
            ..OHLCV::default()
        };
        let tick = Tick {
            time: 970,
            price: d(186.00),
            volume: d(50.0),
        };
        bar.merge_tick(&tick);

        assert_eq!(bar.open, d(185.00)); // unchanged
        assert_eq!(bar.time, 960); // unchanged
        assert_eq!(bar.high, d(186.00)); // updated
        assert_eq!(bar.low, d(184.80)); // unchanged
        assert_eq!(bar.close, d(186.00));
        assert_eq!(bar.volume, d(550.0));
        // (185.20 * 500 + 186.00 * 50) / 550 = 101900 / 550, to 10 places.
        assert_eq!(
            bar.vwap.map(|vwap| vwap.round_dp(10)),
            Some(d(185.2727272727))
        );
    }

    #[test]
    fn ohlcv_merge_tick_updates_low() {
        let mut bar = OHLCV {
            time: 960,
            open: d(185.00),
            high: d(185.50),
            low: d(184.80),
            close: d(185.30),
            volume: d(500.0),
            vwap: Some(d(185.10)),
            ..OHLCV::default()
        };
        let tick = Tick {
            time: 975,
            price: d(184.50),
            volume: d(30.0),
        };
        bar.merge_tick(&tick);

        assert_eq!(bar.high, d(185.50)); // unchanged
        assert_eq!(bar.low, d(184.50)); // updated
        assert_eq!(bar.close, d(184.50));
        assert_eq!(bar.volume, d(530.0));
        assert!(bar.vwap.is_some());
    }

    #[test]
    fn ohlcv_merge_tick_vwap_none_bar() {
        // A bar with no source vwap: prev_pv falls back to tick.price * 0 = 0.
        let mut bar = OHLCV {
            time: 960,
            open: d(185.00),
            high: d(185.50),
            low: d(184.80),
            close: d(185.30),
            volume: d(500.0),
            vwap: None,
            ..OHLCV::default()
        };
        let tick = Tick {
            time: 970,
            price: d(186.00),
            volume: d(50.0),
        };
        bar.merge_tick(&tick);
        // unwrap_or(tick.price) means prev_pv = 186.00 * 500 (fallback)
        assert!(bar.vwap.is_some());
    }

    #[test]
    fn ohlcv_merge_bar() {
        let mut bar = OHLCV {
            time: 0,
            open: d(100.0),
            high: d(110.0),
            low: d(95.0),
            close: d(105.0),
            volume: d(1000.0),
            vwap: Some(d(102.0)),
            ..OHLCV::default()
        };
        let other = OHLCV {
            time: 60,
            open: d(105.0),
            high: d(112.0),
            low: d(98.0),
            close: d(108.0),
            volume: d(800.0),
            vwap: Some(d(106.0)),
            ..OHLCV::default()
        };
        bar.merge_bar(&other);

        assert_eq!(bar.open, d(100.0)); // unchanged (first bar's open)
        assert_eq!(bar.high, d(112.0)); // max
        assert_eq!(bar.low, d(95.0)); // min
        assert_eq!(bar.close, d(108.0)); // last bar's close
        assert_eq!(bar.volume, d(1800.0)); // sum
        // (102.0 * 1000 + 106.0 * 800) / 1800 = 186800 / 1800, to 10 places.
        assert_eq!(
            bar.vwap.map(|vwap| vwap.round_dp(10)),
            Some(d(103.7777777778))
        );
    }

    #[test]
    fn ohlcv_merge_bar_none_poisons_vwap() {
        let mut bar = OHLCV {
            time: 0,
            open: d(100.0),
            high: d(110.0),
            low: d(95.0),
            close: d(105.0),
            volume: d(1000.0),
            vwap: Some(d(102.0)),
            ..OHLCV::default()
        };
        let other = OHLCV {
            time: 60,
            open: d(105.0),
            high: d(112.0),
            low: d(98.0),
            close: d(108.0),
            volume: d(800.0),
            vwap: None, // no vwap for second bar
            ..OHLCV::default()
        };
        bar.merge_bar(&other);
        assert_eq!(bar.vwap, None); // any None poisons the merged result
    }

    #[test]
    fn ohlcv_merge_bar_sums_counts() {
        let stated = |time, n, up, down| OHLCV {
            time,
            trade_count: n,
            up_volume: up,
            down_volume: down,
            ..OHLCV::default()
        };
        let mut bar = stated(0, Some(d(10.0)), Some(d(60.0)), Some(d(40.0)));
        bar.merge_bar(&stated(60, Some(d(5.0)), Some(d(30.0)), Some(d(20.0))));
        assert_eq!(bar.trade_count, Some(d(15.0)));
        assert_eq!(bar.up_volume, Some(d(90.0)));
        assert_eq!(bar.down_volume, Some(d(60.0)));

        bar.merge_bar(&stated(120, None, Some(d(1.0)), None));
        assert_eq!(bar.trade_count, None);
        assert_eq!(bar.up_volume, Some(d(91.0)));
        assert_eq!(bar.down_volume, None);

        let mut bar = stated(0, Some(d(10.0)), Some(d(60.0)), Some(d(40.0)));
        bar.merge_tick(&Tick {
            time: 1,
            price: d(1.0),
            volume: d(1.0),
        });
        assert_eq!(
            (bar.trade_count, bar.up_volume, bar.down_volume),
            (None, None, None)
        );
    }

    #[test]
    fn timeframe_seconds() {
        assert_eq!(Timeframe::OneMinute.seconds(), 60);
        assert_eq!(Timeframe::FiveMinute.seconds(), 300);
        assert_eq!(Timeframe::FifteenMinute.seconds(), 900);
        assert_eq!(Timeframe::OneHour.seconds(), 3600);
        assert_eq!(Timeframe::FourHour.seconds(), 14400);
        assert_eq!(Timeframe::Daily.seconds(), 86400);
        assert_eq!(Timeframe::Weekly.seconds(), 604800);
        assert_eq!(Timeframe::Monthly.seconds(), 2592000);
    }

    #[test]
    fn canonical_timeframes_ordered() {
        for window in CANONICAL_TIMEFRAMES.windows(2) {
            assert!(window[0].seconds() < window[1].seconds());
        }
    }

    #[test]
    fn bar_snapshot_serialization_roundtrip() {
        let snapshot = BarSnapshot {
            symbol: "RKLB".to_string(),
            timeframe: Timeframe::OneMinute,
            bar: OHLCV {
                time: 1000,
                open: d(10.0),
                high: d(11.0),
                low: d(9.0),
                close: d(10.5),
                volume: d(100.0),
                vwap: Some(d(10.3)),
                ..OHLCV::default()
            },
            is_closed: false,
        };
        let json = serde_json::to_string(&snapshot).unwrap();
        let deserialized: BarSnapshot = serde_json::from_str(&json).unwrap();
        assert_eq!(deserialized.symbol, "RKLB");
        assert_eq!(deserialized.timeframe, Timeframe::OneMinute);
        assert!(!deserialized.is_closed);
        assert_eq!(deserialized.bar, snapshot.bar);
        assert!(json.contains(r#""close":"10.5""#), "{json}");
    }

    #[test]
    fn timeframe_display() {
        assert_eq!(Timeframe::OneMinute.to_string(), "1m");
        assert_eq!(Timeframe::FiveMinute.to_string(), "5m");
        assert_eq!(Timeframe::FifteenMinute.to_string(), "15m");
        assert_eq!(Timeframe::OneHour.to_string(), "1h");
        assert_eq!(Timeframe::FourHour.to_string(), "4h");
        assert_eq!(Timeframe::Daily.to_string(), "D");
        assert_eq!(Timeframe::Weekly.to_string(), "W");
        assert_eq!(Timeframe::Monthly.to_string(), "M");
    }

    #[test]
    fn multi_constructor_canonicalizes_named_variants() {
        assert_eq!(Timeframe::multi(1, BaseUnit::Minute), Timeframe::OneMinute);
        assert_eq!(Timeframe::multi(5, BaseUnit::Minute), Timeframe::FiveMinute);
        assert_eq!(
            Timeframe::multi(15, BaseUnit::Minute),
            Timeframe::FifteenMinute
        );
        assert_eq!(
            Timeframe::multi(30, BaseUnit::Minute),
            Timeframe::ThirtyMinute
        );
        assert_eq!(Timeframe::multi(1, BaseUnit::Hour), Timeframe::OneHour);
        assert_eq!(Timeframe::multi(4, BaseUnit::Hour), Timeframe::FourHour);
        assert_eq!(Timeframe::multi(1, BaseUnit::Day), Timeframe::Daily);
        assert_eq!(Timeframe::multi(1, BaseUnit::Week), Timeframe::Weekly);
        assert_eq!(Timeframe::multi(1, BaseUnit::Month), Timeframe::Monthly);
        assert_eq!(Timeframe::multi(1, BaseUnit::Year), Timeframe::Yearly);
    }

    #[test]
    fn multi_constructor_returns_multi_for_non_canonical() {
        assert_eq!(
            Timeframe::multi(2, BaseUnit::Minute),
            Timeframe::Multi {
                count: 2,
                unit: BaseUnit::Minute
            }
        );
        assert_eq!(
            Timeframe::multi(7, BaseUnit::Minute),
            Timeframe::Multi {
                count: 7,
                unit: BaseUnit::Minute
            }
        );
        assert_eq!(
            Timeframe::multi(2, BaseUnit::Hour),
            Timeframe::Multi {
                count: 2,
                unit: BaseUnit::Hour
            }
        );
        assert_eq!(
            Timeframe::multi(2, BaseUnit::Day),
            Timeframe::Multi {
                count: 2,
                unit: BaseUnit::Day
            }
        );
        assert_eq!(
            Timeframe::multi(3, BaseUnit::Week),
            Timeframe::Multi {
                count: 3,
                unit: BaseUnit::Week
            }
        );
        assert_eq!(
            Timeframe::multi(6, BaseUnit::Month),
            Timeframe::Multi {
                count: 6,
                unit: BaseUnit::Month
            }
        );
        assert_eq!(
            Timeframe::multi(2, BaseUnit::Year),
            Timeframe::Multi {
                count: 2,
                unit: BaseUnit::Year
            }
        );
    }

    #[test]
    fn multi_seconds_uses_unit_seconds() {
        assert_eq!(Timeframe::multi(2, BaseUnit::Minute).seconds(), 120);
        assert_eq!(Timeframe::multi(7, BaseUnit::Minute).seconds(), 420);
        assert_eq!(Timeframe::multi(2, BaseUnit::Hour).seconds(), 7200);
        assert_eq!(Timeframe::multi(2, BaseUnit::Day).seconds(), 172_800);
    }

    #[test]
    fn multi_display_round_trip_format() {
        // Sub-daily uses lowercase suffix.
        assert_eq!(Timeframe::multi(2, BaseUnit::Minute).to_string(), "2m");
        assert_eq!(Timeframe::multi(7, BaseUnit::Minute).to_string(), "7m");
        assert_eq!(Timeframe::multi(2, BaseUnit::Hour).to_string(), "2h");
        assert_eq!(Timeframe::multi(12, BaseUnit::Hour).to_string(), "12h");
        // Calendar uses uppercase suffix.
        assert_eq!(Timeframe::multi(2, BaseUnit::Day).to_string(), "2D");
        assert_eq!(Timeframe::multi(3, BaseUnit::Week).to_string(), "3W");
        assert_eq!(Timeframe::multi(6, BaseUnit::Month).to_string(), "6M");
        assert_eq!(Timeframe::multi(2, BaseUnit::Year).to_string(), "2Y");
    }

    #[test]
    fn base_unit_dxfeed_suffix_distinguishes_minute_from_month() {
        assert_eq!(BaseUnit::Minute.dxfeed_suffix(), "m");
        assert_eq!(BaseUnit::Month.dxfeed_suffix(), "mo");
    }
}
