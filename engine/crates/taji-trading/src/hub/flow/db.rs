//! `flow.db`'s connections and its writes: [`Flow::seal`] one transaction of whole
//! segments, [`Flow::roll`] the closed hours' and days' upper tiers, [`Flow::prune`] the
//! recorded days past their age or the cap; reads of a dataset's segments and runs.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, LazyLock, Mutex, MutexGuard, PoisonError, Weak};

use rusqlite::{Connection, OpenFlags, OptionalExtension, params};
use taji_brokerage::{DataProduct, ProviderId, Subject};

use super::codec::{Body, decode, encode};
use super::fold::roll;
use super::{TIERS_MS, window_ms};

/// The store's file, beside `taji.duckdb`.
pub const FILE: &str = "flow.db";

/// Whose a segment is: watched live, or bought for a gap.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Origin {
    Recorded,
    Bought,
}

/// What every segment of one seal shares.
#[derive(Clone, Debug)]
pub struct Run {
    pub provider: ProviderId,
    pub origin: Origin,
    pub pull: Option<i64>,
}

/// One body of a tier over a watched `[from_ms, to_ms)`; a keyframe's are equal.
#[derive(Clone, Debug)]
pub struct Segment {
    pub tier_ms: i64,
    pub from_ms: i64,
    pub to_ms: i64,
    pub body: Body,
}

/// A segment's or a run's watched `[from_ms, to_ms)` and whose it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Span {
    pub from_ms: i64,
    pub to_ms: i64,
    pub origin: Origin,
    pub provider: ProviderId,
}

/// `flow.db`: one write connection, and read connections kept for reuse.
pub struct Flow {
    write: Mutex<Connection>,
    /// What a read connection opens: the file's path, or its memdb name.
    file: String,
    readers: Mutex<Vec<Connection>>,
}

impl std::fmt::Debug for Flow {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Flow")
    }
}

const VERSION: i64 = 1;
/// The read connections kept between reads; a read past them opens its own.
const READERS: usize = 4;
const HOUR_MS: i64 = 3_600_000;
const DAY_MS: i64 = 86_400_000;

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS meta(version INTEGER NOT NULL) STRICT;
CREATE TABLE IF NOT EXISTS datasets(
    id INTEGER PRIMARY KEY,
    product TEXT NOT NULL,
    class TEXT NOT NULL, symbol TEXT NOT NULL,
    UNIQUE (product, class, symbol)
) STRICT;
CREATE TABLE IF NOT EXISTS segments(
    dataset INTEGER NOT NULL REFERENCES datasets,
    tier_ms INTEGER NOT NULL,
    from_ms INTEGER NOT NULL, to_ms INTEGER NOT NULL,
    origin TEXT NOT NULL,
    provider TEXT NOT NULL,
    pull INTEGER,
    rows INTEGER NOT NULL, size INTEGER NOT NULL,
    body BLOB NOT NULL,
    PRIMARY KEY (dataset, tier_ms, from_ms, origin)
) STRICT, WITHOUT ROWID;
CREATE INDEX IF NOT EXISTS segments_by_age ON segments(origin, from_ms, size);
";

fn words(e: rusqlite::Error) -> String {
    format!("{FILE}: {e}")
}

impl Origin {
    fn word(self) -> &'static str {
        match self {
            Self::Recorded => "recorded",
            Self::Bought => "bought",
        }
    }

    fn of_word(word: &str) -> Result<Self, String> {
        match word {
            "recorded" => Ok(Self::Recorded),
            "bought" => Ok(Self::Bought),
            other => Err(format!("{FILE}: origin {other}")),
        }
    }
}

fn product_word(product: DataProduct) -> Result<&'static str, String> {
    match product {
        DataProduct::Depth => Ok("depth"),
        DataProduct::Trades => Ok("trades"),
        other => Err(format!("{FILE}: no {} datasets", other.wire())),
    }
}

/// A dataset's finest tier: its runs' coverage.
fn finest(product: DataProduct) -> i64 {
    if product == DataProduct::Depth {
        TIERS_MS[0]
    } else {
        0
    }
}

/// Whether `segment` is one `product`'s dataset holds: its body's kind at its tier, inside one window.
fn fits(product: DataProduct, segment: &Segment) -> Result<(), String> {
    let s = segment;
    let kind = match (product, &s.body) {
        (DataProduct::Depth, Body::Key(_)) => s.tier_ms == 0 && s.from_ms == s.to_ms,
        (DataProduct::Depth, Body::Book(_)) => TIERS_MS.contains(&s.tier_ms) && s.from_ms < s.to_ms,
        (DataProduct::Trades, Body::Prints(_)) => s.tier_ms == 0 && s.from_ms < s.to_ms,
        _ => false,
    };
    let w = window_ms(s.tier_ms);
    let inside = s.from_ms.div_euclid(w) == (s.to_ms - 1).max(s.from_ms).div_euclid(w);
    if kind && inside {
        Ok(())
    } else {
        Err(format!(
            "{FILE}: no {} segment of tier {} over [{}, {})",
            product.wire(),
            s.tier_ms,
            s.from_ms,
            s.to_ms
        ))
    }
}

fn rows(body: &Body) -> usize {
    match body {
        Body::Book(rows) | Body::Key(rows) => rows.len(),
        Body::Prints(prints) => prints.len(),
    }
}

/// A segment as read: its span, and its body's bytes where asked.
struct Read {
    span: Span,
    body: Vec<u8>,
}

