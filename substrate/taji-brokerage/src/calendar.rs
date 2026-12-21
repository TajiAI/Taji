//! The session calendar: the one place Taji answers when a market trades. The
//! venue's auction and settlement, the kernel's feeds, alerts and watches, the
//! plugins and the chart all read it here.
//! HARVESTS taji_types::calendar::UsEquitiesCalendar (corpus-validated over 27
//! years) rather than reimplementing NYSE rules. Converts
//! jiff::civil::Date <-> chrono::NaiveDate at the boundary; computes the
//! session open/close UTC instants with jiff's America/New_York tz (DST-
//! correct). The ambiguous-fall-back tie-break takes the earlier offset.
use chrono::{Datelike, Timelike};
use taji_types::calendar::{ExchangeCalendar, MarketDay, UsEquitiesCalendar};

fn to_naive(d: jiff::civil::Date) -> chrono::NaiveDate {
    chrono::NaiveDate::from_ymd_opt(d.year() as i32, d.month() as u32, d.day() as u32)
        .expect("jiff civil date is always a valid Gregorian date")
}

pub fn classify(date: jiff::civil::Date) -> MarketDay {
    UsEquitiesCalendar.classify(to_naive(date))
}

/// Whether the market trades on `date` at all — a full session or an early close.
///
/// The predicate every scheduled-instant helper needs, in ONE place.
///
/// The distinction that matters is trades-at-all vs does-not: an `EarlyClose` day is a TRADING
/// day whose close moves, and anything anchored to `session_end_utc` follows it structurally.
/// A predicate that lumped early closes in with holidays would silently skip every half day.
#[must_use]
pub fn is_session_day(date: jiff::civil::Date) -> bool {
    matches!(
        classify(date),
        MarketDay::FullSession | MarketDay::EarlyClose { .. }
    )
}

/// A DST-correct America/New_York -> UTC instant for the given RTH wall time on
/// `date`, resolving the ~1h/year fall-back ambiguity by the EARLIER offset
///. Shared by `session_open_utc` /
/// `session_end_utc`.
fn rth_instant(date: jiff::civil::Date, wall: chrono::NaiveTime) -> Option<jiff::Timestamp> {
    let tz = jiff::tz::TimeZone::get("America/New_York").expect("tzdb has America/New_York");
    let civil = date.at(wall.hour() as i8, wall.minute() as i8, 0, 0);
    let zoned = tz.to_ambiguous_zoned_datetime(civil).earlier().ok()?;
    Some(zoned.timestamp())
}

/// RTH open (09:30, uniform full/half day) as a DST-correct America/New_York ->
/// UTC instant. None on Weekend/Holiday. `rth_bounds` already returns the open
/// (the `cls`/`opg` auction schedule needs it).
pub fn session_open_utc(date: jiff::civil::Date) -> Option<jiff::Timestamp> {
    let (open, _) = UsEquitiesCalendar.rth_bounds(to_naive(date))?;
    rth_instant(date, open)
}

/// RTH close (13:00 half-day / 16:00 full) as a DST-correct America/New_York ->
/// UTC instant. None on Weekend/Holiday.
pub fn session_end_utc(date: jiff::civil::Date) -> Option<jiff::Timestamp> {
    let (_, close) = UsEquitiesCalendar.rth_bounds(to_naive(date))?;
    rth_instant(date, close)
}

/// Closing-auction cutoff: minutes before the session CLOSE a `Moc`/`Loc` must be in by
/// (15:50 on a full day, 12:50 on a half day — both DERIVED from `session_end_utc`).
pub const MOC_CUTOFF_BEFORE_CLOSE_MIN: i64 = 10;
/// Opening-auction cutoff: minutes before the session OPEN a `Moo`/`Loo` must be in by (09:28).
pub const MOO_CUTOFF_BEFORE_OPEN_MIN: i64 = 2;
/// The auction queue's reopen wall hour (19:00 ET): a submit in `[cutoff, 19:00
/// ET)` on a session day is refused; at/after 19:00 ET it joins the NEXT session's
/// auction.
pub const AUCTION_QUEUE_REOPEN_HOUR: i8 = 19;

/// A wall-clock ET `hour:minute` on `date`, as a DST-correct America/New_York
/// -> UTC instant. Mirrors `session_end_utc`'s fall-back tie-break
/// (earlier offset); 19:00 ET is never inside a DST gap/fold, so the tie-break
/// is inert in practice.
///
/// Returns `None` for an hour or minute out of range, never panics: a caller may pass an
/// operator-configured value.
pub fn et_wall_instant(date: jiff::civil::Date, hour: i8, minute: i8) -> Option<jiff::Timestamp> {
    let tz = jiff::tz::TimeZone::get("America/New_York").expect("tzdb has America/New_York");
    let civil = date.to_datetime(jiff::civil::Time::new(hour, minute, 0, 0).ok()?);
    tz.to_ambiguous_zoned_datetime(civil)
        .earlier()
        .ok()
        .map(|z| z.timestamp())
}

// ---------------------------------------------------------------------------
// Per-seat venue calendars.
// ---------------------------------------------------------------------------

/// CME NQ RTH close on the seven rule-based NYSE holidays CME SHORTENS rather than closes
/// (13:00 ET). Measured — see [`SessionCalendar::CmeEquityIndexFutures`] for the evidence path.
const CME_HOLIDAY_CLOSE: chrono::NaiveTime = match chrono::NaiveTime::from_hms_opt(13, 0, 0) {
    Some(t) => t,
    None => unreachable!(),
};

/// CME NQ RTH close on an NYSE `EarlyClose` date: 13:15 ET, **15 minutes deeper** than
/// [`CME_HOLIDAY_CLOSE`].
const CME_NYSE_EARLY_CLOSE_CLOSE: chrono::NaiveTime =
    match chrono::NaiveTime::from_hms_opt(13, 15, 0) {
        Some(t) => t,
        None => unreachable!(),
    };

/// The seven rule-based NYSE holidays on which CME NQ runs a shortened RTH to 13:00 ET rather
/// than closing. Exactly the rule-based-holiday name set MINUS [`CME_FULL_CLOSURE_HOLIDAYS`].
const CME_SHORTENED_HOLIDAYS: &[&str] = &[
    "Martin Luther King Jr. Day",
    "Presidents' Day",
    "Memorial Day",
    "Juneteenth",
    "Independence Day",
    "Labor Day",
    "Thanksgiving",
];

/// The three rule-based NYSE holidays on which CME NQ RTH is fully closed.
const CME_FULL_CLOSURE_HOLIDAYS: &[&str] = &["New Year's Day", "Good Friday", "Christmas"];

/// LE's close on an NYSE half day, ET, by (month, day; `None` any): the day after Thanksgiving
/// 12:05 CT, Christmas Eve 12:15 CT; any other half day (July 3) a full session. Closes were
/// 0830-1205 on 2021-11-26, 2023-11-24, 2024-11-29, 2025-11-28 and 0830-1215 on
/// 2024-12-24, 2025-12-24, 2026-12-24; Ironbeam's CME 2024 Christmas table agrees ("Livestock … Early close @ 12:15 CT"). CME's own calendar refused
/// the fetch. Its full closures are every rule-based NYSE holiday (`session_holidays`).
const LIVESTOCK_EARLY_CLOSES: &[(u32, Option<u32>, chrono::NaiveTime)] = &[
    (
        11,
        None,
        chrono::NaiveTime::from_hms_opt(13, 5, 0).expect("a wall time"),
    ),
    (
        12,
        Some(24),
        chrono::NaiveTime::from_hms_opt(13, 15, 0).expect("a wall time"),
    ),
];

/// Which venue's session calendar a seat's time alerts schedule against.
///
/// # What the CME arm differs by
///
/// CME **trades on seven NYSE holidays**: MLK Day, Presidents' Day, Memorial Day, Juneteenth,
/// Independence Day, Labor Day and Thanksgiving all run a shortened RTH to 13:00 ET while NYSE is
/// shut. Under the NYSE calendar those dates are not session days at all, so `next_fire` scans
/// PAST them — a futures seat holding a position on Memorial Day would receive no flatten
/// alert that day.
///
/// | NYSE says | CME RTH |
/// |---|---|
/// | `FullSession` | 09:30-16:15 ET |
/// | `EarlyClose` (13:00) | 13:15 ET |
/// | `Holiday`, one of the seven above | TRADES, shortened to 13:00 ET |
/// | `Holiday`: New Year's Day / Good Friday / Christmas | closed |
/// | `Holiday`: a one-off national closure | closed |
/// | `Weekend` | closed |
///
/// # Where each figure comes from
///
/// The holiday transform is measured, not assumed: a day-by-day measurement of NQ continuous
/// 1-minute bars, 2017-04-03..2026-06-11, joined against the NYSE holiday fixture. The full
/// day's 16:15 ET close (08:30-15:15 CT) is the `us_regular` session on ES, YM, ZN, 6E, CL, GC
/// and CME:BTC1!.
///
/// A `MarketDay` variant this module has not measured REFUSES rather than picking a plausible
/// treatment: the CME arm returns `None`/`false` only for days it knows are closed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "kebab-case")]
pub enum SessionCalendar {
    /// NYSE / NASDAQ. Every US-equities seat.
    UsEquities,
    /// CME equity-index futures RTH (NQ/ES). Derived from NYSE by the measured transform above.
    CmeEquityIndexFutures,
    /// CME energy, metals, rates and FX: the same hours as CME equity-index futures.
    // Its own variant because those products' CME holiday schedules differ
    // from equity index's (unmodelled).
    CmeGlobex,
    /// CME grains (ZC ZS ZW): RTH 09:30-14:20 ET. Holidays unmeasured: closed on
    /// New Year's Day, Good Friday and Christmas, a full session every other weekday.
    CmeGrains,
    /// CME bitcoin (BTC MBT): RTH 09:30-16:15 ET, Globex through the weekend. Holidays as
    /// CME grains'.
    CmeCrypto,
    /// CME livestock (LE): one session, 09:30-14:05 ET (0830-1305 Chicago), no
    /// extended one; shut every rule-based NYSE holiday, closing early the day after
    /// Thanksgiving (13:05 ET) and on Christmas Eve (13:15 ET).
    CmeLivestock,
}

