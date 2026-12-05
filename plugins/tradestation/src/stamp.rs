//! The stamp-convention seam.
//!
//! TradeStation **close-stamps** intraday bars: the bar labelled `18:01:00Z`
//! covers the interval `(18:00, 18:01]`. Taji's bar store (the *archive* this
//! module's names refer to) **open-stamps** the same bar as `18:00:00Z`. Every bar crossing this crate's boundary is
//! re-stamped here, and every request bound built from an archive watermark is
//! converted here on the way out.
//!
//! # Why the outbound direction is the dangerous one
//!
//! A conversion applied only inbound leaves the request side wrong. Inbound errors mostly
//! degrade to benign duplication, which a watermark guard drops. An **exact**
//! outbound bound has no such safety net -- it silently shortens the fetched range
//! by one bar, and a one-bar-short window is indistinguishable from a quiet
//! market.
//!
//! It gets worse, and this is the part worth reading twice. TradeStation's date
//! bounds are **`(firstdate, lastdate]`** -- firstdate exclusive, lastdate
//! inclusive (measured: an `18:00 → 19:00` request returns 60 bars, first at
//! `18:01`; the one-minute control returns exactly one bar). Work through the
//! algebra for an archive window `[a0, a1]` of open-stamps at interval `i`:
//!
//! ```text
//!   archive open-stamp a   <->   TradeStation close-stamp a + i
//!   want TS stamps in [a0 + i, a1 + i]
//!   TS gives (firstdate, lastdate]
//!   =>  firstdate = a0        (NOT a0 + i -- the exclusive bound eats the interval)
//!       lastdate  = a1 + i
//! ```
//!
//! So **`firstdate` needs no adjustment and `lastdate` needs a full interval.**
//! The lower bound is right by coincidence -- the exclusivity of the close-stamped
//! bound numerically cancels the open-stamp offset -- and that coincidence is a
//! trap, because it makes "we don't convert the bounds" look correct in every test
//! that only checks where the window starts. [`window_bounds`] is the single
//! function allowed to build these, and the tests below pin both ends.
//!
//! # Daily bars: a different mechanism, not an extension
//!
//! Everything above this line is Minute-only: a close-stamp that is a clean
//! multiple of a fixed interval, converted by adding or subtracting that
//! interval. A daily stamp is a **last-print** time, not that -- `$SPX.X`
//! closes at 20:00Z and `$VIX1D.X` at 20:02Z on the *same* session, and an
//! the two symbols disagree and the UTC value moves with DST -- so no constant
//! offset survives it.
//!
//! [`daily_session_date`] is a second, independent mechanism, not a variant
//! of the arithmetic above: it maps the last-print instant to its
//! America/New_York **civil date** (a US cash-index session lies entirely
//! inside one ET calendar day, full session or half day alike -- DST is
//! resolved by jiff's platform IANA tzdb, never by arithmetic on a fixed
//! offset), then refuses unless the derived ET **time-of-day** plausibly
//! belongs to that date's cash session
//! (`taji_plugin::vendor::types::calendar::UsEquitiesCalendar::rth_bounds`). That calendar
//! check is what turns "the ET civil date is the session date" from an
//! assumption into an enforced invariant. See [`daily_session_date`]'s own
//! doc for why the check lives in this crate rather than at the caller.
//!
//! **This does not extend `to_archive`/`from_archive`/`window_bounds`.**
//! Those stay Minute-only -- [`BarUnit::width`] still refuses `Unit::Daily`,
//! because "width" (a fixed interval) is not a concept daily bars have, not
//! because daily is unimplemented. `GetBars::url` (`bars.rs`) mirrors the
//! split: a daily `Bound::BarsBack` request builds normally; `Bound::Window`
//! is refused for `Unit::Daily` rather than reusing the Minute close-stamp
//! arithmetic.
//!
//! **Response decoding.** [`daily_archive_ts`] is the third
//! function in this trio, alongside [`daily_session_date`] and the request
//! side above: it turns a daily last-print stamp into the archive-convention
//! `DateTime<Utc>` a decoded [`crate::bars::Bar`] actually carries (UTC
//! midnight of the session date -- see that function's doc). `Bar::from_json`
//! (`bars.rs`) calls it for `Unit::Daily` the same way it calls `to_archive`
//! for `Unit::Minute`; there is no third stamp-conversion path and no
//! way to obtain a `Bar` without going through one of the two.

use chrono::{DateTime, Datelike, Duration, NaiveDate, NaiveTime, Utc};
use taji_plugin::vendor::types::calendar::{ExchangeCalendar, UsEquitiesCalendar};

use crate::error::{Result, TsError};

/// The bar unit. Only [`Unit::Minute`] is implemented; see [`Unit::Daily`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unit {
    /// Intraday minute bars. Close-stamped, and the stamp is a clean multiple of
    /// the interval, so the conversion is exact arithmetic.
    Minute,
    /// Daily bars.
    ///
    /// **The stamp is a last-print time, not a fixed session boundary**:
    /// `$SPX.X` closes at 20:00Z and `$VIX1D.X` at 20:02Z on the *same*
    /// session, and an early close moves both by three hours. No constant
    /// offset survives that -- see [`daily_session_date`] for the mechanism
    /// that does (the ET *civil date* of the last-print IS the session date,
    /// checked against `UsEquitiesCalendar::rth_bounds` rather than assumed).
    ///
    /// [`daily_session_date`] does the last-print ->
    /// session-date conversion, and [`daily_archive_ts`] wraps it into the
    /// archive-convention stamp a decoded `Bar` carries -- `Bar::from_json`
    /// (`bars.rs`) calls it for every `Unit::Daily` bar, the same way it
    /// calls `to_archive` for `Unit::Minute`. [`BarUnit::width`] still
    /// refuses `Daily`: "width" is a fixed-interval concept and daily bars have no fixed
    /// interval, so `to_archive`/`from_archive`/`window_bounds` (all
    /// width-based) stay Minute-only by construction, not by omission.
    /// `GetBars` (`bars.rs`) accepts a daily `Bound::BarsBack` request, and
    /// **also a daily `Bound::Window`** -- see [`daily_window_bounds`], which
    /// is date arithmetic rather than the Minute close-stamp arithmetic, and
    /// carries the measurement behind it.
    Daily,
    /// A futures contract's daily bar: same request as [`Unit::Daily`], but
    /// stamped at the Globex close, not the cash close. See
    /// [`futures_daily_archive_ts`].
    FuturesDaily,
    /// A crypto or forex pair's daily bar: same request as [`Unit::Daily`],
    /// stamped 16:59 ET. See [`crypto_daily_archive_ts`].
    CryptoDaily,
}

