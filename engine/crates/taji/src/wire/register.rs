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
use std::sync::Arc;

use arrow::array::{Array, ArrayRef, ArrowPrimitiveType, AsArray, Float64Array, PrimitiveArray};
use arrow::datatypes::{DataType, Float64Type, Int64Type, TimeUnit};
use rust_decimal::Decimal;
use sha2::{Digest, Sha256};

use super::Reply;
use super::answers;
use super::data::bad_ask;
use taji_trading::hub::listings;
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
    let span = table.as_ref().and_then(|table| {
        let (first, last) = (table.rows.first()?, table.rows.last()?);
        Some((first.0, last.0))
    });
    let (from_utc, to_utc) = span.unzip();
    // The same bytes under the same declaration as the newest version ARE
    // that version: the answer is it rather than a second copy. A changed
    // file, rule, kind or column list is the next version under the name, and so
    // is a file whose times read otherwise than an earlier release read them.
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
            custom.from_utc,
            custom.to_utc,
        ) == (&sha256, ask.kind, &ask.available, &values, from_utc, to_utc)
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
        (custom.from_utc, custom.to_utc) = (from_utc, to_utc);
        // Rows past the last one held arrived now: `products::known_at` reads a
        // late one from the minute it landed. The arrivals of a version that read
        // these same bytes to other times are at those times too: none is kept.
        if let Some(prior) = prior
            && (prior.sha256 != custom.sha256 || prior.to_utc == to_utc)
        {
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
    let (mut table, keep) = match extension.as_str() {
        "csv" => {
            let Table {
                columns: names,
                rows,
            } = csv(bytes)?;
            let (wanted, keep) = picked(&names, columns, available)?;
            let rows = rows
                .iter()
                .map(|(ts, values)| (*ts, wanted.iter().map(|i| values[*i]).collect()))
                .collect();
            let columns = wanted.iter().map(|i| names[*i].clone()).collect();
            (Table { columns, rows }, keep)
        }
        "parquet" => parquet(path, columns, available)?,
        other => {
            return Err(bad_ask(format!(
                "{other:?}: a registration takes a .csv or a .parquet"
            )));
        }
    };
    table.rows.sort_by_key(|row| row.0);
    Ok((table, keep))
}

