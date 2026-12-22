//! `<root>/catalog.db`, what the store holds: one table per product with its
//! coverage, and `applied`, the pulls taken in. Derived: an open applies every
//! pull not in `applied` before the first read ([`replay`]), and the file is
//! rebuilt from the log ([`super::pulls`]) beside the rows that stand
//! ([`standing`]). A dataset's newest fetch and the vendor words it was answered
//! in are its pulls' ([`super::pulled`]).

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::{Mutex, PoisonError};

use rusqlite::{Connection, OptionalExtension, params};
use rust_decimal::Decimal;
use serde_json::{Value, json};
use taji_brokerage::{
    DataProduct, DataRequest, EquitySession, InstrumentClass, Interval, ProviderId, Subject,
};
use taji_types::{Adjustment, OHLCV, Timeframe};

use super::ChainWrite;
use super::bars::{self, parses};
use super::layout::{self, adjustment_of, dataset_id};
use super::ledger::{Custom, Origin, Provenance, merged};
use super::pulls::{Logged, Pulls};
use super::{
    Piece, ProductKey, Series, key_tail, now_row, piece_catalog, piece_rows, product_id,
    range_rows, union,
};
use crate::hub::products::{Replayed, replayed};
use crate::hub::{HistoryAsk, pull_piece, raw, union_over};
use crate::hub::{assets, contracts};

/// The catalog's file under the store's root.
pub const FILE: &str = "catalog.db";

const SCHEMA_SQL: &str = include_str!("catalog.sql");

/// Pulls to a transaction, and to a log line, on an open. A test replays a few
/// chunks: each pull's rows commit on their own, a sync each on a disk.
#[cfg(not(test))]
const REPLAY_CHUNK: usize = 1_000;
#[cfg(test)]
pub(in crate::hub) const REPLAY_CHUNK: usize = 10;

/// A connection to `root`'s catalog, a `file:…?vfs=memdb` database for an
/// in-memory store.
pub(super) fn connect(root: &Path, memory: bool) -> Result<Connection, String> {
    let words = |e: rusqlite::Error| format!("{}: {e}", root.join(FILE).display());
    let c = if memory {
        Connection::open(super::db::memdb(root, FILE))
    } else {
        Connection::open(root.join(FILE))
    }
    .map_err(words)?;
    c.execute_batch(
        "PRAGMA journal_mode = WAL; PRAGMA synchronous = NORMAL; \
         PRAGMA foreign_keys = ON; PRAGMA busy_timeout = 5000;",
    )
    .map_err(words)?;
    c.execute_batch(SCHEMA_SQL).map_err(words)?;
    Ok(c)
}

/// Whether `root`'s catalog does not read as one.
pub(super) fn damaged(root: &Path) -> bool {
    root.join(FILE).exists()
        && connect(root, false)
            .and_then(|c| applied(&c))
            .is_err_and(|words| super::db::is_damage(&words))
}

/// The pulls `c` has taken in.
fn applied(c: &Connection) -> Result<HashSet<i64>, String> {
    c.prepare("SELECT pull_id FROM applied")
        .map_err(words)?
        .query_map([], |r| r.get(0))
        .map_err(words)?
        .collect::<Result<_, _>>()
        .map_err(words)
}

/// `root`'s catalog files gone, for the replay to rebuild from the log.
pub(super) fn remove(root: &Path) -> std::io::Result<()> {
    for suffix in ["", "-wal", "-shm"] {
        match std::fs::remove_file(root.join(format!("{FILE}{suffix}"))) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e),
            _ => {}
        }
    }
    Ok(())
}

/// The readers' connection to one root's catalog; the writer holds its own. A
/// lookup measures under 0.1 ms, so it runs on the calling task.
pub(super) struct Catalog(Mutex<Connection>);

impl Catalog {
    pub(super) fn new(c: Connection) -> Self {
        Self(Mutex::new(c))
    }

    pub(super) fn read<T>(
        &self,
        job: impl FnOnce(&Connection) -> Result<T, String>,
    ) -> Result<T, String> {
        job(&self.0.lock().unwrap_or_else(PoisonError::into_inner))
    }
}

#[cfg(test)]
impl Catalog {
    /// The SQLite VM steps this connection runs from here on, by count.
    pub(super) fn count_steps(&self) -> std::sync::Arc<std::sync::atomic::AtomicUsize> {
        let steps = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let tally = steps.clone();
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .progress_handler(
                1,
                Some(move || {
                    tally.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    false
                }),
            )
            .expect("a progress handler");
        steps
    }
}

fn words(e: rusqlite::Error) -> String {
    e.to_string()
}

fn count(n: usize) -> i64 {
    i64::try_from(n).unwrap_or(i64::MAX)
}

