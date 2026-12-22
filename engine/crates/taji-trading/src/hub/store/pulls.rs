//! `<root>/pulls.db`, the money record: one row per vendor fetch, `pending`
//! with its expected cost on the calling task before the call, completed after
//! it, two commits apart from anything derived. An open marks every `pending`
//! `lost`, and spend keeps its cost. The spend is the sum of `cost_usd`; a
//! dataset's [`Fetch`]es are its answered pulls. A write with no vendor call
//! behind it (a registration, a synthetic series) logs a free pull marked
//! `local` in its ask: when it landed and in what words, no fetch. A provider
//! that offers its answer raw has it kept: `format`, the pages back to back in
//! `body` (zstd), `body_len` uncompressed; a replay parses it with no vendor. An
//! answer that would not parse ends `unparsed`, its bytes and its cost kept: an
//! open tries the parser again, and a metered read reads them rather than buy them
//! twice ([`Pulls::unparsed`]). A registration's answer is kept once in `bodies`
//! under its SHA-256, which its ask names as `body`, however many registrations
//! hold the same bytes; the dump that leaves no pull naming it standing frees it.
//! A gated buy's cost is reserved until the
//! pull rows that carry it are written ([`Reservation`]), so buys gated at
//! once never pass the ceiling together. A plugin's buy's pull names the
//! plugin and its call's desk in `buyers`, never in `ask`, so a kept answer
//! matches whoever asks it again; its spend is the pulls naming it and its
//! holds, held to its own ceiling in the same step as the device's.

use std::collections::HashMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError, TryLockError};

use bytes::Bytes;
use rusqlite::{Connection, OptionalExtension, params};
use rust_decimal::Decimal;
use serde_json::Value;
use taji_brokerage::traits::Raw;
use taji_plugin::vendor::Buyer;

use super::Declined;
use super::ledger::Fetch;
use crate::error::TradingError;
#[cfg(test)]
use taji_types::Timeframe;

/// The log's file under the store's root.
pub const FILE: &str = "pulls.db";

/// `pulls.product` of a vendor's "is this symbol listed" probe: no fetch of
/// the series it is logged under.
pub(in crate::hub) const LISTED: &str = "listed";

const SCHEMA_SQL: &str = include_str!("pulls.sql");

/// [`Pulls::reserve`]'s answer: what was spent and the reservation made, or
/// the refusal.
type Reserved = Result<(Decimal, Option<Arc<Reservation>>), Declined>;

/// Dollars of the device and of each plugin among them.
#[derive(Debug, Default)]
struct Tally {
    device: Decimal,
    plugins: HashMap<String, Decimal>,
}

impl Tally {
    fn add(&mut self, plugin: Option<&str>, usd: Decimal) {
        self.device += usd;
        if let Some(plugin) = plugin {
            *self.plugins.entry(plugin.to_owned()).or_default() += usd;
        }
    }

    fn of(&self, plugin: &str) -> Decimal {
        self.plugins.get(plugin).copied().unwrap_or_default()
    }
}

/// One root's log. A pull's two commits measure under 0.2 ms, so they run on
/// the calling task behind one mutex; a read a write would stall takes its
/// own connection ([`Self::reading`]).
pub(super) struct Pulls {
    conn: Mutex<Connection>,
    /// What [`Self::conn`] opened, for the reader.
    file: PathBuf,
    reader: OnceLock<Mutex<Connection>>,
    /// What the gated buys hold that no row carries yet. Taken before `conn`.
    reserved: Mutex<Tally>,
    /// The sum of every row's `cost_usd`, kept as rows are begun and raised.
    spent: Mutex<Tally>,
    /// How many times [`Self::dumped`] read the dumps.
    #[cfg(test)]
    dumped_reads: std::sync::atomic::AtomicUsize,
}

impl Pulls {
    /// `root`'s log, a `file:…?vfs=memdb` database for an in-memory store.
    pub(super) fn open(root: &Path, memory: bool) -> Result<Self, String> {
        let words = |e: rusqlite::Error| format!("{}: {e}", root.join(FILE).display());
        let file = if memory {
            PathBuf::from(super::db::memdb(root, FILE))
        } else {
            root.join(FILE)
        };
        let c = Connection::open(&file).map_err(words)?;
        // In this order: the page size holds only before the first page, and
        // WAL writes that page.
        c.execute_batch(
            "PRAGMA page_size = 16384; PRAGMA journal_mode = WAL; PRAGMA synchronous = NORMAL;",
        )
        .map_err(words)?;
        c.execute_batch(SCHEMA_SQL).map_err(words)?;
        c.execute(
            "UPDATE pulls SET status = 'lost' WHERE status = 'pending'",
            [],
        )
        .map_err(words)?;
        let spent = spend_in(&c).map_err(|e| format!("{FILE}: {e}"))?;
        Ok(Self {
            conn: Mutex::new(c),
            file,
            reader: OnceLock::new(),
            reserved: Mutex::default(),
            spent: Mutex::new(spent),
            #[cfg(test)]
            dumped_reads: std::sync::atomic::AtomicUsize::new(0),
        })
    }

