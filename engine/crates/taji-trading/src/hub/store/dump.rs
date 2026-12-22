//! A dataset dumped: its rows and coverage go, its `applied` rows are marked
//! dumped, its pulls and the spend stay, and the replay writes of the pulls the
//! dump covers only what they hold of other datasets, so a rebuild does not
//! bring it back and only a new ask buys it again. The dump is logged in
//! `pulls.db` first; an open that finds `applied` rows the dump covers not
//! marked finishes it.

use std::collections::HashMap;

use super::{FETCH_LOCKS, FETCHING, Store, catalog, db, layout};

/// Why a dump did not happen.
#[derive(Debug, PartialEq, Eq)]
pub enum Refused {
    /// The catalog holds no such dataset.
    Unknown,
    /// A fetch that writes the dataset is in flight, its own or, for a tail, its
    /// range's: dump it once that lands.
    Busy,
    Failed(String),
}

impl std::fmt::Display for Refused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Unknown => f.write_str("no such dataset"),
            Self::Busy => f.write_str("a fetch of it is in flight; dump it once that lands"),
            Self::Failed(why) => f.write_str(why),
        }
    }
}

/// `dataset`'s rows gone from every table that holds some.
fn rows(c: &duckdb::Connection, dataset: i64) -> Result<(), String> {
    let mut tables = c
        .prepare(
            "SELECT DISTINCT table_name FROM information_schema.columns \
             WHERE table_catalog = ? AND column_name = 'dataset'",
        )
        .map_err(|e| e.to_string())?;
    let tables: Vec<String> = tables
        .query_map([db::CATALOG], |r| r.get(0))
        .map_err(|e| e.to_string())?
        .collect::<Result<_, _>>()
        .map_err(|e| e.to_string())?;
    for table in tables {
        c.execute(
            &format!("DELETE FROM \"{table}\" WHERE dataset = ?"),
            [dataset],
        )
        .map_err(|e| e.to_string())?;
    }
    Ok(())
}

impl Store {
    /// Dumps the dataset `dataset`: its rows and coverage go, its pulls stay.
    ///
    /// # Errors
    /// [`Refused`].
    pub fn dump(&self, dataset: i64) -> Result<(), Refused> {
        let failed = Refused::Failed;
        let (known, range) = db::catalog(&self.root)
            .map_err(|e| failed(e.to_string()))?
            .read(|c| Ok((catalog::exists(c, dataset)?, catalog::range_of(c, dataset)?)))
            .map_err(failed)?;
        if !known {
            return Err(Refused::Unknown);
        }
        // A range's fetch writes its tail when it lands: dumped before, the tail
        // would be back live and gone from a rebuild.
        if self.claimed(dataset) || range.is_some_and(|range| self.claimed(range)) {
            return Err(Refused::Busy);
        }
        let through = db::pulls(&self.root)
            .map_err(|e| failed(e.to_string()))?
            .dump(dataset, range)
            .map_err(failed)?
            .ok_or(Refused::Busy)?;
        db::write_sync_touching(
            &self.root,
            db::Touches::Some(vec![dataset]),
            db::Applying::default(),
            move |c| rows(c, dataset),
            move |c, ()| catalog::forget(c, dataset, through),
        )
        .map_err(failed)?;
        super::forget_sims();
        Ok(())
    }

    /// `provider`'s source is seated at `version` of its plugin: where it was
    /// last seated at another, each dataset it holds of `products` is dumped, so
    /// the next read asks it again, but one with a pull that cost money. The
    /// first version seen dumps nothing.
    ///
    /// # Errors
    /// Why a dataset still stands, a fetch of it in flight included: `version`
    /// is not recorded, so the next seat dumps what is left.
    pub fn reread(&self, provider: &str, version: &str, products: &[&str]) -> Result<(), String> {
        let pulls = db::pulls(&self.root).map_err(|e| e.to_string())?;
        let was = pulls.seated(provider)?;
        if was.as_deref() == Some(version) {
            return Ok(());
        }
        if was.is_some() {
            let of = provider.to_owned();
            let held = db::catalog(&self.root)
                .map_err(|e| e.to_string())?
                .read(move |c| catalog::datasets_of(c, &of))?;
            let mut left = Ok(());
            for (dataset, product) in held {
                if products.contains(&product.as_str()) && !pulls.paid(dataset)? {
                    left = left.and(self.dump(dataset).map_err(|e| format!("{product}: {e}")));
                }
            }
            left?;
        }
        pulls.seat(provider, version)
    }

    /// Whether a claim on a series of `dataset`, or a product's fetch of it, is held.
    fn claimed(&self, dataset: i64) -> bool {
        let ours = |root: &std::path::Path, id: &str| {
            root == self.root && layout::dataset_id(id) == dataset
        };
        let claim = FETCHING
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .iter()
            .any(|((root, id), fetching)| ours(root, id) && fetching.busy());
        claim
            || FETCH_LOCKS
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .iter()
                .any(|((root, id), fetch)| ours(root, id) && fetch.try_lock().is_err())
    }
}

/// Every dump an earlier run began and did not finish, finished: a dataset with
/// `applied` rows its newest dump covers has its rows and catalog row deleted
/// again. Before the replay, so what it applies is only what no dump covers.
/// `dumped` is [`super::pulls::Pulls::dumped`].
pub(super) fn redo(
    c: &duckdb::Connection,
    catalog_db: &mut rusqlite::Connection,
    dumped: &HashMap<i64, i64>,
) -> Result<(), String> {
    for (&dataset, &through) in dumped {
        if !catalog::applied_through(catalog_db, dataset, through)? {
            continue;
        }
        log::info!("store: finishing the dump of dataset {dataset}");
        let tx = c.unchecked_transaction().map_err(|e| e.to_string())?;
        rows(&tx, dataset)?;
        tx.commit().map_err(|e| e.to_string())?;
        let tx = catalog_db.transaction().map_err(|e| e.to_string())?;
        catalog::forget(&tx, dataset, through)?;
        tx.commit().map_err(|e| e.to_string())?;
    }
    Ok(())
}
