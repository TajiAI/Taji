//! The class-less read `economic`, joining two roles a source declares
//! ([`Role`]): the calendar over a span of at most [`MAX_DAYS`] New York days,
//! every country or those asked, Taji's [`HEADLINE`] US events found among
//! its rows by the calendar source's names; one that refuses passes the ask to
//! the next that lists a calendar. With the values source linked a
//! headline row takes its actual, prior and revision at its release's own
//! vintages, and a headline release it dates on a day the calendar lists none
//! of its events is a date-only row. Neither source's content is stored: a
//! read asks both and shows what it got.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::sync::Arc;

use chrono::{Datelike, Days, NaiveDate, NaiveTime};
use rust_decimal::Decimal;
use taji_brokerage::reference::{economic, knowable, new_york};
use taji_brokerage::{
    Answer, DataProduct, Get, InstrumentClass, Part, ProviderId, ReadError, Rows, Source, Tried,
};

use crate::error::TradingError;
use crate::hub::Hub;
use crate::hub::plugin::{self, Cx, Facts};
use crate::hub::read::{reason, refusal};
use crate::hub::source::{not_linked, not_running, not_served, off_words};
use crate::hub::ties;
use taji_plugin::vendor::VendorError;
use taji_plugin::vendor::releases::{self, Measure, Role, Transform};

/// The widest span one read answers, in New York days.
pub const MAX_DAYS: i64 = 31;

/// How far before a release's date observations are asked: a year-over-year
/// figure reads the period twelve back, and a period trails its release by up
/// to two months (a mid-month CPI's twelve-back is 408 days before it).
const LOOKBACK_DAYS: u64 = 500;

/// The country Taji's headline events are of.
const US: &str = "US";

/// A release's observations at one vintage, oldest first; `None` is a value
/// the vendor states as missing.
type Obs = Vec<(NaiveDate, Option<Decimal>)>;

/// A role's source and its door.
type Releases = (Arc<dyn plugin::Source>, Cx);

/// The calendar source's names of each headline event ([`Role::Calendar`]).
type Names = &'static [(&'static str, &'static [&'static str])];

struct Event {
    key: &'static str,
    /// The event's own name, as an economic calendar words it.
    title: &'static str,
    unit: &'static str,
    decimals: i64,
}

const fn event(key: &'static str, title: &'static str, unit: &'static str, decimals: i64) -> Event {
    Event {
        key,
        title,
        unit,
        decimals,
    }
}

pub(crate) struct Release {
    key: &'static str,
    /// Dated by the calendar alone: the values source's dates of the release
    /// are not the decision's. The row is the decision on the date, read off
    /// the next day's vintage.
    decision: bool,
    events: &'static [Event],
}

/// `event` of `release` as a row's `event` (`cpi.mom`).
fn key(release: &Release, event: &Event) -> String {
    format!("{}.{}", release.key, event.key)
}