    fn conn(&self) -> MutexGuard<'_, Connection> {
        self.conn.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The log's connection where no write holds it, else the reader's, opened
    /// on the first read a write would stall: a write holding the log (a 64 MB
    /// kept body) never stalls a chart, and a process of a thousand roots (a
    /// test's) holds no reader per root, which took it past the 10,240 files
    /// `posix_spawn` takes.
    fn reading(&self) -> Result<MutexGuard<'_, Connection>, String> {
        match self.conn.try_lock() {
            Ok(c) => return Ok(c),
            Err(TryLockError::Poisoned(c)) => return Ok(c.into_inner()),
            Err(TryLockError::WouldBlock) => {}
        }
        let reader = match self.reader.get() {
            Some(reader) => reader,
            None => {
                let c = Connection::open(&self.file).map_err(|e| e.to_string())?;
                // A memdb has no WAL: its reader waits out a write.
                c.busy_timeout(std::time::Duration::from_secs(5))
                    .map_err(|e| e.to_string())?;
                self.reader.get_or_init(|| Mutex::new(c))
            }
        };
        Ok(reader.lock().unwrap_or_else(PoisonError::into_inner))
    }

    fn reserved(&self) -> MutexGuard<'_, Tally> {
        self.reserved.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn spent(&self) -> MutexGuard<'_, Tally> {
        self.spent.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The spend, the rows' and what buys hold, then, where `cost_usd` more
    /// stays within `ceiling` and, for a plugin's buy, the plugin's own spend
    /// and holds plus `cost_usd` within its ceiling, `cost_usd` reserved
    /// against both in one step unless `quote` or nothing to pay.
    pub(super) fn reserve(
        self: &Arc<Self>,
        cost_usd: Decimal,
        ceiling: Decimal,
        quote: bool,
        plugin: Option<(&str, Decimal)>,
    ) -> Reserved {
        let mut reserved = self.reserved();
        let (spent, its) = {
            let rows = self.spent();
            (rows.device, plugin.map(|(id, _)| rows.of(id)))
        };
        if let (Some((id, its_ceiling)), Some(its)) = (plugin, its) {
            let its = its + reserved.of(id);
            if its + cost_usd > its_ceiling {
                return Err(Declined::Plugin(its));
            }
        }
        let spent = spent + reserved.device;
        if spent + cost_usd > ceiling {
            return Err(Declined::Over(spent));
        }
        if quote || cost_usd.is_zero() {
            return Ok((spent, None));
        }
        let plugin = plugin.map(|(id, _)| id.to_owned());
        reserved.add(plugin.as_deref(), cost_usd);
        let held = Reservation {
            pulls: self.clone(),
            plugin,
            left: Mutex::new(cost_usd),
        };
        Ok((spent, Some(Arc::new(held))))
    }

    fn begin(&self, ask: &PullAsk<'_>, buyer: Option<&Buyer>) -> Result<i64, String> {
        let words = |e: rusqlite::Error| e.to_string();
        let mut c = self.conn();
        let tx = c.transaction().map_err(words)?;
        tx.prepare_cached(
            "INSERT INTO pulls(at_utc, status, provider, product, dataset, ask, cost_usd) \
             VALUES (?, 'pending', ?, ?, ?, jsonb(?), ?)",
        )
        .and_then(|mut insert| {
            insert.execute(params![
                ask.at_utc,
                ask.provider,
                ask.product,
                super::layout::dataset_id(ask.dataset),
                ask.ask.to_string(),
                ask.cost_usd.normalize().to_string(),
            ])
        })
        .map_err(words)?;
        let id = tx.last_insert_rowid();
        if let Some(buyer) = buyer {
            tx.prepare_cached("INSERT INTO buyers(pull, plugin, desk) VALUES (?, ?, ?)")
                .and_then(|mut insert| insert.execute(params![id, buyer.plugin, buyer.desk]))
                .map_err(words)?;
        }
        tx.commit().map_err(words)?;
        self.spent()
            .add(buyer.map(|b| b.plugin.as_str()), ask.cost_usd);
        Ok(id)
    }

    /// The pull ended, at the instant answered.
    fn complete(
        &self,
        id: i64,
        status: &str,
        rows: usize,
        request: &[Value],
        body: Option<&Body>,
    ) -> i64 {
        let done = taji_types::clock::now().as_second();
        let request = Value::from(request).to_string();
        let rows = i64::try_from(rows).unwrap_or(i64::MAX);
        let updated = self
            .conn()
            .prepare_cached(
                "UPDATE pulls SET status = ?, done_utc = ?, rows = ?, request = jsonb(?), \
                 format = ?, body = ?, body_len = ? WHERE id = ?",
            )
            .and_then(|mut update| {
                update.execute(params![
                    status,
                    done,
                    rows,
                    request,
                    body.map(|body| body.format),
                    body.map(|body| &body.zstd),
                    body.map(|body| body.len),
                    id
                ])
            });
        // Left `pending`: the next open marks it `lost`, and spend keeps its cost.
        if let Err(why) = updated {
            log::warn!("pulls: {id} not completed {status}: {why}");
        }
        done
    }

    /// The pull's bill is `cost_usd`, its quote `quote`: the spend takes the raise
    /// whether or not the row does, since the vendor billed it either way.
    fn raise_cost(&self, id: i64, plugin: Option<&str>, quote: Decimal, cost_usd: Decimal) {
        self.spent().add(plugin, cost_usd - quote);
        if let Err(why) = self.conn().execute(
            "UPDATE pulls SET cost_usd = ? WHERE id = ?",
            params![cost_usd.normalize().to_string(), id],
        ) {
            log::warn!("pulls: {id} cost not raised to {cost_usd}: {why}");
        }
    }

    /// The sum of every row's `cost_usd`.
    pub(super) fn spend(&self) -> Decimal {
        self.spent().device
    }

    /// The sum of `cost_usd` over the rows naming `plugin`.
    pub(super) fn spend_of(&self, plugin: &str) -> Decimal {
        self.spent().of(plugin)
    }

    /// `dataset`'s answered pulls whose ask reaches into `span` (all of them
    /// with none), and its newest answer and vendor words over all of them.
    pub(super) fn answered(
        &self,
        dataset: i64,
        span: Option<(i64, i64)>,
    ) -> Result<Answered, String> {
        let words = |e: rusqlite::Error| e.to_string();
        let (from, to) = span.unwrap_or((i64::MIN, i64::MAX));
        let c = self.reading()?;
        let mut answered = Answered::default();
        let of = "FROM pulls WHERE dataset = ?1 AND status IN ('ok', 'empty') AND product <> ?2";
        answered.newest = c
            .prepare_cached(&format!("SELECT at_utc {of} ORDER BY id DESC LIMIT 1"))
            .and_then(|mut q| {
                q.query_row(params![dataset, LISTED], |r| r.get(0))
                    .optional()
            })
            .map_err(words)?;
        // A write that states no vendor keeps the words the series has.
        answered.vendor = c
            .prepare_cached(&format!(
                "SELECT ask ->> 'vendor_dataset', ask ->> 'tier' {of} \
                 AND (ask ->> 'local' IS NULL OR ask ->> 'vendor_dataset' IS NOT NULL \
                 OR ask ->> 'tier' IS NOT NULL) ORDER BY id DESC LIMIT 1"
            ))
            .and_then(|mut q| {
                q.query_row(params![dataset, LISTED], |r| Ok((r.get(0)?, r.get(1)?)))
                    .optional()
            })
            .map_err(words)?
            .unwrap_or_default();
        let mut rows = c
            .prepare_cached(&format!(
                "SELECT at_utc, coalesce(ask ->> 'from', at_utc), coalesce(ask ->> 'to', at_utc), \
                 rows, cost_usd, ask ->> 'local' {of} \
                 AND coalesce(ask ->> 'to', at_utc) > ?3 AND coalesce(ask ->> 'from', at_utc) < ?4 \
                 ORDER BY id"
            ))
            .map_err(words)?;
        let rows = rows
            .query_map(params![dataset, LISTED, from, to], |r| {
                Ok((
                    Fetch {
                        at_utc: r.get(0)?,
                        from: r.get(1)?,
                        to: r.get(2)?,
                        rows: r.get::<_, i64>(3)?.try_into().unwrap_or_default(),
                        cost_usd: usd(&r.get::<_, String>(4)?),
                    },
                    r.get::<_, Option<i64>>(5)?.is_some(),
                ))
            })
            .map_err(words)?;
        for row in rows {
            let (fetch, local) = row.map_err(words)?;
            answered.spent += fetch.cost_usd;
            if !local {
                answered.fetches.push(fetch);
            }
        }
        Ok(answered)
    }

    /// `span` of `dataset` newly answered with rows ([`Self::merge`]).
    pub(super) fn add(&self, dataset: i64, span: (i64, i64)) -> Result<(), String> {
        self.merge("added", dataset, span)
    }

    /// Every span of `dataset` newly answered with rows, sorted and disjoint.
    pub(super) fn added(&self, dataset: i64) -> Result<Vec<(i64, i64)>, String> {
        self.spans("added", dataset)
    }

    /// `span` of `dataset` lost to another member's rows ([`Self::merge`]).
    pub(super) fn hedge(&self, dataset: i64, span: (i64, i64)) -> Result<(), String> {
        self.merge("hedged", dataset, span)
    }

    /// Every span of `dataset` lost to another member's rows, sorted and
    /// disjoint.
    pub(super) fn hedged(&self, dataset: i64) -> Result<Vec<(i64, i64)>, String> {
        self.spans("hedged", dataset)
    }

    /// `dataset`'s lost spans less `span`.
    pub(super) fn unhedge(&self, dataset: i64, span: (i64, i64)) -> Result<(), String> {
        self.cut("hedged", dataset, span)
    }

    /// `dataset`'s spans answered with rows less `span`.
    pub(super) fn unadd(&self, dataset: i64, span: (i64, i64)) -> Result<(), String> {
        self.cut("added", dataset, span)
    }

    /// `dataset`'s spans in `table` less `span`.
    fn cut(&self, table: &str, dataset: i64, span: (i64, i64)) -> Result<(), String> {
        let mut c = self.conn();
        let words = |e: rusqlite::Error| e.to_string();
        let tx = c.transaction().map_err(words)?;
        let cut: Vec<(i64, i64)> = tx
            .prepare_cached(&format!(
                "DELETE FROM {table} WHERE dataset = ?1 AND from_utc < ?3 AND to_utc > ?2 \
                 RETURNING from_utc, to_utc"
            ))
            .map_err(words)?
            .query_map(params![dataset, span.0, span.1], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })
            .map_err(words)?
            .collect::<Result<_, _>>()
            .map_err(words)?;
        for (from, to) in cut {
            for rest in [(from, span.0), (span.1, to)] {
                if rest.0 < rest.1 {
                    tx.execute(
                        &format!("INSERT INTO {table}(dataset, from_utc, to_utc) VALUES (?, ?, ?)"),
                        params![dataset, rest.0, rest.1],
                    )
                    .map_err(words)?;
                }
            }
        }
        tx.commit().map_err(words)
    }

    /// `span` of `dataset` into `table`, merged with every span it overlaps
    /// or touches, so `dataset`'s spans stay disjoint: a live series writes
    /// one a minute.
    fn merge(&self, table: &str, dataset: i64, span: (i64, i64)) -> Result<(), String> {
        let mut c = self.conn();
        let words = |e: rusqlite::Error| e.to_string();
        let tx = c.transaction().map_err(words)?;
        let (from, to): (Option<i64>, Option<i64>) = tx
            .query_row(
                &format!(
                    "SELECT min(from_utc), max(to_utc) FROM {table} \
                     WHERE dataset = ?1 AND from_utc <= ?3 AND to_utc >= ?2"
                ),
                params![dataset, span.0, span.1],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .map_err(words)?;
        tx.execute(
            &format!("DELETE FROM {table} WHERE dataset = ?1 AND from_utc <= ?3 AND to_utc >= ?2"),
            params![dataset, span.0, span.1],
        )
        .map_err(words)?;
        tx.execute(
            &format!("INSERT INTO {table}(dataset, from_utc, to_utc) VALUES (?, ?, ?)"),
            params![
                dataset,
                from.map_or(span.0, |f| f.min(span.0)),
                to.map_or(span.1, |t| t.max(span.1))
            ],
        )
        .map_err(words)?;
        tx.commit().map_err(words)
    }

    /// `dataset`'s spans in `table`, sorted.
    fn spans(&self, table: &str, dataset: i64) -> Result<Vec<(i64, i64)>, String> {
        let c = self.reading()?;
        let mut rows = c
            .prepare_cached(&format!(
                "SELECT from_utc, to_utc FROM {table} WHERE dataset = ? ORDER BY from_utc"
            ))
            .map_err(|e| e.to_string())?;
        rows.query_map([dataset], |r| Ok((r.get(0)?, r.get(1)?)))
            .map_err(|e| e.to_string())?
            .collect::<Result<_, _>>()
            .map_err(|e| e.to_string())
    }

    /// `dataset`'s newest ended pulls whose ask spans into `span` (one with no
    /// span always does), each with whether the vendor answered: those a write
    /// of `span` may stand on. An older one was applied before this run, or by
    /// the open that began it; one a dump covers ([`Self::dump`]) is not one.
    pub(super) fn ended(
        &self,
        dataset: i64,
        span: Option<(i64, i64)>,
    ) -> Result<Vec<(i64, bool)>, String> {
        let c = self.conn();
        let mut rows = c
            .prepare_cached(
                "SELECT id, status, ask ->> 'from', ask ->> 'to' FROM pulls \
                 WHERE dataset = ?1 AND status <> 'pending' AND product <> ?2 \
                 AND id > coalesce((SELECT max(through_pull_id) FROM dumps WHERE dataset = ?1), 0) \
                 ORDER BY id DESC LIMIT 64",
            )
            .map_err(|e| e.to_string())?;
        let rows = rows
            .query_map(params![dataset, LISTED], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, Option<i64>>(2)?,
                    r.get::<_, Option<i64>>(3)?,
                ))
            })
            .map_err(|e| e.to_string())?;
        let mut out = Vec::new();
        for row in rows {
            let (id, status, from, to) = row.map_err(|e| e.to_string())?;
            let inside = match (span, from.zip(to)) {
                // An empty span is its instant: a write holding none of its pull's span takes it in.
                (Some(span), Some(asked)) => asked.0 < span.1.max(span.0 + 1) && span.0 < asked.1,
                _ => true,
            };
            if inside {
                out.push((id, matches!(status.as_str(), "ok" | "empty")));
            }
        }
        Ok(out)
    }

    /// A free pull, already over: `ask` with no vendor call behind it, on
    /// `buyer`'s buy where one wrote it.
    pub(super) fn local(
        &self,
        ask: &PullAsk<'_>,
        rows: usize,
        buyer: Option<&Buyer>,
    ) -> Result<i64, String> {
        let id = self.begin(ask, buyer)?;
        let status = if rows == 0 { "empty" } else { "ok" };
        self.complete(id, status, rows, &[], None);
        Ok(id)
    }

    /// `ask`'s dataset's newest pull grown by `rows` to cover `span`, answered
    /// at `ask.at_utc`, where it is an answered free pull no dump covers whose
    /// ask reaches `span`'s start: a contiguous run of pushes is one pull, so
    /// [`Self::answered`] reads one row a run. Its id; `None` where none grew.
    pub(super) fn extended(
        &self,
        ask: &PullAsk<'_>,
        span: (i64, i64),
        rows: usize,
    ) -> Result<Option<i64>, String> {
        let rows = i64::try_from(rows).unwrap_or(i64::MAX);
        self.conn()
            .prepare_cached(
                "UPDATE pulls SET at_utc = ?2, done_utc = ?3, rows = rows + ?4, \
                 status = CASE WHEN rows + ?4 > 0 THEN 'ok' ELSE status END, \
                 ask = jsonb_set(ask, '$.from', min(ask ->> 'from', ?5), \
                 '$.to', max(ask ->> 'to', ?6)) \
                 WHERE id = (SELECT max(id) FROM pulls WHERE dataset = ?1 AND product <> ?7) \
                 AND status IN ('ok', 'empty') AND ask ->> 'local' AND ask ->> 'to' >= ?5 \
                 AND id > coalesce((SELECT max(through_pull_id) FROM dumps WHERE dataset = ?1), 0) \
                 RETURNING id",
            )
            .and_then(|mut grow| {
                grow.query_row(
                    params![
                        super::layout::dataset_id(ask.dataset),
                        ask.at_utc,
                        taji_types::clock::now().as_second(),
                        rows,
                        span.0,
                        span.1,
                        LISTED,
                    ],
                    |r| r.get(0),
                )
                .optional()
            })
            .map_err(|e| e.to_string())
    }

    /// A registration's free pull, already over, its answer `bytes` of `format`
    /// kept in `bodies` unless the same bytes are, with the pull in one
    /// transaction.
    pub(super) fn registered(
        &self,
        ask: &PullAsk<'_>,
        rows: usize,
        format: &'static str,
        bytes: &[u8],
    ) -> Result<i64, String> {
        use sha2::{Digest, Sha256};
        let words = |e: rusqlite::Error| e.to_string();
        let hash: String = Sha256::digest(bytes)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        let body = Body::of(format, &[Bytes::copy_from_slice(bytes)]).map_err(|e| e.to_string())?;
        let mut named = ask.ask.clone();
        named["body"] = hash.clone().into();
        let mut c = self.conn();
        let tx = c.transaction().map_err(words)?;
        tx.execute(
            "INSERT INTO bodies(hash, body, body_len) VALUES (?, ?, ?) ON CONFLICT DO NOTHING",
            params![hash, body.zstd, body.len],
        )
        .map_err(words)?;
        tx.execute(
            "INSERT INTO pulls(at_utc, done_utc, status, provider, product, dataset, ask, \
             request, rows, cost_usd, format) \
             VALUES (?, ?, 'ok', ?, ?, ?, jsonb(?), jsonb('[]'), ?, ?, ?)",
            params![
                ask.at_utc,
                taji_types::clock::now().as_second(),
                ask.provider,
                ask.product,
                super::layout::dataset_id(ask.dataset),
                named.to_string(),
                i64::try_from(rows).unwrap_or(i64::MAX),
                ask.cost_usd.normalize().to_string(),
                format,
            ],
        )
        .map_err(words)?;
        let id = tx.last_insert_rowid();
        tx.commit().map_err(words)?;
        self.spent().add(None, ask.cost_usd);
        Ok(id)
    }

    /// The pull's answer, uncompressed: its own, or the registration's it names.
    pub(super) fn body(&self, id: i64) -> Result<Bytes, String> {
        let body: Vec<u8> = self
            .conn()
            .prepare_cached(
                "SELECT coalesce(p.body, b.body) FROM pulls p \
                 LEFT JOIN bodies b ON b.hash = p.ask ->> 'body' WHERE p.id = ?",
            )
            .and_then(|mut body| body.query_row([id], |r| r.get(0)))
            .map_err(|e| e.to_string())?;
        zstd::decode_all(body.as_slice())
            .map(Bytes::from)
            .map_err(|e| format!("body: {e}"))
    }

    /// The newest answer to exactly `ask` of `dataset` no parser has read and no
    /// dump covers.
    pub(super) fn unparsed(&self, dataset: i64, ask: &Value) -> Result<Option<Unparsed>, String> {
        let row = self
            .conn()
            .prepare_cached(
                "SELECT id, at_utc, done_utc, format, body FROM pulls \
                 WHERE dataset = ?1 AND status = 'unparsed' AND body IS NOT NULL \
                 AND ask = jsonb(?2) \
                 AND id > coalesce((SELECT max(through_pull_id) FROM dumps WHERE dataset = ?1), 0) \
                 ORDER BY id DESC LIMIT 1",
            )
            .and_then(|mut newest| {
                newest
                    .query_row(params![dataset, ask.to_string()], |r| {
                        Ok((
                            r.get::<_, i64>(0)?,
                            r.get::<_, i64>(1)?,
                            r.get::<_, Option<i64>>(2)?,
                            r.get::<_, String>(3)?,
                            r.get::<_, Vec<u8>>(4)?,
                        ))
                    })
                    .optional()
            })
            .map_err(|e| e.to_string())?;
        row.map(|(id, at_utc, done, format, body)| {
            Ok(Unparsed {
                id,
                at_utc,
                done_utc: done.unwrap_or(at_utc),
                format,
                pages: zstd::decode_all(body.as_slice())
                    .map(Bytes::from)
                    .map_err(|e| format!("body: {e}"))?,
            })
        })
        .transpose()
    }

    /// An [`Pull::unparsed`] answer read at last: `ok`, `rows` what the reader
    /// counted (a replay counts none).
    pub(super) fn parsed(&self, id: i64, rows: usize) {
        let rows = i64::try_from(rows).unwrap_or(i64::MAX);
        let flipped = self.conn().execute(
            "UPDATE pulls SET status = 'ok', rows = ? WHERE id = ?",
            params![rows, id],
        );
        if let Err(why) = flipped {
            log::warn!("pulls: {id} not marked parsed: {why}");
        }
    }

    /// The pull's answer replaced its series whole: what a replay of it does.
    pub(super) fn replaced(&self, id: i64) -> Result<(), String> {
        self.conn()
            .prepare_cached(
                "UPDATE pulls SET ask = jsonb_set(ask, '$.replace', json('true')) WHERE id = ?",
            )
            .and_then(|mut mark| mark.execute([id]))
            .map(drop)
            .map_err(|e| e.to_string())
    }

    /// Logs the dump of `dataset`, through the newest pull today: the pull id a
    /// replay hides its rows up to. `None` where a pull of it, or of `range`
    /// whose fetch writes it, is `pending`. The spans it was answered with rows
    /// ([`Self::added`]) and a registration's body no pull left outside a dump
    /// names go in the same step.
    pub(super) fn dump(&self, dataset: i64, range: Option<i64>) -> Result<Option<i64>, String> {
        let words = |e: rusqlite::Error| e.to_string();
        let mut c = self.conn();
        let tx = c.transaction().map_err(words)?;
        if tx
            .prepare_cached("SELECT 1 FROM pulls WHERE dataset IN (?1, ?2) AND status = 'pending'")
            .and_then(|mut busy| busy.exists(params![dataset, range.unwrap_or(dataset)]))
            .map_err(words)?
        {
            return Ok(None);
        }
        let through: i64 = tx
            .query_row(
                "INSERT INTO dumps(at_utc, dataset, through_pull_id) \
                 VALUES (?, ?, (SELECT coalesce(max(id), 0) FROM pulls)) \
                 RETURNING through_pull_id",
                params![taji_types::clock::now().as_second(), dataset],
                |r| r.get(0),
            )
            .map_err(words)?;
        tx.execute("DELETE FROM added WHERE dataset = ?", [dataset])
            .map_err(words)?;
        tx.execute(
            "DELETE FROM bodies WHERE hash IN \
             (SELECT ask ->> 'body' FROM pulls WHERE dataset = ?1 AND id <= ?2) \
             AND NOT EXISTS (SELECT 1 FROM pulls p WHERE p.ask ->> 'body' = bodies.hash \
             AND p.id > coalesce((SELECT max(through_pull_id) FROM dumps d \
             WHERE d.dataset = p.dataset), 0))",
            params![dataset, through],
        )
        .map_err(words)?;
        tx.commit().map_err(words)?;
        Ok(Some(through))
    }

    /// The version of its plugin `provider`'s source was last seated at.
    pub(super) fn seated(&self, provider: &str) -> Result<Option<String>, String> {
        self.conn()
            .prepare_cached("SELECT version FROM seated WHERE provider = ?")
            .and_then(|mut seated| seated.query_row([provider], |r| r.get(0)).optional())
            .map_err(|e| e.to_string())
    }

    pub(super) fn seat(&self, provider: &str, version: &str) -> Result<(), String> {
        self.conn()
            .prepare_cached("INSERT OR REPLACE INTO seated VALUES (?, ?)")
            .and_then(|mut seat| seat.execute([provider, version]))
            .map(drop)
            .map_err(|e| e.to_string())
    }

    /// Whether a pull of `dataset` cost money.
    pub(super) fn paid(&self, dataset: i64) -> Result<bool, String> {
        self.conn()
            .prepare_cached("SELECT 1 FROM pulls WHERE dataset = ? AND CAST(cost_usd AS REAL) > 0")
            .and_then(|mut paid| paid.exists([dataset]))
            .map_err(|e| e.to_string())
    }

    /// The newest pull's id, 0 in a log of none.
    pub(super) fn newest(&self) -> Result<i64, String> {
        self.conn()
            .query_row("SELECT coalesce(max(id), 0) FROM pulls", [], |r| r.get(0))
            .map_err(|e| format!("{FILE}: {e}"))
    }

    /// The newest pull each dumped dataset's dumps cover.
    pub(super) fn dumped(&self) -> Result<std::collections::HashMap<i64, i64>, String> {
        #[cfg(test)]
        self.dumped_reads
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let c = self.conn();
        let mut rows = c
            .prepare_cached("SELECT dataset, max(through_pull_id) FROM dumps GROUP BY dataset")
            .map_err(|e| e.to_string())?;
        let rows = rows
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
            .map_err(|e| e.to_string())?;
        rows.map(|r| r.map_err(|e| e.to_string())).collect()
    }

    #[cfg(test)]
    pub(super) fn dumped_reads(&self) -> usize {
        self.dumped_reads.load(std::sync::atomic::Ordering::Relaxed)
    }

    /// Every pull not in `applied`, oldest first, its body unread.
    pub(super) fn unapplied(
        &self,
        applied: &std::collections::HashSet<i64>,
    ) -> Result<Vec<Logged>, String> {
        let c = self.conn();
        let mut rows = c
            .prepare(
                "SELECT id, status, provider, product, dataset, at_utc, json(ask), format, \
                 body IS NOT NULL OR ask ->> 'body' IS NOT NULL, done_utc, coalesce(rows, 0) \
                 FROM pulls ORDER BY id",
            )
            .map_err(|e| e.to_string())?;
        let rows = rows
            .query_map([], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, i64>(4)?,
                    r.get::<_, i64>(5)?,
                    r.get::<_, String>(6)?,
                    r.get::<_, Option<String>>(7)?,
                    r.get::<_, bool>(8)?,
                    r.get::<_, Option<i64>>(9)?,
                    r.get::<_, i64>(10)?,
                ))
            })
            .map_err(|e| e.to_string())?;
        let mut out = Vec::new();
        for row in rows {
            let (id, status, provider, product, dataset, at_utc, ask, format, bodied, done, rows) =
                row.map_err(|e| e.to_string())?;
            if !applied.contains(&id) {
                out.push(Logged {
                    id,
                    status,
                    provider,
                    product,
                    dataset,
                    at_utc,
                    done_utc: done.unwrap_or(at_utc),
                    ask: serde_json::from_str(&ask).unwrap_or(Value::Null),
                    format: format.filter(|_| bodied),
                    rows,
                });
            }
        }
        Ok(out)
    }

    /// Its WAL folded into the file: what a copy of the file waits for.
    pub(super) fn checkpoint(&self) -> Result<(), String> {
        self.conn()
            .execute_batch("PRAGMA wal_checkpoint(TRUNCATE)")
            .map_err(|e| e.to_string())
    }

    /// A row with `fetch`'s figures, answered: a test's seeded history.
    #[cfg(any(test, feature = "test-support"))]
    pub(super) fn seed(
        &self,
        dataset: &str,
        fetch: &Fetch,
        vendor: (Option<&str>, Option<&str>),
    ) -> Result<(), String> {
        let id = self.begin(
            &PullAsk {
                at_utc: fetch.at_utc,
                provider: "test",
                product: "test",
                dataset,
                ask: serde_json::json!({
                    "from": fetch.from,
                    "to": fetch.to,
                    "vendor_dataset": vendor.0,
                    "tier": vendor.1,
                }),
                cost_usd: fetch.cost_usd,
            },
            None,
        )?;
        let status = if fetch.rows == 0 { "empty" } else { "ok" };
        self.complete(id, status, fetch.rows, &[], None);
        Ok(())
    }

    /// The log at `root` with no store open, for a test to lay a past life in.
    #[cfg(test)]
    pub(super) fn open_for_test(root: &Path) -> Self {
        std::fs::create_dir_all(root).expect("a root");
        Self::open(root, false).expect("the log")
    }

    /// A bars pull of `series` over `piece`, left at `status`: its id.
    #[cfg(test)]
    pub(super) fn seed_status(
        &self,
        status: &str,
        series: &super::Series,
        piece: (i64, i64),
    ) -> i64 {
        let id = super::series_id(series);
        let pull = self
            .begin(
                &PullAsk {
                    at_utc: piece.1 + 86_400,
                    provider: series.provider.wire(),
                    product: "bars",
                    dataset: &id,
                    ask: serde_json::json!({
                        "symbol": series.symbol,
                        "class": series.class.wire(),
                        "interval": series.interval.wire(),
                        "adjustment": taji_brokerage::adjustment_word(series.adjustment),
                        "session": series.session.wire(),
                        "from": piece.0,
                        "to": piece.1,
                    }),
                    cost_usd: Decimal::ZERO,
                },
                None,
            )
            .expect("begun");
        if status != "pending" {
            self.complete(pull, status, usize::from(status == "ok"), &[], None);
        }
        pull
    }

    /// [`Self::seed_status`]'s `ok` pull of `series` over `piece`, answering
    /// `body` at `timeframe`.
    #[cfg(test)]
    pub(super) fn seed_body(
        &self,
        series: &super::Series,
        piece: (i64, i64),
        timeframe: Timeframe,
        body: Body,
    ) {
        let id = super::series_id(series);
        let pull = self
            .begin(
                &PullAsk {
                    at_utc: piece.1 + 86_400,
                    provider: series.provider.wire(),
                    product: "bars",
                    dataset: &id,
                    ask: serde_json::json!({
                        "symbol": series.symbol,
                        "class": series.class.wire(),
                        "interval": series.interval.wire(),
                        "adjustment": taji_brokerage::adjustment_word(series.adjustment),
                        "session": series.session.wire(),
                        "timeframe": timeframe.to_string(),
                        "from": piece.0,
                        "to": piece.1,
                    }),
                    cost_usd: Decimal::ZERO,
                },
                None,
            )
            .expect("begun");
        self.complete(pull, "ok", 1, &[], Some(&body));
    }

    /// The newest pull left at `status`: a past life's.
    #[cfg(test)]
    pub(super) fn left_at(&self, status: &str) {
        self.conn()
            .execute(
                "UPDATE pulls SET status = ? WHERE id = (SELECT max(id) FROM pulls)",
                [status],
            )
            .expect("the log");
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(super) fn rows(&self) -> Result<Vec<PullRow>, String> {
        let c = self.conn();
        let mut rows = c
            .prepare(
                "SELECT dataset, status, provider, product, json(ask), json(request), rows, \
                 cost_usd, done_utc, format, body, body_len, b.plugin, b.desk \
                 FROM pulls LEFT JOIN buyers b ON b.pull = pulls.id ORDER BY id",
            )
            .map_err(|e| e.to_string())?;
        let json = |text: Option<String>| {
            text.and_then(|text| serde_json::from_str(&text).ok())
                .unwrap_or(Value::Null)
        };
        let rows = rows
            .query_map([], |r| {
                Ok(PullRow {
                    dataset: r.get(0)?,
                    status: r.get(1)?,
                    provider: r.get(2)?,
                    product: r.get(3)?,
                    ask: json(r.get(4)?),
                    request: json(r.get(5)?),
                    rows: r.get(6)?,
                    cost_usd: usd(&r.get::<_, String>(7)?),
                    done_utc: r.get(8)?,
                    format: r.get(9)?,
                    body: r
                        .get::<_, Option<Vec<u8>>>(10)?
                        .and_then(|body| zstd::decode_all(body.as_slice()).ok()),
                    body_len: r.get(11)?,
                    plugin: r.get(12)?,
                    desk: r.get(13)?,
                })
            })
            .map_err(|e| e.to_string())?;
        rows.map(|r| r.map_err(|e| e.to_string())).collect()
    }
}