/// Which datasets [`load`] answers.
#[derive(Clone, Copy)]
pub(super) enum Which<'a> {
    /// Every provider series, held chain and registration.
    All,
    /// `bars`, `chains` or `series`.
    Product(&'a str),
    /// The registered name's versions.
    Named(&'a str),
    /// The one dataset of this id.
    Id(i64),
}

/// The datasets of `which`, their pulls unread ([`super::pulled`]); a row that
/// does not read is skipped with a warning.
pub(super) fn load(c: &Connection, which: Which<'_>) -> Result<Vec<Provenance>, String> {
    let mut out = Vec::new();
    match which {
        Which::All => {
            bars(c, None, &mut out)?;
            chains(c, None, &mut out)?;
            series(c, Which::All, &mut out)?;
        }
        Which::Product("bars") => bars(c, None, &mut out)?,
        Which::Product("chains") => chains(c, None, &mut out)?,
        Which::Product("series") => series(c, Which::All, &mut out)?,
        Which::Product(_) => {}
        Which::Named(_) => series(c, which, &mut out)?,
        Which::Id(id) => {
            bars(c, Some(id), &mut out)?;
            if out.is_empty() {
                chains(c, Some(id), &mut out)?;
            }
            if out.is_empty() {
                series(c, which, &mut out)?;
            }
        }
    }
    Ok(out)
}

/// `(from, to, session)` of a bars series' spans, in order.
type Spans = Vec<(i64, i64, Option<String>)>;

fn bar_spans(c: &Connection, id: i64) -> Result<Spans, String> {
    let mut spans = c
        .prepare_cached(
            "SELECT from_utc, to_utc, session FROM bar_spans WHERE dataset = ? ORDER BY from_utc",
        )
        .map_err(words)?;
    let rows = spans
        .query_map([id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .map_err(words)?;
    rows.collect::<Result<_, _>>().map_err(words)
}

fn bars(c: &Connection, id: Option<i64>, out: &mut Vec<Provenance>) -> Result<(), String> {
    struct Row {
        id: i64,
        provider: String,
        class: String,
        symbol: String,
        interval: String,
        adjustment: String,
        rows: i64,
    }
    const COLUMNS: &str =
        "SELECT id, provider, class, symbol, interval, adjustment, rows FROM bars";
    let sql = match id {
        Some(_) => format!("{COLUMNS} WHERE id = ?"),
        None => COLUMNS.to_string(),
    };
    let mut statement = c.prepare_cached(&sql).map_err(words)?;
    let read = |r: &rusqlite::Row<'_>| {
        Ok(Row {
            id: r.get(0)?,
            provider: r.get(1)?,
            class: r.get(2)?,
            symbol: r.get(3)?,
            interval: r.get(4)?,
            adjustment: r.get(5)?,
            rows: r.get(6)?,
        })
    };
    let rows = match id {
        Some(id) => statement.query_map([id], read),
        None => statement.query_map([], read),
    }
    .map_err(words)?
    .collect::<Result<Vec<Row>, _>>()
    .map_err(words)?;
    for row in rows {
        let spans = bar_spans(c, row.id)?;
        let name = format!("{}:{}", row.symbol, row.interval);
        let provenance = (|| -> Result<Provenance, String> {
            let provider = stored(&row.provider).ok_or(format!("provider {}", row.provider))?;
            let interval =
                Interval::from_wire(&row.interval).ok_or(format!("interval {}", row.interval))?;
            let adjustment =
                adjustment_of(&row.adjustment).ok_or(format!("adjustment {}", row.adjustment))?;
            let class =
                InstrumentClass::of_wire(&row.class).ok_or(format!("class {}", row.class))?;
            let mut sessions = Vec::new();
            for (from, to, session) in &spans {
                if let Some(word) = session {
                    let session =
                        EquitySession::of_wire(word).ok_or(format!("held session {word}"))?;
                    sessions.push((session, *from, *to));
                }
            }
            let held: Vec<(i64, i64)> = spans.iter().map(|&(from, to, _)| (from, to)).collect();
            let hull = held
                .iter()
                .map(|h| h.0)
                .min()
                .zip(held.iter().map(|h| h.1).max())
                .unwrap_or((0, 1));
            Ok(Provenance {
                id: layout::bars_id(provider, &row.symbol, interval, adjustment),
                origin: Origin::Provider {
                    request: DataRequest {
                        item: Subject::of_row(class, &row.symbol)?,
                        interval,
                        start: hull.0,
                        end: hull.1,
                        adjustment,
                        session: EquitySession::Regular,
                    },
                    provider,
                    held,
                    sessions,
                    vendor_dataset: None,
                    tier: None,
                    fetches: Vec::new(),
                },
                fetched_at_utc: 0,
                cost_usd: Decimal::ZERO,
                rows: row.rows.try_into().unwrap_or_default(),
                desk_id: String::new(),
            }
            .view(EquitySession::Regular))
        })();
        match provenance {
            Ok(p) => out.push(p),
            Err(why) => log::warn!("catalog: skipping {name} ({why})"),
        }
    }
    Ok(())
}

fn chains(c: &Connection, id: Option<i64>, out: &mut Vec<Provenance>) -> Result<(), String> {
    const COLUMNS: &str = "SELECT id, provider, symbol, rows FROM chains";
    let sql = match id {
        Some(_) => format!("{COLUMNS} WHERE id = ?"),
        None => COLUMNS.to_string(),
    };
    let mut statement = c.prepare_cached(&sql).map_err(words)?;
    let read = |r: &rusqlite::Row<'_>| {
        Ok((
            r.get::<_, i64>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, String>(2)?,
            r.get::<_, i64>(3)?,
        ))
    };
    let rows = match id {
        Some(id) => statement.query_map([id], read),
        None => statement.query_map([], read),
    }
    .map_err(words)?
    .collect::<Result<Vec<_>, _>>()
    .map_err(words)?;
    for (id, provider, symbol, rows) in rows {
        let mut days = c
            .prepare_cached("SELECT day FROM chain_days WHERE dataset = ? ORDER BY day")
            .map_err(words)?;
        let days: Vec<String> = days
            .query_map([id], |r| r.get(0))
            .map_err(words)?
            .collect::<Result<_, _>>()
            .map_err(words)?;
        let held = merged(
            days.iter()
                .filter_map(|day| layout::ny_day(day.parse().ok()?)),
        );
        let provenance = (|| -> Result<Provenance, String> {
            let provider = stored(&provider).ok_or(format!("provider {provider}"))?;
            let item: Subject = symbol.parse()?;
            let hull = held.first().map(|h| h.0).zip(held.last().map(|h| h.1));
            let (start, end) = hull.unwrap_or((0, 1));
            Ok(Provenance {
                id: layout::chain_id(&item, provider),
                origin: Origin::Provider {
                    request: DataRequest {
                        item,
                        interval: Interval::OneMinute,
                        start,
                        end,
                        adjustment: Adjustment::Raw,
                        session: EquitySession::Regular,
                    },
                    provider,
                    held,
                    sessions: Vec::new(),
                    vendor_dataset: None,
                    tier: None,
                    fetches: Vec::new(),
                },
                fetched_at_utc: 0,
                cost_usd: Decimal::ZERO,
                rows: rows.try_into().unwrap_or_default(),
                desk_id: String::new(),
            })
        })();
        match provenance {
            Ok(p) => out.push(p),
            Err(why) => log::warn!("catalog: skipping chain {symbol} ({why})"),
        }
    }
    Ok(())
}

fn series(c: &Connection, which: Which<'_>, out: &mut Vec<Provenance>) -> Result<(), String> {
    const COLUMNS: &str = "SELECT name, json(registration), rows FROM series";
    let read = |r: &rusqlite::Row<'_>| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, i64>(2)?,
        ))
    };
    let rows = match which {
        Which::Id(id) => c
            .prepare_cached(&format!("{COLUMNS} WHERE id = ?"))
            .map_err(words)?
            .query_map([id], read)
            .map_err(words)?
            .collect::<Result<Vec<_>, _>>(),
        Which::Named(name) => c
            .prepare_cached(&format!("{COLUMNS} WHERE registration ->> 'name' = ?"))
            .map_err(words)?
            .query_map([name], read)
            .map_err(words)?
            .collect::<Result<Vec<_>, _>>(),
        _ => c
            .prepare_cached(COLUMNS)
            .map_err(words)?
            .query_map([], read)
            .map_err(words)?
            .collect::<Result<Vec<_>, _>>(),
    }
    .map_err(words)?;
    for (name, registration, rows) in rows {
        let declared = serde_json::from_str::<Value>(&registration)
            .map_err(|e| e.to_string())
            .and_then(|declared| {
                let desk_id = declared["desk_id"].as_str().unwrap_or_default().to_string();
                let custom: Custom = serde_json::from_value(declared).map_err(|e| e.to_string())?;
                Ok((custom, desk_id))
            });
        match declared {
            Ok((custom, desk_id)) => out.push(Provenance {
                id: name,
                origin: Origin::Custom(custom),
                fetched_at_utc: 0,
                cost_usd: Decimal::ZERO,
                rows: rows.try_into().unwrap_or_default(),
                desk_id,
            }),
            Err(why) => log::warn!("catalog: skipping {name} ({why})"),
        }
    }
    Ok(())
}

