//! `contracts`: the dated option and futures contracts a vendor last listed,
//! a price-free list kept off answers already asked. A full chain answer at
//! now ([`full`]) replaces its (provider, underlying) options, and a narrower
//! one adds its rows, deleting none; every `get/search?contracts=<root>`
//! answer at now replaces that root's futures ([`keep`]). The one call made
//! for the list alone: a stock chart's bars subscription reads its full chain
//! ahead, once per underlying per New York date, on the bulk lane and free
//! providers only ([`prefetch`]). A text search reads them after `listings`
//! ([`found`]); a root's listing is answered from them while [`FRESH`] and
//! its earliest contract stands ([`listing`]). A row past its expiry (a New
//! York date before today's) is never answered.

use std::collections::HashMap;
use std::future::Future;
use std::sync::Arc;

use arrow::array::{ArrayRef, Date32Array, Int64Array, RecordBatch, StringArray};

use serde_json::{Value, json};
use taji_brokerage::chain::ChainRow;
use taji_brokerage::{
    DataProduct, Get, Instrument, InstrumentClass, Lane, Policy, ProviderId, ReadError, Subject,
};

use super::products::{self, Refused, Unit};
use super::source;
use super::store::{Paid, Store, db};
use super::{HistoryPlane, Hub};
pub use taji_plugin::vendor::read::front_only;
pub(super) use taji_plugin::vendor::read::today;

/// How long a root's futures listing answers before the vendor lists it again.
const FRESH: i64 = 7 * 86_400;

/// `vendor`'s answer to `ask` with the table kept: an unpinned root's listing
/// answered from it while fresh, else the vendor's answer, [`keep`]ed; a
/// root's listing either way [`dated`].
///
/// # Errors
/// The vendor's refusal.
pub(super) async fn through<F: Future<Output = Result<Value, Refused>>>(
    store: &Store,
    ask: &Unit,
    unpinned: bool,
    now: i64,
    vendor: impl FnOnce() -> F,
) -> Result<Value, Refused> {
    let mut body = match unpinned.then(|| listing(store, ask, now)).flatten() {
        Some(body) => body,
        None => {
            let body = vendor().await?;
            keep(store, ask, &body, now);
            body
        }
    };
    if root(ask, now).is_some() {
        dated(&mut body, now);
    }
    Ok(body)
}

/// Each dated row's `dte`: whole days from `now`'s New York date to its
/// `expiry`, as an option expiry's. Stamped on the answer, never kept.
fn dated(body: &mut Value, now: i64) {
    let Ok(today) = today(now).parse::<jiff::civil::Date>() else {
        return;
    };
    for row in body["rows"].as_array_mut().into_iter().flatten() {
        let days = row["expiry"]
            .as_str()
            .and_then(|expiry| expiry.parse::<jiff::civil::Date>().ok())
            .and_then(|expiry| today.until(expiry).ok())
            .map(|span| span.get_days());
        if let Some(days) = days {
            row["dte"] = json!(days);
        }
    }
}

/// The root a futures listing at now names (`contracts` its only word);
/// `None` for any other ask.
fn root(ask: &Unit, now: i64) -> Option<String> {
    let at_now = ask.from.is_none() && products::unit_at(ask, now).is_none();
    let only = ask.words.len() == 1;
    (products::lists(ask) && ask.class == InstrumentClass::Future && at_now && only)
        .then(|| ask.words.get("contracts"))
        .flatten()
        .map(|root| root.trim().to_uppercase())
}

/// The vendor's fresh answer to `ask` into the table: a chain's options, or a
/// root's listing; a stored answer (`source: cache`) and any other ask
/// change nothing. A failed write is one log line.
fn keep(store: &Store, ask: &Unit, body: &Value, now: i64) {
    let Some(provider) = body["provider"].as_str().map(str::to_string) else {
        return;
    };
    if body["source"] == "cache" {
        return;
    }
    let Some(kept) = kept_of(ask, body, now) else {
        return;
    };
    let landed = landed_at(body, now);
    let named = format!("{provider} {}", kept.underlying);
    let ended = named.clone();
    let wrote = stated(&kept.rows).and_then(|()| {
        db::write(
            &store.root,
            db::Applying::default(),
            move |c| written(c, &provider, &kept, landed),
            |_, ()| Ok(()),
            move |wrote| {
                if let Err(why) = wrote {
                    log::warn!("contracts: {ended} not kept: {why}");
                }
            },
        )
    });
    if let Err(why) = wrote {
        log::warn!("contracts: {named} not kept: {why}");
    }
}

/// What [`keep`] writes of a pull's answer, replayed in the transaction `c`: the
/// list has no pull of its own, and a reused answer never writes it again.
pub(super) fn replayed(
    c: &duckdb::Connection,
    provider: ProviderId,
    ask: &Unit,
    body: &Value,
    at: i64,
) -> Result<(), String> {
    let Some(kept) = kept_of(ask, body, at) else {
        return Ok(());
    };
    if let Err(why) = stated(&kept.rows) {
        log::warn!("contracts: {} not kept: {why}", kept.underlying);
        return Ok(());
    }
    written(c, provider.wire(), &kept, landed_at(body, at))
}

/// When `body`'s answer landed, which a pull logs and its replay stamps the same;
/// `now` for an answer that states none.
fn landed_at(body: &Value, now: i64) -> i64 {
    body["fetched_at_utc"].as_i64().unwrap_or(now)
}

/// A vendor answer's contracts, as the table takes them: replacing its
/// underlying's where `whole`, else added to them.
struct Kept {
    class: InstrumentClass,
    underlying: String,
    rows: Vec<Row>,
    whole: bool,
}

/// `body`'s contracts where `ask` lists some.
fn kept_of(ask: &Unit, body: &Value, now: i64) -> Option<Kept> {
    let chain = ask.product == DataProduct::Chains
        && ask.from.is_none()
        && products::unit_at(ask, now).is_none();
    let (class, underlying, rows) = if chain {
        let rows = serde_json::from_value::<Vec<ChainRow>>(body["rows"].clone()).ok()?;
        let underlying = body["underlying"].as_str()?;
        let rows = rows
            .into_iter()
            .map(|row| Row {
                contract: row.contract,
                expiry: Some(row.expiry.to_string()),
                strike: Some(row.strike.normalize().to_string()),
                right: serde_json::to_value(row.right)
                    .ok()
                    .and_then(|r| r.as_str().map(str::to_string)),
                multiplier: row.facts.multiplier.map(|m| m.normalize().to_string()),
                listed: None,
            })
            .collect();
        (InstrumentClass::Option, underlying.to_string(), rows)
    } else {
        let root = root(ask, now)?;
        let rows = body["rows"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|row| {
                Some(Row {
                    contract: row["symbol"].as_str()?.to_string(),
                    expiry: row["expiry"].as_str().map(str::to_string),
                    strike: None,
                    right: None,
                    multiplier: match &row["facts"]["multiplier"] {
                        Value::String(m) => Some(m.clone()),
                        Value::Number(m) => Some(m.to_string()),
                        _ => None,
                    },
                    listed: Some(row.to_string()),
                })
            })
            .collect();
        (InstrumentClass::Future, root, rows)
    };
    Some(Kept {
        class,
        underlying,
        rows,
        whole: !chain || full(ask),
    })
}

/// One contract as the table holds it.
struct Row {
    contract: String,
    expiry: Option<String>,
    strike: Option<String>,
    right: Option<String>,
    multiplier: Option<String>,
    listed: Option<String>,
}

