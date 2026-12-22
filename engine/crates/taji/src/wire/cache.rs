//! `GET /read/data/cache` and `POST /verb/data/cache/set`: what this
//! device keeps, folded each call off the store's bar catalog, and how far back
//! the user wants each handle kept (`<state dir>/cache.json`). Nothing fills
//! toward a target yet: `fetch` grows a range.

use crate::wire::Code;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use taji_brokerage::{CostClass, InstrumentClass, Interval, ProviderId};
use taji_trading::ModelEvent;
use taji_trading::hub::grants::Grants;
use taji_trading::hub::store::{self, Provenance, Store};

use super::{Reply, Request, answers, coverage};
use crate::wire::ws::Stamper;

const TARGETS: &str = "cache.json";
/// A 1m series' regular session; the estimate ignores the extended one.
const MINUTES_PER_SESSION: u64 = 390;
/// Bytes a stored bar takes: `taji.duckdb`'s size over its rows after 100,000
/// minutes, 2026-10-20 (`bytes_per_row_is_measured`).
const BYTES_PER_ROW: u64 = 39;
/// Rows one history request answers, for the minutes estimate.
const ROWS_PER_REQUEST: u64 = 10_000;

/// `None` is "not this route".
#[must_use]
pub fn intercept(
    request: &Request,
    state: &Path,
    store: &Store,
    changes: &Stamper,
) -> Option<Reply> {
    let route = request.path.split('?').next().unwrap_or_default();
    let linked = crate::entitlements::link::data_providers();
    match (request.method.as_str(), route) {
        ("GET", "/read/data/cache") => Some(Reply::of(200, &read(&store.root, state, &linked))),
        ("POST", "/verb/data/cache/set") => {
            let reply = set(&request.body, &store.root, state, &linked);
            if reply.status == 200 && !is_dry(&request.body) {
                let _ = changes.send(ModelEvent::Changed {
                    path: "data/cache".into(),
                });
            }
            Some(reply)
        }
        _ => None,
    }
}

fn is_dry(body: &[u8]) -> bool {
    answers::ask::<Retention>(body).is_ok_and(|ask| ask.dry_run == Some(true))
}

fn held_series(root: &Path) -> Vec<Provenance> {
    store::list(root)
        .into_iter()
        .filter(|p| p.request().is_some())
        .collect()
}

/// `<class>/bars/<1m|5m|30m|D>`.
fn handle(p: &Provenance) -> Option<(String, InstrumentClass, Interval)> {
    let request = p.request()?;
    let class = request.item.class()?;
    Some((
        format!("{}/bars/{}", class.wire(), request.interval.wire()),
        class,
        request.interval,
    ))
}

fn targets(state: &Path) -> Value {
    fs::read_to_string(state.join(TARGETS))
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_else(|| json!({"rows": {}}))
}

/// The linked sources' earliest day for bars of `class` at `interval`.
fn reach_from(
    class: InstrumentClass,
    interval: Interval,
    linked: &[ProviderId],
    grants: &Grants,
) -> Option<String> {
    let granularity = match interval {
        Interval::Daily => coverage::Granularity::Daily,
        Interval::OneMinute => coverage::Granularity::OneMinute,
        _ => return None,
    };
    coverage::class_coverage(class, linked, grants, None)
        .rows
        .into_iter()
        .find(|row| row.product == "bars" && row.granularity == Some(granularity))
        .and_then(|row| row.from)
}

/// What this device keeps: one handle per class and interval of bars.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct Cache {
    pub rows: Vec<Handle>,
}

/// Whose copy a handle is; `mine` is this device's.
#[derive(Debug, Clone, Copy, Serialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Holder {
    Mine,
}

/// One handle this device holds a bar series under, folded over its symbols.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct Handle {
    /// `<class>/bars/<1m|5m|30m|1h|4h|D>`, the class of each held symbol.
    pub id: String,
    pub scope: Holder,
    /// How many symbols are held under the handle.
    pub symbols: usize,
    /// The widest span's first day over the symbols, `YYYY-MM-DD`.
    pub held_from: Option<String>,
    /// The widest span's last day over the symbols, `YYYY-MM-DD`.
    pub held_to: Option<String>,
    /// How far back the user wants it kept (`<state dir>/cache.json`), else `held_from`.
    pub target_from: Option<String>,
    /// The linked sources' earliest day for it (`data/coverage/<class>`), `null` where not measured.
    pub reach_from: Option<String>,
    /// The handle's interval tier.
    pub interval: String,
    /// Rows summed over the symbols' series.
    pub rows: usize,
}

