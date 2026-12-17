//! US equity-market calendar — holidays, observance rules, half-day closes.
//!
//! # Why rule-based, not table-based
//!
//! The supported scheduled-session era is 1990 onward. The calendar is
//! computed from NYSE's published rules rather than a static table. Rules
//! cover every year forward with zero maintenance; small historical tables
//! capture one-off closures and early closes that aren't rule-derivable.
//! Unscheduled intra-session interruptions are outside `MarketDay`'s current
//! full-session / early-close / closed-day model.
//!
//! # Half-day semantics
//!
//! On half-days the ETH window shrinks to 04:00–17:00 ET (per ICE's
//! "late trading sessions will close at 5:00 p.m." language for early-
//! close days). Pre-market hours are unchanged.

use chrono::{Datelike, Duration, NaiveDate, NaiveTime, Weekday};

/// Classification of a single exchange-local date.
///
/// Marked `#[non_exhaustive]` so a future variant (e.g. `LateOpen { open }`
/// for the rare delayed-open days in the historical corpus) is additive.
#[non_exhaustive]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MarketDay {
    /// Regular full session — 04:00 to 20:00 exchange-local ETH window.
    FullSession,
    /// Early close — ETH window is 04:00 to `eth_close` (typically 17:00).
    EarlyClose { eth_close: NaiveTime },
    /// Exchange closed all day (fixed holiday, observed holiday, or one-off).
    Holiday,
    /// Saturday or Sunday.
    Weekend,
}

/// Per-exchange calendar — enough surface for session classification and
/// ETH filtering. Kept minimal on purpose; future multi-exchange support
/// (TSE, LSE, crypto-always-open) plugs in as additional impls.
pub trait ExchangeCalendar: Send + Sync {
    /// Classify an exchange-local calendar date.
    fn classify(&self, date: NaiveDate) -> MarketDay;

    /// ETH bounds for `date` in exchange-local time, or `None` on
    /// Weekend / Holiday. The first component is the ETH open
    /// (04:00 on US equities, uniformly), the second is the ETH close
    /// (20:00 on a full session, typically 17:00 on a half-day).
    fn eth_bounds(&self, date: NaiveDate) -> Option<(NaiveTime, NaiveTime)>;

    /// Regular Trading Hours (RTH) bounds for `date` in exchange-local time,
    /// or `None` when RTH isn't modeled for this venue OR the venue is
    /// closed (Weekend / Holiday).
    ///
    /// **Default is `None`** — a venue that hasn't modeled RTH must NOT
    /// silently inherit NYSE's 09:30–16:00. Only a calendar that explicitly
    /// overrides this method claims to know RTH hours ("The resolver must not derive RTH from ETH by offset
    /// arithmetic").
    fn rth_bounds(&self, _date: NaiveDate) -> Option<(NaiveTime, NaiveTime)> {
        None
    }
}

// ── US equities (NYSE / NASDAQ) ────────────────────────────────────────────

/// US equities calendar — NYSE + NASDAQ observe the same holiday set and
/// half-day schedule, so a single rule set covers both venues.
///
/// Stateless — construct `&UsEquitiesCalendar` anywhere, or use the
/// `INSTANCE` associated const.
#[derive(Debug, Clone, Copy, Default)]
pub struct UsEquitiesCalendar;

impl UsEquitiesCalendar {
    /// Long-lived reference used by call sites that want a `&dyn
    /// ExchangeCalendar` without threading state.
    pub const INSTANCE: &'static Self = &UsEquitiesCalendar;

    /// Method form of the free function [`holiday_name`] — ergonomic at
    /// call sites already holding a `UsEquitiesCalendar`/`INSTANCE`
    /// receiver (mirrors `classify`/`eth_bounds`/`rth_bounds`'s `&self`
    /// shape). Stateless, like every other method here — delegates
    /// directly.
    pub fn holiday_name(&self, date: NaiveDate) -> Option<&'static str> {
        holiday_name(date)
    }
}

/// ETH open hour (04:00 exchange-local). Uniform across full sessions and
/// half-days.
const ETH_OPEN_HOUR: u32 = 4;
/// ETH close on full sessions (20:00 exchange-local).
const ETH_CLOSE_HOUR: u32 = 20;
/// ETH close on half-days (17:00 exchange-local). Per ICE: regular session
/// ends 13:00 ET, "late trading sessions will close at 5:00 p.m."
const ETH_HALF_DAY_CLOSE_HOUR: u32 = 17;
/// RTH open (09:30 exchange-local), uniform across full sessions and
/// half-days.
const RTH_OPEN_HOUR: u32 = 9;
const RTH_OPEN_MINUTE: u32 = 30;
/// RTH close on full sessions (16:00 exchange-local).
const RTH_CLOSE_HOUR: u32 = 16;
/// RTH close on modern half-days (13:00 exchange-local, "regular session
/// ends 13:00 ET" per the half-day-semantics module doc above).
const RTH_HALF_DAY_CLOSE_HOUR: u32 = 13;
/// NYSE scheduled early closes ended at 14:00 through 1992 and at 13:00
/// beginning in 1993.
const RTH_PRE_1993_HALF_DAY_CLOSE_HOUR: u32 = 14;
const RTH_13H_CLOSE_FIRST_YEAR: i32 = 1993;
/// NYSE first scheduled day-after-Thanksgiving early closes in 1992.
const THANKSGIVING_HALF_DAY_FIRST_YEAR: i32 = 1992;
/// NYSE first scheduled Independence Day-adjacent early closes in 1995.
const INDEPENDENCE_HALF_DAY_FIRST_YEAR: i32 = 1995;
/// NYSE exchanges first closed for Martin Luther King Jr. Day in 1998.
/// FINRA/NASD Notice 97-93 names Monday 1998-01-19 as an exchange closure:
/// <https://www.finra.org/rules-guidance/notices/97-93>.
const MLK_FIRST_YEAR: i32 = 1998;
/// Juneteenth first observed as a US federal / NYSE holiday in 2022.
const JUNETEENTH_FIRST_YEAR: i32 = 2022;

