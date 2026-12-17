//! `read/calendar/<class>?from=&to=&root=&expiry=`: the session days a class,
//! a futures root or an option series trades on, off the one calendar the
//! kernel and every seat share.

use schemars::JsonSchema;
use serde::Serialize;
use taji_brokerage::InstrumentClass;
use taji_brokerage::calendar::{self, SessionCalendar};

use super::Reply;
use super::data::bad_ask;

/// The longest range one read answers, in days.
const MAX_DAYS: i32 = 400;

/// One session day.
#[derive(Debug, Serialize, JsonSchema)]
pub struct SessionDay {
    /// `yyyy-mm-dd`.
    pub date: String,
    /// The regular session's open, a UTC second.
    pub open_utc: i64,
    /// The regular session's close, a UTC second.
    pub close_utc: i64,
    /// The extended session's open (on CME the Globex day); `null` for an index, an
    /// option and a one-session root.
    pub ext_open_utc: Option<i64>,
    /// The extended session's close; `null` where `ext_open_utc` is.
    pub ext_close_utc: Option<i64>,
    /// A close before the calendar's full day's.
    pub early: bool,
}

/// The session days a class, a futures root or an option series trades on.
#[derive(Debug, Serialize, JsonSchema)]
pub struct Sessions {
    pub calendar: SessionCalendar,
    pub sessions: Vec<SessionDay>,
}

/// `<class>?from=<yyyy-mm-dd>&to=<yyyy-mm-dd>[&root=<ROOT>][&expiry=<yyyy-mm-dd>]`,
/// both inclusive.
pub fn read(rest: &str) -> Reply {
    match sessions(rest) {
        Ok(body) => Reply::of(200, &body),
        Err(why) => bad_ask(why),
    }
}

fn sessions(rest: &str) -> Result<Sessions, String> {
    let (class, query) = rest.split_once('?').unwrap_or((rest, ""));
    let class = InstrumentClass::of_wire(class).ok_or_else(|| format!("no class {class}"))?;
    let param = |key: &str| {
        query
            .split('&')
            .find_map(|pair| pair.strip_prefix(key)?.strip_prefix('='))
    };
    let root = param("root").map(str::to_ascii_uppercase);
    let cal = match &root {
        Some(root) if class != InstrumentClass::Option => Some(SessionCalendar::of_root(root)),
        _ => SessionCalendar::of(class),
    }
    .ok_or_else(|| format!("{} trades continuously", class.wire()))?;
    let day = |key: &str| -> Result<jiff::civil::Date, String> {
        param(key)
            .and_then(|word| word.parse().ok())
            .ok_or_else(|| format!("{key} is yyyy-mm-dd"))
    };
    let (from, to) = (day("from")?, day("to")?);
    let days = (to - from).get_days();
    if !(0..MAX_DAYS).contains(&days) {
        return Err(format!("to is on or after from, {MAX_DAYS} days at most"));
    }
    // An index's or an option's one session, closing by its own lag.
    let lag = match (class, &root) {
        (InstrumentClass::Index, None) => Some(calendar::close_lag(class, "")),
        (InstrumentClass::Option, root) => {
            let expiry = param("expiry")
                .map(str::parse)
                .transpose()
                .map_err(|_: jiff::Error| "expiry is yyyy-mm-dd")?;
            Some(calendar::option_close_lag(
                root.as_deref().unwrap_or_default(),
                expiry,
            ))
        }
        _ => None,
    };
    let sessions: Vec<SessionDay> = calendar::sessions(cal, from, to)
        .into_iter()
        .filter_map(|s| match lag {
            Some(lag) => cal.session_lagging(s.date, lag),
            None => Some(s),
        })
        .map(|s| {
            // Equities' extended session; a future's Globex day; an index, an
            // option and a one-session root none.
            let ext = calendar::hours(cal, s.date).filter(|_| lag.is_none() && !cal.one_session());
            SessionDay {
                date: s.date.to_string(),
                open_utc: s.open.as_second(),
                close_utc: s.close.as_second(),
                ext_open_utc: ext.map(|(from, _)| from.as_second()),
                ext_close_utc: ext.map(|(_, to)| to.as_second()),
                early: s.early,
            }
        })
        .collect();
    Ok(Sessions {
        calendar: cal,
        sessions,
    })
}
