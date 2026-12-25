//! `listings`: what search answers before any vendor. Every US-listed equity
//! and ETF and every crypto pair off FinanceDatabase (MIT,
//! `github.com/JerBouma/FinanceDatabase`, rebuilt upstream weekly), the indices
//! of [`INDICES`], the futures roots of [`FUTURES`] (the contract's, which a
//! source spells by too) and [`INDEX_ROOTS`] as option roots. The kernel embeds a bake
//! (`assets/listings.parquet`, `write_the_listings`) and loads it at boot where
//! the store's table is empty or older ([`embed`]); it downloads nothing.
//!
//! `get/search` with no text lists instead of finding: the members of a symbol
//! list or of whole exchanges, from `listings` where it holds them ([`members`])
//! else the tradable ones off the venue's assets ([`rows`]), or a future root's
//! `contracts` (each row's `expiry`, null for an equity, and `facts`).

use std::collections::{HashMap, HashSet};
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;

use arrow::array::{Array, ArrayRef, AsArray, BooleanArray, RecordBatch, StringArray};
use arrow::datatypes::Schema;
use serde_json::{Value, json};
use taji_brokerage::chain::INDEX_ROOTS;
use taji_brokerage::reference::details::Row;
use taji_brokerage::{Answer, Get, InstrumentClass, Part, Rows};

use super::details;
use super::products::{NAMED, Unit};
use super::store::{Store, db};
use taji_plugin::vendor::read::{FUTURES, INDICES, listed_keys, member};

const EMBEDDED: &[u8] = include_bytes!("../../assets/listings.parquet");

/// The classes `listings` holds rows of.
pub const CLASSES: [InstrumentClass; 5] = [
    InstrumentClass::Equity,
    InstrumentClass::Crypto,
    InstrumentClass::Index,
    InstrumentClass::Future,
    InstrumentClass::Option,
];

/// Writes the listings off FinanceDatabase's `<dir>/{equities,etfs,cryptos}.parquet`
/// and the curated files to the Parquet file `out`; how many rows. Equities
/// and ETFs on the US listed venues alone (OTC and foreign venues out),
/// preferreds (`-P…`, `^`), units (`-U`, `-UN`) and spaced symbols
/// (`GRH PR C`, `NCQ WI`) out, a share class
/// `BRK-B` spelled `BRK.B`; a crypto pair `BTC-USD` spelled `BTC/USD`; each
/// with the profile columns its file holds.
///
/// # Errors
/// DuckDB's words: a missing file, or one without a column read here.
pub fn build(dir: &Path, out: &Path) -> Result<usize, String> {
    let c = duckdb::Connection::open_in_memory().map_err(|e| e.to_string())?;
    c.execute_batch(include_str!("store/schema.sql"))
        .map_err(|e| e.to_string())?;
    let file = |name: &str| quoted(&dir.join(format!("{name}.parquet")));
    let built = taji_types::clock::now().as_second();
    let sql = format!(
        "INSERT INTO listings BY NAME
         SELECT replace(symbol, '-', '.') AS symbol, name, 'equity' AS class, kind,
                CASE exchange WHEN 'NYQ' THEN 'NYSE' WHEN 'ASE' THEN 'AMEX'
                    WHEN 'PCX' THEN 'ARCA' WHEN 'BTS' THEN 'BATS' ELSE 'NASDAQ' END
                    AS exchange,
                market_cap, coalesce(delisted, false) AS delisted, {built} AS built_utc,
                summary, currency, sector, industry, country, state, city, website, isin,
                cusip, figi
         FROM (SELECT symbol, name, NULL AS kind, exchange, market_cap, delisted, summary,
                      currency, sector, industry, country, state, city, website, isin, cusip,
                      composite_figi AS figi
               FROM read_parquet({equities})
               UNION ALL
               SELECT symbol, name, 'etf', exchange, NULL, delisted, summary, currency, NULL,
                      NULL, NULL, NULL, NULL, NULL, isin, NULL, NULL
               FROM read_parquet({etfs}))
         WHERE exchange IN ('NMS', 'NGM', 'NCM', 'NYQ', 'ASE', 'PCX', 'BTS')
           AND symbol IS NOT NULL AND NOT contains(symbol, '^') AND NOT contains(symbol, ' ')
           AND NOT regexp_matches(symbol, '-(P[A-Z]*|UN?)$');
         INSERT INTO listings BY NAME
         SELECT replace(symbol, '-', '/') AS symbol, name, 'crypto' AS class,
                false AS delisted, {built} AS built_utc, summary, currency, website
         FROM read_parquet({cryptos}) WHERE symbol IS NOT NULL;",
        equities = file("equities"),
        etfs = file("etfs"),
        cryptos = file("cryptos"),
    );
    c.execute_batch(&sql).map_err(|e| e.to_string())?;
    let mut add = c
        .prepare(
            "INSERT INTO listings (symbol, name, class, exchange, delisted, underlying, months,
                                   tick, point_value, built_utc)
             VALUES (?, ?, ?, ?, false, ?, ?, ?, ?, ?)",
        )
        .map_err(|e| e.to_string())?;
    for row in curated() {
        add.execute(duckdb::params![
            row.symbol,
            row.name,
            row.class,
            row.exchange,
            row.underlying,
            row.months,
            row.tick,
            row.point_value,
            built
        ])
        .map_err(|e| e.to_string())?;
    }
    c.execute_batch(&format!(
        "COPY listings TO {} (FORMAT parquet, COMPRESSION zstd)",
        quoted(out)
    ))
    .map_err(|e| e.to_string())?;
    let rows: i64 = c
        .query_row("SELECT count(*) FROM listings", [], |r| r.get(0))
        .map_err(|e| e.to_string())?;
    Ok(usize::try_from(rows).unwrap_or_default())
}

/// `path` as a SQL string literal.
fn quoted(path: &Path) -> String {
    format!("'{}'", path.display().to_string().replace('\'', "''"))
}

/// The user's Parquet file `path`: its rows in its own order, under its own
/// column names. Read on a connection of its own, which reaches no store, no
/// extension and no file but `path`.
///
/// # Errors
/// DuckDB's words for a file it cannot read.
pub fn parquet(path: &Path) -> Result<RecordBatch, String> {
    let (path, pattern) = (quoted(path), quoted(&literal(path)));
    let read = || -> duckdb::Result<_> {
        // One thread: the engine lives for one file.
        let config = duckdb::Config::default()
            .enable_autoload_extension(false)?
            .threads(1)?
            .with("async_threads", "1")?;
        let c = duckdb::Connection::open_in_memory_with_flags(config)?;
        c.execute_batch(&format!(
            "SET allowed_paths = [{path}, {pattern}]; SET enable_external_access = false;"
        ))?;
        let names = c
            .prepare(&format!(
                "SELECT name, coalesce(num_children, 0) FROM parquet_schema({pattern})"
            ))?
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<duckdb::Result<Vec<(String, i64)>>>()?;
        // `hive_partitioning`: a `year=2024` directory on the way is no column.
        let mut select = c.prepare(&format!(
            "SELECT * FROM read_parquet({pattern}, hive_partitioning = false)"
        ))?;
        let rows = select.stream_arrow([])?;
        let schema = rows.get_schema();
        Ok((names, schema, rows.collect::<duckdb::Result<Vec<_>>>()?))
    };
    let (names, schema, rows) = read().map_err(|e| {
        // Past its first line DuckDB quotes the statement.
        let words = e.to_string();
        words.lines().next().unwrap_or_default().to_string()
    })?;
    // `read_parquet` renames a column named as an earlier one is, case aside. The
    // schema lists the root, then each column before what it nests.
    let (mut own, mut nested) = (Vec::new(), 0);
    for (name, children) in names.into_iter().skip(1) {
        if nested == 0 {
            own.push(name);
        } else {
            nested -= 1;
        }
        nested += children;
    }
    let fields: Vec<_> = (schema.fields().iter().zip(own))
        .map(|(field, name)| field.as_ref().clone().with_name(name))
        .collect();
    let batch = arrow::compute::concat_batches(&schema, &rows).map_err(|e| e.to_string())?;
    RecordBatch::try_new(Arc::new(Schema::new(fields)), batch.columns().to_vec())
        .map_err(|e| e.to_string())
}

/// `path` as a pattern matching it alone: `read_parquet` takes `*`, `?` and `[`
/// in a path for a glob, whose one escape is a bracket.
fn literal(path: &Path) -> PathBuf {
    path.components()
        .map(|part| match part {
            Component::Normal(name) => PathBuf::from(
                name.to_string_lossy()
                    .replace('[', "[[]")
                    .replace('*', "[*]")
                    .replace('?', "[?]"),
            ),
            part => PathBuf::from(part.as_os_str()),
        })
        .collect()
}