/// Each CME root's calendar, off CME's contract-spec pages (2026-10-09); a root not
/// listed is [`SessionCalendar::CmeEquityIndexFutures`].
const CME_ROOTS: &[(&str, SessionCalendar)] = {
    use SessionCalendar::{
        CmeCrypto as C, CmeEquityIndexFutures as E, CmeGlobex as X, CmeGrains as G,
        CmeLivestock as L,
    };
    &[
        ("ES", E),
        ("MES", E),
        ("NQ", E),
        ("MNQ", E),
        ("YM", E),
        ("MYM", E),
        ("RTY", E),
        ("M2K", E),
        ("CL", X),
        ("MCL", X),
        ("NG", X),
        ("GC", X),
        ("MGC", X),
        ("SI", X),
        ("HG", X),
        ("ZB", X),
        ("ZN", X),
        ("ZF", X),
        ("ZT", X),
        ("6E", X),
        ("6J", X),
        ("6B", X),
        ("ZC", G),
        ("ZS", G),
        ("ZW", G),
        ("LE", L),
        ("BTC", C),
        ("MBT", C),
    ]
};

/// A CME calendar's Globex hours, ET wall times. Trade date D's session opens at `open`
/// on the latest prior weekday (Sunday for Monday when `weekend` is `None`, Friday when
/// `Some`; on D itself when `open` is before `close`) and closes at `close` on D, dark
/// inside `breaks` on D and, when `Some`, the Saturday window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Globex {
    pub open: jiff::civil::Time,
    pub close: jiff::civil::Time,
    pub breaks: &'static [(jiff::civil::Time, jiff::civil::Time)],
    pub weekend: Option<(jiff::civil::Time, jiff::civil::Time)>,
}

impl Globex {
    /// Whether a session opens the evening before its trade date.
    #[must_use]
    pub fn overnight(&self) -> bool {
        self.open > self.close
    }

    /// The instant trade date `date`'s session opens.
    #[must_use]
    pub fn opens(&self, date: jiff::civil::Date) -> Option<jiff::Timestamp> {
        use jiff::civil::Weekday::{Saturday, Sunday};
        if !self.overnight() {
            return et_wall_instant(date, self.open.hour(), self.open.minute());
        }
        let mut day = date.yesterday().ok()?;
        while self.weekend.is_some() && matches!(day.weekday(), Saturday | Sunday) {
            day = day.yesterday().ok()?;
        }
        et_wall_instant(day, self.open.hour(), self.open.minute())
    }
}

/// A venue's RTH treatment of one ET calendar date.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RthDay {
    /// The venue trades RTH on this date, closing at this ET wall time.
    Trades { close: chrono::NaiveTime },
    /// The venue does not trade RTH on this date at all.
    Closed,
}

impl SessionCalendar {
    /// This venue's RTH treatment of `date`. THE one classifier — [`Self::is_session_day`] and
    /// [`Self::session_end_utc`] are both derived from it, so the predicate and the instant can
    /// never disagree about whether a date trades.
    ///
    /// # Panics
    ///
    /// On the CME arm, if `taji-types` produces a `MarketDay` variant this transform has not
    /// measured, or classifies a date `Holiday` while returning no holiday name (a `taji-types`
    /// invariant violation). Both refuse rather than guess: this runs at schedule-compute time,
    /// where a panic is a loud boot/dispatch failure, and the alternative is a silently wrong
    /// flatten instant on a live futures position.
    #[must_use]
    pub fn rth_day(self, date: jiff::civil::Date) -> RthDay {
        let naive = to_naive(date);
        match self {
            Self::UsEquities => match UsEquitiesCalendar.rth_bounds(naive) {
                Some((_, close)) => RthDay::Trades { close },
                None => RthDay::Closed,
            },
            Self::CmeEquityIndexFutures | Self::CmeGlobex => {
                match UsEquitiesCalendar.classify(naive) {
                    MarketDay::Weekend => RthDay::Closed,
                    // `hours` halts Globex at any close before `full_close`, so the two must be one.
                    MarketDay::FullSession => RthDay::Trades {
                        close: self.full_close(),
                    },
                    // `EarlyClose`'s own `eth_close` payload is NYSE's AFTER-HOURS close (~17:00 ET),
                    // not CME's RTH close, and is deliberately never read — using it would put this
                    // roughly four hours late.
                    MarketDay::EarlyClose { .. } => RthDay::Trades {
                        close: CME_NYSE_EARLY_CLOSE_CLOSE,
                    },
                    MarketDay::Holiday => {
                        Self::cme_holiday(date, UsEquitiesCalendar.holiday_name(naive))
                    }
                    _ => panic!(
                        "SessionCalendar::{self:?}: {date} classified into a MarketDay \
                     variant this transform has not measured — taji-types added a variant. \
                     Refusing rather than guessing its CME RTH treatment (measure it first)"
                    ),
                }
            }
            Self::CmeLivestock => match UsEquitiesCalendar.classify(naive) {
                MarketDay::Weekend => RthDay::Closed,
                MarketDay::Holiday
                    if UsEquitiesCalendar.holiday_name(naive).is_some_and(|n| {
                        CME_FULL_CLOSURE_HOLIDAYS.contains(&n)
                            || CME_SHORTENED_HOLIDAYS.contains(&n)
                    }) =>
                {
                    RthDay::Closed
                }
                MarketDay::EarlyClose { .. } => RthDay::Trades {
                    close: LIVESTOCK_EARLY_CLOSES
                        .iter()
                        .find(|(month, day, _)| {
                            *month == naive.month() && day.is_none_or(|day| day == naive.day())
                        })
                        .map_or_else(|| self.full_close(), |(.., close)| *close),
                },
                _ => RthDay::Trades {
                    close: self.full_close(),
                },
            },
            Self::CmeGrains | Self::CmeCrypto => match UsEquitiesCalendar.classify(naive) {
                MarketDay::Weekend => RthDay::Closed,
                MarketDay::Holiday
                    if UsEquitiesCalendar
                        .holiday_name(naive)
                        .is_some_and(|n| CME_FULL_CLOSURE_HOLIDAYS.contains(&n)) =>
                {
                    RthDay::Closed
                }
                _ => RthDay::Trades {
                    close: self.full_close(),
                },
            },
        }
    }

    /// The RTH close of an ordinary full session.
    fn full_close(self) -> chrono::NaiveTime {
        let (hour, minute) = match self {
            Self::UsEquities => (16, 0),
            Self::CmeEquityIndexFutures | Self::CmeGlobex | Self::CmeCrypto => (16, 15),
            Self::CmeGrains => (14, 20),
            Self::CmeLivestock => (14, 5),
        };
        chrono::NaiveTime::from_hms_opt(hour, minute, 0).expect("a wall time")
    }

    /// This calendar's Globex hours; `None` for [`Self::UsEquities`].
    #[must_use]
    pub fn globex(self) -> Option<Globex> {
        use jiff::civil::time;
        Some(match self {
            Self::UsEquities => return None,
            Self::CmeEquityIndexFutures | Self::CmeGlobex => Globex {
                open: time(18, 0, 0, 0),
                close: time(17, 0, 0, 0),
                breaks: &[],
                weekend: None,
            },
            Self::CmeGrains => Globex {
                open: time(20, 0, 0, 0),
                close: time(14, 20, 0, 0),
                breaks: GRAINS_BREAK,
                weekend: None,
            },
            Self::CmeCrypto => Globex {
                open: time(17, 2, 0, 0),
                close: time(17, 0, 0, 0),
                breaks: &[],
                weekend: Some((time(3, 0, 0, 0), time(5, 0, 0, 0))),
            },
            Self::CmeLivestock => Globex {
                open: time(9, 30, 0, 0),
                close: time(14, 5, 0, 0),
                breaks: &[],
                weekend: None,
            },
        })
    }

