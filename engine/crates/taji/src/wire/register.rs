//! `POST /verb/data/register`: the agent's own data, declared.
//!
//! Exploration is the agent's and is never constrained — it curls a vendor,
//! joins CSVs, runs whatever it likes. What it REGISTERS is different: the file
//! is copied into the store as `series:<name>@<N>`, and the same bytes under
//! the same declaration — the availability rule, the kind and the value
//! columns — as the newest version are that version, so a reader pins bytes under
//! a rule rather than a name; anything else is the next version.
//!
//! `available` is required for rows and has no default. Custom data is where
//! lookahead enters — a daily close stamped at midnight and read at 10:00 — and
//! the release rule is applied on every read.

use crate::wire::Code;
use std::path::{Path, PathBuf};

use rust_decimal::Decimal;
use sha2::{Digest, Sha256};

use super::Reply;
use super::answers;
use super::data::bad_ask;
use taji_trading::hub::store::{self, Available, Custom, Kind, Origin, Provenance, Table};

/// The largest file `register` reads. A desk's declared input is a table, not a
/// corpus: the store is where a bought range lives.
const MAX_BYTES: u64 = 64 * 1024 * 1024;

/// `POST /verb/data/register` against the user's desks.
#[must_use]
pub fn register(body: &[u8], cache: &Path, now: i64) -> Reply {
    register_with(
        body,
        cache,
        crate::desks_dir::desks_dir().as_deref(),
        &taji_persist::state_dir(),
        now,
    )
}

/// [`register`] with the desks dir and the state dir handed in.
pub fn register_with(
    body: &[u8],
    cache: &Path,
    desks: Option<&Path>,
    state: &Path,
    now: i64,
) -> Reply {
    let ask = match parse(body) {
        Ok(ask) => ask,
        Err(reply) => return reply,
    };
    let desk = match crate::desks_dir::path_of(desks, &ask.desk_id) {
        Ok(path) => path,
        Err(reason) => return Reply::refusal(Code::Desk, reason),
    };
    let path = match resolve(&desk, &ask.path) {
        Ok(path) => path,
        Err(reply) => return reply,
    };
    let path = match outside_state(&path, state, desks) {
        Ok(path) => path,
        Err(reply) => return reply,
    };
    let bytes = match read(&path) {
        Ok(bytes) => bytes,
        Err(reply) => return reply,
    };
    let sha256 = crate::tree::hex64(&Sha256::digest(&bytes));
    // A `file` is bytes: hashed, declarable, and never parsed or served; a row
    // kind is read now, since its value columns are part of its identity.
    let (table, values) = match ask.kind {
        Kind::File => (None, Vec::new()),
        Kind::Bars | Kind::Series => match table_of(
            &path,
            &bytes,
            ask.columns.as_deref(),
            ask.available.as_ref(),
        ) {
            Ok((table, values)) => (Some(table), values),
            Err(reply) => return reply,
        },
    };
    // The same bytes under the same declaration as the newest version ARE
    // that version: the answer is it rather than a second copy. A changed
    // file, rule, kind or column list is the next version under the name.
    // Held across find, write and commit: two registers of one name never
    // both pick the same next version.
    let lock = store::name_lock(cache, &ask.name);
    let _held = lock.blocking_lock();
    let newest = store::find_custom(cache, &ask.name, None);
    if let Some(held) = &newest
        && let Some(custom) = held.custom()
        && (
            &custom.sha256,
            custom.kind,
            &custom.available,
            &custom.columns,
        ) == (&sha256, ask.kind, &ask.available, &values)
    {
        return answered(held);
    }
    let prior = newest.and_then(|held| held.custom().cloned());
    let version = prior.as_ref().map_or(1, |custom| custom.version + 1);
    let mut provenance = Provenance {
        id: store::custom_id(&ask.name, version),
        origin: Origin::Custom(Custom {
            name: ask.name.clone(),
            version,
            sha256,
            kind: ask.kind,
            columns: Vec::new(),
            source: ask.source,
            url: ask.url,
            how: ask.how,
            available: ask.available.clone(),
            from_utc: None,
            to_utc: None,
            arrived: Vec::new(),
        }),
        fetched_at_utc: now,
        cost_usd: Decimal::ZERO,
        rows: 0,
        desk_id: ask.desk_id,
    };

    let Some(table) = table else {
        let name = path
            .file_name()
            .map_or_else(|| "file".to_string(), |name| name.to_string_lossy().into());
        return match store::write_bytes(cache, &provenance, &name, &bytes) {
            Ok(_) => answered(&provenance),
            Err(e) => Reply::refusal(Code::Io, e),
        };
    };
    if let Some(reply) = shaped(&table, ask.kind, ask.available.as_ref(), &ask.name) {
        return reply;
    }
    provenance.rows = table.rows.len();
    if let Origin::Custom(custom) = &mut provenance.origin {
        custom.columns = values;
        custom.from_utc = table.rows.first().map(|row| row.0);
        custom.to_utc = table.rows.last().map(|row| row.0);
        // Rows past the last one held arrived now: `products::known_at` reads a
        // late one from the minute it landed.
        if let Some(prior) = prior {
            custom.arrived = prior.arrived;
            if let (Some(after), Some(last)) = (prior.to_utc, custom.to_utc)
                && last > after
            {
                custom.arrived.push([after, now]);
            }
        }
    }
    match store::write_table(cache, &provenance, &table) {
        Ok(_) => answered(&provenance),
        Err(e) => Reply::refusal(Code::Io, e),
    }
}