/// `GET /read/data/cache`: one row per handle this device holds a bar series
/// under, the span and rows summed over its symbols.
#[must_use]
pub fn read(root: &Path, state: &Path, linked: &[ProviderId]) -> Cache {
    struct Fold {
        class: InstrumentClass,
        interval: Interval,
        symbols: BTreeSet<String>,
        from: i64,
        to: i64,
        rows: usize,
    }
    let mut folds: BTreeMap<String, Fold> = BTreeMap::new();
    for p in held_series(root) {
        let (Some((id, class, interval)), Some(request), Some((from, to))) =
            (handle(&p), p.request(), p.hull())
        else {
            continue;
        };
        let fold = folds.entry(id).or_insert(Fold {
            class,
            interval,
            symbols: BTreeSet::new(),
            from: i64::MAX,
            to: i64::MIN,
            rows: 0,
        });
        fold.symbols.insert(request.item.key());
        fold.from = fold.from.min(from);
        fold.to = fold.to.max(to);
        fold.rows += p.rows;
    }
    let targets = targets(state);
    let grants = Grants::load(state);
    let rows = folds
        .into_iter()
        .map(|(id, fold)| {
            let held_from = coverage::date(fold.from);
            Handle {
                scope: Holder::Mine,
                symbols: fold.symbols.len(),
                held_to: coverage::date(fold.to),
                target_from: targets["rows"][&id]["target_from"]
                    .as_str()
                    .map(String::from)
                    .or_else(|| held_from.clone()),
                reach_from: reach_from(fold.class, fold.interval, linked, &grants),
                interval: fold.interval.timeframe().to_string(),
                rows: fold.rows,
                held_from,
                id,
            }
        })
        .collect();
    Cache { rows }
}

/// Weekdays in `[from, to)`: holidays fall inside the estimate.
fn sessions(from: jiff::civil::Date, to: jiff::civil::Date) -> u64 {
    let mut day = from;
    let mut n = 0;
    while day < to {
        if !matches!(
            day.weekday(),
            jiff::civil::Weekday::Saturday | jiff::civil::Weekday::Sunday
        ) {
            n += 1;
        }
        day = day.tomorrow().unwrap_or(to);
    }
    n
}

/// How far back a handle is kept.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Retention {
    /// A handle's `id` off `data/cache`.
    pub id: String,
    /// The first day to keep, `YYYY-MM-DD`: not after the handle's `held_from`, not before its `reach_from`.
    pub target_from: String,
    /// Answer what reaching back to `target_from` would take and write nothing.
    #[serde(default)]
    pub dry_run: Option<bool>,
}

/// What reaching back to `target_from` would take, nothing written.
#[derive(Serialize, JsonSchema)]
pub struct RetentionQuote {
    /// The handle's `id`.
    pub id: String,
    /// The symbols the handle holds.
    pub symbols: u64,
    /// The weekdays from `target_from` to `held_from`; holidays fall inside the estimate.
    pub sessions: u64,
    /// `sessions` x `symbols` x the rows a session takes, at the measured bytes a stored row takes.
    pub bytes: u64,
    /// The slowest linked free source's requests to fetch that many rows; `null` where none is.
    pub minutes: Option<u64>,
}

/// What `data/cache/set` answered: the quote of a dry run, else the handle with its target written.
#[derive(Serialize, JsonSchema)]
#[serde(untagged)]
pub enum Retained {
    Quote(RetentionQuote),
    Held(Handle),
}