impl Flow {
    /// `root`'s `flow.db`, made where absent.
    ///
    /// # Errors
    /// SQLite's words, or a file of a newer layout (left as found).
    pub fn open(root: &Path) -> Result<Self, String> {
        Self::at(root.join(FILE).display().to_string())
    }

    /// A store of its own in memory, gone with its last hold.
    #[must_use]
    pub fn memory() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        Self::named(&format!(
            "file:/taji-flow-{}-{n}?vfs=memdb",
            std::process::id()
        ))
        .expect("an in-memory flow store opens")
    }

    /// The in-memory store `memdb` names, shared by every connection to that name in this process.
    ///
    /// # Errors
    /// SQLite's words.
    pub(crate) fn named(memdb: &str) -> Result<Self, String> {
        Self::at(memdb.to_owned())
    }

    fn at(file: String) -> Result<Self, String> {
        let c = Connection::open(&file).map_err(words)?;
        c.execute_batch(
            "PRAGMA journal_mode = WAL; PRAGMA synchronous = NORMAL; PRAGMA foreign_keys = ON;",
        )
        .map_err(words)?;
        let made: bool = c
            .query_row(
                "SELECT count(*) > 0 FROM sqlite_master WHERE name = 'meta'",
                [],
                |r| r.get(0),
            )
            .map_err(words)?;
        let held: Option<i64> = if made {
            c.query_row("SELECT max(version) FROM meta", [], |r| r.get(0))
                .map_err(words)?
        } else {
            None
        };
        if let Some(held) = held.filter(|held| *held > VERSION) {
            return Err(format!(
                "{file} is flow layout {held}, newer than this kernel's {VERSION}: run the Taji that wrote it"
            ));
        }
        c.execute_batch(SCHEMA).map_err(words)?;
        if held.is_none() {
            c.execute("INSERT INTO meta VALUES (?1)", [VERSION])
                .map_err(words)?;
        }
        Ok(Self {
            write: Mutex::new(c),
            file,
            readers: Mutex::default(),
        })
    }

    fn writing(&self) -> MutexGuard<'_, Connection> {
        self.write.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// `f` on a read connection, a kept one where one is free.
    fn read<T>(&self, f: impl FnOnce(&Connection) -> Result<T, String>) -> Result<T, String> {
        let kept = self
            .readers
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .pop();
        let c = match kept {
            Some(c) => c,
            None => Connection::open_with_flags(
                &self.file,
                OpenFlags::SQLITE_OPEN_READ_ONLY
                    | OpenFlags::SQLITE_OPEN_URI
                    | OpenFlags::SQLITE_OPEN_NO_MUTEX,
            )
            .map_err(words)?,
        };
        let out = f(&c);
        let mut readers = self.readers.lock().unwrap_or_else(PoisonError::into_inner);
        if readers.len() < READERS {
            readers.push(c);
        }
        out
    }

    /// The id of `item`'s `product` (`depth` or `trades`), made where absent.
    ///
    /// # Errors
    /// Another product, an item of no class, or SQLite's words.
    pub fn dataset(&self, product: DataProduct, item: &Subject) -> Result<i64, String> {
        let (product, class, symbol) = key(product, item)?;
        let c = self.writing();
        c.execute(
            "INSERT OR IGNORE INTO datasets(product, class, symbol) VALUES (?1, ?2, ?3)",
            params![product, class, symbol],
        )
        .map_err(words)?;
        c.query_row(
            "SELECT id FROM datasets WHERE product = ?1 AND class = ?2 AND symbol = ?3",
            params![product, class, symbol],
            |r| r.get(0),
        )
        .map_err(words)
    }

    /// The id of `item`'s `product` where one was made, read alone: a read writes nothing.
    ///
    /// # Errors
    /// Another product, an item of no class, or SQLite's words.
    pub fn find(&self, product: DataProduct, item: &Subject) -> Result<Option<i64>, String> {
        let (product, class, symbol) = key(product, item)?;
        self.read(|c| {
            c.query_row(
                "SELECT id FROM datasets WHERE product = ?1 AND class = ?2 AND symbol = ?3",
                params![product, class, symbol],
                |r| r.get(0),
            )
            .optional()
            .map_err(words)
        })
    }

    /// One transaction, `INSERT OR IGNORE`: all of `segments` or none.
    ///
    /// # Errors
    /// A segment off its dataset's tiers, bodies or window, or SQLite's words; nothing is written.
    pub fn seal(&self, dataset: i64, run: &Run, segments: &[Segment]) -> Result<(), String> {
        let mut c = self.writing();
        let tx = c.transaction().map_err(words)?;
        let product = product_of(&tx, dataset)?;
        {
            let mut insert = tx
                .prepare_cached(
                    "INSERT OR IGNORE INTO segments \
                     (dataset, tier_ms, from_ms, to_ms, origin, provider, pull, rows, size, body) \
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
                )
                .map_err(words)?;
            for s in segments {
                fits(product, s)?;
                let body = encode(&s.body, s.from_ms);
                insert
                    .execute(params![
                        dataset,
                        s.tier_ms,
                        s.from_ms,
                        s.to_ms,
                        run.origin.word(),
                        run.provider.wire(),
                        run.pull,
                        i64::try_from(rows(&s.body)).unwrap_or(i64::MAX),
                        i64::try_from(body.len()).unwrap_or(i64::MAX),
                        body,
                    ])
                    .map_err(words)?;
            }
        }
        tx.commit().map_err(words)
    }

    /// Overlapping `[from, to)`, ascending; at one `from_ms` the recorded before the bought.
    ///
    /// # Errors
    /// A body that does not decode, or SQLite's words.
    pub fn segments(
        &self,
        dataset: i64,
        tier_ms: i64,
        from_ms: i64,
        to_ms: i64,
        pin: Option<ProviderId>,
    ) -> Result<Vec<(Span, Body)>, String> {
        self.read(|c| {
            let product = product_of(c, dataset)?;
            overlapping(c, dataset, tier_ms, from_ms, to_ms, pin, true)?
                .into_iter()
                .map(|r| Ok((r.span, decode(&r.body, r.span.from_ms, tier_ms, product)?)))
                .collect()
        })
    }

    /// The merged runs of the finest tier (100 ms for depth, 0 for trades).
    ///
    /// # Errors
    /// SQLite's words.
    pub fn covered(&self, dataset: i64, from_ms: i64, to_ms: i64) -> Result<Vec<Span>, String> {
        let mut read = self.read(|c| {
            let tier = finest(product_of(c, dataset)?);
            overlapping(c, dataset, tier, from_ms, to_ms, None, false)
        })?;
        read.sort_by_key(|r| (r.span.origin.word(), r.span.provider, r.span.from_ms));
        let mut runs = chains(read.into_iter().map(|r| r.span));
        for run in &mut runs {
            run.from_ms = run.from_ms.max(from_ms);
            run.to_ms = run.to_ms.min(to_ms);
        }
        runs.sort_by_key(|s| (s.from_ms, s.origin == Origin::Bought));
        Ok(runs)
    }

    /// Every run of a closed hour's or day's lower tier lacking its upper tiers gets them, each run's in one seal.
    ///
    /// # Errors
    /// A body that does not decode, or SQLite's words.
    pub fn roll(&self, now_ms: i64) -> Result<(), String> {
        self.roll_from(i64::MIN, now_ms)
    }

    /// [`Self::roll`] of what may have closed since one at `rolled_ms` rolled the rest: the UTC
    /// days from two before it on.
    ///
    /// # Errors
    /// [`Self::roll`]'s.
    pub fn roll_since(&self, rolled_ms: i64, now_ms: i64) -> Result<(), String> {
        self.roll_from((rolled_ms.div_euclid(DAY_MS) - 2) * DAY_MS, now_ms)
    }

    /// [`Self::roll`] of the runs starting at or after `from_ms`, a day's start.
    fn roll_from(&self, from_ms: i64, now_ms: i64) -> Result<(), String> {
        for (lower, uppers, window) in [
            (15_000, [60_000, 900_000], HOUR_MS),
            (900_000, [3_600_000, 86_400_000], DAY_MS),
        ] {
            let open = self.read(|c| unrolled(c, lower, uppers[0], window, from_ms, now_ms))?;
            for Unrolled {
                dataset,
                origin,
                provider,
                start,
                runs,
            } in open
            {
                let read = self.read(|c| {
                    let mut statement = c
                        .prepare_cached(
                            "SELECT from_ms, to_ms, pull, body FROM segments \
                             WHERE dataset = ?1 AND tier_ms = ?2 AND origin = ?3 AND provider = ?4 \
                             AND from_ms >= ?5 AND from_ms < ?6 ORDER BY from_ms",
                        )
                        .map_err(words)?;
                    let rows = statement
                        .query_map(
                            params![dataset, lower, origin, provider, start, start + window],
                            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
                        )
                        .map_err(words)?;
                    rows.collect::<Result<Vec<(i64, i64, Option<i64>, Vec<u8>)>, _>>()
                        .map_err(words)
                })?;
                let run_of = |pull| -> Result<Run, String> {
                    Ok(Run {
                        provider: ProviderId::register(&provider)?,
                        origin: Origin::of_word(&origin)?,
                        pull,
                    })
                };
                let mut at = 0;
                while at < read.len() {
                    let mut end = at + 1;
                    while end < read.len() && read[end].0 == read[end - 1].1 {
                        end += 1;
                    }
                    let (from_ms, to_ms) = (read[at].0, read[end - 1].1);
                    if !runs.contains(&from_ms) {
                        at = end;
                        continue;
                    }
                    let mut deltas = Vec::new();
                    for (from, _, _, body) in &read[at..end] {
                        match decode(body, *from, lower, DataProduct::Depth)? {
                            Body::Book(rows) => deltas.extend(rows),
                            _ => return Err(format!("{FILE}: tier {lower} holds no book")),
                        }
                    }
                    let segments = uppers.map(|tier_ms| Segment {
                        tier_ms,
                        from_ms,
                        to_ms,
                        body: Body::Book(roll(&deltas, tier_ms)),
                    });
                    self.seal(dataset, &run_of(read[at].2)?, &segments)?;
                    at = end;
                }
            }
        }
        Ok(())
    }

    /// Recorded segments ending at or before the UTC day boundary at or before `before_ms`, then the oldest recorded days until recorded bytes fit `max_bytes`. Bought rows are never touched.
    ///
    /// # Errors
    /// SQLite's words.
    pub fn prune(&self, before_ms: i64, max_bytes: u64) -> Result<(), String> {
        let cut = before_ms.div_euclid(DAY_MS) * DAY_MS;
        let mut c = self.writing();
        let tx = c.transaction().map_err(words)?;
        // A segment never crosses a day: one starting before the boundary ends at or before it.
        let cut_before = |tx: &rusqlite::Transaction<'_>, at: i64| {
            tx.execute(
                "DELETE FROM segments WHERE origin = 'recorded' AND from_ms < ?1",
                [at],
            )
            .map_err(words)
        };
        cut_before(&tx, cut)?;
        loop {
            let (held, oldest): (i64, Option<i64>) = tx
                .query_row(
                    "SELECT coalesce(sum(size), 0), min(from_ms) FROM segments \
                     WHERE origin = 'recorded'",
                    [],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .map_err(words)?;
            let Some(oldest) = oldest.filter(|_| u64::try_from(held).unwrap_or(0) > max_bytes)
            else {
                break;
            };
            cut_before(&tx, oldest.div_euclid(DAY_MS) * DAY_MS + DAY_MS)?;
        }
        tx.commit().map_err(words)
    }

    /// The UTC days, counted from the epoch, a recorded segment is held of;
    /// none where the read failed (logged).
    #[must_use]
    pub fn recorded_days(&self) -> Vec<i64> {
        self.read(|c| {
            c.prepare(&format!(
                "SELECT DISTINCT from_ms / {DAY_MS} FROM segments WHERE origin = 'recorded'"
            ))
            .and_then(|mut days| days.query_map([], |r| r.get(0))?.collect())
            .map_err(words)
        })
        .unwrap_or_else(|why| {
            log::warn!("{why}");
            Vec::new()
        })
    }

    /// The recorded and the bought bytes held: each segment's `size`.
    #[must_use]
    pub fn bytes(&self) -> (u64, u64) {
        self.read(|c| {
            c.query_row(
                "SELECT coalesce(sum(size) FILTER (WHERE origin = 'recorded'), 0), \
                 coalesce(sum(size) FILTER (WHERE origin = 'bought'), 0) FROM segments",
                [],
                |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?)),
            )
            .map_err(words)
        })
        .map(|(recorded, bought)| {
            (
                u64::try_from(recorded).unwrap_or(0),
                u64::try_from(bought).unwrap_or(0),
            )
        })
        .unwrap_or_else(|why| {
            log::warn!("{why}");
            (0, 0)
        })
    }

    /// Each provider holding `item`'s `product` at its finest tier: its first instant (UTC s)
    /// and rows, the provider whose rows reach latest first, as `Store::tape_holders`.
    #[must_use]
    pub fn held(&self, product: DataProduct, item: &Subject) -> Vec<(ProviderId, i64, usize)> {
        let read = || -> Result<Vec<(String, i64, i64)>, String> {
            let (word, class, symbol) = key(product, item)?;
            self.read(|c| {
                let mut statement = c
                    .prepare_cached(
                        "SELECT s.provider, min(s.from_ms), sum(s.rows) FROM segments s \
                         JOIN datasets d ON d.id = s.dataset \
                         WHERE d.product = ?1 AND d.class = ?2 AND d.symbol = ?3 AND s.tier_ms = ?4 \
                         GROUP BY s.provider ORDER BY max(s.to_ms) DESC, s.provider",
                    )
                    .map_err(words)?;
                let rows = statement
                    .query_map(params![word, class, symbol, finest(product)], |r| {
                        Ok((r.get(0)?, r.get(1)?, r.get(2)?))
                    })
                    .map_err(words)?;
                rows.collect::<Result<_, _>>().map_err(words)
            })
        };
        read()
            .unwrap_or_else(|why| {
                log::warn!("{why}");
                Vec::new()
            })
            .into_iter()
            .filter_map(|(provider, from_ms, rows)| {
                Some((
                    ProviderId::register(&provider).ok()?,
                    from_ms.div_euclid(1_000),
                    usize::try_from(rows).unwrap_or(0),
                ))
            })
            .collect()
    }
}

