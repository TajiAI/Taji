//! Bar decoding and the `GetBars` request builder.
//!
//! # `deny_unknown_fields` does not belong on a vendor envelope
//!
//! The "no silent defaults" rule was written for **persisted repo structs**, where a
//! field we own going missing means a silently wrong answer in our own data. A
//! third-party wire is a different contract in both directions:
//!
//! - **Additive vendor change** -- TradeStation adds a field. Under
//!   `deny_unknown_fields` that hard-fails every deserialize, i.e. it takes a live
//!   money-path session down on a change that costs us nothing. Rejected.
//! - **Missing required field** -- a bar arrives with no `Close`. That must still
//!   fail loudly, and it does: no field here carries `#[serde(default)]`, so serde
//!   refuses the record.
//!
//! The split is deliberate and is the answer risk 12 asked for: **tolerate
//! additions, refuse omissions.**
//!
//! # The wire is string-typed where you least expect it
//!
//! Prices and volumes arrive as JSON **strings** (`"20010.5"`, `"500"`) while tick
//! counts arrive as **numbers** (`500`). Both forms are accepted for the numeric
//! fields rather than pinned to whichever one today's capture showed, because the
//! cost of being wrong is a hard parse failure on a live feed and the cost of
//! being permissive here is nil -- the value is still validated as a number.
//!
//! # Daily bars
//!
//! [`Bar::from_json`] and [`decode_bars_response`] handle a daily response
//! body the same way they handle a minute one -- the `Bar` shape is
//! identical (see the struct docs below); only the stamp-conversion seam
//! differs, and that difference lives in `stamp` (`stamp::to_archive`
//! for `Unit::Minute`, `stamp::daily_archive_ts` for `Unit::Daily`). Three
//! fields the documented Bar schema marks differently for a daily/index
//! response than for a futures minute:
//!
//! - **`OpenInterest`** -- futures/options only. This struct has no field for
//!   it, so a response that omits it entirely -- as a `$SPX.X`/`$VIX1D.X`
//!   daily bar will -- decodes the same.
//! - **`IsRealtime`** -- documented **optional**. Every minute capture
//!   carries it (see [`Phase`]'s doc: measured `false` on 400 replayed
//!   frames, `true` on every live one); a daily bar may not.
//!   `RawBar::is_realtime` is `Option<bool>`; see its doc for why the
//!   missing case maps to [`Phase::Replay`].
//! - **`UnchangedTicks`/`UnchangedVolume`** -- documented deprecated,
//!   always zero. Never decoded here.
//!
//! The `$SPX.X`/`$VIX1D.X` daily fixtures this decode path is tested against
//! are hand-built from the documented Bar shape; they prove the decode
//! arithmetic, not the wire. `unit=Daily` with `firstdate`/`lastdate` has been
//! fetched live (`CLM26`); the measurement is in `stamp::daily_window_bounds`.

use chrono::{DateTime, Utc};
use rust_decimal::Decimal;
use serde::Deserialize;

use crate::error::{Result, TsError};
use crate::stamp::{self, BarUnit, Unit};

/// Whether the bar is final.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BarStatus {
    /// The interval has closed. **The only status that may be treated as final.**
    Closed,
    /// Still forming. Its close will change.
    Open,
}

/// Where the bar came from: the replayed history burst, or the live feed.
///
/// Derived from `IsRealtime`, which measurement showed to be a *total* oracle --
/// false on every one of 400 replayed frames across two connects, true on every
/// live one. `IsEndOfHistory` marks only the single last history frame and would
/// misclassify the other 199.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    Replay,
    Live,
}