/// A pull's answer as `pulls.db` holds it.
pub(super) struct Body {
    pub format: &'static str,
    pub zstd: Vec<u8>,
    pub len: i64,
}

impl Body {
    /// `pages` back to back, compressed.
    pub(super) fn of(format: &'static str, pages: &[Bytes]) -> std::io::Result<Self> {
        let mut encoder = zstd::Encoder::new(Vec::new(), zstd::DEFAULT_COMPRESSION_LEVEL)?;
        for page in pages {
            encoder.write_all(page)?;
        }
        Ok(Self {
            format,
            zstd: encoder.finish()?,
            len: i64::try_from(pages.iter().map(Bytes::len).sum::<usize>()).unwrap_or(i64::MAX),
        })
    }
}

/// A `pulls.cost_usd`: [`Pulls::begin`]'s quote, or [`Pull::billed`] above it.
fn usd(text: &str) -> Decimal {
    Decimal::from_str(text).unwrap_or_else(|why| {
        log::warn!("pulls: cost {text} ({why})");
        Decimal::ZERO
    })
}

/// What the log says of a dataset: its fetches, what every pull of it cost, and
/// when the newest landed, in the vendor's dataset and tier.
#[derive(Debug, Default)]
pub(super) struct Answered {
    pub fetches: Vec<Fetch>,
    pub spent: Decimal,
    pub newest: Option<i64>,
    pub vendor: (Option<String>, Option<String>),
}