/// `item`'s `product` as a `datasets` key.
fn key(
    product: DataProduct,
    item: &Subject,
) -> Result<(&'static str, &'static str, String), String> {
    let class = item
        .class()
        .ok_or_else(|| format!("{FILE}: {item} has no instrument class"))?;
    Ok((
        product_word(product)?,
        class.wire(),
        item.key().to_uppercase(),
    ))
}

fn product_of(c: &Connection, dataset: i64) -> Result<DataProduct, String> {
    let word: String = c
        .query_row(
            "SELECT product FROM datasets WHERE id = ?1",
            [dataset],
            |r| r.get(0),
        )
        .map_err(words)?;
    match word.as_str() {
        "depth" => Ok(DataProduct::Depth),
        "trades" => Ok(DataProduct::Trades),
        other => Err(format!("{FILE}: dataset {dataset} is {other}")),
    }
}

/// `dataset`'s segments of `tier_ms` overlapping `[from_ms, to_ms)` (a keyframe inside it),
/// ascending, the recorded first at one `from_ms`; their bodies where `bodies`.
fn overlapping(
    c: &Connection,
    dataset: i64,
    tier_ms: i64,
    from_ms: i64,
    to_ms: i64,
    pin: Option<ProviderId>,
    bodies: bool,
) -> Result<Vec<Read>, String> {
    // No segment is longer than its window: the bound keeps the scan on the key.
    let earliest = from_ms.saturating_sub(window_ms(tier_ms));
    let mut statement = c
        .prepare_cached(
            "SELECT from_ms, to_ms, origin, provider, CASE WHEN ?7 THEN body END \
             FROM segments WHERE dataset = ?1 AND tier_ms = ?2 \
             AND from_ms >= ?3 AND from_ms < ?5 AND (to_ms > ?4 OR from_ms >= ?4) \
             AND (?6 IS NULL OR provider = ?6) \
             ORDER BY from_ms, origin DESC",
        )
        .map_err(words)?;
    let rows = statement
        .query_map(
            params![
                dataset,
                tier_ms,
                earliest,
                from_ms,
                to_ms,
                pin.map(ProviderId::wire),
                bodies
            ],
            |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, i64>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, Option<Vec<u8>>>(4)?,
                ))
            },
        )
        .map_err(words)?;
    rows.map(|row| {
        let (from_ms, to_ms, origin, provider, body) = row.map_err(words)?;
        Ok(Read {
            span: Span {
                from_ms,
                to_ms,
                origin: Origin::of_word(&origin)?,
                provider: ProviderId::register(&provider)?,
            },
            body: body.unwrap_or_default(),
        })
    })
    .collect()
}

