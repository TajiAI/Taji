//! `assets`: a provider's listed roster, a row per symbol, written off the
//! roster's pull and replayed with it, so
//! a rebuild over the same log holds it again. Equity search narrows it in SQL
//! and `instrument` reads one row by symbol; neither parses the whole roster.
//! The read that pulled answers off the rows it pulled, their write queued.

use std::collections::HashMap;
use std::sync::Arc;

use arrow::array::{ArrayRef, BooleanArray, Int64Array, RecordBatch, StringArray};
use serde_json::{Value, json};
use taji_brokerage::ProviderId;

use super::products::Unit;
use super::store::{Store, db};

/// When `provider`'s held roster was read, `None` where none is held.
///
/// # Errors
/// The store's words.
pub(super) fn fetched(store: &Store, provider: ProviderId) -> Result<Option<i64>, String> {
    let provider = provider.wire();
    db::read(&store.root, move |c| {
        c.query_row(
            "SELECT max(fetched_utc) FROM assets WHERE provider = ?",
            [provider],
            |r| r.get(0),
        )
        .map_err(|e| e.to_string())
    })
}

/// `rows`, `provider`'s roster read at `at`, queued to replace the one held: a
/// read before it commits sees the roster held before, or none, and pulls again.
///
/// # Errors
/// The store's words where the write cannot be queued.
pub(super) fn keep(
    store: &Store,
    provider: ProviderId,
    rows: &[Value],
    at: i64,
) -> Result<(), String> {
    let batch = batch_of(provider, rows, at)?;
    db::write(
        &store.root,
        db::Applying::default(),
        move |c| written(c, provider, batch.clone()),
        |_, ()| Ok(()),
        |wrote| {
            if let Err(why) = wrote {
                log::warn!("assets: roster not kept: {why}");
            }
        },
    )
}

/// A roster pull's answer `body`, landed at `at`, [`keep`]ed at the instant its
/// replay writes; any other ask keeps nothing.
///
/// # Errors
/// As [`keep`].
pub(super) fn pulled(
    store: &Store,
    provider: ProviderId,
    ask: &Unit,
    body: &Value,
    at: i64,
) -> Result<(), String> {
    roster_rows(ask, body).map_or(Ok(()), |rows| keep(store, provider, rows, at))
}

/// What [`pulled`] wrote of a roster pull's answer, replayed in the transaction
/// `c`; any other ask writes nothing.
pub(super) fn replayed(
    c: &duckdb::Connection,
    provider: ProviderId,
    ask: &Unit,
    body: &Value,
    at: i64,
) -> Result<(), String> {
    roster_rows(ask, body).map_or(Ok(()), |rows| {
        written(c, provider, batch_of(provider, rows, at)?)
    })
}

/// `body`'s rows where `ask` reads the roster.
fn roster_rows<'a>(ask: &Unit, body: &'a Value) -> Option<&'a [Value]> {
    (ask.words.contains_key(taji_plugin::vendor::read::ROSTER))
        .then(|| body["rows"].as_array().map_or(&[][..], Vec::as_slice))
}

fn written(c: &duckdb::Connection, provider: ProviderId, batch: RecordBatch) -> Result<(), String> {
    c.execute("DELETE FROM assets WHERE provider = ?", [provider.wire()])
        .map_err(|e| e.to_string())?;
    db::append(c, "assets", batch)
}

/// `rows` as held: each with its upper-cased symbol, a symbol named twice once
/// (its last), its index `seq` the vendor's order.
fn kept(rows: &[Value]) -> Vec<(i64, String, &Value)> {
    let symbol = |row: &Value| row["symbol"].as_str().map(str::to_ascii_uppercase);
    let mut last = HashMap::new();
    for (i, row) in rows.iter().enumerate() {
        if let Some(symbol) = symbol(row) {
            last.insert(symbol, i);
        }
    }
    rows.iter()
        .enumerate()
        .filter_map(|(i, row)| {
            let symbol = symbol(row)?;
            (last[&symbol] == i).then(|| (i64::try_from(i).unwrap_or(i64::MAX), symbol, row))
        })
        .collect()
}

/// [`kept`]'s rows as the table's columns in order.
fn batch_of(provider: ProviderId, rows: &[Value], at: i64) -> Result<RecordBatch, String> {
    let kept = kept(rows);
    let n = kept.len();
    let text = |field: &str| {
        Arc::new(StringArray::from_iter(
            kept.iter().map(|(_, _, row)| row[field].as_str()),
        )) as ArrayRef
    };
    RecordBatch::try_from_iter([
        (
            "provider",
            Arc::new(StringArray::from(vec![provider.wire(); n])) as ArrayRef,
        ),
        (
            "symbol",
            Arc::new(StringArray::from_iter_values(
                kept.iter().map(|(_, symbol, _)| symbol),
            )) as ArrayRef,
        ),
        (
            "seq",
            Arc::new(Int64Array::from_iter_values(
                kept.iter().map(|(i, _, _)| *i),
            )) as ArrayRef,
        ),
        ("name", text("name")),
        ("exchange", text("exchange")),
        (
            "tradable",
            Arc::new(BooleanArray::from_iter(
                kept.iter().map(|(_, _, row)| Some(row["tradable"] == true)),
            )) as ArrayRef,
        ),
        (
            "fetched_utc",
            Arc::new(Int64Array::from(vec![at; n])) as ArrayRef,
        ),
        (
            "row",
            Arc::new(StringArray::from_iter_values(
                kept.iter().map(|(_, _, row)| row.to_string()),
            )) as ArrayRef,
        ),
    ])
    .map_err(|e| e.to_string())
}

