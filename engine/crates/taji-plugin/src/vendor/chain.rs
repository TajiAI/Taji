//! A `chains` ask's window off its words, and the body a source answers it
//! with, off its rows or its listing alone.

use std::collections::BTreeMap;

use rust_decimal::Decimal;
use rust_decimal::prelude::ToPrimitive;
use serde_json::Value;
use taji_brokerage::chain::ChainRow;
use taji_brokerage::facts::Facts;
use taji_brokerage::intent::Instrument;
use taji_brokerage::{OptionRight, ProviderId};

use super::VendorError;

/// A `chains` ask's window, its `dte*` words resolved against
/// `today`, the ask's New York session date. Both bounds inclusive.
#[derive(Debug, Clone, PartialEq)]
pub struct ChainWindow {
    /// The first date kept.
    pub from: jiff::civil::Date,
    /// The last date kept.
    pub to: jiff::civil::Date,
    /// The option root kept; none keeps every root.
    pub root: Option<String>,
    /// The strikes kept per expiry, centred on the spot; `None` is all,
    /// `Some(0)` the listing (expiries, no rows).
    pub strikes: Option<usize>,
    /// The side kept; none keeps both.
    pub right: Option<OptionRight>,
    /// The ask's New York session date.
    pub today: jiff::civil::Date,
    /// The strike cuts by price.
    pub band: StrikeBand,
    /// The cuts that need a row's figures, applied after the read
    /// ([`ChainKeep`]); a vendor read ignores them.
    pub keep: ChainKeep,
}

/// The strikes an ask keeps by price, before its `strikes` count: from
/// `strike_min` to `strike_max`, and within `strike_pct` percent of the spot,
/// `(below, above)` (no spot keeps every strike).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct StrikeBand {
    /// The least strike kept.
    pub min: Option<f64>,
    /// The greatest strike kept.
    pub max: Option<f64>,
    /// How many percent below and above the spot a strike may be.
    pub pct: Option<(f64, f64)>,
}

impl StrikeBand {
    /// Whether `strike` is kept, `spot` being the underlying's price where known.
    #[must_use]
    pub fn keeps(&self, strike: f64, spot: Option<f64>) -> bool {
        self.min.is_none_or(|m| strike >= m)
            && self.max.is_none_or(|m| strike <= m)
            && match (self.pct, spot.filter(|s| s.is_finite() && *s > 0.0)) {
                (Some((below, above)), Some(spot)) => {
                    strike >= spot * (1.0 - below / 100.0) - 1e-9
                        && strike <= spot * (1.0 + above / 100.0) + 1e-9
                }
                _ => true,
            }
    }
}

/// A `spread_pct` word: `[!]<lo>:<hi>` percent of the mid, inclusive, either
/// end empty; `!` keeps the outside.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SpreadBand {
    /// The least spread percent kept; none sets no floor.
    pub lo: Option<Decimal>,
    /// The greatest spread percent kept; none sets no ceiling.
    pub hi: Option<Decimal>,
    /// Whether the band keeps what lies outside `lo` and `hi`.
    pub outside: bool,
}

impl SpreadBand {
    /// Whether a spread of `pct` percent of the mid is kept.
    #[must_use]
    pub fn keeps(&self, pct: Decimal) -> bool {
        let inside = self.lo.is_none_or(|lo| pct >= lo) && self.hi.is_none_or(|hi| pct <= hi);
        inside != self.outside
    }
}

/// The cuts of a chain read that take a row's figures: `strike_sd` standard
/// deviations of the underlying (each `(expiry, root)`'s ATM `std_dev`) about
/// the spot, and `spread_pct`.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct ChainKeep {
    /// How many standard deviations about the spot a strike may be.
    pub strike_sd: Option<Decimal>,
    /// The `spread_pct` cut.
    pub spread: Option<SpreadBand>,
}

/// A period word as the vendor's finder names it, from `today`.
#[must_use]
pub fn period(
    word: &str,
    today: jiff::civil::Date,
) -> Option<(jiff::civil::Date, jiff::civil::Date)> {
    use jiff::civil::Date;
    let days = |n: i64| today.checked_add(jiff::Span::new().days(n)).ok();
    let month_end = |d: Date| d.last_of_month();
    Some(match word {
        "this_week" => (
            today,
            days(i64::from(7 - today.weekday().to_monday_one_offset()))?,
        ),
        "this_month" => (today, month_end(today)),
        "next_30_days" => (today, days(30)?),
        "next_45_days" => (today, days(45)?),
        "next_90_days" => (today, days(90)?),
        "next_month" => {
            let first = month_end(today)
                .checked_add(jiff::Span::new().days(1))
                .ok()?;
            (first, month_end(first))
        }
        "next_quarter" => {
            let q = (today.month() - 1) / 3;
            let (year, month) = if q == 3 {
                (today.year() + 1, 1)
            } else {
                (today.year(), q * 3 + 4)
            };
            let first = Date::new(year, month, 1).ok()?;
            (
                first,
                month_end(first.checked_add(jiff::Span::new().months(2)).ok()?),
            )
        }
        _ => return None,
    })
}