/// Spans sorted by origin, provider and start, each chain whose `from_ms` meets the last's `to_ms` merged.
fn chains(spans: impl Iterator<Item = Span>) -> Vec<Span> {
    let mut runs: Vec<Span> = Vec::new();
    for s in spans {
        match runs.last_mut() {
            Some(run)
                if run.origin == s.origin
                    && run.provider == s.provider
                    && run.to_ms == s.from_ms =>
            {
                run.to_ms = s.to_ms;
            }
            _ => runs.push(s),
        }
    }
    runs
}

/// A closed window of a dataset, origin and provider, and the starts of its runs not rolled.
struct Unrolled {
    dataset: i64,
    origin: String,
    provider: String,
    start: i64,
    runs: Vec<i64>,
}

/// [`unrolled`]'s query. Its datasets are named, as the table's key starts with one.
const UNROLLED: &str = "SELECT s.dataset, s.origin, s.provider, (s.from_ms / ?3) * ?3 AS start, s.from_ms \
     FROM segments s WHERE s.dataset IN (SELECT id FROM datasets WHERE product = 'depth') \
     AND s.tier_ms = ?1 AND s.from_ms >= ?5 AND (s.from_ms / ?3) * ?3 + ?3 <= ?4 \
     AND NOT EXISTS (SELECT 1 FROM segments p WHERE p.dataset = s.dataset \
     AND p.tier_ms = ?1 AND p.origin = s.origin AND p.provider = s.provider \
     AND p.from_ms >= (s.from_ms / ?3) * ?3 AND p.from_ms < s.from_ms AND p.to_ms = s.from_ms) \
     AND NOT EXISTS (SELECT 1 FROM segments u WHERE u.dataset = s.dataset \
     AND u.tier_ms = ?2 AND u.from_ms = s.from_ms AND u.origin = s.origin) \
     ORDER BY s.dataset, s.origin, s.provider, s.from_ms";