/// A pull as an open reads it.
pub(super) struct Logged {
    pub id: i64,
    pub status: String,
    pub provider: String,
    pub product: String,
    pub dataset: i64,
    pub at_utc: i64,
    pub done_utc: i64,
    pub ask: Value,
    /// The parser of its answer, where it holds one.
    pub format: Option<String>,
    pub rows: i64,
}

/// A kept answer no parser has read ([`Pulls::unparsed`]).
pub(in crate::hub) struct Unparsed {
    pub id: i64,
    pub at_utc: i64,
    pub done_utc: i64,
    pub format: String,
    pub pages: Bytes,
}

/// A row of the log, as a test reads it.
#[cfg(any(test, feature = "test-support"))]
#[derive(Debug, Clone, PartialEq)]
pub struct PullRow {
    pub dataset: i64,
    pub status: String,
    pub provider: String,
    pub product: String,
    pub ask: Value,
    pub request: Value,
    pub rows: Option<i64>,
    pub cost_usd: Decimal,
    pub done_utc: Option<i64>,
    pub format: Option<String>,
    /// The answer, uncompressed.
    pub body: Option<Vec<u8>>,
    pub body_len: Option<i64>,
    pub plugin: Option<String>,
    pub desk: Option<String>,
}

/// What a pull is written `pending` with.
pub struct PullAsk<'a> {
    pub at_utc: i64,
    pub provider: &'a str,
    pub product: &'a str,
    /// The dataset's key: `dataset` is its [`super::layout::dataset_id`].
    pub dataset: &'a str,
    /// The normalized ask, its span `from` and `to`.
    pub ask: Value,
    pub cost_usd: Decimal,
}