/// Which of the file's columns after the timestamp, `names`, the table holds,
/// in the file's order, and the VALUE columns among them.
fn picked(
    names: &[String],
    columns: Option<&[String]>,
    available: Option<&Available>,
) -> Result<(Vec<usize>, Vec<String>), Reply> {
    let releases =
        |name: &String| matches!(available, Some(Available::Column { column }) if column == name);
    // The availability column is not a value: it says when the row is
    // knowable, so it stays on the table and out of `columns`.
    let keep: Vec<String> = match columns {
        Some(named) => named.to_vec(),
        None => (names.iter().filter(|name| !releases(name)).cloned()).collect(),
    };
    for name in &keep {
        if !names.contains(name) {
            return Err(bad_ask(format!(
                "no column {name:?}; the file carries {}",
                names.join(", ")
            )));
        }
    }
    if let Some(Available::Column { column: at }) = available
        && !names.contains(at)
    {
        return Err(bad_ask(format!(
            "no column {at:?} to read availability off; the file carries {}",
            names.join(", ")
        )));
    }
    let wanted = (0..names.len())
        .filter(|&i| keep.contains(&names[i]) || releases(&names[i]))
        .collect();
    Ok((wanted, keep))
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

/// A parquet's first column as the timestamp and those of the rest [`picked`]
/// takes as f64: the table and its VALUE columns.
fn parquet(
    path: &Path,
    columns: Option<&[String]>,
    available: Option<&Available>,
) -> Result<(Table, Vec<String>), Reply> {
    let file = listings::parquet(path).map_err(|e| bad_ask(format!("{}: {e}", path.display())))?;
    let names: Vec<String> = (file.schema().fields().iter())
        .map(|field| field.name().clone())
        .collect();
    let Some((stamp, values)) = names.split_first().filter(|(_, rest)| !rest.is_empty()) else {
        return Err(bad_ask(
            "the parquet needs a timestamp column and at least one value column",
        ));
    };
    if let Some((_, twice)) =
        (names.iter().enumerate()).find(|(i, name)| names[..*i].contains(name))
    {
        return Err(bad_ask(format!("two columns are named {twice:?}")));
    }
    let (wanted, keep) = picked(values, columns, available)?;
    let stamps = instants(stamp, file.column(0))?;
    let held = (wanted.iter())
        .map(|&i| numbers(&values[i], file.column(i + 1)))
        .collect::<Result<Vec<_>, _>>()?;
    let table = Table {
        columns: wanted.iter().map(|&i| values[i].clone()).collect(),
        rows: (stamps.values().iter().enumerate())
            .map(|(i, ts)| (*ts, held.iter().map(|column| column.value(i)).collect()))
            .collect(),
    };
    Ok((table, keep))
}

/// A parquet column as the UTC second each of its instants falls in: a
/// timestamp of any unit (UTC where it states no zone), a date's midnight UTC,
/// or a number of seconds.
fn instants(name: &str, column: &ArrayRef) -> Result<PrimitiveArray<Int64Type>, Reply> {
    let cells = match column.data_type() {
        DataType::Timestamp(unit, _) => {
            let per = match unit {
                TimeUnit::Second => 1,
                TimeUnit::Millisecond => 1_000,
                TimeUnit::Microsecond => 1_000_000,
                TimeUnit::Nanosecond => 1_000_000_000,
            };
            cast::<Int64Type>(column)?.unary(|at| at.div_euclid(per))
        }
        DataType::Date32 => cast::<Int64Type>(column)?.unary(|day| day * 86_400),
        kind if kind.is_integer() => cast(column)?,
        kind if kind.is_numeric() => {
            let seconds: Float64Array = cast::<Float64Type>(column)?.unary(f64::floor);
            cast(&(Arc::new(seconds) as ArrayRef))?
        }
        kind => {
            return Err(bad_ask(format!(
                "column {name:?} is {kind}, not a timestamp: a timestamp, a date or UTC seconds"
            )));
        }
    };
    whole(name, cells, "timestamp")
}

/// A parquet column as f64, a boolean 0 or 1.
fn numbers(name: &str, column: &ArrayRef) -> Result<Float64Array, Reply> {
    let kind = column.data_type();
    if !kind.is_numeric() && *kind != DataType::Boolean {
        return Err(bad_ask(format!("column {name:?} is {kind}, not a number")));
    }
    whole(name, cast(column)?, "number")
}

fn cast<T: ArrowPrimitiveType>(column: &ArrayRef) -> Result<PrimitiveArray<T>, Reply> {
    arrow::compute::cast(column, &T::DATA_TYPE)
        .map(|cells| cells.as_primitive::<T>().clone())
        .map_err(|e| bad_ask(e.to_string()))
}

/// `cells` where every one holds a `what`: a null is refused as the csv
/// refuses an empty cell, naming its row.
fn whole<T: ArrowPrimitiveType>(
    name: &str,
    cells: PrimitiveArray<T>,
    what: &str,
) -> Result<PrimitiveArray<T>, Reply> {
    match (0..cells.len()).find(|&i| cells.is_null(i)) {
        Some(i) => Err(bad_ask(format!(
            "row {}: column {name:?} holds no {what}",
            i + 1
        ))),
        None => Ok(cells),
    }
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

    /// Done 1: a CSV series from a desk path lands as a dataset with its origin,
    /// recognised by the bytes AND the declaration. Both the same answer the same id;
    /// changed bytes, the same bytes under another availability rule, and the same under
    /// other value columns are each the next version, listed beside the last with its own
    /// rule. The file's sha256 is the bytes' own on every row. The same bytes a release
    /// before read to other times are the next version too, with no arrival of those times.
    #[test]
    fn a_changed_file_rule_or_columns_is_a_new_version_beside_the_last() {
        let at = Registered::new();
        let datasets = || {
            let listed = super::super::data::datasets_read(&store::Store::new(
                at.cache.path().to_path_buf(),
            ));
            let listed: Value = serde_json::from_slice(&listed.body).expect("JSON");
            listed["datasets"].as_array().expect("rows").clone()
        };
        let version = |rows: &[Value], v: u32| {
            (rows.iter().find(|row| row["version"] == v).cloned())
                .unwrap_or_else(|| panic!("version {v} is listed: {rows:?}"))
        };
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
        let rows = datasets();
        assert_eq!(rows.len(), 2, "both versions stay: a run pins one");
        let newest = version(&rows, 2);
        assert_eq!(newest["origin"], "custom", "{newest}");
        assert_eq!(newest["symbol"], "series:vix1d", "{newest}");
        assert_eq!(newest["source"], "CBOE daily file", "{newest}");
        let at_eight = json!({"local_time": "20:00", "zone": "America/New_York"});
        assert_eq!(newest["available"], at_eight, "{newest}");
        assert_eq!(newest["columns"], json!(["value"]), "{newest}");
        assert_eq!(newest["cost_usd"], "0", "{newest}");
        assert_eq!(newest["desk_id"], at.desk_id, "{newest}");

        let at_half_four = json!({"local_time": "16:30", "zone": "America/New_York"});
        let half_four = at.body(json!({ "available": at_half_four }));
        let (status, ruled) = at.post(&half_four);
        assert_eq!(status, 200, "{ruled}");
        assert_ne!(
            ruled["dataset_id"], changed["dataset_id"],
            "the same bytes under a changed rule are a new id: {ruled}"
        );
        assert_eq!(ruled["version"], 3, "{ruled}");
        assert_eq!(
            ruled["sha256"], changed["sha256"],
            "the file's own hash: {ruled}"
        );
        let (status, again) = at.post(&half_four);
        assert_eq!(
            (status, &again),
            (200, &ruled),
            "the same bytes under the same rule: the held id and its version"
        );
        let rows = datasets();
        assert_eq!(rows.len(), 3, "{rows:?}");
        for (v, rule, posted) in [
            (1, &at_eight, &first),
            (2, &at_eight, &changed),
            (3, &at_half_four, &ruled),
        ] {
            let row = version(&rows, v);
            assert_eq!(&row["available"], rule, "{row}");
            assert_eq!(row["dataset_id"], posted["dataset_id"], "{row}");
        }

        at.wrote(
            "vix1d.csv",
            "ts,value,other\n2024-01-02T00:00:00Z,13.2,1.0\n1704240000,14.1,2.0\n",
        );
        let (status, value) = at.post(&at.body(json!({"columns": ["value"]})));
        assert_eq!((status, &value["version"]), (200, &json!(4)), "{value}");
        let (status, other) = at.post(&at.body(json!({"columns": ["other"]})));
        assert_eq!((status, &other["version"]), (200, &json!(5)), "{other}");
        assert_ne!(
            other["dataset_id"], value["dataset_id"],
            "the same bytes under other value columns are a new id"
        );

        let mut misread = store::find_custom(at.cache.path(), "vix1d", None).expect("the newest");
        misread.id = store::custom_id("misread", 1);
        if let Origin::Custom(custom) = &mut misread.origin {
            (custom.name, custom.version) = ("misread".into(), 1);
            (custom.from_utc, custom.to_utc) = (Some(JAN_2 / 1000), Some(JAN_2 / 1000));
            custom.arrived = vec![[0, NOW - 60]];
        }
        let table = Table {
            columns: vec!["other".into()],
            rows: vec![(JAN_2 / 1000, vec![1.0])],
        };
        store::write_table(at.cache.path(), &misread, &table).expect("the misread version");
        let (status, right) = at.post(&at.body(json!({"name": "misread", "columns": ["other"]})));
        assert_eq!((status, &right["version"]), (200, &json!(2)), "{right}");
        assert_eq!(right["sha256"], misread.custom().expect("custom").sha256);
        assert_eq!(right["to_utc"], other["to_utc"], "{right}");
        let right = store::find_custom(at.cache.path(), "misread", None).expect("version 2");
        assert!(right.custom().expect("custom").arrived.is_empty());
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
    /// its line, a relative path never leaves the desk, rows need an availability
    /// rule that reads, a column of it that is not there is refused at registration,
    /// and a member the type does not name before the file is read. The last row's
    /// file, asked for with nothing amiss, registers, and a `file` needs no rule. A
    /// parquet registers each kind of timestamp at its second and each kind of number
    /// as f64, off the one file named, in its order; what it cannot is refused as well.
    #[test]
    fn a_registration_reads_each_cell_or_refuses_in_words_that_say_what_to_fix() {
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
                "rows of no availability rule",
                dated,
                json!({"available": Value::Null}),
                (400, "bad_ask"),
                None,
            ),
            (
                "a rule of no known word",
                dated,
                json!({"available": "at_ts"}),
                (400, "bad_ask"),
                None,
            ),
            (
                "a lag for a rule",
                dated,
                json!({"available": {"lag_seconds": 60}}),
                (400, "bad_ask"),
                None,
            ),
            (
                "an hour that does not read",
                dated,
                json!({"available": {"local_time": "8pm", "zone": "America/New_York"}}),
                (400, "bad_ask"),
                None,
            ),
            (
                "a zone that is none",
                dated,
                json!({"available": {"local_time": "20:00", "zone": "Eastern"}}),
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
            (
                "a null timestamp",
                "SELECT * FROM (VALUES (1704153600, 1.5), (NULL, 2.5)) AS t(ts, value)",
                json!({"path": "in.parquet"}),
                (400, "bad_ask"),
                Some("row 2: column \"ts\" holds no timestamp"),
            ),
            (
                "a null value",
                "SELECT * FROM (VALUES (1704153600, 1.5), (1704240000, NULL)) AS t(ts, value)",
                json!({"path": "in.parquet"}),
                (400, "bad_ask"),
                Some("row 2: column \"value\" holds no number"),
            ),
            (
                "seconds past any instant",
                "SELECT 18446744073709551615::UBIGINT AS ts, 1.5 AS value",
                json!({"path": "in.parquet"}),
                (400, "bad_ask"),
                Some("row 1: column \"ts\" holds no timestamp"),
            ),
            (
                "a timestamp of text",
                "SELECT '2024-01-02T00:00:00Z' AS ts, 1.5 AS value",
                json!({"path": "in.parquet"}),
                (400, "bad_ask"),
                Some("column \"ts\" is Utf8, not a timestamp: a timestamp, a date or UTC seconds"),
            ),
            (
                "a value of text",
                "SELECT 1704153600 AS ts, '13.2' AS value",
                json!({"path": "in.parquet"}),
                (400, "bad_ask"),
                Some("column \"value\" is Utf8, not a number"),
            ),
            (
                "an availability column of timestamps",
                "SELECT 1704153600 AS ts, 1.5 AS value, DATE '2024-01-03' AS knowable",
                json!({"path": "in.parquet", "available": {"column": "knowable"}}),
                (400, "bad_ask"),
                Some("column \"knowable\" is Date32, not a number"),
            ),
            (
                "a column the parquet does not carry",
                "SELECT 1704153600 AS ts, 1.5 AS value, 'x' AS note",
                json!({"path": "in.parquet", "columns": ["close"]}),
                (400, "bad_ask"),
                Some("no column \"close\"; the file carries value, note"),
            ),
            (
                "a parquet of timestamps alone",
                "SELECT 1704153600 AS ts",
                json!({"path": "in.parquet"}),
                (400, "bad_ask"),
                Some("at least one value column"),
            ),
            (
                "a parquet of no rows",
                "SELECT 1704153600 AS ts, 1.5 AS value WHERE false",
                json!({"path": "in.parquet"}),
                (400, "bad_ask"),
                Some("has no rows"),
            ),
            (
                "an empty file named a parquet",
                "",
                json!({"path": "in.parquet"}),
                (400, "bad_ask"),
                Some("too small to be a Parquet file"),
            ),
            (
                "a csv named a parquet",
                dated,
                json!({"path": "in.parquet"}),
                (400, "bad_ask"),
                Some("No magic bytes found"),
            ),
        ] {
            let body = at.body(extra);
            match body["path"].as_str().expect("a path") {
                path if file.starts_with("SELECT") => {
                    listings::write_parquet(file, &at.desk.join(path));
                }
                path => at.wrote(path, file),
            }
            let (status, refused) = at.post(&body);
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
            assert!(
                !refused.to_string().contains("read_parquet"),
                "{case}: {refused}"
            );
        }
        at.wrote("vix1d.csv", dated);
        let (status, held) = at.post(&at.body(json!({})));
        assert_eq!(status, 200, "{held}");

        // Half a second before 1970 (its second, its day where that is the unit), then JAN_2.
        let mut wrong = Vec::new();
        for (unit, before, first) in [
            ("TIMESTAMP_S", "1969-12-31 23:59:59", -1),
            ("TIMESTAMP_MS", "1969-12-31 23:59:59.5", -1),
            ("TIMESTAMP", "1969-12-31 23:59:59.5", -1),
            ("TIMESTAMP_NS", "1969-12-31 23:59:59.5", -1),
            ("TIMESTAMPTZ", "1969-12-31 23:59:59.5+00", -1),
            ("TIMESTAMPTZ_NS", "1969-12-31 23:59:59.5+00", -1),
            ("DATE", "1969-12-31", -86_400),
            ("BIGINT", "-1", -1),
            ("DOUBLE", "-0.5", -1),
        ] {
            let jan_2 = match unit {
                "BIGINT" | "DOUBLE" => JAN_2.to_string(),
                "DATE" => "2024-01-02".into(),
                _ if unit.contains("TZ") => "2024-01-02 00:00:00+00".into(),
                _ => "2024-01-02 00:00:00".into(),
            };
            listings::write_parquet(
                &format!(
                    "SELECT CAST(ts AS {unit}) AS ts, 1.5 AS value
                     FROM (VALUES ('{before}'), ('{jan_2}')) AS t(ts)"
                ),
                &at.desk.join("units.parquet"),
            );
            let (status, read) = at.post(&at.body(json!({"path": "units.parquet"})));
            if (status, &read["from_utc"], &read["to_utc"]) != (200, &json!(first), &json!(JAN_2)) {
                wrong.push(format!(
                    "{unit}: {status} {} to {}, not {first} to {JAN_2}",
                    read["from_utc"], read["to_utc"]
                ));
            }
        }
        assert!(wrong.is_empty(), "{wrong:#?}");

        let two = "SELECT * FROM (VALUES (1704153600, 1.5), (1704153600, 2.5)) AS t(ts, value)";
        let rows = |values: &[f64]| values.iter().map(|v| (JAN_2, vec![*v])).collect::<Vec<_>>();
        let named = |names: &[&str]| names.iter().map(|n| (*n).to_string()).collect::<Vec<_>>();
        let read = vec![
            (
                "each kind of number, in the file's order",
                "in.parquet",
                "SELECT 1704153600 AS ts, true AS z, 0.25::DECIMAL(18, 9) AS d, 7::UTINYINT AS i,
                        0.5::FLOAT AS f, 'NaN'::DOUBLE AS a",
                None,
                named(&["z", "d", "i", "f", "a"]),
                vec![(JAN_2, vec![1.0, 0.25, 7.0, 0.5, f64::NAN])],
            ),
            (
                "a column no number, not asked for",
                "in.parquet",
                "SELECT 1704153600 AS ts, 'SPY' AS symbol, 1.5 AS value",
                Some(named(&["value"])),
                named(&["value"]),
                rows(&[1.5]),
            ),
            (
                "a quote in its name",
                "it's.parquet",
                two,
                None,
                named(&["value"]),
                rows(&[1.5, 2.5]),
            ),
            (
                "a bracket in its directory's name and its own",
                "d[1]/a[b]c.parquet",
                two,
                None,
                named(&["value"]),
                rows(&[1.5, 2.5]),
            ),
            (
                "a directory like a partition's",
                "year=2024/in.parquet",
                two,
                None,
                named(&["value"]),
                rows(&[1.5, 2.5]),
            ),
        ];
        // No name on Windows holds either.
        let starred = cfg!(unix).then(|| {
            (
                "a star and a question mark in its name",
                "a*b?.parquet",
                two,
                None,
                named(&["value"]),
                rows(&[1.5, 2.5]),
            )
        });
        for dir in ["d[1]", "d1", "year=2024"] {
            std::fs::create_dir(at.desk.join(dir)).expect("a directory of the desk");
        }
        // What each of those names matches as a pattern.
        for decoy in ["d1/abc.parquet", "aXbX.parquet"] {
            listings::write_parquet("SELECT 1 AS ts, 0.0 AS value", &at.desk.join(decoy));
        }
        let table = |path: &str, columns: Option<&[String]>| {
            let path = at.desk.join(path);
            let bytes = std::fs::read(&path).expect("the parquet");
            table_of(&path, &bytes, columns, None)
                .map_err(|refused| String::from_utf8_lossy(&refused.body).into_owned())
        };
        for (case, path, select, columns, held, want) in read.into_iter().chain(starred) {
            listings::write_parquet(select, &at.desk.join(path));
            let (got, keep) =
                table(path, columns.as_deref()).unwrap_or_else(|e| panic!("{case}: {e}"));
            assert_eq!((&got.columns, &keep), (&held, &held), "{case}");
            // A NaN equals none: compared as printed.
            assert_eq!(format!("{:?}", got.rows), format!("{want:?}"), "{case}");
        }
        // Rows of one instant past a row group, 122,880 rows, stand as the file has them.
        listings::write_parquet(
            "SELECT 1704153600 AS ts, i AS value FROM range(130000) AS t(i)",
            &at.desk.join("in.parquet"),
        );
        let (long, _) = table("in.parquet", None).expect("a long parquet");
        assert!((long.rows.iter().enumerate()).all(|(i, (_, v))| v[0] == i as f64));
        // DuckDB writes no two such names, so the second is patched in: apart by case
        // alone each is itself, and one name twice is refused.
        for (other, want) in [
            ("Close", Ok(named(&["close", "Close"]))),
            ("close", Err("two columns are named \\\"close\\\"")),
        ] {
            let path = at.desk.join("in.parquet");
            listings::write_parquet("SELECT 1704153600 AS ts, 1.5 AS close, 2.5 AS clos_", &path);
            let mut bytes = std::fs::read(&path).expect("the parquet");
            for i in 0..bytes.len() - 5 {
                if &bytes[i..i + 5] == b"clos_" {
                    bytes[i..i + 5].copy_from_slice(other.as_bytes());
                }
            }
            std::fs::write(&path, bytes).expect("the renamed parquet");
            match (table("in.parquet", None), want) {
                (Ok((got, _)), Ok(want)) => assert_eq!(got.columns, want, "{other}"),
                (Err(got), Err(want)) => assert!(got.contains(want), "{other}: {got}"),
                (got, _) => panic!("{other}: {:?}", got.map(|(table, _)| table.columns)),
            }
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
}