/// The raw vendor record. Crate-private on purpose: nothing outside this module
/// may hold a bar whose timestamp is still in vendor convention.
#[derive(Debug, Deserialize)]
struct RawBar {
    #[serde(rename = "TimeStamp")]
    time_stamp: String,
    /// A JSON number or its text: a text exact, a number to 15 digits.
    #[serde(rename = "Open")]
    open: Decimal,
    #[serde(rename = "High")]
    high: Decimal,
    #[serde(rename = "Low")]
    low: Decimal,
    #[serde(rename = "Close")]
    close: Decimal,
    #[serde(rename = "TotalVolume")]
    total_volume: Decimal,
    /// Absent on a bar the vendor states no tick split for.
    #[serde(rename = "TotalTicks")]
    total_ticks: Option<Decimal>,
    #[serde(rename = "UpVolume")]
    up_volume: Option<Decimal>,
    #[serde(rename = "DownVolume")]
    down_volume: Option<Decimal>,
    #[serde(rename = "BarStatus")]
    bar_status: String,
    /// **Documented optional** on the vendor's own Bar schema, not a field
    /// this crate has ever seen absent on a *minute* capture -- every
    /// capture carries it, always `false` (a REST
    /// poll is never a live push; see [`Phase`]'s doc). It genuinely is
    /// absent on daily bars, and there is no daily
    /// live-stream path in this crate (`barstream`/`reconnect` only ever
    /// build `BarUnit::one_minute()`) to make "was this pushed live" a
    /// meaningful question for a historical REST pull in the first place.
    /// `None` -> [`Phase::Replay`] in [`Bar::from_json`]: the one value this
    /// field has ever taken on this crate's REST path, not a guess at a
    /// value it might take.
    #[serde(rename = "IsRealtime")]
    is_realtime: Option<bool>,
    #[serde(rename = "IsEndOfHistory")]
    is_end_of_history: bool,
}

/// A bar, **already converted to archive convention**.
///
/// There is no vendor-stamped constructor and no public vendor-stamped field:
/// the only way to obtain a `Bar` is through [`Bar::from_json`], which converts.
/// That is the stamp seam enforced by the type system rather than by discipline -- an
/// un-converted stamp cannot reach a caller because it cannot be represented.
#[derive(Debug, Clone, PartialEq)]
pub struct Bar {
    /// **Archive convention**, but the convention differs by unit:
    ///
    /// - `Unit::Minute` -- an **open-stamp**; the bar covers
    ///   `[ts, ts + interval)`. See `stamp::to_archive`.
    /// - `Unit::Daily` -- **UTC midnight of the ET session date**; there is
    ///   no open time on the wire to preserve, only a date. See
    ///   `stamp::daily_archive_ts`.
    pub ts: DateTime<Utc>,
    pub open: Decimal,
    pub high: Decimal,
    pub low: Decimal,
    pub close: Decimal,
    pub volume: Decimal,
    /// The vendor's `TotalTicks`: trades in the bar.
    pub total_ticks: Option<Decimal>,
    /// The vendor's `UpVolume` and `DownVolume`: volume on upticks and downticks.
    pub up_volume: Option<Decimal>,
    pub down_volume: Option<Decimal>,
    pub status: BarStatus,
    pub phase: Phase,
    /// True on exactly one frame per connect: the last of the replay burst.
    ///
    /// Note what this frame *is*: measurement showed it carries
    /// `BarStatus: Open` -- it is the currently **forming** bar, not the last
    /// closed one. Reading it as "the final historical bar" ingests a truncated
    /// minute and stores it as settled.
    pub is_end_of_history: bool,
}