/// A pull in flight. Dropped uncompleted (the task cancelled mid-call), it
/// completes `lost`.
pub struct Pull {
    pulls: Arc<Pulls>,
    id: i64,
    /// The plugin whose buy it is, whose spend a raise counts in.
    plugin: Option<String>,
    request: Vec<Value>,
    quote: Decimal,
    open: bool,
}

impl Pull {
    /// The pending row naming `buyer`, its cost taken off `held` in the same step.
    pub(super) fn begin(
        pulls: Arc<Pulls>,
        ask: &PullAsk<'_>,
        held: Option<&Reservation>,
        buyer: Option<&Buyer>,
    ) -> Result<Self, String> {
        let id = match held {
            None => pulls.begin(ask, buyer)?,
            Some(held) => {
                let mut reserved = pulls.reserved();
                let id = pulls.begin(ask, buyer)?;
                let mut left = held.left();
                let taken = ask.cost_usd.min(*left);
                *left -= taken;
                reserved.add(held.plugin.as_deref(), -taken);
                id
            }
        };
        Ok(Self {
            pulls,
            id,
            plugin: buyer.map(|b| b.plugin.clone()),
            request: Vec::new(),
            quote: ask.cost_usd,
            open: true,
        })
    }

    /// One vendor call, in order: `{method, url?, params}` where the caller
    /// knows them, else `{op}`; never a key or an auth header.
    pub fn call(&mut self, entry: Value) {
        self.request.push(entry);
    }