/// The rows of `select` as the Parquet file `out`, whole or a panic.
#[cfg(any(test, feature = "test-support"))]
pub fn write_parquet(select: &str, out: &Path) {
    duckdb::Connection::open_in_memory()
        .and_then(|c| {
            c.execute_batch(&format!(
                "COPY ({select}) TO {} (FORMAT parquet)",
                quoted(out)
            ))
        })
        .unwrap_or_else(|e| panic!("{select}: {e}"));
}

/// One row off the curated files or [`INDEX_ROOTS`].
struct Curated {
    symbol: String,
    name: String,
    class: &'static str,
    exchange: Option<String>,
    underlying: Option<String>,
    months: Option<String>,
    tick: Option<String>,
    point_value: Option<String>,
}

/// The indices, the futures roots and the index option roots, in that order.
fn curated() -> Vec<Curated> {
    let lines = |csv: &'static str| {
        csv.lines()
            .skip(1)
            .filter(|line| !line.is_empty())
            .map(|line| line.split(',').map(str::to_string).collect::<Vec<_>>())
    };
    let indices: Vec<Vec<String>> = lines(INDICES).collect();
    let mut rows: Vec<Curated> = indices
        .iter()
        .map(|cols| Curated {
            symbol: cols[0].clone(),
            name: cols[2].clone(),
            class: "index",
            exchange: None,
            underlying: None,
            months: None,
            tick: None,
            point_value: None,
        })
        .collect();
    rows.extend(lines(FUTURES).map(|cols| Curated {
        symbol: cols[0].clone(),
        name: cols[1].clone(),
        class: "future",
        exchange: Some(cols[2].clone()),
        underlying: None,
        months: Some(cols[3].clone()),
        tick: Some(cols[4].clone()),
        point_value: Some(cols[5].clone()),
    }));
    for (index, roots) in INDEX_ROOTS {
        let underlying = format!("${index}");
        let name = indices
            .iter()
            .find(|cols| cols[0] == underlying)
            .map_or_else(|| index.to_string(), |cols| cols[2].clone());
        rows.extend(roots.iter().map(|root| Curated {
            symbol: (*root).to_string(),
            name: format!("{name} options"),
            class: "option",
            exchange: None,
            underlying: Some(underlying.clone()),
            months: None,
            tick: None,
            point_value: None,
        }));
    }
    rows
}

/// The store's `listings` from the Parquet file `path`, whole, in one
/// transaction.
///
/// # Errors
/// The store's words; the table stands as it was.
fn load(store: &Store, path: &Path) -> Result<(), String> {
    let sql = format!(
        "DELETE FROM listings;
         INSERT INTO listings BY NAME SELECT * FROM read_parquet({});",
        quoted(path)
    );
    db::write_sync(
        &store.root,
        db::Applying::default(),
        move |c| c.execute_batch(&sql).map_err(|e| e.to_string()),
        |_, ()| Ok(()),
    )
}

/// The newest `built_utc` of the store's `listings` (`None` empty) and of
/// the Parquet file `path`.
fn built(store: &Store, path: &Path) -> Result<(Option<i64>, Option<i64>), String> {
    let sql = format!(
        "SELECT (SELECT max(built_utc) FROM listings), \
                (SELECT max(built_utc) FROM read_parquet({}))",
        quoted(path)
    );
    db::read(&store.root, move |c| {
        c.query_row(&sql, [], |r| Ok((r.get(0)?, r.get(1)?)))
            .map_err(|e| e.to_string())
    })
}

/// The embedded bake loaded where the store's `listings` is empty or older
/// than it (a new binary over an older table); whether it was.
/// `read_parquet` takes a path, so the bytes go to
/// `<store root>/listings.parquet` first.
///
/// # Errors
/// The file's or the store's words.
pub fn embed(store: &Store) -> Result<bool, String> {
    let path = store.root.join("listings.parquet");
    std::fs::write(&path, EMBEDDED).map_err(|e| format!("{}: {e}", path.display()))?;
    let (held, baked) = built(store, &path)?;
    let older = held.is_none_or(|held| baked.is_some_and(|baked| held < baked));
    if older {
        load(store, &path)?;
    }
    Ok(older)
}

/// `class`'s listings matching `search` (case-blind, an index's `$` and a
/// pair's separator aside) by symbol or name, a pair `search` spells and none
/// lists first ([`spelled`]), as JSON rows, ranked as [`rank`] ranks, then by market
/// cap tier Mega to Nano (null after Nano), then by symbol; the first `limit`.
/// A futures root's `months` are the exchange's listing months (`HMUZ`).
pub(super) fn found(
    store: &Store,
    class: InstrumentClass,
    search: &str,
    limit: usize,
) -> Vec<Value> {
    let (search, typed) = (bare(search), joined(search));
    let answer = db::read(&store.root, move |c| {
        let mut statement = c
            .prepare(
                "SELECT symbol, name, kind, exchange, delisted, underlying, months
                 FROM (SELECT *, upper(ltrim(symbol, '$')) AS bare, upper(name) AS named,
                              CASE WHEN contains(symbol, '/')
                                   THEN replace(upper(symbol), '/', '') END AS joined
                       FROM listings WHERE class = ?1)
                 WHERE contains(bare, ?2) OR contains(named, ?2) OR starts_with(joined, ?4)
                 ORDER BY CASE WHEN bare = ?2 OR joined = ?4 THEN 0
                               WHEN starts_with(bare, ?2) OR starts_with(joined, ?4) THEN 1
                               WHEN contains(named, ?2) THEN 2 ELSE 3 END,
                          delisted, upper(ltrim(split_part(symbol, '/', 1), '$')) <> ?2,
                          NOT ends_with(symbol, '/USD'),
                          CASE market_cap WHEN 'Mega Cap' THEN 0 WHEN 'Large Cap' THEN 1
                              WHEN 'Mid Cap' THEN 2 WHEN 'Small Cap' THEN 3
                              WHEN 'Micro Cap' THEN 4 WHEN 'Nano Cap' THEN 5 ELSE 6 END,
                          symbol
                 LIMIT ?3",
            )
            .map_err(|e| e.to_string())?;
        let rows = statement
            .query_map(
                duckdb::params![
                    class.wire(),
                    search,
                    i64::try_from(limit).unwrap_or(i64::MAX),
                    typed
                ],
                |r| {
                    let text = |i: usize| r.get::<_, Option<String>>(i);
                    Ok(json!({
                        "symbol": r.get::<_, String>(0)?,
                        "name": text(1)?,
                        "kind": text(2)?,
                        "exchange": text(3)?,
                        "delisted": r.get::<_, bool>(4)?,
                        "underlying": text(5)?,
                        "months": text(6)?,
                    }))
                },
            )
            .map_err(|e| e.to_string())?;
        let mut rows = (rows.collect::<Result<Vec<_>, _>>()).map_err(|e| e.to_string())?;
        if let Some(pair) = spelled(c, class, &typed)?
            && !rows.iter().any(|row| row["symbol"] == pair["symbol"])
        {
            rows.insert(0, pair);
            rows.truncate(limit);
        }
        Ok(rows)
    });
    answer.unwrap_or_else(|why| {
        log::warn!("listings: {why}");
        Vec::new()
    })
}

/// The quotes `listings` holds no pair against.
const STABLES: [&str; 2] = ["USDT", "USDC"];

/// The pair of `class` that `typed`, a [`joined`] search, spells and
/// `listings` never lists: two currencies' forex pair, a listed coin against
/// one of [`STABLES`], where `typed` is no coin itself.
fn spelled(
    c: &duckdb::Connection,
    class: InstrumentClass,
    typed: &str,
) -> Result<Option<Value>, String> {
    let row = |symbol: String, name: Option<String>| json!({"symbol": symbol, "name": name, "delisted": false});
    match class {
        InstrumentClass::Forex => Ok(typed.split_at_checked(3).and_then(|(base, quote)| {
            let pair = format!("{base}/{quote}");
            (base != quote && InstrumentClass::of_symbol(&pair) == class).then(|| row(pair, None))
        })),
        InstrumentClass::Crypto => {
            let Some((base, quote)) =
                (STABLES.into_iter()).find_map(|quote| Some((typed.strip_suffix(quote)?, quote)))
            else {
                return Ok(None);
            };
            let named = c.query_row(
                "SELECT first(name) FILTER (symbol = ?1 || '/USD') FROM listings
                 WHERE class = 'crypto' AND symbol IN (?1 || '/USD', ?2 || '/USD')
                 HAVING count(*) FILTER (symbol = ?1 || '/USD') > 0
                    AND count(*) FILTER (symbol = ?2 || '/USD') = 0",
                [base, typed],
                |r| r.get::<_, Option<String>>(0),
            );
            match named {
                Ok(name) => Ok(Some(row(
                    format!("{base}/{quote}"),
                    name.map(|name| format!("{} {quote}", name.trim_end_matches(" USD"))),
                ))),
                Err(duckdb::Error::QueryReturnedNoRows) => Ok(None),
                Err(e) => Err(e.to_string()),
            }
        }
        _ => Ok(None),
    }
}