/// What the register answers, the same for a fresh write and for bytes already
/// held: the id a reader pins, and the span it covers.
#[derive(serde::Serialize, schemars::JsonSchema)]
pub struct Registered {
    /// The id a reader pins.
    pub dataset_id: String,
    /// The content's hash.
    pub sha256: Option<String>,
    /// Rows held.
    pub rows: usize,
    /// The first row's time, UTC seconds.
    pub from_utc: Option<i64>,
    /// The last row's time, UTC seconds.
    pub to_utc: Option<i64>,
    /// The name's version; a changed content takes the next.
    pub version: Option<u32>,
}

fn answered(held: &Provenance) -> Reply {
    let custom = held.custom();
    Reply::of(
        200,
        &Registered {
            dataset_id: held.id.clone(),
            sha256: custom.map(|custom| custom.sha256.clone()),
            rows: held.rows,
            from_utc: custom.and_then(|custom| custom.from_utc),
            to_utc: custom.and_then(|custom| custom.to_utc),
            version: custom.map(|custom| custom.version),
        },
    )
}

/// A table or a file the agent declares as its own data.
#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Registration {
    /// The Desk the registration is made against: a relative `path` is read from its directory.
    pub desk_id: String,
    /// The dataset's name, 1 to 64 of `[a-z0-9_-]`; the `series:<name>` item.
    pub name: String,
    /// What the dataset is: `bars` (the five bar columns), `series` (any numbers) or a `file`, hashed and never served.
    pub kind: Kind,
    /// The file: absolute, or relative to the desk (one that climbs out is refused).
    pub path: String,
    /// Where the data came from, a word: recorded, never executed.
    pub source: String,
    /// Where it was fetched from, a word: recorded, never executed.
    #[serde(default)]
    pub url: Option<String>,
    /// How it was made, a word: recorded, never executed.
    #[serde(default)]
    pub how: Option<String>,
    /// When a row becomes knowable; required for `bars` and `series`, with no default.
    #[serde(default)]
    pub available: Option<Available>,
    /// The value columns to keep, else every column but the timestamp and the availability one.
    #[serde(default)]
    pub columns: Option<Vec<String>>,
}

fn parse(body: &[u8]) -> Result<Registration, Reply> {
    let mut ask: Registration = answers::ask(body)?;
    for (key, word) in [
        ("desk_id", &ask.desk_id),
        ("name", &ask.name),
        ("path", &ask.path),
        ("source", &ask.source),
    ] {
        if word.is_empty() {
            return Err(bad_ask(format!("data/register needs a {key}")));
        }
    }
    if !crate::desks_dir::valid_name(&ask.name) {
        return Err(bad_ask(format!(
            "{:?}: a dataset name is 1 to 64 of [a-z0-9_-]",
            ask.name
        )));
    }
    // The one field with no default: an undeclared availability rule is how
    // lookahead gets into a backtest, so it is a refusal rather than a guess.
    match (&ask.available, ask.kind) {
        (None, Kind::File) => {}
        (None, _) => {
            return Err(bad_ask(
                "available is required: {\"column\": \"<name>\"} or {\"local_time\": \"HH:MM\", \"zone\": \"<IANA zone>\"}",
            ));
        }
        (Some(rule), _) => rule
            .check()
            .map_err(|e| bad_ask(format!("available: {e}")))?,
    }
    ask.url.take_if(|url| url.is_empty());
    ask.how.take_if(|how| how.is_empty());
    Ok(ask)
}

