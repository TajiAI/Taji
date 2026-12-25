//! What a desk layout read says of a Desk's stored studies and tables: each
//! one's title and spec, and what a badge reads of a study. Held in memory a
//! directory at a time by [`super::runs::Runs`], which reads a directory once
//! and each file again as it writes it, so the read touches no disk.

use std::collections::BTreeMap;
use std::path::Path;

use serde::Deserialize;
use serde_json::Value;

use super::runs::{self, StoredSpec, StudyRun};
use super::{Horizon, Spec};
use crate::desks_dir::{STUDIES, TABLES};
use crate::table::Table;
use crate::wire::answers::Refusal;

/// One Desk's stored studies and tables, by id.
#[derive(Debug, Default, Clone)]
pub struct Shelf {
    studies: BTreeMap<String, Study>,
    tables: BTreeMap<String, Tabled>,
}

/// A stored study.
#[derive(Debug, Clone)]
pub struct Study {
    /// The question it was run from, else its card's title, else, where its
    /// spec no longer reads, its symbols said so; `None` with no card.
    pub title: Option<String>,
    /// Its spec, or the refusal of one that no longer reads.
    pub spec: Result<Spec, Refusal>,
    /// When it last ran and the run, its card cut to what a badge reads;
    /// `None` for a file that is no study.
    run: Option<(i64, StudyRun)>,
}

/// A stored table, or one its first run is reading.
#[derive(Debug, Clone)]
pub struct Tabled {
    pub title: Option<String>,
    /// Without its rows and gaps; `None` for one that no longer reads.
    pub table: Option<Table>,
}

impl Shelf {
    /// What is stored under `dir`, read off disk.
    #[must_use]
    pub fn load(dir: &Path) -> Self {
        let mut shelf = Self::default();
        for id in ids(dir, STUDIES) {
            shelf.put_study(&id, study(dir, &id));
        }
        for id in ids(dir, TABLES) {
            if let Some(body) = body(dir, TABLES, &id) {
                let title = body["title"].as_str().map(str::to_owned);
                let table = serde_json::from_value(body).ok().map(lean);
                shelf.tables.insert(id, Tabled { title, table });
            }
        }
        shelf
    }

    /// The study `id`, `None` for one not stored.
    #[must_use]
    pub fn study(&self, id: &str) -> Option<&Study> {
        self.studies.get(id)
    }

    /// The table `id`, `None` for one neither stored nor running.
    #[must_use]
    pub fn table(&self, id: &str) -> Option<&Tabled> {
        self.tables.get(id)
    }

    /// Each study's run and when, as [`crate::badge::badge`] takes them.
    pub fn runs(&self) -> impl Iterator<Item = &(i64, StudyRun)> {
        self.studies.values().filter_map(|study| study.run.as_ref())
    }

    /// The study `id` as [`study`] just read it, off the shelf where it is gone.
    pub(super) fn put_study(&mut self, id: &str, read: Option<Study>) {
        match read {
            Some(study) => self.studies.insert(id.to_owned(), study),
            None => self.studies.remove(id),
        };
    }

    /// `table` as just stored, or as its first run starts.
    pub(super) fn put_table(&mut self, table: &Table) {
        let tabled = Tabled {
            title: Some(table.title.clone()),
            table: Some(lean(table.clone())),
        };
        self.tables.insert(table.id.clone(), tabled);
    }
}

/// The study `id` stored under `dir`, read off disk.
pub(super) fn study(dir: &Path, id: &str) -> Option<Study> {
    let body = body(dir, STUDIES, id)?;
    let spec = (body.get("spec").cloned()).map_or_else(StoredSpec::default, StoredSpec::of);
    Some(Study {
        title: title(&body),
        spec: spec.0,
        run: (runs::ran(body))
            .map_err(|e| log::warn!("runs: no badge reads study {id} ({e})"))
            .ok()
            .map(|(at, mut run)| {
                if let Some(card) = &mut run.card {
                    card.near = None;
                    card.by_symbol.clear();
                    card.rows.truncate(1);
                    for row in &mut card.rows {
                        row.paths = None;
                    }
                }
                (at, run)
            }),
    })
}

/// A stored study's title ([`Study::title`]).
fn title(body: &Value) -> Option<String> {
    #[derive(Deserialize)]
    struct Titled {
        #[serde(default)]
        question: Option<String>,
        #[serde(default)]
        spec: StoredSpec,
        card: Option<Card>,
    }
    #[derive(Deserialize)]
    struct Card {
        symbols: Vec<String>,
        bar: String,
        rows: Vec<Row>,
    }
    #[derive(Deserialize)]
    struct Row {
        horizon: Horizon,
    }
    let Titled {
        question,
        spec,
        card,
    } = Titled::deserialize(body).ok()?;
    if question.is_some() {
        return question;
    }
    let Ok(spec) = spec.0 else {
        let symbols = card.map(|card| card.symbols).unwrap_or_default();
        return Some(super::card::unread_title(&symbols));
    };
    let card = card?;
    let horizons: Vec<_> = card.rows.iter().map(|row| row.horizon).collect();
    Some(super::card::title(
        &spec,
        &card.symbols,
        &card.bar,
        &horizons,
    ))
}

fn lean(mut table: Table) -> Table {
    table.rows = Vec::new();
    table.gaps = Vec::new();
    table
}

/// The id of each file under `dir`'s `sub`.
fn ids(dir: &Path, sub: &str) -> Vec<String> {
    let stored = std::fs::read_dir(dir.join(sub)).ok();
    (stored.into_iter().flatten().filter_map(Result::ok))
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "json"))
        .filter_map(|path| Some(path.file_stem()?.to_str()?.to_owned()))
        .collect()
}

/// The file `id` under `dir`'s `sub`; one that does not read is logged.
fn body(dir: &Path, sub: &str, id: &str) -> Option<Value> {
    let path = dir.join(sub).join(format!("{id}.json"));
    path.is_file().then(|| runs::stored_file(&path)).flatten()
}