/// Each run of `lower` segments from `from_ms` on in a closed `window` with no `upper` segment
/// of its own (none starting where it starts), by window. Per run, so a roll cut short after some
/// of a window's runs leaves the rest to the next.
fn unrolled(
    c: &Connection,
    lower: i64,
    upper: i64,
    window: i64,
    from_ms: i64,
    now_ms: i64,
) -> Result<Vec<Unrolled>, String> {
    let mut statement = c.prepare_cached(UNROLLED).map_err(words)?;
    let rows = statement
        .query_map(params![lower, upper, window, now_ms, from_ms], |r| {
            Ok(Unrolled {
                dataset: r.get(0)?,
                origin: r.get(1)?,
                provider: r.get(2)?,
                start: r.get(3)?,
                runs: vec![r.get(4)?],
            })
        })
        .map_err(words)?;
    let mut out: Vec<Unrolled> = Vec::new();
    for row in rows {
        let row = row.map_err(words)?;
        match out.last_mut() {
            Some(w)
                if (w.dataset, &w.origin, &w.provider, w.start)
                    == (row.dataset, &row.origin, &row.provider, row.start) =>
            {
                w.runs.extend(row.runs);
            }
            _ => out.push(row),
        }
    }
    Ok(out)
}

/// `root`'s flow store, one open per key in this process; `kept`, held for the process.
///
/// # Errors
/// `open`'s.
pub(crate) fn shared(
    key: &Path,
    kept: bool,
    open: impl FnOnce() -> Result<Flow, String>,
) -> Result<Arc<Flow>, String> {
    static OPEN: LazyLock<Mutex<HashMap<PathBuf, Weak<Flow>>>> = LazyLock::new(Mutex::default);
    static KEPT: Mutex<Vec<Arc<Flow>>> = Mutex::new(Vec::new());
    let mut held = OPEN.lock().unwrap_or_else(PoisonError::into_inner);
    held.retain(|_, flow| flow.strong_count() > 0);
    if let Some(flow) = held.get(key).and_then(Weak::upgrade) {
        return Ok(flow);
    }
    let flow = Arc::new(open()?);
    held.insert(key.to_path_buf(), Arc::downgrade(&flow));
    if kept {
        KEPT.lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(flow.clone());
    }
    Ok(flow)
}

#[cfg(test)]
pub(crate) mod tests {
    use taji_brokerage::read::parse_item;

    use super::super::codec::{Delta, Print};
    use super::super::fold::roll;
    use super::*;