/// Where the file is: absolute as given, else relative to the desk — which is
/// what makes the write route the door when the agent's filesystem is not Taji's.
/// A relative path that climbs out of the desk is refused.
fn resolve(desk: &Path, path: &str) -> Result<PathBuf, Reply> {
    let asked = PathBuf::from(path);
    if asked.is_absolute() {
        return Ok(asked);
    }
    let escapes = asked
        .components()
        .any(|part| !matches!(part, std::path::Component::Normal(_)) || part.as_os_str() == "..");
    if escapes {
        return Err(bad_ask(format!(
            "{path}: a relative path stays inside the desk"
        )));
    }
    Ok(desk.join(asked))
}

/// The state dir holds this run's tokens and the vault, so
/// a path that resolves into it, through a symlink or not, is refused before a
/// byte is read. The Desks' own directory, `<state dir>/desks` by default, is
/// the user's data and stays readable. Answers the resolved path it checked,
/// which is the one the caller reads.
fn outside_state(path: &Path, state: &Path, desks: Option<&Path>) -> Result<PathBuf, Reply> {
    let resolved =
        dunce::canonicalize(path).map_err(|e| bad_ask(format!("{}: {e}", path.display())))?;
    let within = |dir: &Path| dunce::canonicalize(dir).is_ok_and(|dir| resolved.starts_with(dir));
    if within(state) && !desks.is_some_and(within) {
        return Err(Reply::refusal(
            Code::StateDir,
            format_args!(
                "{} is inside Taji's state dir, which holds its tokens and vault: register a copy kept elsewhere",
                path.display()
            ),
        ));
    }
    Ok(resolved)
}

fn read(path: &Path) -> Result<Vec<u8>, Reply> {
    let failed = |e| bad_ask(format!("{}: {e}", path.display()));
    let meta = std::fs::metadata(path).map_err(failed)?;
    if !meta.is_file() {
        return Err(bad_ask(format!("{} is not a file", path.display())));
    }
    let size = meta.len();
    if size > MAX_BYTES {
        return Err(bad_ask(format!(
            "{} is {size} bytes; {MAX_BYTES} at most",
            path.display()
        )));
    }
    std::fs::read(path).map_err(failed)
}