/// A bar interval: `interval` units of `unit`. TradeStation's own parameter pair.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BarUnit {
    pub interval: u32,
    pub unit: Unit,
}

impl BarUnit {
    /// The canonical 1-minute bar.
    #[must_use]
    pub const fn one_minute() -> Self {
        Self {
            interval: 1,
            unit: Unit::Minute,
        }
    }

    /// The wall-clock width of one bar.
    fn width(self) -> Result<Duration> {
        match self.unit {
            Unit::Minute => {
                if self.interval == 0 {
                    // Not merely invalid input: a zero width would make the two
                    // conventions coincide, so every conversion would silently
                    // become the identity and look perfectly healthy.
                    return Err(TsError::Stamp("interval 0 is not a bar width".into()));
                }
                Ok(Duration::minutes(i64::from(self.interval)))
            }
            Unit::Daily | Unit::FuturesDaily | Unit::CryptoDaily => Err(TsError::Stamp(
                "daily bars have no fixed width: a last-print stamp is not a clean multiple of \
                 any interval, so to_archive/from_archive/window_bounds (all width-based) do not \
                 apply to Unit::Daily -- this is a permanent property of daily bars, not a gap. \
                 Use daily_session_date to convert a daily last-print stamp to its ET session \
                 date; see Unit::Daily."
                    .into(),
            )),
        }
    }

    /// The `unit=` query value TradeStation expects.
    ///
    /// `"Daily"` is the enum member name and matches the value the published
    /// v2 swagger documents for its own (structurally identical) `unit`
    /// parameter; it has not been confirmed against a live v3 `GetBars`
    /// response (see `Unit::Daily`'s doc).
    pub fn unit_param(self) -> Result<&'static str> {
        match self.unit {
            Unit::Minute => Ok("Minute"),
            Unit::Daily | Unit::FuturesDaily | Unit::CryptoDaily => Ok("Daily"),
        }
    }
}

/// **Inbound.** TradeStation close-stamp -> archive open-stamp.
///
/// Subtracts one bar width. Errors rather than passing the stamp through when the
/// unit has no defined conversion: an un-converted stamp is a plausible
/// wrong answer, and plausible wrong answers are the ones that survive review.
pub fn to_archive(ts_close: DateTime<Utc>, bu: BarUnit) -> Result<DateTime<Utc>> {
    Ok(ts_close - bu.width()?)
}

/// **Outbound.** Archive open-stamp -> TradeStation close-stamp.
pub fn from_archive(archive_open: DateTime<Utc>, bu: BarUnit) -> Result<DateTime<Utc>> {
    Ok(archive_open + bu.width()?)
}

/// **Outbound bounds.** The only sanctioned way to turn an archive-convention
/// window into TradeStation `firstdate`/`lastdate` values.
///
/// `archive_start` and `archive_end` are **inclusive** open-stamps: the caller
/// wants every archive bar keyed in `[archive_start, archive_end]`.
///
/// Returns `(firstdate, lastdate)` ready to send. See the module docs for why
/// `firstdate` is passed through unchanged and `lastdate` gains a full interval.
pub fn window_bounds(
    archive_start: DateTime<Utc>,
    archive_end: DateTime<Utc>,
    bu: BarUnit,
) -> Result<(DateTime<Utc>, DateTime<Utc>)> {
    if archive_end < archive_start {
        return Err(TsError::InvalidRequest(format!(
            "window end {archive_end} precedes start {archive_start}"
        )));
    }
    let w = bu.width()?;
    // firstdate: the request bound is EXCLUSIVE and close-stamped. The first bar
    // we want has close-stamp `archive_start + w`, and the largest excluded
    // stamp below it is `archive_start` itself. The offset cancels; do not "fix"
    // this by adding w.
    let firstdate = archive_start;
    // lastdate: INCLUSIVE and close-stamped, so it is the last wanted bar's own
    // close-stamp. This one does need the full width.
    let lastdate = archive_end + w;
    Ok((firstdate, lastdate))
}

/// **Outbound bounds, daily.** The daily counterpart to [`window_bounds`], and
/// deliberately not a call into it: [`window_bounds`] is width-based close-stamp
/// arithmetic and [`BarUnit::width`] refuses `Daily` for good reason.
///
/// `archive_start` / `archive_end` are inclusive daily archive stamps -- UTC
/// midnight of the session date, the convention [`daily_archive_ts`] produces.
/// The returned dates go straight into `firstdate`/`lastdate` as bare
/// `YYYY-MM-DD` ([`fmt_date_param`]); no shift is applied to either end.
///
/// # Measured semantics (`CLM26` against `api.tradestation.com`)
///
/// `unit=Daily` accepts `firstdate`/`lastdate` -- HTTP 200, not the 400 a
/// minute-only parameter pair would give:
///
/// | Request | Sessions returned |
/// |---|---|
/// | `firstdate=lastdate=2024-12-26` (Thu) | 12-26 |
/// | `firstdate=lastdate=2024-12-27` (Fri) | 12-26, **12-27** |
/// | `firstdate=lastdate=2024-12-30` (Mon) | 12-30 |
/// | `firstdate=lastdate=2024-12-31` (Tue) | 12-30, **12-31** |
/// | `firstdate=2024-01-01&lastdate=2024-12-31` | 252, 01-02 .. 12-31 |
///
/// Two facts, and only the second one is load-bearing:
///
/// - **`lastdate=D` includes session `D`.** Every row above ends on its own
///   `lastdate`. So contiguous chunks lose nothing at the seam, which is the
///   property a chunked backfill actually depends on.
/// - **`firstdate=D` may also return the session *before* `D`**, when that
///   session is the previous calendar day (the 12-27 and 12-31 rows; 12-26 and
///   12-30 follow a non-session day and get no extra). The vendor's own
///   comparison instant is not pinned down by this measurement and is not
///   guessed at here. It does not need to be: the edge over-delivers, never
///   under-delivers, and one duplicate real bar is what dedupe-on-write is for.
///
/// So the contract this function offers is deliberately one-sided: **every
/// session in `[archive_start, archive_end]` is requested; a caller may receive
/// one extra session before the start.**
///
/// # Errors
///
/// When `archive_end` precedes `archive_start`.
pub fn daily_window_bounds(
    archive_start: DateTime<Utc>,
    archive_end: DateTime<Utc>,
) -> Result<(NaiveDate, NaiveDate)> {
    if archive_end < archive_start {
        return Err(TsError::InvalidRequest(format!(
            "daily window end {archive_end} precedes start {archive_start}"
        )));
    }
    Ok((archive_start.date_naive(), archive_end.date_naive()))
}