/// Whether a chain ask names its underlying's whole list: no word but a
/// `dte_from`/`dte_to` window and `strikes=all`. Any other word narrows.
fn full(ask: &Unit) -> bool {
    ask.words.iter().all(|(word, value)| match word.as_str() {
        "dte_from" | "dte_to" => true,
        "strikes" => value == "all",
        _ => false,
    })
}

/// A strike or multiplier its column cannot carry exactly ([`db::PRICE`]) refused,
/// named, before DuckDB would round it.
fn stated(rows: &[Row]) -> Result<(), String> {
    for row in rows {
        for (name, figure) in [("strike", &row.strike), ("multiplier", &row.multiplier)] {
            if let Some(text) = figure
                && text
                    .parse()
                    .ok()
                    .and_then(|v| db::mantissa(v, db::PRICE))
                    .is_none()
            {
                return Err(format!(
                    "{}: {name} {text} is no store figure",
                    row.contract
                ));
            }
        }
    }
    Ok(())
}

/// `kept` into `provider`'s rows, as one appended batch: the rows it names
/// replace any of the same (provider, contract), and a whole list also
/// drops its underlying's others.
fn written(c: &duckdb::Connection, provider: &str, kept: &Kept, now: i64) -> Result<(), String> {
    if kept.whole {
        c.execute(
            "DELETE FROM contracts WHERE provider = ? AND class = ? AND underlying = ?",
            duckdb::params![provider, kept.class.wire(), kept.underlying],
        )
        .map_err(|e| e.to_string())?;
    }
    let batch = batch_of(provider, kept, now)?;
    if batch.num_rows() == 0 {
        return Ok(());
    }
    // Staged: the delete by the batch's keys is one statement, not a loop.
    c.execute_batch("CREATE OR REPLACE TEMP TABLE staged AS SELECT * FROM contracts WHERE false")
        .map_err(|e| e.to_string())?;
    db::append(c, "staged", batch)?;
    c.execute_batch(
        "DELETE FROM contracts USING staged
           WHERE contracts.provider = staged.provider AND contracts.contract = staged.contract;
         INSERT INTO contracts SELECT * FROM staged;
         DROP TABLE staged",
    )
    .map_err(|e| e.to_string())
}

/// `kept`'s rows as the table's columns in order, a contract named twice
/// held once (its last).
fn batch_of(provider: &str, kept: &Kept, now: i64) -> Result<RecordBatch, String> {
    let mut last = HashMap::new();
    for (i, row) in kept.rows.iter().enumerate() {
        last.insert(row.contract.as_str(), i);
    }
    let rows: Vec<&Row> = kept
        .rows
        .iter()
        .enumerate()
        .filter(|(i, row)| last[row.contract.as_str()] == *i)
        .map(|(_, row)| row)
        .collect();
    let n = rows.len();
    let epoch = jiff::civil::date(1970, 1, 1);
    let expiry = rows
        .iter()
        .map(|row| {
            row.expiry
                .as_deref()
                .map(|text| {
                    let date: jiff::civil::Date = text
                        .parse()
                        .map_err(|_| format!("{}: expiry {text} is no date", row.contract))?;
                    Ok(epoch.until(date).map_err(|e| e.to_string())?.get_days())
                })
                .transpose()
        })
        .collect::<Result<Vec<Option<i32>>, String>>()?;
    let figure = |of: fn(&Row) -> &Option<String>| {
        db::column(
            rows.iter()
                .map(|row| of(row).as_deref().and_then(|text| text.parse().ok())),
            db::PRICE,
        )
    };
    let text = |of: fn(&Row) -> Option<&str>| {
        Arc::new(StringArray::from_iter(rows.iter().map(|row| of(row)))) as ArrayRef
    };
    let all = |value: &str| Arc::new(StringArray::from(vec![value; n])) as ArrayRef;
    RecordBatch::try_from_iter([
        ("provider", all(provider)),
        ("underlying", all(&kept.underlying)),
        ("contract", text(|r| Some(&r.contract))),
        ("class", all(kept.class.wire())),
        ("expiry", Arc::new(Date32Array::from(expiry)) as ArrayRef),
        ("strike", Arc::new(figure(|r| &r.strike)) as ArrayRef),
        ("right", text(|r| r.right.as_deref())),
        (
            "multiplier",
            Arc::new(figure(|r| &r.multiplier)) as ArrayRef,
        ),
        (
            "fetched_utc",
            Arc::new(Int64Array::from(vec![now; n])) as ArrayRef,
        ),
        ("listed", text(|r| r.listed.as_deref())),
    ])
    .map_err(|e| e.to_string())
}

/// The words of a prefetch's chain: the Option chain pane's whole list
/// (`BUILDER_CHAIN`, `plugins/options/ui/model.ts`).
const PREFETCH: [(&str, &str); 3] = [("dte_from", "0"), ("dte_to", "900"), ("strikes", "all")];

/// `underlying`'s full chain at `now` read for its contracts and dropped: the
/// window's policy (free providers only) on the bulk lane, so it never takes
/// an interactive or live permit. Skipped where the first chain provider
/// already listed it on `now`'s New York date; a failure is one debug line.
pub(super) async fn prefetch(hub: &Hub, underlying: &Subject, now: i64) {
    let policy = Policy {
        lane: Lane::Bulk,
        ..Policy::default()
    };
    let g = Get {
        words: PREFETCH
            .iter()
            .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
            .collect(),
        ..Get::new(DataProduct::Chains, vec![underlying.clone()], now)
    };
    let first = hub
        .source(&g, source::span(&g), InstrumentClass::Option, &policy)
        .ok()
        .and_then(|order| order.first().copied());
    if first.is_some_and(|provider| listed_on(&hub.store, provider, &underlying.key(), now)) {
        return;
    }
    // Boxed: the read's nesting overflows a caller's `Send` check.
    let paid = Paid::default();
    let read = hub.fetch_at(&g, &policy, &paid, now);
    let refused = match futures_util::FutureExt::boxed(read).await {
        Ok(answer) => answer
            .missing
            .into_iter()
            .next()
            .map(|missing| missing.error),
        Err(why) => Some(why),
    };
    if let Some(why) = refused {
        log::debug!("contracts: {underlying} chain not prefetched: {why:?}");
    }
}

/// Whether `provider` listed `underlying`'s options on `now`'s New York date.
fn listed_on(store: &Store, provider: ProviderId, underlying: &str, now: i64) -> bool {
    let (provider, underlying) = (provider.wire().to_string(), underlying.to_string());
    let fetched: Option<i64> = db::read(&store.root, move |c| {
        c.query_row(
            "SELECT max(fetched_utc) FROM contracts
             WHERE provider = ? AND class = 'option' AND underlying = ?",
            duckdb::params![provider, underlying],
            |r| r.get(0),
        )
        .map_err(|e| e.to_string())
    })
    .unwrap_or_default();
    fetched.is_some_and(|at| today(at) == today(now))
}