/// A curated futures root's months off [`FUTURES`] (`GJMQVZ` for `GC`),
/// `None` for a root not curated.
pub(super) fn months(root: &str) -> Option<&'static str> {
    FUTURES.lines().skip(1).find_map(|line| {
        let mut cols = line.split(',');
        (cols.next() == Some(root)).then(|| cols.nth(2)).flatten()
    })
}

/// `symbol`'s listed (not delisted) `class` listing as a `details` row, known
/// when built: its identity and profile columns, headquarters as
/// `city, state` (the country where no state), `US` for the United States.
pub(super) fn detailed(store: &Store, class: InstrumentClass, symbol: &str) -> Option<Row> {
    let (class, symbol) = (class.wire(), symbol.to_uppercase());
    let found = db::read(&store.root, move |c| {
        let mut statement = c
            .prepare(
                "SELECT symbol, built_utc, name, exchange, currency, country, sector, industry,
                        summary, city, state, website, cusip, figi
                 FROM listings WHERE class = ?1 AND upper(symbol) = ?2 AND NOT delisted
                 LIMIT 1",
            )
            .map_err(|e| e.to_string())?;
        let mut rows = statement
            .query_map(duckdb::params![class, symbol], |r| {
                let text = |i: usize| -> duckdb::Result<Option<String>> {
                    Ok(r.get::<_, Option<String>>(i)?
                        .and_then(|v| details::text(&Value::String(v))))
                };
                let country = text(5)?;
                let region = text(10)?.or_else(|| country.clone());
                Ok(Row {
                    symbol: r.get(0)?,
                    knowable_utc: r.get(1)?,
                    name: text(2)?,
                    exchange: text(3)?,
                    currency: text(4)?,
                    country: country.map(|c| if c == "United States" { "US".into() } else { c }),
                    sector: text(6)?,
                    industry: text(7)?,
                    description: text(8)?,
                    headquarters: details::place(&text(9)?.into(), &region.into()),
                    homepage: text(11)?,
                    cusip: text(12)?,
                    figi: text(13)?,
                    ..Row::default()
                })
            })
            .map_err(|e| e.to_string())?;
        rows.next().transpose().map_err(|e| e.to_string())
    });
    found.unwrap_or_else(|why| {
        log::warn!("listings: {why}");
        None
    })
}

/// The listed (not delisted) equity of each of `wanted` CUSIPs, the first
/// symbol in order where several share one.
///
/// # Errors
/// The store's words.
pub(super) fn symbols_by_cusip(
    store: &Store,
    wanted: HashSet<String>,
) -> Result<HashMap<String, String>, String> {
    db::read(&store.root, move |c| {
        let mut statement = c
            .prepare(
                "SELECT cusip, symbol FROM listings
                 WHERE class = 'equity' AND NOT delisted AND cusip IS NOT NULL
                 ORDER BY symbol",
            )
            .map_err(|e| e.to_string())?;
        let rows = statement
            .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))
            .map_err(|e| e.to_string())?;
        let mut found = HashMap::new();
        for row in rows {
            let (cusip, symbol) = row.map_err(|e| e.to_string())?;
            if wanted.contains(&cusip) {
                found.entry(cusip).or_insert(symbol);
            }
        }
        Ok(found)
    })
}

/// The listed equity sector of each of `wanted` symbols the table states.
///
/// # Errors
/// The store's words.
pub(super) fn sectors(
    store: &Store,
    wanted: HashSet<String>,
) -> Result<HashMap<String, String>, String> {
    let listed = profiles(store, wanted.into_iter().collect())?;
    Ok((listed.into_iter())
        .filter_map(|(symbol, profile)| Some((symbol, profile.sector?)))
        .collect())
}

/// What `listings` states of a listed equity: one taxonomy's sector and
/// industry on every row, known when the table was built.
#[derive(Debug, Clone, Default, PartialEq)]
pub(super) struct Profile {
    pub name: Option<String>,
    pub sector: Option<String>,
    pub industry: Option<String>,
    pub built_utc: i64,
}

/// The listed (not delisted) equity profile of each of `wanted` symbols the
/// table holds, keyed as asked; where a symbol has several rows, the first
/// as [`name`] orders them.
///
/// # Errors
/// The store's words.
pub(super) fn profiles(
    store: &Store,
    wanted: Vec<String>,
) -> Result<HashMap<String, Profile>, String> {
    if wanted.is_empty() {
        return Ok(HashMap::new());
    }
    db::read(&store.root, move |c| {
        let mut statement = c
            .prepare(
                "SELECT a.asked, l.name, l.sector, l.industry, l.built_utc
                 FROM listings l
                 JOIN (SELECT unnest(string_split(?1, ',')) AS asked) a
                   ON upper(l.symbol) = upper(a.asked)
                 WHERE l.class = 'equity' AND NOT l.delisted
                 QUALIFY row_number() OVER (PARTITION BY a.asked
                                            ORDER BY l.kind NULLS FIRST, l.name) = 1",
            )
            .map_err(|e| e.to_string())?;
        let rows = statement
            .query_map([wanted.join(",")], |r| {
                let text = |i: usize| -> duckdb::Result<Option<String>> {
                    Ok(r.get::<_, Option<String>>(i)?
                        .and_then(|v| details::text(&Value::String(v))))
                };
                Ok((
                    r.get::<_, String>(0)?,
                    Profile {
                        name: text(1)?,
                        sector: text(2)?,
                        industry: text(3)?,
                        built_utc: r.get(4)?,
                    },
                ))
            })
            .map_err(|e| e.to_string())?;
        rows.collect::<Result<HashMap<_, _>, _>>()
            .map_err(|e| e.to_string())
    })
}

/// The CUSIP of `symbol`, a listed equity, the first in order where it has
/// several.
///
/// # Errors
/// The store's words.
pub(super) fn cusip_of(store: &Store, symbol: &str) -> Result<Option<String>, String> {
    let symbol = symbol.to_string();
    db::read(&store.root, move |c| {
        c.query_row(
            "SELECT cusip FROM listings WHERE symbol = ? AND class = 'equity' AND NOT delisted
             AND cusip IS NOT NULL ORDER BY cusip LIMIT 1",
            [symbol],
            |r| r.get::<_, String>(0),
        )
        .map(Some)
        .or_else(|e| match e {
            duckdb::Error::QueryReturnedNoRows => Ok(None),
            e => Err(e.to_string()),
        })
    })
}

/// Fills `name` and `primary` on each equity batch part of a [`NAMED`] answer
/// read at now (`listings` is today's table): a listed equity or ETF its name
/// and `true`, any other symbol both null, never `false` (a missing listing
/// proves no secondary one). One read covers every part.
pub(super) fn name(store: &Store, g: &Get, now: i64, answer: &mut Answer) {
    if !NAMED.contains(&g.product) || !g.at.is_none_or(|at| at >= now) {
        return;
    }
    let symbol_of = |item: &str| item.strip_prefix("equity:").map(str::to_uppercase);
    let items = |batch: &RecordBatch| -> Vec<Option<String>> {
        batch.column_by_name("item").map_or_else(Vec::new, |c| {
            c.as_string::<i32>()
                .iter()
                .map(|item| item.and_then(symbol_of))
                .collect()
        })
    };
    let equity = |part: &Part| part.class == Some(InstrumentClass::Equity);
    let mut asked: Vec<String> = answer
        .parts
        .iter()
        .filter(|part| equity(part))
        .filter_map(|part| match &part.rows {
            Rows::Batch(batch) => Some(items(batch)),
            _ => None,
        })
        .flatten()
        .flatten()
        .collect();
    if asked.is_empty() {
        return;
    }
    asked.sort();
    asked.dedup();
    let listed = db::read(&store.root, move |c| {
        let mut statement = c
            .prepare(
                // A join, not `list_contains`: a market week's ~1,600 symbols scan 10x faster.
                "SELECT upper(l.symbol), first(l.name ORDER BY l.kind NULLS FIRST, l.name)
                 FROM listings l
                 JOIN (SELECT unnest(string_split(?1, ',')) AS asked) ON upper(l.symbol) = asked
                 WHERE l.class = 'equity' AND NOT l.delisted
                 GROUP BY 1",
            )
            .map_err(|e| e.to_string())?;
        let rows = statement
            .query_map([asked.join(",")], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, Option<String>>(1)?))
            })
            .map_err(|e| e.to_string())?;
        rows.collect::<Result<HashMap<_, _>, _>>()
            .map_err(|e| e.to_string())
    })
    .unwrap_or_else(|why| {
        log::warn!("listings: {why}");
        HashMap::new()
    });
    for part in answer.parts.iter_mut().filter(|part| equity(part)) {
        let Rows::Batch(batch) = &part.rows else {
            continue;
        };
        let found: Vec<_> = items(batch)
            .into_iter()
            .map(|symbol| symbol.and_then(|s| listed.get(&s)))
            .collect();
        let names: StringArray = found.iter().map(|f| f.and_then(Option::as_deref)).collect();
        let primary: BooleanArray = found.iter().map(|f| f.map(|_| true)).collect();
        let schema = batch.schema();
        let columns = schema
            .fields()
            .iter()
            .zip(batch.columns())
            .map(|(field, column)| match field.name().as_str() {
                "name" => Arc::new(names.clone()) as ArrayRef,
                "primary" => Arc::new(primary.clone()) as ArrayRef,
                _ => column.clone(),
            })
            .collect();
        match RecordBatch::try_new(schema, columns) {
            Ok(named) => part.rows = Rows::Batch(named),
            Err(why) => log::warn!("listings: {why}"),
        }
    }
}