/// `provider`'s row whose symbol is `symbol`, case-blind: off `pulled`, the
/// roster this read pulled, else the held one.
///
/// # Errors
/// The store's words.
pub(super) fn row(
    store: &Store,
    provider: ProviderId,
    pulled: Option<&[Value]>,
    symbol: &str,
) -> Result<Option<Value>, String> {
    let symbol = symbol.to_ascii_uppercase();
    if let Some(rows) = pulled {
        return Ok(kept(rows)
            .into_iter()
            .find(|(_, held, _)| *held == symbol)
            .map(|(_, _, row)| row.clone()));
    }
    let provider = provider.wire();
    let text: Option<String> = db::read(&store.root, move |c| {
        c.query_row(
            "SELECT \"row\" FROM assets WHERE provider = ? AND symbol = ?",
            [provider, symbol.as_str()],
            |r| r.get(0),
        )
        .map(Some)
        .or_else(|e| match e {
            duckdb::Error::QueryReturnedNoRows => Ok(None),
            e => Err(e.to_string()),
        })
    })?;
    text.map(|text| serde_json::from_str(&text).map_err(|e| e.to_string()))
        .transpose()
}

/// `provider`'s rows that `search` finds, case-blind: the exact symbol, then
/// symbols it starts, then symbols or names it is inside, each in the vendor's
/// order; the first `limit`. Off `pulled`, the roster this read pulled
/// ([`ranked`]), else the held one.
///
/// # Errors
/// The store's words.
pub(super) fn found(
    store: &Store,
    provider: ProviderId,
    pulled: Option<&[Value]>,
    search: &str,
    limit: usize,
) -> Result<Vec<Value>, String> {
    let search = search.trim().to_ascii_uppercase();
    if let Some(rows) = pulled {
        return Ok(ranked(&kept(rows), &search, limit));
    }
    let (provider, limit) = (provider.wire(), i64::try_from(limit).unwrap_or(i64::MAX));
    // Ranked in SQL too: ranking in Rust read every row a one-letter search
    // narrows to, 6x slower on a 12k roster. `a_search_ranks_the_exact_symbol_first`
    // holds both paths alike.
    let texts: Vec<String> = db::read(&store.root, move |c| {
        let mut statement = c
            .prepare(
                "SELECT \"row\" FROM assets
                 WHERE provider = ?1
                   AND (contains(symbol, ?2) OR contains(upper(coalesce(name, '')), ?2))
                 ORDER BY CASE WHEN symbol = ?2 THEN 0
                               WHEN starts_with(symbol, ?2) THEN 1 ELSE 2 END, seq
                 LIMIT ?3",
            )
            .map_err(|e| e.to_string())?;
        let rows = statement
            .query_map(duckdb::params![provider, search, limit], |r| r.get(0))
            .map_err(|e| e.to_string())?;
        rows.collect::<Result<_, _>>().map_err(|e| e.to_string())
    })?;
    texts
        .iter()
        .map(|text| serde_json::from_str(text).map_err(|e| e.to_string()))
        .collect()
}

/// [`found`]'s ranking over [`kept`] rows, `search` upper-cased.
fn ranked(kept: &[(i64, String, &Value)], search: &str, limit: usize) -> Vec<Value> {
    let mut hits: Vec<(u8, &Value)> = kept
        .iter()
        .filter_map(|(_, symbol, row)| {
            let name = row["name"].as_str();
            let rank = if symbol == search {
                0
            } else if symbol.starts_with(search) {
                1
            } else if symbol.contains(search)
                || name.is_some_and(|name| name.to_uppercase().contains(search))
            {
                2
            } else {
                return None;
            };
            Some((rank, *row))
        })
        .collect();
    hits.sort_by_key(|(rank, _)| *rank);
    hits.into_iter()
        .take(limit)
        .map(|(_, row)| row.clone())
        .collect()
}

/// `provider`'s tradable rows as [`listed`], in the vendor's order, off
/// `pulled`, the roster this read pulled, else the held one: what a listing
/// narrows.
///
/// # Errors
/// The store's words.
pub(super) fn tradable(
    store: &Store,
    provider: ProviderId,
    pulled: Option<&[Value]>,
) -> Result<Vec<Value>, String> {
    if let Some(rows) = pulled {
        return Ok(kept(rows)
            .into_iter()
            .filter(|(_, _, row)| row["tradable"] == true)
            .map(|(_, symbol, row)| {
                listed(
                    Some(&symbol),
                    row["exchange"].as_str(),
                    row["name"].as_str(),
                )
            })
            .collect());
    }
    let provider = provider.wire();
    db::read(&store.root, move |c| {
        let mut statement = c
            .prepare(
                "SELECT symbol, exchange, name FROM assets
                 WHERE provider = ? AND tradable ORDER BY seq",
            )
            .map_err(|e| e.to_string())?;
        let rows = statement
            .query_map([provider], |r| {
                let (symbol, exchange, name): (Option<String>, Option<String>, Option<String>) =
                    (r.get(0)?, r.get(1)?, r.get(2)?);
                Ok(listed(
                    symbol.as_deref(),
                    exchange.as_deref(),
                    name.as_deref(),
                ))
            })
            .map_err(|e| e.to_string())?;
        rows.collect::<Result<_, _>>().map_err(|e| e.to_string())
    })
}

/// A tradable row as a listing reads it.
fn listed(symbol: Option<&str>, exchange: Option<&str>, name: Option<&str>) -> Value {
    json!({"symbol": symbol, "exchange": exchange, "name": name, "tradable": true})
}