/// Format an instant the way TradeStation's date parameters expect.
#[must_use]
pub fn fmt_param(t: DateTime<Utc>) -> String {
    t.format("%Y-%m-%dT%H:%M:%SZ").to_string()
}

/// Format a daily bound as the bare `YYYY-MM-DD` the measurement above used.
///
/// Separate from [`fmt_param`] rather than a reuse of it because a daily bound
/// has no meaningful time-of-day: the vendor stamps a daily bar at its session
/// close, so sending a midnight instant would describe a boundary that no daily
/// bar in the requested range actually sits on.
#[must_use]
pub fn fmt_date_param(d: NaiveDate) -> String {
    d.format("%Y-%m-%d").to_string()
}

/// The IANA zone every ET conversion in this module resolves against.
/// `$SPX.X` and `$VIX1D.X` are US cash-index products; their session lies
/// entirely inside one America/New_York calendar day, on a full session and
/// a half day alike, which is the fact [`daily_session_date`] rests on.
const ET_ZONE: &str = "America/New_York";

/// How far past the exchange calendar's session close a daily last-print
/// stamp may land before [`daily_session_date`] refuses it.
///
/// This is a **designed margin, not a measurement** (do not read it
/// as more than it is): the only overshoot ever measured is `$VIX1D.X`
/// printing 2 minutes after `$SPX.X`, itself exactly at the RTH close, on
/// the same session (2026-07-30). VIX-family settlement
/// finalizes a short beat after the cash close because its calculation needs
/// the final SPX print; that is a real, bounded, expected skew, not
/// corruption. Fifteen minutes is more than 7x that one observation --
/// comfortably clear of it, while nowhere near the multi-hour span of
/// extended hours -- so a stamp landing inside the grace still reads as a
/// slow settlement print, and a stamp landing past it still reads as
/// corruption rather than as a wider "maybe fine" zone.
const LAST_PRINT_GRACE: Duration = Duration::minutes(15);

/// The NOMINAL US cash-index close, 16:00 ET — the upper bound
/// [`daily_session_date`] validates a daily stamp against.
///
/// Mirrors `taji_plugin::vendor::types::calendar`'s private `RTH_CLOSE_HOUR = 16` (that
/// constant is not `pub`, so it cannot be imported; `rth_bounds` is the
/// public surface and it returns an early-close-aware close this check must
/// NOT use — see [`daily_session_date`]'s doc for why binding to that close
/// refuses every half-day session). Held here rather than derived so the
/// value a reviewer checks is the value the check uses.
const NOMINAL_CASH_CLOSE: NaiveTime = match NaiveTime::from_hms_opt(16, 0, 0) {
    Some(t) => t,
    None => unreachable!(),
};

/// Convert a UTC instant to its America/New_York wall-clock date and
/// time-of-day, via jiff's platform IANA tzdb -- DST is resolved by the zone
/// database, never by a fixed-offset guess (that guess, and why it fails
/// is what this module's top doc spells out).
///
/// Private. The only public way to reach an ET session date is
/// [`daily_session_date`], which validates before returning one -- see that
/// function's doc for why the validation lives here rather than being left
/// to the caller.
fn et_wall_clock(ts: DateTime<Utc>) -> (NaiveDate, NaiveTime) {
    let nanos = ts
        .timestamp_nanos_opt()
        .expect("a daily bar's last-print stamp is always representable in i64 ns-since-epoch");
    let zoned = jiff::Timestamp::from_nanosecond(i128::from(nanos))
        .expect("an i64-nanosecond chrono instant is always a valid jiff::Timestamp")
        .in_tz(ET_ZONE)
        .expect("America/New_York is a zone name jiff's platform tzdb resolves unconditionally");
    let d = zoned.date();
    let t = zoned.time();
    // jiff's year/month/day/hour/minute/second accessors are always in-range
    // for a valid civil Date/Time (month 1..=12, day 1..=31, etc.), so these
    // casts cannot silently wrap -- `unsigned_abs` avoids an `as` cast clippy
    // would flag rather than expressing any real sign concern.
    let date = NaiveDate::from_ymd_opt(
        i32::from(d.year()),
        u32::from(d.month().unsigned_abs()),
        u32::from(d.day().unsigned_abs()),
    )
    .expect("jiff::civil::Date always maps onto a valid chrono::NaiveDate");
    let time = NaiveTime::from_hms_opt(
        u32::from(t.hour().unsigned_abs()),
        u32::from(t.minute().unsigned_abs()),
        u32::from(t.second().unsigned_abs()),
    )
    .expect("jiff::civil::Time always maps onto a valid chrono::NaiveTime");
    (date, time)
}