/// A symbol as search compares it: trimmed, uppercase, an index's `$` aside.
#[must_use]
pub fn bare(symbol: &str) -> String {
    symbol.trim().trim_start_matches('$').to_uppercase()
}

/// A search as a pair's two codes joined compare to it: [`bare`], its `/` and
/// `-` out unless it is nothing else.
fn joined(search: &str) -> String {
    let search = bare(search);
    let joined = search.replace(['/', '-'], "");
    if joined.is_empty() { search } else { joined }
}

/// Whether `symbol` is what `search` names (0), starts with it (1) or neither
/// (2), as [`bare`] compares them, a pair's separator aside.
pub(super) fn closeness(symbol: &str, search: &str) -> u8 {
    let (symbol, search) = if symbol.contains('/') {
        (joined(symbol), joined(search))
    } else {
        (bare(symbol), bare(search))
    };
    u8::from(symbol != search) + u8::from(!symbol.starts_with(&search))
}

/// `rows`, search rows, ranked for `search`: the exact symbol first (an index
/// above a future above every other class on that tie: SPX and
/// ES; a pair with its separator left out too), then a symbol
/// starting with the search, then a name holding it, then the rest; inside a
/// tier listed rows above delisted ones, then a pair whose base is the search
/// (`btc`'s BTC/EUR above BTC2/USD), then a `/USD` quote above other quotes
/// (BTCUSD for `btc`), otherwise in the order they came.
#[must_use]
pub fn rank(rows: &RecordBatch, search: &str) -> RecordBatch {
    let search = bare(search);
    let text = |name: &str| rows.column_by_name(name).map(|c| c.as_string::<i32>());
    let (symbols, classes, names) = (text("symbol"), text("class"), text("name"));
    let delisted = rows.column_by_name("delisted").map(|c| c.as_boolean());
    let symbols = symbols.expect("a search row's symbol");
    let mut order: Vec<u32> =
        (0..u32::try_from(rows.num_rows()).expect("a page of rows")).collect();
    order.sort_by_key(|&i| {
        let i = i as usize;
        let symbol = bare(symbols.value(i));
        let is = |column: Option<&arrow::array::StringArray>, word: &str| {
            column.is_some_and(|c| !c.is_null(i) && c.value(i) == word)
        };
        let named =
            names.is_some_and(|c| !c.is_null(i) && c.value(i).to_uppercase().contains(&search));
        let close = closeness(&symbol, &search);
        let tier = if close == 0 {
            if is(classes, "index") {
                0
            } else if is(classes, "future") {
                1
            } else {
                2
            }
        } else if close == 1 {
            3
        } else if named {
            4
        } else {
            5
        };
        (
            tier,
            delisted.is_some_and(|c| !c.is_null(i) && c.value(i)),
            symbol.split('/').next() != Some(search.as_str()),
            !symbol.ends_with("/USD"),
        )
    });
    arrow::compute::take_record_batch(rows, &arrow::array::UInt32Array::from(order))
        .expect("indices inside the batch")
}