/// `p` as `product`'s catalog row (`bars`, `chains` or `series`), `columns` a
/// registered table's: its coverage rewritten.
pub(super) fn put(
    c: &Connection,
    product: &str,
    p: &Provenance,
    columns: Option<&[String]>,
) -> Result<(), String> {
    let id = dataset_id(&p.id);
    match &p.origin {
        Origin::Provider {
            request,
            provider,
            sessions,
            held,
            ..
        } if product == "chains" => {
            put_chain_row(
                c,
                id,
                provider.wire(),
                request.item.class().map(InstrumentClass::wire),
                &request.item.to_string(),
                p.rows,
            )?;
            debug_assert!(sessions.is_empty());
            c.execute("DELETE FROM chain_days WHERE dataset = ?", [id])
                .map_err(words)?;
            for &(from, to) in held {
                for day in days_of(from, to) {
                    add_chain_day(c, id, &day)?;
                }
            }
            Ok(())
        }
        Origin::Provider {
            request,
            provider,
            sessions,
            held,
            ..
        } => {
            let class = request
                .item
                .class()
                .ok_or_else(|| format!("{}: no class", p.id))?;
            put_bars_row(
                c,
                id,
                provider.wire(),
                class.wire(),
                &request.item.key().to_uppercase(),
                request.interval.wire(),
                taji_brokerage::adjustment_word(request.adjustment),
                p.rows,
            )?;
            c.execute("DELETE FROM bar_spans WHERE dataset = ?", [id])
                .map_err(words)?;
            let mut add = c
                .prepare_cached(
                    "INSERT INTO bar_spans(dataset, from_utc, to_utc, session) VALUES (?, ?, ?, ?)",
                )
                .map_err(words)?;
            if sessions.is_empty() {
                for &(from, to) in held {
                    add.execute(params![id, from, to, None::<&str>])
                        .map_err(words)?;
                }
            } else {
                for &(session, from, to) in sessions {
                    add.execute(params![id, from, to, session.wire()])
                        .map_err(words)?;
                }
            }
            Ok(())
        }
        Origin::Custom(custom) => {
            let mut registration = serde_json::to_value(custom).map_err(|e| e.to_string())?;
            registration["desk_id"] = p.desk_id.clone().into();
            let columns = columns.map(|columns| json!(columns).to_string());
            c.prepare_cached(
                "INSERT INTO series(id, name, registration, columns, rows) \
                 VALUES (?, ?, jsonb(?), jsonb(?), ?) \
                 ON CONFLICT(id) DO UPDATE SET registration = excluded.registration, \
                 columns = excluded.columns, rows = excluded.rows",
            )
            .and_then(|mut put| {
                put.execute(params![
                    id,
                    p.id,
                    registration.to_string(),
                    columns,
                    count(p.rows)
                ])
            })
            .map(drop)
            .map_err(words)
        }
    }
}

/// The New York dates a chain's `[from, to)` spans.
fn days_of(from: i64, to: i64) -> Vec<String> {
    let Ok(tz) = jiff::tz::TimeZone::get("America/New_York") else {
        return Vec::new();
    };
    let Ok(first) = jiff::Timestamp::from_second(from) else {
        return Vec::new();
    };
    let mut days = Vec::new();
    let mut day = first.to_zoned_datetime(tz).date();
    while let Some((start, next)) = layout::ny_day(day) {
        if start >= to {
            break;
        }
        days.push(day.to_string());
        if next >= to {
            break;
        }
        let Ok(tomorrow) = day.tomorrow() else { break };
        day = tomorrow;
    }
    days
}

#[allow(clippy::too_many_arguments)]
fn put_bars_row(
    c: &Connection,
    id: i64,
    provider: &str,
    class: &str,
    symbol: &str,
    interval: &str,
    adjustment: &str,
    rows: usize,
) -> Result<(), String> {
    c.prepare_cached(
        "INSERT INTO bars(id, provider, class, symbol, interval, adjustment, rows) \
         VALUES (?, ?, ?, ?, ?, ?, ?) \
         ON CONFLICT(id) DO UPDATE SET rows = excluded.rows",
    )
    .and_then(|mut put| {
        put.execute(params![
            id,
            provider,
            class,
            symbol,
            interval,
            adjustment,
            count(rows)
        ])
    })
    .map(drop)
    .map_err(words)
}

fn put_chain_row(
    c: &Connection,
    id: i64,
    provider: &str,
    class: Option<&str>,
    symbol: &str,
    rows: usize,
) -> Result<(), String> {
    c.prepare_cached(
        "INSERT INTO chains(id, provider, class, symbol, rows) VALUES (?, ?, ?, ?, ?) \
         ON CONFLICT(id) DO UPDATE SET rows = excluded.rows",
    )
    .and_then(|mut put| put.execute(params![id, provider, class, symbol, count(rows)]))
    .map(drop)
    .map_err(words)
}

fn add_chain_day(c: &Connection, id: i64, day: &str) -> Result<(), String> {
    c.prepare_cached("INSERT INTO chain_days(dataset, day) VALUES (?, ?) ON CONFLICT DO NOTHING")
        .and_then(|mut add| add.execute(params![id, day]))
        .map(drop)
        .map_err(words)
}

/// A held chain's row with `day` added, holding `rows` rows.
pub(super) fn put_chain_day(
    c: &Connection,
    id: i64,
    provider: ProviderId,
    underlying: &Subject,
    rows: usize,
    day: &str,
) -> Result<(), String> {
    put_chain_row(
        c,
        id,
        provider.wire(),
        underlying.class().map(InstrumentClass::wire),
        &underlying.to_string(),
        rows,
    )?;
    add_chain_day(c, id, day)
}

/// Whether the held chain `id` holds `day`.
pub(super) fn holds_day(c: &Connection, id: i64, day: &str) -> Result<bool, String> {
    c.prepare_cached("SELECT 1 FROM chain_days WHERE dataset = ? AND day = ?")
        .and_then(|mut held| held.exists(params![id, day]))
        .map_err(words)
}

/// The provider words holding a chain for `symbol`, sorted by wire id.
pub(super) fn chain_providers(c: &Connection, symbol: &str) -> Result<Vec<String>, String> {
    let mut stmt = c
        .prepare_cached("SELECT DISTINCT provider FROM chains WHERE symbol = ? ORDER BY provider")
        .map_err(words)?;
    let rows = stmt.query_map([symbol], |r| r.get(0)).map_err(words)?;
    rows.collect::<Result<_, _>>().map_err(words)
}

/// A range product's one span, `None` where it has no catalog row.
pub(super) fn range_span(c: &Connection, id: i64) -> Result<Option<(i64, i64)>, String> {
    c.prepare_cached("SELECT from_utc, to_utc FROM event_spans WHERE dataset = ?")
        .and_then(|mut span| {
            span.query_row([id], |r| Ok((r.get(0)?, r.get(1)?)))
                .optional()
        })
        .map_err(words)
}

/// `key`'s catalog row, holding `span` and `rows` rows.
pub(super) fn put_range(
    c: &Connection,
    key: &ProductKey,
    span: (i64, i64),
    rows: usize,
) -> Result<(), String> {
    put_events(
        c,
        dataset_id(&super::product_id(key)),
        key.product.wire(),
        key.provider.wire(),
        key.class.wire(),
        &key_tail(key),
        span,
        Some(rows),
    )
}

/// `rows` `None` keeps what the row holds.
#[allow(clippy::too_many_arguments)]
fn put_events(
    c: &Connection,
    id: i64,
    product: &str,
    provider: &str,
    class: &str,
    tail: &str,
    span: (i64, i64),
    rows: Option<usize>,
) -> Result<(), String> {
    let axis = if tail.contains('?') {
        "fetched"
    } else {
        "ts_utc"
    };
    c.prepare_cached(
        "INSERT INTO events(id, product, provider, class, symbol, axis, rows) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, coalesce(?7, 0)) \
         ON CONFLICT(id) DO UPDATE SET rows = coalesce(?7, rows)",
    )
    .and_then(|mut put| {
        put.execute(params![
            id,
            product,
            provider,
            class,
            tail,
            axis,
            rows.map(count)
        ])
    })
    .map_err(words)?;
    c.execute("DELETE FROM event_spans WHERE dataset = ?", [id])
        .map_err(words)?;
    c.prepare_cached("INSERT INTO event_spans(dataset, from_utc, to_utc) VALUES (?, ?, ?)")
        .and_then(|mut add| add.execute(params![id, span.0, span.1]))
        .map(drop)
        .map_err(words)
}