/// A root's listing off the table: the newest-listing provider's rows on it,
/// none expired, undated (the root's continuous row) first then by expiry,
/// the first `limit`, stamped `cache`. `None` where the ask is no root's
/// listing at now, asks `refresh`, or the listing is older than [`FRESH`] or
/// holds a contract past its expiry.
pub(super) fn listing(store: &Store, ask: &Unit, now: i64) -> Option<Value> {
    let root = root(ask, now).filter(|_| !ask.refresh)?;
    let (today, limit) = (
        today(now),
        i64::try_from(ask.limit.unwrap_or(usize::MAX)).unwrap_or(i64::MAX),
    );
    let answer = db::read(&store.root, move |c| {
        let newest: Option<(String, i64, bool)> = c
            .query_row(
                "SELECT provider, min(fetched_utc), coalesce(min(expiry) < ?::DATE, false)
                 FROM contracts WHERE class = 'future' AND underlying = ?
                 GROUP BY provider ORDER BY min(fetched_utc) DESC LIMIT 1",
                duckdb::params![today, root],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .ok();
        let Some((provider, fetched, expired)) = newest else {
            return Ok(None);
        };
        if expired || now - fetched >= FRESH {
            return Ok(None);
        }
        let mut statement = c
            .prepare(
                "SELECT listed FROM contracts
                 WHERE provider = ? AND class = 'future' AND underlying = ? AND listed IS NOT NULL
                 ORDER BY expiry NULLS FIRST, contract LIMIT ?",
            )
            .map_err(|e| e.to_string())?;
        let rows = statement
            .query_map(duckdb::params![provider, root, limit], |r| {
                r.get::<_, String>(0)
            })
            .map_err(|e| e.to_string())?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| e.to_string())?;
        Ok(Some((provider, fetched, rows)))
    })
    .unwrap_or_else(|why| {
        log::warn!("contracts: {why}");
        None
    })?;
    let (provider, fetched, rows) = answer;
    let rows: Vec<Value> = rows
        .iter()
        .filter_map(|row| serde_json::from_str(row).ok())
        .collect();
    let body = json!({"rows": rows, "source": "cache", "fetched_at_utc": fetched});
    Some(products::stamped(
        body,
        ask,
        ProviderId::from_wire(&provider),
    ))
}

/// What a typed item trades as at an instant ([`trades_as`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TradesAs {
    /// The item asked.
    pub item: Subject,
    /// The instrument an order on `item` names.
    pub instrument: Instrument,
    /// Who stated it: the provider serving the caller's bars; `None` for an
    /// instrument, which trades as itself unread.
    pub provider: Option<ProviderId>,
    /// When to ask again (epoch s): the earlier of the item's next session
    /// open and the end of the statement's last New York date.
    pub fresh_until: i64,
}

/// What `item` trades as at `now`: an instrument itself, unread; a front
/// continuous future the contract whose `instrument` `policy.provider` (the
/// pin: the one serving the caller's bars), else the provider ranked first
/// for its live bars, states (a source's underlying, a mapping or the quoted
/// contract), else, where it states none
/// or one past its last date, the earliest contract its
/// `get/search?contracts=<root>` lists in the root's curated months and short
/// of its first notice ([`earliest_unexpired`]). A later rank (`NQ2!`, `NQ.c.1`)
/// is refused unread: only the front `1!` trades.
///
/// # Errors
/// [`ReadError::BadAsk`] for an item naming no single instrument or a later
/// rank; the ranking's refusal with nothing linked; the pinned `instrument`
/// read's refusal but a refusal of the item (which falls to the listing); the
/// listing's refusal, or [`ReadError::NotListed`] where it lists no unexpired
/// contract.
pub async fn trades_as(
    hub: &dyn HistoryPlane,
    item: &Subject,
    policy: &Policy,
    now: i64,
) -> Result<TradesAs, ReadError> {
    let bad = |reason: &str| ReadError::BadAsk {
        reason: format!("{item}: {reason}"),
    };
    let class = item.class().unwrap_or(InstrumentClass::Future);
    let opens = products::next_open(class, now);
    match item {
        Subject::Instrument(instrument) => {
            return Ok(TradesAs {
                item: item.clone(),
                instrument: instrument.clone(),
                provider: None,
                fresh_until: opens,
            });
        }
        Subject::Continuous { .. } => {}
        _ => return Err(bad("names no single instrument")),
    }
    front_only(item).map_err(|reason| ReadError::BadAsk { reason })?;
    let provider = match policy.provider {
        Some(provider) => provider,
        None => {
            let bars = Get::new(DataProduct::Bars, vec![item.clone()], now);
            let ranked = hub.source(&bars, products::Span::Live, class, policy)?;
            *ranked
                .first()
                .ok_or_else(|| source::unlinked(DataProduct::Bars, Some(class)))?
        }
    };
    let pinned = Policy {
        provider: Some(provider),
        ..*policy
    };
    let asked = Get {
        at: Some(now),
        ..Get::new(DataProduct::Instrument, vec![item.clone()], now)
    };
    let today = today(now);
    // Only a refusal of the item falls to the listing: a transient failure
    // is the caller's to re-ask, never the listing's answer held to the open.
    let stated = match super::read::sole_body(hub.fetch(&asked, &pinned, &Paid::default()).await) {
        Ok(body) => Some(body),
        Err(
            ReadError::BadAsk { .. } | ReadError::NotServed { .. } | ReadError::NotListed { .. },
        ) => None,
        Err(e) => return Err(e),
    };
    let stated = stated.and_then(|body| {
        let row = body["rows"].as_array()?.iter().find(|row| {
            row["until"]
                .as_str()
                .is_none_or(|until| until >= today.as_str())
        })?;
        Some((
            row["trades_as"].as_str()?.to_string(),
            row["until"].as_str().map(str::to_string),
        ))
    });
    let (instrument, until) = match stated {
        Some((trades_as, until)) => match trades_as.parse::<Subject>() {
            Ok(Subject::Instrument(instrument)) => (instrument, until),
            _ => {
                return Err(ReadError::Vendor {
                    provider,
                    reason: format!("{item} trades as no instrument ({trades_as})"),
                });
            }
        },
        None => {
            let root = taji_brokerage::data_request::future_root(&item.key())
                .ok_or_else(|| bad("names no root"))?
                .to_string();
            let listed = Get {
                class: Some(InstrumentClass::Future),
                words: [("contracts".to_string(), root.clone())].into(),
                at: Some(now),
                ..Get::new(DataProduct::Search, Vec::new(), now)
            };
            let body = super::read::sole_body(hub.fetch(&listed, &pinned, &Paid::default()).await)?;
            earliest_unexpired(&body, &root, now).ok_or_else(|| ReadError::NotListed {
                symbol: root.clone(),
                reason: format!("{} lists no contract of {root}", provider.wire()),
            })?
        }
    };
    let ends = until
        .and_then(|until| until.parse::<jiff::civil::Date>().ok())
        .and_then(|until| until.tomorrow().ok())
        .and_then(|day| day.in_tz("America/New_York").ok())
        .map_or(i64::MAX, |at| at.timestamp().as_second());
    Ok(TradesAs {
        item: item.clone(),
        instrument,
        provider: Some(provider),
        fresh_until: opens.min(ends),
    })
}

/// How long a roll re-read [`traded`] was refused waits to ask again, the
/// stated contract still streaming.
const REREAD_S: u64 = 60;

/// `run` on the contract `provider` says the continuous `item` trades as
/// ([`trades_as`] pinned to it), run afresh on the next contract each time a
/// re-read at the statement's `fresh_until` names another: how `item` streams
/// where `provider` refused it with `why` ([`TradingError::NoContinuous`]).
///
/// # Errors
/// `why` and the first read's refusal: [`Untraded::Unstated`] where the
/// provider states no contract, never guessed; [`Untraded::Unread`] where the
/// read failed for now.
///
/// [`TradingError::NoContinuous`]: crate::error::TradingError::NoContinuous
pub(super) async fn traded<T, F: Future<Output = T>>(
    hub: &std::sync::Weak<Hub>,
    item: &Subject,
    provider: ProviderId,
    why: &str,
    run: impl FnMut(Subject) -> F,
) -> Result<T, Untraded> {
    let read = || async {
        let plane = hub
            .upgrade()
            .ok_or_else(|| Untraded::Unread(format!("{why}; the hub closed")))?;
        let policy = Policy {
            provider: Some(provider),
            ..Policy::default()
        };
        trades_as(&*plane, item, &policy, plane.wall())
            .await
            .map_err(|e| {
                let said = format!("{why}; {}", super::reason(&e));
                match e {
                    ReadError::BadAsk { .. }
                    | ReadError::NotServed { .. }
                    | ReadError::NotListed { .. } => Untraded::Unstated(said),
                    _ => Untraded::Unread(said),
                }
            })
    };
    let wall = || hub.upgrade().map(|hub| hub.wall());
    rolled(item, read, wall, run).await
}

