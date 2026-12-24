//! A symbol's day as a quote header states it: the previous close, the
//! day's change, the extended-hours change, the session word and the next
//! session. [`day`] reads the closes once a session; [`figures`] is the one
//! pure function over them and the last price; [`stated_figures`] the same
//! under the day a quote's own provider states, which `stream quotes` and
//! `get/quotes` both serve; [`session_volume`] the session's volume so far.
//!
//! The reference session `S` of an equity or index flips at its regular open,
//! so before it (pre-market, the overnight, a weekend) `change` is the last
//! session's and an equity's `session_change` the move since its close (an
//! index or option has no session but its regular one). A future's is its trade date. Every previous close
//! Taji works out is [`close_before`]'s: the daily bar of the trading day before,
//! exactly as the vendor serves it, for the header, the watchlist and a chart's
//! line (the day before its newest bar's [`trading_day`]) alike. A quote whose
//! provider states a previous close is on that one instead, where [`standing`]
//! keeps it: one stated with no change beside it only on `S`'s own date and until
//! it ends, as from there to the next open it may be `S`'s own close.

use std::collections::BTreeMap;

use jiff::civil::Date;
use rust_decimal::Decimal;
use serde::Serialize;
use taji_brokerage::calendar::{self, SessionCalendar};
use taji_brokerage::read::StatedDay;
use taji_brokerage::{
    DataProduct, EquitySession, Get, InstrumentClass, Policy, ReadError, Subject,
};
use taji_types::Timeframe;

use crate::hub::HistoryPlane;

/// How far back a read reaches for the previous session: past any holiday run.
const LOOKBACK_DAYS: i64 = 10;

/// How long a previous close not served waits to be read again, by the quote
/// day and a chart's line alike: a vendor's daily bar of the day just ended
/// can land after the next day began, and a listing's first day has none.
pub const PREV_REREAD_S: i64 = 15 * 60;

/// What [`figures`] needs beyond the last price, read once a session.
#[derive(Debug, Clone, PartialEq)]
pub struct Day {
    pub class: InstrumentClass,
    /// The item's key, which names how late its regular session closes
    /// ([`calendar::close_lag`]).
    pub symbol: String,
    /// `S`: the session the figures are of.
    pub session_date: Date,
    /// [`close_before`] `S`.
    pub prev_close: Option<Decimal>,
    /// `S`'s regular close once its regular session ended.
    pub regular_close: Option<Decimal>,
    /// `None` for a market that never closes.
    pub cal: Option<SessionCalendar>,
}

/// The figures of a [`Day`] at an instant; decimals serialize as strings.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Figures {
    pub prev_close: Option<Decimal>,
    pub change: Option<Decimal>,
    pub change_pct: Option<Decimal>,
    /// The session's regular close once it ended: the price `change` is of.
    pub session_close: Option<Decimal>,
    /// `pre`, `regular`, `post`, `overnight` or `closed`; `None` for forex.
    pub session: Option<&'static str>,
    pub session_change: Option<Decimal>,
    pub session_change_pct: Option<Decimal>,
    pub next: Option<Next>,
}

/// The next session word and the UTC second it starts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Next {
    pub session: &'static str,
    pub at: i64,
}

impl Day {
    /// `item`'s `S` at `now`, nothing read.
    #[must_use]
    pub fn of(item: &Subject, now: jiff::Timestamp) -> Self {
        let (class, symbol) = (item.class().unwrap_or(InstrumentClass::Equity), item.key());
        let cal = SessionCalendar::of_class(class, &symbol);
        let session_date = match (class, cal) {
            (InstrumentClass::Future, Some(cal)) => future_date(cal, now),
            (InstrumentClass::Forex, _) => pair_date(now),
            (_, Some(cal)) => equity_session(cal, now).map(|s| s.date),
            _ => None,
        }
        .unwrap_or_else(|| now.to_zoned_datetime(jiff::tz::TimeZone::UTC).date());
        Self {
            class,
            symbol,
            session_date,
            prev_close: None,
            regular_close: None,
            cal,
        }
    }
}

/// `item`'s [`Day`] at `now` off `plane`: daily bars over the last
/// [`LOOKBACK_DAYS`], [`close_before`]'s close among them, and one minutes
/// read for `S`'s regular close where the dailies lack it. Until `S` ends
/// only the dailies before its date are read, closed bars a store holds
/// whole, so a second read that session asks no vendor. Buys nothing
/// (`Policy::default()`): a source that would charge, or none, leaves a close
/// `None`.
///
/// # Errors
/// A read the vendor failed, not one no source serves.
pub async fn day(
    plane: &dyn HistoryPlane,
    item: &Subject,
    now: jiff::Timestamp,
) -> Result<Day, ReadError> {
    let mut day = Day::of(item, now);
    let ended = ended(&day, now);
    let to = match day.session_date.to_zoned_datetime(jiff::tz::TimeZone::UTC) {
        Ok(midnight) if !ended => midnight.timestamp().as_second(),
        _ => now.as_second(),
    };
    let from = now.as_second() - LOOKBACK_DAYS * 86_400;
    let dailies = daily_closes(plane, item, from, to).await?;
    day.prev_close =
        day_before(item, day.session_date).and_then(|prev| dailies.get(&prev).copied());
    match (day.class, day.cal) {
        (InstrumentClass::Future, Some(cal)) => {
            if ended {
                day.regular_close = dailies.get(&day.session_date).copied();
                if day.regular_close.is_none()
                    && let Some((open, close)) = calendar::hours(cal, day.session_date)
                {
                    day.regular_close = last_minute(plane, item, open, close).await?;
                }
            }
        }
        (_, Some(cal)) => {
            if let Some(s) = regular(&day, cal, day.session_date).filter(|_| ended) {
                day.regular_close = dailies.get(&s.date).copied();
                if day.regular_close.is_none() {
                    day.regular_close = last_minute(plane, item, s.open, s.close).await?;
                }
            }
        }
        (_, None) => {}
    }
    Ok(day)
}

/// `day`'s figures with `last` (its price and second) at `now`. The
/// extended-hours change is a last traded after the regular close, `None`
/// where nothing traded past it.
#[must_use]
pub fn figures(day: &Day, last: Option<(Decimal, i64)>, now: jiff::Timestamp) -> Figures {
    stated_figures(day, StatedDay::default(), last, now)
}

/// What of `stated` is `day`'s at `now`. A previous close carries no date: with
/// its change beside it the provider is on one base by itself; alone it is
/// `S`'s on `S`'s own date in its market's zone (New York, a coin's UTC) until
/// `S` ends, and nothing after it: Robinhood's is `S`'s own close from there.
#[must_use]
pub fn standing(day: &Day, stated: StatedDay, now: jiff::Timestamp) -> StatedDay {
    let today = match day.cal {
        Some(_) => ny_date(now),
        None => now.to_zoned_datetime(jiff::tz::TimeZone::UTC).date(),
    };
    if stated.change.is_some() || (today == day.session_date && !ended(day, now)) {
        stated
    } else {
        StatedDay::default()
    }
}

/// [`figures`] under `stated`, the day the quote's provider states: its three
/// day figures are [`on_one_base`]'s off what of it is [`standing`], the
/// extended-hours change Taji's own.
#[must_use]
pub fn stated_figures(
    day: &Day,
    stated: StatedDay,
    last: Option<(Decimal, i64)>,
    now: jiff::Timestamp,
) -> Figures {
    let (session, next) = match (day.class, day.cal) {
        (InstrumentClass::Future, Some(cal)) => future_session(cal, now),
        (_, Some(cal)) => equity_word(day, cal, now),
        (InstrumentClass::Crypto, None) => (Some("regular"), next_utc_day(now)),
        _ => (None, None),
    };
    let ended = ended(day, now);
    let session_close = day.regular_close.filter(|_| ended);
    let price = if ended {
        session_close
    } else {
        last.map(|(price, _)| price)
    };
    let regular = on_one_base(standing(day, stated, now), day.prev_close, price);
    let past = |at: i64| extended_from(day).is_some_and(|close| at > close.as_second());
    let session_change = last
        .filter(|&(_, at)| ended && past(at))
        .zip(session_close)
        .map(|((p, _), close)| p - close);
    Figures {
        prev_close: regular.prev_close,
        change: regular.change,
        change_pct: regular.change_pct,
        session_close,
        session,
        session_change,
        session_change_pct: pct(session_change, session_close),
        next,
    }
}