/// The rows, off a CSV or a parquet: the FIRST column is the timestamp and the
/// rest are f64. `columns`, when it was given, is which of them to keep.
///
/// Answers the table and its VALUE columns, which are not the same list: the
/// availability column rides the table (a read needs it) and is no value.
fn table_of(
    path: &Path,
    bytes: &[u8],
    columns: Option<&[String]>,
    available: Option<&Available>,
) -> Result<(Table, Vec<String>), Reply> {
    let extension = path
        .extension()
        .map(|word| word.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    let mut table = match extension.as_str() {
        "csv" => csv(bytes)?,
        "parquet" => parquet(path)?,
        other => {
            return Err(bad_ask(format!(
                "{other:?}: a registration takes a .csv or a .parquet"
            )));
        }
    };
    // The availability column is not a value: it says when the row is
    // knowable, so it stays on the table and out of `columns`.
    let keep: Vec<String> = match columns {
        Some(named) => named.to_vec(),
        None => table
            .columns
            .iter()
            .filter(
                |name| !matches!(available, Some(Available::Column { column }) if column == *name),
            )
            .cloned()
            .collect(),
    };
    for name in &keep {
        if table.column(name).is_none() {
            return Err(bad_ask(format!(
                "no column {name:?}; the file carries {}",
                table.columns.join(", ")
            )));
        }
    }
    if let Some(Available::Column { column: at }) = available
        && table.column(at).is_none()
    {
        return Err(bad_ask(format!(
            "no column {at:?} to read availability off; the file carries {}",
            table.columns.join(", ")
        )));
    }
    // Every column the availability rule or a value needs, in the input's
    // order, and nothing else.
    let mut wanted: Vec<usize> = Vec::new();
    for (i, name) in table.columns.iter().enumerate() {
        let needed = keep.iter().any(|name_kept| name_kept == name)
            || matches!(available, Some(Available::Column { column }) if column == name);
        if needed {
            wanted.push(i);
        }
    }
    table = Table {
        columns: wanted.iter().map(|i| table.columns[*i].clone()).collect(),
        rows: table
            .rows
            .iter()
            .map(|(ts, values)| (*ts, wanted.iter().map(|i| values[*i]).collect()))
            .collect(),
    };
    table.rows.sort_by_key(|row| row.0);
    Ok((table, keep))
}

/// What a registered table must be to be served: rows, a timestamp each, and
/// the five bar columns where the kind says bars. `None` is a table that will
/// do.
fn shaped(table: &Table, kind: Kind, available: Option<&Available>, name: &str) -> Option<Reply> {
    if table.rows.is_empty() {
        return Some(bad_ask(format!("{name} has no rows")));
    }
    if kind == Kind::Bars {
        let missing: Vec<&str> = ["open", "high", "low", "close", "volume"]
            .into_iter()
            .filter(|column| table.column(column).is_none())
            .collect();
        if !missing.is_empty() {
            return Some(bad_ask(format!(
                "a bars dataset needs {}",
                missing.join(", ")
            )));
        }
    }
    // A rule that reads a column nothing can be read off is a rule that
    // withholds every row: the refusal is here, not at the first ask.
    if let (Some(rule @ Available::Column { column: at }), Some(row)) =
        (available, table.rows.first())
        && store::release_at(rule, &table.columns, row).is_none()
    {
        return Some(bad_ask(format!(
            "column {at:?} carries no instant on the first row"
        )));
    }
    None
}

/// A plain comma-separated file: a header row of names, then one row per line.
/// The first column is the timestamp — RFC 3339 or UTC seconds, and anything
/// else is the refusal naming the row.
fn csv(bytes: &[u8]) -> Result<Table, Reply> {
    let text =
        std::str::from_utf8(bytes).map_err(|e| bad_ask(format!("the csv is not UTF-8: {e}")))?;
    let mut lines = text
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'));
    let header: Vec<String> = lines
        .next()
        .ok_or_else(|| bad_ask("the csv is empty"))?
        .split(',')
        .map(|name| name.trim().trim_matches('"').to_string())
        .collect();
    if header.len() < 2 {
        return Err(bad_ask(
            "the csv needs a timestamp column and at least one value column",
        ));
    }
    let mut rows = Vec::new();
    for (line_no, line) in lines.enumerate() {
        let cells: Vec<&str> = line.split(',').map(|cell| cell.trim()).collect();
        // The row's own words, in a message that says which line to fix: an
        // agent re-writes the file, so the line number is the whole repair.
        let bad = |what: &str| bad_ask(format!("line {}: {what} ({line})", line_no + 2));
        if cells.len() != header.len() {
            return Err(bad(&format!(
                "{} cells for {} columns",
                cells.len(),
                header.len()
            )));
        }
        let ts = instant(cells[0]).ok_or_else(|| {
            bad(&format!(
                "{:?} is not a timestamp: RFC 3339 or UTC seconds",
                cells[0]
            ))
        })?;
        let mut values = Vec::with_capacity(cells.len() - 1);
        for cell in &cells[1..] {
            values.push(
                cell.trim_matches('"')
                    .parse::<f64>()
                    .map_err(|_| bad(&format!("{cell:?} is not a number")))?,
            );
        }
        rows.push((ts, values));
    }
    Ok(Table {
        columns: header[1..].to_vec(),
        rows,
    })
}

/// RFC 3339, or UTC seconds. Two spellings and no third: a bare `2026-09-16`
/// has no instant until somebody picks a zone, and picking one silently is how
/// a series arrives a day early.
fn instant(cell: &str) -> Option<i64> {
    let cell = cell.trim_matches('"');
    if let Ok(seconds) = cell.parse::<i64>() {
        return Some(seconds);
    }
    cell.parse::<jiff::Timestamp>()
        .ok()
        .map(jiff::Timestamp::as_second)
}

/// A parquet's first column as the timestamp, the rest as f64 — the same shape
/// the csv reader answers.
fn parquet(path: &Path) -> Result<Table, Reply> {
    use polars::prelude::*;

    let frame = PlRefPath::try_from_path(path)
        .and_then(|p| LazyFrame::scan_parquet(p, ScanArgsParquet::default()))
        .and_then(polars::prelude::LazyFrame::collect)
        .map_err(|e| bad_ask(format!("{}: {e}", path.display())))?;
    let names: Vec<String> = frame
        .get_column_names()
        .iter()
        .map(|name| name.to_string())
        .collect();
    let [stamp, values @ ..] = names.as_slice() else {
        return Err(bad_ask(
            "the parquet needs a timestamp column and at least one value column",
        ));
    };
    let bad = |e: PolarsError| bad_ask(format!("{}: {e}", path.display()));
    let column = |name: &str, dtype: &DataType| {
        frame
            .column(name)
            .and_then(|column| column.cast(dtype))
            .map_err(bad)
    };
    // A parquet timestamp is either an instant (microseconds) or
    // already UTC seconds; casting the instant to `i64` gives
    // its own unit, so the unit is read off the dtype rather than guessed.
    let micros = matches!(
        frame.column(stamp).map(|column| column.dtype().clone()),
        Ok(DataType::Datetime(..))
    );
    let stamps = column(stamp, &DataType::Int64)?;
    let stamps: Vec<i64> = stamps
        .i64()
        .map_err(bad)?
        .into_no_null_iter()
        .map(|raw| {
            if micros {
                raw.div_euclid(1_000_000)
            } else {
                raw
            }
        })
        .collect();
    let mut held: Vec<Vec<f64>> = Vec::new();
    for name in values {
        let cast = column(name, &DataType::Float64)?;
        held.push(cast.f64().map_err(bad)?.into_no_null_iter().collect());
    }
    Ok(Table {
        columns: values.to_vec(),
        rows: stamps
            .iter()
            .enumerate()
            .map(|(i, ts)| (*ts, held.iter().map(|column| column[i]).collect()))
            .collect(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Block;
    use serde_json::Value;
    use serde_json::json;
    use taji_pane_layout::{Desk, PaneLayout};

    const NOW: i64 = 1_800_000_000;
    /// 2024-01-02 00:00 UTC.
    const JAN_2: i64 = 1_704_153_600;

    struct Registered {
        cache: tempfile::TempDir,
        /// The state dir, the Desks under it at `desks/` as by default.
        state: tempfile::TempDir,
        desks: PathBuf,
        desk: PathBuf,
        desk_id: String,
    }

    impl Registered {
        fn new() -> Self {
            let mut desk = Desk::new(PaneLayout::create());
            desk.name = Some("vol research".into());
            let state = tempfile::tempdir().expect("a temp state dir");
            let desks = state.path().join("desks");
            std::fs::create_dir(&desks).expect("the desks dir");
            let path = crate::desks_dir::create(&desks, &desk).expect("the desk");
            Self {
                cache: tempfile::tempdir().expect("a temp cache"),
                state,
                desks,
                desk: path,
                desk_id: desk.id.to_string(),
            }
        }

        /// A file inside the desk, as the write route would have left it.
        fn wrote(&self, name: &str, body: &str) {
            std::fs::write(self.desk.join(name), body).expect("the input file");
        }

        fn post(&self, body: &Value) -> (u16, Value) {
            let reply = register_with(
                body.to_string().as_bytes(),
                self.cache.path(),
                Some(&self.desks),
                self.state.path(),
                NOW,
            );
            crate::wire::answers::held("POST", "/verb/data/register", &body.to_string(), &reply);
            (
                reply.status,
                serde_json::from_slice(&reply.body).expect("JSON"),
            )
        }

        fn body(&self, extra: Value) -> Value {
            let mut body = json!({
                "desk_id": self.desk_id,
                "name": "vix1d",
                "kind": "series",
                "path": "vix1d.csv",
                "source": "CBOE daily file",
                "available": {"local_time": "20:00", "zone": "America/New_York"},
            });
            for (key, value) in extra.as_object().expect("an object") {
                body[key] = value.clone();
            }
            body
        }
    }

    /// Done 1: a CSV series from a desk path lands as a dataset with its
    /// origin, the same bytes answer the same id, and changed bytes are
    /// version 2.
    #[test]
    fn a_registered_csv_lists_with_its_origin_and_a_changed_file_is_version_two() {
        let at = Registered::new();
        at.wrote(
            "vix1d.csv",
            "ts,value\n2024-01-02T00:00:00Z,13.2\n1704240000,14.1\n",
        );
        let (status, first) = at.post(&at.body(json!({})));
        assert_eq!(status, 200, "{first}");
        assert_eq!(first["rows"], 2, "{first}");
        assert_eq!(first["version"], 1, "{first}");
        assert_eq!(first["dataset_id"], "series:vix1d@1", "{first}");
        assert!(store::read_table(at.cache.path(), "series:vix1d@1").is_ok());
        assert_eq!(first["from_utc"], JAN_2, "{first}");
        assert_eq!(first["to_utc"], JAN_2 + 86_400, "{first}");

        let (status, again) = at.post(&at.body(json!({})));
        assert_eq!(
            (status, &again),
            (200, &first),
            "the same bytes, the same id"
        );

        at.wrote("vix1d.csv", "ts,value\n2024-01-02T00:00:00Z,13.3\n");
        let (status, changed) = at.post(&at.body(json!({})));
        assert_eq!(status, 200, "{changed}");
        assert_eq!(changed["version"], 2, "{changed}");
        assert_eq!(changed["dataset_id"], "series:vix1d@2", "{changed}");

        let listed =
            super::super::data::datasets_read(&store::Store::new(at.cache.path().to_path_buf()));
        let listed: Value = serde_json::from_slice(&listed.body).expect("JSON");
        let rows = listed["datasets"].as_array().expect("rows");
        assert_eq!(rows.len(), 2, "both versions stay: a run pins one");
        let newest = rows
            .iter()
            .find(|row| row["version"] == 2)
            .expect("version 2 is listed");
        assert_eq!(newest["origin"], "custom", "{newest}");
        assert_eq!(newest["symbol"], "series:vix1d", "{newest}");
        assert_eq!(newest["source"], "CBOE daily file", "{newest}");
        assert_eq!(
            newest["available"],
            json!({"local_time": "20:00", "zone": "America/New_York"}),
            "{newest}"
        );
        assert_eq!(newest["columns"], json!(["value"]), "{newest}");
        assert_eq!(newest["cost_usd"], "0", "{newest}");
        assert_eq!(newest["desk_id"], at.desk_id, "{newest}");
    }

    /// A registration is recognised by the bytes AND the declaration: one
    /// file knowable at 20:00 New York is version 1, the same bytes at 16:30
    /// another id and version 2, the same again the version-2 id, both listed
    /// with their own rules; the same bytes under other value columns are the
    /// next version too. The file's sha256 is the bytes' own on every row.
    #[test]
    fn the_same_bytes_under_a_changed_rule_are_a_new_version() {
        let at = Registered::new();
        at.wrote(
            "vix1d.csv",
            "ts,value\n2024-01-02T00:00:00Z,13.2\n1704240000,14.1\n",
        );
        let (status, at_eight) = at.post(&at.body(json!({})));
        assert_eq!(status, 200, "{at_eight}");
        assert_eq!(at_eight["version"], 1, "{at_eight}");

        let half_four = json!({"available": {"local_time": "16:30", "zone": "America/New_York"}});
        let (status, at_half_four) = at.post(&at.body(half_four.clone()));
        assert_eq!(status, 200, "{at_half_four}");
        assert_ne!(
            at_half_four["dataset_id"], at_eight["dataset_id"],
            "the same bytes under a changed rule are a new id: {at_half_four}"
        );
        assert_eq!(at_half_four["version"], 2, "{at_half_four}");
        assert_eq!(
            at_half_four["sha256"], at_eight["sha256"],
            "the file's own hash: {at_half_four}"
        );

        let (status, again) = at.post(&at.body(half_four));
        assert_eq!(
            (status, &again),
            (200, &at_half_four),
            "the same bytes under the same rule: the held id and its version"
        );

        let listed =
            super::super::data::datasets_read(&store::Store::new(at.cache.path().to_path_buf()));
        let listed: Value = serde_json::from_slice(&listed.body).expect("JSON");
        let rows = listed["datasets"].as_array().expect("rows");
        assert_eq!(rows.len(), 2, "{listed}");
        let by_version = |v: u32| {
            rows.iter()
                .find(|row| row["version"] == v)
                .unwrap_or_else(|| panic!("version {v} is listed: {listed}"))
        };
        assert_eq!(
            by_version(1)["available"],
            json!({"local_time": "20:00", "zone": "America/New_York"})
        );
        assert_eq!(by_version(1)["dataset_id"], at_eight["dataset_id"]);
        assert_eq!(
            by_version(2)["available"],
            json!({"local_time": "16:30", "zone": "America/New_York"})
        );
        assert_eq!(by_version(2)["dataset_id"], at_half_four["dataset_id"]);

        at.wrote(
            "vix1d.csv",
            "ts,value,other\n2024-01-02T00:00:00Z,13.2,1.0\n1704240000,14.1,2.0\n",
        );
        let (status, value) = at.post(&at.body(json!({"columns": ["value"]})));
        assert_eq!((status, &value["version"]), (200, &json!(3)), "{value}");
        let (status, other) = at.post(&at.body(json!({"columns": ["other"]})));
        assert_eq!((status, &other["version"]), (200, &json!(4)), "{other}");
        assert_ne!(
            other["dataset_id"], value["dataset_id"],
            "the same bytes under other value columns are a new id"
        );
    }

    /// A file in the state dir, by its absolute path or through a symlink in the
    /// desk, is refused 403 `state_dir` and nothing reaches the store; the
    /// desk's own file under the same state dir registers.
    #[test]
    fn a_path_inside_the_state_dir_is_refused_before_it_is_read() {
        let at = Registered::new();
        let planted = at.state.path().join("planted");
        std::fs::write(&planted, "a word the store must never hold\n").expect("the planted file");
        #[cfg(unix)]
        std::os::unix::fs::symlink(&planted, at.desk.join("linked.csv")).expect("the link");
        let filed = |path: &str| {
            at.post(&at.body(json!({
                "name": "planted",
                "kind": "file",
                "path": path,
                "available": Value::Null,
            })))
        };
        let mut asked = vec![planted.display().to_string()];
        if cfg!(unix) {
            asked.push("linked.csv".into());
        }
        for path in asked {
            let (status, refused) = filed(&path);
            assert_eq!(
                (status, &refused["error"]),
                (403, &json!("state_dir")),
                "{path}: {refused}"
            );
        }
        assert!(store::find_custom(at.cache.path(), "planted", None).is_none());

        at.wrote("notes.csv", "anything at all\n");
        let (status, own) = filed("notes.csv");
        assert_eq!(status, 200, "{own}");
    }

    /// Done 2: no `available` is a 400 for rows, and a `file` needs none.
    #[test]
    fn rows_need_an_availability_rule_and_a_file_does_not() {
        let at = Registered::new();
        at.wrote("vix1d.csv", "ts,value\n1704153600,13.2\n");
        let mut body = at.body(json!({}));
        body["available"] = Value::Null;
        let (status, refused) = at.post(&body);
        assert_eq!(status, 400, "{refused}");
        assert_eq!(refused["error"], "bad_ask", "{refused}");
        for rule in [
            json!("at_ts"),
            json!({"lag_seconds": 60}),
            json!({"local_time": "8pm", "zone": "America/New_York"}),
            json!({"local_time": "20:00", "zone": "Eastern"}),
        ] {
            let (status, refused) = at.post(&at.body(json!({"available": rule})));
            assert_eq!(
                (status, &refused["error"]),
                (400, &json!("bad_ask")),
                "{rule}: {refused}"
            );
        }

        at.wrote("notes.csv", "anything at all\n");
        let (status, filed) = at.post(&at.body(json!({
            "name": "cboe_notes",
            "kind": "file",
            "path": "notes.csv",
            "available": Value::Null,
        })));
        assert_eq!(status, 200, "{filed}");
        assert_eq!(filed["rows"], 0, "{filed}");
        assert_eq!(filed["from_utc"], Value::Null, "{filed}");
    }

    /// A rule that reads the row's OWN instant off a column: that column is not
    /// a value, so the series still has one and `get/series` serves it — holding
    /// back the row whose instant has not come.
    #[test]
    fn an_availability_column_is_no_value_and_holds_its_row_back() {
        let at = Registered::new();
        at.wrote(
            "vix1d.csv",
            &format!(
                "ts,value,knowable\n{JAN_2},13.2,{JAN_2}\n{},14.1,{}\n",
                JAN_2 + 86_400,
                JAN_2 + 3 * 86_400
            ),
        );
        let (status, registered) = at.post(&at.body(json!({
            "available": {"column": "knowable"},
        })));
        assert_eq!(status, 200, "{registered}");
        assert_eq!(registered["rows"], 2, "{registered}");

        let g = taji_brokerage::Get {
            product: taji_brokerage::DataProduct::Series,
            provider: None,
            class: None,
            symbols: vec!["series:vix1d".parse().unwrap()],
            timeframe: None,
            adjustment: None,
            session: None,
            words: Default::default(),
            limit: None,
            from: Some(JAN_2 - 86_400),
            to: JAN_2 + 2 * 86_400,
            at: None,
        };
        let served = taji_trading::hub::answer(
            &taji_trading::hub::Local,
            &store::Store::new(at.cache.path().to_path_buf()),
            &g,
            &taji_brokerage::Policy::default(),
            JAN_2 + 2 * 86_400,
        )
        .block()
        .expect("a read")
        .expect("no miss");
        let served = json!(served);
        assert_eq!(
            served["parts"][0]["count"], 1,
            "the second row is knowable later: {served}"
        );
        assert_eq!(
            served["parts"][0]["rows"]["values"],
            json!([[13.2]]),
            "{served}"
        );
    }

    /// A row appended past the last one held arrived when it was posted: it is
    /// stored at the first minute whose bar closed after that, not at its rule's
    /// nominal instant, so a backtest reads it where a live step could have.
    /// Rows held before keep their nominal instant.
    #[test]
    fn a_row_appended_late_is_knowable_from_the_minute_it_arrived() {
        let at = Registered::new();
        let rule: store::Available =
            serde_json::from_value(json!({"local_time": "20:00", "zone": "America/New_York"}))
                .expect("the rule");
        let columns = vec!["value".to_string()];
        let third = (JAN_2 + 2 * 86_400, vec![15.0]);
        let nominal = store::release_at(&rule, &columns, &third).expect("knowable");
        let late = nominal + 90 * 60 + 30;
        at.wrote(
            "vix1d.csv",
            &format!("ts,value\n{JAN_2},13.2\n{},14.1\n", JAN_2 + 86_400),
        );
        let post = |now: i64| {
            let reply = register_with(
                at.body(json!({})).to_string().as_bytes(),
                at.cache.path(),
                Some(&at.desks),
                at.state.path(),
                now,
            );
            assert_eq!(reply.status, 200);
        };
        post(NOW);
        at.wrote(
            "vix1d.csv",
            &format!(
                "ts,value\n{JAN_2},13.2\n{},14.1\n{},15\n",
                JAN_2 + 86_400,
                third.0
            ),
        );
        post(late);
        let custom = store::find_custom(at.cache.path(), "vix1d", None)
            .and_then(|held| held.custom().cloned())
            .expect("version 2");
        assert_eq!(custom.version, 2);
        assert_eq!(custom.arrived, [[JAN_2 + 86_400, late]]);
        assert_eq!(
            taji_trading::hub::products::known_at(
                None,
                Some((&rule, &custom.arrived)),
                &columns,
                &third
            ),
            Some(late + 30 - 60),
            "the open of the minute bar that closed after it arrived"
        );
        let first = (JAN_2, vec![13.2]);
        assert_eq!(
            taji_trading::hub::products::known_at(
                None,
                Some((&rule, &custom.arrived)),
                &columns,
                &first
            ),
            store::release_at(&rule, &columns, &first),
        );
    }

    /// A device or a pipe says 0 bytes and may never end.
    #[cfg(unix)]
    #[test]
    fn a_device_is_not_a_file_to_register() {
        assert!(read(Path::new("/dev/null")).is_err());
    }

    /// The refusals an agent acts on: a timestamp in no accepted spelling names
    /// its line, a relative path never leaves the desk, an availability column
    /// that is not there is refused at registration, and a member the type does
    /// not name before the file is read. The last row's file, asked for with
    /// nothing amiss, registers.
    #[test]
    fn a_registration_refuses_in_words_that_say_what_to_fix() {
        let at = Registered::new();
        let undated = "ts,value\n2024-01-02,13.2\n";
        let dated = "ts,value\n1704153600,13.2\n";
        for (case, file, extra, want, says) in [
            (
                "a timestamp in no accepted spelling",
                undated,
                json!({}),
                (400, "bad_ask"),
                Some("line 2"),
            ),
            (
                "a path out of the desk",
                undated,
                json!({"path": "../vix1d.csv"}),
                (400, "bad_ask"),
                Some("stays inside the desk"),
            ),
            (
                "an availability column that is not there",
                dated,
                json!({"available": {"column": "knowable"}}),
                (400, "bad_ask"),
                None,
            ),
            (
                "a name no dataset takes",
                dated,
                json!({"name": "VIX 1D"}),
                (400, "bad_ask"),
                None,
            ),
            (
                "an unknown desk",
                dated,
                json!({"desk_id": uuid::Uuid::nil()}),
                (404, "desk"),
                None,
            ),
            (
                "an unknown member",
                "ts,value\n1704240000,14.1\n",
                json!({"extra": 1}),
                (400, "bad_ask"),
                None,
            ),
        ] {
            at.wrote("vix1d.csv", file);
            let (status, refused) = at.post(&at.body(extra));
            assert_eq!(
                (status, refused["error"].as_str()),
                (want.0, Some(want.1)),
                "{case}: {refused}"
            );
            if let Some(says) = says {
                assert!(
                    refused["reason"]
                        .as_str()
                        .is_some_and(|reason| reason.contains(says)),
                    "{case}: {refused}"
                );
            }
        }
        let (status, held) = at.post(&at.body(json!({})));
        assert_eq!(status, 200, "{held}");
    }
}