/// What a write's `span` makes of `held`: a store holds one span, so one apart
/// from the held one (the last pages of a fetch refused part way) is stored but
/// not claimed, and the gap is never covered.
pub(super) fn grown(held: Option<(i64, i64)>, span: (i64, i64)) -> (i64, i64) {
    match held {
        Some((start, end)) if start < end && span.0 <= end && start <= span.1 => {
            (start.min(span.0), end.max(span.1))
        }
        Some((start, end)) if start < end => (start, end),
        _ => span,
    }
}

/// The datasets of `provider`'s own products, `<provider>.<name>`.
pub(super) fn own_datasets(c: &Connection, provider: &str) -> Result<Vec<i64>, String> {
    let mut statement = c
        .prepare_cached(
            "SELECT id FROM events WHERE provider = ?1 \
             AND substr(product, 1, length(?1) + 1) = ?1 || '.'",
        )
        .map_err(words)?;
    let rows = statement
        .query_map(params![provider], |r| r.get(0))
        .map_err(words)?;
    rows.collect::<Result<_, _>>().map_err(words)
}

/// `datasets` holding no row before `cut`: each span starting there at the
/// earliest, each holding its count in `left` (none where absent).
pub(super) fn trimmed(
    c: &Connection,
    datasets: &[i64],
    cut: i64,
    left: &[(i64, usize)],
) -> Result<(), String> {
    for &dataset in datasets {
        c.execute(
            "UPDATE event_spans SET from_utc = min(max(from_utc, ?2), to_utc) WHERE dataset = ?1",
            params![dataset, cut],
        )
        .map_err(words)?;
        let rows = (left.iter())
            .find(|(held, _)| *held == dataset)
            .map_or(0, |(_, n)| *n);
        c.execute(
            "UPDATE events SET rows = ?2 WHERE id = ?1",
            params![dataset, count(rows)],
        )
        .map_err(words)?;
    }
    Ok(())
}

/// The asked words of the now histories whose key starts `prefix` past the class.
pub(super) fn asked_of(
    c: &Connection,
    product: &str,
    provider: &str,
    class: &str,
    prefix: &str,
) -> Result<Vec<String>, String> {
    let mut statement = c
        .prepare_cached(
            "SELECT substr(symbol, length(?4) + 1) FROM events \
             WHERE product = ?1 AND provider = ?2 AND class = ?3 \
             AND substr(symbol, 1, length(?4)) = ?4",
        )
        .map_err(words)?;
    let rows = statement
        .query_map(params![product, provider, class, prefix], |r| r.get(0))
        .map_err(words)?;
    rows.collect::<Result<_, _>>().map_err(words)
}

/// The ids of `provider`'s `product` histories that no ask narrowed: those
/// whose key tail has no `?<asked>`.
pub(super) fn plain_ids(c: &Connection, product: &str, provider: &str) -> Result<Vec<i64>, String> {
    let mut statement = c
        .prepare_cached(
            "SELECT id FROM events WHERE product = ? AND provider = ? AND symbol NOT LIKE '%?%'",
        )
        .map_err(words)?;
    let rows = statement
        .query_map(params![product, provider], |r| r.get(0))
        .map_err(words)?;
    rows.collect::<Result<_, _>>().map_err(words)
}

/// The newest pull `id` holds, whichever product's it is: pull ids are never
/// reused, and a rebuild of the same log lands on the same one.
pub(super) fn version_of(c: &Connection, id: i64) -> Result<Option<i64>, String> {
    if !exists(c, id)? {
        return Ok(None);
    }
    c.prepare_cached(
        "SELECT coalesce(max(pull_id), 0) FROM applied WHERE dataset = ? AND error IS NULL",
    )
    .and_then(|mut newest| newest.query_row([id], |r| r.get(0)))
    .map(Some)
    .map_err(words)
}

/// A bars series' interval word.
pub(super) fn interval_of(c: &Connection, id: i64) -> Result<Option<String>, String> {
    c.prepare_cached("SELECT interval FROM bars WHERE id = ?")
        .and_then(|mut interval| interval.query_row([id], |r| r.get(0)).optional())
        .map_err(words)
}

/// A registered table's columns.
pub(super) fn columns_of(c: &Connection, id: i64) -> Result<Option<Vec<String>>, String> {
    let text: Option<Option<String>> = c
        .prepare_cached("SELECT json(columns) FROM series WHERE id = ?")
        .and_then(|mut columns| columns.query_row([id], |r| r.get(0)).optional())
        .map_err(words)?;
    text.flatten()
        .map(|text| serde_json::from_str(&text).map_err(|e| e.to_string()))
        .transpose()
}

/// Whether a registration holds `id`.
pub(super) fn registered(c: &Connection, id: i64) -> Result<bool, String> {
    c.prepare_cached("SELECT 1 FROM series WHERE id = ?")
        .and_then(|mut held| held.exists([id]))
        .map_err(words)
}

/// A registered `file`'s second row.
pub(super) fn put_file(c: &Connection, id: i64, name: &str) -> Result<(), String> {
    c.prepare_cached("INSERT INTO files(id, name) VALUES (?, ?) ON CONFLICT DO NOTHING")
        .and_then(|mut put| put.execute(params![id, name]))
        .map(drop)
        .map_err(words)
}

/// Whether the dataset `id` is held, whichever product's it is.
pub(super) fn exists(c: &Connection, id: i64) -> Result<bool, String> {
    c.prepare_cached("SELECT 1 FROM datasets WHERE id = ?")
        .and_then(|mut held| held.exists([id]))
        .map_err(words)
}

/// Each dataset held of `provider`, by its product.
pub(super) fn datasets_of(c: &Connection, provider: &str) -> Result<Vec<(i64, String)>, String> {
    let mut held = c
        .prepare_cached("SELECT id, product FROM datasets WHERE provider = ?")
        .map_err(words)?;
    let held = held
        .query_map([provider], |r| Ok((r.get(0)?, r.get(1)?)))
        .map_err(words)?;
    held.collect::<Result<_, _>>().map_err(words)
}