    const MIN: i64 = 60_000;
    const HOUR: i64 = 3_600_000;
    const DAY: i64 = 86_400_000;
    /// 2025-12-06 00:00 UTC.
    pub(crate) const T0: i64 = 1_764_979_200_000;

    pub(crate) fn provider(id: &str) -> ProviderId {
        ProviderId::register(id).unwrap()
    }

    pub(crate) fn recorded(id: &str) -> Run {
        Run {
            provider: provider(id),
            origin: Origin::Recorded,
            pull: None,
        }
    }

    /// Every body of `dataset`'s segments from `from_ms` on overwritten with bytes no body decodes from.
    pub(crate) fn spoil(flow: &Flow, dataset: i64, from_ms: i64) {
        let n = flow
            .writing()
            .execute(
                "UPDATE segments SET body = x'ff' WHERE dataset = ?1 AND from_ms >= ?2",
                params![dataset, from_ms],
            )
            .unwrap();
        assert!(n > 0, "no segment from {from_ms}");
    }

    fn bought(id: &str) -> Run {
        Run {
            provider: provider(id),
            origin: Origin::Bought,
            pull: Some(7),
        }
    }

    fn book(flow: &Flow) -> i64 {
        flow.dataset(DataProduct::Depth, &parse_item("crypto:BTC/USD").unwrap())
            .unwrap()
    }

    fn row(ts_ms: i64, price: i128, size: i128, peak: i128) -> Delta {
        Delta {
            ts_ms,
            bid: true,
            price,
            size,
            peak,
            count: None,
        }
    }

    /// The minute at `from`: its 100 ms, 1 s and 15 s segments, a level resized each second
    /// to the minute's offset (so a peak shows), and a keyframe where `key`.
    pub(crate) fn minute(from: i64, key: bool) -> Vec<Segment> {
        let fine: Vec<Delta> = (0..600)
            .filter(|i| i % 10 == 3)
            .map(|i| row(from + i * 100, 100, 1 + i128::from(i % 7), 9))
            .collect();
        let mut out = vec![
            Segment {
                tier_ms: 100,
                from_ms: from,
                to_ms: from + MIN,
                body: Body::Book(fine.clone()),
            },
            Segment {
                tier_ms: 1_000,
                from_ms: from,
                to_ms: from + MIN,
                body: Body::Book(roll(&fine, 1_000)),
            },
            Segment {
                tier_ms: 15_000,
                from_ms: from,
                to_ms: from + MIN,
                body: Body::Book(roll(&fine, 15_000)),
            },
        ];
        if key {
            out.push(Segment {
                tier_ms: 0,
                from_ms: from,
                to_ms: from,
                body: Body::Key(vec![row(from, 100, 5, 5)]),
            });
        }
        out
    }

    fn count(flow: &Flow, dataset: i64, tier_ms: i64) -> usize {
        flow.segments(dataset, tier_ms, 0, i64::MAX, None)
            .unwrap()
            .len()
    }

    fn span(from_ms: i64, to_ms: i64, run: &Run) -> Span {
        Span {
            from_ms,
            to_ms,
            origin: run.origin,
            provider: run.provider,
        }
    }

    /// The minute's roll reads each depth dataset's own days by the table's key, never every
    /// segment held.
    #[test]
    fn the_rolls_query_walks_no_table_whole() {
        let flow = Flow::memory();
        let plan: Vec<String> = flow
            .read(|c| {
                let mut statement = c
                    .prepare(&format!("EXPLAIN QUERY PLAN {UNROLLED}"))
                    .map_err(words)?;
                let steps = statement
                    .query_map(params![15_000, 60_000, HOUR, T0, T0], |r| r.get(3))
                    .map_err(words)?;
                steps.collect::<Result<_, _>>().map_err(words)
            })
            .unwrap();
        assert!(
            plan.contains(
                &"SEARCH s USING PRIMARY KEY (dataset=? AND tier_ms=? AND from_ms>?)".to_string()
            ),
            "{plan:#?}"
        );
        assert!(
            !plan.iter().any(|step| step.starts_with("SCAN")),
            "{plan:#?}"
        );
    }

    /// A roll since an earlier one looks two days back from it: a window older is left to a roll
    /// of all, and one that closed while the machine slept is not missed.
    #[test]
    fn a_roll_since_another_looks_two_days_back_from_it() {
        let flow = Flow::memory();
        let ds = book(&flow);
        let run = recorded("coinbase");
        let now = T0 + 5 * DAY + 2 * HOUR;
        for from_ms in [T0, T0 + 3 * DAY, T0 + 5 * DAY] {
            flow.seal(ds, &run, &minute(from_ms, false)).unwrap();
        }
        let rolled = || -> Vec<i64> {
            (flow.segments(ds, 60_000, 0, i64::MAX, None).unwrap())
                .iter()
                .map(|(span, _)| span.from_ms)
                .collect()
        };
        flow.roll_since(now - MIN, now).unwrap();
        assert_eq!(rolled(), [T0 + 3 * DAY, T0 + 5 * DAY]);
        flow.roll_since(T0 + 2 * DAY + MIN, now).unwrap();
        assert_eq!(rolled(), [T0, T0 + 3 * DAY, T0 + 5 * DAY]);
        assert_eq!(count(&flow, ds, 86_400_000), 2, "the closed days");
    }