/// The `period` words a vendor's finder takes, as the refusal lists them.
pub const PERIODS: &str =
    "this_week, this_month, next_30_days, next_45_days, next_90_days, next_month, next_quarter";

/// The strikes kept when the ask names none, and the days ahead kept when it
/// names no expiry word.
const CHAIN_STRIKES: usize = 20;

const CHAIN_DAYS: i64 = 60;

/// [`ChainWindow`] off an ask's `words` at `now` (its `to_utc` where it names
/// one).
///
/// # Errors
/// A malformed word, or an `expiry*` word beside a `dte*` one, in the words a
/// `bad_ask` carries.
pub fn chain_window(
    words: &BTreeMap<String, String>,
    to_utc: Option<i64>,
    now: i64,
) -> Result<ChainWindow, String> {
    let word = |w: &str| words.get(w).map(String::as_str);
    let today = jiff::Timestamp::from_second(to_utc.unwrap_or(now))
        .map_err(|e| e.to_string())?
        .in_tz("America/New_York")
        .map_err(|e| e.to_string())?
        .date();
    let date = |w: &str| {
        word(w)
            .map(|d| {
                d.parse::<jiff::civil::Date>()
                    .map_err(|_| format!("{w} {d}: YYYY-MM-DD"))
            })
            .transpose()
    };
    let days = |w: &str| {
        word(w)
            .map(|d| {
                d.parse::<i64>()
                    .ok()
                    .filter(|n| (0..=3_660).contains(n))
                    .and_then(|n| today.checked_add(jiff::Span::new().days(n)).ok())
                    .ok_or_else(|| format!("{w} {d}: whole days, 0 or more"))
            })
            .transpose()
    };
    let (expiry, expiry_from, expiry_to) =
        (date("expiry")?, date("expiry_from")?, date("expiry_to")?);
    let (dte, dte_from, dte_to) = (days("dte")?, days("dte_from")?, days("dte_to")?);
    let dated = expiry.is_some() || expiry_from.is_some() || expiry_to.is_some();
    let counted = dte.is_some() || dte_from.is_some() || dte_to.is_some();
    if dated && counted {
        return Err("expiry words and dte words do not mix".into());
    }
    let period_word = word("period");
    if period_word.is_some() && (dated || counted) {
        return Err("period does not mix with expiry or dte words".into());
    }
    let (one, low, high) = if counted {
        (dte, dte_from, dte_to)
    } else {
        (expiry, expiry_from, expiry_to)
    };
    if one.is_some() && (low.is_some() || high.is_some()) {
        return Err("expiry (or dte) is one date; the _from and _to words a range".into());
    }
    let (from, to) = match (one, low, high) {
        _ if period_word.is_some() => {
            let w = period_word.unwrap_or_default();
            period(w, today).ok_or_else(|| format!("period {w}: one of {PERIODS}"))?
        }
        (Some(day), ..) => (day, day),
        (None, None, None) => (
            today,
            today
                .checked_add(jiff::Span::new().days(CHAIN_DAYS))
                .map_err(|e| e.to_string())?,
        ),
        (None, low, high) => (low.unwrap_or(today), high.unwrap_or(jiff::civil::Date::MAX)),
    };
    if from > to {
        return Err(format!("the window {from}..{to} is empty"));
    }
    let positive_decimal = |w: &str| {
        word(w)
            .map(|raw| {
                raw.parse::<Decimal>()
                    .ok()
                    .filter(|x| *x > Decimal::ZERO)
                    .ok_or_else(|| format!("{w} {raw}: a positive number"))
            })
            .transpose()
    };
    let strike_sd = positive_decimal("strike_sd")?;
    let strikes = match word("strikes") {
        None if strike_sd.is_some() => None,
        None => Some(CHAIN_STRIKES),
        Some("all") => None,
        Some(n) => Some(
            n.parse::<usize>()
                .map_err(|_| format!("strikes {n}: 0, a count or all"))?,
        ),
    };
    let positive = |w: &str| {
        word(w)
            .map(|raw| {
                raw.parse::<f64>()
                    .ok()
                    .filter(|x| x.is_finite() && *x > 0.0)
                    .ok_or_else(|| format!("{w} {raw}: a positive number"))
            })
            .transpose()
    };
    let percent = |raw: &str| {
        raw.parse::<f64>()
            .ok()
            .filter(|x| x.is_finite() && *x >= 0.0)
    };
    let pct = word("strike_pct")
        .map(|raw| {
            let (below, above) = raw.split_once(':').unwrap_or((raw, raw));
            percent(below)
                .zip(percent(above))
                .ok_or_else(|| format!("strike_pct {raw}: <percent> or <below>:<above>"))
        })
        .transpose()?;
    let band = StrikeBand {
        min: positive("strike_min")?,
        max: positive("strike_max")?,
        pct,
    };
    let spread = word("spread_pct")
        .map(|raw| {
            let bad = || format!("spread_pct {raw}: [!]<lo>:<hi> percent, either end empty");
            let (outside, range) = raw.strip_prefix('!').map_or((false, raw), |r| (true, r));
            let (lo, hi) = range.split_once(':').ok_or_else(bad)?;
            let end = |end: &str| -> Result<Option<Decimal>, String> {
                if end.is_empty() {
                    return Ok(None);
                }
                end.parse::<Decimal>().map(Some).map_err(|_| bad())
            };
            Ok::<_, String>(SpreadBand {
                lo: end(lo)?,
                hi: end(hi)?,
                outside,
            })
        })
        .transpose()?;
    let right = match word("right") {
        None => None,
        Some("call") => Some(OptionRight::Call),
        Some("put") => Some(OptionRight::Put),
        Some(r) => return Err(format!("right {r}: call or put")),
    };
    Ok(ChainWindow {
        from,
        to,
        root: word("root").map(str::to_uppercase),
        strikes,
        right,
        today,
        band,
        keep: ChainKeep { strike_sd, spread },
    })
}