/// The range whose fetch writes the tail `id` ([`super::Store::write_with_tail`]),
/// where `id` is one: a tail's key is its range's with the ask `tail=1`
/// ([`super::product_id`]).
pub(super) fn range_of(c: &Connection, id: i64) -> Result<Option<i64>, String> {
    let row: Option<(String, String, String, String)> = c
        .prepare_cached("SELECT product, provider, class, symbol FROM events WHERE id = ?")
        .and_then(|mut row| {
            row.query_row([id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
                .optional()
        })
        .map_err(words)?;
    Ok(row.and_then(|(product, provider, class, symbol)| {
        let range = symbol.strip_suffix("?tail=1")?;
        Some(dataset_id(&format!("{product}:{provider}:{class}:{range}")))
    }))
}

/// The first instant held and the rows of every dataset of `product` off
/// `provider` on `class` `symbol`, whatever its session and words; `None`
/// where none holds a row.
pub(super) fn held_of(
    c: &Connection,
    product: &str,
    provider: &str,
    class: &str,
    symbol: &str,
) -> Result<Option<(i64, usize)>, String> {
    c.prepare_cached(
        "SELECT min(s.from_utc), sum(e.rows) FROM events e \
         JOIN event_spans s ON s.dataset = e.id \
         WHERE e.product = ?1 AND e.provider = ?2 AND e.class = ?3 \
         AND substr(e.symbol, 1, length(?4) + 1) = ?4 || ':' AND e.rows > 0",
    )
    .and_then(|mut held| {
        held.query_row(params![product, provider, class, symbol], |r| {
            Ok(r.get::<_, Option<i64>>(0)?.zip(r.get::<_, Option<i64>>(1)?))
        })
    })
    .map(|held| held.map(|(from, rows)| (from, usize::try_from(rows).unwrap_or_default())))
    .map_err(words)
}

/// [`held_of`] by provider, the provider whose rows reach latest first.
pub(super) fn holders(
    c: &Connection,
    product: &str,
    class: &str,
    symbol: &str,
) -> Result<Vec<(String, i64, usize)>, String> {
    let mut statement = c
        .prepare_cached(
            "SELECT e.provider, min(s.from_utc), sum(e.rows) FROM events e \
             JOIN event_spans s ON s.dataset = e.id \
             WHERE e.product = ?1 AND e.class = ?2 \
             AND substr(e.symbol, 1, length(?3) + 1) = ?3 || ':' AND e.rows > 0 \
             GROUP BY e.provider ORDER BY max(s.to_utc) DESC, e.provider",
        )
        .map_err(words)?;
    let rows = statement
        .query_map(params![product, class, symbol], |r| {
            Ok((
                r.get(0)?,
                r.get(1)?,
                usize::try_from(r.get::<_, i64>(2)?).unwrap_or_default(),
            ))
        })
        .map_err(words)?;
    rows.collect::<Result<_, _>>().map_err(words)
}

/// The products the recorder alone writes.
const TAPE: [DataProduct; 3] = [DataProduct::Quotes, DataProduct::Depth, DataProduct::Trades];

fn taped(product: &str) -> bool {
    TAPE.iter().any(|tape| tape.wire() == product)
}

/// The tape's datasets: every core `quotes`, `depth` and `trades` dataset, which
/// the recorder alone writes.
pub(super) fn tape_datasets(c: &Connection) -> Result<Vec<i64>, String> {
    let mut statement = c
        .prepare_cached("SELECT id FROM events WHERE product IN (?1, ?2, ?3)")
        .map_err(words)?;
    let rows = statement
        .query_map(TAPE.map(DataProduct::wire), |r| r.get(0))
        .map_err(words)?;
    rows.collect::<Result<_, _>>().map_err(words)
}

/// The `applied.error` of a pull whose dataset a dump covers: taken in, what it
/// wrote of other datasets standing, its own rows gone.
pub(super) const DUMPED: &str = "dumped";

/// Whether `dataset` has a pull `<= through` in `applied` not yet marked
/// [`DUMPED`]: a dump not finished.
pub(super) fn applied_through(c: &Connection, dataset: i64, through: i64) -> Result<bool, String> {
    c.prepare_cached("SELECT 1 FROM applied WHERE dataset = ? AND pull_id <= ? AND error IS NOT ?")
        .and_then(|mut held| held.exists(params![dataset, through, DUMPED]))
        .map_err(words)
}

/// The dataset `id` dumped: its catalog row, which clears its coverage, and
/// the `applied` rows of the pulls up to `through` marked [`DUMPED`], so an
/// open never takes them in again.
pub(super) fn forget(c: &Connection, id: i64, through: i64) -> Result<(), String> {
    for table in ["bars", "chains", "events", "series", "files"] {
        c.prepare_cached(&format!("DELETE FROM {table} WHERE id = ?"))
            .and_then(|mut gone| gone.execute([id]))
            .map_err(words)?;
    }
    c.prepare_cached("UPDATE applied SET error = ? WHERE dataset = ? AND pull_id <= ?")
        .and_then(|mut gone| gone.execute(params![DUMPED, id, through]))
        .map(drop)
        .map_err(words)
}

/// No pull past `newest`, the log's own, taken in: a new log counts from 1
/// again, and its pulls are not those the last one numbered so.
pub(super) fn unapply_past(c: &Connection, newest: i64) -> Result<(), String> {
    c.execute("DELETE FROM applied WHERE pull_id > ?", [newest])
        .map(drop)
        .map_err(words)
}

/// Whether the pull has been taken in.
pub(super) fn is_applied(c: &Connection, pull: i64) -> Result<bool, String> {
    c.prepare_cached("SELECT 1 FROM applied WHERE pull_id = ?")
        .and_then(|mut applied| applied.exists([pull]))
        .map_err(words)
}

/// The pull taken in, `error` why its rows are not held.
pub(super) fn mark_applied(
    c: &Connection,
    pull: i64,
    dataset: i64,
    error: Option<&str>,
) -> Result<(), String> {
    c.prepare_cached(
        "INSERT INTO applied(pull_id, dataset, error) VALUES (?, ?, ?) \
         ON CONFLICT(pull_id) DO UPDATE SET error = excluded.error",
    )
    .and_then(|mut mark| mark.execute(params![pull, dataset, error]))
    .map(drop)
    .map_err(words)
}

/// The provider a word the store wrote names, interned: the store carries the
/// word as identity, read before composition and for plugins not in the build.
pub(super) fn stored(word: &str) -> Option<ProviderId> {
    ProviderId::register(word).ok()
}

/// What an open made of a pull: `applied.error` where its rows are not held.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Applied {
    Clean,
    Failed(String),
    /// A dump covers its dataset: [`DUMPED`].
    Dumped,
}

/// A pull an earlier run left out of `applied`. One whose dataset a dump covers
/// writes only what its answer holds of other datasets: a range's tail, a held
/// chain, contracts, a roster's assets. An answer stored nowhere applies
/// nothing, nor does a chain's local pull where its vendor's raw answer is kept. A
/// registration comes back off its own body. An `ok` one is applied from its raw answer, and so is an `empty`
/// product's, which holds its span as its serve holds it; with none its rows are
/// held as they stand in the rows' file (`stood`), or are lost and its range is
/// fetched again. An `unparsed` one is parsed again: read now, it stands as `ok`;
/// else it marks its pull and its range is to fetch.
pub(super) fn apply_on_open(
    c: &Connection,
    rows: &mut duckdb::Connection,
    pulls: &Pulls,
    pull: &Logged,
    dumped: &HashMap<i64, i64>,
    stood: Option<Stood>,
) -> Applied {
    let provider = stored(&pull.provider);
    let product_format = pull
        .format
        .as_deref()
        .filter(|format| provider.is_some_and(|provider| raw::parses(provider, format)));
    let chain_kept = pull.ask["local"] == true
        && pull.product == "chains"
        && provider.is_some_and(|p| raw::parses(p, &format!("{}.chains.v1", pull.provider)));
    let read = |applied: Result<(), String>| match applied {
        Ok(()) => {
            if pull.status == "unparsed" {
                pulls.parsed(pull.id, 0);
            }
            Applied::Clean
        }
        Err(why) => Applied::Failed(why),
    };
    if dumped
        .get(&pull.dataset)
        .is_some_and(|&through| pull.id <= through)
    {
        if matches!(pull.status.as_str(), "ok" | "empty")
            && pull.ask["through"] != true
            && !chain_kept
            && let Some(format) = product_format
            && let Err(why) = apply_product(c, rows, pulls, pull, format, dumped)
        {
            log::warn!("store: pull {} past its dump not applied: {why}", pull.id);
        }
        return Applied::Dumped;
    }
    if pull.ask["forget"] == true {
        return match forgotten(c, rows, pull.dataset) {
            Ok(()) => Applied::Clean,
            Err(why) => Applied::Failed(why),
        };
    }
    if let Some(format) = pull.format.as_deref().filter(|f| super::registers(f)) {
        return read(
            pulls
                .body(pull.id)
                .and_then(|body| super::apply_registered(c, rows, &body, pull, format)),
        );
    }
    if matches!(pull.status.as_str(), "ok" | "empty")
        && pull.product == "bars"
        && pull.ask["replace"] == true
        && let Err(why) = cleared(c, rows, pull)
    {
        return Applied::Failed(why);
    }
    if matches!(pull.status.as_str(), "ok" | "empty" | "unparsed") {
        if pull.ask["through"] == true || chain_kept {
            return Applied::Clean;
        }
        if let Some(format) = product_format {
            return read(apply_product(c, rows, pulls, pull, format, dumped));
        }
    }
    match pull.status.as_str() {
        "ok" | "unparsed" => match pull.format.as_deref().filter(|format| parses(format)) {
            Some(format) => read(apply_raw(c, rows, pulls, pull, format)),
            None if stood.is_some() => match coverage(c, pull, stood) {
                Ok(()) => Applied::Clean,
                Err(why) => Applied::Failed(why),
            },
            // Its rows are not rebuilt, so an earlier `empty` pull's coverage of
            // its span would read as held with nothing in it.
            None => {
                if pull.status == "ok"
                    && pull.product == "bars"
                    && let Err(why) = uncover(c, pull)
                {
                    return Applied::Failed(why);
                }
                Applied::Failed("no parser".to_string())
            }
        },
        "empty" => match coverage(c, pull, None) {
            Ok(()) => Applied::Clean,
            Err(why) => Applied::Failed(why),
        },
        _ => Applied::Clean,
    }
}

/// What older pulls hold of a product gone: [`super::Store::forget_restated`].
/// A catalog that does not name it is being rebuilt, its rows those written since.
fn forgotten(c: &Connection, rows: &duckdb::Connection, dataset: i64) -> Result<(), String> {
    if !exists(c, dataset)? {
        return Ok(());
    }
    rows.execute("DELETE FROM products WHERE dataset = ?", [dataset])
        .map_err(|e| e.to_string())?;
    c.execute("DELETE FROM event_spans WHERE dataset = ?", [dataset])
        .map_err(words)?;
    c.execute("UPDATE events SET rows = 0 WHERE id = ?", [dataset])
        .map(drop)
        .map_err(words)
}

/// What older pulls hold of a series gone: `pull` replaced it whole, with or without
/// rows of its own. The rows as [`forgotten`]'s on one the catalog does not name.
fn cleared(c: &Connection, rows: &duckdb::Connection, pull: &Logged) -> Result<(), String> {
    let text = |name: &str| {
        pull.ask[name]
            .as_str()
            .ok_or_else(|| format!("no {name} in the ask"))
    };
    let word = text("interval")?;
    let interval = Interval::from_wire(word).ok_or(format!("interval {word}"))?;
    if exists(c, pull.dataset)? {
        rows.execute(
            &format!(
                "DELETE FROM {} WHERE dataset = ?",
                layout::bars_table(interval)
            ),
            [pull.dataset],
        )
        .map_err(|e| e.to_string())?;
    }
    c.execute("DELETE FROM bar_spans WHERE dataset = ?", [pull.dataset])
        .map_err(words)?;
    put_bars_row(
        c,
        pull.dataset,
        &pull.provider,
        text("class")?,
        text("symbol")?,
        word,
        text("adjustment")?,
        0,
    )
}

/// A bars pull's raw answer as the writer applies a fetched piece: over what is
/// held in its span, the vendor's copy winning on a minute (so applying it twice
/// is applying it once), its rows committed, then its coverage in `c`.
fn apply_raw(
    c: &Connection,
    rows: &mut duckdb::Connection,
    pulls: &Pulls,
    pull: &Logged,
    format: &str,
) -> Result<(), String> {
    let text = |name: &str| {
        pull.ask[name]
            .as_str()
            .ok_or_else(|| format!("no {name} in the ask"))
    };
    let span = pull.ask["from"]
        .as_i64()
        .zip(pull.ask["to"].as_i64())
        .ok_or("no span in the ask")?;
    let (class, symbol) = (text("class")?, text("symbol")?);
    let class = InstrumentClass::of_wire(class).ok_or(format!("class {class}"))?;
    let interval = text("interval")?;
    let interval = Interval::from_wire(interval).ok_or(format!("interval {interval}"))?;
    let adjustment = text("adjustment")?;
    let adjustment = adjustment_of(adjustment).ok_or(format!("adjustment {adjustment}"))?;
    let session = text("session")?;
    let session = EquitySession::of_wire(session).ok_or(format!("session {session}"))?;
    let timeframe = text("timeframe")?;
    let timeframe = Timeframe::from_word(timeframe).ok_or(format!("timeframe {timeframe}"))?;
    let provider = stored(&pull.provider).ok_or(format!("provider {}", pull.provider))?;
    let ask = HistoryAsk {
        item: Subject::of_row(class, symbol)?,
        timeframe: interval.timeframe(),
        from: span.0,
        to: span.1,
        adjustment,
        session: session.tape(class, interval.timeframe()),
        limit: None,
    };
    // The ask records the tape; its vendor was asked, and its answer parses, in `vendor`.
    let pulled = bars::Pulled {
        timeframe,
        session: session.vendor(class),
        span,
        now: pull.at_utc,
    };
    let bars = bars::parse(format, &[pulls.body(pull.id)?], &ask.item, pulled)?;
    // Its span already stops at the ceiling it was asked under.
    let grants = crate::hub::grants::Grants::default();
    let (bars, span) = pull_piece(&ask, provider, &grants, bars, timeframe, pull.at_utc, span)?;
    if span.0 >= span.1 {
        return Ok(());
    }
    let tx = rows.transaction().map_err(|e| e.to_string())?;
    let prior = bars::rows_in(&tx, layout::bars_table(interval), pull.dataset, span)?;
    let write = Piece::new(
        Series {
            symbol: symbol.to_string(),
            class,
            interval,
            adjustment,
            provider,
            session,
        },
        &union_over(prior, &bars),
        span,
        pull.at_utc,
        pull.ask["vendor_dataset"].as_str().map(str::to_string),
        pull.ask["tier"].as_str().map(str::to_string),
    )?;
    let held = piece_rows(&tx, &write)?;
    tx.commit().map_err(|e| e.to_string())?;
    piece_catalog(c, &write, held).map(drop)
}

/// A product pull's raw answer as its serve wrote it: over what the ask covers on
/// the shape's axis (a listing's whole scope, a range's `ts_utc` span, a now
/// history's instant), so applying it twice is applying it once; its rows
/// committed, then its coverage in `c`.
fn apply_product(
    c: &Connection,
    rows: &mut duckdb::Connection,
    pulls: &Pulls,
    pull: &Logged,
    format: &str,
    dumped: &HashMap<i64, i64>,
) -> Result<(), String> {
    let provider = stored(&pull.provider).ok_or(format!("provider {}", pull.provider))?;
    let made = replayed(
        provider,
        &pull.ask,
        &pull.product,
        pull.dataset,
        format,
        &[pulls.body(pull.id)?],
        (pull.at_utc, pull.done_utc),
    )?;
    // Under a dump of its own dataset, what it wrote of others alone.
    let own = dumped
        .get(&pull.dataset)
        .is_none_or(|&through| pull.id > through);
    let tx = rows.transaction().map_err(|e| e.to_string())?;
    match made {
        Replayed::Now {
            ask,
            key,
            at,
            body,
            chain,
        } => {
            let held = own
                .then(|| now_row(&tx, pull.dataset, at, &body.to_string()))
                .transpose()?;
            contracts::replayed(&tx, provider, &ask, &body, pull.at_utc)?;
            assets::replayed(&tx, provider, &ask, &body, at)?;
            let chain = chain
                .map(|held| ChainWrite::of(&held.0, &held.1))
                .transpose()?
                // The held chain's dump covers what the pulls before it answered.
                .filter(|chain| {
                    dumped
                        .get(&chain.dataset)
                        .is_none_or(|&through| pull.id > through)
                })
                .map(|chain| chain.rows(&tx).map(|rows| (chain, rows)))
                .transpose()?;
            tx.commit().map_err(|e| e.to_string())?;
            if let Some((chain, rows)) = chain {
                chain.catalog(c, rows)?;
            }
            let Some((first, newest, held)) = held else {
                return Ok(());
            };
            put_range(
                c,
                &key,
                (first, newest + 1),
                held.try_into().unwrap_or_default(),
            )
        }
        Replayed::Range {
            key,
            rows: answered,
            span,
            whole,
            tail,
        } => {
            let span = span.filter(|_| own);
            let held = span
                .map(|(from, to)| {
                    let (from, to) = if whole {
                        (i64::MIN, i64::MAX)
                    } else {
                        (from, to)
                    };
                    tx.execute(
                        "DELETE FROM products WHERE dataset = ? AND ts_utc >= ? AND ts_utc < ?",
                        duckdb::params![pull.dataset, from, to],
                    )
                    .map_err(|e| e.to_string())?;
                    range_rows(&tx, &key, &answered)
                })
                .transpose()?;
            let tail = tail
                .filter(|(key, _)| {
                    dumped
                        .get(&dataset_id(&product_id(key)))
                        .is_none_or(|&through| pull.id > through)
                })
                .map(|(key, body)| {
                    let dataset = dataset_id(&product_id(&key));
                    now_row(&tx, dataset, pull.at_utc, &body.to_string()).map(|row| (key, row))
                })
                .transpose()?;
            tx.commit().map_err(|e| e.to_string())?;
            if let Some((span, held)) = span.zip(held) {
                let prior = if whole {
                    None
                } else {
                    range_span(c, pull.dataset)?
                };
                put_range(c, &key, grown(prior, span), held)?;
            }
            if let Some((key, (first, newest, held))) = tail {
                put_range(
                    c,
                    &key,
                    (first, newest + 1),
                    held.try_into().unwrap_or_default(),
                )?;
            }
            Ok(())
        }
    }
}

/// The session `pull`'s bars span is held under: a daily's is always the regular one.
fn span_session(pull: &Logged) -> Result<&str, String> {
    let text = |name: &str| {
        pull.ask[name]
            .as_str()
            .ok_or_else(|| format!("no {name} in the ask"))
    };
    let interval = text("interval")?;
    let tier = Interval::from_wire(interval).ok_or(format!("interval {interval}"))?;
    if tier.is_intraday() {
        text("session")
    } else {
        Ok(EquitySession::Regular.wire())
    }
}

/// A bars pull's span less what was held of it: the coverage an earlier pull
/// gave it, when the pull's own rows cannot be rebuilt.
fn uncover(c: &Connection, pull: &Logged) -> Result<(), String> {
    let (from, to) = pull.ask["from"]
        .as_i64()
        .zip(pull.ask["to"].as_i64())
        .ok_or("no span in the ask")?;
    let session = span_session(pull)?;
    let cut: Vec<(i64, i64)> = c
        .prepare_cached(
            "DELETE FROM bar_spans WHERE dataset = ?1 AND session = ?2 \
             AND from_utc < ?4 AND to_utc > ?3 RETURNING from_utc, to_utc",
        )
        .and_then(|mut cut| {
            cut.query_map(params![pull.dataset, session, from, to], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })?
            .collect()
        })
        .map_err(words)?;
    for (start, end) in cut {
        for (start, end) in [(start, from), (to, end)] {
            if start < end {
                c.execute(
                    "INSERT INTO bar_spans(dataset, from_utc, to_utc, session) VALUES (?, ?, ?, ?)",
                    params![pull.dataset, start, end, session],
                )
                .map_err(words)?;
            }
        }
    }
    Ok(())
}

