//! A dataset's ledger, its catalog row as it reads ([`super::catalog`]): where
//! its rows came from and `held`, the intervals the rows cover. What each fetch
//! cost is its pull's ([`super::pulls`]).

use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use taji_brokerage::{DataRequest, EquitySession, InstrumentClass, Interval, ProviderId};

/// A dataset's answered pull: what it cost and the window the vendor was
/// asked for.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct Fetch {
    /// When the vendor answered, UTC seconds.
    pub at_utc: i64,
    /// The window asked for, `[from, to)` UTC seconds.
    pub from: i64,
    /// The window's end, exclusive.
    pub to: i64,
    /// Rows the vendor sent.
    pub rows: usize,
    /// What it cost, dollars as a decimal string.
    #[serde(with = "taji_brokerage::read::usd_string")]
    #[schemars(with = "String")]
    pub cost_usd: Decimal,
}

/// A dataset's catalog row. `desk_id` is the desk that registered; a provider
/// series has none.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Provenance {
    pub id: String,
    pub origin: Origin,
    pub fetched_at_utc: i64,
    pub cost_usd: Decimal,
    pub rows: usize,
    pub desk_id: String,
}

/// Where the bytes came from: a provider the hub bought them off, or a
/// registration the agent made.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Origin {
    Provider {
        /// `start`/`end` are the hull of every span held, never read as
        /// coverage. A bars series' `session` is the one it is read in
        /// ([`Provenance::view`]), no part of its id.
        request: DataRequest,
        provider: ProviderId,
        /// What the rows cover: sorted, disjoint, half-open UTC seconds; a
        /// chain's, one span a New York day it holds; a bars series', what
        /// `sessions` hold in `request.session` ([`Provenance::view`]).
        held: Vec<(i64, i64)>,
        /// A bars series' spans by the session whose minutes each holds,
        /// sorted, disjoint per session; empty for any other product.
        sessions: Vec<(EquitySession, i64, i64)>,
        /// The provider's dataset name, `None` where it has none.
        vendor_dataset: Option<String>,
        /// Which tier the price came off — `"plan"`, `"usage"`, or
        /// `None` where the provider has no tier or the probe never answered. A
        /// zero `cost_usd` reads very differently under each.
        tier: Option<String>,
        fetches: Vec<Fetch>,
    },
    Custom(Custom),
}

/// What `data/register` declared. `source`, `url` and `how` are words: recorded,
/// never executed. `sha256` is the input file's own; the id hashes it with
/// `available`, `kind` and `columns`, so a run pins bytes under a declaration
/// rather than a name, and the same bytes re-declared are the next version.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Custom {
    pub name: String,
    pub version: u32,
    pub sha256: String,
    pub kind: Kind,
    /// The value columns, in the input's own order — the timestamp and the
    /// availability column are not among them. Empty for a `file`.
    pub columns: Vec<String>,
    pub source: String,
    pub url: Option<String>,
    pub how: Option<String>,
    /// `None` for a `file`, which is never served and so needs none.
    pub available: Option<Available>,
    pub from_utc: Option<i64>,
    pub to_utc: Option<i64>,
    /// `[after, at]` per registration that appended rows: those past `after`
    /// (the previous version's last `ts`) arrived at `at`, UTC seconds.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub arrived: Vec<[i64; 2]>,
}

/// What a registered dataset is. A `File` is hashed and declarable and nothing
/// more: it is never served to a reader.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(rename = "DatasetKind")]
pub enum Kind {
    Bars,
    Series,
    File,
}

/// When a row becomes knowable — the one thing custom data must declare,
/// because it is where lookahead enters: a daily close stamped at midnight is
/// not readable at 10:00 of that day.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(untagged, deny_unknown_fields)]
pub enum Available {
    /// `{"column": "<name>"}`: the instant a column of the row itself
    /// carries, in UTC seconds.
    Column {
        /// The column's name.
        column: String,
    },
    /// `{"local_time": "20:00", "zone": "America/New_York"}`: that wall time
    /// in the zone on the row's UTC date, for a date-stamped file, converted
    /// per date so a DST change cannot shift it.
    LocalTime {
        /// The wall time, `HH:MM`.
        local_time: String,
        /// The IANA zone name.
        zone: String,
    },
}