/// **The daily conversion.** A TradeStation daily **nominal-close**
/// `DateTime<Utc>` -> the ET **session date** it belongs to, loud-failing
/// rather than guessing when the derived time-of-day does not plausibly
/// belong to that date's cash session.
///
/// # What the stamp is (measured 2026-08-01)
///
/// The stamp is not a last-print time and an early close does not move it.
/// `GET /v3/marketdata/barcharts/%24SPX.X?unit=Daily`:
///
/// | Session | NYSE classification | RTH close | Stamp | ET |
/// |---|---|---|---|---|
/// | 2025-11-26 | `FullSession` | 16:00 | `21:00:00Z` | 16:00 |
/// | 2025-11-28 | `EarlyClose` (day after Thanksgiving) | **13:00** | `21:00:00Z` | **16:00** |
/// | 2025-12-24 | `EarlyClose` (Christmas Eve) | **13:00** | `21:00:00Z` | **16:00** |
///
/// The stamp is a **fixed nominal cash-close stamp**, invariant across early
/// closes: 16:00 ET for `$SPX.X`, a constant 16:02 ET for `$VIX1D.X`. The
/// per-symbol skew is real and is exactly why a single shared constant
/// offset is wrong, but it is a *fixed* skew, not evidence of a last print.
///
/// # Why this is a date map, not arithmetic
///
/// Every other conversion in this module (`to_archive`, `from_archive`,
/// `window_bounds`) adds or subtracts a *fixed* bar width, because an
/// intraday close-stamp is a clean multiple of the interval. A daily stamp
/// is not: it is a wall-clock 16:00 ET, so its UTC value **moves with DST**
/// -- 20:00Z in July, 21:00Z in November, both measured above. A constant
/// UTC offset lands on the wrong wall-clock time for half the year, and the
/// two symbols disagree by two minutes on top of that.
///
/// The fix is not a bigger table of offsets, it is a smaller claim: a US
/// cash-index session lies entirely inside one America/New_York calendar
/// day, on a full session and a half day alike, so **the ET civil date of
/// the last-print stamp *is* the session date** -- unconditionally, no
/// calendar lookup needed for the date mapping itself. DST is resolved by
/// [`et_wall_clock`] via jiff's IANA tzdb, not by this function.
///
/// # Why the calendar still appears, one step later
///
/// The claim above is an assumption about what TradeStation sends, and an
/// unenforced assumption is exactly the "plausible wrong answer" the loud-failure rule exists
/// to prevent. So this function turns it into a checked invariant instead of
/// a comment: it derives the ET time-of-day alongside the date and refuses
/// unless that time-of-day plausibly belongs to that date's cash session. A
/// stamp landing outside -- the middle of the night, a weekend, a holiday --
/// means the mapping premise broke for that stamp, and this refuses rather
/// than returning the date anyway.
///
/// **The upper bound is the NOMINAL close, deliberately.** `rth_bounds`'
/// returned close is early-close-aware and yields 13:00 on a half day.
/// Against a stamp the vendor fixes at 16:00 that refuses **every
/// early-close session** -- and since `decode_bars_response` collects into a
/// `Result`, one such bar fails the ENTIRE response, so any daily window
/// spanning a half day would be undecodable.
///
/// Using the nominal close is not a widened tolerance, it is the removal of
/// a distinction the data does not carry: the vendor does not encode an
/// early close in this stamp at all. What the check catches is a
/// night/pre-market/after-hours stamp, and (via `rth_bounds` returning
/// `None`) a weekend or holiday date.
///
/// # Layering: why the calendar lives IN this crate
///
/// `taji-tradestation` otherwise carries no calendar knowledge -- see this
/// crate's top-level doc, "everything vendor-shaped is converted here." The
/// exception here is deliberate, and was chosen over the alternative
/// (return the ET date *and* time-of-day and let the caller validate)
/// specifically on the axis that matters: which design makes the invariant
/// harder to skip, not which keeps this crate's dependency list shorter.
///
/// `Bar::from_json` (`bars.rs`) already enforces its own stamp invariant by
/// construction -- there is no public vendor-stamped constructor, so an
/// unconverted stamp cannot reach a caller because it cannot be represented.
/// The same argument applies here with *more* force, because there is no
/// equivalent type-system trick available at the call site for a plain
/// `NaiveDate`: a `NaiveDate` returned unchecked is bit-for-bit
/// indistinguishable from one that passed validation, so "the caller
/// validates" is an invariant enforced by nothing but discipline, and the whole point
/// is that an invariant a caller *can* forget is one that
/// eventually *will* be forgotten. Folding the check into this function
/// makes it impossible to obtain a session date without it having already
/// passed -- the only way to weaken it is to delete the check here, in the
/// one place a reviewer is already looking.
///
/// The dependency cost is nil: the calendar comes from `taji-types`, already
/// in this crate's build graph through the plugin SDK.
pub fn daily_session_date(ts_nominal_close: DateTime<Utc>) -> Result<NaiveDate> {
    let (date, time) = et_wall_clock(ts_nominal_close);
    // `rth_bounds` is called for its OPEN and for its `None` (weekend/holiday
    // refusal). Its `close` is deliberately NOT used -- it is early-close-aware
    // and this stamp is not; binding to it refuses every half day. See the doc.
    let Some((open, _early_close_aware_close)) = UsEquitiesCalendar::INSTANCE.rth_bounds(date)
    else {
        return Err(TsError::Stamp(format!(
            "daily stamp {ts_nominal_close} maps to ET session date {date}, which \
             {CLOSED_SESSION_STAMP_MARKER} -- the ET-civil-date mapping premise is \
             broken for this stamp"
        )));
    };
    let grace_close = NOMINAL_CASH_CLOSE + LAST_PRINT_GRACE;
    if time < open || time > grace_close {
        return Err(TsError::Stamp(format!(
            "daily stamp {ts_nominal_close} maps to ET {date} {time}, outside the nominal \
             cash session [{open}, {NOMINAL_CASH_CLOSE}] (+{}min grace for the measured \
             per-symbol settlement skew) -- refusing rather than returning a plausible \
             wrong date",
            LAST_PRINT_GRACE.num_minutes()
        )));
    }
    Ok(date)
}

/// The sentence [`daily_session_date`] embeds in the refusal it raises when a
/// vendor daily stamp lands on a civil date `UsEquitiesCalendar` reports as
/// closed -- a weekend or a market holiday.
///
/// It exists so the message and the matcher cannot drift apart. `TsError` is a
/// single stringly `Stamp(String)` variant, so a downstream consumer that wants
/// to treat THIS refusal differently from the other one `daily_session_date`
/// raises (a stamp at the wrong time of day) has no typed discriminant to test.
/// Matching hand-copied substrings of the `format!` below fails SILENTLY:
/// reword the message and the match stops firing. Building the message FROM the marker and
/// classifying WITH [`is_closed_session_stamp`] makes a reword either keep both
/// halves correct or break the compile.
pub const CLOSED_SESSION_STAMP_MARKER: &str =
    "UsEquitiesCalendar reports as closed (weekend or holiday)";

/// Is `error` [`daily_session_date`]'s closed-session refusal (as opposed to
/// its outside-session-bounds refusal, or any other `TsError`)?
///
/// TradeStation genuinely emits daily bars stamped on market holidays and
/// weekends in its pre-2016 history, so a consumer walking that era needs to
/// separate "this ONE row is unusable" from "this symbol's decode failed".
/// This classifier is the supported way to ask; do not match on the message
/// text directly.
pub fn is_closed_session_stamp(error: &TsError) -> bool {
    matches!(error, TsError::Stamp(message) if message.contains(CLOSED_SESSION_STAMP_MARKER))
}