/// How far a bars pull's answer is held: to its ask's end but a session still
/// owed after its `newest` bar ([`crate::hub::returned_through`]).
fn bars_through(pull: &Logged, newest: Option<i64>) -> Result<i64, String> {
    let text = |name: &str| {
        pull.ask[name]
            .as_str()
            .ok_or_else(|| format!("no {name} in the ask"))
    };
    let (from, to) = pull.ask["from"]
        .as_i64()
        .zip(pull.ask["to"].as_i64())
        .ok_or("no span in the ask")?;
    let (class, symbol, interval) = (text("class")?, text("symbol")?, text("interval")?);
    let word = InstrumentClass::of_wire(class).ok_or(format!("class {class}"))?;
    let tier = Interval::from_wire(interval).ok_or(format!("interval {interval}"))?;
    let session = span_session(pull)?;
    let read_in = EquitySession::of_wire(session).ok_or(format!("session {session}"))?;
    let provider = stored(&pull.provider).ok_or(format!("provider {}", pull.provider))?;
    let on = (symbol, word, read_in);
    let grants = crate::hub::grants::Grants::default();
    let to = crate::hub::held_to(provider, on, tier, &grants, to, pull.at_utc);
    let newest = newest.map(|time| OHLCV {
        time,
        ..OHLCV::default()
    });
    Ok(crate::hub::returned_through(
        on,
        tier.timeframe(),
        provider,
        &grants,
        (from, to),
        newest.as_slice(),
        pull.at_utc,
    ))
}