/// A `strikes=0` body off a provider's own listing: no rows, `expiries` the
/// `listed` inside `window` (and its `root`), in `(expiry, root)` order.
#[must_use]
pub fn listing_body(
    underlying: &str,
    provider: ProviderId,
    spot: Option<rust_decimal::Decimal>,
    mut listed: Vec<taji_brokerage::chain::Expiry>,
    window: &ChainWindow,
    warnings: Vec<String>,
) -> Value {
    listed.retain(|e| {
        (window.from..=window.to).contains(&e.expiry)
            && window.root.as_ref().is_none_or(|root| *root == e.root)
    });
    listed.sort_by(|a, b| (a.expiry, &a.root).cmp(&(b.expiry, &b.root)));
    listed.dedup_by(|a, b| (a.expiry, &a.root) == (b.expiry, &b.root));
    let chain = taji_brokerage::chain::Chain {
        underlying: underlying.to_string(),
        provider,
        spot,
        ts: taji_brokerage::clock::now(),
        expiries: listed,
        rows: Vec::new(),
        warnings,
        feed: None,
    };
    serde_json::to_value(chain).unwrap_or_default()
}

/// Each `(label, group)`'s rows off `fetch`, at most four at once: a group's
/// error is a `warnings` line
/// `<label>: <error>`, the rest's rows kept.
///
/// # Errors
/// The first group's error where every group failed.
pub async fn per_expiry<T, R, F, Fut>(
    groups: Vec<(String, T)>,
    mut fetch: F,
) -> Result<(Vec<R>, Vec<String>), VendorError>
where
    F: FnMut(T) -> Fut,
    Fut: Future<Output = Result<Vec<R>, VendorError>>,
{
    use futures_util::StreamExt;
    let answers: Vec<(String, Result<_, VendorError>)> =
        futures_util::stream::iter(groups.into_iter().map(|(label, group)| {
            let fetched = fetch(group);
            async move { (label, fetched.await) }
        }))
        .buffered(4)
        .collect()
        .await;
    let (mut rows, mut warnings, mut first) = (Vec::new(), Vec::new(), None);
    let asked = answers.len();
    for (label, answer) in answers {
        match answer {
            Ok(got) => rows.extend(got),
            Err(e) => {
                warnings.push(format!("{label}: {e}"));
                first.get_or_insert(e);
            }
        }
    }
    match first {
        Some(e) if warnings.len() == asked => Err(e),
        _ => Ok((rows, warnings)),
    }
}