/// The rows of `listings` that an equity listing ask names, `None` where the
/// vendor must answer: another class, a word but `symbols`, `exchanges` and a
/// past instant's `to`, a symbol `listings` does not hold listed, or no row on
/// the exchanges. A symbol list is in the asked order, else symbol order; the
/// first `limit`.
pub(super) fn members(store: &Store, ask: &Unit) -> Option<Vec<Value>> {
    if ask.class != InstrumentClass::Equity
        || ask
            .words
            .keys()
            .any(|w| !matches!(w.as_str(), "symbols" | "exchanges" | "to"))
    {
        return None;
    }
    let list = |word: &str| -> Option<Vec<String>> {
        ask.words.get(word).map(|v| {
            v.split(',')
                .map(|s| s.trim().to_uppercase())
                .filter(|s| !s.is_empty())
                .collect()
        })
    };
    let (symbols, exchanges) = (listed_keys(ask), list("exchanges"));
    if symbols.is_none() && exchanges.is_none() {
        return None;
    }
    let listed = db::read(&store.root, |c| {
        let mut statement = c
            .prepare(
                "SELECT symbol, exchange, name FROM listings
                 WHERE class = 'equity' AND NOT delisted ORDER BY symbol",
            )
            .map_err(|e| e.to_string())?;
        let rows = statement
            .query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, Option<String>>(1)?,
                    r.get::<_, Option<String>>(2)?,
                ))
            })
            .map_err(|e| e.to_string())?;
        rows.collect::<Result<Vec<_>, _>>()
            .map_err(|e| e.to_string())
    })
    .unwrap_or_else(|why| {
        log::warn!("listings: {why}");
        Vec::new()
    });
    let on = |exchange: &Option<String>| {
        exchanges
            .as_ref()
            .is_none_or(|e| exchange.as_ref().is_some_and(|x| e.contains(x)))
    };
    let chosen: Vec<_> = match &symbols {
        Some(symbols) => symbols
            .iter()
            .map(|symbol| listed.iter().find(|row| &row.0 == symbol))
            .collect::<Option<Vec<_>>>()?
            .into_iter()
            .filter(|row| on(&row.1))
            .collect(),
        None => listed.iter().filter(|row| on(&row.1)).collect(),
    };
    if symbols.is_none() && chosen.is_empty() {
        return None;
    }
    Some(
        chosen
            .into_iter()
            .take(ask.limit.unwrap_or(usize::MAX))
            .map(|(symbol, exchange, name)| {
                member(
                    &symbol.clone().into(),
                    &exchange.clone().into(),
                    &name.clone().into(),
                )
            })
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use arrow::array::{Array, AsArray};
    use taji_brokerage::reference::search::{Row, to_batch};
    use taji_brokerage::{DataProduct, Get, InstrumentClass, Policy, ProviderId, Rows};

    use std::collections::BTreeMap;

    use super::super::Hub;
    use super::*;

    /// `build` parses a downloaded Parquet file in the kernel: the bundled
    /// engine must carry the 2.0.1 Parquet reader fixes (corrupt-file buffer
    /// overruns).
    #[test]
    fn the_bundled_duckdb_carries_the_parquet_reader_fixes() {
        let c = duckdb::Connection::open_in_memory().unwrap();
        let v: String = c.query_row("SELECT version()", [], |r| r.get(0)).unwrap();
        assert_eq!(v, "v2.0.1");
    }

    /// A small FinanceDatabase in `dir`: listed, delisted, OTC, preferred,
    /// unit, spaced and share-class equities, two ETFs (one OTC) and three crypto
    /// pairs, AAPL's profile and APPLE's place (no state); `market_cap` named `cap`
    /// where `renamed`.
    fn fixture(dir: &Path, renamed: bool) {
        let c = duckdb::Connection::open_in_memory().unwrap();
        let cap = if renamed { "cap" } else { "market_cap" };
        let aapl = |value: &str| format!("CASE symbol WHEN 'AAPL' THEN '{value}' END");
        let sql = format!(
            "COPY (SELECT *, {summary} AS summary, 'USD' AS currency,
                          {sector} AS sector, {industry} AS industry,
                          CASE symbol WHEN 'AAPL' THEN 'United States'
                              WHEN 'APPLE' THEN 'United Kingdom' END AS country,
                          {state} AS state,
                          CASE symbol WHEN 'AAPL' THEN 'Cupertino'
                              WHEN 'APPLE' THEN 'London' END AS city,
                          {website} AS website, {isin} AS isin, {cusip} AS cusip,
                          {figi} AS composite_figi
                   FROM (VALUES
                ('AAPL', 'Apple Inc.', 'NMS', 'Mega Cap', false),
                ('AAPLX', 'Apple Shadow Corp', 'NMS', 'Nano Cap', false),
                ('AAPLD', 'Apple Delisted Inc', 'NYQ', 'Mega Cap', true),
                ('APPLE', 'Pineapple Holdings', 'NYQ', NULL, false),
                ('BRK-B', 'Berkshire Hathaway Inc.', 'NYQ', 'Mega Cap', false),
                ('BAC-PK', 'Bank of America Pref', 'NYQ', NULL, false),
                ('BAC^K', 'Bank of America Pref', 'NYQ', NULL, false),
                ('AAQC-UN', 'Acquisition Units', 'NYQ', NULL, false),
                ('AAQC-U', 'Acquisition Units', 'NYQ', NULL, false),
                ('OTCQ', 'Over The Counter', 'PNK', NULL, false),
                ('GRH PR C', 'A Spaced Preferred', 'NYQ', NULL, false))
              AS t(symbol, name, exchange, {cap}, delisted)) TO {}",
            quoted(&dir.join("equities.parquet")),
            summary = aapl("Apple Inc. designs smartphones."),
            sector = aapl("Information Technology"),
            industry = aapl("Computers & Hardware"),
            state = aapl("CA"),
            website = aapl("http://www.apple.com"),
            isin = aapl("US000000AA05"),
            cusip = aapl("000000AA0"),
            figi = aapl("BBG000000001"),
        );
        c.execute_batch(&sql).unwrap();
        c.execute_batch(&format!(
            "COPY (SELECT *, NULL AS summary, 'USD' AS currency, NULL AS isin
                   FROM (VALUES ('QQQ', 'Invesco QQQ Trust', 'NGM', false),
                                ('OTCE', 'An OTC ETF', 'PNK', false))
              AS t(symbol, name, exchange, delisted)) TO {};
             COPY (SELECT *, NULL AS summary, 'USD' AS currency, NULL AS website
                   FROM (VALUES ('BTC-EUR', 'Bitcoin EUR', 'CCC'),
                                ('BTC2-USD', 'Bitcoin 2 USD', 'CCC'),
                                ('BTC-USD', 'Bitcoin USD', 'CCC'))
              AS t(symbol, name, exchange)) TO {}",
            quoted(&dir.join("etfs.parquet")),
            quoted(&dir.join("cryptos.parquet")),
        ))
        .unwrap();
    }

    /// The listings `fixture` builds, loaded into a fresh store.
    fn listed() -> (tempfile::TempDir, Store) {
        let tmp = tempfile::tempdir().unwrap();
        let fdb = tmp.path().join("fdb");
        std::fs::create_dir_all(&fdb).unwrap();
        fixture(&fdb, false);
        let out = tmp.path().join("listings.parquet");
        assert!(build(&fdb, &out).unwrap() > 0);
        let store = Store::new(tmp.path().join("store"));
        load(&store, &out).unwrap();
        (tmp, store)
    }

    fn symbols(rows: &[Value]) -> Vec<&str> {
        rows.iter()
            .filter_map(|row| row["symbol"].as_str())
            .collect()
    }

    #[test]
    fn the_built_us_listings_are_found_in_tajis_spelling_and_rank_order() {
        let (_tmp, store) = listed();
        for (class, search, limit, expected, why) in [
            (
                InstrumentClass::Equity,
                "",
                100,
                &["AAPL", "BRK.B", "AAPLX", "APPLE", "QQQ", "AAPLD"][..],
                "by cap tier, null, delisted; OTC, preferreds, units, spaced symbols out",
            ),
            (
                InstrumentClass::Equity,
                "aapl",
                10,
                &["AAPL", "AAPLX", "AAPLD"][..],
                "the exact symbol, then its prefix, then delisted",
            ),
            (
                InstrumentClass::Equity,
                "apple",
                10,
                &["APPLE", "AAPL", "AAPLX", "AAPLD"][..],
                "a name holding the search after the symbol it is",
            ),
            (
                InstrumentClass::Equity,
                "appl",
                10,
                &["APPLE", "AAPL", "AAPLX", "AAPLD"][..],
                "a symbol starting with the search above a name holding it",
            ),
            (
                InstrumentClass::Crypto,
                "btc",
                5,
                &["BTC/USD", "BTC/EUR", "BTC2/USD"][..],
                "the search's own coin first, its /USD quote first",
            ),
            (
                InstrumentClass::Option,
                "spx",
                5,
                &["SPX", "SPXW"][..],
                "an option root",
            ),
        ] {
            let rows = found(&store, class, search, limit);
            assert_eq!(symbols(&rows), expected, "{search:?}: {why}");
        }
        let equities = found(&store, InstrumentClass::Equity, "", 100);
        assert_eq!(equities[0]["kind"], Value::Null);
        assert_eq!(equities[0]["exchange"], "NASDAQ");
        let qqq = found(&store, InstrumentClass::Equity, "qqq", 5);
        assert_eq!(qqq[0]["kind"], "etf");
        let spx = found(&store, InstrumentClass::Index, "spx", 5);
        assert_eq!(spx[0]["symbol"], "$SPX");
        assert_eq!(spx[0]["name"], "S&P 500");
        let es = found(&store, InstrumentClass::Future, "es", 5);
        assert_eq!(es[0]["symbol"], "ES");
        assert_eq!(es[0]["months"], "HMUZ");
    }

    /// A file whose columns differ fails the build, and the table stands.
    #[test]
    fn a_renamed_column_keeps_the_table() {
        let (tmp, store) = listed();
        let fdb = tmp.path().join("renamed");
        std::fs::create_dir_all(&fdb).unwrap();
        fixture(&fdb, true);
        let out = tmp.path().join("renamed.parquet");
        let refused = build(&fdb, &out).unwrap_err();
        assert!(refused.contains("market_cap"), "{refused}");
        assert!(!out.exists());
        assert_eq!(
            found(&store, InstrumentClass::Equity, "aapl", 1)[0]["symbol"],
            "AAPL"
        );
    }

    /// The kernel's listings are the embedded bake alone: nothing outside the
    /// tests reaches the network for them.
    #[test]
    fn the_kernel_downloads_no_listings() {
        let source = include_str!("listings.rs");
        let kernel = source.split("#[cfg(test)]").next().unwrap();
        for network in ["reqwest", "raw.githubusercontent.com"] {
            assert!(!kernel.contains(network), "{network}");
        }
    }

    /// The search rows of `class` for `search` off `hub`.
    async fn searched(hub: &Hub, class: InstrumentClass, search: &str) -> RecordBatch {
        searched_at(hub, class, search, taji_types::clock::now().as_second()).await
    }

    /// [`searched`], read at `now`.
    async fn searched_at(hub: &Hub, class: InstrumentClass, search: &str, now: i64) -> RecordBatch {
        let g = Get {
            class: Some(class),
            words: [("search".to_string(), search.to_string())].into(),
            ..Get::new(DataProduct::Search, Vec::new(), now)
        };
        let answer = hub
            .get(&g, &Policy::default(), now)
            .await
            .expect("an answer")
            .expect("no miss");
        let batches: Vec<RecordBatch> = answer
            .parts
            .into_iter()
            .filter_map(|part| match part.rows {
                Rows::Batch(batch) => Some(batch),
                _ => None,
            })
            .collect();
        arrow::compute::concat_batches(&taji_brokerage::reference::search::schema(), &batches)
            .unwrap()
    }

    fn column(batch: &RecordBatch, name: &str) -> Vec<String> {
        batch
            .column_by_name(name)
            .unwrap()
            .as_string::<i32>()
            .iter()
            .map(|v| v.unwrap_or_default().to_string())
            .collect()
    }

    /// The embedded bake loads into an empty store, and not again over it.
    /// With nothing linked, it answers: the exact symbol first, an ETF its
    /// kind, a crypto pair and a share class in Taji's spelling, and a delisted
    /// symbol below the listed ones of its tier. A pair is found by its two
    /// codes, joined or with either separator, one `listings` lists only against
    /// other quotes and a forex one among them. AAPL's details are its identity
    /// and profile, each sourced `listings`; a past `to` gets no listing, so the
    /// refusal.
    #[tokio::test]
    async fn the_bake_loads_once_and_answers_with_nothing_linked() {
        let tmp = tempfile::tempdir().unwrap();
        let store = Store::new(tmp.path().to_path_buf());
        assert_eq!(embed(&store), Ok(true));
        assert_eq!(embed(&store), Ok(false), "loaded once");
        let hub = Hub::stored(Vec::new(), tokio::runtime::Handle::current(), store);
        let aapl = searched(&hub, InstrumentClass::Equity, "aapl").await;
        assert_eq!(column(&aapl, "symbol")[0], "AAPL");
        assert_eq!(column(&aapl, "provider")[0], "listings");
        let served = aapl.column_by_name("served_by").unwrap().as_list::<i32>();
        assert_eq!(served.value(0).len(), 0, "nothing linked serves it");
        let qqq = searched(&hub, InstrumentClass::Equity, "qqq").await;
        assert_eq!(
            (
                column(&qqq, "symbol")[0].as_str(),
                column(&qqq, "kind")[0].as_str()
            ),
            ("QQQ", "etf")
        );
        for (search, first) in [("btc", "BTC/USD"), ("eth", "ETH/USD")] {
            let pairs = searched(&hub, InstrumentClass::Crypto, search).await;
            assert_eq!(column(&pairs, "symbol")[0], first);
        }
        assert!(
            column(
                &searched(&hub, InstrumentClass::Equity, "brk").await,
                "symbol"
            )
            .contains(&"BRK.B".to_string())
        );
        let tw = searched(&hub, InstrumentClass::Equity, "tw").await;
        let at = |symbol: &str| column(&tw, "symbol").iter().position(|s| s == symbol);
        let delisted = tw.column_by_name("delisted").unwrap().as_boolean();
        assert!(delisted.value(at("TWTR").unwrap()), "Twitter is delisted");
        assert!(at("TWLO") < at("TWTR"), "{:?}", column(&tw, "symbol"));

        for (text, pair) in [
            ("btcusd", "BTC/USD"),
            ("btc-usd", "BTC/USD"),
            ("btc/usd", "BTC/USD"),
            ("ethusdt", "ETH/USDT"),
            ("eth-usdt", "ETH/USDT"),
            ("eurusd", "EUR/USD"),
            ("eur/usd", "EUR/USD"),
            ("ethusd", "ETH/USD"),
            ("aapl", "AAPL"),
        ] {
            assert_eq!(first(&hub, text).await, pair, "{text}");
        }
        let tether = searched(&hub, InstrumentClass::Crypto, "ethusdt").await;
        assert_eq!(column(&tether, "name")[0], "Ethereum USDT");

        let aapl = details_of(&hub, "AAPL", None, None).await.expect("AAPL");
        for (name, value) in [
            ("name", "Apple Inc."),
            ("sector", "Information Technology"),
            ("industry", "Computers & Hardware"),
            ("homepage", "http://www.apple.com"),
            ("headquarters", "Cupertino, CA"),
        ] {
            assert_eq!(column(&aapl, name)[0], value, "{name}");
        }
        assert!(column(&aapl, "description")[0].starts_with("Apple Inc. designs"));
        assert_eq!(column(&aapl, "cusip")[0].len(), 9);
        let sources = sourced(&aapl);
        for name in [
            "name",
            "sector",
            "industry",
            "description",
            "homepage",
            "cusip",
        ] {
            assert_eq!(sources[name], "listings", "{name}: {sources:?}");
        }
        let past = taji_types::clock::now().as_second() - 30 * 86_400;
        assert!(details_of(&hub, "AAPL", Some(past), None).await.is_none());
    }

    /// The first symbol of a search of `text` in every class, ranked across them
    /// as `get/search` naming no class ranks.
    async fn first(hub: &Hub, text: &str) -> String {
        let now = taji_types::clock::now().as_second();
        let mut found = Vec::new();
        for class in InstrumentClass::ALL {
            let g = Get {
                class: Some(class),
                words: [("search".to_string(), text.to_string())].into(),
                ..Get::new(DataProduct::Search, Vec::new(), now)
            };
            if let Ok(Ok(answer)) = hub.get(&g, &Policy::default(), now).await {
                found.extend(answer.parts.into_iter().filter_map(|part| match part.rows {
                    Rows::Batch(batch) => Some(batch),
                    _ => None,
                }));
            }
        }
        let schema = taji_brokerage::reference::search::schema();
        let rows = arrow::compute::concat_batches(&schema, &found).unwrap();
        let ranked = column(&rank(&rows, text), "symbol");
        ranked.first().cloned().unwrap_or_default()
    }

    /// The linked providers that chart a row's class are its `served_by`:
    /// Alpaca alone charts BTC/USD, though it searches no crypto.
    #[tokio::test]
    async fn served_by_names_who_charts_the_class() {
        let (_tmp, store) = listed();
        let hub = Hub::stored(
            vec![(
                taji_alpaca::provider(),
                super::super::tests::FakeStream::new()
                    as std::sync::Arc<dyn taji_brokerage::traits::LiveStream>,
            )],
            tokio::runtime::Handle::current(),
            store,
        );
        let rows = searched(&hub, InstrumentClass::Crypto, "btc").await;
        assert_eq!(column(&rows, "symbol")[0], "BTC/USD");
        let served = rows.column_by_name("served_by").unwrap().as_list::<i32>();
        assert_eq!(
            served
                .value(0)
                .as_string::<i32>()
                .iter()
                .flatten()
                .collect::<Vec<_>>(),
            ["alpaca"]
        );
    }

    /// An exact listed symbol asks no vendor, a futures or option root among
    /// them; an exact delisted one (a reused ticker) does; the listing leads
    /// either way.
    #[test]
    fn only_an_exact_listed_symbol_skips_the_vendor() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let (hub, seen) = super::super::tests::massive_hub_on(
            &rt,
            dir.path(),
            super::super::tests::massive_products,
        );
        let fdb = dir.path().join("fdb");
        std::fs::create_dir_all(&fdb).unwrap();
        fixture(&fdb, false);
        let out = dir.path().join("listings.parquet");
        build(&fdb, &out).unwrap();
        load(&hub.store, &out).unwrap();
        let asked = |class, search: &str| {
            let _ = seen.try_iter().count();
            let rows = rt.block_on(searched(&hub, class, search));
            let calls = seen
                .try_iter()
                .filter(|line| line.to_lowercase().contains(&format!("={search}")))
                .count();
            (column(&rows, "symbol")[0].clone(), calls)
        };
        assert_eq!(asked(InstrumentClass::Equity, "aapl"), ("AAPL".into(), 0));
        assert_eq!(asked(InstrumentClass::Equity, "aapld"), ("AAPLD".into(), 1));
        assert_eq!(asked(InstrumentClass::Future, "zn"), ("ZN".into(), 0));
        assert_eq!(asked(InstrumentClass::Index, "spx"), ("$SPX".into(), 0));
        assert_eq!(asked(InstrumentClass::Option, "spx"), ("SPX".into(), 0));
    }

    /// A vendor search that lands a second after the read's instant still
    /// answers: its rows and the listing's are known at that instant, never
    /// cut past it. Read a second behind the wall clock, every answer lands
    /// a second late.
    #[test]
    fn a_search_whose_vendor_lands_a_second_late_still_answers() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let (hub, seen) = super::super::tests::massive_hub_on(
            &rt,
            dir.path(),
            super::super::tests::massive_products,
        );
        let fdb = dir.path().join("fdb");
        std::fs::create_dir_all(&fdb).unwrap();
        fixture(&fdb, false);
        let out = dir.path().join("listings.parquet");
        build(&fdb, &out).unwrap();
        load(&hub.store, &out).unwrap();
        let now = taji_types::clock::now().as_second() - 1;
        let rows = rt.block_on(searched_at(&hub, InstrumentClass::Equity, "aapld", now));
        assert!(seen.try_iter().count() > 0, "the vendor was asked");
        assert_eq!(
            column(&rows, "symbol"),
            ["AAPLD", "AAPL"],
            "the listing's row, then the vendor's"
        );
    }

    /// A search at a past `at` never answers a stored vendor answer fetched
    /// after it; one fetched before it, it does.
    #[test]
    fn a_past_search_answers_no_answer_fetched_after_it() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let (hub, _seen) = super::super::tests::massive_hub_on(
            &rt,
            dir.path(),
            super::super::tests::massive_products,
        );
        let fdb = dir.path().join("fdb");
        std::fs::create_dir_all(&fdb).unwrap();
        fixture(&fdb, false);
        let out = dir.path().join("listings.parquet");
        build(&fdb, &out).unwrap();
        load(&hub.store, &out).unwrap();
        let now = taji_types::clock::now().as_second();
        let fetched = now - 3_600;
        let unit = Unit {
            product: DataProduct::Search,
            class: InstrumentClass::Equity,
            asked: None,
            from: None,
            to: None,
            limit: None,
            words: [("search".to_string(), "aapld".to_string())].into(),
            refresh: false,
        };
        let body = json!({"rows": [{"ticker": "AAPLDZ", "name": "Later Inc"}],
            "source": "massive", "fetched_at_utc": fetched});
        hub.store
            .append(
                &super::super::products::key(&unit, taji_massive::provider()),
                fetched,
                &body,
            )
            .unwrap();
        hub.store.settled().expect("landed");
        let at = |at: i64| {
            let g = Get {
                class: Some(InstrumentClass::Equity),
                words: [("search".to_string(), "aapld".to_string())].into(),
                at: Some(at),
                ..Get::new(DataProduct::Search, Vec::new(), at)
            };
            let answer = rt
                .block_on(hub.get(&g, &Policy::default(), now))
                .expect("an answer")
                .expect("no miss");
            answer
                .parts
                .into_iter()
                .filter_map(|part| match part.rows {
                    Rows::Batch(batch) => Some(column(&batch, "symbol")),
                    _ => None,
                })
                .flatten()
                .collect::<Vec<_>>()
        };
        assert!(
            at(fetched + 600).contains(&"AAPLDZ".to_string()),
            "fetched before the read"
        );
        assert!(
            !at(fetched - 600).contains(&"AAPLDZ".to_string()),
            "fetched after the read"
        );
    }

    #[test]
    fn rank_puts_the_exact_symbol_first_an_index_on_a_tie() {
        let ranked = |rows: &[(&str, &str, bool)], search: &str| -> Vec<String> {
            let rows: Vec<Row> = rows
                .iter()
                .map(|(symbol, class, delisted)| Row {
                    symbol: (*symbol).into(),
                    knowable_utc: 1,
                    class: Some((*class).into()),
                    delisted: Some(*delisted),
                    ..Row::default()
                })
                .collect();
            column(&rank(&to_batch(&rows).unwrap(), search), "symbol")
        };
        assert_eq!(
            ranked(
                &[
                    ("XSPX", "equity", false),
                    ("SPXD", "equity", true),
                    ("SPXL", "equity", false),
                    ("SPX", "equity", false),
                    ("$SPX", "index", false),
                    ("SPXC", "equity", false),
                ],
                "SPX"
            ),
            ["$SPX", "SPX", "SPXL", "SPXC", "SPXD", "XSPX"]
        );
        let es: Vec<Row> = [("ES", "equity"), ("ES", "future"), ("ESV", "equity")]
            .iter()
            .map(|(symbol, class)| Row {
                symbol: (*symbol).into(),
                knowable_utc: 1,
                class: Some((*class).into()),
                delisted: Some(false),
                ..Row::default()
            })
            .collect();
        assert_eq!(
            column(&rank(&to_batch(&es).unwrap(), "es"), "class"),
            ["future", "equity", "equity"],
            "the future above the stock on the exact symbol, as ES"
        );
        assert_eq!(
            ranked(
                &[
                    ("BTC2/USD", "crypto", false),
                    ("BTC/EUR", "crypto", false),
                    ("BTC/USD", "crypto", false)
                ],
                "btc"
            ),
            ["BTC/USD", "BTC/EUR", "BTC2/USD"],
            "the search's own coin first in its tier, its /USD quote first"
        );
        for (search, first) in [
            ("btcusd", "BTC/USD"),
            ("btc-usd", "BTC/USD"),
            ("ethusdt", "ETH/USDT"),
            ("eurusd", "EUR/USD"),
        ] {
            let rows = [
                ("BTCUSDX", "equity", false),
                ("ETHUSDTX", "equity", false),
                ("EURUSDX", "equity", false),
                ("BTC2/USD", "crypto", false),
                ("BTC/USD", "crypto", false),
                ("ETH/USDT", "crypto", false),
                ("EUR/USD", "forex", false),
            ];
            assert_eq!(ranked(&rows, search)[0], first, "{search}");
        }
    }

    /// The bake (`assets/listings.parquet`) and FinanceDatabase's notice
    /// (`assets/listings.LICENSE`), off the four upstream files at [`PIN`];
    /// every `indices.csv` row naming a FinanceDatabase symbol must find it
    /// there. Rerun by hand to refresh the bake:
    ///
    /// ```text
    /// cargo test -p taji-trading --lib hub::listings::tests::write_the_listings -- --ignored
    /// ```
    #[test]
    #[ignore = "dev tool: downloads FinanceDatabase, writes assets/listings.*"]
    fn write_the_listings() {
        const PIN: &str = "3815eb341c7aa7bfae4a720744093e75528b6099";
        let base = format!("https://raw.githubusercontent.com/JerBouma/FinanceDatabase/{PIN}");
        let tmp = tempfile::tempdir().unwrap();
        let fetch = |path: &str| {
            reqwest::blocking::get(format!("{base}/{path}"))
                .and_then(reqwest::blocking::Response::error_for_status)
                .and_then(reqwest::blocking::Response::bytes)
                .unwrap_or_else(|e| panic!("{path}: {e}"))
        };
        for name in ["equities", "etfs", "indices", "cryptos"] {
            let path = tmp.path().join(format!("{name}.parquet"));
            std::fs::write(&path, fetch(&format!("compression/{name}.parquet"))).unwrap();
        }
        let c = duckdb::Connection::open_in_memory().unwrap();
        let upstream = quoted(&tmp.path().join("indices.parquet"));
        for line in INDICES.lines().skip(1) {
            let named = line.split(',').nth(1).unwrap_or_default();
            if named.is_empty() {
                continue;
            }
            let held: i64 = c
                .query_row(
                    &format!("SELECT count(*) FROM read_parquet({upstream}) WHERE symbol = ?"),
                    [named],
                    |r| r.get(0),
                )
                .unwrap();
            assert!(held > 0, "indices.csv: {named} is not in FinanceDatabase");
        }
        let assets = Path::new(env!("TAJI_CHECKOUT")).join("engine/crates/taji-trading/assets");
        let rows = build(tmp.path(), &assets.join("listings.parquet")).unwrap();
        let license = String::from_utf8(fetch("LICENSE").to_vec()).unwrap();
        std::fs::write(
            assets.join("listings.LICENSE"),
            format!(
                "assets/listings.parquet is built from FinanceDatabase \
                 (github.com/JerBouma/FinanceDatabase, commit {PIN}) under its license below. \
                 That license covers FinanceDatabase's own work: the data it collected (CUSIPs, \
                 company summaries and the other fields) belongs to its owners and is not covered \
                 by it.\n\n{license}"
            ),
        )
        .unwrap();
        println!("wrote {rows} listings");
    }

    /// A market earnings week at now names a listed symbol and marks it
    /// primary; a delisted or unlisted one (NSRGY) gets neither, and the
    /// schema, its metadata and the count stay. At a past `at` nothing is filled.
    #[test]
    fn listings_name_the_earnings_rows_at_now() {
        use taji_brokerage::reference::earnings;
        use taji_brokerage::{Source, read::Part};

        let (_tmp, store) = listed();
        let now = 1_800_000_000;
        let batch = earnings::to_batch(&["AAPL", "AAPLD", "NSRGY"].map(|symbol| earnings::Row {
            symbol: symbol.into(),
            item: format!("equity:{symbol}"),
            knowable_utc: now,
            ..earnings::Row::default()
        }))
        .unwrap();
        let answer = || Answer {
            product: DataProduct::Earnings,
            parts: vec![Part {
                tried: Vec::new(),
                symbol: None,
                class: Some(InstrumentClass::Equity),
                provider: Some(taji_yahoo::provider()),
                source: Source::Store,
                fetched_at_utc: None,
                through_utc: None,
                count: 3,
                clamped: false,
                rows: Rows::Batch(batch.clone()),
                error: None,
                cost_usd: None,
                segments: Vec::new(),
            }],
            missing: Vec::new(),
        };
        let filled = |at: Option<i64>| {
            let g = Get {
                class: Some(InstrumentClass::Equity),
                at,
                ..Get::new(DataProduct::Earnings, Vec::new(), now)
            };
            let mut answer = answer();
            name(&store, &g, now, &mut answer);
            let part = answer.parts.remove(0);
            assert_eq!(part.count, 3);
            let Rows::Batch(rows) = part.rows else {
                panic!("a batch");
            };
            assert_eq!(rows.schema(), batch.schema());
            let names = rows.column_by_name("name").unwrap().as_string::<i32>();
            let primary = rows.column_by_name("primary").unwrap().as_boolean();
            (0..rows.num_rows())
                .map(|i| {
                    (
                        names.is_valid(i).then(|| names.value(i).to_string()),
                        primary.is_valid(i).then(|| primary.value(i)),
                    )
                })
                .collect::<Vec<_>>()
        };
        assert_eq!(
            filled(None),
            [
                (Some("Apple Inc.".to_string()), Some(true)),
                (None, None),
                (None, None),
            ]
        );
        assert_eq!(filled(Some(now - 86_400)), vec![(None, None); 3]);
    }

    /// A listing's details row: its profile, headquarters `city, state` else
    /// `city, country`, the United States as `US`; none for a delisted or
    /// unknown symbol or another class.
    #[test]
    fn a_listing_maps_to_a_details_row() {
        let (_tmp, store) = listed();
        let aapl = detailed(&store, InstrumentClass::Equity, "aapl").expect("AAPL");
        assert_eq!(
            (
                aapl.symbol.as_str(),
                aapl.name.as_deref(),
                aapl.exchange.as_deref(),
                aapl.currency.as_deref(),
                aapl.country.as_deref(),
                aapl.headquarters.as_deref(),
            ),
            (
                "AAPL",
                Some("Apple Inc."),
                Some("NASDAQ"),
                Some("USD"),
                Some("US"),
                Some("Cupertino, CA")
            )
        );
        assert_eq!(
            (
                aapl.sector.as_deref(),
                aapl.industry.as_deref(),
                aapl.description.as_deref(),
                aapl.homepage.as_deref(),
                aapl.cusip.as_deref(),
                aapl.figi.as_deref(),
            ),
            (
                Some("Information Technology"),
                Some("Computers & Hardware"),
                Some("Apple Inc. designs smartphones."),
                Some("http://www.apple.com"),
                Some("000000AA0"),
                Some("BBG000000001")
            )
        );
        let apple = detailed(&store, InstrumentClass::Equity, "APPLE").expect("APPLE");
        assert_eq!(
            (apple.country.as_deref(), apple.headquarters.as_deref()),
            (Some("United Kingdom"), Some("London, United Kingdom"))
        );
        let btc = detailed(&store, InstrumentClass::Crypto, "BTC/USD").expect("a pair");
        assert_eq!(btc.currency.as_deref(), Some("USD"));
        assert!(detailed(&store, InstrumentClass::Equity, "AAPLD").is_none());
        assert!(detailed(&store, InstrumentClass::Equity, "NOPE").is_none());
        assert!(detailed(&store, InstrumentClass::Crypto, "AAPL").is_none());
    }

    /// A constituents profile: each listed equity asked, keyed as asked, a
    /// share class by its dotted symbol; none for a delisted or unknown one.
    #[test]
    fn profiles_answer_each_listed_equity_as_asked() {
        let (_tmp, store) = listed();
        let asked = ["aapl", "BRK.B", "AAPLD", "NOPE", "QQQ"].map(String::from);
        let found = profiles(&store, asked.to_vec()).unwrap();
        let mut keys: Vec<&str> = found.keys().map(String::as_str).collect();
        keys.sort_unstable();
        assert_eq!(keys, ["BRK.B", "QQQ", "aapl"]);
        let aapl = &found["aapl"];
        assert_eq!(
            (
                aapl.name.as_deref(),
                aapl.sector.as_deref(),
                aapl.industry.as_deref()
            ),
            (
                Some("Apple Inc."),
                Some("Information Technology"),
                Some("Computers & Hardware")
            )
        );
        assert!(aapl.built_utc > 0);
        assert_eq!(found["BRK.B"].sector, None);
        assert_eq!(
            sectors(&store, HashSet::from(["AAPL".to_string(), "BRK.B".into()])).unwrap(),
            HashMap::from([("AAPL".to_string(), "Information Technology".to_string())])
        );
        assert!(profiles(&store, Vec::new()).unwrap().is_empty());
    }

    /// `symbol`'s equity details off `hub` at `at` (now where `None`), from
    /// `provider` alone where named; `None` refused.
    async fn details_of(
        hub: &Hub,
        symbol: &str,
        at: Option<i64>,
        provider: Option<ProviderId>,
    ) -> Option<RecordBatch> {
        let now = taji_types::clock::now().as_second();
        let g = Get {
            at,
            ..Get::new(
                DataProduct::Details,
                taji_brokerage::Subject::of_row(InstrumentClass::Equity, symbol)
                    .ok()
                    .into_iter()
                    .collect(),
                at.unwrap_or(now),
            )
        };
        let policy = Policy {
            provider,
            ..Policy::default()
        };
        let answer = hub.get(&g, &policy, now).await.ok()?.ok()?;
        answer.parts.into_iter().find_map(|part| match part.rows {
            Rows::Batch(batch) => Some(batch),
            _ => None,
        })
    }

    fn sourced(batch: &RecordBatch) -> BTreeMap<String, String> {
        details::sources_of(batch).into_iter().collect()
    }

    /// A linked vendor stating `name` wins it, the listing fills what it
    /// leaves; a named provider is that source alone.
    #[test]
    fn a_linked_vendor_wins_over_the_listing() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let (hub, _seen) = super::super::tests::massive_hub_on(
            &rt,
            dir.path(),
            super::super::tests::massive_products,
        );
        let fdb = dir.path().join("fdb");
        std::fs::create_dir_all(&fdb).unwrap();
        fixture(&fdb, false);
        let out = dir.path().join("listings.parquet");
        build(&fdb, &out).unwrap();
        load(&hub.store, &out).unwrap();
        let aapl = rt
            .block_on(details_of(&hub, "AAPL", None, None))
            .expect("AAPL");
        let sources = sourced(&aapl);
        assert_eq!(sources["name"], "massive", "{sources:?}");
        assert_eq!(sources["sector"], "listings", "{sources:?}");
        assert_eq!(column(&aapl, "sector")[0], "Information Technology");
        let named = rt
            .block_on(details_of(
                &hub,
                "AAPL",
                None,
                Some(taji_massive::provider()),
            ))
            .expect("massive's AAPL");
        assert_eq!(column(&named, "sector")[0], "");
        assert!(sourced(&named).values().all(|p| p != "listings"));
    }

    fn listing_ask(words: &[(&str, &str)], limit: Option<usize>) -> Unit {
        Unit {
            product: DataProduct::Search,
            class: InstrumentClass::Equity,
            asked: None,
            from: None,
            to: None,
            limit,
            words: words
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect::<BTreeMap<_, _>>(),
            refresh: false,
        }
    }

    /// A symbol list `listings` holds whole is its own answer, in the asked
    /// order; a delisted or unknown symbol, another word or another class
    /// sends the ask to the vendor.
    #[test]
    fn a_symbol_list_listings_hold_is_answered_from_them() {
        let (_tmp, store) = listed();
        let ask = |words: &[(&str, &str)]| listing_ask(words, None);
        let rows =
            members(&store, &ask(&[("symbols", "equity:QQQ,equity:AAPL")])).expect("both listed");
        assert_eq!(symbols(&rows), ["QQQ", "AAPL"]);
        assert_eq!(rows[1]["exchange"], "NASDAQ");
        assert_eq!(rows[1]["tradable"], true);
        assert_eq!(
            symbols(
                &members(
                    &store,
                    &listing_ask(&[("symbols", "equity:QQQ,equity:AAPL")], Some(1))
                )
                .unwrap()
            ),
            ["QQQ"]
        );
        for words in [
            &[("symbols", "equity:AAPL,equity:AAPLD")][..],
            &[("symbols", "equity:AAPL,equity:NOPE")],
            &[("exchanges", "OTC")],
            &[("colour", "red")],
        ] {
            assert!(members(&store, &ask(words)).is_none(), "{words:?}");
        }
        let nyse = members(&store, &ask(&[("exchanges", "nyse")])).expect("a listed exchange");
        assert_eq!(symbols(&nyse), ["APPLE", "BRK.B"]);
        let on_nyse = members(
            &store,
            &ask(&[
                ("symbols", "equity:AAPL,equity:APPLE"),
                ("exchanges", "NYSE"),
            ]),
        );
        assert_eq!(symbols(&on_nyse.expect("both listed")), ["APPLE"]);
        let future = Unit {
            class: InstrumentClass::Future,
            ..ask(&[("symbols", "equity:AAPL")])
        };
        assert!(members(&store, &future).is_none());
    }
}