/// **The daily archive stamp.** [`daily_session_date`]'s validated ET
/// session date, represented as the `DateTime<Utc>` a decoded daily
/// [`crate::bars::Bar`] actually carries: **UTC midnight of the civil
/// session date.**
///
/// # Why UTC midnight, and why that is not a free choice
///
/// A Minute bar's archive stamp is an open-stamp -- a real instant within
/// the trading day, derived by subtracting one bar width from the
/// close-stamp (see this module's top doc). A daily bar has no such instant
/// to preserve: [`daily_session_date`] already collapsed the last-print time
/// away, on purpose, because the last-print time is not stable across
/// symbols or sessions (`$SPX.X` 20:00Z vs `$VIX1D.X` 20:02Z; an early close
/// moves both). What is left to represent is the **date alone**, and UTC
/// midnight of that date is the one representation that carries no spurious
/// time-of-day information -- any other instant within the day would imply a
/// precision this crate does not have and the vendor did not send.
///
/// A stored daily stamp is an exact multiple of `86_400 * 1_000_000`
/// microseconds, so a `Bar` this crate decodes needs no second re-stamping
/// downstream.
///
/// # This adds no new refusal
///
/// Every validation happens in [`daily_session_date`]; this function adds
/// none of its own; a stamp it refuses is refused for the same reason and
/// with the same message.
pub fn daily_archive_ts(ts_last_print: DateTime<Utc>) -> Result<DateTime<Utc>> {
    let date = daily_session_date(ts_last_print)?;
    Ok(date
        .and_hms_opt(0, 0, 0)
        .expect("00:00:00 is always a valid time for any NaiveDate")
        .and_utc())
}

/// The Globex close a futures daily bar is stamped at.
const GLOBEX_CLOSE: NaiveTime = match NaiveTime::from_hms_opt(17, 0, 0) {
    Some(t) => t,
    None => unreachable!(),
};

/// [`daily_archive_ts`]'s futures arm. A CME contract's daily bar is stamped at
/// the Globex close, 17:00 ET, and that ET civil date is the trade date
/// (`MNQZ26` on SIM, 2026-09-24: every bar `21:00:00Z` in EDT). Any other wall
/// clock, or a weekend date, is refused: no early-close stamp has been measured.
pub fn futures_daily_archive_ts(ts_close: DateTime<Utc>) -> Result<DateTime<Utc>> {
    let (date, time) = et_wall_clock(ts_close);
    if time != GLOBEX_CLOSE || date.weekday().number_from_monday() > 5 {
        return Err(TsError::Stamp(format!(
            "futures daily stamp {ts_close} maps to ET {date} {time} ({}), not a weekday \
             {GLOBEX_CLOSE} Globex close -- refusing rather than returning a plausible wrong \
             date",
            date.weekday()
        )));
    }
    Ok(date
        .and_hms_opt(0, 0, 0)
        .expect("00:00:00 is always a valid time for any NaiveDate")
        .and_utc())
}

/// The wall clock a crypto or forex pair's daily bar is stamped at.
const PAIR_DAILY_CLOSE: NaiveTime = match NaiveTime::from_hms_opt(16, 59, 0) {
    Some(t) => t,
    None => unreachable!(),
};