impl Bar {
    /// Decode one vendor bar and convert its stamp.
    pub fn from_json(v: &serde_json::Value, bu: BarUnit) -> Result<Self> {
        let raw: RawBar = serde_json::from_value(v.clone())?;
        let vendor_ts: DateTime<Utc> = raw
            .time_stamp
            .parse()
            .map_err(|e| TsError::Stamp(format!("TimeStamp {:?}: {e}", raw.time_stamp)))?;
        let status = match raw.bar_status.as_str() {
            "Closed" => BarStatus::Closed,
            "Open" => BarStatus::Open,
            // Loud, because the whole point of the field is deciding what is
            // final. A default of either value is a wrong answer that looks fine.
            other => return Err(TsError::Stamp(format!("unknown BarStatus {other:?}"))),
        };
        // The stamp-conversion seam differs by unit -- this is the ONE branch
        // point, mirrored from `GetBars::url`'s request-side split. Neither
        // arm is a passthrough of `vendor_ts`: both route through `stamp`,
        // which is the only place a raw vendor stamp is ever converted.
        let ts = match bu.unit {
            Unit::Minute => stamp::to_archive(vendor_ts, bu)?,
            Unit::Daily => stamp::daily_archive_ts(vendor_ts)?,
            Unit::FuturesDaily => stamp::futures_daily_archive_ts(vendor_ts)?,
            Unit::CryptoDaily => stamp::crypto_daily_archive_ts(vendor_ts)?,
        };
        Ok(Self {
            ts,
            open: raw.open,
            high: raw.high,
            low: raw.low,
            close: raw.close,
            volume: raw.total_volume,
            total_ticks: raw.total_ticks,
            up_volume: raw.up_volume,
            down_volume: raw.down_volume,
            status,
            // `None` (documented-optional, absent on the daily
            // fixtures) maps to the same value every REST capture this crate
            // holds has ever carried for this field -- see RawBar::is_realtime's
            // doc.
            phase: match raw.is_realtime {
                Some(true) => Phase::Live,
                Some(false) | None => Phase::Replay,
            },
            is_end_of_history: raw.is_end_of_history,
        })
    }

    /// May this bar be persisted or fed to a consumer as a settled observation?
    #[must_use]
    pub fn is_final(&self) -> bool {
        self.status == BarStatus::Closed
    }
}

/// Decode a `GetBars` REST response body.
pub fn decode_bars_response(body: &serde_json::Value, bu: BarUnit) -> Result<Vec<Bar>> {
    let arr = body.get("Bars").and_then(|b| b.as_array()).ok_or_else(|| {
        TsError::Json(serde_json::Error::io(std::io::Error::other(
            "no Bars array",
        )))
    })?;
    arr.iter().map(|b| Bar::from_json(b, bu)).collect()
}

/// The vendor's hard ceiling on intraday history in one request.
///
/// Measured, and it **refuses rather than clamps**: 57,600 returns exactly 57,600
/// bars, 57,601 returns HTTP 400 with an explicit message. A silent clamp would be
/// the one behavior a gap-filler cannot detect, so this bound exists to fail the
/// request locally with the same meaning, not to paper over a truncation.
///
/// **Minute-only.** The measurement behind this number is intraday
/// (`barsback=57600` on `NQU26` 1-minute bars). No
/// equivalent ceiling has ever been measured for `unit=Daily`, so
/// [`GetBars::url`] does not apply this constant to a daily `Bound::BarsBack`
/// request -- doing so would be exactly the "silently reusing the intraday
/// arithmetic" this crate's daily support is built to avoid (an
/// unmeasured number is not evidence just because it is already in scope).
pub const MAX_INTRADAY_BARS: u32 = 57_600;

/// How a `GetBars` request is bounded. The two forms are mutually exclusive --
/// sending both is an HTTP 400, so the type makes it unrepresentable.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Bound {
    /// An exact archive-convention window, inclusive at both ends.
    ///
    /// **Preferred for gap fill.** It is idempotent and independent of "now",
    /// which `BarsBack` is not: two identical `Window` requests return the same
    /// bars, whereas the same `BarsBack` returns a sliding set.
    Window {
        start: DateTime<Utc>,
        end: DateTime<Utc>,
    },
    /// The last `n` bars. The cold-start form, for when there is no watermark to
    /// convert from.
    BarsBack(u32),
}

/// The OpenAPI's `sessiontemplate` values, intraday only.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionTemplate {
    /// US equities pre-market, regular session, and post-market bars.
    UseqPreAndPost,
    UseqPre,
    UseqPost,
    Useq24Hour,
    /// US options' pre-market, regular and post-market sessions: SPY's from
    /// 07:30 to 16:15 ET, SPXW's from 09:30 through its Curb to 17:00, with no
    /// GTH bar (SIM, measured 2026-12-02).
    UsOptPreAndPost,
    Default,
}