    #[test]
    fn a_seal_is_all_or_none() {
        let flow = Flow::memory();
        let ds = book(&flow);
        let mut segments = minute(T0, true);
        segments.push(Segment {
            tier_ms: 100,
            from_ms: T0 + 30_000,
            to_ms: T0 + 90_000,
            body: Body::Book(Vec::new()),
        });
        assert!(flow.seal(ds, &recorded("coinbase"), &segments).is_err());
        assert_eq!(flow.segments(ds, 100, 0, i64::MAX, None), Ok(Vec::new()));
        assert_eq!(flow.bytes(), (0, 0));
        let prints = [Segment {
            tier_ms: 0,
            from_ms: T0,
            to_ms: T0 + MIN,
            body: Body::Prints(Vec::new()),
        }];
        assert!(flow.seal(ds, &recorded("coinbase"), &prints).is_err());

        flow.seal(ds, &recorded("coinbase"), &minute(T0, true))
            .unwrap();
        let read = flow.segments(ds, 100, T0, T0 + MIN, None).unwrap();
        assert_eq!(
            read,
            vec![(
                span(T0, T0 + MIN, &recorded("coinbase")),
                minute(T0, false)[0].body.clone()
            )]
        );
        assert_eq!(count(&flow, ds, 0), 1);
    }

    #[test]
    fn a_second_seal_of_one_key_changes_nothing() {
        let flow = Flow::memory();
        let ds = book(&flow);
        flow.seal(ds, &recorded("coinbase"), &minute(T0, true))
            .unwrap();
        let before = (flow.bytes(), flow.segments(ds, 1_000, 0, i64::MAX, None));
        let mut other = minute(T0, true);
        other[1].body = Body::Book(Vec::new());
        flow.seal(ds, &recorded("kraken"), &other).unwrap();
        assert_eq!(
            (flow.bytes(), flow.segments(ds, 1_000, 0, i64::MAX, None)),
            before
        );
    }

    #[test]
    fn segments_read_in_time_order_the_recorded_first_and_pinned() {
        let flow = Flow::memory();
        let ds = book(&flow);
        flow.seal(ds, &bought("databento"), &minute(T0, false))
            .unwrap();
        flow.seal(ds, &recorded("coinbase"), &minute(T0 + MIN, false))
            .unwrap();
        flow.seal(ds, &recorded("coinbase"), &minute(T0, false))
            .unwrap();
        let spans = |pin| {
            flow.segments(ds, 15_000, T0 + 1, T0 + MIN + 1, pin)
                .unwrap()
                .into_iter()
                .map(|(s, _)| s)
                .collect::<Vec<_>>()
        };
        assert_eq!(
            spans(None),
            [
                span(T0, T0 + MIN, &recorded("coinbase")),
                span(T0, T0 + MIN, &bought("databento")),
                span(T0 + MIN, T0 + 2 * MIN, &recorded("coinbase")),
            ]
        );
        assert_eq!(
            spans(Some(provider("databento"))),
            [span(T0, T0 + MIN, &bought("databento"))]
        );
    }

    #[test]
    fn covered_merges_a_run_and_splits_at_a_gap_and_a_provider() {
        let flow = Flow::memory();
        let ds = book(&flow);
        let cb = recorded("coinbase");
        for m in [0, 1, 2, 5] {
            flow.seal(ds, &cb, &minute(T0 + m * MIN, m == 0)).unwrap();
        }
        flow.seal(ds, &recorded("kraken"), &minute(T0 + 6 * MIN, true))
            .unwrap();
        assert_eq!(
            flow.covered(ds, T0 - HOUR, T0 + HOUR),
            Ok(vec![
                span(T0, T0 + 3 * MIN, &cb),
                span(T0 + 5 * MIN, T0 + 6 * MIN, &cb),
                span(T0 + 6 * MIN, T0 + 7 * MIN, &recorded("kraken")),
            ])
        );
        assert_eq!(
            flow.covered(ds, T0 + 30_000, T0 + 2 * MIN),
            Ok(vec![span(T0 + 30_000, T0 + 2 * MIN, &cb)])
        );

        let trades = flow
            .dataset(DataProduct::Trades, &parse_item("crypto:BTC/USD").unwrap())
            .unwrap();
        let prints = |from| Segment {
            tier_ms: 0,
            from_ms: from,
            to_ms: from + MIN,
            body: Body::Prints(vec![Print {
                ts_event: from * 1_000_000,
                ts_init: from * 1_000_000,
                price: 1,
                size: 1,
                side: 1,
            }]),
        };
        flow.seal(trades, &cb, &[prints(T0), prints(T0 + MIN)])
            .unwrap();
        assert_eq!(
            flow.covered(trades, T0, T0 + HOUR),
            Ok(vec![span(T0, T0 + 2 * MIN, &cb)])
        );
    }