/// One-off NYSE closures not derivable from rules, paired with a display
/// name (`holiday_name` covers these too).
const HISTORICAL_CLOSURES: &[(i32, u32, u32, &str)] = &[
    // Richard Nixon funeral. NYSE historical special-closing record:
    // https://www.bcm-news.de/wp-content/uploads/closings-nyse.pdf
    (1994, 4, 27, "Richard Nixon funeral"),
    // Post-9/11 market shutdown.
    (2001, 9, 11, "September 11 attacks"),
    (2001, 9, 12, "September 11 attacks"),
    (2001, 9, 13, "September 11 attacks"),
    (2001, 9, 14, "September 11 attacks"),
    // Ronald Reagan funeral.
    (2004, 6, 11, "Ronald Reagan funeral"),
    // Gerald Ford funeral.
    (2007, 1, 2, "Gerald Ford funeral"),
    // Hurricane Sandy.
    (2012, 10, 29, "Hurricane Sandy"),
    (2012, 10, 30, "Hurricane Sandy"),
    // George H. W. Bush funeral.
    (2018, 12, 5, "George H. W. Bush funeral"),
    // Jimmy Carter funeral.
    (2025, 1, 9, "Jimmy Carter funeral"),
];

/// Scheduled early closes that don't fit the recurring rule set. These are
/// explicit dates from NYSE's historical special-closing record; they are
/// not evidence of a uniform "Friday after a Thursday holiday" convention.
/// <https://www.bcm-news.de/wp-content/uploads/closings-nyse.pdf>
const HISTORICAL_HALF_DAYS: &[(i32, u32, u32)] = &[
    // 1996-07-04 Thu Independence Day — early close was Fri 1996-07-05.
    (1996, 7, 5),
    // One-off early closes after Christmas and before Y2K.
    (1997, 12, 26),
    (1999, 12, 31),
    // 2002-07-04 Thu Independence Day — half-day was Fri 2002-07-05.
    (2002, 7, 5),
    // 2003-12-25 Thu Christmas — extra post-Christmas half-day Fri 2003-12-26
    // (in addition to the normal Christmas Eve half-day on Wed 2003-12-24).
    (2003, 12, 26),
];

/// Dates the recurring July rule would flag as half-days but NYSE did not
/// observe because that year's verified close instead fell on July 5.
const HISTORICAL_NON_HALF_DAYS: &[(i32, u32, u32)] = &[
    // 1996-07-03 Wed — early close was Friday 1996-07-05.
    (1996, 7, 3),
    // 2002-07-03 Wed — Jul 4 2002 Thu used Friday-after half-day convention.
    (2002, 7, 3),
];

impl ExchangeCalendar for UsEquitiesCalendar {
    fn classify(&self, date: NaiveDate) -> MarketDay {
        match date.weekday() {
            Weekday::Sat | Weekday::Sun => return MarketDay::Weekend,
            _ => {}
        }
        if is_historical_closure(date) || is_rule_based_holiday(date) {
            return MarketDay::Holiday;
        }
        if is_half_day(date) {
            let eth_close = NaiveTime::from_hms_opt(ETH_HALF_DAY_CLOSE_HOUR, 0, 0)
                .expect("invariant: 17:00:00 is a valid NaiveTime");
            return MarketDay::EarlyClose { eth_close };
        }
        MarketDay::FullSession
    }

    fn eth_bounds(&self, date: NaiveDate) -> Option<(NaiveTime, NaiveTime)> {
        let open = NaiveTime::from_hms_opt(ETH_OPEN_HOUR, 0, 0)
            .expect("invariant: 04:00:00 is a valid NaiveTime");
        match self.classify(date) {
            MarketDay::FullSession => {
                let close = NaiveTime::from_hms_opt(ETH_CLOSE_HOUR, 0, 0)
                    .expect("invariant: 20:00:00 is a valid NaiveTime");
                Some((open, close))
            }
            MarketDay::EarlyClose { eth_close } => Some((open, eth_close)),
            MarketDay::Holiday | MarketDay::Weekend => None,
        }
    }