    /// Whether this calendar's Globex hours are its regular session, so it has one view and no
    /// RTH/ETH, as an index has none (livestock).
    #[must_use]
    pub fn one_session(self) -> bool {
        let close = self.full_close();
        self.globex().is_some_and(|g| {
            g.open == jiff::civil::time(9, 30, 0, 0)
                && u32::try_from(g.close.hour()) == Ok(close.hour())
                && u32::try_from(g.close.minute()) == Ok(close.minute())
        })
    }

    /// Split out so the holiday-name dispatch is testable without synthesising a `MarketDay`.
    fn cme_holiday(date: jiff::civil::Date, name: Option<&str>) -> RthDay {
        match name {
            Some(n) if CME_FULL_CLOSURE_HOLIDAYS.contains(&n) => RthDay::Closed,
            Some(n) if CME_SHORTENED_HOLIDAYS.contains(&n) => RthDay::Trades {
                close: CME_HOLIDAY_CLOSE,
            },
            // A one-off national closure (taji-types' `HISTORICAL_CLOSURES` — a state funeral,
            // say), measured IDENTICAL to the recurring full-closure group. "Not one of the ten"
            // is the whole test, so a future one-off needs no edit here.
            Some(_) => RthDay::Closed,
            None => panic!(
                "SessionCalendar::CmeEquityIndexFutures: {date} classified NYSE Holiday but \
                 holiday_name returned None — taji-types invariant violated (a Holiday date must \
                 carry a name); refusing rather than guessing"
            ),
        }
    }

    /// Whether this venue trades RTH on `date` at all.
    #[must_use]
    pub fn is_session_day(self, date: jiff::civil::Date) -> bool {
        matches!(self.rth_day(date), RthDay::Trades { .. })
    }

    /// This venue's RTH close on `date` as a DST-correct UTC instant; `None` when it does not
    /// trade. The anchor every `BeforeSessionEnd` alert hangs on.
    #[must_use]
    pub fn session_end_utc(self, date: jiff::civil::Date) -> Option<jiff::Timestamp> {
        self.session(date).map(|s| s.close)
    }
}

/// Grains' daily pause, 7:45-8:30 a.m. CT.
const GRAINS_BREAK: &[(jiff::civil::Time, jiff::civil::Time)] = &[(
    jiff::civil::Time::constant(8, 45, 0, 0),
    jiff::civil::Time::constant(9, 30, 0, 0),
)];

/// One trading day of a calendar: its RTH `open..close`, and whether the close
/// came early.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Session {
    pub date: jiff::civil::Date,
    pub open: jiff::Timestamp,
    pub close: jiff::Timestamp,
    pub early: bool,
}

impl SessionCalendar {
    /// The calendar `class` trades on; `None` for a market that never closes.
    #[must_use]
    pub fn of(class: crate::InstrumentClass) -> Option<Self> {
        use crate::InstrumentClass as C;
        match class {
            C::Equity | C::Option | C::Index => Some(Self::UsEquities),
            C::Future | C::FutureOption => Some(Self::CmeEquityIndexFutures),
            C::Crypto | C::Forex => None,
        }
    }

    /// The calendar `symbol` trades on: a future's or future option's its
    /// root's ([`Self::of_root`]), anything else its class's ([`Self::of`]).
    #[must_use]
    pub fn of_symbol(symbol: &str) -> Option<Self> {
        match crate::data_request::future_root(symbol) {
            Some(root) => Some(Self::of_root(root)),
            None => Self::of(crate::InstrumentClass::of_symbol(symbol)),
        }
    }

    /// The calendar a `class` item keyed `symbol` trades on: a future's or
    /// future option's its root's ([`Self::of_root`]), else its class's.
    #[must_use]
    pub fn of_class(class: crate::InstrumentClass, symbol: &str) -> Option<Self> {
        use crate::InstrumentClass as C;
        match (class, crate::data_request::future_root(symbol)) {
            (C::Future | C::FutureOption, Some(root)) => Some(Self::of_root(root)),
            _ => Self::of(class),
        }
    }

    /// The calendar `item` trades on; `None` for a series.
    #[must_use]
    pub fn of_item(item: &crate::Subject) -> Option<Self> {
        Self::of_class(item.class()?, &item.key())
    }

    /// A CME root's calendar ([`CME_ROOTS`]).
    #[must_use]
    pub fn of_root(root: &str) -> Self {
        CME_ROOTS
            .iter()
            .find(|(r, _)| *r == root)
            .map_or(Self::CmeEquityIndexFutures, |(_, cal)| *cal)
    }

    /// `date`'s regular session, `None` on a day it does not trade.
    pub fn session(self, date: jiff::civil::Date) -> Option<Session> {
        let RthDay::Trades { close } = self.rth_day(date) else {
            return None;
        };
        // RTH opens 09:30 ET, full and short days alike (grains' 8:30 CT reopen).
        Some(Session {
            date,
            open: et_wall_instant(date, 9, 30)?,
            close: rth_instant(date, close)?,
            early: close < self.full_close(),
        })
    }
}

/// Every session of `cal` dated `from..=to`, in date order.
#[must_use]
pub fn sessions(
    cal: SessionCalendar,
    from: jiff::civil::Date,
    to: jiff::civil::Date,
) -> Vec<Session> {
    from.series(jiff::ToSpan::day(1))
        .take_while(|d| *d <= to)
        .filter_map(|d| cal.session(d))
        .collect()
}

/// The session of `ts`'s New York date, whether or not `ts` is inside it.
#[must_use]
pub fn session_at(cal: SessionCalendar, ts: jiff::Timestamp) -> Option<Session> {
    cal.session(ts.to_zoned_datetime(ny()).date())
}

/// The trade date whose session holds the instant `ts_utc_us` (UTC µs). On a
/// Globex calendar a session opens the evening before its date (a CME bar at
/// or after 18:00 ET is the next trading date's), and an instant between a
/// close and the next open, or across the weekend, is in none; on US
/// equities it is the ET date of a session day.
#[must_use]
pub fn trade_date(cal: SessionCalendar, ts_utc_us: i64) -> Option<jiff::civil::Date> {
    use jiff::civil::Weekday::{Saturday, Sunday};
    let ts = jiff::Timestamp::from_microsecond(ts_utc_us).ok()?;
    let et = ts.to_zoned_datetime(ny());
    let Some(globex) = cal.globex() else {
        return cal.is_session_day(et.date()).then(|| et.date());
    };
    let mut date = if globex.overnight() && et.time() >= globex.open {
        et.date().tomorrow().ok()?
    } else {
        et.date()
    };
    while globex.weekend.is_some() && matches!(date.weekday(), Saturday | Sunday) {
        date = date.tomorrow().ok()?;
    }
    let close = et_wall_instant(date, globex.close.hour(), globex.close.minute())?;
    (cal.is_session_day(date) && globex.opens(date)? <= ts && ts < close).then_some(date)
}

/// `date`'s extended session: 04:00 ET to four hours past the RTH close (20:00;
/// 17:00 on a half day). `None` on a closed day, and on CME for now.
#[must_use]
pub fn extended(
    cal: SessionCalendar,
    date: jiff::civil::Date,
) -> Option<(jiff::Timestamp, jiff::Timestamp)> {
    if cal != SessionCalendar::UsEquities {
        return None;
    }
    let session = cal.session(date)?;
    Some((
        et_wall_instant(date, 4, 0)?,
        session.close.checked_add(jiff::ToSpan::hours(4)).ok()?,
    ))
}

/// `date`'s extended session of the US option `symbol`: an index option's
/// ([`crate::facts::is_index_option_root`]) from its 09:30 ET open to Cboe's
/// Curb end, [`CURB_END_LAG_MIN`] past the equities' close (17:00 ET), or on a
/// half day, with no Curb, to its 13:15 close; any
/// other's from Cboe's pre-market open, 07:30 ET, to its post-market's end,
/// [`LATE_OPTION_CLOSE_LAG_MIN`] past the equities' close (16:15 ET, 13:15 on
/// a half day). Cboe's single-stock and ETF sessions, 07:30-09:25 and
/// 16:00-16:15 ET from 2026-10-19 (ir.cboe.com, read 2026-12-01); its index
/// Curb 16:15-17:00 and GTH 20:15-09:25 (cboe.com/about/hours/us-options, read
/// 2026-12-02). TradeStation's `USOptPreAndPost` served SPXW its Curb bars to
/// 16:59 and no GTH bar (SIM, 2026-11-24 to 12-02), so GTH is left out.
/// `None` on a closed day.
#[must_use]
pub fn option_extended(
    symbol: &str,
    date: jiff::civil::Date,
) -> Option<(jiff::Timestamp, jiff::Timestamp)> {
    let session = SessionCalendar::UsEquities.session(date)?;
    let index = matches!(
        crate::intent::Instrument::of_symbol(symbol),
        Some(crate::intent::Instrument::Option { root, .. }) if crate::facts::is_index_option_root(&root)
    );
    let (open, lag) = if index && !session.early {
        (session.open, CURB_END_LAG_MIN)
    } else if index {
        (session.open, LATE_OPTION_CLOSE_LAG_MIN)
    } else {
        (et_wall_instant(date, 7, 30)?, LATE_OPTION_CLOSE_LAG_MIN)
    };
    let close = session
        .close
        .checked_add(jiff::SignedDuration::from_mins(lag))
        .ok()?;
    Some((open, close))
}