    #[test]
    fn roll_builds_a_closed_hours_upper_tiers_once_per_run_and_again_changes_nothing() {
        let flow = Flow::memory();
        let ds = book(&flow);
        let cb = recorded("coinbase");
        for m in [0, 1, 2, 10, 11] {
            flow.seal(ds, &cb, &minute(T0 + m * MIN, m == 0 || m == 10))
                .unwrap();
        }
        flow.seal(ds, &cb, &minute(T0 + HOUR, true)).unwrap();
        flow.roll(T0 + HOUR + 30_000).unwrap();
        let fifteens = |from, to| -> Vec<Delta> {
            flow.segments(ds, 15_000, from, to, None)
                .unwrap()
                .into_iter()
                .flat_map(|(_, b)| match b {
                    Body::Book(rows) => rows,
                    _ => unreachable!(),
                })
                .collect()
        };
        for tier in [60_000, 900_000] {
            let read = flow.segments(ds, tier, 0, i64::MAX, None).unwrap();
            assert_eq!(
                read,
                vec![
                    (
                        span(T0, T0 + 3 * MIN, &cb),
                        Body::Book(roll(&fifteens(T0, T0 + 3 * MIN), tier))
                    ),
                    (
                        span(T0 + 10 * MIN, T0 + 12 * MIN, &cb),
                        Body::Book(roll(&fifteens(T0 + 10 * MIN, T0 + 12 * MIN), tier))
                    ),
                ],
                "{tier}"
            );
        }
        assert_eq!(count(&flow, ds, 3_600_000), 0, "the day is open");
        let before = (flow.bytes(), count(&flow, ds, 60_000));
        flow.roll(T0 + HOUR + 30_000).unwrap();
        assert_eq!((flow.bytes(), count(&flow, ds, 60_000)), before);

        flow.roll(T0 + DAY).unwrap();
        assert_eq!(count(&flow, ds, 60_000), 3);
        for tier in [3_600_000, 86_400_000] {
            let read = flow.segments(ds, tier, 0, i64::MAX, None).unwrap();
            let spans: Vec<Span> = read.iter().map(|(s, _)| *s).collect();
            assert_eq!(
                spans,
                [
                    span(T0, T0 + 3 * MIN, &cb),
                    span(T0 + 10 * MIN, T0 + 12 * MIN, &cb),
                    span(T0 + HOUR, T0 + HOUR + MIN, &cb),
                ],
                "{tier}"
            );
        }
        let before = flow.bytes();
        flow.roll(T0 + DAY).unwrap();
        assert_eq!(flow.bytes(), before);
    }

    #[test]
    fn prune_cuts_on_a_utc_day_keeps_bought_rows_then_fits_the_cap() {
        let flow = Flow::memory();
        let ds = book(&flow);
        let cb = recorded("coinbase");
        for day in 0..3 {
            flow.seal(ds, &cb, &minute(T0 + day * DAY, true)).unwrap();
        }
        flow.seal(ds, &cb, &minute(T0 + 3 * DAY - MIN, false))
            .unwrap();
        flow.seal(ds, &bought("databento"), &minute(T0 + 5 * MIN, true))
            .unwrap();
        let (_, bought_bytes) = flow.bytes();
        assert!(bought_bytes > 0);

        flow.prune(T0 + DAY + HOUR, u64::MAX).unwrap();
        let froms = |flow: &Flow| -> Vec<(i64, Origin)> {
            flow.segments(ds, 100, 0, i64::MAX, None)
                .unwrap()
                .into_iter()
                .map(|(s, _)| ((s.from_ms - T0) / MIN, s.origin))
                .collect()
        };
        assert_eq!(
            froms(&flow),
            [
                (5, Origin::Bought),
                (1_440, Origin::Recorded),
                (2_880, Origin::Recorded),
                (4_319, Origin::Recorded),
            ]
        );
        assert_eq!(count(&flow, ds, 0), 3);

        let (recorded_bytes, _) = flow.bytes();
        flow.prune(T0, recorded_bytes - 1).unwrap();
        assert_eq!(
            froms(&flow),
            [
                (5, Origin::Bought),
                (2_880, Origin::Recorded),
                (4_319, Origin::Recorded),
            ]
        );
        flow.prune(T0, 0).unwrap();
        assert_eq!(froms(&flow), [(5, Origin::Bought)]);
        assert_eq!(flow.bytes(), (0, bought_bytes));
    }

    #[test]
    fn held_names_each_provider_latest_first() {
        let flow = Flow::memory();
        let item = parse_item("crypto:BTC/USD").unwrap();
        assert_eq!(flow.held(DataProduct::Depth, &item), Vec::new());
        let ds = book(&flow);
        flow.seal(ds, &recorded("coinbase"), &minute(T0, true))
            .unwrap();
        flow.seal(ds, &recorded("kraken"), &minute(T0 + MIN, true))
            .unwrap();
        flow.seal(ds, &recorded("kraken"), &minute(T0 + 2 * MIN, false))
            .unwrap();
        assert_eq!(
            flow.held(DataProduct::Depth, &item),
            vec![
                (provider("kraken"), (T0 + MIN) / 1_000, 120),
                (provider("coinbase"), T0 / 1_000, 60),
            ]
        );
    }

    #[test]
    fn a_file_reopens_with_its_segments_and_refuses_a_newer_layout() {
        let tmp = tempfile::tempdir().unwrap();
        let flow = Flow::open(tmp.path()).unwrap();
        let ds = book(&flow);
        flow.seal(ds, &recorded("coinbase"), &minute(T0, true))
            .unwrap();
        let before = flow.segments(ds, 100, 0, i64::MAX, None).unwrap();
        drop(flow);
        let flow = Flow::open(tmp.path()).unwrap();
        assert_eq!(book(&flow), ds);
        assert_eq!(flow.segments(ds, 100, 0, i64::MAX, None).unwrap(), before);
        drop(flow);
        rusqlite::Connection::open(tmp.path().join(FILE))
            .unwrap()
            .execute("UPDATE meta SET version = 2", [])
            .unwrap();
        let file = std::fs::read(tmp.path().join(FILE)).unwrap();
        assert!(Flow::open(tmp.path()).is_err());
        assert_eq!(std::fs::read(tmp.path().join(FILE)).unwrap(), file);
    }
}