    fn rth_bounds(&self, date: NaiveDate) -> Option<(NaiveTime, NaiveTime)> {
        let open = NaiveTime::from_hms_opt(RTH_OPEN_HOUR, RTH_OPEN_MINUTE, 0)
            .expect("invariant: 09:30:00 is a valid NaiveTime");
        match self.classify(date) {
            MarketDay::FullSession => {
                let close = NaiveTime::from_hms_opt(RTH_CLOSE_HOUR, 0, 0)
                    .expect("invariant: 16:00:00 is a valid NaiveTime");
                Some((open, close))
            }
            MarketDay::EarlyClose { .. } => {
                let close = early_close_rth_close(date);
                Some((open, close))
            }
            MarketDay::Holiday | MarketDay::Weekend => None,
        }
    }
}

// ── Rule predicates ────────────────────────────────────────────────────────

fn is_historical_closure(date: NaiveDate) -> bool {
    historical_closure_name(date).is_some()
}

/// Display name for a one-off historical closure, or `None` when `date`
/// isn't one. Shares `HISTORICAL_CLOSURES` with [`is_historical_closure`]
/// (`.is_some()` over this), same split as [`rule_based_holiday_name`] /
/// [`is_rule_based_holiday`] below.
fn historical_closure_name(date: NaiveDate) -> Option<&'static str> {
    let key = (date.year(), date.month(), date.day());
    HISTORICAL_CLOSURES
        .iter()
        .find(|&&(y, m, d, _)| (y, m, d) == key)
        .map(|&(_, _, _, name)| name)
}

/// True iff `date` is an NYSE-observed holiday derivable from rules
/// (fixed-date + observance, nth-weekday, Good Friday).
fn is_rule_based_holiday(date: NaiveDate) -> bool {
    rule_based_holiday_name(date).is_some()
}

/// Display name for `date` if it's an NYSE-observed holiday derivable from
/// rules (fixed-date + observance, nth-weekday, Good Friday), or `None`
/// otherwise. [`is_rule_based_holiday`] is `.is_some()` over this — one
/// classification, not two independently-maintained date checks
/// (`taji_types::holiday_name` below reuses this rather than duplicating the
/// date logic).
fn rule_based_holiday_name(date: NaiveDate) -> Option<&'static str> {
    let year = date.year();

    // Fixed-date holidays with weekend-observance shift:
    // - Sat → observed Friday
    // - Sun → observed Monday
    // New Year's, Juneteenth (from 2022), Independence Day, Christmas.
    if let Some(new_years) = observed_date(NaiveDate::from_ymd_opt(year, 1, 1).expect("Jan 1"))
        && date == new_years
    {
        return Some("New Year's Day");
    }
    if year >= JUNETEENTH_FIRST_YEAR
        && let Some(juneteenth) =
            observed_date(NaiveDate::from_ymd_opt(year, 6, 19).expect("Jun 19"))
        && date == juneteenth
    {
        return Some("Juneteenth");
    }
    if let Some(independence) = observed_date(NaiveDate::from_ymd_opt(year, 7, 4).expect("Jul 4"))
        && date == independence
    {
        return Some("Independence Day");
    }
    if let Some(christmas) = observed_date(NaiveDate::from_ymd_opt(year, 12, 25).expect("Dec 25"))
        && date == christmas
    {
        return Some("Christmas");
    }

    // Nth-weekday holidays.
    if year >= MLK_FIRST_YEAR && date == nth_weekday_of_month(year, 1, Weekday::Mon, 3) {
        return Some("Martin Luther King Jr. Day"); // 3rd Mon Jan
    }
    if date == nth_weekday_of_month(year, 2, Weekday::Mon, 3) {
        return Some("Presidents' Day"); // 3rd Mon Feb
    }
    if date == last_weekday_of_month(year, 5, Weekday::Mon) {
        return Some("Memorial Day"); // last Mon May
    }
    if date == nth_weekday_of_month(year, 9, Weekday::Mon, 1) {
        return Some("Labor Day"); // 1st Mon Sep
    }
    if date == nth_weekday_of_month(year, 11, Weekday::Thu, 4) {
        return Some("Thanksgiving"); // 4th Thu Nov
    }

    // Good Friday — Easter minus 2 days.
    if date == good_friday(year) {
        return Some("Good Friday");
    }

    None
}

/// NYSE holiday name for a closed HOLIDAY day: a rule-derived holiday name
/// (`rule_based_holiday_name`) or a historical one-off closure name
/// (`historical_closure_name`) — `None` for a weekend or a trading day.
///
/// Deliberately does NOT call `classify` — this is a pure
/// date→name lookup, no ETH/session-boundary concern, so it stays cheap
/// enough to call once per closed day.
pub fn holiday_name(date: NaiveDate) -> Option<&'static str> {
    if matches!(date.weekday(), Weekday::Sat | Weekday::Sun) {
        return None;
    }
    rule_based_holiday_name(date).or_else(|| historical_closure_name(date))
}