/// The day's change on one base: `stated`'s previous close, else `taji`'s. A
/// change or percent is as stated where its base is stated with it, else
/// worked out, `price` less that base: one stated alone names no base to share.
#[must_use]
pub fn on_one_base(stated: StatedDay, taji: Option<Decimal>, price: Option<Decimal>) -> StatedDay {
    let prev_close = stated.prev_close.or(taji);
    let beside = Some(stated).filter(|s| s.prev_close.is_some());
    let change = beside
        .and_then(|s| s.change)
        .or_else(|| Some(price? - prev_close?));
    StatedDay {
        prev_close,
        change,
        change_pct: beside
            .and_then(|s| s.change_pct)
            .or_else(|| pct(change, prev_close)),
    }
}

/// Whether `day`'s `S` has ended at `now`: a future's trading hours, else
/// its regular session.
fn ended(day: &Day, now: jiff::Timestamp) -> bool {
    match (day.class, day.cal) {
        (InstrumentClass::Future, Some(cal)) => hours_ended(cal, day.session_date, now),
        (_, Some(cal)) => regular(day, cal, day.session_date).is_some_and(|s| s.close <= now),
        _ => false,
    }
}

/// When `day`'s regular session closes, where its instrument trades past
/// that close ([`trades_past_close`]): an extended-hours move is a trade after
/// it.
#[must_use]
pub fn extended_from(day: &Day) -> Option<jiff::Timestamp> {
    let cal = day.cal.filter(|_| trades_past_close(day))?;
    regular(day, cal, day.session_date).map(|s| s.close)
}

/// Whether `day`'s instrument trades past its regular close, so has an
/// extended-hours change: an equity's alone, an index and an option having
/// one session and a future its own hours.
#[must_use]
pub fn trades_past_close(day: &Day) -> bool {
    use InstrumentClass as C;
    !matches!(day.class, C::Future | C::Index | C::Option) && day.cal.is_some()
}

/// The close a position held into `item`'s day P&L day at `now`
/// ([`day_start`]) is measured from, as the brokers' day P&L measures it:
/// [`close_before`] that day's date, so one value per day, the 18:00 Globex
/// roll and a weekend moving nothing; a coin's the close of its last minute
/// before its day starts (16:00 New York). `None` where that bar is not
/// served yet.
///
/// # Errors
/// A read the vendor failed, not one no source serves.
pub async fn prior_close(
    plane: &dyn HistoryPlane,
    item: &Subject,
    now: jiff::Timestamp,
) -> Result<Option<Decimal>, ReadError> {
    let class = item.class().unwrap_or(InstrumentClass::Equity);
    if class == InstrumentClass::Crypto {
        let Ok(start) = jiff::Timestamp::from_second(day_start(class, now)) else {
            return Ok(None);
        };
        return last_minute(
            plane,
            item,
            start - jiff::SignedDuration::from_hours(1),
            start,
        )
        .await;
    }
    close_before(plane, item, ny_date(now)).await
}

/// Where a `class` instrument's day P&L day holding `now` begins, UTC
/// seconds: a coin's at 16:00 New York of the previous NYSE session's date,
/// as a stock's prior close; every other's at midnight New York. `0` where
/// no session is found.
#[must_use]
pub fn day_start(class: InstrumentClass, now: jiff::Timestamp) -> i64 {
    if class == InstrumentClass::Crypto {
        return session_before(SessionCalendar::UsEquities, ny_date(now))
            .and_then(|s| calendar::et_wall_instant(s.date, 16, 0))
            .map_or(0, |at| at.as_second());
    }
    now.to_zoned_datetime(ny())
        .start_of_day()
        .map_or(0, |midnight| midnight.timestamp().as_second())
}

/// A coin's next day, `regular` from the next 00:00 UTC.
fn next_utc_day(now: jiff::Timestamp) -> Option<Next> {
    let today = now.to_zoned_datetime(jiff::tz::TimeZone::UTC).date();
    let midnight = today
        .tomorrow()
        .ok()?
        .to_zoned_datetime(jiff::tz::TimeZone::UTC);
    Some(Next {
        session: "regular",
        at: midnight.ok()?.timestamp().as_second(),
    })
}

/// When a daily read the vendor failed is asked again: 60 s on, doubling per
/// consecutive failure to 15 min.
#[derive(Debug, Default)]
pub struct Backoff {
    failures: u32,
    until: i64,
}

impl Backoff {
    /// Whether a failed read is due again at `now` (UTC s).
    #[must_use]
    pub fn due(&self, now: i64) -> bool {
        self.failures > 0 && now >= self.until
    }

    fn failed(&mut self, now: i64) {
        self.until = now + (60_i64 << self.failures.min(4)).min(15 * 60);
        self.failures += 1;
    }
}

/// The volume of `item`'s session `S` at `now` (as [`Day::of`] names it): its
/// daily bar's, running or closed, as the vendor states it. Where none is
/// served, or its read failed and `daily` holds it back, its minutes' volumes
/// summed, an equity's or index's regular minutes, a future's its trade date's,
/// a coin's its UTC day's; `None` where no minute is served either.
///
/// # Errors
/// A minutes' read the vendor failed, not one no source serves.
pub async fn session_volume(
    plane: &dyn HistoryPlane,
    item: &Subject,
    now: jiff::Timestamp,
    daily: &mut Backoff,
) -> Result<Option<Decimal>, ReadError> {
    let day = Day::of(item, now);
    if daily.failures == 0 || daily.due(now.as_second()) {
        match daily_volume(plane, item, day.session_date, now).await {
            Ok(volume) => {
                *daily = Backoff::default();
                if volume.is_some() {
                    return Ok(volume);
                }
            }
            Err(failed) => {
                let why = crate::hub::reason(&failed);
                log::warn!("quotes: no daily volume for {item}: {why}");
                daily.failed(now.as_second());
            }
        }
    }
    let span = match (day.class, day.cal) {
        (InstrumentClass::Future, Some(cal)) => calendar::hours(cal, day.session_date),
        (_, Some(cal)) => regular(&day, cal, day.session_date).map(|s| (s.open, s.close)),
        (_, None) => day
            .session_date
            .to_zoned_datetime(jiff::tz::TimeZone::UTC)
            .ok()
            .map(|midnight| (midnight.timestamp(), now)),
    };
    let Some((open, close)) = span else {
        return Ok(None);
    };
    let to = close.min(now).as_second();
    let minutes = bars(plane, item, Timeframe::OneMinute, open.as_second(), to).await?;
    Ok(minutes
        .iter()
        .filter(|bar| (open.as_second()..to).contains(&bar.time))
        .map(|bar| bar.volume)
        .reduce(|sum, volume| sum + volume))
}

/// The volume `item`'s daily bar of `date` states at `now`, the running day's
/// kept; `None` where that bar is not served or states none.
async fn daily_volume(
    plane: &dyn HistoryPlane,
    item: &Subject,
    date: Date,
    now: jiff::Timestamp,
) -> Result<Option<Decimal>, ReadError> {
    let Ok(midnight) = date.to_zoned_datetime(jiff::tz::TimeZone::UTC) else {
        return Ok(None);
    };
    let (from, to) = (midnight.timestamp().as_second(), now.as_second());
    // A future's trade date can begin before its UTC midnight.
    if from >= to {
        return Ok(None);
    }
    let dailies = served(plane, item, Timeframe::Daily, (from, to), None).await?;
    Ok((dailies.iter())
        .find(|bar| bar.time == from && !bar.volume.is_zero())
        .map(|bar| bar.volume))
}

/// The trading day of `item`'s `timeframe` bar starting at `time` in the
/// `session` view: an equity's, option's or index's New York date, in the 24h
/// view its 24h day's ([`calendar::h24_date`]); a future's trade date, from its
/// Globex open; a coin's UTC date; a pair's [`pair_date`]. `None` on daily
/// and coarser bars and for a series.
#[must_use]
pub fn trading_day(
    item: &Subject,
    timeframe: Timeframe,
    session: EquitySession,
    time: i64,
) -> Option<Date> {
    if !timeframe.is_intraday() {
        return None;
    }
    let ts = jiff::Timestamp::from_second(time).ok()?;
    let class = item.class()?;
    match (class, SessionCalendar::of_class(class, &item.key())) {
        (InstrumentClass::Forex, _) => pair_date(ts),
        (InstrumentClass::Future | InstrumentClass::FutureOption, Some(cal)) => {
            future_date(cal, ts)
        }
        (_, Some(_)) if session == EquitySession::H24 => calendar::h24_date(ts),
        (_, Some(_)) => Some(ny_date(ts)),
        (_, None) => Some(ts.to_zoned_datetime(jiff::tz::TimeZone::UTC).date()),
    }
}

