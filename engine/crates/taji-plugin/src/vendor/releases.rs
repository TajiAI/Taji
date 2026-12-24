//! The reads the kernel's `economic` join asks, as [`super::Source::read`]
//! words and rows: of the source that lists the calendar, its events dated in
//! a span; of the source that serves release values, the releases dated in a
//! span and a series' observations at chosen vintages. The join computes
//! every value off them; the sources only answer.

use std::collections::BTreeMap;

use chrono::NaiveDate;
use rust_decimal::Decimal;
use serde::Deserialize;
use serde_json::{Value, json};
use taji_brokerage::{DataProduct, InstrumentClass};

use super::{Unit, VendorError};

/// The word asking the releases dated from its first date through its last
/// (`2026-10-12,2026-10-19`).
pub const RELEASE_DATES: &str = "release_dates";
/// The word naming the series whose observations are asked.
pub const SERIES: &str = "series_id";
/// The vintages asked of the series, comma-separated.
pub const VINTAGES: &str = "vintage_dates";
/// The first observation asked of the series.
pub const START: &str = "observation_start";

/// The word asking the calendar's events dated from its first UTC date
/// through its last (`2026-10-12,2026-10-19`).
pub const CALENDAR: &str = "calendar";
/// The countries whose events are asked, comma-separated; none, every one.
pub const COUNTRIES: &str = "countries";

/// A source's part in the join ([`super::Facts::releases`]), with its own
/// words for the kernel's headline events (`cpi.mom`) and releases (`cpi`).
#[derive(Debug, Clone, Copy)]
pub enum Role {
    /// It lists the calendar ([`events_ask`]): each headline event and its
    /// names of it, each without a trailing `*`.
    Calendar(&'static [(&'static str, &'static [&'static str])]),
    /// It serves release values ([`dates_ask`], [`vintages_ask`]).
    Values(Values),
}

/// A values source's words for the headline releases and events.
#[derive(Debug, Clone, Copy)]
pub struct Values {
    /// Each headline release and its release id.
    pub releases: &'static [(&'static str, u32)],
    /// Each headline event and the series and transform its figure is.
    pub events: &'static [(&'static str, &'static str, Transform)],
    /// The date its newest vintage carries at `now`.
    pub today: fn(now: i64) -> NaiveDate,
}

/// How an event's figure is computed off its series' levels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Transform {
    /// The level.
    Lin,
    /// The change from the observation before.
    Chg,
    /// The percent change from the observation before.
    Pch,
    /// The percent change from twelve observations before.
    Pc1,
}

impl Transform {
    /// Its word on a row.
    #[must_use]
    pub const fn word(self) -> &'static str {
        match self {
            Self::Lin => "lin",
            Self::Chg => "chg",
            Self::Pch => "pch",
            Self::Pc1 => "pc1",
        }
    }
}

/// What a calendar's figure states.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Measure {
    /// A percent.
    Percent,
    /// How many, in ones: `8.863 M` is 8863000.
    Count,
    /// A level in ones, its source not saying whether it counts or is money.
    Level,
}

impl Measure {
    /// Its word on a row.
    #[must_use]
    pub const fn word(self) -> &'static str {
        match self {
            Self::Percent => "percent",
            Self::Count => "count",
            Self::Level => "level",
        }
    }
}

/// One row of the economic calendar, its figures its source's text.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
pub struct Event {
    /// As its source names it, a trailing `*` of unstated meaning kept.
    pub name: String,
    /// ISO 3166 alpha-2, and `EU`.
    pub country: String,
    /// When it is released, UTC seconds.
    pub time: i64,
    /// The period it states: `Oct`, `Q3`, `Oct/10` (the week to that day), `N/A`.
    pub period: Option<String>,
    /// The released value.
    pub actual: Option<String>,
    /// The consensus estimate.
    pub estimate: Option<String>,
    /// The previous release's value.
    pub prior: Option<String>,
    /// The previous release's value as revised.
    pub revised_from: Option<String>,
    /// What its figures state, where its source says.
    #[serde(default)]
    pub measure: Option<Measure>,
}

impl Event {
    /// Its figures, each stated as so many times `ones`, in ones.
    #[must_use]
    pub fn counted(mut self, ones: Decimal) -> Self {
        for figure in [
            &mut self.actual,
            &mut self.estimate,
            &mut self.prior,
            &mut self.revised_from,
        ] {
            let stated: Option<Decimal> = figure.as_ref().and_then(|text| text.parse().ok());
            *figure = stated.map(|stated| (stated * ones).normalize().to_string());
        }
        self.measure = Some(Measure::Count);
        self
    }
}

/// One observation date to its value at each vintage; `None` is a value the
/// vendor states as missing. A vintage that does not hold the observation has
/// no entry.
pub type Vintages = BTreeMap<NaiveDate, BTreeMap<NaiveDate, Option<Decimal>>>;

/// One release of an economic series and the date it lands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReleaseDate {
    /// The release's id at the vendor.
    pub release_id: u32,
    /// The release's name.
    pub release_name: String,
    /// The date it is released.
    pub date: NaiveDate,
}

/// The ask for the calendar's events dated `first` through `last` (UTC), of
/// `countries`, none every one.
#[must_use]
pub fn events_ask(first: NaiveDate, last: NaiveDate, countries: &[String]) -> Unit {
    ask([
        (CALENDAR, format!("{first},{last}")),
        (COUNTRIES, countries.join(",")),
    ]
    .into())
}