/// What the rows' file holds of a pull the log keeps no answer for: the span its
/// write covered, and its dataset's rows.
pub(super) struct Stood {
    span: (i64, i64),
    rows: usize,
}

/// `pull`'s [`Stood`] by the rows in its span; `None` where they are not there:
/// fewer than its vendor answered, or none.
fn stood(rows: &duckdb::Connection, pull: &Logged) -> Result<Option<Stood>, String> {
    let text = |name: &str| pull.ask[name].as_str().unwrap_or_default();
    let span = pull.ask["from"].as_i64().zip(pull.ask["to"].as_i64());
    let (table, at) = match pull.product.as_str() {
        "bars" => match Interval::from_wire(text("interval")) {
            Some(interval) => (layout::bars_table(interval), "t"),
            None => return Ok(None),
        },
        "chains" if !pull.ask["day"].is_null() => ("chains", "ts_us // 1000000"),
        _ => ("products", "ts_utc"),
    };
    let ranged = span.filter(|_| !text("tail").contains('?') && !taped(&pull.product));
    let (from, to) = match ranged {
        // A chain's snapshot, whose pull has no span, stands at its own second.
        _ if table == "chains" => (pull.at_utc, pull.at_utc + 1),
        Some(span) if span.0 < span.1 => span,
        // Every row its dataset holds: a now history's are its answers, a tape's
        // alone say what was watched, and a push that claimed no span has some.
        _ => (i64::MIN, i64::MAX),
    };
    let (first, newest, held, all): (Option<i64>, Option<i64>, i64, i64) = rows
        .query_row(
            &format!(
                "SELECT min({at}), max({at}) FILTER (inside), count(*) FILTER (inside), count(*) \
                 FROM (SELECT *, {at} >= ? AND {at} < ? AS inside FROM {table} WHERE dataset = ?)"
            ),
            duckdb::params![from, to, pull.dataset],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .map_err(|e| e.to_string())?;
    let (Some(first), Some(newest)) = (first, newest) else {
        return Ok(None);
    };
    // A local pull's rows may since have been pruned, and a now answer is one row.
    if pull.ask["local"] != true && to < i64::MAX && held < pull.rows {
        return Ok(None);
    }
    let span = match ranged {
        _ if pull.product == "bars" => (from, bars_through(pull, Some(newest))?),
        // From the first row left: a trim cut what was before it.
        Some((from, to)) if from < to => (from.max(first), to),
        Some(none) => none,
        None => (first, newest + 1),
    };
    Ok(Some(Stood {
        span,
        rows: all.try_into().unwrap_or_default(),
    }))
}

/// An `ok` or `empty` pull's coverage, read off its ask: where none `stood`, no
/// rows, its span held but a session still owed ([`bars_through`]).
fn coverage(c: &Connection, pull: &Logged, stood: Option<Stood>) -> Result<(), String> {
    let text = |name: &str| {
        pull.ask[name]
            .as_str()
            .ok_or_else(|| format!("no {name} in the ask"))
    };
    let span = pull.ask["from"].as_i64().zip(pull.ask["to"].as_i64());
    match pull.product.as_str() {
        "bars" => {
            let (class, symbol, interval) = (text("class")?, text("symbol")?, text("interval")?);
            let session = span_session(pull)?;
            let (from, to) = match &stood {
                Some(stood) => stood.span,
                None => (
                    span.ok_or("no span in the ask")?.0,
                    bars_through(pull, None)?,
                ),
            };
            if from >= to {
                return Ok(());
            }
            let (rows, had): (usize, bool) = c
                .prepare_cached("SELECT rows FROM bars WHERE id = ?")
                .and_then(|mut rows| {
                    rows.query_row([pull.dataset], |r| r.get::<_, i64>(0))
                        .optional()
                })
                .map_err(words)?
                .map_or((0, false), |rows| {
                    (rows.try_into().unwrap_or_default(), true)
                });
            put_bars_row(
                c,
                pull.dataset,
                &pull.provider,
                class,
                symbol,
                interval,
                text("adjustment")?,
                stood.map_or(rows, |stood| stood.rows),
            )?;
            let mine: Vec<(i64, i64)> = if had {
                bar_spans(c, pull.dataset)?
                    .into_iter()
                    .filter(|span| span.2.as_deref() == Some(session))
                    .map(|span| (span.0, span.1))
                    .collect()
            } else {
                Vec::new()
            };
            c.execute(
                "DELETE FROM bar_spans WHERE dataset = ? AND session = ?",
                params![pull.dataset, session],
            )
            .map_err(words)?;
            for (from, to) in union(&mine, (from, to)) {
                c.execute(
                    "INSERT INTO bar_spans(dataset, from_utc, to_utc, session) VALUES (?, ?, ?, ?)",
                    params![pull.dataset, from, to, session],
                )
                .map_err(words)?;
            }
            Ok(())
        }
        "chains" if !pull.ask["day"].is_null() => {
            let underlying: Subject = text("underlying")?.parse()?;
            let provider = stored(&pull.provider).ok_or(format!("provider {}", pull.provider))?;
            let rows: i64 = c
                .prepare_cached("SELECT rows FROM chains WHERE id = ?")
                .and_then(|mut rows| rows.query_row([pull.dataset], |r| r.get(0)).optional())
                .map_err(words)?
                .unwrap_or_default();
            put_chain_day(
                c,
                pull.dataset,
                provider,
                &underlying,
                stood.map_or(rows.try_into().unwrap_or_default(), |stood| stood.rows),
                text("day")?,
            )
        }
        "listed" | "series" | "files" | "listings" | "holdings_13f" | "test" => Ok(()),
        product => {
            let Ok(tail) = text("tail") else {
                return Ok(());
            };
            let span = match (&stood, span) {
                (Some(stood), _) => stood.span,
                // A now history's rows are its answers, and a span no row stands
                // for reads as nothing held.
                (None, Some((from, to))) if !tail.contains('?') && from < to.min(pull.at_utc) => {
                    (from, to.min(pull.at_utc))
                }
                _ => return Ok(()),
            };
            let held = range_span(c, pull.dataset)?;
            put_events(
                c,
                pull.dataset,
                product,
                &pull.provider,
                text("class")?,
                tail,
                grown(held, span),
                stood.map(|stood| stood.rows),
            )
        }
    }
}

/// The pulls of `waiting` the log keeps no answer for whose rows stand, read
/// before any of them is applied. A dataset `c` holds under a pull still to drop
/// it (`gone`) has only the rows to drop.
fn standing(
    c: &Connection,
    rows: &duckdb::Connection,
    waiting: &[Logged],
    gone: &HashMap<i64, i64>,
) -> Result<HashMap<i64, Stood>, String> {
    let mut standing = HashMap::new();
    for pull in waiting.iter().filter(|pull| pull.status == "ok") {
        let read = |format: &str| {
            super::registers(format)
                || parses(format)
                || stored(&pull.provider).is_some_and(|p| raw::parses(p, format))
        };
        if pull.format.as_deref().is_some_and(read)
            || (gone.contains_key(&pull.dataset) && exists(c, pull.dataset)?)
        {
            continue;
        }
        if let Some(stood) = stood(rows, pull)? {
            standing.insert(pull.id, stood);
        }
    }
    Ok(standing)
}

/// Every pull not in `applied` applied, before the store's first read;
/// `dumped` is [`Pulls::dumped`], read once for them all. What a later pull
/// drops (a replaced series, a forgotten product) is passed over as a dump's is.
pub(super) fn replay(
    c: &mut Connection,
    rows: &mut duckdb::Connection,
    pulls: &Pulls,
    dumped: &HashMap<i64, i64>,
) -> Result<(), String> {
    let waiting = pulls
        .unapplied(&applied(c)?)
        .map_err(|e| format!("{}: {e}", super::pulls::FILE))?;
    let gone: HashMap<i64, i64> = (waiting.iter())
        .filter(|pull| {
            pull.ask["forget"] == true
                || (pull.product == "bars"
                    && pull.ask["replace"] == true
                    && matches!(pull.status.as_str(), "ok" | "empty"))
        })
        .map(|pull| (pull.dataset, pull.id - 1))
        .collect();
    let mut standing = standing(c, rows, &waiting, &gone)?;
    let mut dumped = dumped.clone();
    for (dataset, through) in gone {
        let covered = dumped.entry(dataset).or_default();
        *covered = through.max(*covered);
    }
    for (n, chunk) in waiting.chunks(REPLAY_CHUNK).enumerate() {
        let tx = c.transaction().map_err(words)?;
        for pull in chunk {
            let stood = standing.remove(&pull.id);
            let error = match apply_on_open(&tx, rows, pulls, pull, &dumped, stood) {
                Applied::Clean => None,
                Applied::Failed(why) => Some(why),
                Applied::Dumped => Some(DUMPED.to_string()),
            };
            mark_applied(&tx, pull.id, pull.dataset, error.as_deref())?;
        }
        tx.commit().map_err(words)?;
        log::info!(
            "store: applied {} of {} pulls",
            (n * REPLAY_CHUNK + chunk.len()),
            waiting.len()
        );
    }
    Ok(())
}