    /// What the vendor billed, once known: raises a [`Self::stored`] pull's cost, never
    /// below its quote.
    pub fn billed(self, billed: Decimal) {
        if billed > self.quote {
            (self.pulls).raise_cost(self.id, self.plugin.as_deref(), self.quote, billed);
        }
    }

    fn end(mut self, status: &str, rows: usize) {
        self.open = false;
        self.pulls
            .complete(self.id, status, rows, &self.request, None);
    }

    /// [`Self::answered`], the vendor's answer `raw` kept: its calls replace what
    /// `request` said beforehand. The instant it landed.
    pub fn stored(&mut self, rows: usize, raw: &Raw) -> i64 {
        self.open = false;
        let status = if rows == 0 { "empty" } else { "ok" };
        let body = Body::of(raw.format, &raw.pages)
            .inspect_err(|why| log::warn!("pulls: {} body not kept: {why}", self.id))
            .ok();
        self.pulls
            .complete(self.id, status, rows, &raw.request, body.as_ref())
    }

    /// The vendor answered `raw` and `e` is why it would not parse: its bytes and
    /// its cost stay, its calls replace what `request` said, the words on the last.
    pub fn unparsed(&mut self, raw: &Raw, e: &TradingError) {
        self.open = false;
        let mut request = raw.request.clone();
        said(&mut request, &e.to_string());
        let body = Body::of(raw.format, &raw.pages)
            .inspect_err(|why| log::warn!("pulls: {} body not kept: {why}", self.id))
            .ok();
        self.pulls
            .complete(self.id, "unparsed", 0, &request, body.as_ref());
    }