/// `POST /verb/data/cache/set`: dry, what reaching back to `target_from` would
/// take; wet, the target written.
#[must_use]
pub fn set(body: &[u8], root: &Path, state: &Path, linked: &[ProviderId]) -> Reply {
    let Retention {
        id,
        target_from,
        dry_run,
    } = match answers::ask(body) {
        Ok(ask) => ask,
        Err(refused) => return refused,
    };
    let Some(mut row) = (read(root, state, linked).rows.into_iter()).find(|row| row.id == id)
    else {
        return Reply::refusal(
            Code::Id,
            format!("no handle {id:?}; data/cache lists the held ones"),
        );
    };
    let Ok(target) = target_from.parse::<jiff::civil::Date>() else {
        return Reply::refusal(Code::TargetFrom, "target_from is YYYY-MM-DD");
    };
    let held_from = (row.held_from.as_deref())
        .and_then(|raw| raw.parse::<jiff::civil::Date>().ok())
        .unwrap_or(target);
    if target > held_from {
        return Reply::refusal(
            Code::TargetFrom,
            format!("target_from is after held_from {held_from}; nothing is dropped"),
        );
    }
    if let Some(reach) =
        (row.reach_from.as_deref()).and_then(|raw| raw.parse::<jiff::civil::Date>().ok())
        && target < reach
    {
        return Reply::refusal(
            Code::Reach,
            format!("the linked sources reach back to {reach}; target_from is before it"),
        );
    }
    if dry_run == Some(true) {
        let interval = (id.rsplit('/').next())
            .and_then(Interval::from_wire)
            .unwrap_or(Interval::Daily);
        let class = id
            .split('/')
            .next()
            .and_then(InstrumentClass::of_wire)
            .unwrap_or(InstrumentClass::Equity);
        let symbols = row.symbols as u64;
        let sessions = sessions(target, held_from);
        let per_session = if interval.is_intraday() {
            MINUTES_PER_SESSION * 60 / interval.timeframe().seconds().unsigned_abs()
        } else {
            1
        };
        let rows = sessions * symbols * per_session;
        let slowest = (taji_trading::hub::capped().into_iter())
            .filter(|(p, cap)| {
                linked.contains(p)
                    && cap.cost != CostClass::Metered
                    && cap.classes.contains(&class)
                    && cap.intervals_of(class).contains(&interval)
            })
            .map(|(_, cap)| u64::from(cap.rate_per_min))
            .min();
        return Reply::of(
            200,
            &Retained::Quote(RetentionQuote {
                id,
                symbols,
                sessions,
                bytes: rows * BYTES_PER_ROW,
                minutes: slowest.map(|rate| rows.div_ceil(rate * ROWS_PER_REQUEST)),
            }),
        );
    }
    let mut targets = targets(state);
    targets["rows"][&id] = json!({"target_from": target.to_string()});
    if let Err(e) = fs::write(
        state.join(TARGETS),
        serde_json::to_string_pretty(&targets).unwrap_or_default(),
    ) {
        return Reply::refusal(Code::Io, format!("cache.json: {e}"));
    }
    row.target_from = Some(target.to_string());
    Reply::of(200, &Retained::Held(row))
}

#[cfg(test)]
mod tests {
    use rust_decimal::Decimal;
    use taji_brokerage::{EquitySession, Interval};
    use taji_trading::hub::store::{Fetch, Series, Store};
    use taji_types::{Adjustment, OHLCV};

    /// [`super::BYTES_PER_ROW`] is what the store file takes a bar: the
    /// file's bytes over 100,000 minutes held.
    #[test]
    fn bytes_per_row_is_measured() {
        let tmp = tempfile::tempdir().expect("a temp store");
        let store = Store::new(tmp.path().to_path_buf());
        let (start, n) = (1_704_205_800_i64, 100_000_i64);
        let bars: Vec<OHLCV> = (0..n)
            .map(|i| {
                let price = rust_decimal::Decimal::new(18_000 + i % 997, 2);
                OHLCV {
                    time: start + i * 60,
                    open: price,
                    high: price + rust_decimal::Decimal::ONE,
                    low: price - rust_decimal::Decimal::ONE,
                    close: price,
                    volume: rust_decimal::Decimal::from(100 + i % 5_000),
                    vwap: None,
                    ..OHLCV::default()
                }
            })
            .collect();
        let end = start + n * 60;
        store
            .seed(
                &Series {
                    symbol: "AAPL".into(),
                    class: taji_brokerage::InstrumentClass::Equity,
                    interval: Interval::OneMinute,
                    adjustment: Adjustment::SplitSpinoff,
                    provider: taji_alpaca::provider(),
                    session: EquitySession::Extended,
                },
                &bars,
                (start, end),
                false,
                Fetch {
                    at_utc: end,
                    from: start,
                    to: end,
                    rows: bars.len(),
                    cost_usd: Decimal::ZERO,
                },
                None,
                None,
            )
            .expect("100,000 minutes");
        store.checkpoint().expect("the file written");
        let bytes = std::fs::metadata(tmp.path().join(taji_trading::hub::store::FILE))
            .expect("the store file")
            .len();
        let measured = bytes / u64::try_from(n).expect("rows");
        println!("{bytes} bytes, {measured} a row");
        assert!(
            (super::BYTES_PER_ROW / 2..=super::BYTES_PER_ROW * 2).contains(&measured),
            "{measured} bytes a row, BYTES_PER_ROW {}",
            super::BYTES_PER_ROW
        );
    }
}