impl SessionTemplate {
    pub(crate) fn wire_value(self) -> &'static str {
        match self {
            Self::UseqPreAndPost => "USEQPreAndPost",
            Self::UseqPre => "USEQPre",
            Self::UseqPost => "USEQPost",
            Self::Useq24Hour => "USEQ24Hour",
            Self::UsOptPreAndPost => "USOptPreAndPost",
            Self::Default => "Default",
        }
    }
}

/// A validated `GetBars` request.
#[derive(Debug, Clone)]
pub struct GetBars {
    pub symbol: String,
    pub unit: BarUnit,
    pub bound: Bound,
    /// Optional vendor session filter. `None` preserves the historical URL
    /// byte-for-byte.
    pub session_template: Option<SessionTemplate>,
}

impl GetBars {
    /// Build the request URL, converting bounds outbound.
    pub fn url(&self) -> Result<String> {
        if self.symbol.trim().is_empty() {
            return Err(TsError::InvalidRequest("empty symbol".into()));
        }
        let unit = self.unit.unit_param()?;
        let interval = self.unit.interval;
        let mut url = crate::v3_url(&format!("marketdata/barcharts/{}", self.symbol));
        url.push_str(&format!("?interval={interval}&unit={unit}"));
        match self.bound {
            Bound::BarsBack(n) => {
                if n == 0 {
                    return Err(TsError::InvalidRequest(
                        "barsback must be greater than zero".into(),
                    ));
                }
                // MAX_INTRADAY_BARS is measured on Minute bars only; see its doc.
                // Daily has no measured ceiling, so a daily request is not gated
                // against a number that was never observed for it.
                if self.unit.unit == Unit::Minute && n > MAX_INTRADAY_BARS {
                    return Err(TsError::InvalidRequest(format!(
                        "barsback {n} exceeds the {MAX_INTRADAY_BARS}-bar intraday ceiling; page \
                         the range instead"
                    )));
                }
                url.push_str(&format!("&barsback={n}"));
            }
            Bound::Window { start, end } => {
                // The one branch point on the request side, mirroring
                // `Bar::from_json`'s on the response side. Neither arm is the
                // other's arithmetic: `stamp::window_bounds` adds a full bar
                // width to the inclusive end (Minute close-stamps), and a daily
                // bound has no width to add -- it is a pair of dates. Routing
                // Daily through `window_bounds` would be the "silently reuse the
                // intraday arithmetic" mistake `Unit::Daily`'s doc warns about;
                // the daily arm exists BECAUSE the wire behaviour was measured
                // (see `stamp::daily_window_bounds`), not despite it.
                if matches!(
                    self.unit.unit,
                    Unit::Daily | Unit::FuturesDaily | Unit::CryptoDaily
                ) {
                    let (first, last) = stamp::daily_window_bounds(start, end)?;
                    url.push_str(&format!(
                        "&firstdate={}&lastdate={}",
                        stamp::fmt_date_param(first),
                        stamp::fmt_date_param(last)
                    ));
                } else {
                    let (first, last) = stamp::window_bounds(start, end, self.unit)?;
                    url.push_str(&format!(
                        "&firstdate={}&lastdate={}",
                        stamp::fmt_param(first),
                        stamp::fmt_param(last)
                    ));
                }
            }
        }
        if let Some(template) = self.session_template {
            url.push_str("&sessiontemplate=");
            url.push_str(template.wire_value());
        }
        Ok(url)
    }
}