impl Available {
    /// The words a declaration that does not parse is refused in.
    ///
    /// # Errors
    /// A `local_time` that is not `HH:MM`, or a `zone` that is no IANA name.
    pub fn check(&self) -> Result<(), String> {
        match self {
            Self::Column { .. } => Ok(()),
            Self::LocalTime { local_time, zone } => {
                chrono::NaiveTime::parse_from_str(local_time, "%H:%M")
                    .map_err(|_| format!("local_time {local_time:?} is not HH:MM"))?;
                jiff::tz::TimeZone::get(zone)
                    .map(|_| ())
                    .map_err(|_| format!("zone {zone:?} is not an IANA zone"))
            }
        }
    }
}

impl Provenance {
    /// The registration, or `None` for a provider series.
    #[must_use]
    pub fn custom(&self) -> Option<&Custom> {
        match &self.origin {
            Origin::Custom(custom) => Some(custom),
            Origin::Provider { .. } => None,
        }
    }

    /// The stored span, or `None` for a registered dataset.
    #[must_use]
    pub fn request(&self) -> Option<&DataRequest> {
        match &self.origin {
            Origin::Provider { request, .. } => Some(request),
            Origin::Custom(_) => None,
        }
    }

    /// The intervals a provider series' rows cover, empty for a registered
    /// dataset.
    #[must_use]
    pub fn held(&self) -> &[(i64, i64)] {
        match &self.origin {
            Origin::Provider { held, .. } => held,
            Origin::Custom(_) => &[],
        }
    }

    /// The first span's start to the last's end, every session's, `None`
    /// where nothing is held: a span to read over or show, never coverage
    /// ([`covered`]).
    #[must_use]
    pub fn hull(&self) -> Option<(i64, i64)> {
        match &self.origin {
            Origin::Provider { sessions, .. } if !sessions.is_empty() => Some((
                sessions.iter().map(|s| s.1).min()?,
                sessions.iter().map(|s| s.2).max()?,
            )),
            _ => Some((self.held().first()?.0, self.held().last()?.1)),
        }
    }

    /// A bars series' spans by session, empty for any other dataset.
    #[must_use]
    pub fn sessions(&self) -> &[(EquitySession, i64, i64)] {
        match &self.origin {
            Origin::Provider { sessions, .. } => sessions,
            Origin::Custom(_) => &[],
        }
    }

    /// This bars series with every session's spans held: what a merge
    /// rewrites. Any other dataset as it is.
    #[must_use]
    pub fn whole(mut self) -> Self {
        if let Origin::Provider { held, sessions, .. } = &mut self.origin
            && !sessions.is_empty()
        {
            *held = merged(sessions.iter().map(|&(_, from, to)| (from, to)));
        }
        self
    }

    /// This bars series read in `session`: `held` its [`Self::own`] spans,
    /// and each span of a session nested in `session` ([`covers`] the other
    /// way) cut to that session's daily windows ([`crate::hub::windows`]), so
    /// a minute is held in every view that holds it.
    #[must_use]
    pub fn view(mut self, session: EquitySession) -> Self {
        if let Origin::Provider {
            request,
            held,
            sessions,
            ..
        } = &mut self.origin
            && !sessions.is_empty()
        {
            let (whole, interval) = (whole_tape(request), request.interval);
            request.session = session;
            *held = merged(sessions.iter().flat_map(|&(of, from, to)| {
                if whole || covers(of, session, interval) {
                    vec![(from, to)]
                } else if covers(session, of, interval) {
                    crate::hub::windows(of, (from, to))
                } else {
                    Vec::new()
                }
            }));
        }
        self
    }