/// The sources of `sources` holding a role `pick` takes, each with what it
/// declares: `pin` alone where it declares one, else every one in the build's
/// `economic` order (`Ties.reference`), one it does not name after, by id.
fn holders<T>(
    sources: &[(ProviderId, &'static Facts)],
    pin: Option<ProviderId>,
    pick: impl Fn(Role) -> Option<T>,
) -> Vec<(ProviderId, T)> {
    let mut held: Vec<_> = (sources.iter())
        .filter_map(|(p, facts)| Some((*p, pick(facts.releases?)?)))
        .collect();
    if let Some(at) = held.iter().position(|(p, _)| Some(*p) == pin) {
        return vec![held.swap_remove(at)];
    }
    held.sort_by_key(|(p, _)| {
        let rank =
            (ties::build()).reference(DataProduct::Economic, InstrumentClass::Equity, p.wire());
        (rank.is_none(), rank, p.wire())
    });
    held
}

/// [`holders`] of the `usable` sources, else of all `sources`.
fn holders_among<T>(
    sources: &[(ProviderId, &'static Facts)],
    usable: &[ProviderId],
    pin: Option<ProviderId>,
    pick: impl Fn(Role) -> Option<T> + Copy,
) -> Vec<(ProviderId, T)> {
    let among: Vec<_> = (sources.iter())
        .filter(|(p, _)| usable.contains(p))
        .copied()
        .collect();
    let held = holders(&among, pin, pick);
    if held.is_empty() {
        return holders(sources, pin, pick);
    }
    held
}

/// Every source with its facts.
fn sources() -> Vec<(ProviderId, &'static Facts)> {
    (plugin::seats().into_iter())
        .filter_map(|(p, _)| Some((p, plugin::facts(p)?)))
        .collect()
}

fn values(role: Role) -> Option<releases::Values> {
    match role {
        Role::Values(values) => Some(values),
        Role::Calendar(_) => None,
    }
}

/// The source an unpinned `get/economic` takes release values from.
#[must_use]
pub fn values_source() -> Option<ProviderId> {
    (holders(&sources(), None, values).first()).map(|(p, _)| *p)
}

const PCT: &str = "percent";
const THOUSANDS: &str = "thousands";
const USD_MILLIONS: &str = "usd_millions";
const COUNT: &str = "count";

/// How many ones `unit` holds; `None` for a percent.
fn ones(unit: &str) -> Option<Decimal> {
    match unit {
        THOUSANDS => Some(Decimal::ONE_THOUSAND),
        USD_MILLIONS => Some(Decimal::from(1_000_000)),
        COUNT => Some(Decimal::ONE),
        _ => None,
    }
}

/// Whether a lower print is the better one, by event key; an event not listed
/// has no verdict.
fn lower_is_better(event: &str) -> Option<bool> {
    match event {
        "nfp.unemployment" | "ppi.mom" | "claims.initial" | "claims.continuing"
        | "pce.price_mom" | "pce.core_mom" | "pce.core_yoy" => Some(true),
        e if e.starts_with("cpi.") => Some(true),
        "nfp.payrolls" | "gdp.qoq" | "retail.mom" | "retail.ex_auto_mom" => Some(false),
        _ => None,
    }
}

/// `beat`, `miss` or `inline` of `actual` against `estimate`, null where
/// either is missing or the event has no direction.
fn verdict(event: &str, actual: Option<Decimal>, estimate: Option<Decimal>) -> Option<String> {
    let lower = lower_is_better(event)?;
    let word = match actual?.cmp(&estimate?) {
        std::cmp::Ordering::Equal => "inline",
        o if (o.is_lt()) == lower => "beat",
        _ => "miss",
    };
    Some(word.into())
}

/// The releases in table order, which orders rows that share an instant.
static HEADLINE: &[Release] = &[
    Release {
        key: "nfp",
        decision: false,
        events: &[
            event("payrolls", "Nonfarm Payrolls", THOUSANDS, 0),
            event("unemployment", "Unemployment Rate", PCT, 1),
            event("earnings", "Average Hourly Earnings MoM", PCT, 1),
        ],
    },
    Release {
        key: "cpi",
        decision: false,
        events: &[
            event("mom", "CPI MoM", PCT, 1),
            event("yoy", "CPI YoY", PCT, 1),
            event("core_mom", "Core CPI MoM", PCT, 1),
            event("core_yoy", "Core CPI YoY", PCT, 1),
        ],
    },
    Release {
        key: "ppi",
        decision: false,
        events: &[event("mom", "PPI MoM", PCT, 1)],
    },
    Release {
        key: "jolts",
        decision: false,
        events: &[event("openings", "JOLTs Job Openings", THOUSANDS, 0)],
    },
    Release {
        key: "eci",
        decision: false,
        events: &[event("qoq", "Employment Cost Index QoQ", PCT, 1)],
    },
    Release {
        key: "import_prices",
        decision: false,
        events: &[event("mom", "Import Prices MoM", PCT, 1)],
    },
    Release {
        key: "claims",
        decision: false,
        events: &[
            event("initial", "Initial Jobless Claims", COUNT, 0),
            event("continuing", "Continuing Jobless Claims", COUNT, 0),
        ],
    },
    Release {
        key: "gdp",
        decision: false,
        events: &[event("qoq", "GDP Growth Rate QoQ", PCT, 1)],
    },
    Release {
        key: "pce",
        decision: false,
        events: &[
            event("price_mom", "PCE Price Index MoM", PCT, 1),
            event("core_mom", "Core PCE Price Index MoM", PCT, 1),
            event("core_yoy", "Core PCE Price Index YoY", PCT, 1),
            event("spending_mom", "Personal Spending MoM", PCT, 1),
            event("income_mom", "Personal Income MoM", PCT, 1),
        ],
    },
    Release {
        key: "trade",
        decision: false,
        events: &[event("balance", "Balance of Trade", USD_MILLIONS, 0)],
    },
    Release {
        key: "retail",
        decision: false,
        events: &[
            event("mom", "Retail Sales MoM", PCT, 1),
            event("ex_auto_mom", "Retail Sales Ex Autos MoM", PCT, 1),
        ],
    },
    Release {
        key: "housing_starts",
        decision: false,
        events: &[
            event("starts", "Housing Starts", THOUSANDS, 0),
            event("permits", "Building Permits", THOUSANDS, 0),
        ],
    },
    Release {
        key: "new_home_sales",
        decision: false,
        events: &[event("sales", "New Home Sales", THOUSANDS, 0)],
    },
    Release {
        key: "durable_goods",
        decision: false,
        events: &[event("mom", "Durable Goods Orders MoM", PCT, 1)],
    },
    Release {
        key: "factory_orders",
        decision: false,
        events: &[event("mom", "Factory Orders MoM", PCT, 1)],
    },
    Release {
        key: "construction",
        decision: false,
        events: &[event("mom", "Construction Spending MoM", PCT, 1)],
    },
    Release {
        key: "industrial_production",
        decision: false,
        events: &[
            event("mom", "Industrial Production MoM", PCT, 1),
            event("capacity", "Capacity Utilization", PCT, 1),
        ],
    },
    Release {
        key: "fomc",
        decision: true,
        events: &[event("rate", "Fed Interest Rate Decision", PCT, 2)],
    },
];

/// The release keys, in table order.
#[must_use]
pub fn keys() -> Vec<&'static str> {
    HEADLINE.iter().map(|release| release.key).collect()
}

/// The release indexes `list` (comma-separated keys) names, every one where
/// absent.
///
/// # Errors
/// An unknown key, naming the keys there are.
fn releases(list: Option<&str>) -> Result<Vec<usize>, String> {
    let Some(list) = list else {
        return Ok((0..HEADLINE.len()).collect());
    };
    let mut named = BTreeSet::new();
    for key in list.split(',').map(str::trim) {
        let at = HEADLINE
            .iter()
            .position(|release| release.key == key)
            .ok_or_else(|| format!("releases {key}: one of {}", keys().join(" ")))?;
        named.insert(at);
    }
    Ok(named.into_iter().collect())
}

/// The countries `list` (comma-separated codes, any case) names, upper-cased;
/// none where absent, which is every one.
///
/// # Errors
/// A code that is not two letters.
fn countries(list: Option<&str>) -> Result<Vec<String>, String> {
    let Some(list) = list else {
        return Ok(Vec::new());
    };
    list.split(',')
        .map(str::trim)
        .map(|code| {
            (code.len() == 2 && code.chars().all(|c| c.is_ascii_alphabetic()))
                .then(|| code.to_ascii_uppercase())
                .ok_or_else(|| format!("countries {code}: a two-letter code (US, EU, JP)"))
        })
        .collect()
}

/// [`releases`] and [`countries`], for the wire's early refusal.
///
/// # Errors
/// As they refuse.
pub fn check(releases_list: Option<&str>, countries_list: Option<&str>) -> Result<(), String> {
    releases(releases_list)?;
    countries(countries_list).map(|_| ())
}

/// The New York dates whose midnight lies in `[from, to)`, first and last;
/// `None` where the span holds none.
#[must_use]
pub fn days(from: i64, to: i64) -> Option<(NaiveDate, NaiveDate)> {
    let date = |at: i64| {
        let d = jiff::Timestamp::from_second(at)
            .ok()?
            .in_tz("America/New_York")
            .ok()?
            .date();
        NaiveDate::from_ymd_opt(
            i32::from(d.year()),
            u32::from(d.month().unsigned_abs()),
            u32::from(d.day().unsigned_abs()),
        )
    };
    let mut first = date(from)?;
    if new_york(first, NaiveTime::MIN)? < from {
        first = first.succ_opt()?;
    }
    let last = date(to.checked_sub(1)?)?;
    (first <= last).then_some((first, last))
}

fn new_york_date(at: i64) -> NaiveDate {
    jiff::Timestamp::from_second(at)
        .ok()
        .and_then(|ts| ts.in_tz("America/New_York").ok())
        .and_then(|z| {
            let d = z.date();
            NaiveDate::from_ymd_opt(
                i32::from(d.year()),
                u32::from(d.month().unsigned_abs()),
                u32::from(d.day().unsigned_abs()),
            )
        })
        .unwrap_or(NaiveDate::MIN)
}

fn before(date: NaiveDate) -> NaiveDate {
    date - Days::new(1)
}

fn after(date: NaiveDate) -> NaiveDate {
    date + Days::new(1)
}

/// One `get/economic`, its words read.
pub(crate) struct Ask {
    /// The span's New York dates; `None` where it holds none.
    days: Option<(NaiveDate, NaiveDate)>,
    /// The headline releases asked, indexes into [`HEADLINE`].
    chosen: Vec<usize>,
    /// `releases` named: headline rows alone.
    named: bool,
    /// Every country where empty.
    countries: Vec<String>,
    at: Option<i64>,
    /// The one provider asked: the other is not.
    pin: Option<ProviderId>,
    /// The source listing the calendar, and its names of the headline events.
    calendar: Option<(ProviderId, Names)>,
    /// The sources asked for the calendar in turn after it, where it refuses
    /// or cannot be asked.
    next: VecDeque<(ProviderId, Names)>,
    /// The source serving release values, and its words for them.
    values: Option<(ProviderId, releases::Values)>,
}

impl Ask {
    /// Each half is held by a source of `usable` (linked, on) where one
    /// holds the role, else by the pick among every source, which `answer`
    /// then refuses with its reason.
    ///
    /// # Errors
    /// `bad_ask` for a span or a word it does not take.
    pub(crate) fn of(g: &Get, usable: &[ProviderId]) -> Result<Self, ReadError> {
        let bad = |reason: String| ReadError::BadAsk { reason };
        let word = |key: &str| g.words.get(key).map(String::as_str);
        let from = g
            .from
            .ok_or_else(|| bad("get/economic needs from".into()))?;
        let days = days(from, g.to);
        if let Some((first, last)) = days
            && (last - first).num_days() + 1 > MAX_DAYS
        {
            return Err(bad(format!("get/economic spans at most {MAX_DAYS} days")));
        }
        let sources = sources();
        let mut calendars =
            VecDeque::from(holders_among(
                &sources,
                usable,
                g.provider,
                |role| match role {
                    Role::Calendar(names) => Some(names),
                    Role::Values(_) => None,
                },
            ));
        Ok(Self {
            days,
            chosen: releases(word("releases")).map_err(bad)?,
            named: word("releases").is_some(),
            countries: countries(word("countries")).map_err(bad)?,
            at: g.at,
            pin: g.provider,
            calendar: calendars.pop_front(),
            next: calendars,
            values: (holders_among(&sources, usable, g.provider, values).into_iter()).next(),
        })
    }

    /// Whether the headline events are in scope.
    fn us(&self) -> bool {
        self.countries.is_empty() || self.countries.iter().any(|c| c == US)
    }

    /// The UTC dates the calendar is asked over: a New York day ends on the
    /// next UTC date, and the calendar's last date stops at its midnight, so
    /// one more.
    fn calendar_dates(&self) -> Option<(NaiveDate, NaiveDate)> {
        self.days.map(|(first, last)| (first, after(after(last))))
    }

    /// The calendar's rows for the ask, off its `source`; none asked where the
    /// span holds no day or the ask is headline alone off the US.
    async fn listed(&self, (source, cx): &Releases) -> Result<Vec<releases::Event>, TradingError> {
        let Some((first, last)) = self.calendar_dates() else {
            return Ok(Vec::new());
        };
        if self.named && !self.us() {
            return Ok(Vec::new());
        }
        let countries = if self.named {
            vec![US.to_string()]
        } else {
            self.countries.clone()
        };
        let body = source
            .read(cx, &releases::events_ask(first, last, &countries))
            .await?;
        Ok(releases::events_of(&body)?)
    }

    /// The headline event the calendar's US row `name` is, as (release,
    /// event) indexes.
    fn headline(&self, name: &str) -> Option<(usize, usize)> {
        let name = title(name);
        let (_, names) = self.calendar?;
        let (held, _) = names.iter().find(|(_, names)| names.contains(&name))?;
        HEADLINE.iter().enumerate().find_map(|(r, release)| {
            (release.events.iter())
                .position(|event| key(release, event) == *held)
                .map(|e| (r, e))
        })
    }

    /// The values source's id of headline release `r`.
    fn release_id(&self, r: usize) -> Option<u32> {
        let (_, values) = self.values?;
        (values.releases.iter())
            .find(|(release, _)| *release == HEADLINE[r].key)
            .map(|(_, id)| *id)
    }

    /// The values source's series and transform of event `e` of release `r`.
    fn series(&self, r: usize, e: usize) -> Option<(&'static str, Transform)> {
        let (_, values) = self.values?;
        let held = key(&HEADLINE[r], &HEADLINE[r].events[e]);
        (values.events.iter())
            .find(|(event, ..)| *event == held)
            .map(|(_, series, transform)| (*series, *transform))
    }
}

/// `p` is not running ([`not_running`]), else not linked ([`not_linked`]).
fn unlinked(p: ProviderId, withheld: &[ProviderId], unseated: &[(ProviderId, String)]) -> String {
    if let Some((_, why)) = unseated.iter().find(|(q, _)| *q == p) {
        return match not_running(DataProduct::Economic, None, p, why) {
            ReadError::NotServed { reason, .. } => reason,
            other => format!("{other:?}"),
        };
    }
    match not_linked(p, withheld) {
        ReadError::NotLinked { reason, .. } | ReadError::VaultLocked { reason, .. } => reason,
        other => format!("{other:?}"),
    }
}

/// `g` as `economic` rows: the first linked calendar source's to answer, the
/// values source's on the headline ones where linked; none is asked unlinked,
/// switched off, or other than the pin (`g.provider`).
///
/// # Errors
/// `bad_ask` for a span or a word it does not take, `not_served` with
/// neither half asked, else the calendar's refusal without the values
/// source, or the values source's without the calendar.
pub(crate) async fn answer(hub: &Hub, g: &Get, now: i64) -> Result<Answer, ReadError> {
    let (linked, unseated) = (hub.linked(), hub.unseated());
    let off = hub.off();
    let usable: Vec<_> = linked
        .iter()
        .filter(|p| !off.contains(p))
        .copied()
        .collect();
    let mut ask = Ask::of(g, &usable)?;
    let mut passed = Vec::new();
    let listed = loop {
        let calendar = ask.calendar.map(|(p, _)| p);
        let listed = match (calendar, ask.pin) {
            (_, Some(pin)) if Some(pin) != calendar => {
                Err(format!("not asked: pinned to {}", pin.wire()))
            }
            (None, _) => Err(String::new()),
            (Some(p), _) => match hub.plugin(p).ok().filter(|_| linked.contains(&p)) {
                Some(source) => Ok(ask.listed(&(source.clone(), hub.cx(p))).await),
                None if off.contains(&p) => Err(off_words(p)),
                None => Err(unlinked(p, &hub.withheld(), &unseated)),
            },
        };
        let why = match &listed {
            Ok(Ok(_)) => None,
            Ok(Err(e)) => Some(e.to_string()),
            Err(why) => Some(why.clone()),
        };
        let (Some((provider, why)), Some(next)) = (calendar.zip(why), ask.next.pop_front()) else {
            break listed;
        };
        passed.push(Tried { provider, why });
        ask.calendar = Some(next);
    };
    let values = (ask.values.map(|(p, _)| p))
        .filter(|p| linked.contains(p))
        .filter(|p| ask.pin.is_none_or(|pin| pin == *p))
        .and_then(|p| Some((hub.plugin(p).ok()?.clone(), hub.cx(p))));
    answer_with(values.as_ref(), listed, passed, &ask, now, &unseated).await
}

/// [`answer`] over the calendar's answer (`Err` is why it was not asked), the
/// sources asked before it, and why each did not, in `tried`.
async fn answer_with(
    values: Option<&Releases>,
    listed: Result<Result<Vec<releases::Event>, TradingError>, String>,
    mut tried: Vec<Tried>,
    ask: &Ask,
    now: i64,
    unseated: &[(ProviderId, String)],
) -> Result<Answer, ReadError> {
    let (listed, unasked) = match listed {
        Ok(asked) => (Some(asked), String::new()),
        Err(why) => (None, why),
    };
    let calendar = ask.calendar.map(|(p, _)| p);
    let values_p = ask.values.map(|(p, _)| p);
    // Each source that answered nothing, and why: an empty answer's `tried`.
    tried.extend(
        (calendar.filter(|_| !unasked.is_empty())).map(|provider| Tried {
            provider,
            why: unasked.clone(),
        }),
    );
    let listed = match (listed, calendar) {
        (Some(Err(e)), Some(p)) if values.is_none() || !ask.us() => {
            let mut refused = refusal(
                DataProduct::Economic,
                p,
                Some(InstrumentClass::Equity),
                e,
                &[],
                unseated,
                now,
            );
            if let Some(slot) = refused.tried_mut() {
                slot.extend(tried);
            }
            return Err(refused);
        }
        (Some(Err(e)), p) => {
            log::warn!("economic: the calendar failed ({e}); the values source's dates stand in");
            tried.extend(p.map(|provider| Tried {
                provider,
                why: e.to_string(),
            }));
            None
        }
        (Some(Ok(events)), _) => Some(events),
        (None, _) => None,
    };
    let values_why = match values {
        Some(_) => "serves US releases alone".to_string(),
        None => values_p.map_or_else(String::new, |p| unlinked(p, &[], unseated)),
    };
    let values = values.filter(|_| ask.us());
    if listed.is_none() && values.is_none() {
        let mut skipped: Vec<_> = (tried.into_iter()).map(|t| (t.provider, t.why)).collect();
        skipped.extend(values_p.map(|p| (p, values_why)));
        return Err(not_served(
            DataProduct::Economic,
            Some(InstrumentClass::Equity),
            skipped,
        ));
    }
    let (rows, refused) = rows(values, listed.as_deref(), ask, now).await;
    let refused = match refused {
        Some(mut refused) if listed.is_none() => {
            if let Some(slot) = refused.tried_mut() {
                slot.extend(tried);
            }
            return Err(refused);
        }
        refused => refused,
    };
    tried.extend((refused.as_ref()).zip(values_p).map(|(e, provider)| Tried {
        provider,
        why: reason(e).to_string(),
    }));
    // The rows ride on the first part, ordered; the second names the values
    // source, and its refusal beside the calendar's rows.
    let mut providers = Vec::new();
    providers.extend(calendar.filter(|_| listed.is_some()));
    providers.extend(values_p.filter(|_| values.is_some()));
    let batch = economic::to_batch(&rows).map_err(|e| ReadError::Vendor {
        provider: providers[0],
        reason: e.to_string(),
        tried: Vec::new(),
    })?;
    let part = |provider, rows, count| Part {
        tried: Vec::new(),
        symbol: None,
        class: Some(InstrumentClass::Equity),
        provider: Some(provider),
        source: Source::Vendor,
        fetched_at_utc: Some(now),
        through_utc: None,
        count,
        clamped: false,
        rows: Rows::Batch(rows),
        error: None,
        cost_usd: None,
        segments: Vec::new(),
    };
    let mut parts = vec![Part {
        tried: if rows.is_empty() { tried } else { Vec::new() },
        ..part(providers[0], batch, rows.len())
    }];
    if let Some(&second) = providers.get(1) {
        let empty = economic::to_batch(&[]).map_err(|e| ReadError::Vendor {
            tried: Vec::new(),
            provider: second,
            reason: e.to_string(),
        })?;
        parts.push(Part {
            error: refused,
            ..part(second, empty, 0)
        });
    }
    Ok(Answer {
        product: DataProduct::Economic,
        parts,
        missing: Vec::new(),
    })
}

/// The calendar's name without its trailing `*`.
fn title(name: &str) -> &str {
    name.trim().trim_end_matches('*').trim_end()
}

/// `name` lower-cased, each run of other characters than letters and digits
/// one `_`.
fn slug(name: &str) -> String {
    name.to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .collect::<Vec<_>>()
        .join("_")
}

/// The calendar's period word (`Oct`, `Q3`) as the period's first day, the latest such
/// period starting on or before `on`, a week's (`Oct/10`) as the day it names; `None` for
/// any other word.
fn period_of(word: &str, on: NaiveDate) -> Option<NaiveDate> {
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let (word, day) = match word.split_once('/') {
        Some((month, day)) => (month, day.parse().ok()?),
        None => (word, 1),
    };
    let month = match word {
        "Q1" => 1,
        "Q2" => 4,
        "Q3" => 7,
        "Q4" => 10,
        _ => u32::try_from(MONTHS.iter().position(|m| *m == word)? + 1).ok()?,
    };
    let year = if month <= on.month() {
        on.year()
    } else {
        on.year() - 1
    };
    NaiveDate::from_ymd_opt(year, month, day)
}

fn figure(text: Option<&String>) -> Option<Decimal> {
    text.and_then(|t| t.parse().ok())
}

/// Whether figures of `measure` can be `event`'s: a level is no percent. A
/// source that does not say is taken at its name.
fn measures(event: &Event, measure: Option<Measure>) -> bool {
    measure.is_none_or(|m| (m != Measure::Percent) == ones(event.unit).is_some())
}

/// One headline release on one date: the calendar's instant, or the values
/// source's date alone.
struct Occurrence {
    release: usize,
    date: NaiveDate,
    time_utc: Option<i64>,
    /// The values source's name of the release, on a date it alone gives.
    name: Option<String>,
}

/// A row's order: its instant, then headline rows in table order, then title.
type Order = (i64, usize, usize, String);

/// A row with the headline release it matched, `(release, country)` indexes, by its order.
type Dated = (Order, Option<(usize, usize)>, economic::Row);

/// The ask's rows, and the values source's refusal where it refused: the
/// rows are then the calendar's alone.
async fn rows(
    values: Option<&Releases>,
    listed: Option<&[releases::Event]>,
    ask: &Ask,
    now: i64,
) -> (Vec<economic::Row>, Option<ReadError>) {
    let Some((first, last)) = ask.days else {
        return (Vec::new(), None);
    };
    let (start, end) = (
        new_york(first, NaiveTime::MIN).unwrap_or(i64::MIN),
        new_york(after(last), NaiveTime::MIN).unwrap_or(i64::MAX),
    );
    // What was knowable at `at`; a future one reads as now.
    let cut = ask.at.filter(|at| *at < now);
    let mut rows: Vec<Dated> = Vec::new();
    for e in listed.unwrap_or_default() {
        if e.time < start || e.time >= end {
            continue;
        }
        let matched = (e.country == US)
            .then(|| ask.headline(&e.name))
            .flatten()
            .filter(|(r, i)| measures(&HEADLINE[*r].events[*i], e.measure));
        if ask.named && matched.is_none_or(|(r, _)| !ask.chosen.contains(&r)) {
            continue;
        }
        let date = new_york_date(e.time);
        let hidden = cut.is_some_and(|cut| e.time > cut);
        // In the headline event's own unit, as the values source's are.
        let headline = matched.map(|(r, i)| &HEADLINE[r].events[i]);
        let per = (e.measure.and(headline)).and_then(|event| ones(event.unit));
        let stated = |text: Option<&String>| figure(text).filter(|_| !hidden);
        let value = |text: Option<&String>| {
            let stated = stated(text)?;
            Some(per.map_or(stated, |per| (stated / per).normalize()))
        };
        let unit = |m: Measure| match headline {
            Some(event) => Some(event.unit),
            None => (m != Measure::Level).then(|| m.word()),
        };
        let figures = [&e.actual, &e.estimate, &e.prior, &e.revised_from];
        let places = (figures.into_iter())
            .filter_map(|text| stated(text.as_ref()))
            .map(|figure| i64::from(figure.normalize().scale()))
            .max();
        let (event, title, release, release_id, order) = match matched {
            Some((r, i)) => {
                let release = &HEADLINE[r];
                (
                    key(release, &release.events[i]),
                    release.events[i].title.to_string(),
                    Some(release.key.to_string()),
                    ask.release_id(r).map(i64::from),
                    (e.time, r, i, String::new()),
                )
            }
            None => (
                format!("{}.{}", e.country.to_lowercase(), slug(title(&e.name))),
                title(&e.name).to_string(),
                None,
                None,
                (e.time, HEADLINE.len(), 0, title(&e.name).to_string()),
            ),
        };
        rows.push((
            order,
            matched,
            economic::Row {
                event,
                knowable_utc: e.time,
                release,
                release_id,
                name: Some(e.name.clone()),
                title,
                country: Some(e.country.clone()),
                date: Some(date),
                time_utc: Some(e.time),
                period: e.period.as_deref().and_then(|word| period_of(word, date)),
                actual: value(e.actual.as_ref()),
                estimate: value(e.estimate.as_ref()),
                prior: value(e.prior.as_ref()),
                prior_revised_from: value(e.revised_from.as_ref()),
                headline: Some(matched.is_some()),
                values: ask.calendar.map(|(p, _)| p.wire().into()),
                unit: e.measure.and_then(unit).map(Into::into),
                decimals: (e.measure)
                    .and_then(|_| headline.map_or(places, |event| Some(event.decimals))),
                ..economic::Row::default()
            },
        ));
    }
    let mut refused = None;
    if let Some(values) = values {
        // Its calls all precede its first change to `rows`.
        refused = valued(values, ask, (first, last), now, &mut rows)
            .await
            .err();
    }
    rows.sort_by(|(a, ..), (b, ..)| a.cmp(b));
    for (_, _, row) in &mut rows {
        row.verdict = verdict(&row.event, row.actual, row.estimate);
    }
    (rows.into_iter().map(|(_, _, row)| row).collect(), refused)
}

/// The values source's part of the headline rows: its values on the
/// calendar's, and a date-only row of each event of a release it dates on a
/// day the calendar lists none of its events. A release the calendar dates
/// gains a row of each event the calendar leaves out.
async fn valued(
    (source, cx): &Releases,
    ask: &Ask,
    (first, last): (NaiveDate, NaiveDate),
    now: i64,
    rows: &mut Vec<Dated>,
) -> Result<(), ReadError> {
    let Some((provider, values)) = ask.values else {
        return Ok(());
    };
    let failed = |e: VendorError| {
        refusal(
            DataProduct::Economic,
            provider,
            Some(InstrumentClass::Equity),
            e.into(),
            &[],
            &[],
            now,
        )
    };
    let mut found: Vec<Occurrence> = Vec::new();
    for (_, matched, row) in rows.iter() {
        let (Some((r, _)), Some(date)) = (matched, row.date) else {
            continue;
        };
        if !found.iter().any(|o| o.release == *r && o.date == date) {
            found.push(Occurrence {
                release: *r,
                date,
                time_utc: row.time_utc,
                name: None,
            });
        }
    }
    if ask.chosen.iter().any(|&r| !HEADLINE[r].decision) {
        let dates = source.read(cx, &releases::dates_ask(first, last)).await;
        let dates = dates
            .and_then(|body| releases::dates_of(&body))
            .map_err(failed)?;
        for row in &dates {
            let id = Some(row.release_id);
            let dated = |o: &Occurrence| ask.release_id(o.release) == id && o.date == row.date;
            // An id two releases share (95) does not say which it dates.
            let sharing = (0..HEADLINE.len())
                .filter(|&r| ask.release_id(r) == id)
                .count();
            if sharing > 1 || found.iter().any(dated) {
                continue;
            }
            for &r in &ask.chosen {
                if ask.release_id(r) == id && !HEADLINE[r].decision {
                    found.push(Occurrence {
                        release: r,
                        date: row.date,
                        time_utc: None,
                        name: Some(row.release_name.clone()),
                    });
                }
            }
        }
    }

    // The newest vintage each series reads: the values source's today, or
    // with `at` (a future one reads as now) its New York date. A vintage is
    // stamped by day; an `at` after the release's time reads that day's vintage, so a
    // series released later on that day reads the day before.
    let today = (values.today)(now);
    let now = ask.at.map_or(now, |at| at.min(now));
    let mut late = BTreeSet::new();
    let v_at = ask.at.map(|_| new_york_date(now));
    if let Some(v_at) = v_at {
        for o in &found {
            if o.date == v_at && knowable(o.time_utc, Some(o.date), now) > now {
                let events = 0..HEADLINE[o.release].events.len();
                late.extend(
                    events
                        .filter_map(|e| ask.series(o.release, e))
                        .map(|(s, _)| s),
                );
            }
        }
    }
    let newest_vintage = |series: &str| match v_at {
        Some(v_at) if late.contains(series) => today.min(before(v_at)),
        Some(v_at) => today.min(v_at),
        None => today,
    };

    // Values: per series, one call carrying every vintage its rows need.
    let mut needs: BTreeMap<&str, (BTreeSet<NaiveDate>, NaiveDate)> = BTreeMap::new();
    for o in &found {
        let (release, d) = (&HEADLINE[o.release], o.date);
        for e in 0..release.events.len() {
            let Some((series, _)) = ask.series(o.release, e) else {
                continue;
            };
            let today = newest_vintage(series);
            let vintages = if release.decision {
                let mut v = vec![d.min(today)];
                v.extend((after(d) <= today).then(|| after(d)));
                v
            } else {
                vec![before(d).min(today), d.min(today)]
            };
            let (set, earliest) = needs.entry(series).or_insert((BTreeSet::new(), d));
            set.extend(vintages.iter().copied());
            *earliest = (*earliest).min(d);
        }
    }
    let mut lists: BTreeMap<&str, BTreeMap<NaiveDate, Obs>> = BTreeMap::new();
    for (series, (vintages, earliest)) in needs {
        let asked: Vec<NaiveDate> = vintages.iter().copied().collect();
        let start = earliest - Days::new(LOOKBACK_DAYS);
        let held = source
            .read(cx, &releases::vintages_ask(series, &asked, start))
            .await;
        let held = held
            .and_then(|body| releases::vintages_of(&body))
            .map_err(failed)?;
        let by_vintage = vintages
            .iter()
            .map(|&v| {
                let obs: Obs = held
                    .iter()
                    .filter_map(|(date, at)| at.get(&v).map(|value| (*date, *value)))
                    .collect();
                (v, obs)
            })
            .collect();
        lists.insert(series, by_vintage);
    }

    for o in &found {
        let release = &HEADLINE[o.release];
        let at = knowable(o.time_utc, Some(o.date), now);
        for (e, event) in release.events.iter().enumerate() {
            let Some((series, transform)) = ask.series(o.release, e) else {
                continue;
            };
            let none = BTreeMap::new();
            let obs = lists.get(series).unwrap_or(&none);
            let today = newest_vintage(series);
            let values = if release.decision {
                decision(o.date, today, obs)
            } else {
                period(transform, o.date, today, at <= now, obs)
            };
            let held = rows.iter().position(|(_, matched, row)| {
                *matched == Some((o.release, e)) && row.date == Some(o.date)
            });
            let i = match held {
                Some(i) => i,
                None => {
                    rows.push((
                        (at, o.release, e, String::new()),
                        Some((o.release, e)),
                        economic::Row {
                            event: key(release, event),
                            knowable_utc: at,
                            name: o.name.clone(),
                            title: event.title.into(),
                            country: Some(US.into()),
                            date: Some(o.date),
                            time_utc: o.time_utc,
                            headline: Some(true),
                            ..economic::Row::default()
                        },
                    ));
                    rows.len() - 1
                }
            };
            let row = &mut rows[i].2;
            row.release = Some(release.key.into());
            row.release_id = ask.release_id(o.release).map(i64::from);
            row.period = values.period.or(row.period);
            row.actual = values.actual;
            row.prior = values.prior;
            row.prior_revised_from = values.revised_from;
            row.unit = Some(event.unit.into());
            row.decimals = Some(event.decimals);
            row.series = Some(series.into());
            row.transform = Some(transform.word().into());
            row.values = Some(provider.wire().into());
        }
    }
    Ok(())
}

#[derive(Default)]
struct Values {
    period: Option<NaiveDate>,
    actual: Option<Decimal>,
    prior: Option<Decimal>,
    revised_from: Option<Decimal>,
}

/// The index of the newest observation holding a value, no later than `upto`.
fn newest(obs: &[(NaiveDate, Option<Decimal>)], upto: Option<NaiveDate>) -> Option<usize> {
    obs.iter()
        .rposition(|(date, value)| value.is_some() && upto.is_none_or(|u| *date <= u))
}

fn position(obs: &[(NaiveDate, Option<Decimal>)], date: NaiveDate) -> Option<usize> {
    obs.binary_search_by_key(&date, |(d, _)| *d).ok()
}

/// Observation `i` under `transform`, computed on the levels of one vintage;
/// `None` when any input is.
fn apply(transform: Transform, obs: &[(NaiveDate, Option<Decimal>)], i: usize) -> Option<Decimal> {
    let level = |k: usize| obs.get(k).and_then(|(_, value)| *value);
    let x = level(i)?;
    let change = |base: Decimal| {
        x.checked_div(base)?
            .checked_sub(Decimal::ONE)?
            .checked_mul(Decimal::ONE_HUNDRED)
    };
    match transform {
        Transform::Lin => Some(x),
        Transform::Chg => x.checked_sub(level(i.checked_sub(1)?)?),
        Transform::Pch => change(level(i.checked_sub(1)?)?),
        Transform::Pc1 => change(level(i.checked_sub(12)?)?),
    }
}

/// A period release on `d`: what it published (needs vintages `d - 1` and
/// `d`, each clamped to the values source's `today`) or, where it has not landed, what
/// stood before it. It has landed when its date is no later than `today`,
/// its instant has passed (`known`), and the newest observation at `d` is
/// new or valued otherwise than at `d - 1`.
fn period(
    transform: Transform,
    d: NaiveDate,
    today: NaiveDate,
    known: bool,
    lists: &BTreeMap<NaiveDate, Obs>,
) -> Values {
    let held = |v: NaiveDate| lists.get(&v).map_or(&[][..], Vec::as_slice);
    let (at_d, before_d) = (held(d.min(today)), held(before(d).min(today)));
    let landed = d <= today && known;
    let newest_at_d = newest(at_d, None).filter(|_| landed);
    if let Some(i) = newest_at_d {
        let (p, value) = at_d[i];
        match position(before_d, p) {
            None => {
                let prior = i.checked_sub(1).and_then(|k| apply(transform, at_d, k));
                let was = i
                    .checked_sub(1)
                    .and_then(|k| position(before_d, at_d[k].0))
                    .and_then(|k| apply(transform, before_d, k));
                return Values {
                    period: Some(p),
                    actual: apply(transform, at_d, i),
                    prior,
                    revised_from: was.filter(|was| Some(*was) != prior),
                };
            }
            Some(j) if before_d[j].1 != value => {
                return Values {
                    period: Some(p),
                    actual: apply(transform, at_d, i),
                    prior: apply(transform, before_d, j),
                    revised_from: None,
                };
            }
            Some(_) => {}
        }
    }
    Values {
        prior: newest(before_d, None).and_then(|i| apply(transform, before_d, i)),
        ..Values::default()
    }
}

/// A decision on `d` (needs vintages `d`, and `d + 1` when the values source has it): the
/// level the next day's observation holds, and the one in force through `d`.
fn decision(d: NaiveDate, today: NaiveDate, lists: &BTreeMap<NaiveDate, Obs>) -> Values {
    let next = after(d);
    let actual = lists
        .get(&next)
        .filter(|_| next <= today)
        .and_then(|obs| position(obs, next).and_then(|i| obs[i].1));
    let prior = lists
        .get(&d.min(today))
        .and_then(|obs| newest(obs, Some(d)).and_then(|i| obs[i].1));
    Values {
        actual,
        prior,
        ..Values::default()
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn verdict_is_the_actual_against_the_estimate_by_the_series_direction() {
        let d = |s: &str| Some(s.parse::<Decimal>().unwrap());
        assert_eq!(
            verdict("cpi.yoy", d("2.9"), d("3.1")).as_deref(),
            Some("beat")
        );
        assert_eq!(
            verdict("cpi.mom", d("0.4"), d("0.3")).as_deref(),
            Some("miss")
        );
        assert_eq!(
            verdict("nfp.payrolls", d("120"), d("180")).as_deref(),
            Some("miss")
        );
        assert_eq!(
            verdict("nfp.payrolls", d("200"), d("180")).as_deref(),
            Some("beat")
        );
        assert_eq!(
            verdict("cpi.mom", d("0.3"), d("0.3")).as_deref(),
            Some("inline")
        );
        assert_eq!(verdict("fomc.rate", d("4.5"), d("4.25")), None);
        assert_eq!(verdict("cpi.mom", None, d("0.3")), None);
    }

    use std::collections::HashMap;
    use std::sync::LazyLock;

    use serde_json::json;
    use taji_fred::Client;
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, Request, Respond, ResponseTemplate};

    use super::*;
    use taji_plugin::vendor::releases::Transform::{Chg, Lin, Pc1, Pch};

    use arrow::array::AsArray;

    fn day(s: &str) -> NaiveDate {
        s.parse().unwrap()
    }

    fn dec(s: &str) -> Decimal {
        s.parse().unwrap()
    }

    fn obs(rows: &[(&str, Option<&str>)]) -> Obs {
        rows.iter().map(|(d, v)| (day(d), v.map(dec))).collect()
    }

    type Cells<'a> = &'a [(&'a str, Option<&'a str>)];

    fn at(rows: &[(&str, Cells)]) -> BTreeMap<NaiveDate, Obs> {
        rows.iter().map(|(v, o)| (day(v), obs(o))).collect()
    }

    #[test]
    fn transforms_run_on_levels_and_a_missing_input_is_none() {
        let levels = obs(&[
            ("2025-01-01", Some("100")),
            ("2025-02-01", Some("110")),
            ("2025-03-01", None),
            ("2025-04-01", Some("121")),
        ]);
        assert_eq!(apply(Lin, &levels, 3), Some(dec("121")));
        assert_eq!(apply(Chg, &levels, 1), Some(dec("10")));
        assert_eq!(apply(Pch, &levels, 1), Some(dec("10")));
        assert_eq!(apply(Pch, &levels, 0), None);
        assert_eq!(apply(Pch, &levels, 3), None, "the month before is missing");
        assert_eq!(apply(Chg, &levels, 2), None);
        assert_eq!(apply(Pc1, &levels, 3), None, "no year back");
        let year: Obs = (0..13)
            .map(|i| {
                let date = day("2025-01-01") + chrono::Months::new(i);
                (date, Some(Decimal::from(100 + i)))
            })
            .collect();
        assert_eq!(apply(Pc1, &year, 12), Some(dec("12")));
        let zero = obs(&[("2025-01-01", Some("0")), ("2025-02-01", Some("1"))]);
        assert_eq!(apply(Pch, &zero, 1), None, "no division by zero");
    }

    const D: &str = "2026-10-14";

    #[test]
    fn a_new_period_carries_its_revised_prior() {
        // The month before moves 100 -> 110 -> 112 as the release lands.
        let lists = at(&[
            (
                "2026-10-13",
                &[("2026-07-01", Some("100")), ("2026-08-01", Some("110"))],
            ),
            (
                D,
                &[
                    ("2026-07-01", Some("100")),
                    ("2026-08-01", Some("112")),
                    ("2026-09-01", Some("123.2")),
                ],
            ),
        ]);
        let v = period(Pch, day(D), day("2026-10-26"), true, &lists);
        assert_eq!(v.period, Some(day("2026-09-01")));
        assert_eq!(v.actual, Some(dec("10")));
        assert_eq!(v.prior, Some(dec("12")));
        assert_eq!(v.revised_from, Some(dec("10")));

        // The prior unrevised states no revision.
        let same = at(&[
            ("2026-10-13", &[("2026-08-01", Some("110"))]),
            (
                D,
                &[("2026-08-01", Some("110")), ("2026-09-01", Some("121"))],
            ),
        ]);
        let v = period(Lin, day(D), day("2026-10-26"), true, &same);
        assert_eq!(
            (v.actual, v.prior, v.revised_from),
            (Some(dec("121")), Some(dec("110")), None)
        );
    }

    #[test]
    fn a_revised_period_reads_its_own_earlier_vintage_as_prior() {
        let lists = at(&[
            ("2026-09-29", &[("2026-04-01", Some("1.5"))]),
            ("2026-09-30", &[("2026-04-01", Some("2.2"))]),
        ]);
        let v = period(Lin, day("2026-09-30"), day("2026-10-26"), true, &lists);
        assert_eq!(v.period, Some(day("2026-04-01")));
        assert_eq!((v.actual, v.prior), (Some(dec("2.2")), Some(dec("1.5"))));
        assert_eq!(v.revised_from, None);
    }

    #[test]
    fn a_period_not_landed_states_only_what_stood() {
        let held = |d: &str| {
            at(&[
                ("2026-10-26", &[("2026-04-01", Some("2.2"))]),
                (d, &[("2026-04-01", Some("2.2"))]),
            ])
        };
        // Dated after FRED's today: vintages clamp to it.
        let future = at(&[("2026-10-26", &[("2026-04-01", Some("2.2"))])]);
        let v = period(Lin, day("2026-10-29"), day("2026-10-26"), false, &future);
        assert_eq!(
            (v.period, v.actual, v.prior),
            (None, None, Some(dec("2.2")))
        );

        // Its instant has not passed, though FRED already holds the value.
        let lists = at(&[
            ("2026-10-13", &[("2026-08-01", Some("110"))]),
            (
                D,
                &[("2026-08-01", Some("110")), ("2026-09-01", Some("121"))],
            ),
        ]);
        let v = period(Lin, day(D), day("2026-10-26"), false, &lists);
        assert_eq!(
            (v.period, v.actual, v.prior),
            (None, None, Some(dec("110")))
        );

        // FRED has not taken the release in: the newest observation is unchanged.
        let v = period(Lin, day(D), day("2026-10-26"), true, &held("2026-10-13"));
        assert_eq!(
            (v.period, v.actual, v.prior),
            (None, None, Some(dec("2.2")))
        );
    }

    #[test]
    fn a_decision_reads_the_next_days_level_against_the_one_in_force() {
        let lists = at(&[
            (
                "2026-09-16",
                &[("2026-09-15", Some("3.75")), ("2026-09-16", Some("3.75"))],
            ),
            (
                "2026-09-17",
                &[("2026-09-16", Some("3.75")), ("2026-09-17", Some("4"))],
            ),
        ]);
        let v = decision(day("2026-09-16"), day("2026-10-26"), &lists);
        assert_eq!((v.actual, v.prior), (Some(dec("4")), Some(dec("3.75"))));
        // FRED's today is the meeting day: the next day's vintage does not exist.
        let v = decision(day("2026-09-16"), day("2026-09-16"), &lists);
        assert_eq!((v.actual, v.prior), (None, Some(dec("3.75"))));
    }

    /// FRED over `series -> [(observation, {vintage: value})]`, answering
    /// like FRED: a vintage past `today` is a 500, a vintage that does not
    /// hold an observation has no column.
    type Observed = (&'static str, Vec<(&'static str, &'static str)>);

    struct Fred {
        today: &'static str,
        series: HashMap<&'static str, Vec<Observed>>,
    }

    impl Respond for Fred {
        fn respond(&self, request: &Request) -> ResponseTemplate {
            let query: HashMap<String, String> = request.url.query_pairs().into_owned().collect();
            let id = query["series_id"].as_str();
            let asked: Vec<&str> = query["vintage_dates"].split(',').collect();
            if asked.iter().any(|v| *v > self.today) {
                return ResponseTemplate::new(500)
                    .set_body_json(json!({"error_message": "vintage outside the range"}));
            }
            let start = query["observation_start"].as_str();
            let rows: Vec<serde_json::Value> = self.series[id]
                .iter()
                .filter(|(date, _)| *date >= start)
                .filter_map(|(date, vintages)| {
                    let mut row = json!({"date": date});
                    let mut held = false;
                    for (vintage, value) in vintages {
                        if asked.contains(vintage) {
                            row[format!("{id}_{}", vintage.replace('-', ""))] = json!(value);
                            held = true;
                        }
                    }
                    held.then_some(row)
                })
                .collect();
            ResponseTemplate::new(200).set_body_json(json!({"observations": rows}))
        }
    }

    struct Stage {
        _server: MockServer,
        _hub: Arc<Hub>,
        client: Client,
        fred: Releases,
    }

    /// FRED answers the CPI's two vintages and claims', and dates `fred_dates`.
    async fn stage(fred_dates: serde_json::Value) -> Stage {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/fred/series/observations"))
            .respond_with(Fred {
                today: "2026-10-26",
                series: HashMap::from([
                    (
                        "CPIAUCSL",
                        vec![
                            (
                                "2026-07-01",
                                vec![("2026-10-13", "100"), ("2026-10-14", "100")],
                            ),
                            (
                                "2026-08-01",
                                vec![("2026-10-13", "100"), ("2026-10-14", "100")],
                            ),
                            ("2026-09-01", vec![("2026-10-14", "101")]),
                        ],
                    ),
                    (
                        "CPIAUCNS",
                        (0..14)
                            .map(|i| {
                                let month = day("2025-08-01") + chrono::Months::new(i);
                                let date: &'static str =
                                    Box::leak(month.to_string().into_boxed_str());
                                let level = if i == 13 { "106" } else { "100" };
                                let vintages = if i == 13 {
                                    vec![("2026-10-14", level)]
                                } else {
                                    vec![("2026-10-13", level), ("2026-10-14", level)]
                                };
                                (date, vintages)
                            })
                            .collect(),
                    ),
                    ("CPILFESL", vec![("2026-09-01", vec![("2026-10-14", "1")])]),
                    ("CPILFENS", vec![("2026-09-01", vec![("2026-10-14", "1")])]),
                    (
                        "ICSA",
                        vec![
                            (
                                "2026-10-03",
                                vec![("2026-10-14", "200000"), ("2026-10-15", "200000")],
                            ),
                            ("2026-10-10", vec![("2026-10-15", "220000")]),
                            ("2026-10-17", vec![("2026-10-26", "210000")]),
                        ],
                    ),
                    (
                        "CCSA",
                        vec![("2026-10-17", vec![("2026-10-26", "1900000")])],
                    ),
                ]),
            })
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/fred/releases/dates"))
            .respond_with(ResponseTemplate::new(200).set_body_json(fred_dates))
            .mount(&server)
            .await;
        let client = fred_at(&server.uri());
        let (hub, fred) = releases(client.clone());
        Stage {
            _server: server,
            _hub: hub,
            client,
            fred,
        }
    }

    /// A hub on this runtime with FRED alone registered, seated on `client`,
    /// and FRED's handle on it. The hub owns the gate, so hold it while the
    /// handle reads.
    fn releases(client: Client) -> (Arc<Hub>, Releases) {
        let hub = Hub::sourced(
            Vec::new(),
            vec![Arc::new(taji_fred::source::Fred::over(client))],
            tokio::runtime::Handle::current(),
            crate::hub::store::Store::temp(),
        );
        hub.reseat(taji_fred::provider());
        let source = hub.plugin(taji_fred::provider()).unwrap().clone();
        let cx = hub.cx(taji_fred::provider());
        (hub, (source, cx))
    }

    /// A FRED client on a login of its own, so its own budget: wiremock hands
    /// a dropped server's address to the next test, so a budget off the
    /// address alone would share what a 429 held.
    fn fred_at(base: &str) -> Client {
        let login = crate::hub::tests::fred_login("0123456789abcdef0123456789abcdef");
        Client::new(login, &format!("{base}/fred"))
    }

    fn get(from: &str, to: &str, words: &[(&str, &str)]) -> Get {
        let instant = |d: &str| new_york(day(d), NaiveTime::MIN).unwrap();
        let mut g = Get::new(DataProduct::Economic, Vec::new(), instant(to));
        g.from = Some(instant(from));
        for (key, value) in words {
            g.words.insert((*key).into(), (*value).into());
        }
        g
    }

    /// The usable sources of a kernel with no FMP key.
    static KEYLESS: LazyLock<[ProviderId; 2]> =
        LazyLock::new(|| [taji_yahoo::provider(), taji_fred::provider()]);

    fn ask(from: &str, to: &str, words: &[(&str, &str)]) -> Ask {
        Ask::of(&get(from, to, words), &*KEYLESS).unwrap()
    }

    fn dates(rows: &[(u32, &str)]) -> serde_json::Value {
        let rows: Vec<_> = rows
            .iter()
            .map(|(id, date)| json!({"release_id": id, "release_name": "r", "date": date}))
            .collect();
        json!({"count": rows.len(), "release_dates": rows})
    }

    fn yahoo(name: &str, country: &str, time: i64, period: &str) -> releases::Event {
        releases::Event {
            name: name.into(),
            country: country.into(),
            time,
            period: Some(period.into()),
            prior: Some("0.4".into()),
            ..releases::Event::default()
        }
    }

    /// 2026-10-26 12:00Z, a Monday.
    const NOW: i64 = 1_793_016_000;
    /// 2026-10-14 08:30 ET, 12:30Z: the CPI.
    const CPI_AT: i64 = 1_791_981_000;
    /// 08:30 ET the day after: claims.
    const CLAIMS_AT: i64 = CPI_AT + 86_400;

    fn cpi() -> releases::Event {
        releases::Event {
            actual: Some("0.6".into()),
            estimate: Some("0.5".into()),
            ..yahoo("CPI MM, SA", "US", CPI_AT, "Sep")
        }
    }

    async fn rows_of(
        fred: Option<&Releases>,
        events: &[releases::Event],
        ask: &Ask,
    ) -> Vec<economic::Row> {
        let (rows, refused) = rows(fred, Some(events), ask, NOW).await;
        assert!(refused.is_none(), "{refused:?}");
        rows
    }

    /// A calendar's figures are the headline event's own unit whatever scale it
    /// states them in, so its estimate and FRED's actual compare: claims of
    /// 220,000 on an estimate of 230 thousand are a beat.
    #[tokio::test]
    async fn an_estimate_is_judged_in_the_values_sources_unit() {
        let s = stage(dates(&[])).await;
        let claims = releases::Event {
            estimate: Some("230".into()),
            ..yahoo("Initial Jobless Clm *", "US", CLAIMS_AT, "Oct/10")
        }
        .counted(Decimal::ONE_THOUSAND);
        let a = ask("2026-10-12", "2026-10-19", &[("releases", "claims")]);
        let rows = rows_of(Some(&s.fred), &[claims], &a).await;
        let row = (rows.iter())
            .find(|row| row.event == "claims.initial")
            .unwrap();
        assert_eq!(
            (row.actual, row.estimate),
            (Some(dec("220000")), Some(dec("230000")))
        );
        assert_eq!(row.verdict.as_deref(), Some("beat"));
    }

    #[tokio::test]
    async fn a_calendar_figure_is_in_its_headline_events_unit_or_names_its_own() {
        let stated = |name: &str, actual: &str, measure| releases::Event {
            actual: Some(actual.into()),
            prior: None,
            measure: Some(measure),
            ..yahoo(name, "US", CPI_AT, "Sep")
        };
        let events = [
            stated("Non-Farm Payrolls", "275000", Measure::Count),
            stated("International Trade $", "-68900000000", Measure::Count),
            stated("CPI MM, SA", "0.4", Measure::Percent),
            // A level event's change under its name is another figure.
            stated("Housing Starts Number", "1.9", Measure::Percent),
            stated("Wholesale Sales", "8863000", Measure::Count),
            cpi(),
        ];
        let rows = rows_of(None, &events, &ask("2026-10-12", "2026-10-19", &[])).await;
        let of = |event: &str| {
            let row = (rows.iter()).find(|row| row.event == event).unwrap();
            let actual = row.actual.map(|v| v.to_string());
            (
                actual.unwrap(),
                row.unit.as_deref(),
                row.decimals,
                row.headline,
            )
        };
        let headline = Some(true);
        assert_eq!(
            of("nfp.payrolls"),
            ("275".into(), Some("thousands"), Some(0), headline)
        );
        assert_eq!(
            of("trade.balance"),
            ("-68900".into(), Some("usd_millions"), Some(0), headline)
        );
        assert_eq!(
            of("cpi.mom"),
            ("0.4".into(), Some("percent"), Some(1), headline)
        );
        let plain = Some(false);
        assert_eq!(
            of("us.housing_starts_number"),
            ("1.9".into(), Some("percent"), Some(1), plain)
        );
        assert_eq!(
            of("us.wholesale_sales"),
            ("8863000".into(), Some("count"), Some(0), plain)
        );
        let unsaid: Vec<_> = (rows.iter()).filter(|row| row.unit.is_none()).collect();
        assert_eq!(unsaid.len(), 1, "a source that states no unit");
        assert_eq!(unsaid[0].actual, Some(dec("0.6")));
    }

    /// A level whose source does not say what it is of (FMP's UK trade balance in
    /// `B`) is served in ones with no unit; as a headline event's it is in that
    /// event's own.
    #[tokio::test]
    async fn a_level_of_no_stated_kind_has_a_headline_events_unit_or_none() {
        let stated = |name: &str, country: &str, [prior, actual]: [&str; 2]| releases::Event {
            actual: Some(actual.into()),
            prior: Some(prior.into()),
            measure: Some(Measure::Level),
            ..yahoo(name, country, CPI_AT, "Sep")
        };
        let events = [
            stated("Balance of Trade", "GB", ["-61200000000", "-60000000000"]),
            stated(
                "International Trade $",
                "US",
                ["-59100000000", "-68900000000"],
            ),
        ];
        let rows = rows_of(None, &events, &ask("2026-10-12", "2026-10-19", &[])).await;
        let of = |event: &str| {
            let row = (rows.iter()).find(|row| row.event == event).unwrap();
            let text = |v: Option<Decimal>| v.unwrap().to_string();
            (
                text(row.prior),
                text(row.actual),
                row.unit.as_deref(),
                row.decimals,
            )
        };
        assert_eq!(
            of("gb.balance_of_trade"),
            ("-61200000000".into(), "-60000000000".into(), None, Some(0))
        );
        assert_eq!(
            of("trade.balance"),
            (
                "-59100".into(),
                "-68900".into(),
                Some("usd_millions"),
                Some(0)
            )
        );
    }

    #[tokio::test]
    async fn keyless_every_yahoo_row_and_the_headline_ones_by_name() {
        let events = [
            cpi(),
            releases::Event {
                actual: Some("0".into()),
                ..yahoo("Chicago PMI*", "US", CPI_AT + 3600, "Oct")
            },
            yahoo("RBA Cash Rate", "AU", CPI_AT - 3600, "Q3"),
            yahoo(
                "FOMC Decision Fed Funds Tgt Rate",
                "US",
                CPI_AT + 7200,
                "N/A",
            ),
            // Outside the span: dropped.
            yahoo("CPI MM, SA", "US", NOW + 30 * 86_400, "Oct"),
        ];
        let a = ask("2026-10-12", "2026-10-19", &[]);
        let answer = answer_with(None, Ok(Ok(events.to_vec())), Vec::new(), &a, NOW, &[])
            .await
            .unwrap();
        assert_eq!(answer.parts.len(), 1);
        assert_eq!(answer.parts[0].provider, Some(taji_yahoo::provider()));
        let rows = rows_of(None, &events, &a).await;
        let keys: Vec<&str> = rows.iter().map(|r| r.event.as_str()).collect();
        assert_eq!(
            keys,
            ["au.rba_cash_rate", "cpi.mom", "us.chicago_pmi", "fomc.rate"]
        );
        let mom = &rows[1];
        assert_eq!(mom.title, "CPI MoM");
        assert_eq!(mom.name.as_deref(), Some("CPI MM, SA"));
        assert_eq!(
            (mom.release.as_deref(), mom.release_id),
            (Some("cpi"), Some(10))
        );
        assert_eq!(mom.country.as_deref(), Some("US"));
        assert_eq!((mom.time_utc, mom.knowable_utc), (Some(CPI_AT), CPI_AT));
        assert_eq!(mom.date, Some(day("2026-10-14")));
        assert_eq!(mom.period, Some(day("2026-09-01")));
        assert_eq!(
            (mom.actual, mom.estimate, mom.prior),
            (Some(dec("0.6")), Some(dec("0.5")), Some(dec("0.4")))
        );
        assert_eq!(mom.values.as_deref(), Some("yahoo"));
        assert_eq!((mom.headline, mom.unit.as_ref()), (Some(true), None));
        let pmi = &rows[2];
        assert_eq!(
            (pmi.title.as_str(), pmi.headline),
            ("Chicago PMI", Some(false))
        );
        assert_eq!(pmi.actual, Some(dec("0")), "a stated 0 stays 0");
        assert_eq!(rows[0].period, Some(day("2026-07-01")));
        assert_eq!(rows[3].period, None, "N/A");
    }

    #[test]
    fn a_period_word_is_the_latest_such_period_not_after_the_event() {
        let on = day("2026-01-05");
        assert_eq!(period_of("Dec", on), Some(day("2025-12-01")));
        assert_eq!(period_of("Jan", on), Some(day("2026-01-01")));
        assert_eq!(period_of("Q4", on), Some(day("2025-10-01")));
        assert_eq!(period_of("Wk 42", on), None);
        assert_eq!(slug("Build Permits: Change MM"), "build_permits_change_mm");
        assert_eq!(title("Retail Sales YY *"), "Retail Sales YY");
    }

    #[tokio::test]
    async fn fred_linked_a_headline_row_takes_freds_values_and_yahoos_estimate() {
        // FRED also dates the CPI on Yahoo's day: no second row.
        let s = stage(dates(&[(10, "2026-10-14")])).await;
        let a = ask("2026-10-12", "2026-10-19", &[("releases", "cpi")]);
        let events = [cpi(), yahoo("Chicago PMI", "US", CPI_AT, "Oct")];
        let answer = answer_with(
            Some(&s.fred),
            Ok(Ok(events.to_vec())),
            Vec::new(),
            &a,
            NOW,
            &[],
        )
        .await
        .unwrap();
        let providers: Vec<_> = answer.parts.iter().map(|p| p.provider).collect();
        assert_eq!(
            providers,
            [Some(taji_yahoo::provider()), Some(taji_fred::provider())]
        );
        let rows = rows_of(Some(&s.fred), &events, &a).await;
        let order: Vec<&str> = rows.iter().map(|r| r.event.as_str()).collect();
        assert_eq!(
            order,
            ["cpi.mom", "cpi.yoy", "cpi.core_mom", "cpi.core_yoy"]
        );
        let mom = &rows[0];
        assert_eq!(mom.values.as_deref(), Some("fred"));
        assert_eq!((mom.actual, mom.prior), (Some(dec("1")), Some(dec("0"))));
        assert_eq!(mom.estimate, Some(dec("0.5")), "Yahoo's");
        assert_eq!(mom.period, Some(day("2026-09-01")));
        assert_eq!(mom.unit.as_deref(), Some("percent"));
        assert_eq!(mom.name.as_deref(), Some("CPI MM, SA"));
        // The events Yahoo left out, at Yahoo's instant.
        let yoy = &rows[1];
        assert_eq!((yoy.time_utc, yoy.name.as_ref()), (Some(CPI_AT), None));
        assert_eq!(yoy.transform.as_deref(), Some("pc1"));
        assert_eq!(yoy.series.as_deref(), Some("CPIAUCNS"));
        assert_eq!(
            yoy.actual,
            Some(dec("6")),
            "106 over the level a year before"
        );
    }

    #[tokio::test]
    async fn fred_dates_a_headline_release_yahoo_does_not_list_date_only() {
        let s = stage(dates(&[
            (10, "2026-11-10"),
            (180, "2026-11-12"),
            (101, "2026-11-11"),
        ]))
        .await;
        let a = ask(
            "2026-11-09",
            "2026-11-13",
            &[("releases", "cpi,claims,fomc")],
        );
        let rows = rows_of(Some(&s.fred), &[], &a).await;
        let events: Vec<_> = rows
            .iter()
            .map(|r| (r.event.as_str(), r.date.unwrap().to_string(), r.time_utc))
            .collect();
        assert!(
            events.contains(&("cpi.mom", "2026-11-10".into(), None)),
            "{events:?}"
        );
        assert!(events.contains(&("claims.initial", "2026-11-12".into(), None)));
        assert!(
            rows.iter().all(|r| r.release.as_deref() != Some("fomc")),
            "FRED's dates are not the decision's"
        );
        assert!(rows.iter().all(|r| r.values.as_deref() == Some("fred")
            && r.name.as_deref() == Some("r")
            && r.country.as_deref() == Some("US")));
        // Dated after FRED's today: not landed, so no actual.
        assert!(
            rows.iter()
                .all(|r| r.actual.is_none() && r.period.is_none())
        );
        // A date-only row is knowable when its day ends.
        let mom = rows.iter().find(|r| r.event == "cpi.mom").unwrap();
        assert_eq!(
            mom.knowable_utc,
            new_york(day("2026-11-11"), NaiveTime::MIN).unwrap()
        );
    }

    #[tokio::test]
    async fn at_reads_what_was_knowable_then() {
        let s = stage(dates(&[])).await;
        let cpi_at = |at: i64| {
            let mut g = get("2026-10-12", "2026-10-19", &[("releases", "cpi")]);
            g.at = Some(at);
            Ask::of(&g, &*KEYLESS).unwrap()
        };
        let events = [cpi()];
        // 08:00 ET, before the 08:30 release; then 09:00 ET, after it.
        let before = rows_of(Some(&s.fred), &events, &cpi_at(1_791_979_200)).await;
        assert_eq!(before[0].event, "cpi.mom");
        assert_eq!(
            (before[0].actual, before[0].estimate, before[0].prior),
            (None, None, Some(dec("0")))
        );
        assert_eq!(before[0].time_utc, Some(CPI_AT), "the schedule is not cut");
        let after = rows_of(Some(&s.fred), &events, &cpi_at(1_791_982_800)).await;
        assert_eq!(after[0].actual, Some(dec("1")));

        // Keyless: Yahoo's figures after `at` are null.
        let keyless = rows_of(None, &events, &cpi_at(1_791_979_200)).await;
        assert_eq!(
            (keyless[0].actual, keyless[0].estimate, keyless[0].prior),
            (None, None, None)
        );
        let keyless = rows_of(None, &events, &cpi_at(1_791_982_800)).await;
        assert_eq!(keyless[0].actual, Some(dec("0.6")));

        // Nor does a row's `decimals` tell how a figure not out yet is written.
        let mut g = get("2026-10-12", "2026-10-19", &[]);
        g.at = Some(1_791_979_200);
        let hidden = [releases::Event {
            actual: Some("1.234".into()),
            measure: Some(Measure::Percent),
            ..yahoo("Widget Index", "US", CPI_AT, "Sep")
        }];
        let rows = rows_of(None, &hidden, &Ask::of(&g, &*KEYLESS).unwrap()).await;
        assert_eq!((rows[0].actual, rows[0].decimals), (None, None));

        // An `at` in the future reads as now.
        let ahead = rows_of(Some(&s.fred), &events, &cpi_at(NOW + 86_400)).await;
        let now = rows_of(Some(&s.fred), &events, &cpi_at(NOW)).await;
        assert_eq!(ahead, now);
    }

    #[tokio::test]
    async fn a_series_released_later_on_the_at_day_reads_the_day_before() {
        // Claims dated 10-15 are knowable when the day ends; at 11:00 ET the
        // 10-15 vintage already holds them, so the 10-22 row's prior reads 10-14.
        let s = stage(dates(&[(180, "2026-10-15"), (180, "2026-10-22")])).await;
        let mut g = get("2026-10-12", "2026-10-23", &[("releases", "claims")]);
        g.at = Some(1_792_076_400);
        let rows = rows_of(Some(&s.fred), &[], &Ask::of(&g, &*KEYLESS).unwrap()).await;
        let initial: Vec<_> = rows
            .iter()
            .filter(|r| r.event == "claims.initial")
            .map(|r| (r.date.unwrap().to_string(), r.actual, r.prior))
            .collect();
        assert_eq!(
            initial,
            [
                ("2026-10-15".into(), None, Some(dec("200000"))),
                ("2026-10-22".into(), None, Some(dec("200000"))),
            ]
        );
    }

    #[tokio::test]
    async fn rows_are_ordered_by_knowable_then_table_order() {
        let s = stage(dates(&[(180, "2026-10-14")])).await;
        let a = ask("2026-10-14", "2026-10-15", &[("releases", "claims,cpi")]);
        let rows = rows_of(Some(&s.fred), &[cpi()], &a).await;
        let order: Vec<&str> = rows.iter().map(|r| r.event.as_str()).collect();
        assert_eq!(
            order,
            [
                "cpi.mom",
                "cpi.yoy",
                "cpi.core_mom",
                "cpi.core_yoy",
                "claims.initial",
                "claims.continuing"
            ]
        );
    }

    #[tokio::test]
    async fn releases_keep_the_headline_rows_and_countries_filter_yahoos() {
        let events = [cpi(), yahoo("Chicago PMI", "US", CPI_AT, "Oct")];
        let named = ask("2026-10-12", "2026-10-19", &[("releases", "cpi")]);
        let rows = rows_of(None, &events, &named).await;
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].event, "cpi.mom");
        let japan = ask("2026-10-12", "2026-10-19", &[("countries", "jp")]);
        assert_eq!(japan.countries, ["JP"]);
        assert!(!japan.us());
        // FRED is not asked off the US: no FRED part, no FRED row.
        let s = stage(dates(&[(10, "2026-10-14")])).await;
        let answer = answer_with(
            Some(&s.fred),
            Ok(Ok(Vec::new())),
            Vec::new(),
            &japan,
            NOW,
            &[],
        )
        .await
        .unwrap();
        assert_eq!(answer.parts.len(), 1);
        assert_eq!(answer.parts[0].count, 0);
    }

    #[tokio::test]
    async fn yahoo_off_or_failing_leaves_freds_dates_else_no_source() {
        let s = stage(dates(&[(10, "2026-10-14")])).await;
        let a = ask("2026-10-12", "2026-10-19", &[("releases", "cpi")]);
        let off = answer_with(
            None,
            Err(off_words(taji_yahoo::provider())),
            Vec::new(),
            &a,
            NOW,
            &[],
        )
        .await
        .unwrap_err();
        assert!(
            matches!(&off, ReadError::NotServed { reason, .. } if reason.contains("yahoo: data is off") && reason.contains("fred: is not linked")),
            "{off:?}"
        );
        let failing = || Ok(Err(TradingError::Vendor("no answer".into())));
        let refused = answer_with(None, failing(), Vec::new(), &a, NOW, &[])
            .await
            .unwrap_err();
        assert!(
            matches!(
                refused,
                ReadError::Vendor { provider, .. } if provider == taji_yahoo::provider()
            ),
            "{refused:?}"
        );
        let fred = answer_with(Some(&s.fred), failing(), Vec::new(), &a, NOW, &[])
            .await
            .unwrap();
        assert_eq!(fred.parts.len(), 1);
        assert_eq!(fred.parts[0].provider, Some(taji_fred::provider()));
        assert_eq!(fred.parts[0].count, 4, "the CPI's four events, date-only");
    }

    /// The calendar failing and the values source dating nothing in the span:
    /// the empty answer names the calendar and why.
    #[tokio::test]
    async fn an_empty_economic_answer_names_the_failed_calendar() {
        let s = stage(dates(&[])).await;
        let a = ask("2026-10-12", "2026-10-19", &[("releases", "cpi")]);
        let failing = Ok(Err(TradingError::Vendor("no answer".into())));
        let answer = answer_with(Some(&s.fred), failing, Vec::new(), &a, NOW, &[])
            .await
            .unwrap();
        assert_eq!(answer.parts[0].count, 0);
        assert_eq!(
            answer.parts[0].tried,
            [Tried {
                provider: taji_yahoo::provider(),
                why: "no answer".into(),
            }]
        );
    }

    #[tokio::test]
    async fn a_span_over_31_days_an_unknown_release_and_a_bad_country_are_refused() {
        let refused = |g: Get| matches!(Ask::of(&g, &[]), Err(ReadError::BadAsk { .. }));
        assert!(refused(get("2026-10-01", "2026-11-02", &[])));
        assert!(!refused(get("2026-10-01", "2026-10-31", &[])));
        assert!(refused(get(
            "2026-10-01",
            "2026-10-31",
            &[("releases", "all")]
        )));
        assert!(refused(get(
            "2026-10-01",
            "2026-10-31",
            &[("countries", "USA")]
        )));
        let err = check(Some("cpi,gdpp"), None).unwrap_err();
        assert!(err.contains("gdpp") && err.contains("nfp"), "{err}");
        assert!(check(None, Some("us,eu")).is_ok());
    }

    #[tokio::test]
    async fn a_fred_rate_limit_leaves_yahoos_rows_and_holds_the_next_for_a_minute() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/fred/series/observations"))
            .respond_with(ResponseTemplate::new(429))
            .expect(1)
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/fred/releases/dates"))
            .respond_with(ResponseTemplate::new(200).set_body_json(dates(&[])))
            .mount(&server)
            .await;
        let (_hub, fred) = releases(fred_at(&server.uri()));
        let a = ask("2026-10-12", "2026-10-19", &[("releases", "cpi")]);
        for _ in 0..2 {
            let answer = answer_with(Some(&fred), Ok(Ok(vec![cpi()])), Vec::new(), &a, NOW, &[])
                .await
                .unwrap();
            let batch = answer.parts[0].rows.batch().unwrap();
            let column = |name| batch.column_by_name(name).unwrap().as_string::<i32>();
            let (events, values) = (column("event"), column("values"));
            assert!(
                (0..batch.num_rows())
                    .any(|i| events.value(i) == "cpi.mom" && values.value(i) == "yahoo"),
                "{batch:?}"
            );
            assert_eq!(answer.parts[1].provider, Some(taji_fred::provider()));
            match answer.parts[1].error.as_ref() {
                Some(ReadError::RateLimited {
                    provider,
                    rest_after,
                    ..
                }) => {
                    assert_eq!(*provider, taji_fred::provider());
                    assert!(rest_after.is_some());
                }
                other => panic!("{other:?}"),
            }
        }
        let off = answer_with(
            Some(&fred),
            Err(off_words(taji_yahoo::provider())),
            Vec::new(),
            &a,
            NOW,
            &[],
        )
        .await;
        assert!(
            matches!(off, Err(ReadError::RateLimited { .. })),
            "Yahoo off: FRED's refusal is the read's"
        );
        // `expect(1)` holds on drop: the second read never reached FRED.
    }

    #[tokio::test]
    async fn a_release_id_two_headline_releases_share_dates_neither() {
        let s = stage(dates(&[(95, "2025-03-26")])).await;
        let a = ask(
            "2025-03-24",
            "2025-03-28",
            &[("releases", "durable_goods,factory_orders")],
        );
        let rows = rows_of(Some(&s.fred), &[], &a).await;
        assert!(rows.is_empty(), "{rows:?}");
    }

    #[test]
    fn yahoo_is_asked_a_utc_day_past_the_spans_last() {
        let a = ask("2026-10-12", "2026-10-19", &[]);
        assert_eq!(
            a.calendar_dates(),
            Some((day("2026-10-12"), day("2026-10-20")))
        );
    }

    #[tokio::test]
    async fn yahoo_off_off_the_us_names_freds_reach_not_its_key() {
        let s = stage(dates(&[])).await;
        let a = ask("2026-10-12", "2026-10-19", &[("countries", "JP")]);
        let refused = answer_with(
            Some(&s.fred),
            Err(off_words(taji_yahoo::provider())),
            Vec::new(),
            &a,
            NOW,
            &[],
        )
        .await
        .unwrap_err();
        assert!(
            matches!(&refused, ReadError::NotServed { reason, .. }
                if reason.contains("US releases alone") && !reason.contains("is not linked")),
            "{refused:?}"
        );
    }

    #[tokio::test]
    async fn a_replay_or_local_plane_does_not_serve_economic() {
        let dir = tempfile::tempdir().unwrap();
        let store = crate::hub::store::Store::new(dir.path().to_path_buf());
        let g = get("2026-10-12", "2026-10-19", &[]);
        let refused = crate::hub::answer(
            &crate::hub::Local,
            &store,
            &g,
            &taji_brokerage::Policy::default(),
            NOW,
        )
        .await
        .unwrap_err();
        assert!(
            matches!(
                refused,
                ReadError::NotServed {
                    product: DataProduct::Economic,
                    ..
                }
            ),
            "{refused:?}"
        );
    }

    #[test]
    fn days_are_the_new_york_dates_whose_midnight_is_in_the_span() {
        let ny = |d: &str| new_york(day(d), NaiveTime::MIN).unwrap();
        assert_eq!(
            days(ny("2026-10-12"), ny("2026-10-20")),
            Some((day("2026-10-12"), day("2026-10-19")))
        );
        // Across the November fall-back: still whole days.
        assert_eq!(
            days(ny("2026-10-31"), ny("2026-11-03")),
            Some((day("2026-10-31"), day("2026-11-02")))
        );
        assert_eq!(days(ny("2026-10-12") + 3600, ny("2026-10-13")), None);
    }

    /// A hub seating nothing; [`Hub::seat_asked`] seats Yahoo on an unasked client.
    fn bare_hub(dir: &std::path::Path, rt: &tokio::runtime::Runtime) -> std::sync::Arc<Hub> {
        let hub = Hub::sourced(
            Vec::new(),
            yahoo_seats(),
            rt.handle().clone(),
            crate::hub::store::Store::new(dir.to_path_buf()),
        );
        crate::hub::tests::kept_at(hub, dir, None)
    }

    /// The built-in sources, Yahoo's over an unasked client.
    fn yahoo_seats() -> Vec<Arc<dyn crate::hub::plugin::Source>> {
        let seats = crate::hub::Vendors::builtin().seat().0;
        crate::hub::tests::yahoo_over(seats, crate::hub::tests::unasked_yahoo())
    }

    #[test]
    fn yahoo_off_and_every_other_unlinked_is_refused_not_linked() {
        let dir = tempfile::tempdir().unwrap();
        let rt = tokio::runtime::Runtime::new().unwrap();
        let hub = bare_hub(dir.path(), &rt);
        hub.seat_asked();
        hub.data_off(vec![taji_yahoo::provider()]);
        let g = get("2026-10-12", "2026-10-19", &[]);
        let refused = rt
            .block_on(hub.get(&g, &taji_brokerage::Policy::default(), NOW))
            .unwrap_err();
        assert!(
            matches!(
                refused,
                ReadError::NotLinked { provider, .. } if provider == taji_fmp::provider()
            ),
            "{refused:?}"
        );
        assert_eq!(refused.code(), "not_linked");
    }

    /// A span holding no New York midnight asks Yahoo nothing, so the route
    /// shows without a vendor call.
    #[test]
    fn yahoo_linked_alone_answers_off_yahoo() {
        let dir = tempfile::tempdir().unwrap();
        let rt = tokio::runtime::Runtime::new().unwrap();
        let hub = bare_hub(dir.path(), &rt);
        hub.seat_asked();
        assert_eq!(hub.linked(), [taji_yahoo::provider()]);
        let mut g = get("2026-10-14", "2026-10-14", &[]);
        g.from = Some(CPI_AT);
        g.to = CPI_AT + 3600;
        let answer = rt
            .block_on(hub.get(&g, &taji_brokerage::Policy::default(), NOW))
            .unwrap()
            .unwrap();
        let providers: Vec<_> = answer.parts.iter().map(|p| p.provider).collect();
        assert_eq!(providers, [Some(taji_yahoo::provider())]);
    }

    #[tokio::test]
    async fn yahoo_alone_answers_yahoos_rows() {
        let a = ask("2026-10-12", "2026-10-19", &[]);
        let answer = answer_with(None, Ok(Ok(vec![cpi()])), Vec::new(), &a, NOW, &[])
            .await
            .unwrap();
        assert_eq!(answer.parts.len(), 1);
        assert_eq!(answer.parts[0].provider, Some(taji_yahoo::provider()));
        assert_eq!(answer.parts[0].count, 1);
    }

    /// A hub on this runtime with FRED seated on `fred` (when given), the
    /// way `bare_hub` seats nothing.
    fn hub_with(dir: &std::path::Path, fred: Option<Client>) -> std::sync::Arc<Hub> {
        let store = crate::hub::store::Store::new(dir.to_path_buf());
        let runtime = tokio::runtime::Handle::current();
        let mut sources = yahoo_seats();
        let Some(fred) = fred else {
            return crate::hub::tests::kept_at(
                Hub::sourced(Vec::new(), sources, runtime, store),
                dir,
                None,
            );
        };
        sources.retain(|source| source.facts().id != taji_fred::provider().wire());
        sources.push(Arc::new(taji_fred::source::Fred::over(fred)));
        let hub = crate::hub::tests::kept_at(
            Hub::sourced(Vec::new(), sources, runtime, store),
            dir,
            None,
        );
        hub.reseat(taji_fred::provider());
        hub
    }

    /// A second calendar, one CPI in it.
    struct Second;

    static SECOND: Facts = Facts {
        id: "zcal",
        reads: &[(
            InstrumentClass::Equity,
            DataProduct::Economic,
            crate::hub::products::Span::History,
        )],
        unclassed: &[(DataProduct::Economic, crate::hub::products::Span::History)],
        releases: Some(Role::Calendar(&[("cpi.mom", &["Second CPI"])])),
        permits: 2,
        ..Facts::NONE
    };

    #[async_trait::async_trait]
    impl plugin::Source for Second {
        fn facts(&self) -> &'static Facts {
            &SECOND
        }

        fn seat(&self, _: &plugin::Cx) -> Option<plugin::Seated> {
            Some(plugin::Seated {
                history: None,
                live: None,
                kept: true,
            })
        }

        async fn probe(&self, _: &plugin::Cx) -> Option<plugin::Plan> {
            None
        }

        async fn read(
            &self,
            _: &plugin::Cx,
            _: &taji_plugin::vendor::Unit,
        ) -> Result<serde_json::Value, VendorError> {
            let row = releases::event_row(&yahoo("Second CPI", "US", CPI_AT, "Sep"));
            Ok(json!({ "rows": [row] }))
        }
    }

    /// Yahoo's calendar refuses here ([`yahoo_seats`]): the next answers, an
    /// empty answer says why Yahoo did not, and a pin to Yahoo is refused in
    /// Yahoo's words.
    #[tokio::test]
    async fn a_calendar_that_refuses_passes_the_ask_to_the_next() {
        let dir = tempfile::tempdir().unwrap();
        let mut sources = yahoo_seats();
        sources.push(Arc::new(Second));
        let store = crate::hub::store::Store::new(dir.path().to_path_buf());
        let hub = Hub::sourced(
            Vec::new(),
            sources,
            tokio::runtime::Handle::current(),
            store,
        );
        let hub = crate::hub::tests::kept_at(hub, dir.path(), None);
        hub.seat_asked();
        let second = ProviderId::from_wire("zcal").unwrap();
        hub.reseat(second);
        let policy = taji_brokerage::Policy::default();
        let read = async |from, to| {
            let answer = hub.get(&get(from, to, &[]), &policy, NOW).await;
            answer.unwrap().unwrap()
        };
        let answer = read("2026-10-12", "2026-10-19").await;
        assert_eq!(providers(&answer), [Some(second)]);
        let batch = answer.parts[0].rows.batch().unwrap();
        let events = batch.column_by_name("event").unwrap().as_string::<i32>();
        assert_eq!(events.value(0), "cpi.mom");
        let empty = read("2026-10-19", "2026-10-20").await;
        assert_eq!(empty.parts[0].count, 0);
        assert_eq!(empty.parts[0].tried.len(), 1, "{:?}", empty.parts[0].tried);
        assert_eq!(empty.parts[0].tried[0].provider, taji_yahoo::provider());
        let refused = (hub
            .get(&pinned(taji_yahoo::provider(), &[]), &policy, NOW)
            .await)
            .unwrap_err();
        let refused = format!("{refused:?}");
        assert!(refused.contains("yahoo.economic was asked"), "{refused}");
    }

    /// Every calendar refusing with no values source is the last one's refusal,
    /// naming each asked before it.
    #[tokio::test]
    async fn calendars_that_all_refuse_are_each_named() {
        let mut ask = ask("2026-10-12", "2026-10-19", &[]);
        ask.values = None;
        let passed = vec![Tried {
            provider: taji_fmp::provider(),
            why: "fmp: out of requests".into(),
        }];
        let down = Ok(Err(TradingError::Vendor("yahoo is down".into())));
        let refused = answer_with(None, down, passed.clone(), &ask, NOW, &[]).await;
        let ReadError::Vendor {
            provider, tried, ..
        } = refused.unwrap_err()
        else {
            panic!("a vendor's refusal");
        };
        assert_eq!((provider, tried), (taji_yahoo::provider(), passed));
    }

    fn pinned(provider: ProviderId, words: &[(&str, &str)]) -> Get {
        let mut g = get("2026-10-12", "2026-10-19", words);
        g.provider = Some(provider);
        g
    }

    fn providers(answer: &Answer) -> Vec<Option<ProviderId>> {
        answer.parts.iter().map(|p| p.provider).collect()
    }

    /// A span holding no New York midnight asks Yahoo nothing.
    fn no_day(provider: Option<ProviderId>) -> Get {
        let mut g = get("2026-10-14", "2026-10-14", &[]);
        g.from = Some(CPI_AT);
        g.to = CPI_AT + 3600;
        g.provider = provider;
        g
    }

    #[tokio::test]
    async fn a_yahoo_pin_answers_yahoos_part_alone_and_never_asks_fred() {
        let dir = tempfile::tempdir().unwrap();
        // A FRED that would fail if asked: the read would carry its part.
        let hub = hub_with(dir.path(), Some(fred_at("http://127.0.0.1:1")));
        hub.seat_asked();
        let policy = taji_brokerage::Policy::default();
        let both = hub.get(&no_day(None), &policy, NOW).await.unwrap().unwrap();
        assert_eq!(
            providers(&both),
            [Some(taji_yahoo::provider()), Some(taji_fred::provider())]
        );
        let alone = hub
            .get(&no_day(Some(taji_yahoo::provider())), &policy, NOW)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(providers(&alone), [Some(taji_yahoo::provider())]);
        // The pin may ride on the policy, as every other read's.
        let policy = taji_brokerage::Policy {
            provider: Some(taji_yahoo::provider()),
            ..taji_brokerage::Policy::default()
        };
        let alone = hub.get(&no_day(None), &policy, NOW).await.unwrap().unwrap();
        assert_eq!(providers(&alone), [Some(taji_yahoo::provider())]);
    }

    #[tokio::test]
    async fn a_fred_pin_answers_freds_dated_rows_alone_and_never_asks_yahoo() {
        let dir = tempfile::tempdir().unwrap();
        let s = stage(dates(&[(10, "2026-10-14")])).await;
        let hub = hub_with(dir.path(), Some(s.client.clone()));
        hub.seat_asked();
        let g = pinned(taji_fred::provider(), &[("releases", "cpi")]);
        let answer = hub
            .get(&g, &taji_brokerage::Policy::default(), NOW)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(providers(&answer), [Some(taji_fred::provider())]);
        assert_eq!(answer.parts[0].count, 4, "the CPI's four events");
    }

    #[tokio::test]
    async fn a_pin_unlinked_off_or_not_serving_is_refused_in_the_words_of_every_read() {
        let dir = tempfile::tempdir().unwrap();
        let hub = hub_with(dir.path(), None);
        let policy = taji_brokerage::Policy::default();
        let refused = async |g: Get| hub.get(&g, &policy, NOW).await;
        let fred = refused(pinned(taji_fred::provider(), &[]))
            .await
            .unwrap_err();
        assert!(
            matches!(&fred, ReadError::NotLinked { provider, reason } if *provider == taji_fred::provider() && reason.contains("not linked")),
            "{fred:?}"
        );
        let yahoo = refused(pinned(taji_yahoo::provider(), &[]))
            .await
            .unwrap_err();
        assert!(
            matches!(&yahoo, ReadError::NotLinked { provider, reason } if *provider == taji_yahoo::provider() && reason.contains("not linked")),
            "{yahoo:?}"
        );
        hub.seat_asked();
        hub.data_off(vec![taji_yahoo::provider()]);
        let off = refused(pinned(taji_yahoo::provider(), &[]))
            .await
            .unwrap_err();
        assert_eq!(off, crate::hub::source::off(taji_yahoo::provider()));
        let alpaca = refused(pinned(taji_alpaca::provider(), &[]))
            .await
            .unwrap_err();
        assert!(
            matches!(
                alpaca,
                ReadError::NotServed {
                    product: DataProduct::Economic,
                    ..
                }
            ),
            "{alpaca:?}"
        );
    }

    #[tokio::test]
    async fn yahoo_unlinked_and_no_fred_key_says_not_linked_and_the_missing_key() {
        let a = ask("2026-10-12", "2026-10-19", &[]);
        let why = not_linked(taji_yahoo::provider(), &[]);
        let ReadError::NotLinked { reason, .. } = why else {
            panic!("{why:?}");
        };
        let refused = answer_with(None, Err(reason), Vec::new(), &a, NOW, &[])
            .await
            .unwrap_err();
        assert!(
            matches!(&refused, ReadError::NotServed { reason, .. }
                if reason.contains("yahoo: is not linked") && reason.contains("fred: is not linked")
                    && !reason.contains("is off")),
            "{refused:?}"
        );
    }

    #[tokio::test]
    async fn a_refusal_says_off_only_for_a_yahoo_switched_off() {
        let dir = tempfile::tempdir().unwrap();
        let s = stage(dates(&[])).await;
        // FRED linked, off the US: it serves nothing, so Yahoo's state is the word.
        let hub = hub_with(dir.path(), Some(s.client.clone()));
        let policy = taji_brokerage::Policy::default();
        let japan = get("2026-10-12", "2026-10-19", &[("countries", "JP")]);
        let unlinked = hub.get(&japan, &policy, NOW).await.unwrap_err();
        assert!(
            matches!(&unlinked, ReadError::NotServed { reason, .. }
                if reason.contains("yahoo: is not linked") && !reason.contains("is off")),
            "{unlinked:?}"
        );
        hub.seat_asked();
        hub.data_off(vec![taji_yahoo::provider()]);
        let off = hub.get(&japan, &policy, NOW).await.unwrap_err();
        assert!(
            matches!(&off, ReadError::NotServed { reason, .. }
                if reason.contains("yahoo: data is off") && reason.contains("fmp: is not linked")),
            "{off:?}"
        );
    }

    #[tokio::test]
    async fn an_unseated_yahoo_with_fred_linked_says_not_running_off_the_us() {
        let dir = tempfile::tempdir().unwrap();
        let s = stage(dates(&[])).await;
        let hub = hub_with(dir.path(), Some(s.client.clone()));
        let policy = taji_brokerage::Policy::default();
        let japan = get("2026-10-12", "2026-10-19", &[("countries", "JP")]);
        hub.unseat(taji_yahoo::provider(), Some("no Python: empty".into()));
        let refused = hub.get(&japan, &policy, NOW).await.unwrap_err();
        assert!(
            matches!(&refused, ReadError::NotServed { reason, .. }
                if reason.contains("yahoo: is not running: no Python: empty") && !reason.contains("yahoo: is not linked")),
            "{refused:?}"
        );
    }

    /// The build's `economic` row (`Ties.reference`).
    fn economic_row() -> &'static [&'static str] {
        (ties::build().reference.iter())
            .find(|(product, class, _)| (*product, *class) == (DataProduct::Economic, None))
            .map(|(.., order)| *order)
            .expect("the build orders economic")
    }

    #[test]
    fn every_role_in_the_economic_row_maps_every_headline_key() {
        crate::hub::plugin::seeded();
        let events: BTreeSet<String> = (HEADLINE.iter())
            .flat_map(|r| r.events.iter().map(move |e| key(r, e)))
            .collect();
        let headline: BTreeSet<&str> = HEADLINE.iter().map(|r| r.key).collect();
        for id in economic_row() {
            let p = ProviderId::from_wire(id).expect("a provider");
            let facts = plugin::facts(p).expect("its facts");
            assert!(
                (facts.unclassed)
                    .contains(&(DataProduct::Economic, taji_plugin::vendor::Span::History)),
                "{id} reads economic with no class"
            );
            let role = facts
                .releases
                .unwrap_or_else(|| panic!("{id} declares no role"));
            match role {
                Role::Calendar(names) => {
                    let keys: BTreeSet<String> = names.iter().map(|(k, _)| (*k).into()).collect();
                    assert_eq!(keys, events, "{id}'s calendar names");
                }
                Role::Values(values) => {
                    let keys: BTreeSet<String> =
                        values.events.iter().map(|(k, ..)| (*k).into()).collect();
                    assert_eq!(keys, events, "{id}'s series");
                    let releases: BTreeSet<&str> =
                        values.releases.iter().map(|(k, _)| *k).collect();
                    assert_eq!(releases, headline, "{id}'s release ids");
                }
            }
        }
    }

    static CALENDAR: Facts = Facts {
        releases: Some(Role::Calendar(&[])),
        ..Facts::NONE
    };

    #[test]
    fn holders_are_named_ones_first_and_a_pinned_one_alone() {
        crate::hub::plugin::seeded();
        let named = ProviderId::from_wire(economic_row()[0]).expect("a provider");
        let unnamed = ProviderId::register("economic-unnamed").expect("an id");
        let calendar = |role: Role| matches!(role, Role::Calendar(_)).then_some(());
        let both = [(unnamed, &CALENDAR), (named, &CALENDAR)];
        let held = |pin| holders(&both, pin, calendar);
        assert_eq!(held(None), [(named, ()), (unnamed, ())]);
        assert_eq!(held(Some(unnamed)), [(unnamed, ())]);
    }

    #[test]
    fn a_usable_source_holds_the_calendar_over_a_higher_ranked_off_one() {
        crate::hub::plugin::seeded();
        let named = ProviderId::from_wire(economic_row()[0]).expect("a provider");
        let unnamed = ProviderId::register("economic-unnamed").expect("an id");
        let sources = [(unnamed, &CALENDAR), (named, &CALENDAR)];
        let calendar = |role: Role| matches!(role, Role::Calendar(_)).then_some(());
        let among = |usable: &[ProviderId]| holders_among(&sources, usable, None, calendar);
        assert_eq!(among(&[unnamed]), [(unnamed, ())]);
        assert_eq!(
            among(&[]),
            [(named, ()), (unnamed, ())],
            "each says why not"
        );
    }
}