/// Minutes Cboe's index option Curb runs past the equities' close: to 17:00
/// ET. None runs on a half day: Cboe's holiday table lists no Curb, and
/// Robinhood's dated `markets/XNYS/hours` for 2026-12-24 and 2027-11-26 (read
/// 2026-12-20) carry no index Curb where a full day's carry 16:15-17:00.
pub const CURB_END_LAG_MIN: i64 = 60;

/// The ET hour a US equities 24/5 trading day opens, on the evening before.
pub const H24_OPEN_HOUR: i8 = 20;

/// The session day whose 24/5 trading day holds `ts`: its New York date, or
/// the next one from [`H24_OPEN_HOUR`]. Not checked for a session day ([`h24`]).
#[must_use]
pub fn h24_date(ts: jiff::Timestamp) -> Option<jiff::civil::Date> {
    let et = ts.to_zoned_datetime(ny());
    if et.hour() >= H24_OPEN_HOUR {
        et.date().tomorrow().ok()
    } else {
        Some(et.date())
    }
}

/// `date`'s US equities 24/5 trading day: [`H24_OPEN_HOUR`] ET the evening
/// before to its extended close (the `24h` day, so a Monday's opens
/// Sunday 20:00 ET, a half day's closes 17:00 ET). `None` on a closed day.
#[must_use]
pub fn h24(date: jiff::civil::Date) -> Option<(jiff::Timestamp, jiff::Timestamp)> {
    let (_, close) = extended(SessionCalendar::UsEquities, date)?;
    Some((
        et_wall_instant(date.yesterday().ok()?, H24_OPEN_HOUR, 0)?,
        close,
    ))
}

/// Whether `ts` is in US equities' overnight session: inside a 24/5 trading
/// day ([`h24`]) and outside the extended session, so 20:00–04:00 ET on the
/// nights before a session day.
#[must_use]
pub fn overnight(ts: jiff::Timestamp) -> bool {
    use crate::capabilities::EquitySession;
    equity_session(ts) == EquitySession::H24
        && h24_date(ts)
            .and_then(h24)
            .is_some_and(|(open, close)| (open..close).contains(&ts))
}

/// Minutes a US index's session runs past the equities close: SP:SPX
/// to 16:10 ET. On an equity early-close day it
/// closes with the equities.
pub const INDEX_CLOSE_LAG_MIN: i64 = 10;

/// Minutes Cboe's index and ETF options trade past the equities close: RTH to
/// 16:15 ET, and to 13:15 on an early-close day (Cboe's "Holiday Sessions (C1
/// Only)" and "Regular Trading Hours vs. Global/Curb Trading Hours" tech-spec
/// pages, read 2026-11-08). A single-stock option's 16:00-16:15 is Curb, not
/// RTH, and stays out; on an early-close day its RTH ends 13:00 (cboe.com/notices/
/// content/?id=57451, read 2026-11-08), and the 13:00-13:15 Curb added from
/// 2026-11-16 (Cboe's Equity Options Extended Trading Hours FAQ, read
/// 2026-11-08) stays out too.
pub const LATE_OPTION_CLOSE_LAG_MIN: i64 = 15;

/// The option roots whose RTH runs to 16:15 ET, index and ETF: the whole of
/// Firstrade's "Options that trade until 4:15 pm" list, fetched 2026-11-08
/// (help.firstrade.info/en/articles/9264922), plus DJXW, which Cboe lists
/// to 16:15 with DJX (Cboe's DJX daily expirations release, 2026-05-18). Cboe's
/// C1 hours page names no ETF, only that those that traded to 16:15 keep doing so.
const LATE_OPTION_ROOTS: &[&str] = &[
    "DBA", "DBB", "DBC", "DBO", "DIA", "DJX", "DJXW", "EEM", "EFA", "EWZ", "FXI", "GLD", "HYG",
    "IEF", "IWM", "IWN", "IWO", "IYR", "KBE", "KRE", "KWEB", "LQD", "MDY", "MOO", "MRUT", "NDX",
    "NDXP", "OEF", "OEX", "QQQ", "RSP", "RUT", "RUTW", "SLV", "SMH", "SOXL", "SOXX", "SPX", "SPXW",
    "SPY", "SVIX", "SVXY", "TLT", "UNG", "UUP", "UVIX", "UVXY", "VIX", "VIXM", "VIXW", "VIXY",
    "VXX", "XEO", "XHB", "XLB", "XLC", "XLE", "XLF", "XLI", "XLK", "XLP", "XLRE", "XLU", "XLV",
    "XLY", "XME", "XOP", "XRT", "XSP",
];

/// The cash-settled PM index roots whose expiring series stop at the equities
/// close on their last day (Firstrade's page, and Cboe's SPXW specification:
/// "4:00 pm ET, and at 1:00 pm ET for any half day holiday"), plus DJXW, whose
/// SR-CBOE-2026-005 the SEC approved 2026-04-10, before its first listing on
/// 2026-05-18 (sec.gov/files/rules/sro/cboe/2026/34-105196.pdf, read 2026-11-08).
const EXPIRING_AT_CLOSE_ROOTS: &[&str] =
    &["NDXP", "RUTW", "MRUT", "SPXW", "XSP", "OEX", "XEO", "DJXW"];

/// Minutes an item's regular session runs past US equities' close, on a full
/// day and on an early-close day; none on `expiring`, the series' last day.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CloseLag {
    pub full_min: i64,
    pub early_min: i64,
    pub expiring: Option<jiff::civil::Date>,
}

impl CloseLag {
    pub const NONE: CloseLag = CloseLag {
        full_min: 0,
        early_min: 0,
        expiring: None,
    };
}

impl SessionCalendar {
    /// [`Self::session`] closing `lag` later.
    #[must_use]
    pub fn session_lagging(self, date: jiff::civil::Date, lag: CloseLag) -> Option<Session> {
        let session = self.session(date)?;
        let min = if lag.expiring == Some(date) {
            0
        } else if session.early {
            lag.early_min
        } else {
            lag.full_min
        };
        Some(Session {
            close: session
                .close
                .checked_add(jiff::SignedDuration::from_mins(min))
                .ok()?,
            ..session
        })
    }
}

/// How long the `class` item `symbol` trades past US equities' RTH close: an
/// index [`INDEX_CLOSE_LAG_MIN`] on a full day, an option on a
/// [`LATE_OPTION_ROOTS`] root [`LATE_OPTION_CLOSE_LAG_MIN`] (none on the last
/// day of an [`EXPIRING_AT_CLOSE_ROOTS`] series), anything else none.
#[must_use]
pub fn close_lag(class: crate::InstrumentClass, symbol: &str) -> CloseLag {
    use crate::InstrumentClass as C;
    match class {
        C::Index => CloseLag {
            full_min: INDEX_CLOSE_LAG_MIN,
            early_min: 0,
            expiring: None,
        },
        C::Option => match crate::intent::Instrument::of_symbol(symbol) {
            Some(crate::intent::Instrument::Option { root, expiry, .. }) => {
                option_close_lag(&root, Some(expiry))
            }
            _ => CloseLag::NONE,
        },
        _ => CloseLag::NONE,
    }
}

/// [`close_lag`] of an option on `root` whose series expires on `expiry`;
/// with none, a [`EXPIRING_AT_CLOSE_ROOTS`] root's series not expiring.
#[must_use]
pub fn option_close_lag(root: &str, expiry: Option<jiff::civil::Date>) -> CloseLag {
    if !LATE_OPTION_ROOTS.contains(&root) {
        return CloseLag::NONE;
    }
    CloseLag {
        full_min: LATE_OPTION_CLOSE_LAG_MIN,
        early_min: LATE_OPTION_CLOSE_LAG_MIN,
        expiring: expiry.filter(|_| EXPIRING_AT_CLOSE_ROOTS.contains(&root)),
    }
}

/// `date`'s session of the US-equities-family `class` item `symbol`: the
/// equities' regular session, closing [`close_lag`] later.
#[must_use]
pub fn us_session(
    class: crate::InstrumentClass,
    symbol: &str,
    date: jiff::civil::Date,
) -> Option<Session> {
    SessionCalendar::UsEquities.session_lagging(date, close_lag(class, symbol))
}

/// The ET hour a spot forex trading day opens, the evening before its date
/// (FX 1700-1700).
pub const FOREX_OPEN_HOUR: i8 = 17;

/// The spot forex trading day holding `ts`: [`forex_hours`] of its date,
/// [`FOREX_OPEN_HOUR`] ET the evening before to that hour on it, Monday's from
/// Sunday's; `None` from Friday's to Sunday's. Holidays are not represented.
#[must_use]
pub fn forex_day(ts: jiff::Timestamp) -> Option<Session> {
    let et = ts.to_zoned_datetime(ny());
    let date = if et.hour() >= FOREX_OPEN_HOUR {
        et.date().tomorrow().ok()?
    } else {
        et.date()
    };
    forex_hours(date)
}