/// A pair's trading day at `ts`: its UTC date, but Friday's while forex is
/// shut (Friday 17:00 to Sunday 17:00 New York, [`calendar::forex_day`]), as
/// equities and futures keep Friday's over the weekend. Every vendor stamps a
/// pair's daily bar at a UTC midnight, so the one of the day before it
/// ([`day_before`]) has closed by `ts`.
fn pair_date(ts: jiff::Timestamp) -> Option<Date> {
    if calendar::forex_day(ts).is_some() {
        return Some(ts.to_zoned_datetime(jiff::tz::TimeZone::UTC).date());
    }
    days(ny_date(ts), -1).find(|d| d.weekday() == jiff::civil::Weekday::Friday)
}

/// The close of the daily bar of the trading day before `day` exactly as the
/// vendor serves it: a future's previous trade date's, an equity's, option's
/// or index's previous session's, a coin's previous UTC date's, a pair's
/// previous UTC weekday's. Buys nothing; `None` where that bar is not served.
///
/// # Errors
/// A read the vendor failed, not one no source serves.
pub async fn close_before(
    plane: &dyn HistoryPlane,
    item: &Subject,
    day: Date,
) -> Result<Option<Decimal>, ReadError> {
    let Some((prev, midnight)) = day_before(item, day)
        .and_then(|prev| Some((prev, prev.to_zoned_datetime(jiff::tz::TimeZone::UTC).ok()?)))
    else {
        return Ok(None);
    };
    let from = midnight.timestamp();
    let to = from + jiff::SignedDuration::from_hours(24);
    let dailies = daily_closes(plane, item, from.as_second(), to.as_second()).await?;
    Ok(dailies.get(&prev).copied())
}

/// The trading day before `day`: a future's previous trade date, an equity's,
/// option's or index's previous session, a coin's previous UTC date, a pair's
/// previous UTC weekday (a vendor's Sunday stub bar is not a day).
#[must_use]
pub fn day_before(item: &Subject, day: Date) -> Option<Date> {
    use jiff::civil::Weekday::{Saturday, Sunday};
    match (item.class(), SessionCalendar::of_item(item)) {
        (Some(InstrumentClass::Future | InstrumentClass::FutureOption), Some(cal)) => {
            trading_day_before(cal, day)
        }
        (Some(InstrumentClass::Forex), _) => {
            days(day.yesterday().ok()?, -1).find(|d| !matches!(d.weekday(), Saturday | Sunday))
        }
        (_, Some(cal)) => session_before(cal, day).map(|s| s.date),
        (_, None) => day.yesterday().ok(),
    }
}

fn pct(change: Option<Decimal>, base: Option<Decimal>) -> Option<Decimal> {
    let (change, base) = change.zip(base.filter(|b| *b > Decimal::ZERO))?;
    Some((change / base * Decimal::ONE_HUNDRED).round_dp(4))
}

fn ny() -> jiff::tz::TimeZone {
    jiff::tz::TimeZone::get("America/New_York").expect("tzdb has America/New_York")
}

fn ny_date(ts: jiff::Timestamp) -> Date {
    ts.to_zoned_datetime(ny()).date()
}

/// Dates from `date` stepping `by` days, [`LOOKBACK_DAYS`] + 5 of them.
fn days(date: Date, by: i64) -> impl Iterator<Item = Date> {
    (0..LOOKBACK_DAYS + 5)
        .filter_map(move |k| date.checked_add(jiff::Span::new().days(k * by)).ok())
}

/// The newest session whose regular open is at or before `now`.
fn equity_session(cal: SessionCalendar, now: jiff::Timestamp) -> Option<calendar::Session> {
    days(ny_date(now), -1)
        .filter_map(|d| cal.session(d))
        .find(|s| s.open <= now)
}

/// `date`'s regular session of `day`'s item on `cal`: a US one
/// [`calendar::us_session`]'s (an index to 16:10, an index or ETF option to
/// 16:15, an expiring PM index series to 16:00), as its chart's.
fn regular(day: &Day, cal: SessionCalendar, date: Date) -> Option<calendar::Session> {
    match cal {
        SessionCalendar::UsEquities => calendar::us_session(day.class, &day.symbol, date),
        _ => cal.session(date),
    }
}

fn session_before(cal: SessionCalendar, date: Date) -> Option<calendar::Session> {
    days(date.yesterday().ok()?, -1).find_map(|d| cal.session(d))
}

/// An equity's word at `now` outside its extended hours and the next one:
/// `overnight` in the night before a session day ([`calendar::overnight`],
/// its chart's word) until its pre-market, else `closed` until that night.
fn off_hours(cal: SessionCalendar, now: jiff::Timestamp) -> (Option<&'static str>, Option<Next>) {
    let next = |session, at: jiff::Timestamp| {
        Some(Next {
            session,
            at: at.as_second(),
        })
    };
    let Some((date, pre)) = days(ny_date(now), 1)
        .find_map(|d| Some((d, calendar::extended(cal, d)?.0)).filter(|(_, pre)| *pre > now))
    else {
        return (Some("closed"), None);
    };
    if calendar::overnight(now) {
        return (Some("overnight"), next("pre", pre));
    }
    let night = calendar::h24(date).and_then(|(open, _)| next("overnight", open));
    (Some("closed"), night)
}

/// The regular open of `day`'s item's first session day after `date`.
fn next_open(day: &Day, cal: SessionCalendar, date: Date) -> Option<Next> {
    let s = days(date.tomorrow().ok()?, 1).find_map(|d| regular(day, cal, d))?;
    Some(Next {
        session: "regular",
        at: s.open.as_second(),
    })
}

/// An equity's, option's or index's session word at `now` and the next one,
/// its regular hours [`regular`]'s. An index or option has that one session,
/// `closed` outside it (SP:SPX, 0930-1610; an option's root's,
/// [`calendar::close_lag`]); an equity's pre, post and [`off_hours`] wrap it.
fn equity_word(
    day: &Day,
    cal: SessionCalendar,
    now: jiff::Timestamp,
) -> (Option<&'static str>, Option<Next>) {
    let today = ny_date(now);
    let next = |session, at: jiff::Timestamp| {
        Some(Next {
            session,
            at: at.as_second(),
        })
    };
    if matches!(day.class, InstrumentClass::Index | InstrumentClass::Option) {
        return match regular(day, cal, today) {
            Some(s) if now < s.open => (Some("closed"), next("regular", s.open)),
            Some(s) if now < s.close => (Some("regular"), next("closed", s.close)),
            _ => (Some("closed"), next_open(day, cal, today)),
        };
    }
    if let (Some(s), Some((pre, end))) = (regular(day, cal, today), calendar::extended(cal, today))
        && now >= pre
    {
        if now < s.open {
            return (Some("pre"), next("regular", s.open));
        }
        if now < s.close {
            return (Some("regular"), next("post", s.close));
        }
        if now < end {
            let after = if calendar::overnight(end) {
                "overnight"
            } else {
                "closed"
            };
            return (Some("post"), next(after, end));
        }
    }
    off_hours(cal, now)
}

/// A future's trade date at `now`, else the newest whose hours ended.
fn future_date(cal: SessionCalendar, now: jiff::Timestamp) -> Option<Date> {
    calendar::trade_date(cal, now.as_microsecond())
        .or_else(|| days(ny_date(now).tomorrow().ok()?, -1).find(|d| hours_ended(cal, *d, now)))
}

fn hours_ended(cal: SessionCalendar, date: Date, now: jiff::Timestamp) -> bool {
    calendar::hours(cal, date).is_some_and(|(_, close)| close <= now)
}

fn trading_day_before(cal: SessionCalendar, date: Date) -> Option<Date> {
    days(date.yesterday().ok()?, -1).find(|d| calendar::hours(cal, *d).is_some())
}

/// A future is `regular` inside its trade date's hours, else `closed` (the
/// daily break too).
fn future_session(
    cal: SessionCalendar,
    now: jiff::Timestamp,
) -> (Option<&'static str>, Option<Next>) {
    if let Some(date) = calendar::trade_date(cal, now.as_microsecond()) {
        let next = calendar::hours(cal, date).map(|(_, close)| Next {
            session: "closed",
            at: close.as_second(),
        });
        return (Some("regular"), next);
    }
    let next = days(ny_date(now), 1)
        .filter_map(|d| calendar::hours(cal, d))
        .find(|(open, _)| *open > now)
        .map(|(open, _)| Next {
            session: "regular",
            at: open.as_second(),
        });
    (Some("closed"), next)
}