/// The bar credits a `barcharts` or `stream/barcharts` URL costs, in
/// hundredths: minute bars only, `barsback × interval / 100,000` or
/// `(days(first, last) + 1) / 365`, floored to 0.01, and nothing at or under
/// 0.25 (`api.tradestation.com/docs/fundamentals/rate-limiting/historical-bar`).
#[must_use]
pub fn credits(url: &str) -> u32 {
    let query = url.split_once('?').map_or("", |(_, q)| q);
    let param = |k: &str| {
        query
            .split('&')
            .find_map(|kv| kv.strip_prefix(k)?.strip_prefix('='))
    };
    if param("unit") != Some("Minute") {
        return 0;
    }
    let date = |v: &str| v.get(..10)?.parse::<chrono::NaiveDate>().ok();
    let hundredths = match (
        param("barsback").and_then(|n| n.parse::<u64>().ok()),
        param("firstdate").and_then(date),
    ) {
        (Some(n), _) => {
            let interval = param("interval")
                .and_then(|i| i.parse::<u64>().ok())
                .unwrap_or(1);
            n * interval / 1_000
        }
        (None, Some(first)) => {
            let last = param("lastdate").and_then(date).unwrap_or_else(|| {
                chrono::DateTime::<chrono::Utc>::from(taji_plugin::clock::system_now()).date_naive()
            });
            let days = u64::try_from((last - first).num_days()).unwrap_or(0);
            (days + 1) * 100 / 365
        }
        (None, None) => 0,
    };
    if hundredths <= 25 {
        0
    } else {
        u32::try_from(hundredths).unwrap_or(u32::MAX)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use chrono::TimeZone;
    use serde_json::json;

    fn d(v: f64) -> rust_decimal::Decimal {
        taji_plugin::vendor::types::px::from_f64(v).unwrap()
    }

    fn t(h: u32, m: u32) -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 7, 29, h, m, 0).unwrap()
    }

    /// A minute record shaped as the wire's, strings and all, its figures made up.
    pub(crate) fn wire_bar() -> serde_json::Value {
        json!({
            "High":"20010.5","Low":"19990.25","Open":"20000","Close":"20005.75",
            "TimeStamp":"2026-07-29T18:57:00Z","TotalVolume":"500","DownTicks":250,
            "DownVolume":200,"OpenInterest":"0","IsRealtime":false,"IsEndOfHistory":false,
            "TotalTicks":500,"UnchangedTicks":0,"UnchangedVolume":0,"UpTicks":250,
            "UpVolume":300,"Epoch":1_785_437_820_000i64,"BarStatus":"Closed"
        })
    }

    #[test]
    fn a_wire_bar_decodes_and_its_stamp_is_converted() {
        let b = Bar::from_json(&wire_bar(), BarUnit::one_minute()).unwrap();
        assert_eq!(
            b.ts,
            t(18, 56),
            "vendor 18:57 close-stamp is archive 18:56 open-stamp"
        );
        assert_eq!(b.close, d(20005.75));
        assert_eq!(b.volume, d(500.0));
        assert_eq!(b.status, BarStatus::Closed);
        assert_eq!(b.phase, Phase::Replay);
        assert!(b.is_final());
    }

    #[test]
    fn a_wire_bar_keeps_ticks_and_up_down_volume() {
        let b = Bar::from_json(&wire_bar(), BarUnit::one_minute()).unwrap();
        assert_eq!(b.total_ticks, Some(d(500.0)));
        assert_eq!(b.up_volume, Some(d(300.0)));
        assert_eq!(b.down_volume, Some(d(200.0)));

        let mut v = wire_bar();
        for key in ["TotalTicks", "UpVolume", "DownVolume"] {
            v.as_object_mut().unwrap().remove(key);
        }
        let b = Bar::from_json(&v, BarUnit::one_minute()).unwrap();
        assert_eq!(
            (b.total_ticks, b.up_volume, b.down_volume),
            (None, None, None)
        );
    }

    #[test]
    fn numeric_strings_and_numbers_are_both_accepted() {
        let mut v = wire_bar();
        v["Close"] = json!(20005.75);
        v["TotalVolume"] = json!(500);
        let b = Bar::from_json(&v, BarUnit::one_minute()).unwrap();
        assert_eq!(b.close, d(20005.75));
        assert_eq!(b.volume, d(500.0));
    }

    #[test]
    fn an_added_vendor_field_does_not_break_decoding() {
        let mut v = wire_bar();
        v["SomeFieldTradeStationAddsNextYear"] = json!("whatever");
        assert!(Bar::from_json(&v, BarUnit::one_minute()).is_ok());
    }

    #[test]
    fn a_missing_required_field_is_refused_rather_than_defaulted() {
        let mut v = wire_bar();
        v.as_object_mut().unwrap().remove("Close");
        assert!(Bar::from_json(&v, BarUnit::one_minute()).is_err());
    }

    #[test]
    fn an_unknown_bar_status_is_refused_because_the_field_decides_what_is_final() {
        let mut v = wire_bar();
        v["BarStatus"] = json!("Provisional");
        assert!(Bar::from_json(&v, BarUnit::one_minute()).is_err());
    }

    #[test]
    fn a_forming_bar_is_not_final_even_when_it_ends_the_history_burst() {
        let mut v = wire_bar();
        v["BarStatus"] = json!("Open");
        v["IsEndOfHistory"] = json!(true);
        let b = Bar::from_json(&v, BarUnit::one_minute()).unwrap();
        assert!(b.is_end_of_history);
        assert!(
            !b.is_final(),
            "the end-of-history frame is the FORMING bar, never a settled one"
        );
    }

    #[test]
    fn is_realtime_drives_the_phase() {
        let mut v = wire_bar();
        v["IsRealtime"] = json!(true);
        assert_eq!(
            Bar::from_json(&v, BarUnit::one_minute()).unwrap().phase,
            Phase::Live
        );
    }

    /// `IsRealtime` is documented optional on the vendor's own Bar schema
    /// (every *minute* capture this crate holds just happens to carry it --
    /// see `RawBar::is_realtime`'s doc). An absent field must decode, not
    /// error, and must land on the one value this field has ever taken on
    /// this crate's REST path: `Phase::Replay`.
    #[test]
    fn a_missing_is_realtime_decodes_as_replay_rather_than_erroring() {
        let mut v = wire_bar();
        v.as_object_mut().unwrap().remove("IsRealtime");
        let b = Bar::from_json(&v, BarUnit::one_minute()).unwrap();
        assert_eq!(b.phase, Phase::Replay);
    }

    #[test]
    fn window_requests_convert_bounds_outbound() {
        let r = GetBars {
            symbol: "NQU26".into(),
            unit: BarUnit::one_minute(),
            bound: Bound::Window {
                start: t(18, 0),
                end: t(18, 59),
            },
            session_template: None,
        };
        let u = r.url().unwrap();
        assert!(u.contains("firstdate=2026-07-29T18:00:00Z"), "{u}");
        assert!(u.contains("lastdate=2026-07-29T19:00:00Z"), "{u}");
        assert!(
            !u.contains("barsback"),
            "the two bounds are mutually exclusive on the wire"
        );
    }

    #[test]
    fn session_template_is_opt_in_and_none_preserves_the_existing_url_bytes() {
        let request = |session_template| GetBars {
            symbol: "AAPL".into(),
            unit: BarUnit::one_minute(),
            bound: Bound::Window {
                start: t(18, 0),
                end: t(18, 59),
            },
            session_template,
        };
        let without = request(None).url().unwrap();
        assert_eq!(
            without,
            "https://api.tradestation.com/v3/marketdata/barcharts/AAPL?interval=1&unit=Minute&firstdate=2026-07-29T18:00:00Z&lastdate=2026-07-29T19:00:00Z"
        );
        for (template, word) in [
            (SessionTemplate::UseqPreAndPost, "USEQPreAndPost"),
            (SessionTemplate::UseqPre, "USEQPre"),
            (SessionTemplate::UseqPost, "USEQPost"),
            (SessionTemplate::Useq24Hour, "USEQ24Hour"),
            (SessionTemplate::UsOptPreAndPost, "USOptPreAndPost"),
            (SessionTemplate::Default, "Default"),
        ] {
            assert_eq!(
                request(Some(template)).url().unwrap(),
                format!("{without}&sessiontemplate={word}")
            );
        }
    }

    #[test]
    fn barsback_is_bounded_locally_by_the_same_ceiling_the_server_enforces() {
        let mk = |n| GetBars {
            symbol: "NQU26".into(),
            unit: BarUnit::one_minute(),
            bound: Bound::BarsBack(n),
            session_template: None,
        };
        assert!(mk(MAX_INTRADAY_BARS).url().is_ok());
        assert!(mk(0).url().is_err());
        let e = mk(MAX_INTRADAY_BARS + 1).url().unwrap_err();
        assert!(
            format!("{e}").contains("page the range"),
            "the error should name the fix"
        );
    }

    fn daily_bar_unit() -> BarUnit {
        BarUnit {
            interval: 1,
            unit: Unit::Daily,
        }
    }

    #[test]
    fn daily_unit_param_is_daily() {
        let r = GetBars {
            symbol: "$SPX.X".into(),
            unit: daily_bar_unit(),
            bound: Bound::BarsBack(5),
            session_template: None,
        };
        let u = r.url().unwrap();
        assert!(u.contains("unit=Daily"), "{u}");
        assert!(!u.contains("unit=Minute"), "{u}");
    }

    /// A daily `Bound::Window` sends **bare dates**, not the instants a minute
    /// window sends, and applies no shift to either end -- the arithmetic
    /// `stamp::daily_window_bounds`'s measurement licenses.
    #[test]
    fn a_daily_window_sends_bare_dates_with_no_shift() {
        let r = GetBars {
            symbol: "CLM26".into(),
            unit: daily_bar_unit(),
            bound: Bound::Window {
                start: Utc.with_ymd_and_hms(2024, 1, 1, 0, 0, 0).unwrap(),
                end: Utc.with_ymd_and_hms(2024, 12, 31, 0, 0, 0).unwrap(),
            },
            session_template: None,
        };
        let u = r.url().unwrap();
        // Exactly the request measured live on 2026-08-02 (252 bars, 01-02 ..
        // 12-31). If this URL ever stops matching, the measurement stops
        // applying to it.
        assert!(u.contains("firstdate=2024-01-01"), "{u}");
        assert!(u.contains("lastdate=2024-12-31"), "{u}");
        assert!(
            !u.contains("T00:00:00Z"),
            "a daily bound carries no time-of-day: {u}"
        );
        assert!(
            !u.contains("barsback"),
            "the two bounds are mutually exclusive on the wire"
        );
    }

    /// The daily arm must not silently borrow the Minute close-stamp
    /// arithmetic: the same window under `Unit::Minute` pushes `lastdate` a
    /// full bar width past the inclusive end, and the daily one must not.
    #[test]
    fn the_daily_window_arm_is_not_the_minute_arms_arithmetic() {
        let window = Bound::Window {
            start: t(18, 0),
            end: t(18, 59),
        };
        let daily = GetBars {
            symbol: "CLM26".into(),
            unit: daily_bar_unit(),
            bound: window,
            session_template: None,
        }
        .url()
        .unwrap();
        let minute = GetBars {
            symbol: "CLM26".into(),
            unit: BarUnit::one_minute(),
            bound: window,
            session_template: None,
        }
        .url()
        .unwrap();
        assert!(daily.contains("lastdate=2026-07-29"), "{daily}");
        assert!(
            minute.contains("lastdate=2026-07-29T19:00:00Z"),
            "the +1 width is Minute-only: {minute}"
        );
    }

    /// An inverted window is refused for Daily the same as for Minute --
    /// widening the daily path must not have opened a hole in the one check
    /// both arms share.
    #[test]
    fn an_inverted_daily_window_is_refused() {
        let r = GetBars {
            symbol: "CLM26".into(),
            unit: daily_bar_unit(),
            bound: Bound::Window {
                start: Utc.with_ymd_and_hms(2024, 12, 31, 0, 0, 0).unwrap(),
                end: Utc.with_ymd_and_hms(2024, 1, 1, 0, 0, 0).unwrap(),
            },
            session_template: None,
        };
        assert!(matches!(r.url().unwrap_err(), TsError::InvalidRequest(_)));
    }

    #[test]
    fn daily_barsback_builds_a_url_and_is_not_gated_by_the_intraday_ceiling() {
        let mk = |n| GetBars {
            symbol: "$SPX.X".into(),
            unit: daily_bar_unit(),
            bound: Bound::BarsBack(n),
            session_template: None,
        };
        assert!(mk(0).url().is_err(), "zero is still refused for every unit");
        // MAX_INTRADAY_BARS is a Minute-only measurement (see its doc); a
        // daily request past that count is NOT locally refused -- there is
        // no measured daily ceiling to refuse it against.
        let u = mk(MAX_INTRADAY_BARS + 1).url().unwrap();
        assert!(
            u.contains(&format!("barsback={}", MAX_INTRADAY_BARS + 1)),
            "{u}"
        );
    }

    #[test]
    fn every_url_is_a_v3_url() {
        let r = GetBars {
            symbol: "NQU26".into(),
            unit: BarUnit::one_minute(),
            bound: Bound::BarsBack(10),
            session_template: None,
        };
        assert!(
            r.url()
                .unwrap()
                .starts_with("https://api.tradestation.com/v3/")
        );
    }

    #[test]
    fn a_response_body_decodes_to_converted_bars() {
        let body = json!({ "Bars": [wire_bar()] });
        let bars = decode_bars_response(&body, BarUnit::one_minute()).unwrap();
        assert_eq!(bars.len(), 1);
        assert_eq!(bars[0].ts, t(18, 56));
    }

    #[test]
    fn a_bar_request_costs_its_credits() {
        let back = |n: u32, interval: u32| {
            credits(
                &GetBars {
                    symbol: "NQU26".into(),
                    unit: BarUnit {
                        interval,
                        unit: Unit::Minute,
                    },
                    bound: Bound::BarsBack(n),
                    session_template: None,
                }
                .url()
                .unwrap(),
            )
        };
        assert_eq!(back(57_600, 1), 57, "0.576 credits");
        assert_eq!(back(1_234, 33), 40, "0.40722 floors to 0.40");
        assert_eq!(back(26_000, 1), 26);
        assert_eq!(back(25_000, 1), 0, "0.25 costs nothing");
        let range = |start: DateTime<Utc>, end: DateTime<Utc>| {
            credits(
                &GetBars {
                    symbol: "NQU26".into(),
                    unit: BarUnit::one_minute(),
                    bound: Bound::Window { start, end },
                    session_template: None,
                }
                .url()
                .unwrap(),
            )
        };
        let day = |m: u32, d: u32| Utc.with_ymd_and_hms(2026, m, d, 14, 0, 0).unwrap();
        let next_year = Utc.with_ymd_and_hms(2027, 1, 1, 14, 0, 0).unwrap();
        assert_eq!(
            range(day(1, 2), next_year),
            100,
            "(364 + 1) / 365 is one credit"
        );
        assert_eq!(range(day(1, 2), day(4, 30)), 32, "(118 + 1) / 365");
        assert_eq!(
            range(day(1, 2), day(3, 31)),
            0,
            "(88 + 1) / 365 is under 0.25"
        );
        let stream = crate::barstream::stream_url(
            &"future:NQU26".parse().unwrap(),
            BarUnit::one_minute(),
            30_000,
            None,
        )
        .unwrap();
        assert_eq!(credits(&stream), 30, "a stream open's barsback");
        let daily = GetBars {
            symbol: "NQU26".into(),
            unit: BarUnit {
                interval: 1,
                unit: Unit::Daily,
            },
            bound: Bound::BarsBack(5_000),
            session_template: None,
        };
        assert_eq!(credits(&daily.url().unwrap()), 0, "daily bars cost none");
    }
}