    /// The vendor answered `rows`: `ok`, `empty` where none.
    pub fn answered(self, rows: usize) {
        let status = if rows == 0 { "empty" } else { "ok" };
        self.end(status, rows);
    }

    /// The vendor would not answer: `limited`, with what landed of a partial
    /// answer, else `refused`; the words in `request`'s last entry.
    pub fn refused(self, e: &TradingError) {
        let (status, rows) = match e {
            TradingError::RateLimited { .. } => ("limited", 0),
            TradingError::RateLimitedPart { bars, .. } => ("limited", bars.len()),
            _ => ("refused", 0),
        };
        self.failed(status, rows, &e.to_string());
    }

    /// `status`, `why` in `request`'s last entry.
    pub fn failed(mut self, status: &str, rows: usize, why: &str) {
        said(&mut self.request, why);
        self.end(status, rows);
    }

    /// `answer`, `rows` counting an answered one's.
    pub fn ended<T>(self, answer: &Result<T, TradingError>, rows: impl FnOnce(&T) -> usize) {
        match answer {
            Ok(answer) => self.answered(rows(answer)),
            Err(e) => self.refused(e),
        }
    }
}

impl Drop for Pull {
    fn drop(&mut self) {
        if self.open {
            self.pulls.complete(self.id, "lost", 0, &self.request, None);
        }
    }
}

/// A gated buy's cost, counted in the spend until the pull rows that carry it
/// are written ([`Pull::begin`]); what no row took goes back on drop, a
/// refused or failed buy's whole.
pub struct Reservation {
    pulls: Arc<Pulls>,
    /// The plugin whose buy it holds, whose own holds it counts in.
    plugin: Option<String>,
    left: Mutex<Decimal>,
}

impl Reservation {
    fn left(&self) -> MutexGuard<'_, Decimal> {
        self.left.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl std::fmt::Debug for Reservation {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Reservation")
            .field("plugin", &self.plugin)
            .field("left", &*self.left())
            .finish_non_exhaustive()
    }
}

impl Drop for Reservation {
    fn drop(&mut self) {
        let left = *self.left.get_mut().unwrap_or_else(PoisonError::into_inner);
        self.pulls.reserved().add(self.plugin.as_deref(), -left);
    }
}

/// `why` on `request`'s last entry, scrubbed.
fn said(request: &mut Vec<Value>, why: &str) {
    let why = scrubbed(why);
    match request.last_mut() {
        Some(Value::Object(last)) => {
            last.insert("error".into(), why.into());
        }
        _ => request.push(serde_json::json!({"error": why})),
    }
}

/// `why` with the value of every credential-named URL parameter gone: an HTTP
/// client's error quotes the URL, and some vendors take their key there.
fn scrubbed(why: &str) -> String {
    const SECRET: [&str; 4] = ["key=", "token=", "secret=", "password="];
    let lower = why.to_ascii_lowercase();
    let mut out = String::with_capacity(why.len());
    let mut at = 0;
    while at < why.len() {
        let named = SECRET.iter().find(|name| lower[at..].starts_with(*name));
        let Some(name) = named else {
            let next = why[at..].chars().next().map_or(1, char::len_utf8);
            out.push_str(&why[at..at + next]);
            at += next;
            continue;
        };
        out.push_str(&why[at..at + name.len()]);
        out.push_str("<redacted>");
        at += name.len();
        at += why[at..]
            .find(|c: char| c == '&' || c == ')' || c == '"' || c.is_whitespace())
            .unwrap_or(why.len() - at);
    }
    out
}