/// Why [`traded`] runs on no contract.
pub(super) enum Untraded {
    /// The provider states none: refused for good.
    Unstated(String),
    /// The statement's read failed for now (a vendor error, a rate limit, the
    /// provider unreachable): lapsed, for the caller to re-open.
    Unread(String),
}

impl std::fmt::Display for Untraded {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let (Self::Unstated(why) | Self::Unread(why)) = self;
        f.write_str(why)
    }
}

/// [`traded`] over its statement's `read` and the hub's `wall` clock.
async fn rolled<T, F, R, E>(
    item: &Subject,
    mut read: impl FnMut() -> R,
    wall: impl Fn() -> Option<i64>,
    mut run: impl FnMut(Subject) -> F,
) -> Result<T, E>
where
    F: Future<Output = T>,
    R: Future<Output = Result<TradesAs, E>>,
    E: std::fmt::Display,
{
    let mut held = read().await?;
    loop {
        let ran = run(Subject::Instrument(held.instrument.clone()));
        tokio::pin!(ran);
        loop {
            let wall = wall().unwrap_or(held.fresh_until);
            let wait = u64::try_from(held.fresh_until - wall).unwrap_or(0).max(1);
            tokio::select! {
                out = &mut ran => return Ok(out),
                () = tokio::time::sleep(std::time::Duration::from_secs(wait)) => {}
            }
            match read().await {
                Ok(next) if next.instrument != held.instrument => {
                    let to = Subject::Instrument(next.instrument.clone());
                    log::info!("{item} rolls to {to}");
                    held = next;
                    break;
                }
                Ok(next) => held = next,
                Err(e) => {
                    log::info!("{item}: roll re-read refused ({e}); asked again in {REREAD_S} s");
                    held.fresh_until = wall + i64::try_from(wait + REREAD_S).unwrap_or(0);
                }
            }
        }
    }
}

/// `root`'s dated contract with the earliest expiry in its
/// `get/search?contracts=<root>` body among those in its curated months
/// ([`super::listings::months`]; any month for a root not curated) still
/// held at `now`'s New York date, and its last such date: its expiry, else
/// the day before its stated `facts.first_notice` where that comes first, a
/// long past it standing for delivery; `None` where it lists none.
fn earliest_unexpired(
    listing: &Value,
    root: &str,
    now: i64,
) -> Option<(Instrument, Option<String>)> {
    let (today, months) = (today(now), super::listings::months(root));
    listing["rows"]
        .as_array()?
        .iter()
        .filter_map(|row| {
            let symbol = row["symbol"].as_str()?;
            let expiry = row["expiry"].as_str()?;
            let Ok(Subject::Instrument(instrument)) =
                Subject::of_row(InstrumentClass::Future, symbol)
            else {
                return None;
            };
            let noticed = row["facts"]["first_notice"]
                .as_str()
                .and_then(|day| day.parse::<jiff::civil::Date>().ok()?.yesterday().ok())
                .map(|day| day.to_string());
            let until = noticed.filter(|day| day.as_str() < expiry);
            let until = until.unwrap_or_else(|| expiry.to_string());
            let month = instrument.id().as_bytes().get(root.len()).copied();
            (taji_brokerage::data_request::future_root(symbol) == Some(root)
                && months
                    .is_none_or(|months| month.is_some_and(|m| months.as_bytes().contains(&m)))
                && until >= today)
                .then(|| (expiry.to_string(), until, instrument))
        })
        .min_by(|a, b| (&a.0, a.2.id()).cmp(&(&b.0, b.2.id())))
        .map(|(_, until, instrument)| (instrument, Some(until)))
}