/// `date`'s spot forex trading day: [`FOREX_OPEN_HOUR`] ET the evening before
/// to that hour on `date`. `None` on a Saturday or Sunday.
#[must_use]
pub fn forex_hours(date: jiff::civil::Date) -> Option<Session> {
    use jiff::civil::Weekday::{Saturday, Sunday};
    if matches!(date.weekday(), Saturday | Sunday) {
        return None;
    }
    Some(Session {
        date,
        open: et_wall_instant(date.yesterday().ok()?, FOREX_OPEN_HOUR, 0)?,
        close: et_wall_instant(date, FOREX_OPEN_HOUR, 0)?,
        early: false,
    })
}

/// The venue's whole trading span of `date`'s session: US equities' extended
/// session ([`extended`]); on a Globex calendar its open the evening before to
/// its Globex close, or to the regular close on an early-close day, when the
/// venue halts there. Breaks are not represented. `None` on a day it does not
/// trade.
#[must_use]
pub fn hours(
    cal: SessionCalendar,
    date: jiff::civil::Date,
) -> Option<(jiff::Timestamp, jiff::Timestamp)> {
    let Some(globex) = cal.globex() else {
        return extended(cal, date);
    };
    let RthDay::Trades { close } = cal.rth_day(date) else {
        return None;
    };
    let close = if close < cal.full_close() {
        rth_instant(date, close)?
    } else {
        et_wall_instant(date, globex.close.hour(), globex.close.minute())?
    };
    Some((globex.opens(date)?, close))
}

/// The Globex session of `cal` that `ts` trades in, `(open, close)` ([`hours`] of its trade
/// date, dated by its close); `None` in the daily halt, a break, the weekend, a holiday CME
/// closes, and on a calendar with no Globex hours.
#[must_use]
pub fn globex_session(
    cal: SessionCalendar,
    ts: jiff::Timestamp,
) -> Option<(jiff::Timestamp, jiff::Timestamp)> {
    use jiff::civil::Weekday::{Saturday, Sunday};
    let globex = cal.globex()?;
    let et = ts.to_zoned_datetime(ny());
    let mut day = et.date();
    if et.time() >= globex.close {
        day = day.tomorrow().ok()?;
    }
    // A market open over the weekend trades it as Monday's session.
    while globex.weekend.is_some() && matches!(day.weekday(), Saturday | Sunday) {
        day = day.tomorrow().ok()?;
    }
    let wall = |date: jiff::civil::Date, at: jiff::civil::Time| {
        et_wall_instant(date, at.hour(), at.minute())
    };
    let (open, close) = hours(cal, day)?;
    let saturday = day.checked_sub(jiff::Span::new().days(2)).ok()?;
    let dark = globex
        .breaks
        .iter()
        .map(|&(from, to)| (day, from, to))
        .chain(globex.weekend.map(|(from, to)| (saturday, from, to)))
        .filter_map(|(date, from, to)| Some((wall(date, from)?, wall(date, to)?)))
        .any(|(from, to)| (from..to).contains(&ts));
    (open <= ts && ts < close && !dark).then_some((open, close))
}

/// Whether `symbol` trades at `ts`: a crypto pair always, a forex pair inside its
/// [`forex_day`], a future inside its [`globex_session`], anything else inside its day's
/// [`extended`] session.
#[must_use]
pub fn trades_at(symbol: &str, class: crate::InstrumentClass, ts: jiff::Timestamp) -> bool {
    use crate::InstrumentClass;
    match class {
        InstrumentClass::Crypto => true,
        InstrumentClass::Forex => forex_day(ts).is_some(),
        InstrumentClass::Future | InstrumentClass::FutureOption => {
            SessionCalendar::of_class(class, symbol)
                .and_then(|cal| globex_session(cal, ts))
                .is_some()
        }
        _ => {
            let cal = SessionCalendar::UsEquities;
            session_at(cal, ts)
                .and_then(|session| extended(cal, session.date))
                .is_some_and(|(open, close)| (open..close).contains(&ts))
        }
    }
}

/// The session an equity order placed at `ts` defaults to: `Regular` inside
/// the day's RTH, `Extended` inside the rest of its extended session, else
/// `H24`, the only one an order placed then can work in (it fills from the
/// next 24/5 day's open, [`h24`]). Never `Pre` or `Post`.
#[must_use]
pub fn equity_session(ts: jiff::Timestamp) -> crate::capabilities::EquitySession {
    use crate::capabilities::EquitySession;
    let cal = SessionCalendar::UsEquities;
    let Some(session) = session_at(cal, ts) else {
        return EquitySession::H24;
    };
    if (session.open..session.close).contains(&ts) {
        return EquitySession::Regular;
    }
    match extended(cal, session.date) {
        Some((from, to)) if (from..to).contains(&ts) => EquitySession::Extended,
        _ => EquitySession::H24,
    }
}