/// The sum of every row's `cost_usd` in `c`'s log, and of each plugin's.
fn spend_in(c: &Connection) -> Result<Tally, String> {
    let mut costs = c
        .prepare(
            "SELECT b.plugin, p.cost_usd FROM pulls p LEFT JOIN buyers b ON b.pull = p.id \
             WHERE p.cost_usd <> '0'",
        )
        .map_err(|e| e.to_string())?;
    let costs = costs
        .query_map([], |r| {
            Ok((r.get::<_, Option<String>>(0)?, r.get::<_, String>(1)?))
        })
        .map_err(|e| e.to_string())?;
    let mut spent = Tally::default();
    for cost in costs {
        let (plugin, cost) = cost.map_err(|e| e.to_string())?;
        spent.add(plugin.as_deref(), usd(&cost));
    }
    Ok(spent)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_in_a_vendors_error_is_not_kept() {
        assert_eq!(
            scrubbed("for url (https://x.io/v1?a=1&apiKey=SEKRET&b=2): 500"),
            "for url (https://x.io/v1?a=1&apiKey=<redacted>&b=2): 500"
        );
        assert_eq!(scrubbed("token=abc"), "token=<redacted>");
        assert_eq!(scrubbed("no secrets — here"), "no secrets — here");
    }

    /// A live series' minute writes leave one span.
    #[test]
    fn adjacent_added_spans_coalesce_to_one() {
        let tmp = tempfile::tempdir().expect("a dir");
        let pulls = Pulls::open_for_test(tmp.path());
        for minute in 0..1_000 {
            pulls
                .add(7, (minute * 60, minute * 60 + 60))
                .expect("added");
        }
        assert_eq!(pulls.added(7).expect("read"), [(0, 60_000)]);
    }

    /// A lost span less a reclaimed middle keeps its two ends.
    #[test]
    fn an_unhedged_span_leaves_the_rest_hedged() {
        let tmp = tempfile::tempdir().expect("a dir");
        let pulls = Pulls::open_for_test(tmp.path());
        pulls.hedge(7, (0, 60)).expect("hedged");
        pulls.hedge(7, (60, 300)).expect("hedged");
        pulls.unhedge(7, (100, 200)).expect("unhedged");
        assert_eq!(pulls.hedged(7).expect("read"), [(0, 100), (200, 300)]);
    }

    fn ask(dataset: &str) -> PullAsk<'_> {
        PullAsk {
            at_utc: 100,
            provider: "databento",
            product: "bars",
            dataset,
            ask: serde_json::json!({"from": 0, "to": 60}),
            cost_usd: Decimal::new(25, 2),
        }
    }

    /// A kill mid-call leaves the row `pending`: the next open reads it `lost`
    /// and the spend counts what it was expected to cost.
    #[test]
    fn a_pending_pull_reads_lost_on_open_and_spend_keeps_its_cost() {
        let tmp = tempfile::tempdir().expect("a root");
        let killed = Pulls::open(tmp.path(), false).expect("the log");
        killed.begin(&ask("bars:x"), None).expect("pending");
        drop(killed);

        let store = crate::hub::store::Store::new(tmp.path().to_path_buf());
        let rows = store.pull_rows().expect("the log");
        assert_eq!(rows[0].status, "lost");
        assert_eq!(rows[0].done_utc, None);
        assert_eq!(store.spend(), Decimal::new(25, 2));
        assert!(tmp.path().join(FILE).exists());
        assert!(tmp.path().join(crate::hub::store::FILE).exists());
    }

    /// A cancelled task drops its pull mid-call: `lost`, its cost kept. An
    /// answered one with no rows is `empty`, its cost kept too.
    #[test]
    fn a_dropped_pull_completes_lost_and_an_empty_one_keeps_its_cost() {
        let tmp = tempfile::tempdir().expect("a root");
        let store = crate::hub::store::Store::new(tmp.path().to_path_buf());
        let mut dropped = store.pull(&ask("bars:x")).expect("begun");
        dropped.call(serde_json::json!({"op": "read"}));
        assert_eq!(store.pull_rows().expect("the log")[0].status, "pending");
        drop(dropped);
        store.pull(&ask("bars:x")).expect("begun").answered(0);
        let rows = store.pull_rows().expect("the log");
        assert_eq!(rows[0].status, "lost");
        assert_eq!(rows[0].request, serde_json::json!([{"op": "read"}]));
        assert_eq!(rows[1].status, "empty");
        assert_eq!(rows[1].rows, Some(0));
        assert_eq!(store.spend(), Decimal::new(5, 1));
        assert!(
            crate::hub::store::find_id(&store.root, "bars:x").is_none(),
            "a pull is no catalog row"
        );
    }

    /// A vendor's bill above the quote counts in the spend whether or not the
    /// log's row takes the raise.
    #[test]
    fn a_bill_the_log_cannot_record_still_counts_in_the_spend() {
        let tmp = tempfile::tempdir().expect("a root");
        let store = crate::hub::store::Store::new(tmp.path().to_path_buf());
        let mut pull = store.pull(&ask("bars:x")).expect("begun");
        pull.stored(
            1,
            &Raw {
                format: "test",
                pages: Vec::new(),
                request: Vec::new(),
            },
        );
        let pulls = super::super::db::pulls(&store.root).expect("the log");
        pulls
            .conn()
            .execute_batch(
                "CREATE TRIGGER no_raise BEFORE UPDATE OF cost_usd ON pulls \
                 BEGIN SELECT RAISE(ABORT, 'disk'); END",
            )
            .expect("trigger");
        pull.billed(Decimal::new(40, 2));
        assert_eq!(store.spend(), Decimal::new(40, 2));
    }

    /// A chart's read of the log answers while a write holds the log's
    /// connection, as a 64 MB kept body's does.
    #[test]
    fn a_read_answers_while_a_write_holds_the_log() {
        let tmp = tempfile::tempdir().expect("a root");
        let store = crate::hub::store::Store::new(tmp.path().to_path_buf());
        store.pull(&ask("bars:x")).expect("begun").answered(1);
        let pulls = super::super::db::pulls(&store.root).expect("the log");
        let writing = pulls.conn();
        let (tx, rx) = std::sync::mpsc::channel();
        let reading = pulls.clone();
        let read = std::thread::spawn(move || {
            let dataset = super::super::layout::dataset_id("bars:x");
            let answered = reading.answered(dataset, None).map(|a| a.fetches.len());
            let _ = tx.send((answered, reading.added(dataset), reading.spend()));
        });
        let answer = rx.recv_timeout(std::time::Duration::from_secs(2));
        drop(writing);
        read.join().expect("the reader");
        let (answered, added, spent) = answer.expect("answered under the write");
        assert_eq!(answered, Ok(1));
        assert_eq!(added, Ok(Vec::new()));
        assert_eq!(spent, Decimal::new(25, 2));
    }

    /// An in-memory store's log is a memdb database, no file under its root.
    #[test]
    fn a_memory_stores_log_is_no_file() {
        let store = crate::hub::store::Store::memory();
        store.pull(&ask("bars:memory")).expect("begun").answered(1);
        let dataset = crate::hub::store::layout::dataset_id("bars:memory");
        assert!(
            store
                .pull_rows()
                .expect("the log")
                .iter()
                .any(|row| row.dataset == dataset && row.status == "ok")
        );
        assert!(!store.root.join(FILE).exists());
    }

    #[test]
    fn the_schema_is_strict_and_pages_are_sixteen_k() {
        let tmp = tempfile::tempdir().expect("a root");
        let pulls = Pulls::open(tmp.path(), false).expect("the log");
        let c = pulls.conn();
        let one = |sql: &str| -> String {
            c.query_row(sql, [], |r| r.get::<_, rusqlite::types::Value>(0))
                .map(|v| match v {
                    rusqlite::types::Value::Integer(n) => n.to_string(),
                    rusqlite::types::Value::Text(t) => t,
                    v => format!("{v:?}"),
                })
                .expect("a pragma")
        };
        assert_eq!(one("PRAGMA page_size"), "16384");
        assert_eq!(one("PRAGMA journal_mode"), "wal");
        assert_eq!(one("PRAGMA synchronous"), "1");
        for table in ["pulls", "buyers", "dumps"] {
            let strict: i64 = c
                .query_row(
                    "SELECT strict FROM pragma_table_list WHERE name = ?",
                    [table],
                    |r| r.get(0),
                )
                .expect("the table");
            assert_eq!(strict, 1, "{table}");
        }
        let columns: Vec<String> = c
            .prepare("SELECT name FROM pragma_table_info('pulls')")
            .expect("info")
            .query_map([], |r| r.get(0))
            .expect("info")
            .map(Result::unwrap)
            .collect();
        assert_eq!(
            columns,
            [
                "id", "at_utc", "done_utc", "status", "provider", "product", "dataset", "ask",
                "request", "rows", "cost_usd", "format", "body", "body_len"
            ]
        );
    }
}