/// Whether a refusal means no source serves it free, which leaves a close
/// `None`, rather than a failed read.
fn unserved(error: &ReadError) -> bool {
    matches!(
        error,
        ReadError::FetchFirst { .. }
            | ReadError::NotServed { .. }
            | ReadError::NotLinked { .. }
            | ReadError::NotListed { .. }
    )
}

/// The closed bars of `item` in `[from, to)`.
async fn bars(
    plane: &dyn HistoryPlane,
    item: &Subject,
    timeframe: Timeframe,
    from: i64,
    to: i64,
) -> Result<Vec<taji_types::OHLCV>, ReadError> {
    let at = Some(taji_types::clock::now().as_second());
    served(plane, item, timeframe, (from, to), at).await
}

/// The bars of `item` in `[from, to)` known `at`; with no `at`, the running
/// one too.
async fn served(
    plane: &dyn HistoryPlane,
    item: &Subject,
    timeframe: Timeframe,
    (from, to): (i64, i64),
    at: Option<i64>,
) -> Result<Vec<taji_types::OHLCV>, ReadError> {
    let g = Get {
        timeframe: Some(timeframe),
        from: Some(from),
        at,
        ..Get::new(DataProduct::Bars, vec![item.clone()], to)
    };
    let paid = crate::hub::store::Paid::default();
    match crate::hub::sole_part(plane.fetch(&g, &Policy::default(), &paid).await) {
        Ok(part) => Ok(part
            .rows
            .batch()
            .map(taji_brokerage::read::ohlcv)
            .unwrap_or_default()),
        Err(error) if unserved(&error) => Ok(Vec::new()),
        Err(error) => Err(error),
    }
}

/// Each daily bar's close by its date (a daily bar's `time` is its date's
/// UTC midnight).
async fn daily_closes(
    plane: &dyn HistoryPlane,
    item: &Subject,
    from: i64,
    to: i64,
) -> Result<BTreeMap<Date, Decimal>, ReadError> {
    Ok(bars(plane, item, Timeframe::Daily, from, to)
        .await?
        .into_iter()
        .filter_map(|bar| {
            let at = jiff::Timestamp::from_second(bar.time).ok()?;
            Some((
                at.to_zoned_datetime(jiff::tz::TimeZone::UTC).date(),
                bar.close,
            ))
        })
        .collect())
}