/// [`daily_archive_ts`]'s pair arm, crypto and forex. A pair's daily bar is
/// stamped 16:59 ET all year (`BTCUSD` and `EURUSD`, 2026-10-31: 20:59Z in EDT,
/// 21:59Z in EST, every weekday); that ET civil date is the bar's date. Any
/// other wall clock is refused: no other has been measured.
pub fn crypto_daily_archive_ts(ts_close: DateTime<Utc>) -> Result<DateTime<Utc>> {
    let (date, time) = et_wall_clock(ts_close);
    if time != PAIR_DAILY_CLOSE {
        return Err(TsError::Stamp(format!(
            "pair daily stamp {ts_close} maps to ET {date} {time}, not the measured \
             {PAIR_DAILY_CLOSE} -- refusing rather than returning a plausible wrong date"
        )));
    }
    Ok(date
        .and_hms_opt(0, 0, 0)
        .expect("00:00:00 is always a valid time for any NaiveDate")
        .and_utc())
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    fn t(h: u32, m: u32) -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 7, 29, h, m, 0).unwrap()
    }

    #[test]
    fn inbound_subtracts_one_interval() {
        // The measured example: TS 18:01 is the bar covering (18:00, 18:01],
        // which the archive keys at 18:00.
        assert_eq!(
            to_archive(t(18, 1), BarUnit::one_minute()).unwrap(),
            t(18, 0)
        );
    }

    #[test]
    fn inbound_and_outbound_round_trip() {
        let bu = BarUnit::one_minute();
        let a = t(18, 0);
        assert_eq!(to_archive(from_archive(a, bu).unwrap(), bu).unwrap(), a);
    }

    /// The outbound-bound test.
    ///
    /// Pins the asymmetry directly against the captured server behavior: an
    /// archive window of `[18:00, 18:59]` is 60 bars, and the request that
    /// retrieves exactly those is `firstdate=18:00 & lastdate=19:00`, whose
    /// captured response carried 60 bars stamped `18:01..19:00`.
    #[test]
    fn p0a_outbound_bounds_match_the_captured_server_request() {
        let bu = BarUnit::one_minute();
        let (first, last) = window_bounds(t(18, 0), t(18, 59), bu).unwrap();
        assert_eq!(fmt_param(first), "2026-07-29T18:00:00Z");
        assert_eq!(fmt_param(last), "2026-07-29T19:00:00Z");

        // And the bars that request returns, converted inbound, are exactly the
        // window the caller asked for -- start and end both landing on the nose.
        let returned_first_ts = t(18, 1); // observed
        let returned_last_ts = t(19, 0); // observed
        assert_eq!(to_archive(returned_first_ts, bu).unwrap(), t(18, 0));
        assert_eq!(to_archive(returned_last_ts, bu).unwrap(), t(18, 59));
    }

    /// The trap the module docs describe, stated as an executable claim: adding
    /// the interval to `firstdate` -- the "obviously symmetric" thing -- loses the
    /// first bar of the window, and loses it silently.
    #[test]
    fn p0a_adding_the_interval_to_firstdate_would_silently_drop_the_first_bar() {
        let bu = BarUnit::one_minute();
        let (first, _) = window_bounds(t(18, 0), t(18, 59), bu).unwrap();
        let naive_symmetric = from_archive(t(18, 0), bu).unwrap(); // 18:01
        assert_ne!(first, naive_symmetric);

        // Concretely: firstdate=18:01 is EXCLUSIVE, so the earliest bar returned
        // would be stamped 18:02 = archive 18:01. The caller asked for 18:00.
        let lost = to_archive(naive_symmetric + Duration::minutes(1), bu).unwrap();
        assert_eq!(lost, t(18, 1));
        assert_eq!(t(18, 0), first, "the window's true first archive bar");
    }

    /// A single-bar window is where an off-by-one is least likely to be noticed,
    /// so it gets its own pin against the captured one-minute control.
    #[test]
    fn p0a_single_bar_window_matches_the_captured_one_minute_control() {
        let bu = BarUnit::one_minute();
        let (first, last) = window_bounds(t(18, 0), t(18, 0), bu).unwrap();
        assert_eq!(fmt_param(first), "2026-07-29T18:00:00Z");
        assert_eq!(fmt_param(last), "2026-07-29T18:01:00Z");
        // Captured: that exact request returned exactly 1 bar, at 18:01.
    }

    #[test]
    fn a_backwards_window_is_refused_rather_than_normalised() {
        let e = window_bounds(t(19, 0), t(18, 0), BarUnit::one_minute()).unwrap_err();
        assert!(matches!(e, TsError::InvalidRequest(_)));
    }

    #[test]
    fn daily_refuses_loudly_instead_of_guessing_a_constant_offset() {
        let bu = BarUnit {
            interval: 1,
            unit: Unit::Daily,
        };
        let e = to_archive(t(20, 0), bu).unwrap_err();
        assert!(matches!(e, TsError::Stamp(_)));
        // The message has to point at the reason, not just the fact: a future
        // reader's first instinct will be to add a constant, and $SPX.X at 20:00Z
        // vs $VIX1D.X at 20:02Z is what makes that wrong.
        assert!(format!("{e}").contains("session date"));
    }

    // ── Daily: the ET-session-date conversion ──────────────────────────

    fn ymd(y: i32, m: u32, d: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, d).unwrap()
    }

    fn hms(h: u32, m: u32, s: u32) -> NaiveTime {
        NaiveTime::from_hms_opt(h, m, s).unwrap()
    }

    #[test]
    fn et_wall_clock_normal_winter_session_is_est() {
        // 2026-01-15: plain midwinter Thursday, no DST in effect (EST =
        // UTC-5). RTH close 16:00 EST = 21:00Z.
        let ts = Utc.with_ymd_and_hms(2026, 1, 15, 21, 0, 0).unwrap();
        assert_eq!(et_wall_clock(ts), (ymd(2026, 1, 15), hms(16, 0, 0)));
    }

    #[test]
    fn et_wall_clock_normal_summer_session_is_edt() {
        // 2026-07-29: the measured $SPX.X close, EDT =
        // UTC-4. RTH close 16:00 EDT = 20:00Z.
        let ts = Utc.with_ymd_and_hms(2026, 7, 29, 20, 0, 0).unwrap();
        assert_eq!(et_wall_clock(ts), (ymd(2026, 7, 29), hms(16, 0, 0)));
    }

    #[test]
    fn et_wall_clock_spans_the_spring_forward_weekend_on_both_sides() {
        // 2026 DST begins Sun 2026-03-08. Friday 2026-03-06 is still EST
        // (UTC-5); the following Monday 2026-03-09 is already EDT (UTC-4).
        // Both instants are the UTC stamp for a literal 16:00 ET close -- if
        // the conversion used a fixed offset instead of jiff's tzdb, exactly
        // one of these two would come back 15:00 or 17:00, not 16:00.
        let friday_est = Utc.with_ymd_and_hms(2026, 3, 6, 21, 0, 0).unwrap();
        assert_eq!(et_wall_clock(friday_est), (ymd(2026, 3, 6), hms(16, 0, 0)));
        let monday_edt = Utc.with_ymd_and_hms(2026, 3, 9, 20, 0, 0).unwrap();
        assert_eq!(et_wall_clock(monday_edt), (ymd(2026, 3, 9), hms(16, 0, 0)));
    }

    #[test]
    fn et_wall_clock_spans_the_fall_back_weekend_on_both_sides() {
        // 2026 DST ends Sun 2026-11-01. Friday 2026-10-30 is still EDT
        // (UTC-4); the following Monday 2026-11-02 is already EST (UTC-5).
        // Same shape as the spring-forward test, opposite direction.
        let friday_edt = Utc.with_ymd_and_hms(2026, 10, 30, 20, 0, 0).unwrap();
        assert_eq!(
            et_wall_clock(friday_edt),
            (ymd(2026, 10, 30), hms(16, 0, 0))
        );
        let monday_est = Utc.with_ymd_and_hms(2026, 11, 2, 21, 0, 0).unwrap();
        assert_eq!(et_wall_clock(monday_est), (ymd(2026, 11, 2), hms(16, 0, 0)));
    }

    #[test]
    fn daily_session_date_accepts_a_normal_winter_and_summer_close() {
        assert_eq!(
            daily_session_date(Utc.with_ymd_and_hms(2026, 1, 15, 21, 0, 0).unwrap()).unwrap(),
            ymd(2026, 1, 15)
        );
        assert_eq!(
            daily_session_date(Utc.with_ymd_and_hms(2026, 7, 29, 20, 0, 0).unwrap()).unwrap(),
            ymd(2026, 7, 29)
        );
    }

    /// **The test that matters most.** `$SPX.X` at 20:00Z and `$VIX1D.X` at
    /// 20:02Z on the same session are two minutes
    /// apart on the wire, printed by two different index calculations, and
    /// MUST resolve to the same session date -- that pair is the entire
    /// reason a constant offset is wrong (it would have to be calibrated per
    /// symbol AND per session, which is not what "constant" means).
    #[test]
    fn spx_and_vix1d_last_prints_on_the_same_session_yield_the_same_date() {
        let spx = Utc.with_ymd_and_hms(2026, 7, 29, 20, 0, 0).unwrap();
        let vix1d = Utc.with_ymd_and_hms(2026, 7, 29, 20, 2, 0).unwrap();
        let spx_date = daily_session_date(spx).unwrap();
        let vix1d_date = daily_session_date(vix1d).unwrap();
        assert_eq!(spx_date, vix1d_date);
        assert_eq!(spx_date, ymd(2026, 7, 29));
    }

    #[test]
    fn daily_session_date_accepts_the_day_after_thanksgiving_early_close() {
        // 2026-11-27: day after Thanksgiving (2026-11-26), a documented
        // half-day. EST in effect (DST ended 2026-11-01). RTH close 13:00
        // EST = 18:00Z.
        let spx = Utc.with_ymd_and_hms(2026, 11, 27, 18, 0, 0).unwrap();
        let vix1d = Utc.with_ymd_and_hms(2026, 11, 27, 18, 2, 0).unwrap();
        assert_eq!(daily_session_date(spx).unwrap(), ymd(2026, 11, 27));
        assert_eq!(daily_session_date(vix1d).unwrap(), ymd(2026, 11, 27));
    }

    /// The stamps below are the REAL ones, off the wire on 2026-08-01 — an early close is
    /// stamped at the NOMINAL 16:00 ET close (21:00Z in winter), identical
    /// to a full session. Binding the upper bound to `rth_bounds`' 13:00
    /// early-close value would refuse both half-days, and because
    /// `decode_bars_response` collects into a `Result`, one of them would fail
    /// the entire response. The full session alone would stay green.
    #[test]
    fn daily_session_date_accepts_the_real_early_close_stamps() {
        // 2025-11-26 Wednesday, a FULL session — the control.
        assert_eq!(
            daily_session_date(Utc.with_ymd_and_hms(2025, 11, 26, 21, 0, 0).unwrap()).unwrap(),
            ymd(2025, 11, 26)
        );
        // 2025-11-28 day after Thanksgiving, RTH close 13:00 — stamped 16:00.
        assert_eq!(
            daily_session_date(Utc.with_ymd_and_hms(2025, 11, 28, 21, 0, 0).unwrap()).unwrap(),
            ymd(2025, 11, 28)
        );
        // 2025-12-24 Christmas Eve, RTH close 13:00 — stamped 16:00.
        assert_eq!(
            daily_session_date(Utc.with_ymd_and_hms(2025, 12, 24, 21, 0, 0).unwrap()).unwrap(),
            ymd(2025, 12, 24)
        );
        // $VIX1D.X keeps its constant +2min skew across the early close, and
        // must still land on the same date as SPX.
        assert_eq!(
            daily_session_date(Utc.with_ymd_and_hms(2025, 11, 28, 21, 2, 0).unwrap()).unwrap(),
            ymd(2025, 11, 28)
        );
    }

    /// The trap `Unit::Daily`'s doc describes, made concrete on the real stamp.
    ///
    /// A constant offset calibrated from the summer full session (20:00Z =
    /// UTC-4) applied to the November stamp — actually UTC-5 — derives 17:00
    /// local, 45 minutes past the nominal close (16:00) plus this module's
    /// grace (16:15). What defeats the constant offset is **DST**, not the
    /// early close. `daily_session_date` resolves the zone from the tzdb and
    /// accepts the very same stamp.
    #[test]
    fn a_naive_constant_offset_would_misplace_the_winter_close() {
        let nominal_close = Utc.with_ymd_and_hms(2025, 11, 28, 21, 0, 0).unwrap();
        let naive_local_time = (nominal_close - Duration::hours(4)).time(); // wrong: assumes EDT
        assert_eq!(naive_local_time, hms(17, 0, 0));
        assert!(
            naive_local_time > hms(16, 15, 0),
            "past close+grace -- a naive offset misses"
        );
        assert_eq!(
            daily_session_date(nominal_close).unwrap(),
            ymd(2025, 11, 28)
        );
    }

    /// A deliberately-constructed stamp outside
    /// session bounds must be refused, not silently accepted with a
    /// plausible-looking wrong answer.
    #[test]
    fn daily_session_date_refuses_a_stamp_outside_session_bounds() {
        // 07:00Z on 2026-07-29 is 03:00 EDT -- the middle of the night,
        // nowhere near a cash-index close.
        let middle_of_the_night = Utc.with_ymd_and_hms(2026, 7, 29, 7, 0, 0).unwrap();
        let e = daily_session_date(middle_of_the_night).unwrap_err();
        assert!(matches!(e, TsError::Stamp(_)));
        assert!(format!("{e}").contains("cash session"), "{e}");
    }

    #[test]
    fn daily_session_date_refuses_a_stamp_on_a_closed_day() {
        // 2026-07-25 is a Saturday. UsEquitiesCalendar has no RTH bounds for
        // a weekend at all -- the other refusal branch, exercised
        // separately from the "wrong time of day" one above.
        let saturday = Utc.with_ymd_and_hms(2026, 7, 25, 20, 0, 0).unwrap();
        let e = daily_session_date(saturday).unwrap_err();
        assert!(matches!(e, TsError::Stamp(_)));
        assert!(format!("{e}").contains("closed"), "{e}");
    }

    /// `is_closed_session_stamp` must classify the refusal the PRODUCTION
    /// function actually raises. Constructing a `TsError::Stamp` here and
    /// matching against it would test only that `str::contains` works -- the
    /// drift this classifier exists to prevent is between `daily_session_date`'s
    /// `format!` and the marker, and only the real call can catch that.
    ///
    /// The dates are real closures TradeStation really stamps daily bars on:
    /// 1991-01-01 (New Year's Day) and 2000-07-04 (Independence Day) are both
    /// weekday HOLIDAYS -- not weekends -- so this covers the branch that a
    /// day-of-week test would miss, plus one true Saturday.
    #[test]
    fn is_closed_session_stamp_classifies_the_real_refusal() {
        // 21:00Z = 16:00 EST, 20:00Z = 16:00 EDT: valid in-session times, so
        // the only branch that can refuse these is the closed-session one.
        for closed in [
            Utc.with_ymd_and_hms(1991, 1, 1, 21, 0, 0).unwrap(),
            Utc.with_ymd_and_hms(2000, 5, 29, 20, 0, 0).unwrap(),
            Utc.with_ymd_and_hms(2000, 7, 4, 20, 0, 0).unwrap(),
            Utc.with_ymd_and_hms(2026, 7, 25, 20, 0, 0).unwrap(), // a Saturday
        ] {
            let e = daily_session_date(closed).expect_err("a closed session is refused");
            assert!(is_closed_session_stamp(&e), "{closed}: {e}");
        }

        // Discrimination, not a tautology: the OTHER refusal
        // `daily_session_date` raises must NOT classify, or a consumer would
        // quarantine single rows where it should fail the whole decode.
        let middle_of_the_night = Utc.with_ymd_and_hms(2026, 7, 29, 7, 0, 0).unwrap();
        let e = daily_session_date(middle_of_the_night).unwrap_err();
        assert!(!is_closed_session_stamp(&e), "{e}");

        // And an open session is not an error at all.
        assert!(daily_session_date(Utc.with_ymd_and_hms(2026, 7, 29, 20, 0, 0).unwrap()).is_ok());
    }

    #[test]
    fn daily_session_date_accepts_the_measured_grace_but_refuses_just_past_it() {
        // Exactly the measured $VIX1D.X overshoot -- inside the grace.
        let vix1d_measured = Utc.with_ymd_and_hms(2026, 7, 29, 20, 2, 0).unwrap();
        assert!(daily_session_date(vix1d_measured).is_ok());
        // Close (16:00 ET) + grace (15min) = 16:15 ET = 20:15Z. One second
        // past that is refused.
        let just_past_grace = Utc.with_ymd_and_hms(2026, 7, 29, 20, 15, 1).unwrap();
        assert!(daily_session_date(just_past_grace).is_err());
    }

    // ── daily_archive_ts: the archive stamp a decoded daily Bar carries ──

    #[test]
    fn daily_archive_ts_is_utc_midnight_of_the_session_date() {
        let spx = Utc.with_ymd_and_hms(2026, 7, 29, 20, 0, 0).unwrap();
        assert_eq!(
            daily_archive_ts(spx).unwrap(),
            Utc.with_ymd_and_hms(2026, 7, 29, 0, 0, 0).unwrap()
        );
    }

    /// The stamp this function returns must be a clean multiple of one civil
    /// day in microseconds, the invariant the bar store holds daily bars to.
    #[test]
    fn daily_archive_ts_is_an_exact_multiple_of_one_civil_day_in_microseconds() {
        let spx = Utc.with_ymd_and_hms(2026, 7, 29, 20, 0, 0).unwrap();
        let ts = daily_archive_ts(spx).unwrap();
        let micros = ts.timestamp_micros();
        assert_eq!(micros % (86_400 * 1_000_000), 0, "not UTC midnight: {ts}");
    }

    /// The seam-level companion to `spx_and_vix1d_last_prints_on_the_same_session_yield_the_same_date`
    /// above, one layer closer to what a decoded `Bar` actually carries.
    #[test]
    fn daily_archive_ts_agrees_for_spx_and_vix1d_on_the_same_session() {
        let spx = Utc.with_ymd_and_hms(2026, 7, 29, 20, 0, 0).unwrap();
        let vix1d = Utc.with_ymd_and_hms(2026, 7, 29, 20, 2, 0).unwrap();
        assert_eq!(
            daily_archive_ts(spx).unwrap(),
            daily_archive_ts(vix1d).unwrap()
        );
    }

    #[test]
    fn daily_archive_ts_refuses_exactly_when_daily_session_date_does() {
        let middle_of_the_night = Utc.with_ymd_and_hms(2026, 7, 29, 7, 0, 0).unwrap();
        let e = daily_archive_ts(middle_of_the_night).unwrap_err();
        assert!(matches!(e, TsError::Stamp(_)));
        assert!(format!("{e}").contains("cash session"), "{e}");
    }

    #[test]
    fn futures_daily_archive_ts_is_midnight_of_the_globex_close_date_in_either_offset() {
        // 17:00 EDT and 17:00 EST.
        assert_eq!(
            futures_daily_archive_ts(Utc.with_ymd_and_hms(2026, 9, 21, 21, 0, 0).unwrap()).unwrap(),
            Utc.with_ymd_and_hms(2026, 9, 21, 0, 0, 0).unwrap()
        );
        assert_eq!(
            futures_daily_archive_ts(Utc.with_ymd_and_hms(2026, 12, 7, 22, 0, 0).unwrap()).unwrap(),
            Utc.with_ymd_and_hms(2026, 12, 7, 0, 0, 0).unwrap()
        );
    }

    #[test]
    fn futures_daily_archive_ts_refuses_a_weekend_or_a_cash_close_stamp() {
        // Saturday 2026-09-19, 17:00 EDT.
        assert!(
            futures_daily_archive_ts(Utc.with_ymd_and_hms(2026, 9, 19, 21, 0, 0).unwrap()).is_err()
        );
        // 16:00 EDT, the equity stamp.
        assert!(
            futures_daily_archive_ts(Utc.with_ymd_and_hms(2026, 9, 21, 20, 0, 0).unwrap()).is_err()
        );
    }

    #[test]
    fn pair_daily_stamp_is_16_59_et_in_either_offset() {
        // EURUSD and BTCUSD, probed 2026-10-31: 20:59Z in EDT, 21:59Z in EST.
        assert_eq!(
            crypto_daily_archive_ts(Utc.with_ymd_and_hms(2026, 7, 31, 20, 59, 0).unwrap()).unwrap(),
            Utc.with_ymd_and_hms(2026, 7, 31, 0, 0, 0).unwrap()
        );
        assert_eq!(
            crypto_daily_archive_ts(Utc.with_ymd_and_hms(2026, 1, 2, 21, 59, 0).unwrap()).unwrap(),
            Utc.with_ymd_and_hms(2026, 1, 2, 0, 0, 0).unwrap()
        );
    }

    #[test]
    fn pair_daily_stamp_refuses_another_wall_clock() {
        // 17:59 EDT (the EST stamp read in summer) and 16:00 EDT.
        for (h, m) in [(21, 59), (20, 0)] {
            let ts = Utc.with_ymd_and_hms(2026, 7, 31, h, m, 0).unwrap();
            assert!(crypto_daily_archive_ts(ts).is_err(), "{ts}");
        }
    }

    /// The futures arm widens nothing for an equity or index daily bar.
    #[test]
    fn an_equity_daily_stamp_at_the_globex_close_is_still_refused() {
        let e = daily_archive_ts(Utc.with_ymd_and_hms(2026, 9, 21, 21, 0, 0).unwrap()).unwrap_err();
        assert!(format!("{e}").contains("cash session"), "{e}");
    }

    #[test]
    fn a_zero_interval_is_refused_because_it_would_make_conversion_the_identity() {
        let bu = BarUnit {
            interval: 0,
            unit: Unit::Minute,
        };
        assert!(to_archive(t(18, 0), bu).is_err());
    }

    #[test]
    fn multi_minute_intervals_convert_by_their_full_width() {
        let bu = BarUnit {
            interval: 5,
            unit: Unit::Minute,
        };
        assert_eq!(to_archive(t(18, 5), bu).unwrap(), t(18, 0));
        let (first, last) = window_bounds(t(18, 0), t(18, 55), bu).unwrap();
        assert_eq!(fmt_param(first), "2026-07-29T18:00:00Z");
        assert_eq!(fmt_param(last), "2026-07-29T19:00:00Z");
    }
}