    /// The spans whose bars cover the session this series is read in
    /// ([`covers`]), every one for a daily series or one of no equity: what a
    /// fetch's overlap reaches into ([`crate::hub::gaps`]), never a narrower
    /// session's windows.
    #[must_use]
    pub fn own(&self) -> Vec<(i64, i64)> {
        match &self.origin {
            Origin::Provider {
                request, sessions, ..
            } if !sessions.is_empty() => {
                let whole = whole_tape(request);
                merged(
                    (sessions.iter())
                        .filter(|(of, ..)| whole || covers(*of, request.session, request.interval))
                        .map(|&(_, from, to)| (from, to)),
                )
            }
            _ => self.held().to_vec(),
        }
    }

    /// Every fetch that grew this series, empty for a registered dataset.
    #[must_use]
    pub fn fetches(&self) -> &[Fetch] {
        match &self.origin {
            Origin::Provider { fetches, .. } => fetches,
            Origin::Custom(_) => &[],
        }
    }
}

/// Whether `request`'s series holds its whole tape in any session: a daily
/// one, or one of no equity.
fn whole_tape(request: &DataRequest) -> bool {
    !request.interval.is_intraday() || request.item.class() != Some(InstrumentClass::Equity)
}

/// Whether `interval` bars of sessions `a` and `b` start on one grid: an hour
/// tier's count from the session's open ([`crate::hub::bar_start`]), Regular's
/// at 09:30 and every other's on the clock; a finer tier's all on the clock.
#[must_use]
pub fn one_grid(a: EquitySession, b: EquitySession, interval: Interval) -> bool {
    !interval.is_hours() || (a == EquitySession::Regular) == (b == EquitySession::Regular)
}

/// Whether `interval` bars held as `held`'s answer a read in `asked`: only on
/// [`one_grid`], where a `24h` span covers every session, and only a `24h`
/// span covers `24h`.
#[must_use]
pub fn covers(held: EquitySession, asked: EquitySession, interval: Interval) -> bool {
    if !one_grid(held, asked, interval) {
        return false;
    }
    held == asked
        || held == EquitySession::H24
        || (held == EquitySession::Extended
            && matches!(
                asked,
                EquitySession::Regular | EquitySession::Pre | EquitySession::Post
            ))
}

/// `spans` sorted, touching and overlapping ones merged.
#[must_use]
pub fn merged(spans: impl Iterator<Item = (i64, i64)>) -> Vec<(i64, i64)> {
    let mut spans: Vec<(i64, i64)> = spans.collect();
    spans.sort_unstable();
    let mut out: Vec<(i64, i64)> = Vec::with_capacity(spans.len());
    for (from, to) in spans {
        match out.last_mut() {
            Some(last) if from <= last.1 => last.1 = last.1.max(to),
            _ => out.push((from, to)),
        }
    }
    out
}

/// Whether one held interval answers `[from, to]` whole. A partial hit served
/// as the answer would read as a short session rather than a miss.
#[must_use]
pub fn covered(p: &Provenance, from: i64, to: i64) -> bool {
    p.held()
        .iter()
        .any(|&(start, end)| start <= from && to <= end)
}

/// The hull of what `held` (sorted, disjoint) leaves of `[from, to)`, `None`
/// where it holds the span whole or the span is empty.
#[must_use]
pub fn uncovered(held: &[(i64, i64)], from: i64, to: i64) -> Option<(i64, i64)> {
    if to <= from {
        return None;
    }
    let mut at = from;
    let mut first = None;
    let mut last = None;
    for &(start, end) in held {
        if start >= to {
            break;
        }
        if start > at {
            first.get_or_insert(at);
            last = Some(start);
        }
        at = at.max(end);
    }
    if at < to {
        first.get_or_insert(at);
        last = Some(to);
    }
    Some((first?, last?))
}