fn ny() -> jiff::tz::TimeZone {
    jiff::tz::TimeZone::get("America/New_York").expect("tzdb has America/New_York")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_equity_session_follows_the_half_day_and_the_holiday() {
        use crate::capabilities::EquitySession::{Extended, H24, Regular};
        for (at, want) in [
            ("2024-11-29T14:29:00Z", Extended),
            ("2024-11-29T14:30:00Z", Regular),
            ("2024-11-29T17:59:00Z", Regular),
            ("2024-11-29T18:00:00Z", Extended),
            ("2024-11-29T21:59:00Z", Extended),
            ("2024-11-29T22:00:00Z", H24),
            ("2024-11-28T16:00:00Z", H24),
            ("2024-11-30T16:00:00Z", H24),
            ("2024-11-26T08:59:00Z", H24),
            ("2024-11-26T09:00:00Z", Extended),
            ("2024-11-26T20:59:00Z", Regular),
            ("2024-11-26T21:00:00Z", Extended),
            ("2024-11-27T00:59:00Z", Extended),
            ("2024-11-27T01:00:00Z", H24),
        ] {
            assert_eq!(equity_session(ts(at)), want, "{at}");
        }
    }

    /// The night before a session day, Sunday's included; not a Friday's or
    /// Saturday's, not the eve of a holiday, never inside the extended session.
    #[test]
    fn overnight_is_the_24h_day_outside_the_extended_session() {
        for (at, want) in [
            ("2026-11-04T03:00:00Z", true),  // Tue 22:00 ET
            ("2026-11-04T00:59:00Z", false), // Tue 19:59 ET
            ("2026-11-04T01:00:00Z", true),  // Tue 20:00 ET
            ("2026-11-04T08:59:00Z", true),  // Wed 03:59 ET
            ("2026-11-04T09:00:00Z", false), // Wed 04:00 ET
            ("2026-11-07T02:00:00Z", false), // Fri 21:00 ET
            ("2026-11-07T17:00:00Z", false), // Sat 12:00 ET
            ("2026-11-09T00:00:00Z", false), // Sun 19:00 ET
            ("2026-11-09T02:00:00Z", true),  // Sun 21:00 ET
            ("2026-11-26T03:00:00Z", false), // Wed 22:00 ET before Thanksgiving
            ("2026-11-04T15:00:00Z", false), // Wed 10:00 ET
        ] {
            assert_eq!(overnight(ts(at)), want, "{at}");
        }
    }

    fn ts(s: &str) -> jiff::Timestamp {
        s.parse().expect("valid RFC3339")
    }

    /// An ETF option's from 07:30 to 16:15 ET on a full day, to 13:15 on a
    /// half day; an SPXW option's from 09:30 to 17:00; none on a holiday.
    #[test]
    fn an_options_extended_session_runs_to_its_curbs_end() {
        let day = |y, m, d| jiff::civil::date(y, m, d);
        let spy = "SPY261204C00740000";
        assert_eq!(
            option_extended(spy, day(2026, 12, 1)),
            Some((ts("2026-12-01T12:30:00Z"), ts("2026-12-01T21:15:00Z")))
        );
        assert_eq!(
            option_extended(spy, day(2026, 11, 27)),
            Some((ts("2026-11-27T12:30:00Z"), ts("2026-11-27T18:15:00Z")))
        );
        assert_eq!(
            option_extended("SPXW261204C07400000", day(2026, 12, 1)),
            Some((ts("2026-12-01T14:30:00Z"), ts("2026-12-01T22:00:00Z")))
        );
        // No Curb on a half day: the index option ends at its 13:15 close.
        assert_eq!(
            option_extended("SPXW261127C07400000", day(2026, 11, 27)),
            Some((ts("2026-11-27T14:30:00Z"), ts("2026-11-27T18:15:00Z")))
        );
        assert_eq!(option_extended(spy, day(2026, 11, 26)), None);
    }

    /// 16:10 ET on a full day, the equities' own close on a half day, none on a holiday.
    #[test]
    fn an_index_closes_ten_minutes_after_equities_and_with_them_on_a_half_day() {
        let d = jiff::civil::date;
        let close =
            |date| us_session(crate::InstrumentClass::Index, "", date).map(|s| (s.open, s.close));
        assert_eq!(
            close(d(2026, 11, 5)),
            Some((ts("2026-11-05T14:30:00Z"), ts("2026-11-05T21:10:00Z")))
        );
        assert_eq!(
            close(d(2026, 11, 27)).map(|(_, close)| close),
            Some(ts("2026-11-27T18:00:00Z"))
        );
        assert_eq!(
            close(d(2025, 12, 24)).map(|(_, close)| close),
            Some(ts("2025-12-24T18:00:00Z")),
            "13:00 ET"
        );
        assert_eq!(
            us_session(crate::InstrumentClass::Index, "$SPX", d(2025, 12, 24)).map(|s| s.close),
            Some(ts("2025-12-24T18:00:00Z"))
        );
        assert_eq!(close(d(2026, 11, 26)), None);
    }

    /// Every Firstrade-listed index and ETF root closes 16:15 (13:15 on a half
    /// day); a single stock and an unlisted ETF do not. The
    /// expiring series of a cash-settled PM root closes with the equities.
    #[test]
    fn an_index_or_etf_option_closes_at_1615_unless_it_expires() {
        use crate::InstrumentClass::Option;
        let d = jiff::civil::date;
        let close = |symbol: &str, date| us_session(Option, symbol, date).map(|s| s.close);
        let (full, half) = (d(2026, 11, 5), d(2026, 11, 27));
        for root in [
            "SPX", "SPXW", "XSP", "NDX", "NDXP", "RUT", "VIX", "SPY", "QQQ", "IWM", "DIA", "XLRE",
            "VXX", "MRUT", "OEX", "XEO", "VIXW", "DJXW",
        ] {
            let symbol = format!("{root}261204C00450000");
            assert_eq!(
                close(&symbol, full),
                Some(ts("2026-11-05T21:15:00Z")),
                "{root}"
            );
            assert_eq!(
                close(&symbol, half),
                Some(ts("2026-11-27T18:15:00Z")),
                "{root} half"
            );
        }
        for symbol in ["AAPL261204C00200000", "ARKK261204C00050000"] {
            assert_eq!(
                close(symbol, full),
                Some(ts("2026-11-05T21:00:00Z")),
                "{symbol}"
            );
        }
        // Either side of Cboe's 2026-11-16 early-close Curb: RTH ends 13:00.
        assert_eq!(
            close("AAPL251205C00200000", d(2025, 11, 28)),
            Some(ts("2025-11-28T18:00:00Z"))
        );
        assert_eq!(
            close("AAPL261204C00200000", half),
            Some(ts("2026-11-27T18:00:00Z"))
        );
        for root in ["NDXP", "RUTW", "MRUT", "SPXW", "XSP", "OEX", "XEO", "DJXW"] {
            let symbol = format!("{root}261106C00450000");
            assert_eq!(
                close(&symbol, d(2026, 11, 6)),
                Some(ts("2026-11-06T21:00:00Z")),
                "{root}"
            );
            assert_eq!(
                close(&symbol, d(2026, 11, 5)),
                Some(ts("2026-11-05T21:15:00Z")),
                "{root} before"
            );
        }
        assert_eq!(
            close("SPXW261127C00450000", half),
            Some(ts("2026-11-27T18:00:00Z")),
            "expiring on a half day"
        );
        assert_eq!(
            close("SPX261106C00450000", d(2026, 11, 6)),
            Some(ts("2026-11-06T21:15:00Z"))
        );
        assert_eq!(close("SPXW261106C07000000", d(2026, 11, 26)), None);
    }

    /// 17:00 to 17:00 New York in either clock, Monday's from Sunday 17:00,
    /// none from Friday 17:00.
    #[test]
    fn a_forex_day_runs_17_00_to_17_00_new_york() {
        let d = jiff::civil::date;
        let day = |at| forex_day(ts(at)).map(|s| (s.date, s.open, s.close));
        assert_eq!(
            day("2026-11-04T22:00:00Z"),
            Some((
                d(2026, 11, 5),
                ts("2026-11-04T22:00:00Z"),
                ts("2026-11-05T22:00:00Z")
            )),
            "Wed 17:00 EST"
        );
        assert_eq!(
            day("2026-07-08T20:59:00Z").map(|(date, open, _)| (date, open)),
            Some((d(2026, 7, 8), ts("2026-07-07T21:00:00Z"))),
            "Wed 16:59 EDT"
        );
        assert_eq!(
            day("2026-11-06T21:59:00Z").map(|s| s.0),
            Some(d(2026, 11, 6))
        );
        assert_eq!(day("2026-11-06T22:00:00Z"), None, "Fri 17:00 EST");
        assert_eq!(day("2026-11-08T21:59:00Z"), None, "Sun 16:59 EST");
        assert_eq!(
            day("2026-11-08T22:00:00Z").map(|s| s.0),
            Some(d(2026, 11, 9)),
            "Sun 17:00 EST"
        );
    }

    /// CME's Sunday 18:00 ET open is Monday's; Friday after the close and
    /// Saturday are none; the evening before a shortened holiday is its; an
    /// equity's is the ET date of a session day.
    #[test]
    fn a_trade_date_is_the_session_that_holds_the_instant() {
        use SessionCalendar::{CmeEquityIndexFutures as Cme, UsEquities};
        let on = |cal, at: &str| trade_date(cal, ts(at).as_microsecond());
        let d = jiff::civil::date;
        assert_eq!(on(Cme, "2025-11-30T22:59:00Z"), None, "Sunday 17:59 ET");
        assert_eq!(
            on(Cme, "2025-11-30T23:00:00Z"),
            Some(d(2025, 12, 1)),
            "Sunday 18:00 ET"
        );
        assert_eq!(
            on(Cme, "2025-12-01T20:59:00Z"),
            Some(d(2025, 12, 1)),
            "Monday 15:59 ET"
        );
        assert_eq!(
            on(Cme, "2025-12-01T23:00:00Z"),
            Some(d(2025, 12, 2)),
            "Monday 18:00 ET"
        );
        assert_eq!(on(Cme, "2025-12-05T22:30:00Z"), None, "Friday 17:30 ET");
        assert_eq!(on(Cme, "2025-12-05T23:30:00Z"), None, "Friday 18:30 ET");
        assert_eq!(on(Cme, "2025-12-06T15:00:00Z"), None, "Saturday");
        assert_eq!(
            on(Cme, "2025-07-03T22:00:00Z"),
            Some(d(2025, 7, 4)),
            "July 3 18:00 EDT"
        );
        assert_eq!(
            on(Cme, "2025-11-27T23:00:00Z"),
            Some(d(2025, 11, 28)),
            "to a half day"
        );
        // The Sunday-open session's close alert still anchors on its close.
        let alert = crate::alerts::AlertFire::BeforeSessionEnd { minutes: 1 };
        let at = crate::alerts::fire_instant(alert, Cme, d(2025, 12, 1)).expect("Monday");
        assert_eq!(at, ts("2025-12-01T21:14:00Z"));
        assert_eq!(trade_date(Cme, at.as_microsecond()), Some(d(2025, 12, 1)));
        assert_eq!(on(UsEquities, "2025-12-01T15:00:00Z"), Some(d(2025, 12, 1)));
        assert_eq!(on(UsEquities, "2025-12-01T23:30:00Z"), Some(d(2025, 12, 1)));
        assert_eq!(on(UsEquities, "2025-12-06T15:00:00Z"), None);
    }

    #[test]
    fn the_venues_hours_run_to_its_globex_close_or_its_early_close() {
        let cme = SessionCalendar::CmeEquityIndexFutures;
        let et = |date: jiff::civil::Date, h, m| et_wall_instant(date, h, m).unwrap();
        let close = |date| hours(cme, date).map(|(_, close)| close);
        let d = jiff::civil::date;
        assert_eq!(close(d(2021, 11, 26)), Some(et(d(2021, 11, 26), 13, 15)));
        assert_eq!(
            hours(cme, d(2025, 12, 1)),
            Some((et(d(2025, 11, 30), 18, 0), et(d(2025, 12, 1), 17, 0)))
        );
        assert_eq!(close(d(2025, 7, 4)), Some(et(d(2025, 7, 4), 13, 0)));
        assert_eq!(hours(cme, d(2025, 12, 6)), None);
        let eq = SessionCalendar::UsEquities;
        assert_eq!(
            hours(eq, d(2025, 11, 28)),
            Some((et(d(2025, 11, 28), 4, 0), et(d(2025, 11, 28), 17, 0)))
        );
    }

    #[test]
    fn thanksgiving_week_has_four_sessions_the_last_early() {
        let week = sessions(
            SessionCalendar::UsEquities,
            jiff::civil::date(2024, 11, 25),
            jiff::civil::date(2024, 11, 29),
        );
        assert_eq!(week.len(), 4, "Thanksgiving is closed");
        assert!(week[..3].iter().all(|s| !s.early));
        let friday = week[3];
        assert_eq!(friday.date, jiff::civil::date(2024, 11, 29));
        assert!(friday.early);
        assert_eq!(friday.open, ts("2024-11-29T14:30:00Z"));
        assert_eq!(friday.close, ts("2024-11-29T18:00:00Z"));
        assert_eq!(
            session_at(SessionCalendar::UsEquities, ts("2024-11-29T23:00:00Z")),
            Some(friday)
        );
        assert_eq!(
            extended(SessionCalendar::UsEquities, friday.date),
            Some((ts("2024-11-29T09:00:00Z"), ts("2024-11-29T22:00:00Z")))
        );
        assert_eq!(
            session_at(SessionCalendar::UsEquities, ts("2024-11-28T15:00:00Z")),
            None
        );
    }

    /// A caller may pass an operator-configured `hour`/`minute`; an out-of-range one returns
    /// `None`, never a panic.
    #[test]
    fn an_out_of_range_wall_time_is_none_not_a_panic() {
        let date: jiff::civil::Date = "2026-07-06".parse().expect("a valid date");
        assert_eq!(
            et_wall_instant(date, 99, 5),
            None,
            "hour 99 is not a wall-clock hour"
        );
        assert_eq!(et_wall_instant(date, -1, 0), None, "nor is hour -1");
        assert_eq!(et_wall_instant(date, 19, 60), None, "nor is minute 60");
        // And the in-range value still resolves, so the guard did not simply close the door:
        // 19:05 ET on an EDT date is 23:05Z, an at-the-open alert's instant.
        assert_eq!(
            et_wall_instant(date, 19, 5),
            Some(ts("2026-07-06T23:05:00Z"))
        );
    }

    #[test]
    fn full_session_open_and_close_are_utc_correct() {
        // 2026-07-06 Mon FullSession (EDT, UTC-4): 09:30 ET = 13:30Z, 16:00 ET
        // = 20:00Z.
        let d = jiff::civil::date(2026, 7, 6);
        assert_eq!(
            session_open_utc(d),
            Some("2026-07-06T13:30:00Z".parse().unwrap())
        );
        assert_eq!(
            session_end_utc(d),
            Some("2026-07-06T20:00:00Z".parse().unwrap())
        );
    }

    #[test]
    fn half_day_open_is_0930_close_is_1300() {
        // 2026-11-27 EarlyClose (EST, UTC-5): 09:30 ET = 14:30Z, 13:00 ET =
        // 18:00Z.
        let d = jiff::civil::date(2026, 11, 27);
        assert!(matches!(classify(d), MarketDay::EarlyClose { .. }));
        assert_eq!(
            session_open_utc(d),
            Some("2026-11-27T14:30:00Z".parse().unwrap())
        );
        assert_eq!(
            session_end_utc(d),
            Some("2026-11-27T18:00:00Z".parse().unwrap())
        );
    }

    #[test]
    fn weekend_and_holiday_have_no_open_or_close() {
        // Sat 2026-07-11.
        let sat = jiff::civil::date(2026, 7, 11);
        assert_eq!(session_open_utc(sat), None);
        assert_eq!(session_end_utc(sat), None);
        // Memorial Day 2026-05-25.
        let holiday = jiff::civil::date(2026, 5, 25);
        assert_eq!(session_open_utc(holiday), None);
        assert_eq!(session_end_utc(holiday), None);
    }

    /// A half day closes 13:00 ET at NYSE and 13:15 ET at CME, so anything
    /// anchored on the session close lands a quarter of an hour early for a futures seat.
    /// 2026-11-27 is the day-after-Thanksgiving half day (EST, UTC-5).
    #[test]
    fn a_half_day_closes_fifteen_minutes_later_at_cme_than_at_nyse() {
        let d = jiff::civil::date(2026, 11, 27);
        let nyse = SessionCalendar::UsEquities.session_end_utc(d).unwrap();
        let cme = SessionCalendar::CmeEquityIndexFutures
            .session_end_utc(d)
            .unwrap();
        assert_eq!(
            nyse,
            "2026-11-27T18:00:00Z".parse().unwrap(),
            "NYSE 13:00 ET"
        );
        assert_eq!(cme, "2026-11-27T18:15:00Z".parse().unwrap(), "CME 13:15 ET");
        // Epoch-second arithmetic rather than a `Span` comparison: `Timestamp - Timestamp` picks
        // its own largest unit, so `get_minutes()` on a 900-second span reads 0.
        assert_eq!(
            cme.as_second() - nyse.as_second(),
            15 * 60,
            "the NYSE anchor is 15 minutes early for a futures seat — flattening then leaves \
             a quarter hour of unmanaged exposure"
        );
    }

    /// CME TRADES on seven NYSE holidays.
    /// Under the NYSE calendar those dates are not session days at all, so a scheduler scans
    /// straight past them and a futures seat holding a position gets NO flatten that day —
    /// which is a categorically worse failure than a fifteen-minute error.
    #[test]
    fn cme_trades_on_the_seven_nyse_holidays_where_nyse_is_shut() {
        for (d, label) in [
            (jiff::civil::date(2026, 1, 19), "Martin Luther King Jr. Day"),
            (jiff::civil::date(2026, 2, 16), "Presidents' Day"),
            (jiff::civil::date(2026, 5, 25), "Memorial Day"),
            (jiff::civil::date(2026, 6, 19), "Juneteenth"),
            (jiff::civil::date(2026, 7, 3), "Independence Day (observed)"),
            (jiff::civil::date(2026, 9, 7), "Labor Day"),
            (jiff::civil::date(2026, 11, 26), "Thanksgiving"),
        ] {
            assert!(
                !SessionCalendar::UsEquities.is_session_day(d),
                "{label} {d}: NYSE is shut"
            );
            assert!(
                SessionCalendar::CmeEquityIndexFutures.is_session_day(d),
                "{label} {d}: CME NQ RTH TRADES (shortened) — an NYSE-only scheduler emits no \
                 alert at all on this date"
            );
            // Shortened to 13:00 ET, not 13:15 — that 15 minutes is the single easiest thing to
            // get wrong here, because the OTHER shortened case (an NYSE EarlyClose) is 13:15.
            let close = SessionCalendar::CmeEquityIndexFutures
                .session_end_utc(d)
                .unwrap();
            let et = close.to_zoned_datetime(jiff::tz::TimeZone::get("America/New_York").unwrap());
            assert_eq!(
                (et.hour(), et.minute()),
                (13, 0),
                "{label} {d}: CME closes 13:00 ET"
            );
        }
    }

    /// The three recurring dates CME is genuinely shut, plus a weekend. Guards the transform
    /// against the opposite error: inventing a session on a day the venue is closed would
    /// schedule a flatten into a void.
    #[test]
    fn cme_is_closed_on_new_years_good_friday_and_christmas() {
        for (d, label) in [
            (jiff::civil::date(2026, 1, 1), "New Year's Day"),
            (jiff::civil::date(2026, 4, 3), "Good Friday"),
            (jiff::civil::date(2026, 12, 25), "Christmas"),
            (jiff::civil::date(2026, 7, 11), "a Saturday"),
        ] {
            assert!(
                !SessionCalendar::CmeEquityIndexFutures.is_session_day(d),
                "{label} {d}: CME NQ RTH is closed"
            );
            assert_eq!(
                SessionCalendar::CmeEquityIndexFutures.session_end_utc(d),
                None
            );
        }
    }

    /// On an ordinary full session CME's regular close is 15 minutes after NYSE's.
    #[test]
    fn cme_closes_an_ordinary_full_session_fifteen_minutes_after_nyse() {
        let d = jiff::civil::date(2026, 7, 6);
        assert_eq!(
            SessionCalendar::UsEquities.session_end_utc(d),
            Some(ts("2026-07-06T20:00:00Z")),
            "NYSE 16:00 EDT"
        );
        assert_eq!(
            SessionCalendar::CmeEquityIndexFutures.session_end_utc(d),
            Some(ts("2026-07-06T20:15:00Z")),
            "CME 16:15 EDT"
        );
    }

    /// A one-off national closure (a state funeral) is not one of the ten rule-based names and is
    /// measured identical to the full-closure group. Pinned so a future one-off needs no edit.
    #[test]
    fn a_one_off_national_closure_is_treated_as_a_full_cme_closure() {
        // 2025-01-09, the Jimmy Carter national day of mourning.
        let d = jiff::civil::date(2025, 1, 9);
        assert!(matches!(classify(d), MarketDay::Holiday), "NYSE was shut");
        assert!(!SessionCalendar::CmeEquityIndexFutures.is_session_day(d));
    }

    #[test]
    fn a_symbols_calendar_is_its_roots() {
        use SessionCalendar::{
            CmeCrypto, CmeEquityIndexFutures, CmeGlobex, CmeGrains, CmeLivestock, UsEquities,
        };
        for (symbol, want) in [
            ("ESZ26", Some(CmeEquityIndexFutures)),
            ("CLZ26", Some(CmeGlobex)),
            ("@ZN", Some(CmeGlobex)),
            ("ZCZ26", Some(CmeGrains)),
            ("ZSF27 C1100", Some(CmeGrains)),
            ("ZW1!", Some(CmeGrains)),
            ("BTCZ26", Some(CmeCrypto)),
            ("MBT.c.0", Some(CmeCrypto)),
            ("LEZ26", Some(CmeLivestock)),
            ("AAPL", Some(UsEquities)),
            ("$SPX", Some(UsEquities)),
            ("BTC/USD", None),
        ] {
            assert_eq!(SessionCalendar::of_symbol(symbol), want, "{symbol}");
        }
        assert_eq!(
            serde_json::to_value([CmeGrains, CmeCrypto, CmeLivestock]).unwrap(),
            serde_json::json!(["cme-grains", "cme-crypto", "cme-livestock"])
        );
    }

    /// LE is one session, 09:30-14:05 ET (0830-1305 Chicago), its Globex hours the
    /// same, opening on its own date and not the evening before.
    #[test]
    fn livestock_is_one_session_0930_to_1405_on_its_own_date() {
        let cal = SessionCalendar::CmeLivestock;
        let date = jiff::civil::date(2026, 9, 15);
        let tue = cal.session(date).unwrap();
        assert_eq!(tue.open, ts("2026-09-15T13:30:00Z"), "09:30 EDT");
        assert_eq!(tue.close, ts("2026-09-15T18:05:00Z"), "14:05 EDT");
        assert!(!tue.early);
        assert_eq!(hours(cal, date), Some((tue.open, tue.close)));
        let monday = jiff::civil::date(2026, 9, 21);
        assert_eq!(
            hours(cal, monday).map(|(open, _)| open),
            Some(ts("2026-09-21T13:30:00Z")),
            "Monday opens Monday, not Sunday"
        );
        let trade_date = |at| trade_date(cal, ts(at).as_microsecond());
        assert_eq!(trade_date("2026-09-15T13:29:00Z"), None);
        assert_eq!(trade_date("2026-09-15T13:30:00Z"), Some(date));
        assert_eq!(trade_date("2026-09-15T18:04:00Z"), Some(date));
        assert_eq!(trade_date("2026-09-15T18:05:00Z"), None);
        assert!(cal.session(jiff::civil::date(2026, 12, 25)).is_none());
        assert!(cal.one_session());
        assert!(!SessionCalendar::CmeGrains.one_session());
        assert!(!SessionCalendar::of_root("ES").one_session());
        assert!(!SessionCalendar::UsEquities.one_session());
    }

    /// LE shuts on every rule-based NYSE holiday, the seven CME's other roots trade among them
    /// (CME:LE1! `session_holidays`), and closes 12:05 CT the day after
    /// Thanksgiving and 12:15 CT on Christmas Eve (its `session-correction`), not on July 3.
    #[test]
    fn livestock_shuts_every_nyse_holiday_and_closes_early_after_thanksgiving_and_christmas_eve() {
        let cal = SessionCalendar::CmeLivestock;
        let d = jiff::civil::date;
        for date in [
            d(2026, 1, 1),
            d(2026, 1, 19),
            d(2026, 2, 16),
            d(2026, 4, 3),
            d(2026, 5, 25),
            d(2026, 6, 19),
            d(2026, 7, 3),
            d(2026, 9, 7),
            d(2026, 11, 26),
            d(2026, 12, 25),
            d(2027, 12, 24),
        ] {
            assert_eq!(cal.session(date), None, "{date}");
            assert_eq!(hours(cal, date), None, "{date}");
        }
        let early = |date| cal.session(date).map(|s| (s.close, s.early));
        assert_eq!(
            early(d(2026, 11, 27)),
            Some((ts("2026-11-27T18:05:00Z"), true)),
            "12:05 CST"
        );
        assert_eq!(
            early(d(2026, 12, 24)),
            Some((ts("2026-12-24T18:15:00Z"), true)),
            "12:15 CST"
        );
        assert_eq!(
            hours(cal, d(2026, 12, 24)).map(|(_, close)| close),
            Some(ts("2026-12-24T18:15:00Z"))
        );
        assert_eq!(
            early(d(2025, 7, 3)),
            Some((ts("2025-07-03T18:05:00Z"), false)),
            "NYSE's July 3 half day is a full LE session"
        );
    }

    #[test]
    fn grains_close_at_1420_and_shut_only_the_three_cme_closures() {
        let cal = SessionCalendar::CmeGrains;
        let tue = cal.session(jiff::civil::date(2026, 9, 15)).unwrap();
        assert_eq!(tue.open, ts("2026-09-15T13:30:00Z"), "09:30 EDT");
        assert_eq!(tue.close, ts("2026-09-15T18:20:00Z"), "14:20 EDT");
        assert!(!tue.early);
        assert!(cal.session(jiff::civil::date(2026, 12, 25)).is_none());
        assert!(cal.session(jiff::civil::date(2026, 7, 11)).is_none());
        let memorial = cal.session(jiff::civil::date(2026, 5, 25)).unwrap();
        assert!(!memorial.early, "unmeasured: a full session");
    }

    #[test]
    fn a_crypto_session_is_0930_to_1615_its_globex_day_from_the_prior_weekday_1702() {
        let cal = SessionCalendar::CmeCrypto;
        let date = jiff::civil::date(2026, 9, 21);
        let monday = cal.session(date).unwrap();
        assert_eq!(monday.open, ts("2026-09-21T13:30:00Z"), "Mon 09:30 EDT");
        assert_eq!(monday.close, ts("2026-09-21T20:15:00Z"), "Mon 16:15 EDT");
        assert!(!monday.early);
        assert_eq!(
            hours(cal, date),
            Some((ts("2026-09-18T21:02:00Z"), ts("2026-09-21T21:00:00Z"))),
            "Fri 17:02 to Mon 17:00 EDT"
        );
        let globex = SessionCalendar::CmeGrains.globex().unwrap();
        assert_eq!(
            globex.opens(jiff::civil::date(2026, 9, 21)),
            Some(ts("2026-09-21T00:00:00Z")),
            "grains' Monday opens Sun 20:00 EDT"
        );
        assert_eq!(SessionCalendar::UsEquities.globex(), None);
    }

    /// ES's regular session is `us_regular`, 08:30-15:15 CT: 09:30-16:15 ET on a
    /// full day, its Globex day still to 17:00; an NYSE half day closes both at 13:15, a
    /// shortened holiday at 13:00.
    #[test]
    fn es_trades_its_regular_session_to_1615_and_globex_to_1700() {
        let es = SessionCalendar::of_root("ES");
        let d = jiff::civil::date;
        let full = es.session(d(2025, 12, 1)).unwrap();
        assert_eq!(
            (full.open, full.close, full.early),
            (
                ts("2025-12-01T14:30:00Z"),
                ts("2025-12-01T21:15:00Z"),
                false
            )
        );
        assert_eq!(
            hours(es, d(2025, 12, 1)).map(|(_, close)| close),
            Some(ts("2025-12-01T22:00:00Z"))
        );
        let half = es.session(d(2025, 11, 28)).unwrap();
        assert_eq!((half.close, half.early), (ts("2025-11-28T18:15:00Z"), true));
        assert_eq!(
            hours(es, d(2025, 11, 28)).map(|(_, close)| close),
            Some(half.close)
        );
        let holiday = es.session(d(2025, 11, 27)).unwrap();
        assert_eq!(
            (holiday.close, holiday.early),
            (ts("2025-11-27T18:00:00Z"), true)
        );
    }

    /// Energy, metals, rates and FX trade the same regular session as ES (NYMEX/COMEX
    /// 0930-1615 New York is the same instants), on its trading days and Globex hours.
    #[test]
    fn every_globex_root_trades_its_regular_session_0930_to_1615() {
        let es = SessionCalendar::of_root("ES");
        for root in [
            "CL", "MCL", "NG", "GC", "MGC", "SI", "HG", "ZB", "ZN", "ZF", "ZT", "6E", "6J", "6B",
        ] {
            let cal = SessionCalendar::of_root(root);
            let monday = cal
                .session(jiff::civil::date(2025, 12, 1))
                .map(|s| (s.open, s.close));
            assert_eq!(
                monday,
                Some((ts("2025-12-01T14:30:00Z"), ts("2025-12-01T21:15:00Z"))),
                "{root}"
            );
            for (y, m, d) in [(2025, 12, 1), (2025, 11, 28), (2025, 12, 6)] {
                let date = jiff::civil::date(y, m, d);
                assert_eq!(cal.session(date), es.session(date), "{root} {date}");
                assert_eq!(hours(cal, date), hours(es, date), "{root} {date}");
            }
        }
    }

    /// The UsEquities arm is exactly the free functions it must not drift from — one classifier
    /// under two spellings, not two implementations of the NYSE calendar.
    #[test]
    fn the_us_equities_arm_matches_the_free_functions_across_a_full_year() {
        let mut d = jiff::civil::date(2026, 1, 1);
        let end = jiff::civil::date(2026, 12, 31);
        while d <= end {
            assert_eq!(
                SessionCalendar::UsEquities.is_session_day(d),
                is_session_day(d),
                "{d}"
            );
            assert_eq!(
                SessionCalendar::UsEquities.session_end_utc(d),
                session_end_utc(d),
                "{d}"
            );
            d = d.tomorrow().expect("within 2026");
        }
    }
}