/// The `Chain` body of `rows` off `provider`: those inside `window` (its
/// `band` priced off `spot`), each expiry's `strikes` nearest `spot` (the first by strike, said, without one),
/// in (expiry, root, strike, right) order with `mid` derived, `expiries` off
/// what is kept; on `strikes=0` the expiries of every row inside the window
/// and no rows.
#[must_use]
pub fn chain_body(
    underlying: &str,
    provider: ProviderId,
    spot: Option<rust_decimal::Decimal>,
    rows: Vec<taji_brokerage::chain::ChainRow>,
    window: &ChainWindow,
    mut warnings: Vec<String>,
) -> Value {
    use taji_brokerage::chain::{Chain, roots_of};
    let mut rows: Vec<_> = windowed(rows, window, spot)
        .into_iter()
        .map(|r| stated_row(r.with_mid()))
        .collect();
    rows.dedup_by(|a, b| a.contract == b.contract);
    let listing = (window.strikes == Some(0)).then(|| {
        let expiries = Chain::expiries_of(&rows, window.today);
        rows.clear();
        expiries
    });
    match window.strikes {
        Some(0) => {}
        Some(n) => {
            if spot.is_none() && !rows.is_empty() {
                warnings.push(format!("no spot: the first {n} strikes of each expiry"));
            }
            rows = centred(rows, spot, n);
        }
        None if roots_of(underlying).len() > 1 => warnings.push(format!("slow on {underlying}")),
        None => {}
    }
    let expiries = listing.unwrap_or_else(|| Chain::expiries_of(&rows, window.today));
    if let (Some(root), true) = (&window.root, expiries.is_empty()) {
        warnings.push(format!(
            "{} lists no {root} on {underlying}",
            provider.wire()
        ));
    }
    if rows.len() > CHAIN_ROWS {
        warnings.push(format!(
            "{} rows: narrow with expiry, dte or strikes",
            rows.len()
        ));
    }
    let chain = Chain {
        underlying: underlying.to_string(),
        provider,
        spot,
        ts: taji_brokerage::clock::now(),
        expiries,
        rows,
        warnings,
        feed: None,
    };
    serde_json::to_value(chain).unwrap_or_default()
}

/// The rows inside `window`'s expiries, root, right and `band` (priced off
/// `spot`), in (expiry, root, strike, right) order: what [`centred`] counts.
#[must_use]
pub fn windowed(
    mut rows: Vec<ChainRow>,
    window: &ChainWindow,
    spot: Option<rust_decimal::Decimal>,
) -> Vec<ChainRow> {
    rows.retain(|r| {
        (window.from..=window.to).contains(&r.expiry)
            && window.root.as_ref().is_none_or(|root| *root == r.root)
            && window.right.is_none_or(|right| right == r.right)
            && r.strike
                .to_f64()
                .is_some_and(|k| window.band.keeps(k, spot.and_then(|s| s.to_f64())))
    });
    rows.sort_by(|a, b| {
        (a.expiry, &a.root, a.strike, a.right).cmp(&(b.expiry, &b.root, b.strike, b.right))
    });
    rows
}

/// Each `(expiry, root)`'s `n` strikes nearest `spot`, else its first `n`;
/// `rows` sorted by (expiry, root, strike).
#[must_use]
pub fn centred(
    rows: Vec<taji_brokerage::chain::ChainRow>,
    spot: Option<rust_decimal::Decimal>,
    n: usize,
) -> Vec<taji_brokerage::chain::ChainRow> {
    let mut kept = Vec::with_capacity(rows.len());
    for group in rows.chunk_by(|a, b| a.expiry == b.expiry && a.root == b.root) {
        let mut strikes: Vec<_> = group.iter().map(|r| r.strike).collect();
        strikes.dedup();
        if let Some(spot) = spot {
            strikes.sort_by_key(|s| ((*s - spot).abs(), *s));
        }
        strikes.truncate(n);
        kept.extend(
            group
                .iter()
                .filter(|r| strikes.contains(&r.strike))
                .cloned(),
        );
    }
    kept
}

/// A chain body past this many rows carries a `warnings` line.
const CHAIN_ROWS: usize = 500;

/// Taji's table under what a vendor states, the one place the two meet: a
/// chain's rows, a net's legs, the hub's `facts` and a run's search
/// members. An `instrument` or `search` row's `facts` stay the vendor's
/// alone. No instrument (a
/// continuous roll) is the vendor's alone.
#[must_use]
pub fn stated(instrument: Option<&Instrument>, vendor: Facts) -> Facts {
    instrument
        .map_or_else(Facts::default, Facts::table)
        .stated(vendor)
}

/// `row` with its facts [`stated`].
#[must_use]
pub fn stated_row(mut row: ChainRow) -> ChainRow {
    row.facts = stated(Some(&row.instrument()), row.facts);
    row
}