/// What [`events_ask`] asked; `None` for any other ask.
#[must_use]
pub fn events_asked(ask: &Unit) -> Option<(NaiveDate, NaiveDate, Vec<String>)> {
    let word = |key: &str| ask.words.get(key).map(String::as_str);
    let (first, last) = word(CALENDAR)?.split_once(',')?;
    let countries = (word(COUNTRIES).unwrap_or_default().split(','))
        .filter(|country| !country.is_empty())
        .map(String::from)
        .collect();
    Some((first.parse().ok()?, last.parse().ok()?, countries))
}

/// The ask for the releases dated `first` through `last`.
#[must_use]
pub fn dates_ask(first: NaiveDate, last: NaiveDate) -> Unit {
    ask([(RELEASE_DATES, format!("{first},{last}"))].into())
}

/// The ask for `series`' observations from `start`, each at each of `vintages`.
#[must_use]
pub fn vintages_ask(series: &str, vintages: &[NaiveDate], start: NaiveDate) -> Unit {
    let vintages: Vec<String> = vintages.iter().map(ToString::to_string).collect();
    ask([
        (SERIES, series.to_string()),
        (VINTAGES, vintages.join(",")),
        (START, start.to_string()),
    ]
    .into())
}

fn ask(words: BTreeMap<&str, String>) -> Unit {
    Unit {
        product: DataProduct::Economic,
        class: InstrumentClass::Equity,
        asked: None,
        from: None,
        to: None,
        limit: None,
        words: (words.into_iter())
            .map(|(key, value)| (key.to_string(), value))
            .collect(),
        refresh: false,
    }
}

/// One row of [`events_ask`]'s answer, whose rows ride under `rows`.
#[must_use]
pub fn event_row(event: &Event) -> Value {
    json!({
        "name": event.name,
        "country": event.country,
        "time": event.time,
        "period": event.period,
        "actual": event.actual,
        "estimate": event.estimate,
        "prior": event.prior,
        "revised_from": event.revised_from,
        "measure": event.measure.map(Measure::word),
    })
}

/// One row of [`dates_ask`]'s answer, whose rows ride under `rows`.
#[must_use]
pub fn dated(row: &ReleaseDate) -> Value {
    json!({
        "release_id": row.release_id,
        "release_name": row.release_name,
        "date": row.date.to_string(),
    })
}

/// One observation's values by vintage, each exact as text, a missing one
/// `null`: one row of [`vintages_ask`]'s answer, whose rows ride under `rows`.
#[must_use]
pub fn observed((date, at): (&NaiveDate, &BTreeMap<NaiveDate, Option<Decimal>>)) -> Value {
    let values: serde_json::Map<String, Value> = at
        .iter()
        .map(|(vintage, value)| {
            let value = value.map_or(Value::Null, |v| Value::String(v.to_string()));
            (vintage.to_string(), value)
        })
        .collect();
    json!({ "date": date.to_string(), "values": values })
}

/// [`event_row`]'s rows read back.
///
/// # Errors
/// `Vendor` for a row [`event_row`] does not write.
pub fn events_of(body: &Value) -> Result<Vec<Event>, VendorError> {
    rows(body)
        .map(|row| event(row).ok_or_else(|| unread(row)))
        .collect()
}

fn event(row: &Value) -> Option<Event> {
    let text = |key: &str| row[key].as_str().map(String::from);
    Some(Event {
        name: text("name")?,
        country: text("country")?,
        time: row["time"].as_i64()?,
        period: text("period"),
        actual: text("actual"),
        estimate: text("estimate"),
        prior: text("prior"),
        revised_from: text("revised_from"),
        measure: serde_json::from_value(row["measure"].clone()).ok()?,
    })
}

/// [`dated`]'s rows read back.
///
/// # Errors
/// `Vendor` for a row [`dated`] does not write.
pub fn dates_of(body: &Value) -> Result<Vec<ReleaseDate>, VendorError> {
    rows(body)
        .map(|row| released(row).ok_or_else(|| unread(row)))
        .collect()
}

fn released(row: &Value) -> Option<ReleaseDate> {
    Some(ReleaseDate {
        release_id: u32::try_from(row["release_id"].as_u64()?).ok()?,
        release_name: row["release_name"].as_str()?.to_string(),
        date: row["date"].as_str()?.parse().ok()?,
    })
}

/// [`observed`]'s rows read back.
///
/// # Errors
/// `Vendor` for a row [`observed`] does not write.
pub fn vintages_of(body: &Value) -> Result<Vintages, VendorError> {
    rows(body)
        .map(|row| {
            let values = row["values"].as_object().ok_or_else(|| unread(row))?;
            let at = values
                .iter()
                .map(|(vintage, value)| {
                    let value = match value {
                        Value::Null => None,
                        value => Some(value.as_str()?.parse::<Decimal>().ok()?),
                    };
                    Some((vintage.parse().ok()?, value))
                })
                .collect::<Option<BTreeMap<NaiveDate, Option<Decimal>>>>()
                .ok_or_else(|| unread(row))?;
            let date = (row["date"].as_str())
                .and_then(|d| d.parse().ok())
                .ok_or_else(|| unread(row))?;
            Ok((date, at))
        })
        .collect()
}

fn rows(body: &Value) -> impl Iterator<Item = &Value> {
    body["rows"].as_array().into_iter().flatten()
}

fn unread(row: &Value) -> VendorError {
    VendorError::Vendor(format!("a row its source did not write: {row}"))
}