/// `class`'s unexpired contracts holding `search` (case-blind), each once,
/// the exact contract first, then those starting with it, then by expiry and
/// contract; each `{symbol, underlying, provider, expiry}`, the first `limit`.
pub(super) fn found(
    store: &Store,
    class: InstrumentClass,
    search: &str,
    limit: usize,
    now: i64,
) -> Vec<Value> {
    let (search, today) = (super::listings::bare(search), today(now));
    let limit = i64::try_from(limit).unwrap_or(i64::MAX);
    db::read(&store.root, move |c| {
        let mut statement = c
            .prepare(
                "SELECT contract, underlying, provider, CAST(expiry AS VARCHAR) FROM contracts
                 WHERE class = ?1 AND (expiry IS NULL OR expiry >= ?2::DATE)
                   AND contains(upper(contract), ?3)
                 QUALIFY row_number() OVER (PARTITION BY contract ORDER BY fetched_utc DESC) = 1
                 ORDER BY upper(contract) <> ?3, NOT starts_with(upper(contract), ?3),
                          expiry, contract
                 LIMIT ?4",
            )
            .map_err(|e| e.to_string())?;
        let rows = statement
            .query_map(duckdb::params![class.wire(), today, search, limit], |r| {
                Ok(json!({
                    "symbol": r.get::<_, String>(0)?,
                    "underlying": r.get::<_, String>(1)?,
                    "provider": r.get::<_, String>(2)?,
                    "expiry": r.get::<_, Option<String>>(3)?,
                }))
            })
            .map_err(|e| e.to_string())?;
        rows.collect::<Result<Vec<_>, _>>()
            .map_err(|e| e.to_string())
    })
    .unwrap_or_else(|why| {
        log::warn!("contracts: {why}");
        Vec::new()
    })
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};

    use arrow::array::AsArray;
    use taji_brokerage::{Get, Policy, Rows};

    use super::*;

    /// 2026-03-18 16:00 UTC, two days before ES's March contract expires.
    const MAR_18: i64 = 1_773_849_600;
    const DAY: i64 = 86_400;

    /// Massive's SPX chain: two SPXW contracts expiring 2099-12-18; every
    /// other path as the shared fake answers it.
    fn spx_chain(line: &str) -> (u16, &'static str) {
        if line.contains("/v3/snapshot/options/") {
            (
                200,
                r#"{"results":[{"details":{"ticker":"O:SPXW991218C05000000","shares_per_contract":100}},{"details":{"ticker":"O:SPXW991218P05000000","shares_per_contract":100}}]}"#,
            )
        } else {
            super::super::tests::massive_products(line)
        }
    }

    fn symbols(batch: &RecordBatch) -> Vec<String> {
        batch
            .column_by_name("symbol")
            .unwrap()
            .as_string::<i32>()
            .iter()
            .map(|v| v.unwrap_or_default().to_string())
            .collect()
    }

    /// After one SPX chain answer, a search for one of its contracts is
    /// answered from `contracts`, the vendor unasked.
    #[test]
    fn a_chains_contract_is_found_without_the_vendor() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let (hub, seen) = super::super::tests::massive_hub_on(&rt, dir.path(), spx_chain);
        let chain = products::chain_ask(&"index:SPX".parse().unwrap(), "expiry=2099-12-18");
        let part = super::super::sole_part(rt.block_on(hub.fetch_cut(&chain, &Policy::default())))
            .expect("massive's chain");
        assert_eq!(part.count, 2, "{part:?}");
        hub.store.settled().expect("landed");
        let _ = seen.try_iter().count();
        let now = jiff::Timestamp::now().as_second();
        let g = Get {
            class: Some(InstrumentClass::Option),
            words: [("search".to_string(), "spxw991218c05000000".to_string())].into(),
            ..Get::new(DataProduct::Search, Vec::new(), now)
        };
        let answer = rt
            .block_on(hub.get(&g, &Policy::default(), now))
            .expect("an answer")
            .expect("no miss");
        let batch = answer
            .parts
            .into_iter()
            .find_map(|part| match part.rows {
                Rows::Batch(batch) => Some(batch),
                _ => None,
            })
            .expect("search rows");
        assert_eq!(symbols(&batch)[0], "SPXW991218C05000000");
        assert_eq!(
            batch
                .column_by_name("provider")
                .unwrap()
                .as_string::<i32>()
                .value(0),
            "massive"
        );
        assert_eq!(seen.try_iter().count(), 0, "no vendor call");
    }

    /// A chain's contracts come back on a rebuild off its pull: a reused chain
    /// writes none, so a search would answer less until the next session's.
    #[test]
    fn a_rebuild_finds_a_chains_contracts() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let (hub, _seen) = super::super::tests::massive_hub_on(&rt, dir.path(), spx_chain);
        let chain = products::chain_ask(&"index:SPX".parse().unwrap(), "expiry=2099-12-18");
        super::super::sole_part(rt.block_on(hub.fetch_cut(&chain, &Policy::default())))
            .expect("massive's chain");
        let now = jiff::Timestamp::now().as_second();
        let found_in = |store: &Store| found(store, InstrumentClass::Option, "SPXW991218", 10, now);
        hub.store.settled().expect("landed");
        assert_eq!(found_in(&hub.store).len(), 2);
        hub.store.checkpoint().expect("folded");
        let tmp = tempfile::tempdir().unwrap();
        std::fs::copy(hub.store.root.join("pulls.db"), tmp.path().join("pulls.db"))
            .expect("the log");
        let again = Store::new(tmp.path().to_path_buf());
        assert_eq!(found_in(&again), found_in(&hub.store));
    }

    /// Massive's SPX chain: one contract asked by its expiry, two (that one
    /// and a later put) asked whole. Dated 2036, inside a 3,660-day window.
    fn spx_full_and_narrow(line: &str) -> (u16, &'static str) {
        let options = line.contains("/v3/snapshot/options/");
        if options && line.contains("expiration_date.gte=2036-06-20&expiration_date.lte=2036-06-20")
        {
            (
                200,
                r#"{"results":[{"details":{"ticker":"O:SPXW360620C05000000","shares_per_contract":100}}]}"#,
            )
        } else if options {
            (
                200,
                r#"{"results":[{"details":{"ticker":"O:SPXW360620C05000000","shares_per_contract":100}},{"details":{"ticker":"O:SPXW360630P05000000","shares_per_contract":100}}]}"#,
            )
        } else {
            super::super::tests::massive_products(line)
        }
    }

    /// A narrowed chain answer landing after the full one keeps the full
    /// one's contracts: a search for one only the full answer held is
    /// answered from `contracts`, the vendor unasked.
    #[test]
    fn a_narrowed_chain_after_a_full_one_keeps_the_full_ones_contracts() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let (hub, seen) = super::super::tests::massive_hub_on(&rt, dir.path(), spx_full_and_narrow);
        for words in [
            "dte_from=0&dte_to=3660&strikes=all",
            "expiry=2036-06-20&strikes=5",
        ] {
            let ask = products::chain_ask(&"index:SPX".parse().unwrap(), words);
            super::super::sole_part(rt.block_on(hub.fetch_cut(&ask, &Policy::default())))
                .expect("massive's chain");
        }
        hub.store.settled().expect("landed");
        assert_eq!(seen.try_iter().count(), 2, "each chain asked the vendor");
        let now = jiff::Timestamp::now().as_second();
        let g = Get {
            class: Some(InstrumentClass::Option),
            words: [("search".to_string(), "spxw360630p05000000".to_string())].into(),
            ..Get::new(DataProduct::Search, Vec::new(), now)
        };
        let answer = rt
            .block_on(hub.get(&g, &Policy::default(), now))
            .expect("an answer")
            .expect("no miss");
        let batch = answer
            .parts
            .into_iter()
            .find_map(|part| match part.rows {
                Rows::Batch(batch) => Some(batch),
                _ => None,
            })
            .expect("search rows");
        assert_eq!(symbols(&batch)[0], "SPXW360630P05000000");
        assert_eq!(seen.try_iter().count(), 0, "no vendor call");
    }

    /// Massive's AAPL chain: one call 30 days out.
    fn aapl_chain(line: &str) -> (u16, &'static str) {
        if !line.contains("/v3/snapshot/options/AAPL") {
            return super::super::tests::massive_products(line);
        }
        let expiry = jiff::ZonedDateTime::now().date() + jiff::Span::new().days(30);
        let body = format!(
            r#"{{"results":[{{"details":{{"ticker":"O:AAPL{}C00200000","shares_per_contract":100}}}}]}}"#,
            expiry.strftime("%y%m%d")
        );
        (200, Box::leak(body.into_boxed_str()))
    }

    /// A prefetch is a bulk read, so its Python calls run on a worker lane of
    /// their own: a worker runs each lane's calls one at a time, and a Yahoo
    /// chain (a request per expiry) on the default lane held a chart's bars
    /// behind it.
    #[test]
    fn a_prefetchs_python_calls_leave_the_interactive_lane() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        let lanes = Arc::new(std::sync::Mutex::new(Vec::new()));
        let heard = lanes.clone();
        let worker = taji_python::Worker::fake(move |_, name, args| {
            if name == "page" && args[0] == "chain" {
                let lane = taji_python::BACKGROUND.try_with(|lane| *lane).ok();
                heard.lock().unwrap().push(lane);
            }
            Err(taji_python::CallError::Python("unanswered".into()))
        });
        let client = taji_yahoo::Client::stubbed(worker, "");
        let hub = super::super::tests::yahoo_hub(client, rt.handle().clone(), Store::temp());
        rt.block_on(hub.prefetch_chain(&"equity:AAPL".parse().unwrap()));
        assert_eq!(*lanes.lock().unwrap(), [Some("bulk")]);
    }

    /// A stock's prefetch asks its chain once per New York day however often
    /// it is asked (in flight or done), never for an index or a future, and
    /// leaves its contracts for a search the vendor never hears.
    #[test]
    fn a_stocks_chain_is_prefetched_once_a_day_and_searched_without_the_vendor() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let (hub, seen) = super::super::tests::massive_hub_on(&rt, dir.path(), aapl_chain);
        let aapl: Subject = "equity:AAPL".parse().unwrap();
        rt.block_on(async { tokio::join!(hub.prefetch_chain(&aapl), hub.prefetch_chain(&aapl)) });
        let chains: Vec<String> = seen.try_iter().collect();
        assert_eq!(chains.len(), 1, "{chains:?}");
        assert!(
            chains[0].contains("/v3/snapshot/options/AAPL"),
            "{chains:?}"
        );
        hub.store.settled().expect("landed");
        let now = jiff::Timestamp::now().as_second();
        let kept = found(&hub.store, InstrumentClass::Option, "AAPL", 10, now);
        let contract = kept.first().expect("the chain kept")["symbol"]
            .as_str()
            .unwrap()
            .to_string();
        for item in ["equity:AAPL", "index:SPX", "future:ESZ26"] {
            rt.block_on(hub.prefetch_chain(&item.parse().unwrap()));
        }
        assert_eq!(
            seen.try_iter().count(),
            0,
            "no second chain, none for an index or future"
        );
        let g = Get {
            class: Some(InstrumentClass::Option),
            words: [("search".to_string(), contract.to_lowercase())].into(),
            ..Get::new(DataProduct::Search, Vec::new(), now)
        };
        let answer = rt
            .block_on(hub.get(&g, &Policy::default(), now))
            .expect("an answer")
            .expect("no miss");
        let batch = answer
            .parts
            .into_iter()
            .find_map(|part| match part.rows {
                Rows::Batch(batch) => Some(batch),
                _ => None,
            })
            .expect("search rows");
        assert_eq!(symbols(&batch)[0], contract);
        assert_eq!(seen.try_iter().count(), 0, "no vendor call");
    }

    fn es_listing() -> Unit {
        Unit {
            product: DataProduct::Search,
            class: InstrumentClass::Future,
            asked: None,
            from: None,
            to: None,
            limit: None,
            words: [("contracts".to_string(), "ES".to_string())].into(),
            refresh: false,
        }
    }

    /// The listing a stub vendor answers, counting each call: the
    /// continuous row, then March and June 2026.
    async fn listed(store: &Store, now: i64, calls: &AtomicUsize) -> Value {
        let body = through(store, &es_listing(), true, now, || async {
            calls.fetch_add(1, SeqCst);
            Ok(json!({
                "provider": "tradestation",
                "source": "tradestation",
                "rows": [
                    {"symbol": "ESM26", "expiry": "2026-06-18", "facts": {"multiplier": "50"}},
                    {"symbol": "@ES", "tradable": false, "expiry": null, "facts": {}},
                    {"symbol": "ESH26", "expiry": "2026-03-20", "facts": {"multiplier": "50"}},
                ],
            }))
        })
        .await
        .expect("the listing");
        store.settled().expect("landed");
        body
    }

    /// A second `contracts=ES` listing inside 7 days asks no vendor and
    /// answers the vendor's rows, the continuous one first; at 7 days, or
    /// once the front contract expired, the vendor lists it again.
    #[tokio::test]
    async fn a_roots_listing_is_kept_seven_days_or_until_its_front_expires() {
        crate::hub::plugin::seeded();
        let tmp = tempfile::tempdir().unwrap();
        let store = Store::new(tmp.path().to_path_buf());
        let calls = AtomicUsize::new(0);
        listed(&store, MAR_18 - 5 * DAY, &calls).await;
        let kept = listed(&store, MAR_18, &calls).await;
        assert_eq!(calls.load(SeqCst), 1, "the second listing asked no vendor");
        let symbols: Vec<&str> = kept["rows"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|row| row["symbol"].as_str())
            .collect();
        assert_eq!(symbols, ["@ES", "ESH26", "ESM26"]);
        assert_eq!(
            (&kept["source"], &kept["provider"]),
            (&json!("cache"), &json!("tradestation"))
        );
        listed(&store, MAR_18 + 2 * DAY, &calls).await;
        assert_eq!(calls.load(SeqCst), 2, "seven days on, listed again");
        listed(&store, MAR_18 + 3 * DAY, &calls).await;
        assert_eq!(calls.load(SeqCst), 3, "ESH26 expired: listed again");
        let refreshed = Unit {
            refresh: true,
            ..es_listing()
        };
        let asked = AtomicUsize::new(0);
        through(&store, &refreshed, true, MAR_18 + 3 * DAY, || async {
            asked.fetch_add(1, SeqCst);
            Ok(json!({"provider": "tradestation", "rows": []}))
        })
        .await
        .unwrap();
        assert_eq!(asked.load(SeqCst), 1, "refresh asks the vendor");
    }

    /// A root's dated contracts carry `dte`, whole days from the New York
    /// date to the expiry, off the vendor and off the table alike; the
    /// continuous row none.
    #[tokio::test]
    async fn a_roots_dated_contracts_carry_days_to_expiry() {
        let tmp = tempfile::tempdir().unwrap();
        let store = Store::new(tmp.path().to_path_buf());
        let calls = AtomicUsize::new(0);
        for at in [MAR_18, MAR_18 + DAY] {
            let body = listed(&store, at, &calls).await;
            let dte: Vec<(&str, &Value)> = body["rows"]
                .as_array()
                .unwrap()
                .iter()
                .map(|row| (row["symbol"].as_str().unwrap(), &row["dte"]))
                .collect();
            let shift = (at - MAR_18) / DAY;
            let (h, m) = (json!(2 - shift), json!(92 - shift));
            let mut want = vec![("ESM26", &m), ("@ES", &Value::Null), ("ESH26", &h)];
            if body["source"] == "cache" {
                want = vec![want[1], want[2], want[0]];
            }
            assert_eq!(dte, want, "{body}");
        }
        assert_eq!(calls.load(SeqCst), 1, "the second off the table");
    }

    /// A contract past its expiry is never answered, by search or listing.
    #[tokio::test]
    async fn an_expired_contract_is_never_answered() {
        let tmp = tempfile::tempdir().unwrap();
        let store = Store::new(tmp.path().to_path_buf());
        let calls = AtomicUsize::new(0);
        listed(&store, MAR_18, &calls).await;
        let found = |now| {
            found(&store, InstrumentClass::Future, "es", 10, now)
                .iter()
                .filter_map(|row| row["symbol"].as_str().map(str::to_string))
                .collect::<Vec<_>>()
        };
        assert_eq!(found(MAR_18), ["ESH26", "ESM26", "@ES"]);
        let after = MAR_18 + 3 * DAY;
        assert_eq!(found(after), ["ESM26", "@ES"]);
        assert!(listing(&store, &es_listing(), after).is_none());
    }

    /// NQ's listing on 2026-03-18: H26 expired on the 13th (a hand-kept row; a
    /// listing never answers one), M26 expires that day, U26 and Z26 later,
    /// unsorted, beside MNQ's and the continuous row.
    fn nq_listing() -> Value {
        json!({"rows": [
            {"symbol": "@NQ", "expiry": null, "tradable": false},
            {"symbol": "NQZ26", "expiry": "2026-12-18"},
            {"symbol": "NQH26", "expiry": "2026-03-13"},
            {"symbol": "MNQH26", "expiry": "2026-03-18"},
            {"symbol": "NQU26", "expiry": "2026-09-18"},
            {"symbol": "NQM26", "expiry": "2026-03-18"},
        ]})
    }

    /// A plane ranking `ranked` first for bars (none: nothing linked),
    /// answering an instrument read `stated` and a listing [`nq_listing`],
    /// each read noted with the provider it was pinned to.
    struct Stated {
        ranked: Vec<ProviderId>,
        stated: Result<Value, ReadError>,
        asked: std::sync::Mutex<Vec<(DataProduct, Option<ProviderId>)>>,
    }

    impl Stated {
        fn new(stated: Value) -> Self {
            Self {
                ranked: vec![taji_schwab::provider(), taji_tradestation::provider()],
                stated: Ok(stated),
                asked: Default::default(),
            }
        }

        fn asked(&self) -> Vec<(DataProduct, Option<ProviderId>)> {
            self.asked.lock().unwrap().clone()
        }
    }

    #[async_trait::async_trait]
    impl HistoryPlane for Stated {
        fn source(
            &self,
            _: &Get,
            _: products::Span,
            class: InstrumentClass,
            _: &Policy,
        ) -> Result<Vec<ProviderId>, ReadError> {
            if self.ranked.is_empty() {
                return Err(source::unlinked(DataProduct::Bars, Some(class)));
            }
            Ok(self.ranked.clone())
        }

        async fn fetch(
            &self,
            g: &Get,
            policy: &Policy,
            _: &Paid,
        ) -> Result<taji_brokerage::Answer, ReadError> {
            self.asked
                .lock()
                .unwrap()
                .push((g.product, policy.provider));
            let body = match g.product {
                DataProduct::Instrument => self.stated.clone()?,
                _ => nq_listing(),
            };
            Ok(crate::hub::native_answer(g, &body))
        }
    }

    fn at_nq(trades_as: Value, until: Value) -> Value {
        json!({"rows": [{"symbol": "@NQ", "trades_as": trades_as, "until": until}]})
    }

    /// `item` read off `plane` at `now`, the bars pinned to `pinned`.
    async fn traded_at(
        plane: &Stated,
        item: &str,
        pinned: Option<ProviderId>,
        now: i64,
    ) -> Result<TradesAs, ReadError> {
        let policy = Policy {
            provider: pinned,
            ..Policy::default()
        };
        trades_as(plane, &item.parse().unwrap(), &policy, now).await
    }

    async fn traded(
        plane: &Stated,
        item: &str,
        pinned: Option<ProviderId>,
    ) -> Result<TradesAs, ReadError> {
        traded_at(plane, item, pinned, MAR_18).await
    }

    /// 18:00 New York on 2026-03-18 (EDT), Globex's next open after `MAR_18`.
    const MAR_18_OPEN: i64 = MAR_18 + 6 * 3_600;

    /// The contract the provider states wins over the listing, unlisted, and
    /// holds to the next Globex open.
    #[tokio::test]
    async fn a_stated_contract_wins_and_holds_to_the_next_open() {
        let plane = Stated::new(at_nq(json!("future:NQU26"), json!("2026-09-18")));
        let traded = traded(&plane, "continuous:@NQ", None)
            .await
            .expect("stated");
        assert_eq!(traded.instrument.id(), "NQU26");
        assert_eq!(traded.fresh_until, MAR_18_OPEN);
        assert_eq!(
            products::next_open(InstrumentClass::Future, MAR_18),
            MAR_18_OPEN
        );
        assert_eq!(
            plane.asked(),
            [(DataProduct::Instrument, Some(taji_schwab::provider()))]
        );
    }

    /// A statement past its last New York date, or none, falls to the
    /// earliest unexpired contract the listing names.
    #[tokio::test]
    async fn a_statement_past_its_last_day_falls_to_the_listing() {
        for stated in [
            at_nq(json!("future:NQH26"), json!("2026-03-13")),
            at_nq(Value::Null, Value::Null),
        ] {
            let plane = Stated::new(stated);
            let traded = traded(&plane, "continuous:NQ1!", None)
                .await
                .expect("listed");
            assert_eq!(traded.instrument.id(), "NQM26");
            assert_eq!(plane.asked().len(), 2, "the instrument, then the listing");
        }
    }

    /// A transient failure of the pinned `instrument` read is the caller's to
    /// re-ask: it propagates, the listing unread; a refusal of the item falls
    /// to the listing.
    #[tokio::test]
    async fn a_transient_instrument_failure_propagates_unlisted() {
        let failing = |refused| Stated {
            stated: Err(refused),
            ..Stated::new(Value::Null)
        };
        let vendor = ReadError::Vendor {
            provider: taji_schwab::provider(),
            reason: "502".into(),
        };
        let plane = failing(vendor.clone());
        assert_eq!(traded(&plane, "continuous:@NQ", None).await, Err(vendor));
        assert_eq!(
            plane.asked(),
            [(DataProduct::Instrument, Some(taji_schwab::provider()))]
        );
        let refused = failing(ReadError::BadAsk {
            reason: "no such".into(),
        });
        let listed = traded(&refused, "continuous:@NQ", None).await.unwrap();
        assert_eq!(
            (listed.instrument.id(), refused.asked().len()),
            ("NQM26".into(), 2)
        );
    }

    /// The pinned provider (the one drawing the caller's bars) is the one
    /// read and stated; with none, the one ranked first for its live bars.
    #[tokio::test]
    async fn a_pinned_provider_is_honoured_over_the_ranking() {
        let plane = Stated::new(at_nq(json!("future:NQM26"), json!("2026-03-18")));
        let pinned = traded(&plane, "continuous:NQ.c.0", Some(taji_yahoo::provider()))
            .await
            .unwrap();
        let ranked = traded(&plane, "continuous:NQ.c.0", None).await.unwrap();
        assert_eq!(
            (pinned.provider, ranked.provider),
            (Some(taji_yahoo::provider()), Some(taji_schwab::provider()))
        );
        let asked: Vec<_> = plane.asked().into_iter().map(|(_, p)| p).collect();
        assert_eq!(
            asked,
            [Some(taji_yahoo::provider()), Some(taji_schwab::provider())]
        );
    }

    /// A later rank, or an item naming no single instrument, is refused
    /// without a read; a dated contract trades as itself, unread and
    /// unranked, with no futures bars provider linked.
    #[tokio::test]
    async fn only_the_front_rank_reads_and_a_contract_is_itself() {
        let plane = Stated::new(at_nq(json!("future:NQM26"), Value::Null));
        for refused in ["continuous:NQ2!", "continuous:NQ.c.1", "parent:NQ.FUT"] {
            let why = traded(&plane, refused, None).await;
            assert!(
                matches!(why, Err(ReadError::BadAsk { .. })),
                "{refused}: {why:?}"
            );
        }
        assert_eq!(plane.asked(), []);
        let unlinked = Stated {
            ranked: Vec::new(),
            ..Stated::new(Value::Null)
        };
        let itself = traded(&unlinked, "future:NQZ26", None).await.unwrap();
        assert_eq!(
            (itself.instrument.id(), itself.provider),
            ("NQZ26".into(), None)
        );
        assert_eq!(unlinked.asked(), []);
    }

    /// A statement whose last day ends before the next open is fresh only to
    /// that day's end: Saturday's, before Sunday's 18:00 open.
    #[tokio::test]
    async fn a_statement_is_fresh_to_the_earlier_of_its_end_and_the_next_open() {
        let saturday = MAR_18 + 3 * DAY;
        let plane = Stated::new(at_nq(json!("future:NQM26"), json!("2026-03-21")));
        let traded = traded_at(&plane, "continuous:@NQ", None, saturday)
            .await
            .unwrap();
        let sunday_midnight = 1_774_152_000;
        assert_eq!(traded.fresh_until, sunday_midnight);
        assert!(products::next_open(InstrumentClass::Future, saturday) > sunday_midnight);
    }

    /// The earliest unexpired contract of the root: one expiring today still,
    /// the next once its New York date passes; none once all have.
    #[test]
    fn the_earliest_unexpired_contract_rolls_once_it_expires() {
        let at = |root, now| {
            earliest_unexpired(&nq_listing(), root, now).map(|(i, until)| (i.id(), until))
        };
        assert_eq!(
            at("NQ", MAR_18),
            Some(("NQM26".into(), Some("2026-03-18".into())))
        );
        assert_eq!(
            at("NQ", MAR_18 + DAY),
            Some(("NQU26".into(), Some("2026-09-18".into())))
        );
        assert_eq!(at("NQ", MAR_18 + 400 * DAY), None, "every contract expired");
        assert_eq!(at("ES", MAR_18), None, "another root's");
    }

    /// A root's earliest contract is one in its curated months not yet at
    /// its first notice, through the day before it: gold skips a serial
    /// month and one in delivery.
    #[test]
    fn the_earliest_contract_is_an_active_month_before_first_notice() {
        let listing = json!({"rows": [
            {"symbol": "@GC", "expiry": null},
            {"symbol": "GCH26", "expiry": "2026-03-27", "facts": {"first_notice": "2026-02-27"}},
            {"symbol": "GCJ26", "expiry": "2026-04-28", "facts": {"first_notice": "2026-03-31"}},
            {"symbol": "GCK26", "expiry": "2026-05-27", "facts": {"first_notice": "2026-04-30"}},
            {"symbol": "GCM26", "expiry": "2026-06-26"},
        ]});
        let at = |now| earliest_unexpired(&listing, "GC", now).map(|(i, until)| (i.id(), until));
        assert_eq!(
            at(MAR_18),
            Some(("GCJ26".into(), Some("2026-03-30".into())))
        );
        assert_eq!(
            at(MAR_18 + 13 * DAY),
            Some(("GCM26".into(), Some("2026-06-26".into()))),
            "at GCJ26's first notice, past the serial GCK26"
        );
    }

    /// A strike its column cannot carry exactly is refused, named, not rounded.
    #[test]
    fn a_strike_past_nine_places_is_refused() {
        let tmp = tempfile::tempdir().unwrap();
        let store = Store::new(tmp.path().to_path_buf());
        let row = |strike: &str| Row {
            contract: "SPY   240119C00470000".into(),
            expiry: Some("2024-01-19".into()),
            strike: Some(strike.into()),
            right: Some("call".into()),
            multiplier: None,
            listed: None,
        };
        let put = |strike| {
            let kept = Kept {
                class: InstrumentClass::Option,
                underlying: "SPY".into(),
                rows: vec![row(strike)],
                whole: true,
            };
            stated(&kept.rows).and_then(|()| {
                db::write_sync(
                    &store.root,
                    db::Applying::default(),
                    move |c| written(c, "schwab", &kept, 0),
                    |_, ()| Ok(()),
                )
            })
        };
        assert_eq!(put("470.987654321"), Ok(()));
        let refused = put("470.9876543211").expect_err("ten places");
        assert!(refused.contains("strike 470.9876543211"), "{refused}");
    }

    fn option_row(n: usize) -> Row {
        Row {
            contract: format!("SPY   301219C{n:08}"),
            expiry: Some("2030-12-19".into()),
            strike: Some((n / 1000).to_string()),
            right: Some("call".into()),
            multiplier: Some("100".into()),
            listed: None,
        }
    }

    fn put_rows(store: &Store, rows: Vec<Row>, whole: bool, at: i64) {
        let kept = Kept {
            class: InstrumentClass::Option,
            underlying: "SPY".into(),
            rows,
            whole,
        };
        db::write_sync(
            &store.root,
            db::Applying::default(),
            move |c| written(c, "massive", &kept, at),
            |_, ()| Ok(()),
        )
        .expect("written");
    }

    fn held(store: &Store) -> Vec<(String, i64)> {
        db::read(&store.root, |c| {
            let mut s = c
                .prepare("SELECT contract, fetched_utc FROM contracts ORDER BY contract")
                .map_err(|e| e.to_string())?;
            s.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
                .map_err(|e| e.to_string())?
                .collect::<Result<_, _>>()
                .map_err(|e| e.to_string())
        })
        .expect("read")
    }

    /// A chain the size of SPY's lands in under a second: its write holds
    /// the store's one writer, and every read waits behind it.
    #[test]
    fn a_spy_sized_chain_is_written_in_under_a_second() {
        let tmp = tempfile::tempdir().unwrap();
        let store = Store::new(tmp.path().to_path_buf());
        let rows: Vec<Row> = (0..10_000).map(option_row).collect();
        let begun = std::time::Instant::now();
        put_rows(&store, rows, true, 1);
        let took = begun.elapsed();
        eprintln!("contracts write: {took:?}");
        assert!(took.as_millis() < 1_000, "{took:?}");
        assert_eq!(held(&store).len(), 10_000);
    }

    /// An answer's contracts are stamped when it landed, the instant its pull logs
    /// and a rebuild stamps, not when the read began.
    #[test]
    fn a_listing_is_kept_at_the_instant_it_landed() {
        let tmp = tempfile::tempdir().unwrap();
        let store = Store::new(tmp.path().to_path_buf());
        let now = 1_000;
        let unit = Unit {
            product: DataProduct::Search,
            class: InstrumentClass::Future,
            asked: None,
            from: None,
            to: Some(now),
            limit: None,
            words: [("contracts".to_string(), "MNQ".to_string())].into(),
            refresh: false,
        };
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(through(&store, &unit, true, now, || async {
            Ok(json!({"provider": "databento", "source": "databento",
                      "fetched_at_utc": now + 1,
                      "rows": [{"symbol": "MNQZ6", "expiry": "2099-12-18",
                                "facts": {"multiplier": "2"}}]}))
        }))
        .expect("the listing");
        store.settled().expect("landed");
        assert_eq!(held(&store), [("MNQZ6".to_string(), now + 1)]);
    }

    /// A partial write replaces the rows it names and keeps the others; a
    /// whole one drops those the new chain lacks; a contract repeated in one
    /// answer is kept once.
    #[test]
    fn a_partial_write_replaces_by_key_and_a_whole_one_replaces_the_chain() {
        let tmp = tempfile::tempdir().unwrap();
        let store = Store::new(tmp.path().to_path_buf());
        let name = |n| option_row(n).contract;
        put_rows(&store, (1..=3).map(option_row).collect(), true, 1);
        put_rows(&store, vec![option_row(2), option_row(4)], false, 2);
        assert_eq!(
            held(&store),
            [(name(1), 1), (name(2), 2), (name(3), 1), (name(4), 2)]
        );
        put_rows(&store, vec![option_row(3), option_row(3)], true, 3);
        assert_eq!(held(&store), [(name(3), 3)]);
    }

    /// A substituted stream runs on its stated contract, keeps running where
    /// the re-read at `fresh_until` names the same one, and re-opens on the
    /// next where it names another; no statement is the refusal, nothing run.
    #[tokio::test(start_paused = true)]
    async fn a_substituted_stream_reopens_on_the_next_contract() {
        let item: Subject = "continuous:@NQ".parse().unwrap();
        let future = |year, month| Instrument::Future {
            root: "NQ".into(),
            year,
            month,
        };
        let stated = |instrument, fresh_until| TradesAs {
            item: item.clone(),
            instrument,
            provider: Some(taji_ibkr::provider()),
            fresh_until,
        };
        let reads = std::sync::Mutex::new(std::collections::VecDeque::from([
            stated(future(2026, 12), 100),
            stated(future(2026, 12), 200),
            stated(future(2027, 3), 10_000),
        ]));
        let start = tokio::time::Instant::now();
        let wall = || i64::try_from(start.elapsed().as_secs()).ok();
        let ran = std::sync::Mutex::new(Vec::new());
        let ended = rolled(
            &item,
            || {
                let next = reads
                    .lock()
                    .unwrap()
                    .pop_front()
                    .ok_or("unread".to_string());
                async move { next }
            },
            wall,
            |contract| {
                ran.lock().unwrap().push((contract.clone(), wall()));
                async move {
                    if contract.key() == "NQH27" {
                        return contract;
                    }
                    std::future::pending().await
                }
            },
        )
        .await;
        assert_eq!(ended.map(|c| c.key()), Ok("NQH27".to_string()));
        let ran: Vec<_> = (ran.lock().unwrap().iter())
            .map(|(c, at)| (c.key(), *at))
            .collect();
        assert_eq!(
            ran,
            [("NQZ26".into(), Some(0)), ("NQH27".into(), Some(200))]
        );
        let refused = rolled(
            &item,
            || async { Err::<TradesAs, _>("no contract".to_string()) },
            wall,
            |_| async { panic!("nothing runs without a statement") },
        )
        .await;
        assert_eq!(refused, Err("no contract".into()));
    }
}