/// True iff `date` is a half-day (day after Thanksgiving, Christmas Eve on
/// a weekday that isn't the observed Christmas holiday, or July 3 when
/// July 4 falls Tue/Wed/Thu/Fri).
///
/// Precondition: caller has already verified `date` is not a Holiday, so
/// we don't need to re-check the Christmas-Eve-as-observed-Christmas case
/// (that would have been classified Holiday upstream).
fn is_half_day(date: NaiveDate) -> bool {
    let key = (date.year(), date.month(), date.day());
    // One-off historical half-days (pre-2004 Thursday-holiday convention).
    if HISTORICAL_HALF_DAYS.contains(&key) {
        return true;
    }
    // Suppress rule-based half-days that NYSE did not actually observe
    // (same pre-2004 convention).
    if HISTORICAL_NON_HALF_DAYS.contains(&key) {
        return false;
    }

    let year = date.year();

    // Day after Thanksgiving — Friday; NYSE scheduled early closes from 1992.
    let thanksgiving = nth_weekday_of_month(year, 11, Weekday::Thu, 4);
    if year >= THANKSGIVING_HALF_DAY_FIRST_YEAR && date == thanksgiving + Duration::days(1) {
        return true;
    }

    // Christmas Eve (Dec 24) on a weekday, *and not* the observed Christmas.
    // When Christmas Day falls Sat, observed Christmas shifts to Fri Dec 24 —
    // that case is caught by `is_rule_based_holiday` before we get here, so
    // we only hit Dec 24 here when it's a plain half-day.
    let christmas_eve = NaiveDate::from_ymd_opt(year, 12, 24).expect("Dec 24");
    if date == christmas_eve && !matches!(date.weekday(), Weekday::Sat | Weekday::Sun) {
        return true;
    }

    // July 3 when July 4 is Tue/Wed/Thu/Fri (July 3 is then Mon/Tue/Wed/Thu —
    // always a weekday). July 3 on a Sat/Sun or when July 4 falls Sat/Sun
    // falls through.
    let july_3 = NaiveDate::from_ymd_opt(year, 7, 3).expect("Jul 3");
    let july_4 = NaiveDate::from_ymd_opt(year, 7, 4).expect("Jul 4");
    year >= INDEPENDENCE_HALF_DAY_FIRST_YEAR
        && date == july_3
        && matches!(
            july_4.weekday(),
            Weekday::Tue | Weekday::Wed | Weekday::Thu | Weekday::Fri
        )
}

/// Scheduled NYSE early closes ended at 14:00 through 1992, then moved to
/// 13:00 in 1993. The caller invokes this only after `classify` has selected
/// `EarlyClose`, so this helper need not duplicate the date rules.
fn early_close_rth_close(date: NaiveDate) -> NaiveTime {
    let hour = if date.year() < RTH_13H_CLOSE_FIRST_YEAR {
        RTH_PRE_1993_HALF_DAY_CLOSE_HOUR
    } else {
        RTH_HALF_DAY_CLOSE_HOUR
    };
    NaiveTime::from_hms_opt(hour, 0, 0)
        .expect("invariant: historical RTH early-close hour is valid")
}

// ── Date helpers ───────────────────────────────────────────────────────────

/// Shift `fixed` to its NYSE-observed date: Saturday → preceding Friday,
/// Sunday → following Monday. Returns the fixed date as-is when it falls
/// on a weekday.
fn observed_date(fixed: NaiveDate) -> Option<NaiveDate> {
    match fixed.weekday() {
        Weekday::Sat => Some(fixed - Duration::days(1)),
        Weekday::Sun => Some(fixed + Duration::days(1)),
        _ => Some(fixed),
    }
}

/// nth occurrence of `weekday` in `(year, month)`. Panics on impossible
/// requests (no 5th Monday in a 30-day month that doesn't have one).
fn nth_weekday_of_month(year: i32, month: u32, weekday: Weekday, n: u32) -> NaiveDate {
    let first = NaiveDate::from_ymd_opt(year, month, 1).expect("month 1..=12, day=1");
    let offset = (weekday.num_days_from_monday() + 7 - first.weekday().num_days_from_monday()) % 7;
    let day = 1 + offset + (n - 1) * 7;
    NaiveDate::from_ymd_opt(year, month, day)
        .expect("invariant: nth-weekday always fits within the month for the holidays we model")
}

/// Last occurrence of `weekday` in `(year, month)`. Walks back from the
/// 28th; every month contains at least one of each weekday in days 22–28.
fn last_weekday_of_month(year: i32, month: u32, weekday: Weekday) -> NaiveDate {
    let last_day = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            if is_leap_year(year) {
                29
            } else {
                28
            }
        }
        _ => unreachable!("month is 1..=12"),
    };
    let mut candidate = NaiveDate::from_ymd_opt(year, month, last_day).expect("month last day");
    while candidate.weekday() != weekday {
        candidate -= Duration::days(1);
    }
    candidate
}

fn is_leap_year(year: i32) -> bool {
    (year % 4 == 0 && year % 100 != 0) || (year % 400 == 0)
}

/// Good Friday — the Friday before Easter Sunday. Easter via Gauss's
/// "anonymous Gregorian" algorithm (pure arithmetic, valid for all years
/// 1583 onward on the Gregorian calendar).
fn good_friday(year: i32) -> NaiveDate {
    let easter = easter_sunday(year);
    easter - Duration::days(2)
}