/// The close of the last minute in `[open, close)`.
async fn last_minute(
    plane: &dyn HistoryPlane,
    item: &Subject,
    open: jiff::Timestamp,
    close: jiff::Timestamp,
) -> Result<Option<Decimal>, ReadError> {
    let minutes = bars(
        plane,
        item,
        Timeframe::OneMinute,
        open.as_second(),
        close.as_second(),
    )
    .await?;
    Ok(minutes
        .iter()
        .rfind(|bar| bar.time < close.as_second())
        .map(|bar| bar.close))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn it(text: &str) -> Subject {
        text.parse().unwrap()
    }

    fn at(text: &str) -> jiff::Timestamp {
        text.parse().expect("an instant")
    }

    fn d(text: &str) -> Decimal {
        text.parse().expect("a decimal")
    }

    fn next(session: &'static str, when: &str) -> Option<Next> {
        Some(Next {
            session,
            at: at(when).as_second(),
        })
    }

    /// A plane serving bars alone, each `(timeframe, bar)` inside the ask's
    /// `[from, to)`.
    struct Barred(Vec<(Timeframe, taji_types::OHLCV)>);

    #[async_trait::async_trait]
    impl HistoryPlane for Barred {
        async fn fetch(
            &self,
            ask: &taji_brokerage::Get,
            _: &Policy,
            _: &crate::hub::store::Paid,
        ) -> Result<taji_brokerage::Answer, ReadError> {
            if ask.product != DataProduct::Bars {
                return Err(ReadError::NotServed {
                    tried: Vec::new(),
                    product: ask.product,
                    class: Some(InstrumentClass::Equity),
                    skipped: Vec::new(),
                    reason: "bars alone".into(),
                });
            }
            let rows: Vec<taji_types::OHLCV> = self
                .0
                .iter()
                .filter(|(tf, bar)| {
                    Some(*tf) == ask.timeframe
                        && ask.from.is_none_or(|from| bar.time >= from)
                        && bar.time < ask.to
                        // The hub cuts the running day of a read `at` a time.
                        && (*tf != Timeframe::Daily
                            || ask.at.is_none()
                            || bar.time + 86_400 <= ask.to)
                })
                .map(|(_, bar)| *bar)
                .collect();
            Ok(crate::hub::bars_answer(ask, None, &rows))
        }
    }

    fn bar(time: &str, close: &str) -> taji_types::OHLCV {
        let close = d(close);
        taji_types::OHLCV {
            time: at(time).as_second(),
            open: close,
            high: close,
            low: close,
            close,
            volume: Decimal::ONE,
            vwap: None,
            ..taji_types::OHLCV::default()
        }
    }

    fn prior(plane: &dyn HistoryPlane, item: &str, now: &str) -> Option<Decimal> {
        futures_util::FutureExt::now_or_never(prior_close(plane, &it(item), at(now)))
            .expect("a sync plane")
            .expect("a read")
    }

    /// The daily close of the last trading day before the date: Friday's all
    /// weekend and on Monday, a future's 18:00 roll moving nothing, never the
    /// date's own bar. `None` until that daily bar is served, its minutes or not.
    #[test]
    fn a_dates_prior_close_is_the_daily_close_before_it_or_none_until_served() {
        use Timeframe::{Daily, OneMinute};
        let week = &[
            (Daily, "2026-10-16T00:00:00Z", "99"),
            (Daily, "2026-10-20T00:00:00Z", "102"),
            (Daily, "2026-10-21T00:00:00Z", "105"),
        ][..];
        let est = &[
            (Daily, "2026-10-30T00:00:00Z", "98"),
            (Daily, "2026-11-02T00:00:00Z", "97"),
        ][..];
        let unlanded = &[(OneMinute, "2026-10-20T19:59:00Z", "101.98")][..];
        let landed = &[
            (OneMinute, "2026-10-20T19:59:00Z", "101.98"),
            (Daily, "2026-10-20T00:00:00Z", "102.10"),
        ][..];
        let es_week = &[
            (Daily, "2026-10-20T00:00:00Z", "5000.25"),
            (Daily, "2026-10-21T00:00:00Z", "6820"),
            (Daily, "2026-10-23T00:00:00Z", "6850.5"),
            (Daily, "2026-10-26T00:00:00Z", "6870"),
        ][..];
        let es_days = &[
            (Daily, "2026-10-20T00:00:00Z", "6810"),
            (Daily, "2026-10-21T00:00:00Z", "6900"),
        ][..];
        let (aapl, es) = ("equity:AAPL", "future:ESZ26");
        for (case, bars, item, now, want) in [
            ("Wednesday", week, aapl, WEDNESDAY, Some("102")),
            ("Saturday", week, aapl, "2026-10-17T04:00:00Z", Some("99")),
            ("Sunday", week, aapl, "2026-10-18T04:00:00Z", Some("99")),
            ("Monday", week, aapl, "2026-10-19T04:00:00Z", Some("99")),
            (
                "an EST Monday",
                est,
                aapl,
                "2026-11-02T05:00:00Z",
                Some("98"),
            ),
            ("minutes alone", unlanded, aapl, WEDNESDAY, None),
            ("the daily landed", landed, aapl, WEDNESDAY, Some("102.10")),
            ("ES past the roll", es_week, es, WEDNESDAY, Some("5000.25")),
            (
                "ES Saturday",
                es_week,
                es,
                "2026-10-24T04:00:00Z",
                Some("6850.5"),
            ),
            (
                "ES Sunday",
                es_week,
                es,
                "2026-10-25T04:00:00Z",
                Some("6850.5"),
            ),
            (
                "ES Monday",
                es_week,
                es,
                "2026-10-26T04:00:00Z",
                Some("6850.5"),
            ),
            (
                "ES with its own day's bar",
                es_days,
                es,
                WEDNESDAY,
                Some("6810"),
            ),
            ("ES with no bar", &es_week[..0], es, WEDNESDAY, None),
        ] {
            let plane = Barred(
                (bars.iter())
                    .map(|&(tf, time, close)| (tf, bar(time, close)))
                    .collect(),
            );
            assert_eq!(prior(&plane, item, now), want.map(d), "{case}");
        }
    }

    /// A coin's day P&L day starts at 16:00 New York of the previous NYSE
    /// session's date (literal 16:00 on a half day); its header stays on the
    /// UTC day: `next` the next 00:00 UTC, `prev_close` the UTC daily's.
    #[test]
    fn a_coins_day_starts_at_four_pm_new_york() {
        for (now, start) in [
            ("2026-11-24T15:00:00Z", "2026-11-23T21:00:00Z"),
            ("2026-11-24T01:00:00Z", "2026-11-20T21:00:00Z"),
            ("2026-11-27T15:00:00Z", "2026-11-25T21:00:00Z"),
            ("2026-11-28T15:00:00Z", "2026-11-27T21:00:00Z"),
            ("2026-07-14T14:00:00Z", "2026-07-13T20:00:00Z"),
        ] {
            assert_eq!(
                day_start(InstrumentClass::Crypto, at(now)),
                at(start).as_second(),
                "{now}"
            );
        }
        assert_eq!(
            day_start(InstrumentClass::Equity, at("2026-11-24T15:00:00Z")),
            at("2026-11-24T05:00:00Z").as_second(),
            "an equity's day is New York's"
        );

        let (coin, now) = ("crypto:BTC/USD", "2026-11-24T15:00:00Z");
        let served = Barred(vec![
            (Timeframe::OneMinute, bar("2026-11-23T20:58:00Z", "49")),
            (Timeframe::OneMinute, bar("2026-11-23T20:59:00Z", "50")),
            (Timeframe::OneMinute, bar("2026-11-23T21:00:00Z", "51")),
        ]);
        assert_eq!(prior(&served, coin, now), Some(d("50")));
        let none = Barred(vec![(
            Timeframe::OneMinute,
            bar("2026-11-23T19:00:00Z", "48"),
        )]);
        assert_eq!(prior(&none, coin, now), None);

        let dailies = Barred(vec![
            (Timeframe::Daily, bar("2026-11-23T00:00:00Z", "49900")),
            (Timeframe::Daily, bar("2026-11-24T00:00:00Z", "50000")),
        ]);
        let header = futures_util::FutureExt::now_or_never(day(&dailies, &it(coin), at(now)))
            .expect("a sync plane")
            .expect("a day");
        assert_eq!(header.prev_close, Some(d("49900")));
        assert_eq!(
            figures(&header, None, at(now)).next,
            next("regular", "2026-11-25T00:00:00Z")
        );
    }

    /// Before the open an equity's change is the day before's and its session
    /// change the move since that close; in the session the change follows the
    /// last price; past it, the night included, it is the session's close's
    /// and the move since, stated only where one traded after that close. An
    /// index and a future state no such move, a coin is always `regular`, and
    /// a base that is missing or not above zero states no percent.
    #[test]
    fn a_days_figures_follow_its_session_and_state_no_change_without_a_price() {
        const LONG_AGO: &str = "1970-01-01T00:00:00Z";
        let (pre, rth, post) = (
            "2026-10-21T12:00:00Z",
            "2026-10-21T15:00:00Z",
            "2026-10-21T21:00:00Z",
        );
        let (night, monday_close) = ("2026-10-20T01:00:00Z", "2026-10-19T20:00:00Z");
        let (aapl, es) = ("equity:AAPL", "future:ESZ26");
        let to_post = ("regular", "post", "2026-10-21T20:00:00Z");
        let to_pre = ("overnight", "pre", "2026-10-20T08:00:00Z");
        let to_break = ("regular", "closed", "2026-10-21T21:00:00Z");
        // The day's previous and regular closes, the last price and when, the
        // session, the next and when; then the change, its percent, the
        // session's close, the change since it and that percent.
        for (case, (item, now, date), (prev, close), last, (session, then, when), want) in [
            (
                "pre-market",
                (aapl, pre, "2026-10-20"),
                (Some("100"), Some("102")),
                Some(("103", pre)),
                ("pre", "regular", "2026-10-21T13:30:00Z"),
                [Some("2"), Some("2"), Some("102"), Some("1"), Some("0.9804")],
            ),
            (
                "regular hours",
                (aapl, rth, "2026-10-21"),
                (Some("102"), None),
                Some(("101", LONG_AGO)),
                to_post,
                [Some("-1"), Some("-0.9804"), None, None, None],
            ),
            (
                "post",
                (aapl, post, "2026-10-21"),
                (Some("102"), Some("104")),
                Some(("105", post)),
                ("post", "overnight", "2026-10-22T00:00:00Z"),
                [
                    Some("2"),
                    Some("1.9608"),
                    Some("104"),
                    Some("1"),
                    Some("0.9615"),
                ],
            ),
            (
                "the night",
                (aapl, night, "2026-10-19"),
                (Some("100"), Some("102")),
                Some(("103", night)),
                to_pre,
                [Some("2"), Some("2"), Some("102"), Some("1"), Some("0.9804")],
            ),
            (
                "the night, the last trade at the close",
                (aapl, night, "2026-10-19"),
                (Some("100"), Some("102")),
                Some(("102", monday_close)),
                to_pre,
                [Some("2"), Some("2"), Some("102"), None, None],
            ),
            (
                "the night, the last trade a second past the close",
                (aapl, night, "2026-10-19"),
                (Some("100"), Some("102")),
                Some(("101", "2026-10-19T20:00:01Z")),
                to_pre,
                [
                    Some("2"),
                    Some("2"),
                    Some("102"),
                    Some("-1"),
                    Some("-0.9804"),
                ],
            ),
            (
                "no previous close",
                (aapl, rth, "2026-10-21"),
                (None, None),
                Some(("101", LONG_AGO)),
                to_post,
                [None; 5],
            ),
            (
                "a previous close under zero",
                (aapl, rth, "2026-10-21"),
                (Some("-5"), None),
                Some(("1", LONG_AGO)),
                to_post,
                [Some("6"), None, None, None, None],
            ),
            (
                "no last price",
                (aapl, rth, "2026-10-21"),
                (Some("100"), None),
                None,
                to_post,
                [None; 5],
            ),
            (
                "an index past its close",
                ("index:$SPX", post, "2026-10-21"),
                (Some("6700"), Some("6712")),
                Some(("6720", LONG_AGO)),
                ("closed", "regular", "2026-10-22T13:30:00Z"),
                [Some("12"), Some("0.1791"), Some("6712"), None, None],
            ),
            (
                "a future",
                (es, rth, "2026-10-21"),
                (Some("6800"), None),
                Some(("6834", LONG_AGO)),
                to_break,
                [Some("34"), Some("0.5"), None, None, None],
            ),
            (
                "a future with no previous close",
                (es, rth, "2026-10-21"),
                (None, None),
                Some(("6834", LONG_AGO)),
                to_break,
                [None; 5],
            ),
            (
                "a future's 17:00 ET break",
                (es, "2026-10-21T21:30:00Z", "2026-10-21"),
                (Some("6800"), Some("6820")),
                Some(("6834", LONG_AGO)),
                ("closed", "regular", "2026-10-21T22:00:00Z"),
                [Some("20"), Some("0.2941"), Some("6820"), None, None],
            ),
            (
                "a coin on a Sunday",
                ("crypto:BTC/USD", "2026-10-25T15:00:00Z", "2026-10-25"),
                (Some("50000"), None),
                Some(("51000", LONG_AGO)),
                ("regular", "regular", "2026-10-26T00:00:00Z"),
                [Some("1000"), Some("2"), None, None, None],
            ),
        ] {
            let now = at(now);
            let day = Day {
                prev_close: prev.map(d),
                regular_close: close.map(d),
                ..Day::of(&it(item), now)
            };
            assert_eq!(
                day.session_date,
                date.parse().unwrap(),
                "{case}: its session"
            );
            let [
                change,
                change_pct,
                session_close,
                session_change,
                session_change_pct,
            ] = want.map(|figure| figure.map(d));
            assert_eq!(
                figures(
                    &day,
                    last.map(|(price, when)| (d(price), at(when).as_second())),
                    now
                ),
                Figures {
                    prev_close: prev.map(d),
                    change,
                    change_pct,
                    session_close,
                    session: Some(session),
                    session_change,
                    session_change_pct,
                    next: next(then, when),
                },
                "{case}"
            );
        }
    }

    /// An equity's night, 20:00 to 04:00 ET before a session day, Sunday's
    /// included, is `overnight`, its chart's word; a Friday's post, the weekend
    /// and a holiday's eve lead to `closed` until that night, and a half day
    /// closes at 13:00, its post at 17:00 ET. An index (to 16:10 ET) and an
    /// option (an ETF's to 16:15 as its chart's, a stock's to 16:00, an expiring
    /// SPXW series to 16:00 on its last day) have their one regular session,
    /// `closed` outside it.
    #[test]
    fn a_session_word_and_the_next_follow_the_instruments_own_hours() {
        let (aapl, spx) = ("equity:AAPL", "index:$SPX");
        let (spy, aapl_call) = ("option:SPY261218C00600000", "option:AAPL261218C00200000");
        let spxw = "option:SPXW261120C06000000";
        for (item, now, word, then, when) in [
            (
                aapl,
                "2026-10-20T07:59:00Z",
                "overnight",
                "pre",
                "2026-10-20T08:00:00Z",
            ),
            // Sunday 20:30 EDT.
            (
                aapl,
                "2026-10-26T00:30:00Z",
                "overnight",
                "pre",
                "2026-10-26T08:00:00Z",
            ),
            // A Friday's post, its night and the Sunday after.
            (
                aapl,
                "2026-10-23T22:00:00Z",
                "post",
                "closed",
                "2026-10-24T00:00:00Z",
            ),
            (
                aapl,
                "2026-10-24T01:00:00Z",
                "closed",
                "overnight",
                "2026-10-26T00:00:00Z",
            ),
            (
                aapl,
                "2026-10-25T15:00:00Z",
                "closed",
                "overnight",
                "2026-10-26T00:00:00Z",
            ),
            // Thanksgiving's eve, its day and its night, then the half day.
            (
                aapl,
                "2026-11-26T01:30:00Z",
                "closed",
                "overnight",
                "2026-11-27T01:00:00Z",
            ),
            (
                aapl,
                "2026-11-26T15:00:00Z",
                "closed",
                "overnight",
                "2026-11-27T01:00:00Z",
            ),
            (
                aapl,
                "2026-11-27T02:00:00Z",
                "overnight",
                "pre",
                "2026-11-27T09:00:00Z",
            ),
            (
                aapl,
                "2026-11-27T17:00:00Z",
                "regular",
                "post",
                "2026-11-27T18:00:00Z",
            ),
            (
                aapl,
                "2026-11-27T19:00:00Z",
                "post",
                "closed",
                "2026-11-27T22:00:00Z",
            ),
            (
                spx,
                "2026-10-21T12:00:00Z",
                "closed",
                "regular",
                "2026-10-21T13:30:00Z",
            ),
            (
                spx,
                "2026-10-21T20:05:00Z",
                "regular",
                "closed",
                "2026-10-21T20:10:00Z",
            ),
            (
                spx,
                "2026-10-21T20:10:00Z",
                "closed",
                "regular",
                "2026-10-22T13:30:00Z",
            ),
            (
                spx,
                "2026-10-23T22:00:00Z",
                "closed",
                "regular",
                "2026-10-26T13:30:00Z",
            ),
            // 16:05 EST on a Friday, SPXW's series on its last day.
            (
                spy,
                "2026-11-20T21:05:00Z",
                "regular",
                "closed",
                "2026-11-20T21:15:00Z",
            ),
            (
                spy,
                "2026-11-20T21:15:00Z",
                "closed",
                "regular",
                "2026-11-23T14:30:00Z",
            ),
            (
                aapl_call,
                "2026-11-20T21:05:00Z",
                "closed",
                "regular",
                "2026-11-23T14:30:00Z",
            ),
            (
                spxw,
                "2026-11-20T21:05:00Z",
                "closed",
                "regular",
                "2026-11-23T14:30:00Z",
            ),
            // Before the open and in the night before it.
            (
                aapl_call,
                "2026-11-20T13:00:00Z",
                "closed",
                "regular",
                "2026-11-20T14:30:00Z",
            ),
            (
                spy,
                "2026-11-20T02:00:00Z",
                "closed",
                "regular",
                "2026-11-20T14:30:00Z",
            ),
        ] {
            let said = figures(&Day::of(&it(item), at(now)), None, at(now));
            assert_eq!(
                (said.session, said.next),
                (Some(word), next(then, when)),
                "{item} at {now}"
            );
        }
        assert_eq!(
            Day::of(&it(aapl), at("2026-11-26T15:00:00Z")).session_date,
            "2026-11-25".parse().unwrap(),
            "the holiday is no session"
        );
        assert!(
            !trades_past_close(&Day::of(&it(spy), at("2026-11-20T02:00:00Z"))),
            "an option makes no move past its close"
        );
    }

    fn equity(date: &str, prev: Option<&str>, close: Option<&str>) -> Day {
        Day {
            class: InstrumentClass::Equity,
            symbol: "AAPL".into(),
            session_date: date.parse().expect("a date"),
            prev_close: prev.map(d),
            regular_close: close.map(d),
            cal: Some(SessionCalendar::UsEquities),
        }
    }

    /// The provider's day in session and after it: its three figures as stated,
    /// a missing one worked out on its base, never on Taji's, and the
    /// extended-hours change Taji's own throughout. A base stated alone carries
    /// no date: past `S`'s own it may be `S`'s close, so Taji's stands, or none.
    #[test]
    fn a_stated_day_wins_on_one_base_and_a_base_alone_on_its_sessions_date_only() {
        let day = |prev_close: Option<&str>, change: Option<&str>, pct: Option<&str>| StatedDay {
            prev_close: prev_close.map(d),
            change: change.map(d),
            change_pct: pct.map(d),
        };
        let base = |prev_close| day(Some(prev_close), None, None);
        let (post, pre) = ("2026-10-21T21:00:00Z", "2026-10-22T12:00:00Z");
        let ended = || equity("2026-10-21", Some("102"), Some("104"));
        let night = || equity("2026-10-21", Some("198"), Some("200"));
        let evening = "2026-10-25T02:00:00Z";
        let coin = Day {
            prev_close: Some(d("198")),
            ..Day::of(&it("crypto:BTC/USD"), at(evening))
        };
        let tajis = [Some("102"), Some("2"), Some("1.9608")];
        let nights = [Some("198"), Some("2"), Some("1.0101")];
        let based = [Some("200"), Some("3"), Some("1.5")];
        // The session's close and the last's move since it.
        let (after, off) = (Some(("104", "1")), Some(("200", "3")));
        for (case, held, stated, last, now, want, extended) in [
            (
                "a whole day",
                ended(),
                day(Some("100"), Some("4.01"), Some("4.0")),
                "105",
                post,
                [Some("100"), Some("4.01"), Some("4.0")],
                after,
            ),
            (
                "no percent",
                ended(),
                day(Some("100"), Some("5"), None),
                "105",
                post,
                [Some("100"), Some("5"), Some("5")],
                after,
            ),
            (
                "nothing",
                ended(),
                StatedDay::default(),
                "105",
                post,
                tajis,
                after,
            ),
            (
                "a base alone past the close may be that close",
                ended(),
                base("104"),
                "105",
                post,
                tajis,
                after,
            ),
            (
                "a change off an unnamed base joins no other",
                ended(),
                day(None, Some("5"), Some("5")),
                "105",
                post,
                tajis,
                after,
            ),
            (
                "in session the last less that base",
                equity("2026-10-21", Some("102"), None),
                base("100"),
                "101",
                "2026-10-21T15:00:00Z",
                [Some("100"), Some("1"), Some("1")],
                None,
            ),
            (
                "a base alone at 08:00 New York",
                night(),
                base("200"),
                "203",
                pre,
                nights,
                off,
            ),
            (
                "a percent alone names no change",
                night(),
                day(Some("200"), None, Some("0")),
                "203",
                pre,
                nights,
                off,
            ),
            (
                "a whole day at 08:00 New York",
                night(),
                day(Some("200"), Some("3"), Some("1.5")),
                "203",
                pre,
                based,
                off,
            ),
            (
                "a base alone where Taji has none",
                equity("2026-10-21", None, Some("200")),
                base("200"),
                "203",
                pre,
                [None; 3],
                off,
            ),
            (
                "a base alone in session",
                equity("2026-10-22", Some("198"), None),
                base("200"),
                "203",
                "2026-10-22T15:00:00Z",
                based,
                None,
            ),
            (
                "a base alone on Saturday",
                equity("2026-10-23", Some("198"), Some("200")),
                base("200"),
                "203",
                "2026-10-24T15:00:00Z",
                nights,
                off,
            ),
            (
                "a coin's date is UTC's, its evening before in New York",
                coin,
                base("200"),
                "203",
                evening,
                based,
                None,
            ),
        ] {
            let now = at(now);
            let f = stated_figures(&held, stated, Some((d(last), now.as_second())), now);
            let figures = [f.prev_close, f.change, f.change_pct];
            assert_eq!(figures, want.map(|n| n.map(d)), "{case}");
            let since = f.session_close.zip(f.session_change);
            let extended = extended.map(|(close, change)| (d(close), d(change)));
            assert_eq!(since, extended, "{case}");
        }
    }

    /// SPX's day ends 16:10 ET, not 16:00: with no daily bar yet its regular
    /// close is its 16:09 minute's, and until 16:10 the change follows the
    /// last price.
    #[test]
    fn an_index_day_ends_at_1610() {
        let plane = Barred(vec![
            (Timeframe::Daily, bar("2026-10-20T00:00:00Z", "6700")),
            (Timeframe::OneMinute, bar("2026-10-21T19:59:00Z", "6710")),
            (Timeframe::OneMinute, bar("2026-10-21T20:09:00Z", "6712")),
            (Timeframe::OneMinute, bar("2026-10-21T20:12:00Z", "6799")),
        ]);
        let read = |now| {
            futures_util::FutureExt::now_or_never(day(&plane, &it("index:$SPX"), at(now)))
                .expect("a sync plane")
                .expect("a day")
        };
        let day = read("2026-10-21T20:05:00Z");
        assert_eq!(day.regular_close, None);
        let figures = super::figures(&day, Some((d("6720"), 0)), at("2026-10-21T20:05:00Z"));
        assert_eq!(figures.change, Some(d("20")));
        let day = read("2026-10-21T20:20:00Z");
        assert_eq!(day.regular_close, Some(d("6712")));
        let figures = super::figures(&day, Some((d("6799"), 0)), at("2026-10-21T20:20:00Z"));
        assert_eq!(figures.change, Some(d("12")));
    }

    /// Its first plane's bars, the running day's refused.
    struct Refusing(Barred);

    #[async_trait::async_trait]
    impl HistoryPlane for Refusing {
        async fn fetch(
            &self,
            ask: &taji_brokerage::Get,
            policy: &Policy,
            paid: &crate::hub::store::Paid,
        ) -> Result<taji_brokerage::Answer, ReadError> {
            if ask.timeframe == Some(Timeframe::Daily) {
                return Err(ReadError::Vendor {
                    provider: taji_alpaca::provider(),
                    reason: "HTTP 500".into(),
                    tried: Vec::new(),
                });
            }
            self.0.fetch(ask, policy, paid).await
        }
    }

    /// A session's volume is its daily bar's, today's while it forms, so a feed
    /// whose minutes carry a running total is not summed; with none served, or
    /// its read failed, its own minutes' summed: an equity's regular ones of
    /// `S` so far, never the session before's or pre-market's, an index's to
    /// 16:10 ET. Before the open, `S` is the last session, whole.
    #[test]
    fn a_sessions_volume_is_its_daily_bars_else_its_own_minutes_summed() {
        let of = |timeframe, time: &str, close: &str, volume: &str| {
            (
                timeframe,
                taji_types::OHLCV {
                    volume: d(volume),
                    ..bar(time, close)
                },
            )
        };
        let minute = |time, volume| of(Timeframe::OneMinute, time, "100", volume);
        let minutes = Barred(vec![
            minute("2026-10-20T19:59:00Z", "7"),
            minute("2026-10-21T13:00:00Z", "500"),
            minute("2026-10-21T13:30:00Z", "1000"),
            minute("2026-10-21T14:59:00Z", "250"),
        ]);
        let dailies = Barred(vec![
            of(Timeframe::Daily, "2026-10-20T00:00:00Z", "100", "900"),
            of(Timeframe::Daily, "2026-10-21T00:00:00Z", "100", "1250"),
            minute("2026-10-20T19:59:00Z", "880"),
            minute("2026-10-21T13:30:00Z", "1000"),
            minute("2026-10-21T14:59:00Z", "1250"),
        ]);
        let refused = Refusing(Barred(vec![
            minute("2026-10-21T13:30:00Z", "1000"),
            minute("2026-10-21T14:59:00Z", "250"),
        ]));
        let spx_minute = |time, volume| of(Timeframe::OneMinute, time, "6700", volume);
        let spx = Barred(vec![
            spx_minute("2026-10-21T19:59:00Z", "3"),
            spx_minute("2026-10-21T20:05:00Z", "4"),
            spx_minute("2026-10-21T20:12:00Z", "100"),
        ]);
        let (aapl, pre, rth) = ("equity:AAPL", "2026-10-21T12:00:00Z", WEDNESDAY_RTH);
        type Row<'a> = (
            &'a str,
            &'a dyn HistoryPlane,
            &'a str,
            &'a str,
            Option<&'a str>,
        );
        let rows: [Row<'_>; 7] = [
            ("minutes so far", &minutes, aapl, rth, Some("1250")),
            ("minutes, pre-market", &minutes, aapl, pre, Some("7")),
            (
                "no minute served",
                &minutes,
                aapl,
                "2026-10-19T15:00:00Z",
                None,
            ),
            ("the daily bar, forming", &dailies, aapl, rth, Some("1250")),
            (
                "the daily bar, pre-market",
                &dailies,
                aapl,
                pre,
                Some("900"),
            ),
            ("a failed daily read", &refused, aapl, rth, Some("1250")),
            (
                "an index's minutes",
                &spx,
                "index:$SPX",
                "2026-10-21T20:20:00Z",
                Some("7"),
            ),
        ];
        for (case, plane, item, now, want) in rows {
            let volume = futures_util::FutureExt::now_or_never(session_volume(
                plane,
                &it(item),
                at(now),
                &mut Backoff::default(),
            ))
            .expect("a sync plane")
            .expect("a read");
            assert_eq!(volume, want.map(d), "{case}");
        }
    }

    /// ES's Tuesday settled at 5000.25, as Databento's statistics answer shapes it.
    fn settled_tuesday() -> Settled {
        const NS: i64 = 1_000_000_000;
        let recv = at("2026-10-20T21:30:00Z").as_second();
        Settled(
            serde_json::json!({"provider": "databento", "fetched_at_utc": 1_792_000_000,
        "rows": [{"dataset": "GLBX.MDP3", "stat_type": 3, "price": "5000.25",
            "quantity": null, "ts_ref_ns": at("2026-10-20T00:00:00Z").as_second() * NS,
            "ts_recv_ns": recv * NS, "ts_event_ns": recv * NS - 1_250_000, "ts_utc": recv,
            "update_action": 1, "stat_flags": 1, "publisher_id": 1, "instrument_id": 1001}]}),
        )
    }

    /// ES's Tuesday daily close, 6810.
    fn tuesday_daily() -> Barred {
        Barred(vec![(
            Timeframe::Daily,
            bar("2026-10-20T00:00:00Z", "6810"),
        )])
    }

    /// Statistics off one plane, bars off the other.
    struct Both(Settled, Barred);

    #[async_trait::async_trait]
    impl HistoryPlane for Both {
        async fn fetch(
            &self,
            ask: &taji_brokerage::Get,
            policy: &Policy,
            paid: &crate::hub::store::Paid,
        ) -> Result<taji_brokerage::Answer, ReadError> {
            match ask.product {
                DataProduct::Statistics => self.0.fetch(ask, policy, paid).await,
                _ => self.1.fetch(ask, policy, paid).await,
            }
        }
    }

    const WEDNESDAY: &str = "2026-10-21T04:00:00Z";
    const WEDNESDAY_RTH: &str = "2026-10-21T15:00:00Z";

    /// One future, one date: the header's previous close and the day P&L's
    /// prior close are one figure, the previous trade date's daily bar as
    /// served, a settlement held or not.
    #[test]
    fn a_futures_prior_close_is_its_header_prev_close() {
        let held = Both(settled_tuesday(), tuesday_daily());
        let unheld = Barred(vec![
            (Timeframe::Daily, bar("2026-10-19T00:00:00Z", "6790")),
            (Timeframe::Daily, bar("2026-10-20T00:00:00Z", "6810")),
        ]);
        let planes: [(&str, &dyn HistoryPlane); 2] =
            [("a settlement held", &held), ("none held", &unheld)];
        for (case, plane) in planes {
            let day = futures_util::FutureExt::now_or_never(day(
                plane,
                &it("future:ESZ26"),
                at(WEDNESDAY_RTH),
            ))
            .expect("a sync plane")
            .expect("a day");
            assert_eq!(
                (day.prev_close, prior(plane, "future:ESZ26", WEDNESDAY)),
                (Some(d("6810")), Some(d("6810"))),
                "{case}"
            );
        }
    }

    /// EUR/USD's daily bars as the hub serves them with its clock at `wall`:
    /// the store's through Thursday 2026-11-12, less each still forming at
    /// `wall` ([`crate::hub::feed::forming`]), as `bars`' cut read drops it.
    /// Massive stamps a bar its UTC day's midnight, TradeStation its forex
    /// day's New York date's, so the hub holds the same stamps off either;
    /// Sunday's is Massive's stub of the hours after Sunday's open.
    fn pair_dailies(wall: &str) -> Barred {
        Barred(
            [
                ("2026-11-04T00:00:00Z", "1.10000"),
                ("2026-11-05T00:00:00Z", "1.10100"),
                ("2026-11-06T00:00:00Z", "1.10200"),
                ("2026-11-08T00:00:00Z", "1.10300"),
                ("2026-11-09T00:00:00Z", "1.10400"),
                ("2026-11-10T00:00:00Z", "1.10500"),
                ("2026-11-11T00:00:00Z", "1.10600"),
                ("2026-11-12T00:00:00Z", "1.10700"),
            ]
            .into_iter()
            .filter(|(time, _)| {
                !crate::hub::feed::forming(
                    "EUR/USD",
                    InstrumentClass::Forex,
                    Timeframe::Daily,
                    at(time).as_second(),
                    at(wall),
                )
            })
            .map(|(time, close)| (Timeframe::Daily, bar(time, close)))
            .collect(),
        )
    }

    /// A pair's previous close is the daily bar of the UTC weekday before its
    /// trading day, the UTC date, Friday's while forex is shut: FX:EURUSD
    /// at Sun 2026-11-08 21:00 ET (observed 2026-11-08) read Friday's close as
    /// its previous close and the change on it, with Monday's bar forming. All
    /// weekend it is Thursday's, so the change is
    /// Friday's move. Monday's is Friday's, never a Sunday stub's. A replay at
    /// Tuesday 22:30Z over a store holding later bars takes Monday's.
    #[test]
    fn a_pairs_previous_close_is_the_weekday_before_its_trading_day() {
        let eurusd = it("forex:EUR/USD");
        let read = |wall: &str, now: &str| {
            futures_util::FutureExt::now_or_never(day(&pair_dailies(wall), &eurusd, at(now)))
                .expect("a sync plane")
                .expect("a day")
        };
        let change = |now: &str, last: &str| {
            figures(
                &read(now, now),
                Some((d(last), at(now).as_second())),
                at(now),
            )
            .change
        };
        let mut wrong = Vec::new();
        for (now, last, want) in [
            ("2026-11-09T02:00:00Z", "1.10350", "0.00150"),
            ("2026-11-07T15:00:00Z", "1.10200", "0.00100"),
        ] {
            let got = change(now, last);
            if got != Some(d(want)) {
                wrong.push(format!("{now} change: {got:?}, want {want}"));
            }
        }
        let five = Timeframe::FiveMinute;
        let chart = |wall: &str, now: &str| {
            let day = trading_day(&eurusd, five, EquitySession::Regular, at(now).as_second())?;
            let plane = pair_dailies(wall);
            futures_util::FutureExt::now_or_never(close_before(&plane, &eurusd, day))
                .expect("a sync plane")
                .expect("a read")
        };
        for (row, wall, now, want) in [
            ("Sun 21:00 ET", "2026-11-09T02:00:00Z", "", "1.10200"),
            ("Sun 18:00 ET", "2026-11-08T23:00:00Z", "", "1.10200"),
            ("Fri 17:30 ET, shut", "2026-11-06T22:30:00Z", "", "1.10100"),
            ("Sat", "2026-11-07T15:00:00Z", "", "1.10100"),
            ("Mon 14:00Z", "2026-11-09T14:00:00Z", "", "1.10200"),
            ("Tue 22:30Z", "2026-11-10T22:30:00Z", "", "1.10400"),
            ("Tue 23:00Z", "2026-11-10T23:00:00Z", "", "1.10400"),
            ("Wed 00:05Z", "2026-11-11T00:05:00Z", "", "1.10500"),
            (
                "replay at Tue 22:30Z",
                "2026-11-13T00:00:00Z",
                "2026-11-10T22:30:00Z",
                "1.10400",
            ),
        ] {
            let now = if now.is_empty() { wall } else { now };
            let want = Some(d(want));
            for (how, got) in [
                ("quote", read(wall, now).prev_close),
                ("chart", chart(wall, now)),
            ] {
                if got != want {
                    wrong.push(format!("{row} {how}: {got:?}, want {want:?}"));
                }
            }
        }
        assert_eq!(wrong, Vec::<String>::new());
    }

    /// A plane serving `statistics` alone, as Databento's body: no symbol or
    /// symbology, as the store keeps it.
    struct Settled(serde_json::Value);

    #[async_trait::async_trait]
    impl HistoryPlane for Settled {
        async fn fetch(
            &self,
            ask: &taji_brokerage::Get,
            _: &Policy,
            _: &crate::hub::store::Paid,
        ) -> Result<taji_brokerage::Answer, ReadError> {
            match ask.product {
                DataProduct::Statistics => Ok(crate::hub::native_answer(ask, &self.0)),
                product => Err(ReadError::NotServed {
                    tried: Vec::new(),
                    product,
                    class: Some(InstrumentClass::Future),
                    skipped: Vec::new(),
                    reason: "statistics alone".into(),
                }),
            }
        }
    }

    /// A chart's previous close off its newest bar's time (ET, 2026-10-19 a
    /// Monday): the close of the trading day before that bar's, by the
    /// series' view; `None` on a daily read.
    #[test]
    fn a_charts_previous_close_is_the_day_before_its_newest_bars() {
        let plane = Barred(vec![
            (Timeframe::Daily, bar("2026-10-16T00:00:00Z", "99")),
            (Timeframe::Daily, bar("2026-10-19T00:00:00Z", "102")),
            (Timeframe::Daily, bar("2026-10-20T00:00:00Z", "105")),
        ]);
        let es = Barred(vec![
            (Timeframe::Daily, bar("2026-10-16T00:00:00Z", "6700")),
            (Timeframe::Daily, bar("2026-10-19T00:00:00Z", "6750")),
        ]);
        let coins = Barred(vec![
            (Timeframe::Daily, bar("2026-10-18T00:00:00Z", "66000")),
            (Timeframe::Daily, bar("2026-10-19T00:00:00Z", "67000")),
        ]);
        let five = Timeframe::FiveMinute;
        let close = |plane: &Barred, item: &str, tf, session, newest: &str| {
            let item = it(item);
            let day = trading_day(&item, tf, session, at(newest).as_second())?;
            futures_util::FutureExt::now_or_never(close_before(plane, &item, day))
                .expect("a sync plane")
                .expect("a read")
        };
        let regular = EquitySession::Regular;
        // Tuesday 10:00 ET.
        assert_eq!(
            close(&plane, "equity:AAPL", five, regular, "2026-10-20T14:00:00Z"),
            Some(d("102"))
        );
        // Monday 21:00 ET: Tuesday's 24h day, Monday's regular one.
        let night = "2026-10-20T01:00:00Z";
        assert_eq!(
            close(&plane, "equity:AAPL", five, EquitySession::H24, night),
            Some(d("102"))
        );
        assert_eq!(
            close(&plane, "equity:AAPL", five, regular, night),
            Some(d("99"))
        );
        // Monday 19:00 ET: Tuesday's trade date.
        assert_eq!(
            close(
                &es,
                "future:ESZ26",
                five,
                EquitySession::Extended,
                "2026-10-19T23:00:00Z"
            ),
            Some(d("6750"))
        );
        assert_eq!(
            close(
                &es,
                "future:ESZ26",
                five,
                EquitySession::Extended,
                "2026-10-19T20:55:00Z"
            ),
            Some(d("6700")),
            "16:55 ET is Monday's"
        );
        assert_eq!(
            close(&coins, "crypto:BTC/USD", five, regular, night),
            Some(d("67000")),
            "the UTC day before"
        );
        assert_eq!(
            close(&plane, "equity:AAPL", Timeframe::Daily, regular, night),
            None
        );
    }
}