fn easter_sunday(year: i32) -> NaiveDate {
    let a = year % 19;
    let b = year / 100;
    let c = year % 100;
    let d = b / 4;
    let e = b % 4;
    let f = (b + 8) / 25;
    let g = (b - f + 1) / 3;
    let h = (19 * a + b - d - g + 15) % 30;
    let i = c / 4;
    let k = c % 4;
    let l = (32 + 2 * e + 2 * i - h - k) % 7;
    let m = (a + 11 * h + 22 * l) / 451;
    let month = ((h + l - 7 * m + 114) / 31) as u32;
    let day = (((h + l - 7 * m + 114) % 31) + 1) as u32;
    NaiveDate::from_ymd_opt(year, month, day)
        .expect("invariant: Gauss's algorithm yields a valid Mar/Apr date")
}

// ── Tests ──────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;

    fn ymd(y: i32, m: u32, d: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, d).expect("ymd")
    }

    // ── Nth-weekday rules ──────────────────────────────────────────────

    #[test]
    fn mlk_day_2026_is_jan_19() {
        assert_eq!(
            nth_weekday_of_month(2026, 1, Weekday::Mon, 3),
            ymd(2026, 1, 19)
        );
    }

    #[test]
    fn pre_1998_mlk_days_are_open_trading_days() {
        for date in [
            ymd(1990, 1, 15),
            ymd(1993, 1, 18),
            ymd(1996, 1, 15),
            ymd(1997, 1, 20),
        ] {
            assert_eq!(
                UsEquitiesCalendar.classify(date),
                MarketDay::FullSession,
                "{date} predates NYSE's MLK closure"
            );
        }
    }

    #[test]
    fn mlk_day_is_a_holiday_from_1998_onward() {
        for date in [ymd(1998, 1, 19), ymd(2016, 1, 18)] {
            assert_eq!(
                UsEquitiesCalendar.classify(date),
                MarketDay::Holiday,
                "{date} should be an NYSE MLK holiday"
            );
        }
    }

    #[test]
    fn presidents_day_2026_is_feb_16() {
        assert_eq!(
            nth_weekday_of_month(2026, 2, Weekday::Mon, 3),
            ymd(2026, 2, 16)
        );
    }

    #[test]
    fn memorial_day_2026_is_may_25() {
        assert_eq!(
            last_weekday_of_month(2026, 5, Weekday::Mon),
            ymd(2026, 5, 25)
        );
    }

    #[test]
    fn labor_day_2026_is_sep_7() {
        assert_eq!(
            nth_weekday_of_month(2026, 9, Weekday::Mon, 1),
            ymd(2026, 9, 7)
        );
    }

    #[test]
    fn thanksgiving_2026_is_nov_26() {
        assert_eq!(
            nth_weekday_of_month(2026, 11, Weekday::Thu, 4),
            ymd(2026, 11, 26)
        );
    }

    // ── Good Friday (Gauss) ────────────────────────────────────────────

    #[test]
    fn good_friday_2026_is_apr_3() {
        // Easter 2026 = Apr 5 Sunday.
        assert_eq!(good_friday(2026), ymd(2026, 4, 3));
    }

    #[test]
    fn good_friday_2020_is_apr_10() {
        assert_eq!(good_friday(2020), ymd(2020, 4, 10));
    }

    #[test]
    fn good_friday_2025_is_apr_18() {
        assert_eq!(good_friday(2025), ymd(2025, 4, 18));
    }

    // ── Observance shift ───────────────────────────────────────────────

    #[test]
    fn july_4_2026_saturday_observed_friday_july_3() {
        // Jul 4 2026 falls on a Saturday — observed Friday Jul 3.
        assert!(matches!(
            UsEquitiesCalendar.classify(ymd(2026, 7, 3)),
            MarketDay::Holiday
        ));
        // Jul 4 itself is a weekend, not a holiday per MarketDay semantics.
        assert!(matches!(
            UsEquitiesCalendar.classify(ymd(2026, 7, 4)),
            MarketDay::Weekend
        ));
    }

    #[test]
    fn christmas_2027_saturday_observed_friday_dec_24() {
        // Dec 25 2027 falls on a Saturday — observed Friday Dec 24.
        // Dec 24 2027 would otherwise be a Christmas-Eve half-day; the
        // observed-Christmas classification must win.
        assert!(matches!(
            UsEquitiesCalendar.classify(ymd(2027, 12, 24)),
            MarketDay::Holiday
        ));
        assert!(matches!(
            UsEquitiesCalendar.classify(ymd(2027, 12, 25)),
            MarketDay::Weekend
        ));
    }

    #[test]
    fn new_years_2027_friday_no_shift() {
        // Jan 1 2027 is a Friday — observed on the day itself.
        assert!(matches!(
            UsEquitiesCalendar.classify(ymd(2027, 1, 1)),
            MarketDay::Holiday
        ));
    }

    // ── Juneteenth observance boundary ─────────────────────────────────

    #[test]
    fn juneteenth_not_observed_in_2021() {
        assert!(matches!(
            UsEquitiesCalendar.classify(ymd(2021, 6, 19)),
            MarketDay::Weekend // Sat 2021-06-19
        ));
        assert!(matches!(
            UsEquitiesCalendar.classify(ymd(2021, 6, 18)),
            MarketDay::FullSession
        ));
    }

    #[test]
    fn juneteenth_observed_in_2022_on_following_monday() {
        // 2022-06-19 falls Sunday — observed Monday 2022-06-20.
        assert!(matches!(
            UsEquitiesCalendar.classify(ymd(2022, 6, 20)),
            MarketDay::Holiday
        ));
    }

    // ── Half-days ──────────────────────────────────────────────────────

    #[test]
    fn day_after_thanksgiving_2026_is_half_day() {
        let day_after = ymd(2026, 11, 27);
        assert!(matches!(
            UsEquitiesCalendar.classify(day_after),
            MarketDay::EarlyClose { .. }
        ));
        let (open, close) = UsEquitiesCalendar
            .eth_bounds(day_after)
            .expect("half-day has bounds");
        assert_eq!(open, NaiveTime::from_hms_opt(4, 0, 0).unwrap());
        assert_eq!(close, NaiveTime::from_hms_opt(17, 0, 0).unwrap());
    }

    #[test]
    fn christmas_eve_2026_thursday_is_half_day() {
        // Dec 25 2026 falls Friday — not shifted, so Dec 24 2026 Thursday
        // is a plain Christmas-Eve half-day.
        assert!(matches!(
            UsEquitiesCalendar.classify(ymd(2026, 12, 24)),
            MarketDay::EarlyClose { .. }
        ));
    }

    #[test]
    fn july_3_2025_thursday_is_half_day() {
        // Jul 4 2025 is Friday (weekday); Jul 3 2025 is Thursday → half-day.
        assert!(matches!(
            UsEquitiesCalendar.classify(ymd(2025, 7, 3)),
            MarketDay::EarlyClose { .. }
        ));
    }

    #[test]
    fn july_3_2027_saturday_not_half_day() {
        // Jul 4 2027 is Sunday → observed Monday Jul 5. Jul 3 2027 is
        // Saturday — weekend, not a half-day.
        assert!(matches!(
            UsEquitiesCalendar.classify(ymd(2027, 7, 3)),
            MarketDay::Weekend
        ));
    }

    #[test]
    fn verified_pre_2001_independence_early_close_schedule() {
        for date in [ymd(1990, 7, 3), ymd(1991, 7, 3), ymd(1991, 7, 5)] {
            assert_eq!(
                UsEquitiesCalendar.classify(date),
                MarketDay::FullSession,
                "{date} predates the NYSE Independence Day early-close rule"
            );
        }
        assert_eq!(
            UsEquitiesCalendar.classify(ymd(1996, 7, 3)),
            MarketDay::FullSession
        );
        assert!(matches!(
            UsEquitiesCalendar.classify(ymd(1996, 7, 5)),
            MarketDay::EarlyClose { .. }
        ));
    }

    #[test]
    fn verified_pre_2001_thanksgiving_early_close_schedule() {
        for date in [ymd(1990, 11, 23), ymd(1991, 11, 29)] {
            assert_eq!(
                UsEquitiesCalendar.classify(date),
                MarketDay::FullSession,
                "{date} predates NYSE Black Friday early closes"
            );
        }
        assert_eq!(
            UsEquitiesCalendar.rth_bounds(ymd(1992, 11, 27)),
            Some((
                NaiveTime::from_hms_opt(9, 30, 0).unwrap(),
                NaiveTime::from_hms_opt(14, 0, 0).unwrap()
            ))
        );
        assert_eq!(
            UsEquitiesCalendar.rth_bounds(ymd(1993, 11, 26)),
            Some((
                NaiveTime::from_hms_opt(9, 30, 0).unwrap(),
                NaiveTime::from_hms_opt(13, 0, 0).unwrap()
            ))
        );
    }

    #[test]
    fn verified_pre_2001_christmas_and_new_years_early_close_schedule() {
        for date in [ymd(1990, 12, 24), ymd(1991, 12, 24), ymd(1992, 12, 24)] {
            assert_eq!(
                UsEquitiesCalendar.rth_bounds(date).map(|(_, close)| close),
                NaiveTime::from_hms_opt(14, 0, 0),
                "{date} should use the pre-1993 14:00 close"
            );
        }
        for date in [ymd(1997, 12, 24), ymd(1997, 12, 26), ymd(1999, 12, 31)] {
            assert_eq!(
                UsEquitiesCalendar.rth_bounds(date).map(|(_, close)| close),
                NaiveTime::from_hms_opt(13, 0, 0),
                "{date} should use the 13:00 close"
            );
        }
    }

    // ── Historical one-offs ────────────────────────────────────────────

    #[test]
    fn september_11_2001_through_14_closed() {
        for day in 11..=14 {
            assert!(
                matches!(
                    UsEquitiesCalendar.classify(ymd(2001, 9, day)),
                    MarketDay::Holiday
                ),
                "2001-09-{day:02} should be Holiday"
            );
        }
    }

    #[test]
    fn nixon_funeral_closed_1994_04_27() {
        let date = ymd(1994, 4, 27);
        assert_eq!(UsEquitiesCalendar.classify(date), MarketDay::Holiday);
        assert_eq!(holiday_name(date), Some("Richard Nixon funeral"));
    }

    #[test]
    fn hurricane_sandy_closed_2012_10_29_and_30() {
        assert!(matches!(
            UsEquitiesCalendar.classify(ymd(2012, 10, 29)),
            MarketDay::Holiday
        ));
        assert!(matches!(
            UsEquitiesCalendar.classify(ymd(2012, 10, 30)),
            MarketDay::Holiday
        ));
    }

    #[test]
    fn carter_funeral_2025_01_09_closed() {
        assert!(matches!(
            UsEquitiesCalendar.classify(ymd(2025, 1, 9)),
            MarketDay::Holiday
        ));
    }

    // ── Pre-2004 Thursday-holiday convention (historical override) ─────

    #[test]
    fn july_3_2002_wednesday_not_half_day() {
        // Jul 4 2002 Thu — NYSE used Fri-after half-day convention,
        // NOT the modern Wed-before rule.
        assert!(matches!(
            UsEquitiesCalendar.classify(ymd(2002, 7, 3)),
            MarketDay::FullSession
        ));
    }

    #[test]
    fn july_5_2002_friday_half_day() {
        assert!(matches!(
            UsEquitiesCalendar.classify(ymd(2002, 7, 5)),
            MarketDay::EarlyClose { .. }
        ));
    }

    #[test]
    fn december_26_2003_friday_extra_half_day() {
        // Dec 25 2003 Thu — NYSE observed both the normal Christmas Eve
        // half-day Wed 2003-12-24 AND an extra post-Christmas half-day
        // Fri 2003-12-26.
        assert!(matches!(
            UsEquitiesCalendar.classify(ymd(2003, 12, 24)),
            MarketDay::EarlyClose { .. }
        ));
        assert!(matches!(
            UsEquitiesCalendar.classify(ymd(2003, 12, 26)),
            MarketDay::EarlyClose { .. }
        ));
    }

    #[test]
    fn modern_thursday_independence_day_uses_wed_before() {
        // Jul 4 2013 Thu / Jul 4 2019 Thu / Jul 4 2024 Thu — half-day on
        // the Wednesday before (modern rule, 2004+).
        for year in [2013, 2019, 2024] {
            assert!(
                matches!(
                    UsEquitiesCalendar.classify(ymd(year, 7, 3)),
                    MarketDay::EarlyClose { .. }
                ),
                "{year}-07-03 should be half-day under modern rule"
            );
        }
    }

    // ── Weekend + normal session ───────────────────────────────────────

    #[test]
    fn weekday_without_rule_is_full_session() {
        // Tue 2026-04-14 — nothing special.
        assert!(matches!(
            UsEquitiesCalendar.classify(ymd(2026, 4, 14)),
            MarketDay::FullSession
        ));
    }

    #[test]
    fn saturday_is_weekend() {
        assert!(matches!(
            UsEquitiesCalendar.classify(ymd(2026, 4, 18)),
            MarketDay::Weekend
        ));
    }

    // ── eth_bounds ─────────────────────────────────────────────────────

    #[test]
    fn full_session_bounds_are_04_to_20() {
        let (open, close) = UsEquitiesCalendar
            .eth_bounds(ymd(2026, 4, 14))
            .expect("weekday has bounds");
        assert_eq!(open, NaiveTime::from_hms_opt(4, 0, 0).unwrap());
        assert_eq!(close, NaiveTime::from_hms_opt(20, 0, 0).unwrap());
    }

    #[test]
    fn holiday_has_no_bounds() {
        // Memorial Day 2026.
        assert!(UsEquitiesCalendar.eth_bounds(ymd(2026, 5, 25)).is_none());
    }

    #[test]
    fn weekend_has_no_bounds() {
        assert!(UsEquitiesCalendar.eth_bounds(ymd(2026, 4, 18)).is_none());
    }

    // ── rth_bounds ─────────────────────────────────────────────────────

    #[test]
    fn full_session_rth_bounds_are_09_30_to_16_00() {
        let (open, close) = UsEquitiesCalendar
            .rth_bounds(ymd(2026, 4, 14))
            .expect("weekday has RTH bounds");
        assert_eq!(open, NaiveTime::from_hms_opt(9, 30, 0).unwrap());
        assert_eq!(close, NaiveTime::from_hms_opt(16, 0, 0).unwrap());
    }

    #[test]
    fn early_close_rth_bounds_are_09_30_to_13_00() {
        // 2025-11-28 — day after Thanksgiving, a half-day.
        let day_after = ymd(2025, 11, 28);
        assert!(matches!(
            UsEquitiesCalendar.classify(day_after),
            MarketDay::EarlyClose { .. }
        ));
        let (open, close) = UsEquitiesCalendar
            .rth_bounds(day_after)
            .expect("half-day has RTH bounds");
        assert_eq!(open, NaiveTime::from_hms_opt(9, 30, 0).unwrap());
        assert_eq!(close, NaiveTime::from_hms_opt(13, 0, 0).unwrap());
    }

    #[test]
    fn holiday_has_no_rth_bounds() {
        // Memorial Day 2026.
        assert!(UsEquitiesCalendar.rth_bounds(ymd(2026, 5, 25)).is_none());
    }

    #[test]
    fn weekend_has_no_rth_bounds() {
        assert!(UsEquitiesCalendar.rth_bounds(ymd(2026, 4, 18)).is_none());
    }

    /// Tiny test calendar relying on the trait's default `rth_bounds` impl —
    /// proves a venue that hasn't overridden it does NOT inherit NYSE hours.
    struct NoRthCalendar;

    impl ExchangeCalendar for NoRthCalendar {
        fn classify(&self, _date: NaiveDate) -> MarketDay {
            MarketDay::FullSession
        }

        fn eth_bounds(&self, _date: NaiveDate) -> Option<(NaiveTime, NaiveTime)> {
            Some((
                NaiveTime::from_hms_opt(0, 0, 0).unwrap(),
                NaiveTime::from_hms_opt(23, 59, 59).unwrap(),
            ))
        }
    }

    #[test]
    fn default_rth_bounds_is_none() {
        assert!(NoRthCalendar.rth_bounds(ymd(2026, 4, 14)).is_none());
    }

    // ── `holiday_name` ──────────────────────────────────────────────────

    #[test]
    fn holiday_name_juneteenth_2026() {
        assert_eq!(holiday_name(ymd(2026, 6, 19)), Some("Juneteenth"));
    }

    #[test]
    fn holiday_name_thanksgiving_2026() {
        assert_eq!(holiday_name(ymd(2026, 11, 26)), Some("Thanksgiving"));
    }

    #[test]
    fn holiday_name_covers_every_rule_based_holiday_2026() {
        // One year's full rule-based set, each paired with its expected
        // display name — also exercises the fixed-date-with-observance-
        // shift branches (none land on a weekend in 2026, but the
        // `observed_date` shift is exercised by `is_rule_based_holiday`'s
        // own test coverage elsewhere in this file).
        let cases: &[(NaiveDate, &str)] = &[
            (ymd(2026, 1, 1), "New Year's Day"),
            (ymd(2026, 1, 19), "Martin Luther King Jr. Day"),
            (ymd(2026, 2, 16), "Presidents' Day"),
            (ymd(2026, 4, 3), "Good Friday"),
            (ymd(2026, 5, 25), "Memorial Day"),
            (ymd(2026, 6, 19), "Juneteenth"),
            (ymd(2026, 7, 3), "Independence Day"), // Jul 4 2026 is a Sat → observed Fri Jul 3
            (ymd(2026, 9, 7), "Labor Day"),
            (ymd(2026, 11, 26), "Thanksgiving"),
            (ymd(2026, 12, 25), "Christmas"),
        ];
        for &(date, expected) in cases {
            assert_eq!(
                holiday_name(date),
                Some(expected),
                "{date} should resolve to {expected}"
            );
        }
    }

    #[test]
    fn holiday_name_none_for_a_saturday() {
        // 2026-04-18 is a Saturday (also asserted closed elsewhere via
        // `weekend_has_no_rth_bounds`).
        assert_eq!(holiday_name(ymd(2026, 4, 18)), None);
    }

    #[test]
    fn holiday_name_none_for_a_normal_trading_day() {
        assert_eq!(holiday_name(ymd(2026, 4, 14)), None);
    }

    #[test]
    fn holiday_name_covers_historical_one_offs() {
        assert_eq!(holiday_name(ymd(2001, 9, 11)), Some("September 11 attacks"));
        assert_eq!(holiday_name(ymd(2012, 10, 29)), Some("Hurricane Sandy"));
        assert_eq!(holiday_name(ymd(2025, 1, 9)), Some("Jimmy Carter funeral"));
    }

    #[test]
    fn holiday_name_method_matches_free_function() {
        let date = ymd(2026, 6, 19);
        assert_eq!(
            UsEquitiesCalendar.holiday_name(date),
            holiday_name(date),
            "the &self method must delegate to the free function verbatim"
        );
    }

    #[test]
    fn is_rule_based_holiday_agrees_with_holiday_name_is_some() {
        // `is_rule_based_holiday` is `.is_some()` over `rule_based_holiday_
        // name` — proved indirectly here via `classify`, since the private
        // helper isn't reachable from a doc example. A holiday must
        // classify Holiday AND carry a name; a trading day must do neither.
        assert!(matches!(
            UsEquitiesCalendar.classify(ymd(2026, 6, 19)),
            MarketDay::Holiday
        ));
        assert!(holiday_name(ymd(2026, 6, 19)).is_some());
        assert!(!matches!(
            UsEquitiesCalendar.classify(ymd(2026, 4, 14)),
            MarketDay::Holiday
        ));
        assert!(holiday_name(ymd(2026, 4, 14)).is_none());
    }
}
