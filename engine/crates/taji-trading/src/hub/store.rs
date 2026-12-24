//! The hub's store, three files at [`root`]: the pull log ([`pulls`], `pulls.db`),
//! the truth, one row per vendor fetch; the catalog ([`catalog`], `catalog.db`),
//! what is held and which pulls were taken in; and the rows (`taji.duckdb`,
//! [`db`]), one GROWING series per (provider, symbol, interval, adjustment) in
//! its tier's table ([`layout::bars_table`]), keyed by `t`. A series' catalog row
//! ([`ledger`]) says where the rows came from and its spans, the intervals the
//! rows cover, each the session whose minutes it holds: one series serves every
//! session its spans cover, and a wider one the minutes they hold of it
//! ([`Provenance::view`]). A dataset's id is its key's
//! hash ([`layout`]). The spend is the log's sum; nothing else stores it.
//!
//! The hub grows a series by the gaps of each ask against its spans alone
//! ([`super::gaps`]), so it may hold several. A series is held
//! at its tier, 1m, 5m, 30m, 1h, 4h or D ([`Interval::of`]); a 15m or a 2h read
//! aggregates from its tier on the way out and is never stored.
//!
//! Two origins, one unit. A PROVIDER series is what the hub bought; a CUSTOM
//! dataset is what the agent brought through `data/register`, `series:<name>@<n>`:
//! a table of `ts` plus named f64 columns in `series` (or, for a `file`, the
//! bytes verbatim in `files`), asked for as `series:<name>`.
//!
//! Every other data product rides beside them, untyped: a range product is a
//! growing run of `products` rows, `ts_utc` and the vendor row's JSON text
//! (the recorder's tape too, a row a second of `quotes`, `depth` or `trades`
//! under [`ProductKey::tape`], [`Store::keep`]: no read stores those products);
//! a now answer is a `products` row per fetch, at its fetch instant, under its
//! ask's key, `?<asked>` ([`Store::append`]; [`super::products`] decides when
//! one is reused).
//!
//! A chain the hub serves, live or a past day's listing, is held in
//! `chains`, each snapshot appended ([`Store::put_chain`]). SEC's Form 13F
//! data sets are tables of their own ([`holdings`]).
//!
//! Every write runs on the root's writer thread, one transaction per file, rows
//! first: a failed one leaves no coverage, and two never conflict. Writing what a
//! pull fetched marks the pull applied; a crash before that leaves it to the next
//! open ([`catalog::replay`]), which applies it from its raw answer where it holds
//! one. A read never waits on the writer, except a history read, which waits out
//! a write to what it read before reading again ([`Window`]). Any other reads
//! what has landed, so one beside a write still queued may fetch that span again;
//! a reader's own queued bars pieces are read through its [`Landed`]. A process
//! plugin's reads through its doors (its own rows, and each `get`) wait for what
//! was queued before them ([`Store::settled`]): a plugin's recorded `history`
//! claims what was stamped before its call, so it must have read it.

pub mod bars;
mod catalog;
pub mod chain;
pub(super) mod db;
mod dump;
pub(crate) mod holdings;
pub mod knowable;
pub mod layout;
pub mod ledger;
mod pool;
pub mod pulls;
#[cfg(test)]
mod timing;

#[cfg(test)]
pub(in crate::hub) use catalog::REPLAY_CHUNK;

use std::path::{Path, PathBuf};
use std::sync::Arc;

use arrow::array::{
    Array, ArrayRef, Date32Array, Decimal128Array, Int64Array, RecordBatch, StringArray,
};
pub use chain::{StampedRow, read_chain, read_chain_feeds};
pub use db::{FILE, Open, disk_full};
pub use dump::Refused;
pub use layout::{chain_day, chain_id, find_chain, find_id, root};
pub use ledger::{Available, Custom, Fetch, Kind, Origin, Provenance, covered};
#[cfg(any(test, feature = "test-support"))]
pub use pulls::PullRow;
pub use pulls::{Pull, PullAsk, Reservation};
use rust_decimal::Decimal;
use serde::Serialize;
use serde_json::{Value, json};
use taji_brokerage::chain::{Chain, bare_underlying, roots_of};
use taji_brokerage::read::ChainLine;
use taji_brokerage::read::usd_string::text as usd;
use taji_brokerage::{
    DataProduct, DataRequest, EquitySession, InstrumentClass, Interval, ProviderId, Subject,
};
pub use taji_plugin::vendor::Buyer;

use super::flow::db::{self as flow_db, Flow};
pub use taji_plugin::vendor::ProductKey;
use taji_types::{Adjustment, OHLCV, Timeframe};

/// The reserved namespace a registered dataset is named in, and the one a read
/// asks for it under.
pub const CUSTOM: &str = "series:";

/// The files a store keeps under its root, a copy of it being these.
pub const FILES: [&str; 3] = [pulls::FILE, catalog::FILE, FILE];

/// A write's rows and the span they cover ([`Store::write_with_tail`]).
type Written<'a> = (&'a [(i64, String)], (i64, i64));

/// The store rooted at one directory.
/// A path, for one reader its own bars pieces still queued ([`Landed`]), gone
/// at commit, and the root's handle, which keeps its files open, once opened,
/// while any clone lives.
#[derive(Debug, Clone)]
pub struct Store {
    pub root: PathBuf,
    landed: Option<Arc<Landed>>,
    /// The plugin whose buy this handle serves: each pull it logs names it.
    buyer: Option<Buyer>,
    handle: Arc<db::Root>,
    /// Each provider's bytes of row text written since its last trim ([`Store::trim_after`]).
    written: Arc<std::sync::Mutex<std::collections::HashMap<ProviderId, u64>>>,
    /// `flow.db`, once [`Store::flow`] has opened it.
    flow: Arc<std::sync::Mutex<Option<Arc<Flow>>>>,
    /// Reads on tokio's blocking pool not yet returned ([`Store::blocking`]).
    blocking: Arc<std::sync::atomic::AtomicUsize>,
}

impl PartialEq for Store {
    fn eq(&self, other: &Self) -> bool {
        self.root == other.root
    }
}

impl Eq for Store {}

/// The bars pieces one reader queued that have not committed yet, in the
/// order queued: what its reads lay over what has landed.
#[derive(Default)]
pub struct Landed(std::sync::Mutex<Vec<Arc<Piece>>>);

impl Landed {
    fn held(&self) -> std::sync::MutexGuard<'_, Vec<Arc<Piece>>> {
        self.0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn push(&self, piece: Arc<Piece>) {
        self.held().push(piece);
    }

    fn remove(&self, piece: &Arc<Piece>) {
        self.held().retain(|p| !Arc::ptr_eq(p, piece));
    }

    /// The pieces of the series `id`, in the order queued.
    fn of(&self, id: &str) -> Vec<Arc<Piece>> {
        (self.held().iter())
            .filter(|p| series_id(&p.series) == id)
            .cloned()
            .collect()
    }
}

impl std::fmt::Debug for Landed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Landed({})", self.held().len())
    }
}

/// One growing series, and the session whose minutes a write of it holds,
/// which is no part of its id. No dates: the span lives in its coverage, and
/// the ask extends it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Series {
    pub symbol: String,
    pub class: InstrumentClass,
    pub interval: Interval,
    pub adjustment: Adjustment,
    pub provider: ProviderId,
    pub session: EquitySession,
}

/// `series`' dataset id: [`layout::bars_id`].
#[must_use]
pub fn series_id(series: &Series) -> String {
    layout::bars_id(
        series.provider,
        &series.symbol,
        series.interval,
        series.adjustment,
    )
}

/// The id of `name`'s registration `version`: `series:<name>@<N>`.
#[must_use]
pub fn custom_id(name: &str, version: u32) -> String {
    format!("{CUSTOM}{name}@{version}")
}

/// What the fetch a history ask may make cost (`get/bars` pays nothing), and
/// the asking reader's [`Landed`], which its fetch's writes join.
#[derive(Debug, Clone, Default)]
pub struct Paid {
    pub cost_usd: Decimal,
    /// The gated buy's hold on the ceiling ([`Store::reserve`]), which each
    /// pull row carrying `cost_usd` takes it off.
    pub reserved: Option<Arc<Reservation>>,
    pub landed: Option<Arc<Landed>>,
    /// The plugin buying, `None` for any other fetch: every pull the fetch
    /// reaches names it and its call's desk.
    pub buyer: Option<Buyer>,
}

/// A registered dataset's rows: the column names, then `(ts, values)` per row
/// with `values` aligned to them, ascending by `ts`.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Table {
    pub columns: Vec<String>,
    pub rows: Vec<(i64, Vec<f64>)>,
}

impl Table {
    #[must_use]
    pub fn column(&self, name: &str) -> Option<usize> {
        self.columns.iter().position(|held| held == name)
    }
}

/// When `row` becomes knowable, in UTC seconds rounded up to the minute, or
/// `None` where the availability column is not on it or carries no number,
/// or the wall time does not exist that date — which withholds the row
/// rather than releasing it early. The one release rule: `get/bars` filters
/// a registered table by it, a bound series steps by it, and a run's
/// copy of a registration is stamped by it.
#[must_use]
pub fn release_at(available: &Available, columns: &[String], row: &(i64, Vec<f64>)) -> Option<i64> {
    let secs = match available {
        #[allow(clippy::cast_possible_truncation)]
        Available::Column { column } => {
            let at = columns.iter().position(|held| held == column)?;
            row.1
                .get(at)
                .filter(|secs| secs.is_finite())
                .map(|secs| *secs as i64)?
        }
        Available::LocalTime { local_time, zone } => {
            let time: jiff::civil::Time = local_time.parse().ok()?;
            let zone = jiff::tz::TimeZone::get(zone).ok()?;
            let date = jiff::Timestamp::from_second(row.0)
                .ok()?
                .to_zoned_datetime(jiff::tz::TimeZone::UTC)
                .date();
            zone.to_ambiguous_zoned_datetime(date.to_datetime(time))
                .earlier()
                .ok()?
                .timestamp()
                .as_second()
        }
    };
    let over = secs.rem_euclid(60);
    Some(if over == 0 { secs } else { secs - over + 60 })
}

/// `held` (sorted, disjoint) with `piece` added: the intervals it overlaps or
/// touches merged into one.
pub(super) fn union(held: &[(i64, i64)], piece: (i64, i64)) -> Vec<(i64, i64)> {
    let (mut from, mut to) = piece;
    let mut out = Vec::with_capacity(held.len() + 1);
    for &(start, end) in held {
        if end < from || to < start {
            out.push((start, end));
        } else {
            from = from.min(start);
            to = to.max(end);
        }
    }
    out.push((from, to));
    out.sort_unstable();
    out
}

/// A held series' provenance as a cached `fetch` answers it: the provider that
/// was paid, or the registration that was declared. Members in name order, as
/// the JSON map it replaced printed them.
#[derive(Debug, Clone, PartialEq, Serialize, schemars::JsonSchema)]
#[serde(untagged)]
pub enum ProvenanceRow {
    /// A series the hub bought off a provider.
    Provider {
        /// What its pulls cost, dollars as a decimal string.
        cost_usd: String,
        /// The catalog id: `bars:<provider>:<SYMBOL>:<1m|D>:<adjustment>`.
        dataset_id: String,
        /// The newest pull's UTC second.
        fetched_at_utc: i64,
        /// Each answered pull, with its cost.
        fetches: Vec<Fetch>,
        /// `provider`.
        #[schemars(extend("const" = "provider"))]
        origin: &'static str,
        /// The provider's wire word.
        #[serde(with = "taji_brokerage::read::provider_word")]
        #[schemars(schema_with = "taji_brokerage::read::provider_word::schema")]
        provider: ProviderId,
        /// Which tier the price came off, `plan` or `usage`; `null` where the provider has none or its probe never answered.
        tier: Option<String>,
        /// The provider's own name for the dataset, `null` where it has none.
        vendor_dataset: Option<String>,
    },
    /// What `data/register` declared.
    Custom {
        /// When a row becomes knowable, `null` for a `file`.
        available: Option<Available>,
        /// The value columns in the input's order; empty for a `file`.
        columns: Vec<String>,
        /// Zero: a registration costs nothing, as a decimal string.
        cost_usd: String,
        /// `series:<name>@<N>`.
        dataset_id: String,
        /// The UTC second it was registered.
        fetched_at_utc: i64,
        /// How it was made, a word recorded and never executed; `null` where not given.
        how: Option<String>,
        kind: Kind,
        /// The name it was registered under, the `<name>` of `series:<name>`.
        name: String,
        /// `custom`.
        #[schemars(extend("const" = "custom"))]
        origin: &'static str,
        /// The input file's own hash.
        sha256: String,
        /// Where the data came from, a word recorded and never executed.
        source: String,
        /// Where it was fetched from, a word recorded and never executed; `null` where not given.
        url: Option<String>,
        /// The registration's version; the same bytes re-declared are the next.
        version: u32,
    },
}

impl ProvenanceRow {
    /// The provider that was paid, `None` for a registration.
    #[must_use]
    pub fn provider(&self) -> Option<ProviderId> {
        match self {
            Self::Provider { provider, .. } => Some(*provider),
            Self::Custom { .. } => None,
        }
    }

    /// The newest pull's, or the registration's, UTC second.
    #[must_use]
    pub fn fetched_at_utc(&self) -> i64 {
        match self {
            Self::Provider { fetched_at_utc, .. } | Self::Custom { fetched_at_utc, .. } => {
                *fetched_at_utc
            }
        }
    }
}

/// `p` as [`ProvenanceRow`].
#[must_use]
pub fn provenance_row(p: &Provenance) -> ProvenanceRow {
    let (cost_usd, dataset_id, fetched_at_utc) = (usd(p.cost_usd), p.id.clone(), p.fetched_at_utc);
    match &p.origin {
        Origin::Provider {
            provider,
            vendor_dataset,
            tier,
            ..
        } => ProvenanceRow::Provider {
            cost_usd,
            dataset_id,
            fetched_at_utc,
            fetches: p.fetches().to_vec(),
            origin: "provider",
            provider: *provider,
            tier: tier.clone(),
            vendor_dataset: vendor_dataset.clone(),
        },
        Origin::Custom(custom) => ProvenanceRow::Custom {
            available: custom.available.clone(),
            columns: custom.columns.clone(),
            cost_usd,
            dataset_id,
            fetched_at_utc,
            how: custom.how.clone(),
            kind: custom.kind,
            name: custom.name.clone(),
            origin: "custom",
            sha256: custom.sha256.clone(),
            source: custom.source.clone(),
            url: custom.url.clone(),
            version: custom.version,
        },
    }
}

/// One series a run read, as `data.series` answers it: what it is, its span,
/// and what it cost.
#[must_use]
pub fn series_row(p: &Provenance) -> Value {
    match &p.origin {
        Origin::Provider {
            request, provider, ..
        } => json!({
            "dataset_id": p.id,
            "symbol": request.item.key(),
            "timeframe": request.interval.wire(),
            "from_utc": p.hull().map(|h| h.0),
            "to_utc": p.hull().map(|h| h.1),
            "rows": p.rows,
            "provider": provider.wire(),
            "cost_usd": usd(p.fetches().iter().map(|f| f.cost_usd).sum::<Decimal>()),
        }),
        Origin::Custom(custom) => json!({
            "dataset_id": p.id,
            "symbol": format!("{}@{}", custom.name, custom.version),
            "timeframe": custom.kind,
            "from_utc": custom.from_utc,
            "to_utc": custom.to_utc,
            "available": custom.available,
            "rows": p.rows,
            "provider": "custom",
            "cost_usd": usd(p.cost_usd),
        }),
    }
}

/// The catalog's datasets of `which`, newest fetch first; a store that will not
/// open or read lists nothing, with a warning.
fn listed(root: &Path, which: catalog::Which<'_>, span: Option<(i64, i64)>) -> Vec<Provenance> {
    try_listed(root, which, span).unwrap_or_else(|why| {
        log::warn!("datasets: {} does not list ({why})", root.display());
        Vec::new()
    })
}

/// [`listed`], a store that will not open or read an `Err`.
fn try_listed(
    root: &Path,
    which: catalog::Which<'_>,
    span: Option<(i64, i64)>,
) -> Result<Vec<Provenance>, String> {
    db::catalog(root)
        .map_err(|e| e.to_string())
        .and_then(|held| held.read(|c| catalog::load(c, which)))
        .map(|mut listed| {
            for p in &mut listed {
                pulled(root, p, span);
            }
            listed.sort_by(|a, b| {
                (b.fetched_at_utc.cmp(&a.fetched_at_utc)).then_with(|| a.id.cmp(&b.id))
            });
            listed
        })
}

/// `id`'s answered pulls reaching into `span` ([`pulls::Pulls::answered`]);
/// none, with a warning, where the log does not read.
fn answered_of(root: &Path, id: &str, span: Option<(i64, i64)>) -> pulls::Answered {
    db::pulls(root)
        .map_err(|e| e.to_string())
        .and_then(|pulls| pulls.answered(layout::dataset_id(id), span))
        .unwrap_or_else(|why| {
            log::warn!("pulls: {id} ({why})");
            pulls::Answered::default()
        })
}

/// `p` with what its pulls say: its fetches reaching into `span` (every one with
/// none) and their cost, its newest fetch and the vendor's words on it.
fn pulled(root: &Path, p: &mut Provenance, span: Option<(i64, i64)>) {
    let answered = answered_of(root, &p.id, span);
    if let Some(newest) = answered.newest {
        p.fetched_at_utc = newest;
    }
    match &mut p.origin {
        Origin::Provider {
            fetches,
            vendor_dataset,
            tier,
            ..
        } => {
            p.cost_usd = answered.fetches.iter().map(|f| f.cost_usd).sum();
            *fetches = answered.fetches;
            if answered.newest.is_some() {
                (*vendor_dataset, *tier) = answered.vendor;
            }
        }
        Origin::Custom(_) => p.cost_usd = answered.spent,
    }
}

/// Every provider series, held chain and registration under `root`, newest
/// fetch first.
#[must_use]
pub fn list(root: &Path) -> Vec<Provenance> {
    listed(root, catalog::Which::All, None)
}

/// The datasets of catalog `product` (`bars`, `chains`, …) under
/// `root`, newest fetch first.
#[must_use]
pub fn list_product(root: &Path, product: &str) -> Vec<Provenance> {
    listed(root, catalog::Which::Product(product), None)
}

/// The registered `name` at `version`, or its NEWEST version with none named.
/// Old versions stay because runs pin them, so an ask naming none answers the
/// highest version rather than the last write.
#[must_use]
pub fn find_custom(root: &Path, name: &str, version: Option<u32>) -> Option<Provenance> {
    pick_custom(&custom_versions(root, name), name, version).cloned()
}

/// [`find_custom`], a store that will not read an `Err` rather than a miss.
///
/// # Errors
/// The words of the catalog's open or read failure.
pub fn try_find_custom(
    root: &Path,
    name: &str,
    version: Option<u32>,
) -> Result<Option<Provenance>, String> {
    let versions = try_listed(root, catalog::Which::Named(name), None)?;
    Ok(pick_custom(&versions, name, version).cloned())
}

/// [`find_custom`] off a [`list`] already read: a resolve of many inputs
/// lists once.
#[must_use]
pub fn pick_custom<'a>(
    listed: &'a [Provenance],
    name: &str,
    version: Option<u32>,
) -> Option<&'a Provenance> {
    listed
        .iter()
        .filter(|p| {
            p.custom()
                .is_some_and(|c| c.name == name && version.is_none_or(|named| named == c.version))
        })
        .max_by_key(|p| p.custom().map_or(0, |c| c.version))
}

/// Registered `name`'s versions.
#[must_use]
pub fn custom_versions(root: &Path, name: &str) -> Vec<Provenance> {
    listed(root, catalog::Which::Named(name), None)
}

/// `id`'s newest applied pull, which neither a dump nor a rebuild repeats: the
/// stamp a run pins a dataset of any product by, and finds a saved run under.
/// Not every write moves it (a trim, a pull applied out of order, a write
/// whose catalog half failed), so one version can name two states of the rows.
///
/// # Errors
/// `<id>: not held`, or the store's words.
pub fn version(root: &Path, id: &str) -> Result<i64, String> {
    let held = db::catalog(root)
        .map_err(|e| e.to_string())?
        .read(|c| catalog::version_of(c, layout::dataset_id(id)))?;
    held.ok_or_else(|| format!("{id}: not held"))
}

/// The writes a read may have raced: those queued past the watermark it opened
/// at ([`Store::window`]). It holds the store's open, so it never spans a reopen.
pub struct Window {
    held: Arc<db::Held>,
    ended: tokio::sync::watch::Receiver<u64>,
    from: u64,
}

/// The write that moved a [`Window`]: declared on `dataset`, or undeclared
/// (`None`), queued as `seq`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Moved {
    pub dataset: Option<i64>,
    pub seq: u64,
}

impl Window {
    /// Whether no write queued past the watermark declared one of `ids` or was
    /// undeclared: else the newest that did, or was.
    ///
    /// # Errors
    /// [`Moved`], that write.
    pub fn untouched(&self, ids: &[i64]) -> Result<(), Moved> {
        let writes = (self.held.writes.lock()).unwrap_or_else(std::sync::PoisonError::into_inner);
        let declared = ids
            .iter()
            .filter_map(|id| writes.touched.get(id).map(|seq| (Some(*id), *seq)));
        std::iter::once((None, writes.all))
            .chain(declared)
            .filter(|(_, seq)| *seq > self.from)
            .max_by_key(|(_, seq)| *seq)
            .map_or(Ok(()), |(dataset, seq)| Err(Moved { dataset, seq }))
    }

    /// Back once `moved`, and every write queued before it, has ended. It sets
    /// no timer: a writer gone ends the wait.
    ///
    /// # Errors
    /// `store writer: gone`.
    pub async fn wait_out(&self, moved: &Moved) -> Result<(), String> {
        let mut ended = self.ended.clone();
        ended
            .wait_for(|ended| *ended >= moved.seq)
            .await
            .map(drop)
            .map_err(|_| "store writer: gone".to_string())
    }
}

/// The bar times of `id` in `[from, to)`, ascending; none where no bars
/// series is `id`.
///
/// # Errors
/// The store's words.
pub fn bar_times(root: &Path, id: &str, from: i64, to: i64) -> Result<Vec<i64>, String> {
    let dataset = layout::dataset_id(id);
    let interval = db::catalog(root)
        .map_err(|e| e.to_string())?
        .read(|c| catalog::interval_of(c, dataset))?;
    let Some(interval) = interval.as_deref().and_then(Interval::from_wire) else {
        return Ok(Vec::new());
    };
    db::read(root, move |c| {
        let mut statement = c
            .prepare(&format!(
                "SELECT t FROM {} WHERE dataset = ? AND t >= ? AND t < ? ORDER BY t",
                layout::bars_table(interval)
            ))
            .map_err(|e| e.to_string())?;
        let times = statement
            .query_map(duckdb::params![dataset, from, to], |r| r.get(0))
            .map_err(|e| e.to_string())?;
        times.map(|t| t.map_err(|e| e.to_string())).collect()
    })
}

/// `<name>[@<n>]`'s name and the version it pins; `None` for a version that
/// is not a number.
#[must_use]
pub fn series_spec(spec: &str) -> Option<(&str, Option<u32>)> {
    match spec.split_once('@') {
        Some((name, version)) => Some((name, Some(version.parse().ok()?))),
        None => Some((spec, None)),
    }
}

/// Registered `name`'s rows at `version` (its newest where `None`), each
/// stamped where its `available` rule makes it knowable: the kept columns
/// (the rule's own column dropped), then `(knowable, timestamp, values)` in
/// UTC seconds, ordered by both; a row the rule withholds is dropped. `None`
/// where `name` is not registered.
///
/// # Errors
/// A registration with no rule, or a table that does not read.
#[allow(clippy::type_complexity)]
pub fn stamped(
    root: &Path,
    listed: &[Provenance],
    name: &str,
    version: Option<u32>,
) -> Result<Option<(Vec<String>, Vec<(i64, i64, Vec<f64>)>)>, String> {
    let Some((p, custom)) = pick_custom(listed, name, version).and_then(|p| Some((p, p.custom()?)))
    else {
        return Ok(None);
    };
    let available = custom
        .available
        .as_ref()
        .ok_or("a registered series with no rule")?;
    let table = read_table(root, &p.id)?;
    let skip = match available {
        Available::Column { column } => Some(column.as_str()),
        _ => None,
    };
    let kept: Vec<usize> = (0..table.columns.len())
        .filter(|&c| Some(table.columns[c].as_str()) != skip)
        .collect();
    let mut rows: Vec<(i64, i64, Vec<f64>)> = table
        .rows
        .iter()
        .filter_map(|row| {
            let at = super::products::known_at(
                None,
                Some((available, &custom.arrived)),
                &table.columns,
                row,
            )?;
            let values = kept
                .iter()
                .map(|&c| row.1.get(c).copied().unwrap_or(f64::NAN))
                .collect();
            Some((at, row.0, values))
        })
        .collect();
    rows.sort_by_key(|r| (r.0, r.1));
    let columns = kept.iter().map(|&c| table.columns[c].clone()).collect();
    Ok(Some((columns, rows)))
}

/// A lock held across awaits: a fetch's, a merge's.
pub type Lock = Arc<tokio::sync::Mutex<()>>;

/// Past this many entries a map of shared per-series values drops the unused ones.
const SHARED_KEPT: usize = 1024;

/// A shared map of values per `(root, id)`.
type Shared<V> = std::sync::Mutex<std::collections::HashMap<SeriesAt, Arc<V>>>;

/// The one value per `(root, id)` in `map`: process-wide, because a [`Store`]
/// is a path any caller builds, and keyed per dataset so two never wait on
/// each other. An entry nobody else holds is dropped as the map grows, so a
/// sweep of many series does not keep one for each.
fn shared_in<V: Default>(map: &Shared<V>, root: &Path, id: &str) -> Arc<V> {
    let mut map = map
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let key = (root.to_path_buf(), id.to_string());
    if map.len() >= SHARED_KEPT && !map.contains_key(&key) {
        map.retain(|_, held| Arc::strong_count(held) > 1);
    }
    map.entry(key).or_default().clone()
}

type Locks = std::sync::LazyLock<Shared<tokio::sync::Mutex<()>>>;

/// [`Store::synthetic`]'s answers per `(root, symbol)`, process-wide like the
/// locks, beside a count of the synthetic writes that cleared them.
type SimsHeld = (u64, std::collections::HashMap<(PathBuf, String), bool>);
type Sims = std::sync::Mutex<SimsHeld>;
static SIMS: std::sync::LazyLock<Sims> = std::sync::LazyLock::new(Default::default);

fn lock(sims: &Sims) -> std::sync::MutexGuard<'_, SimsHeld> {
    sims.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Drops every cached [`Store::synthetic`] answer: called once a write that
/// may hold a synthetic dataset has committed.
fn forget_sims() {
    let mut sims = lock(&SIMS);
    sims.0 += 1;
    sims.1.clear();
}

/// The lock a merge into the dataset `id` takes: held across a re-read, a
/// union and a write, never across a vendor call.
fn merge_lock(root: &Path, id: &str) -> Lock {
    static LOCKS: Locks = std::sync::LazyLock::new(Default::default);
    shared_in(&LOCKS, root, id)
}

/// The lock a registration of `name` holds across picking its version and
/// writing it: [`merge_lock`] on `series:<name>`.
#[must_use]
pub fn name_lock(root: &Path, name: &str) -> Lock {
    merge_lock(root, &format!("{CUSTOM}{name}"))
}

static FETCH_LOCKS: Locks = std::sync::LazyLock::new(Default::default);

/// The lock a vendor fetch for a product's dataset `id` takes, from its own
/// map. Held across the fetch and its write, so an ask on a product already being
/// fetched waits for that fetch and then reads the store, and a dump is refused.
/// Always taken before the merge lock, never inside it.
fn fetch_lock(root: &Path, id: &str) -> Lock {
    shared_in(&FETCH_LOCKS, root, id)
}

/// Every series' [`Fetching`], per `(root, id)`.
static FETCHING: std::sync::LazyLock<Shared<Fetching>> = std::sync::LazyLock::new(Default::default);

/// A series' `(root, id)`.
type SeriesAt = (PathBuf, String);

/// One claim's pieces and the lock its serve holds until it returns.
type Claimed = (Vec<(i64, i64)>, Lock);

/// The vendor fetches in flight on one series: each claim's pieces and the lock its serve holds until it returns.
#[derive(Default)]
pub struct Fetching(
    std::sync::Mutex<Vec<Claimed>>,
    std::sync::atomic::AtomicU64,
    std::sync::atomic::AtomicU64,
);

impl Fetching {
    /// How many claims have ended: one ending between a look at the catalog and
    /// a claim means the look is stale, the piece it asks already held.
    pub fn ended(&self) -> u64 {
        self.1.load(std::sync::atomic::Ordering::Acquire)
    }

    /// How many claims found a fetch in flight over their pieces, each serve
    /// then waiting it out.
    pub fn refused(&self) -> u64 {
        self.2.load(std::sync::atomic::Ordering::Acquire)
    }

    /// Whether a claim is in flight.
    fn busy(&self) -> bool {
        !self
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .is_empty()
    }

    /// `pieces` claimed, or the lock of a claim in flight over any of them: awaiting it waits that fetch out.
    pub fn claim(self: &Arc<Self>, pieces: &[(i64, i64)]) -> Result<Claim, Lock> {
        let mut claims = self
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let shares = |held: &[(i64, i64)]| {
            held.iter()
                .any(|a| pieces.iter().any(|b| a.0 < b.1 && b.0 < a.1))
        };
        if let Some((_, busy)) = claims.iter().find(|(held, _)| shares(held)) {
            self.2.fetch_add(1, std::sync::atomic::Ordering::Release);
            return Err(busy.clone());
        }
        let lock = Lock::default();
        let held = lock.clone().try_lock_owned().expect("a new lock is free");
        claims.push((pieces.to_vec(), lock.clone()));
        Ok(Claim {
            of: self.clone(),
            lock,
            _held: held,
        })
    }
}

/// A claim on a series' pieces for its serve, given up when dropped, a
/// cancelled serve's included; what it wrote may still be queued.
pub struct Claim {
    of: Arc<Fetching>,
    lock: Lock,
    _held: tokio::sync::OwnedMutexGuard<()>,
}

impl Drop for Claim {
    fn drop(&mut self) {
        self.of
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .retain(|(_, lock)| !Arc::ptr_eq(lock, &self.lock));
        (self.of.1).fetch_add(1, std::sync::atomic::Ordering::Release);
    }
}

/// One piece of a bars series to write: its rows, all inside `piece`, when
/// they were fetched, and the vendor's dataset and tier.
pub struct Piece {
    series: Series,
    batch: RecordBatch,
    piece: (i64, i64),
    /// What this write newly answers: its whole piece where it has rows,
    /// unless [`Self::adding`] says.
    added: Option<(i64, i64)>,
    fetched_at_utc: i64,
    vendor_dataset: Option<String>,
    tier: Option<String>,
    /// Whether it drops what the series held first ([`Self::replacing`]).
    replace: bool,
}

impl Piece {
    /// # Errors
    /// A row outside `piece`, or one no store column holds.
    pub fn new(
        series: Series,
        rows: &[OHLCV],
        piece: (i64, i64),
        fetched_at_utc: i64,
        vendor_dataset: Option<String>,
        tier: Option<String>,
    ) -> Result<Self, String> {
        let id = series_id(&series);
        if rows
            .iter()
            .any(|bar| !(piece.0..piece.1).contains(&bar.time))
        {
            return Err(format!("{id}: a row outside the piece the write holds"));
        }
        Ok(Self {
            batch: bars::batch(&id, rows)?,
            added: (!rows.is_empty()).then_some(piece),
            series,
            piece,
            fetched_at_utc,
            vendor_dataset,
            tier,
            replace: false,
        })
    }

    /// This write dropping what the series held first: its `held` becomes
    /// the piece.
    #[must_use]
    pub fn replacing(self) -> Self {
        Self {
            replace: true,
            ..self
        }
    }

    /// This write newly answering only from the first of `rows` through the
    /// end of the last's bar: a fetch's overlap adds nothing.
    #[must_use]
    pub fn adding(self, rows: &[OHLCV]) -> Self {
        let times = || rows.iter().map(|bar| bar.time);
        let added = times().min().zip(times().max());
        Self {
            added: added
                .map(|(first, last)| (first, last + self.series.interval.timeframe().seconds())),
            ..self
        }
    }

    /// The free pull a write of this piece logs where no vendor call stands
    /// behind it ([`Store::behind`]).
    fn pull<'a>(&self, id: &'a str) -> PullAsk<'a> {
        let series = &self.series;
        PullAsk {
            at_utc: self.fetched_at_utc,
            provider: series.provider.wire(),
            product: "bars",
            dataset: id,
            ask: json!({
            "local": true,
            "symbol": series.symbol.to_uppercase(),
            "class": series.class.wire(),
            "interval": series.interval.wire(),
            "adjustment": taji_brokerage::adjustment_word(series.adjustment),
            "session": series.session.wire(),
            "from": self.piece.0,
            "to": self.piece.1,
            "vendor_dataset": self.vendor_dataset,
            "tier": self.tier,
            }),
            cost_usd: Decimal::ZERO,
        }
    }

    /// `old`, the series' ledger row (`None` where it is absent), with this
    /// piece written over what it holds in `[piece)`: the piece added to its
    /// spans in the piece's session (a daily series' always regular; an
    /// empty piece adds nothing), holding `rows` rows; a replacing piece drops
    /// what was held first. Read in the piece's session; `old`'s fetches, this
    /// piece's pull not among them ([`Store::pulled`]). What [`Store::extend`]
    /// commits.
    ///
    /// # Errors
    /// A symbol no request spells.
    pub fn over(&self, old: Option<&Provenance>, rows: usize) -> Result<Provenance, String> {
        let (series, piece, replace) = (&self.series, self.piece, self.replace);
        let session = if !series.interval.is_intraday() {
            EquitySession::Regular
        } else {
            series.session
        };
        let mut sessions: Vec<(EquitySession, i64, i64)> = match old {
            Some(old) if !replace => old.sessions().to_vec(),
            _ => Vec::new(),
        };
        if piece.0 < piece.1 {
            let mine: Vec<(i64, i64)> = sessions
                .iter()
                .filter(|s| s.0 == session)
                .map(|s| (s.1, s.2))
                .collect();
            sessions.retain(|s| s.0 != session);
            sessions.extend(
                union(&mine, piece)
                    .into_iter()
                    .map(|(from, to)| (session, from, to)),
            );
            sessions.sort_by_key(|s| (s.1, s.2));
        }
        let hull = sessions
            .iter()
            .map(|s| s.1)
            .min()
            .zip(sessions.iter().map(|s| s.2).max())
            .unwrap_or((piece.0, piece.0 + 1));
        let request = DataRequest::spanning(
            &Subject::of_row(series.class, &series.symbol)?,
            series.interval,
            hull.0,
            hull.1,
            series.adjustment,
        )?;
        Ok(Provenance {
            id: series_id(series),
            origin: Origin::Provider {
                request,
                provider: series.provider,
                held: Vec::new(),
                sessions,
                vendor_dataset: self.vendor_dataset.clone(),
                tier: self.tier.clone(),
                fetches: old.map(|old| old.fetches().to_vec()).unwrap_or_default(),
            },
            fetched_at_utc: self.fetched_at_utc,
            cost_usd: old.map_or(Decimal::ZERO, |old| old.cost_usd),
            rows,
            desk_id: String::new(),
        }
        .view(session))
    }
}

/// `write`'s rows over what was held in its `[piece)` (everything when it
/// replaces), inside the caller's transaction: the rows the series ends up with.
fn piece_rows(c: &duckdb::Connection, write: &Piece) -> Result<usize, String> {
    let replace = write.replace;
    let id = series_id(&write.series);
    #[cfg(test)]
    if FAILING
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .contains(&id)
    {
        return Err(format!("{id}: failed by a test"));
    }
    let (dataset, table) = (
        layout::dataset_id(&id),
        layout::bars_table(write.series.interval),
    );
    if replace {
        c.execute(&format!("DELETE FROM {table} WHERE dataset = ?"), [dataset])
    } else {
        c.execute(
            &format!("DELETE FROM {table} WHERE dataset = ? AND t >= ? AND t < ?"),
            duckdb::params![dataset, write.piece.0, write.piece.1],
        )
    }
    .map_err(|e| e.to_string())?;
    db::append(c, table, write.batch.clone())?;
    let rows: i64 = c
        .query_row(
            &format!("SELECT count(*) FROM {table} WHERE dataset = ?"),
            [dataset],
            |r| r.get(0),
        )
        .map_err(|e| e.to_string())?;
    Ok(rows.try_into().unwrap_or_default())
}

/// `write`'s catalog row, holding `rows` rows, inside the caller's transaction.
fn piece_catalog(
    c: &rusqlite::Connection,
    write: &Piece,
    rows: usize,
) -> Result<Provenance, String> {
    let id = layout::dataset_id(&series_id(&write.series));
    let old = catalog::load(c, catalog::Which::Id(id))?.into_iter().next();
    let provenance = write.over(old.as_ref(), rows)?;
    catalog::put(c, "bars", &provenance, None)?;
    Ok(provenance)
}

/// The series whose bars writes a test fails.
#[cfg(test)]
pub(crate) static FAILING: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());

#[cfg(test)]
thread_local! {
    /// The [`Store::find`]s made on this thread: a test counts a serve's.
    pub(crate) static FINDS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    /// Run once by the next [`Store::find_over`] between its queue and catalog
    /// reads: a test lands a write there. Test-only, so release has no hook.
    pub(crate) static BETWEEN_READS: std::cell::RefCell<Option<Box<dyn FnOnce()>>> =
        const { std::cell::RefCell::new(None) };
}

impl Store {
    /// `series`' merge lock: see [`merge_lock`].
    #[must_use]
    pub fn series_lock(&self, series: &Series) -> Lock {
        merge_lock(&self.root, &series_id(series))
    }

    /// `read` of this store on tokio's blocking pool, counted in
    /// [`Store::blocking_reads`] until it returns.
    ///
    /// # Errors
    /// The read's panic.
    pub async fn blocking<T: Send + 'static>(
        &self,
        read: impl FnOnce(Store) -> T + Send + 'static,
    ) -> Result<T, tokio::task::JoinError> {
        struct Counted(Arc<std::sync::atomic::AtomicUsize>);
        impl Drop for Counted {
            fn drop(&mut self) {
                self.0.fetch_sub(1, std::sync::atomic::Ordering::Release);
            }
        }
        self.blocking
            .fetch_add(1, std::sync::atomic::Ordering::Release);
        let (counted, store) = (Counted(self.blocking.clone()), self.clone());
        tokio::task::spawn_blocking(move || {
            let _counted = counted;
            read(store)
        })
        .await
    }

    /// How many [`Store::blocking`] reads have not returned: a test on a
    /// paused clock waits for none before it moves the clock on.
    #[must_use]
    pub fn blocking_reads(&self) -> usize {
        self.blocking.load(std::sync::atomic::Ordering::Acquire)
    }

    /// `series`' fetches in flight: see [`Fetching`].
    #[must_use]
    pub fn fetching(&self, series: &Series) -> Arc<Fetching> {
        shared_in(&FETCHING, &self.root, &series_id(series))
    }

    /// `key`'s fetch lock: see [`fetch_lock`].
    #[must_use]
    pub fn product_fetch_lock(&self, key: &ProductKey) -> Lock {
        fetch_lock(&self.root, &product_id(key))
    }

    /// The store at `root`.
    #[must_use]
    pub fn new(root: PathBuf) -> Self {
        #[cfg(not(any(test, feature = "test-support")))]
        let handle = db::root(&root);
        #[cfg(any(test, feature = "test-support"))]
        let handle = db::root(&root, None);
        Self {
            root,
            landed: None,
            buyer: None,
            handle,
            written: Arc::default(),
            flow: Arc::default(),
            blocking: Arc::default(),
        }
    }

    /// A store under a new directory in the temp dir, removed once nothing
    /// holds it.
    ///
    /// # Panics
    /// When the temp dir refuses a new directory.
    #[cfg(any(test, feature = "test-support"))]
    #[must_use]
    pub fn temp() -> Self {
        let dir = (tempfile::Builder::new().prefix("taji-hub-").tempdir())
            .expect("a temp dir")
            .keep();
        let root = dir.join("datasets");
        Self {
            handle: db::root(&root, Some(dir)),
            root,
            landed: None,
            buyer: None,
            written: Arc::default(),
            flow: Arc::default(),
            blocking: Arc::default(),
        }
    }

    /// The kernel's, at [`root`].
    #[must_use]
    pub fn open() -> Self {
        Self::new(root())
    }

    /// This process's in-memory store: its database never a file.
    #[must_use]
    pub fn memory() -> Self {
        Self::new(db::memory_root())
    }

    /// An in-memory store of its own, gone with its last hold: a test's that
    /// builds many stores, each a file's open, writes and close otherwise.
    #[cfg(any(test, feature = "test-support"))]
    #[must_use]
    pub fn own_memory() -> Self {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        Self::new(db::memory_root().join(format!("own-{n}")))
    }

    /// The bytes the store's files take on disk (`taji.duckdb`, `catalog.db`,
    /// `pulls.db`, each with its log), `0` in memory.
    #[must_use]
    pub fn disk_bytes(&self) -> u64 {
        if db::in_memory(&self.root) {
            return 0;
        }
        let Ok(entries) = std::fs::read_dir(&self.root) else {
            return 0;
        };
        const FILES: [&str; 3] = [db::FILE, catalog::FILE, pulls::FILE];
        entries
            .flatten()
            .filter(|entry| {
                entry.file_name().to_str().is_some_and(|name| {
                    FILES.iter().any(|&base| {
                        name == base
                            || name
                                .strip_prefix(base)
                                .is_some_and(|rest| rest.starts_with('.') || rest.starts_with('-'))
                    })
                })
            })
            .filter_map(|entry| entry.metadata().ok())
            .filter(std::fs::Metadata::is_file)
            .map(|meta| meta.len())
            .sum()
    }

    /// Opens the database, its file held while this store or a clone lives.
    ///
    /// # Errors
    /// [`Open::Held`] where another process holds it.
    pub fn connect(&self) -> Result<(), Open> {
        db::conn(&self.root).map(drop)
    }

    /// `flow.db` beside the store's files, opened under their lock on first ask and
    /// held while this store or a clone lives; one open per root.
    ///
    /// # Errors
    /// The store's open's words, or the flow store's.
    pub fn flow(&self) -> Result<Arc<Flow>, String> {
        let mut slot = self
            .flow
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(flow) = slot.as_ref() {
            return Ok(flow.clone());
        }
        self.connect().map_err(|e| e.to_string())?;
        let flow = if db::in_memory(&self.root) {
            let name = db::memdb(&self.root, flow_db::FILE);
            flow_db::shared(&self.root, self.root == db::memory_root(), || {
                Flow::named(&name)
            })
        } else {
            let key = dunce::canonicalize(&self.root)
                .map_err(|e| format!("{}: {e}", self.root.display()))?;
            flow_db::shared(&key, false, || Flow::open(&key))
        }?;
        *slot = Some(flow.clone());
        Ok(flow)
    }

    /// Each file's log written into it, as each does on its own once the log
    /// grows: what a measure of the file's size, or a copy of it, waits for.
    ///
    /// # Errors
    /// The store's words.
    pub fn checkpoint(&self) -> Result<(), String> {
        // Refused in a transaction holding changes: behind another write it
        // fails the batch, and runs again alone.
        db::write_sync_touching(
            &self.root,
            db::Touches::None,
            db::Applying::default(),
            |c| c.execute_batch("CHECKPOINT").map_err(|e| e.to_string()),
            |_, ()| Ok(()),
        )?;
        db::pulls(&self.root)
            .map_err(|e| e.to_string())?
            .checkpoint()?;
        db::catalog(&self.root)
            .map_err(|e| e.to_string())?
            .read(|c| {
                c.execute_batch("PRAGMA wal_checkpoint(TRUNCATE)")
                    .map_err(|e| e.to_string())
            })
    }

    /// Back once every write queued before this call has landed: a read that
    /// must see what a serve wrote behind it.
    ///
    /// # Errors
    /// The store's words.
    pub fn settled(&self) -> Result<(), String> {
        db::write_sync_touching(
            &self.root,
            db::Touches::None,
            db::Applying::default(),
            |_| Ok(()),
            |_, ()| Ok(()),
        )
    }

    /// A [`Window`] from the writes ended now.
    ///
    /// # Errors
    /// The store's words.
    pub fn window(&self) -> Result<Window, String> {
        let held = db::held(&self.root).map_err(|e| e.to_string())?;
        let ended = held.ended.clone();
        let from = *ended.borrow();
        Ok(Window { held, ended, from })
    }

    /// This store for one reader: its own [`Landed`], or this one's where it
    /// has one already.
    #[must_use]
    pub fn landing(&self) -> Self {
        Self {
            root: self.root.clone(),
            landed: Some(self.landed.clone().unwrap_or_default()),
            buyer: self.buyer.clone(),
            handle: self.handle.clone(),
            written: self.written.clone(),
            flow: self.flow.clone(),
            blocking: self.blocking.clone(),
        }
    }

    /// A free fetch whose writes join this store's [`Landed`].
    #[must_use]
    pub fn paid(&self) -> Paid {
        Paid {
            cost_usd: Decimal::ZERO,
            reserved: None,
            landed: self.landed.clone(),
            buyer: None,
        }
    }

    /// This store read through `paid`'s [`Landed`], its pulls naming `paid`'s buyer.
    #[must_use]
    pub fn landing_of(&self, paid: &Paid) -> Self {
        Self {
            landed: paid.landed.clone(),
            ..self.buying(paid.buyer.as_ref())
        }
    }

    /// This store, its pulls naming `buyer`.
    #[must_use]
    pub fn buying(&self, buyer: Option<&Buyer>) -> Self {
        Self {
            buyer: buyer.cloned(),
            ..self.clone()
        }
    }

    /// The pieces of the series `id` this reader queued and has not landed.
    fn landed_of(&self, id: &str) -> Vec<Arc<Piece>> {
        self.landed.as_ref().map_or_else(Vec::new, |l| l.of(id))
    }

    /// What a write of `ask.dataset` over `span` takes in: the pulls ended on it
    /// and not yet applied; with none the vendor answered, a free one logged, so
    /// the dataset's newest fetch and vendor words stay the log's.
    fn behind(
        &self,
        ask: &PullAsk<'_>,
        span: Option<(i64, i64)>,
        rows: usize,
    ) -> Result<db::Applying, String> {
        self.logged(ask, span, rows, None)
    }

    /// [`Self::behind`], where `run` (a push of a plugin's own product over that
    /// span) grows the dataset's newest free pull ([`pulls::Pulls::extended`])
    /// rather than log one; the grown pull is applied already.
    fn logged(
        &self,
        ask: &PullAsk<'_>,
        span: Option<(i64, i64)>,
        rows: usize,
        run: Option<(i64, i64)>,
    ) -> Result<db::Applying, String> {
        let dataset = layout::dataset_id(ask.dataset);
        let (mut pulls, answered) = self.waiting(dataset, span)?;
        if !answered {
            let log = db::pulls(&self.root).map_err(|e| e.to_string())?;
            let grown = match run {
                Some(run) => log.extended(ask, run, rows)?,
                None => None,
            };
            if grown.is_none() {
                pulls.push(log.local(ask, rows, self.buyer.as_ref())?);
            }
        }
        Ok(db::Applying { dataset, pulls })
    }

    /// `dataset`'s pulls ended over `span` and not yet applied, and whether the
    /// vendor answered any.
    fn waiting(&self, dataset: i64, span: Option<(i64, i64)>) -> Result<(Vec<i64>, bool), String> {
        let ended = db::pulls(&self.root)
            .map_err(|e| e.to_string())?
            .ended(dataset, span)?;
        let held = db::catalog(&self.root).map_err(|e| e.to_string())?;
        let mut waiting = Vec::new();
        let mut answered = false;
        for (pull, ok) in ended {
            if !held.read(|c| catalog::is_applied(c, pull))? {
                waiting.push(pull);
                answered |= ok;
            }
        }
        Ok((waiting, answered))
    }

    /// `dataset`'s ended pulls taken in with no write of their own: a build that
    /// wrote its rows as it ran, or (`why`) an answer that stores nothing.
    pub(in crate::hub) fn taken_in(&self, dataset: &str, why: Option<&str>) {
        let dataset = layout::dataset_id(dataset);
        let why = why.map(str::to_string);
        let queued = self.waiting(dataset, None).and_then(|(pulls, _)| {
            // Its catalog half moves the dataset's version.
            db::write_touching(
                &self.root,
                db::Touches::Some(vec![dataset]),
                db::Applying::default(),
                |_| Ok(()),
                move |c, ()| {
                    for pull in &pulls {
                        catalog::mark_applied(c, *pull, dataset, why.as_deref())?;
                    }
                    Ok(())
                },
                move |taken| {
                    if let Err(why) = taken {
                        log::warn!("store: pulls of {dataset} not written: {why}");
                    }
                },
            )
        });
        if let Err(why) = queued {
            log::warn!("pulls: {dataset} not taken in ({why})");
        }
    }

    /// Whether `symbol` is a sim symbol: its bars are the synthetic provider's.
    /// Asked on every data call, so answered once per symbol until a
    /// synthetic write ([`forget_sims`]).
    #[must_use]
    pub fn synthetic(&self, symbol: &str) -> bool {
        let key = (self.root.clone(), symbol.to_uppercase());
        if let Some(sim) = lock(&SIMS).1.get(&key) {
            return *sim;
        }
        let asked_at = lock(&SIMS).0;
        let symbol = key.1.clone();
        let Ok(sim) = db::catalog(&self.root)
            .map_err(|e| e.to_string())
            .and_then(|held| {
                held.read(|c| {
                    c.prepare_cached(
                        "SELECT 1 FROM bars WHERE provider = 'synthetic' AND symbol = ?",
                    )
                    .and_then(|mut sim| sim.exists([&symbol]))
                    .map_err(|e| e.to_string())
                })
            })
        else {
            return false;
        };
        let mut sims = lock(&SIMS);
        // A synthetic write landed while this read ran: its answer may predate it.
        if sims.0 == asked_at {
            sims.1.insert(key, sim);
        }
        sim
    }

    /// The series for `(symbol, interval, adjustment)` off `provider`, or — with
    /// no provider named — whichever provider's series reaches furthest (then
    /// the newest fetch), so an ask that named none takes the longest history
    /// this device holds; read in `session` ([`Provenance::view`]). Only what
    /// it holds in `session` counts, for the rank and for being found at all,
    /// and what it holds in that session itself or a wider one
    /// ([`Provenance::own`]) ranks first: a narrower session's minutes do not
    /// answer the whole view.
    #[must_use]
    pub fn find(
        &self,
        symbol: &str,
        interval: Interval,
        adjustment: Adjustment,
        provider: Option<ProviderId>,
        session: EquitySession,
    ) -> Option<Provenance> {
        self.find_over(symbol, interval, adjustment, provider, session, None)
    }

    /// [`Self::find`], its fetches only those reaching into `span`: a read
    /// takes the pulls its span needs, not every one the series ever made.
    #[must_use]
    pub fn find_over(
        &self,
        symbol: &str,
        interval: Interval,
        adjustment: Adjustment,
        provider: Option<ProviderId>,
        session: EquitySession,
        span: Option<(i64, i64)>,
    ) -> Option<Provenance> {
        let symbol = symbol.to_uppercase();
        let sql = "SELECT DISTINCT provider FROM bars \
                   WHERE symbol = ? AND interval = ? AND adjustment = ?";
        let (word, basis) = (interval.wire(), taji_brokerage::adjustment_word(adjustment));
        #[cfg(test)]
        FINDS.with(|finds| finds.set(finds.get() + 1));
        // Taken before the catalog is read: a piece committing between the two
        // would be in neither, read the other way round.
        let queued: Vec<ProviderId> = self.landed.as_ref().map_or_else(Vec::new, |landed| {
            (landed.held().iter().map(|p| &p.series))
                .filter(|s| s.symbol == symbol && s.interval == interval)
                .filter(|s| s.adjustment == adjustment)
                .map(|s| s.provider)
                .collect()
        });
        #[cfg(test)]
        if let Some(between) = BETWEEN_READS.with(|hook| hook.borrow_mut().take()) {
            between();
        }
        let stored: Vec<String> = db::catalog(&self.root)
            .map_err(|e| e.to_string())
            .and_then(|held| {
                held.read(|c| {
                    let mut statement = c.prepare_cached(sql).map_err(|e| e.to_string())?;
                    let rows = statement
                        .query_map([symbol.as_str(), word, basis], |r| r.get(0))
                        .map_err(|e| e.to_string())?;
                    rows.collect::<Result<_, _>>().map_err(|e| e.to_string())
                })
            })
            .unwrap_or_else(|why| {
                log::warn!("datasets: {} ({why})", self.root.display());
                Vec::new()
            });
        let mut providers: Vec<ProviderId> = (stored.iter())
            .filter_map(|p| catalog::stored(p))
            .chain(queued)
            .collect();
        providers.retain(|p| provider.is_none_or(|named| named == *p));
        providers.sort_unstable_by_key(|p| p.wire());
        providers.dedup();
        // Only what is held in `session` counts; the furthest reach of its own
        // spans wins, then of every one, then the newest fetch, then the id.
        providers
            .into_iter()
            .filter_map(|p| {
                let id = layout::bars_id(p, &symbol, interval, adjustment);
                let found = self.find_id_over(&id, span)?;
                // A future's intraday series is one tape, whole in every view.
                let class = found.request().and_then(|r| r.item.class());
                let tape = class.map_or(session, |c| session.tape(c, interval.timeframe()));
                let found = found.view(tape);
                let reach = found.held().last()?.1;
                let own = found.own().last().map(|span| span.1);
                let rank = (own, reach, found.fetched_at_utc, std::cmp::Reverse(id));
                Some((rank, found))
            })
            .max_by(|a, b| a.0.cmp(&b.0))
            .map(|(_, found)| found)
    }

    /// The series `id` as the catalog holds it, with this reader's own queued
    /// pieces of it laid over in the order queued.
    #[must_use]
    pub fn find_id(&self, id: &str) -> Option<Provenance> {
        self.find_id_over(id, None)
    }

    /// [`Self::find_id`], its fetches only those reaching into `span`.
    #[must_use]
    pub fn find_id_over(&self, id: &str, span: Option<(i64, i64)>) -> Option<Provenance> {
        // Taken before the catalog is read: a piece landing in between is
        // laid over itself, which changes nothing.
        let landed = self.landed_of(id);
        let mut p = layout::find_over(&self.root, id, span);
        if landed.is_empty() {
            return p;
        }
        for piece in &landed {
            let rows = piece.batch.num_rows();
            // Display only: what the writer counts is not known until it lands.
            let rows = match &p {
                Some(p) if !piece.replace => p.rows,
                _ => rows,
            };
            p = Some(
                piece
                    .over(p.as_ref(), rows)
                    .map_err(|why| log::warn!("datasets: {id} ({why})"))
                    .ok()?,
            );
        }
        let mut p = p?;
        pulled(&self.root, &mut p, span);
        Some(p)
    }

    /// `p`'s rows over `[from, to)`: [`bars::read`].
    ///
    /// # Errors
    /// The store's words, or a provenance that is not a provider's.
    pub fn read(
        &self,
        p: &Provenance,
        timeframe: Timeframe,
        from: i64,
        to: i64,
    ) -> Result<Vec<OHLCV>, String> {
        bars::read(&self.root, p, timeframe, from, to, &self.landed_of(&p.id))
    }

    /// [`bars::read_page`].
    ///
    /// # Errors
    /// As [`Store::read`].
    pub fn read_page(
        &self,
        p: &Provenance,
        timeframe: Timeframe,
        from: i64,
        to: i64,
        limit: usize,
    ) -> Result<Vec<OHLCV>, String> {
        bars::read_page(
            &self.root,
            p,
            timeframe,
            from,
            to,
            limit,
            &self.landed_of(&p.id),
        )
    }

    /// [`bars::read_tail`].
    ///
    /// # Errors
    /// As [`Store::read`].
    pub fn read_tail(
        &self,
        p: &Provenance,
        timeframe: Timeframe,
        to: i64,
        n: usize,
    ) -> Result<Vec<OHLCV>, String> {
        bars::read_tail(&self.root, p, timeframe, to, n, &self.landed_of(&p.id))
    }

    /// [`bars::read_all`].
    ///
    /// # Errors
    /// As [`Store::read`].
    pub fn read_all(&self, p: &Provenance, from: i64, to: i64) -> Result<Vec<OHLCV>, String> {
        bars::read_all(&self.root, p, from, to, &self.landed_of(&p.id))
    }

    /// `write` queued: its rows over what its series holds in `[piece)`
    /// (everything where it replaces), the piece added to its `held` in its
    /// session (a daily series' always regular; an empty piece adds nothing),
    /// one transaction behind the writes queued before it. Until it commits,
    /// this store's reads see it through its [`Landed`].
    ///
    /// # Errors
    /// The store's words, the write unqueued.
    pub fn extend(&self, write: Piece) -> Result<(), String> {
        let synthetic = write.series.provider == ProviderId::SYNTHETIC;
        let id = series_id(&write.series);
        let applying = self.behind(&write.pull(&id), Some(write.piece), write.batch.num_rows())?;
        self.log_added(&id, write.added)?;
        if write.replace
            && let Some(newest) = applying.pulls.iter().max()
        {
            db::pulls(&self.root)
                .map_err(|e| e.to_string())?
                .replaced(*newest)?;
        }
        let write = Arc::new(write);
        if let Some(landed) = &self.landed {
            landed.push(write.clone());
        }
        let (rows_of, catalog_of, ended) = (write.clone(), write.clone(), write.clone());
        let (landed, root) = (self.landed.clone(), self.root.clone());
        let queued = db::write_touching(
            &self.root,
            db::Touches::Some(vec![layout::dataset_id(&id)]),
            applying,
            move |c| piece_rows(c, &rows_of),
            move |c, rows| piece_catalog(c, &catalog_of, *rows).map(drop),
            move |written| {
                if let Some(landed) = &landed {
                    landed.remove(&ended);
                }
                if let Err(why) = written {
                    log::warn!("store: {id} not written: {why}");
                    // Logged answered when queued: a read fetches it again.
                    if let Some(added) = ended.added {
                        let unadded = db::pulls(&root)
                            .map_err(|e| e.to_string())
                            .and_then(|pulls| pulls.unadd(layout::dataset_id(&id), added));
                        if let Err(why) = unadded {
                            log::warn!("pulls: {id} ({why})");
                        }
                    }
                }
                if synthetic {
                    forget_sims();
                }
            },
        );
        if queued.is_err()
            && let Some(landed) = &self.landed
        {
            landed.remove(&write);
        }
        queued
    }

    fn log_added(&self, id: &str, added: Option<(i64, i64)>) -> Result<(), String> {
        let Some(added) = added else {
            return Ok(());
        };
        db::pulls(&self.root)
            .map_err(|e| e.to_string())?
            .add(layout::dataset_id(id), added)
    }

    /// Every span of the series `id` a write newly answered with rows, sorted
    /// and disjoint ([`pulls::Pulls::add`]); none, with a warning, where the
    /// log does not read.
    #[must_use]
    pub fn added(&self, id: &str) -> Vec<(i64, i64)> {
        db::pulls(&self.root)
            .map_err(|e| e.to_string())
            .and_then(|pulls| pulls.added(layout::dataset_id(id)))
            .unwrap_or_else(|why| {
                log::warn!("pulls: {id} ({why})");
                Vec::new()
            })
    }

    /// `span` of the series `id` lost to another member's rows: a composed
    /// read asks it again ([`pulls::Pulls::hedge`]).
    ///
    /// # Errors
    /// The log's words.
    pub fn hedge(&self, id: &str, span: (i64, i64)) -> Result<(), String> {
        db::pulls(&self.root)
            .map_err(|e| e.to_string())?
            .hedge(layout::dataset_id(id), span)
    }

    /// Every span of the series `id` lost to another member's rows, sorted and
    /// disjoint; none, with a warning, where the log does not read.
    #[must_use]
    pub fn hedged(&self, id: &str) -> Vec<(i64, i64)> {
        db::pulls(&self.root)
            .map_err(|e| e.to_string())
            .and_then(|pulls| pulls.hedged(layout::dataset_id(id)))
            .unwrap_or_else(|why| {
                log::warn!("pulls: {id} ({why})");
                Vec::new()
            })
    }

    /// The series `id`'s lost spans less `span`, asked again.
    ///
    /// # Errors
    /// The log's words.
    pub fn unhedge(&self, id: &str, span: (i64, i64)) -> Result<(), String> {
        db::pulls(&self.root)
            .map_err(|e| e.to_string())?
            .unhedge(layout::dataset_id(id), span)
    }

    /// `p`'s fetches and their cost as its pulls stand now.
    pub fn pulled(&self, p: &mut Provenance) {
        pulled(&self.root, p, None);
    }

    /// The newest kept answer to exactly `ask` no parser has read.
    ///
    /// # Errors
    /// The log's words.
    pub(in crate::hub) fn unparsed(
        &self,
        ask: &PullAsk<'_>,
    ) -> Result<Option<pulls::Unparsed>, String> {
        db::pulls(&self.root)
            .map_err(|e| e.to_string())?
            .unparsed(layout::dataset_id(ask.dataset), &ask.ask)
    }

    /// The kept answer of pull `id` read at last, into `rows` rows.
    pub(in crate::hub) fn parsed(&self, id: i64, rows: usize) {
        match db::pulls(&self.root) {
            Ok(log) => log.parsed(id, rows),
            Err(why) => log::warn!("pulls: {id} not marked parsed: {why}"),
        }
    }

    /// A pull begun: `pending` in the log, committed.
    ///
    /// # Errors
    /// The log's words: the vendor is not to be asked.
    pub fn pull(&self, ask: &PullAsk<'_>) -> Result<Pull, String> {
        self.pull_held(ask, None)
    }

    /// [`Self::pull`], its cost taken off `held` in the same step.
    ///
    /// # Errors
    /// The log's words: the vendor is not to be asked.
    pub fn pull_held(&self, ask: &PullAsk<'_>, held: Option<&Reservation>) -> Result<Pull, String> {
        let pulls = db::pulls(&self.root).map_err(|e| e.to_string())?;
        Pull::begin(pulls, ask, held, self.buyer.as_ref())
    }

    /// What every pull cost.
    #[must_use]
    pub fn spend(&self) -> Decimal {
        db::pulls(&self.root)
            .map(|pulls| pulls.spend())
            .unwrap_or_else(|why| {
                log::warn!("spend: {} ({why})", self.root.display());
                Decimal::ZERO
            })
    }

    /// What every pull naming `plugin` cost.
    #[must_use]
    pub fn spend_of(&self, plugin: &str) -> Decimal {
        db::pulls(&self.root)
            .map(|pulls| pulls.spend_of(plugin))
            .unwrap_or_else(|why| {
                log::warn!("spend: {} ({why})", self.root.display());
                Decimal::ZERO
            })
    }

    /// What every pull cost and every gated buy holds; where `cost_usd` more
    /// stays within `ceiling` and, for `plugin`'s buy, within its own ceiling
    /// over what its pulls cost and its buys hold, `Ok` with `cost_usd`
    /// reserved against both in the same step, unless `quote` or nothing to
    /// pay. `Err` the refusal. A log that will not open refuses every buy that
    /// would reserve, for none could be logged; a `quote` or nothing to pay
    /// reads $0.
    pub fn reserve(
        &self,
        cost_usd: Decimal,
        ceiling: Decimal,
        quote: bool,
        plugin: Option<(&str, Decimal)>,
    ) -> Result<(Decimal, Option<Arc<Reservation>>), Declined> {
        match db::pulls(&self.root) {
            Ok(pulls) => pulls.reserve(cost_usd, ceiling, quote, plugin),
            Err(why) => {
                log::warn!("spend: {} ({why})", self.root.display());
                if quote || cost_usd.is_zero() {
                    Ok((Decimal::ZERO, None))
                } else {
                    Err(Declined::LogDown(why.to_string()))
                }
            }
        }
    }
}

/// Why [`Store::reserve`] refused a buy.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Declined {
    /// That spend and the buy would pass the ceiling.
    Over(Decimal),
    /// The buying plugin's spend and holds, which with the buy would pass its own ceiling.
    Plugin(Decimal),
    /// The spend log would not open or read, so a buy could not be logged: its words.
    LogDown(String),
}

/// Whether `class`'s tape in `session` is cut to it: an equity's but in
/// `24h`, a future's to its RTH in `Regular`, an index's to its one session
/// (to 16:10 ET), an option's to its regular one (by root and expiry) or its
/// `Extended` one (07:30 to 16:15 ET, an index option's 09:30 to 17:00).
/// Every other class's stays whole.
#[must_use]
pub fn cuts(class: InstrumentClass, session: EquitySession) -> bool {
    match class {
        InstrumentClass::Equity => session != EquitySession::H24,
        InstrumentClass::Future => session == EquitySession::Regular,
        InstrumentClass::Index | InstrumentClass::Option => true,
        _ => false,
    }
}

/// The `bars` of the `class` item `symbol` that open inside its `session`
/// on their own day ([`super::chart_session`]), where it [`cuts`].
#[must_use]
pub fn cut(
    bars: Vec<OHLCV>,
    symbol: &str,
    class: InstrumentClass,
    session: EquitySession,
) -> Vec<OHLCV> {
    if !cuts(class, session) {
        return bars;
    }
    // The day's bounds are held across its minutes: every read cuts by them.
    let mut day: Option<(i64, i64)> = None;
    bars.into_iter()
        .filter(|bar| {
            let inside = |span: Option<(i64, i64)>| {
                span.is_some_and(|(open, close)| (open..close).contains(&bar.time))
            };
            if !inside(day) {
                day = super::chart_session(symbol, class, session, bar.time);
            }
            inside(day)
        })
        .collect()
}

/// A range product's catalog row: the stored span, the newest fetch that
/// grew it, and, off [`Store::range`], its answered pulls.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Held {
    pub product: DataProduct,
    pub class: InstrumentClass,
    pub symbol: Option<String>,
    pub provider: ProviderId,
    pub from_utc: i64,
    pub to_utc: i64,
    pub fetched_at_utc: i64,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub fetches: Vec<Fetch>,
    pub session: EquitySession,
}

/// `news:alpaca:equity:AAPL:regular`; `-` where the product takes no symbol;
/// a now history appends `?<asked>`. The class stays in the id: a
/// symbol-less product exists once per class.
#[must_use]
pub fn product_id(key: &ProductKey) -> String {
    let id = format!(
        "{}:{}:{}:{}:{}",
        key.product.wire(),
        key.provider.wire(),
        key.class.wire(),
        key.symbol
            .as_deref()
            .map_or_else(|| "-".to_string(), str::to_uppercase),
        key.session.wire(),
    );
    match &key.asked {
        Some(words) => format!("{id}?{words}"),
        None => id,
    }
}

/// `key`'s key past the class: `<SYMBOL|->:<session>[?<asked>]`, an `events` row's
/// `symbol`.
pub(in crate::hub) fn key_tail(key: &ProductKey) -> String {
    let id = product_id(key);
    let skip = format!(
        "{}:{}:{}:",
        key.product.wire(),
        key.provider.wire(),
        key.class.wire()
    )
    .len();
    id[skip..].to_string()
}

/// The free pull a write of `key` logs where no vendor call stands behind it
/// ([`Store::behind`]).
fn range_pull<'a>(
    key: &ProductKey,
    id: &'a str,
    at_utc: i64,
    span: Option<(i64, i64)>,
) -> PullAsk<'a> {
    PullAsk {
        at_utc,
        provider: key.provider.wire(),
        product: key.product.wire(),
        dataset: id,
        ask: json!({
            "local": true,
            "tail": key_tail(key),
            "class": key.class.wire(),
            "from": span.map(|s| s.0),
            "to": span.map(|s| s.1),
        }),
        cost_usd: Decimal::ZERO,
    }
}

/// What a write's range grows beside its rows.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Grows {
    /// The span, where the range reaches it ([`catalog::grown`]).
    Span,
    /// The span, and the dataset's newest free pull where the range reaches it
    /// ([`Store::logged`]): a plugin's own product.
    Pull,
    /// The pull, and the span through the range across any gap: the tape, whose
    /// rows alone say which seconds were watched.
    Through,
}

impl Grows {
    fn of(key: &ProductKey) -> Self {
        if key.product.own().is_some() {
            Self::Pull
        } else {
            Self::Span
        }
    }
}

/// `key`'s rows in `[from, to)`, ascending by instant, then as written.
fn products_of(
    c: &duckdb::Connection,
    key: &ProductKey,
    from: i64,
    to: i64,
) -> Result<Vec<(i64, String)>, String> {
    let mut statement = c
        .prepare(
            "SELECT ts_utc, \"row\" FROM products WHERE dataset = ? AND ts_utc >= ? \
             AND ts_utc < ? ORDER BY ts_utc, seq",
        )
        .map_err(|e| e.to_string())?;
    let rows = statement
        .query_map(
            duckdb::params![layout::dataset_id(&product_id(key)), from, to],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .map_err(|e| e.to_string())?;
    rows.map(|r| r.map_err(|e| e.to_string())).collect()
}

/// A trim's first instant kept, and each dataset's rows left.
type Trim = (i64, Vec<(i64, usize)>);

/// The rows of the datasets `within` (a comma list of ids) before the first
/// instant that keeps them at most `max` bytes, dropped: that instant and
/// each dataset's rows left, `None` where nothing was dropped.
fn trimmed(c: &duckdb::Connection, within: &str, max: u64) -> Result<Option<Trim>, String> {
    let words = |e: duckdb::Error| e.to_string();
    let mut sized = c
        .prepare(&format!(
            "SELECT ts_utc, sum(strlen(\"row\")) FROM products WHERE dataset IN ({within}) \
             GROUP BY ts_utc ORDER BY ts_utc DESC"
        ))
        .map_err(words)?;
    let instants = sized
        .query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i128>(1)?)))
        .map_err(words)?;
    let mut held: i128 = 0;
    let mut cut = None;
    for instant in instants {
        let (ts, bytes) = instant.map_err(words)?;
        held += bytes;
        if held > i128::from(max) {
            cut = Some(ts + 1);
            break;
        }
    }
    let Some(cut) = cut else {
        return Ok(None);
    };
    Ok(Some((cut, cut_before(c, within, cut)?)))
}

/// The rows of the datasets `within` (a comma list of ids) before `cut`
/// dropped; each dataset's rows left.
fn cut_before(c: &duckdb::Connection, within: &str, cut: i64) -> Result<Vec<(i64, usize)>, String> {
    let words = |e: duckdb::Error| e.to_string();
    c.execute(
        &format!("DELETE FROM products WHERE dataset IN ({within}) AND ts_utc < ?"),
        [cut],
    )
    .map_err(words)?;
    let mut counted = c
        .prepare(&format!(
            "SELECT dataset, count(*) FROM products WHERE dataset IN ({within}) GROUP BY dataset"
        ))
        .map_err(words)?;
    counted
        .query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, usize>(1)?)))
        .map_err(words)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(words)
}

/// A core product's `rows` in its dataset's order (`ts_utc`, then the row's
/// `timestamp_ns` where it carries one, then its text), each held once.
fn ordered(rows: &mut Vec<(i64, String)>) {
    rows.sort_by_cached_key(|(ts, row)| {
        let ns = serde_json::from_str::<Value>(row)
            .ok()
            .and_then(|row| row["timestamp_ns"].as_i64());
        (*ts, ns, row.clone())
    });
    rows.dedup();
}

/// A plugin's own product's rows in its order: `ts_utc`, then `ts_ms` where
/// the row carries one; a stable sort, so arrival breaks a tie.
fn in_instant_order(rows: &mut [(i64, String)]) {
    rows.sort_by_cached_key(|(ts, row)| {
        let ms = serde_json::from_str::<Value>(row)
            .ok()
            .and_then(|row| row["ts_ms"].as_i64());
        (*ts, ms)
    });
}

/// `held` (as stored) and `incoming`, a plugin product's: each incoming row
/// identical to a held one restates it, once per held copy, so a re-answered
/// span never doubles; every other incoming row is a row of its own.
fn joined(held: Vec<(i64, String)>, incoming: Vec<(i64, String)>) -> Vec<(i64, String)> {
    let fresh: Vec<_> = {
        let mut copies: std::collections::HashMap<&str, usize> = std::collections::HashMap::new();
        for (_, row) in &held {
            *copies.entry(row).or_default() += 1;
        }
        incoming
            .into_iter()
            .filter(|(_, row)| match copies.get_mut(row.as_str()) {
                Some(n) if *n > 0 => {
                    *n -= 1;
                    false
                }
                _ => true,
            })
            .collect()
    };
    let mut all = held;
    all.extend(fresh);
    all
}

/// [`range_rows_as`] of a restating write.
fn range_rows(
    c: &duckdb::Connection,
    key: &ProductKey,
    rows: &[(i64, String)],
) -> Result<usize, String> {
    range_rows_as(c, key, rows, true)
}

/// `rows` joined to what `key` holds over their instants, a write's rows; how many
/// it then holds. Rows outside `rows`' first and last instant stay as they were,
/// so a `seq` orders only the rows of one instant: it counts within the instant,
/// whatever window wrote it. Rows all past the newest held append, so a push
/// costs the same at any depth. A plugin product's `rows` restate held copies
/// only where `restate`.
fn range_rows_as(
    c: &duckdb::Connection,
    key: &ProductKey,
    rows: &[(i64, String)],
    restate: bool,
) -> Result<usize, String> {
    let dataset = layout::dataset_id(&product_id(key));
    let own = key.product.own().is_some();
    let order = |rows: &mut Vec<(i64, String)>| {
        if own {
            in_instant_order(rows);
        } else {
            ordered(rows);
        }
    };
    let mut rows = rows.to_vec();
    order(&mut rows);
    let (Some(first), Some(last)) = (rows.first().map(|r| r.0), rows.last().map(|r| r.0)) else {
        return held_rows(c, dataset);
    };
    let (newest, held) = c
        .query_row(
            "SELECT max(ts_utc), count(*) FROM products WHERE dataset = ?",
            [dataset],
            |r| Ok((r.get::<_, Option<i64>>(0)?, r.get::<_, i64>(1)?)),
        )
        .map_err(|e| e.to_string())?;
    if newest.is_none_or(|newest| first > newest) {
        put_rows(c, dataset, &rows)?;
        return Ok(usize::try_from(held).unwrap_or_default() + rows.len());
    }
    let last = last.saturating_add(1);
    let held_here = products_of(c, key, first, last)?;
    let mut union = if own && restate {
        joined(held_here, rows)
    } else {
        let mut union = held_here;
        union.extend(rows);
        union
    };
    order(&mut union);
    c.execute(
        "DELETE FROM products WHERE dataset = ? AND ts_utc >= ? AND ts_utc < ?",
        duckdb::params![dataset, first, last],
    )
    .map_err(|e| e.to_string())?;
    put_rows(c, dataset, &union)?;
    held_rows(c, dataset)
}

/// `rows` added to `dataset`, in order, `seq` counting within each instant.
fn put_rows(c: &duckdb::Connection, dataset: i64, rows: &[(i64, String)]) -> Result<(), String> {
    db::append(
        c,
        "products",
        RecordBatch::try_from_iter([
            (
                "dataset",
                Arc::new(Int64Array::from(vec![dataset; rows.len()])) as ArrayRef,
            ),
            (
                "seq",
                Arc::new(Int64Array::from_iter_values(rows.iter().scan(
                    (i64::MIN, -1),
                    |(at, seq), (ts, _)| {
                        *seq = if ts == at { *seq + 1 } else { 0 };
                        *at = *ts;
                        Some(*seq)
                    },
                ))),
            ),
            (
                "ts_utc",
                Arc::new(Int64Array::from_iter_values(rows.iter().map(|r| r.0))),
            ),
            (
                "row",
                Arc::new(StringArray::from_iter_values(
                    rows.iter().map(|r| r.1.as_str()),
                )),
            ),
        ])
        .map_err(|e| e.to_string())?,
    )
}

/// How many rows `dataset` holds.
fn held_rows(c: &duckdb::Connection, dataset: i64) -> Result<usize, String> {
    c.query_row(
        "SELECT count(*) FROM products WHERE dataset = ?",
        [dataset],
        |r| r.get::<_, i64>(0),
    )
    .map(|n| usize::try_from(n).unwrap_or_default())
    .map_err(|e| e.to_string())
}

/// `text` the row of `dataset` at `at`, replacing what stood there: a now
/// history's write; its first and newest instants and its rows.
fn now_row(
    c: &duckdb::Connection,
    dataset: i64,
    at: i64,
    text: &str,
) -> Result<(i64, i64, i64), String> {
    c.execute(
        "DELETE FROM products WHERE dataset = ? AND ts_utc = ?",
        duckdb::params![dataset, at],
    )
    .map_err(|e| e.to_string())?;
    c.execute(
        "INSERT INTO products VALUES (?, ?, ?, ?)",
        duckdb::params![dataset, at, at, text],
    )
    .map_err(|e| e.to_string())?;
    c.query_row(
        "SELECT min(ts_utc), max(ts_utc), count(*) FROM products WHERE dataset = ?",
        [dataset],
        |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, i64>(1)?,
                r.get::<_, i64>(2)?,
            ))
        },
    )
    .map_err(|e| e.to_string())
}

impl Store {
    /// The first instant and the rows `provider` holds of `product` on
    /// `item`, every session and words together; `None` where it holds none.
    #[must_use]
    pub fn held_of(
        &self,
        product: DataProduct,
        provider: ProviderId,
        item: &Subject,
    ) -> Option<(i64, usize)> {
        let class = item.class()?;
        let symbol = item.key().to_uppercase();
        db::catalog(&self.root)
            .map_err(|e| e.to_string())
            .and_then(|held| {
                held.read(|c| {
                    catalog::held_of(c, product.wire(), provider.wire(), class.wire(), &symbol)
                })
            })
            .unwrap_or_else(|why| {
                log::warn!("store: {} {item} ({why})", product.wire());
                None
            })
    }

    /// Each provider holding tape rows of `product` on `item`: its first instant
    /// and rows, the provider whose rows reach latest first.
    #[must_use]
    pub fn tape_holders(
        &self,
        product: DataProduct,
        item: &Subject,
    ) -> Vec<(ProviderId, i64, usize)> {
        let Some(class) = item.class() else {
            return Vec::new();
        };
        let symbol = item.key().to_uppercase();
        db::catalog(&self.root)
            .map_err(|e| e.to_string())
            .and_then(|held| {
                held.read(|c| catalog::holders(c, product.wire(), class.wire(), &symbol))
            })
            .unwrap_or_else(|why| {
                log::warn!("store: the tape of {} {item} ({why})", product.wire());
                Vec::new()
            })
            .into_iter()
            .filter_map(|(provider, from, rows)| Some((catalog::stored(&provider)?, from, rows)))
            .collect()
    }

    /// The stored span of `key`'s series, or `None` where nothing is held.
    #[must_use]
    pub fn range(&self, key: &ProductKey) -> Option<Held> {
        let id = product_id(key);
        let span = db::catalog(&self.root)
            .map_err(|e| e.to_string())
            .and_then(|held| held.read(|c| catalog::range_span(c, layout::dataset_id(&id))))
            .unwrap_or_else(|why| {
                log::warn!("store: {id} ({why})");
                None
            })?;
        let answered = answered_of(&self.root, &id, None);
        Some(Held {
            product: key.product,
            class: key.class,
            symbol: key.symbol.clone(),
            provider: key.provider,
            from_utc: span.0,
            to_utc: span.1,
            fetched_at_utc: answered.newest.unwrap_or_default(),
            fetches: answered.fetches,
            session: key.session,
        })
    }

    /// The first provider, `pin` alone where set, whose series
    /// `key(provider)` holds `[from, to]` whole, with its key and span.
    #[must_use]
    pub fn held_any(
        &self,
        pin: Option<ProviderId>,
        key: impl Fn(ProviderId) -> ProductKey,
        from: i64,
        to: i64,
    ) -> Option<(ProductKey, Held)> {
        (crate::hub::capped().into_iter())
            .map(|(p, _)| p)
            .filter(|p| pin.is_none_or(|pin| pin == *p))
            .find_map(|p| {
                let key = key(p);
                let held = self.range(&key)?;
                (held.from_utc <= from && to <= held.to_utc).then_some((key, held))
            })
    }

    /// The held rows over `[from, to)` clipped to the held span, ascending,
    /// each the vendor row's JSON text.
    ///
    /// # Errors
    /// The store's words.
    pub fn load(&self, key: &ProductKey, from: i64, to: i64) -> Result<Vec<(i64, String)>, String> {
        let Some(held) = self.range(key) else {
            return Ok(Vec::new());
        };
        let (from, to) = (from.max(held.from_utc), to.min(held.to_utc));
        if from >= to {
            return Ok(Vec::new());
        }
        let key = key.clone();
        db::read(&self.root, move |c| products_of(c, &key, from, to))
    }

    /// `rows` joined to what is held, the span grown by `span`: one
    /// transaction, queued ([`db::write`]). A core product's are sorted on
    /// `ts_utc`, then the row's `timestamp_ns` where it carries one, then its
    /// text, and deduped on `ts_utc` + `row`; a plugin's own product's on
    /// `ts_utc`, then `ts_ms`, arrival breaking a tie, each identical incoming
    /// row restating one held copy and the rest kept. Rows all past the newest
    /// held are appended.
    ///
    /// # Errors
    /// The store's words, the write unqueued.
    pub fn write(
        &self,
        key: &ProductKey,
        rows: &[(i64, String)],
        span: (i64, i64),
        fetched_at_utc: i64,
    ) -> Result<(), String> {
        self.write_joined(
            key,
            Some((rows, span)),
            None,
            fetched_at_utc,
            true,
            Grows::of(key),
        )
    }

    /// [`Self::write`] of `rows` that are new events, a plugin's push: joined to
    /// what is held with none restating a held row.
    ///
    /// # Errors
    /// The store's words, the write unqueued.
    pub fn extend_rows(
        &self,
        key: &ProductKey,
        rows: &[(i64, String)],
        span: (i64, i64),
        fetched_at_utc: i64,
    ) -> Result<(), String> {
        self.write_joined(
            key,
            Some((rows, span)),
            None,
            fetched_at_utc,
            false,
            Grows::of(key),
        )
    }

    /// The recorder's `rows` of `key`'s tape ([`ProductKey::tape`]), new events
    /// spanning their first instant to just past their last, written at
    /// `at_utc`: a contiguous run of keeps grows one free pull.
    ///
    /// # Errors
    /// The store's words, the write unqueued.
    pub fn keep(
        &self,
        key: &ProductKey,
        rows: &[(i64, String)],
        at_utc: i64,
    ) -> Result<(), String> {
        let (Some(first), Some(last)) = (
            rows.iter().map(|r| r.0).min(),
            rows.iter().map(|r| r.0).max(),
        ) else {
            return Ok(());
        };
        self.write_joined(
            key,
            Some((rows, (first, last + 1))),
            None,
            at_utc,
            false,
            Grows::Through,
        )
    }

    /// [`Self::write`] of `range` where given, and `tail`, the history of `key`'s
    /// rows past its span, given its answer at `fetched_at_utc` as
    /// [`Self::append`] gives one: one transaction, so a crash leaves both or
    /// neither, as a replay of the pull behind them writes them.
    ///
    /// # Errors
    /// The store's words, the write unqueued.
    pub fn write_with_tail(
        &self,
        key: &ProductKey,
        range: Option<Written<'_>>,
        tail: Option<(&ProductKey, &Value)>,
        fetched_at_utc: i64,
    ) -> Result<(), String> {
        self.write_joined(key, range, tail, fetched_at_utc, true, Grows::of(key))
    }

    fn write_joined(
        &self,
        key: &ProductKey,
        range: Option<Written<'_>>,
        tail: Option<(&ProductKey, &Value)>,
        fetched_at_utc: i64,
        restate: bool,
        grows: Grows,
    ) -> Result<(), String> {
        let id = product_id(key);
        let dataset = layout::dataset_id(&id);
        let applying = self.logged(
            &range_pull(key, &id, fetched_at_utc, range.map(|(_, span)| span)),
            None,
            range.map_or(0, |(rows, _)| rows.len()),
            range.filter(|_| grows != Grows::Span).map(|(_, span)| span),
        )?;
        let range = range.map(|(rows, span)| (rows.to_vec(), span));
        let tail = tail.map(|(key, body)| {
            let dataset = layout::dataset_id(&product_id(key));
            (key.clone(), dataset, body.to_string())
        });
        let key = key.clone();
        let touches = std::iter::once(dataset).chain(tail.as_ref().map(|(_, tail, _)| *tail));
        db::write_touching(
            &self.root,
            db::Touches::Some(touches.collect()),
            applying,
            {
                let (key, range, tail) = (key.clone(), range.clone(), tail.clone());
                move |c| {
                    let held = range
                        .as_ref()
                        .map(|(rows, _)| range_rows_as(c, &key, rows, restate))
                        .transpose()?;
                    let tailed = tail
                        .as_ref()
                        .map(|(_, dataset, text)| now_row(c, *dataset, fetched_at_utc, text))
                        .transpose()?;
                    Ok((held, tailed))
                }
            },
            move |c, (held, tailed)| {
                if let (Some((_, span)), Some(rows)) = (&range, held) {
                    // The span read on the writer, not the caller's: a write that read
                    // before another committed would otherwise shrink or overstate it.
                    let held = catalog::range_span(c, dataset)?;
                    let span = match held {
                        Some((start, end)) if grows == Grows::Through && start < end => {
                            (start.min(span.0), end.max(span.1))
                        }
                        _ => catalog::grown(held, *span),
                    };
                    catalog::put_range(c, &key, span, *rows)?;
                }
                if let (Some((tail, _, _)), Some((first, newest, rows))) = (&tail, tailed) {
                    let rows = (*rows).try_into().unwrap_or_default();
                    catalog::put_range(c, tail, (*first, newest + 1), rows)?;
                }
                Ok(())
            },
            move |written| {
                if let Err(why) = written {
                    log::warn!("store: {id} not written: {why}");
                }
            },
        )
    }

    /// Drop `key`'s rows: a restated overlap replaces the whole span. Its
    /// catalog row stays, on an empty span. Queued ([`db::write`]).
    ///
    /// # Errors
    /// The store's words.
    pub fn forget(&self, key: &ProductKey) -> Result<(), String> {
        self.forgetting(key, db::Applying::default())
    }

    /// [`Self::forget`] with no answer behind it to write: a metered restatement,
    /// bought again only through the gate. Logged, so the dataset's stamp moves and
    /// a replay forgets what the pulls before it hold.
    ///
    /// # Errors
    /// The store's words.
    pub fn forget_restated(&self, key: &ProductKey) -> Result<(), String> {
        let id = product_id(key);
        let dataset = layout::dataset_id(&id);
        let mut ask = range_pull(key, &id, taji_types::clock::now().as_second(), None);
        ask.ask["forget"] = true.into();
        let (mut pulls, _) = self.waiting(dataset, None)?;
        let log = db::pulls(&self.root).map_err(|e| e.to_string())?;
        pulls.push(log.local(&ask, 0, self.buyer.as_ref())?);
        self.forgetting(key, db::Applying { dataset, pulls })
    }

    fn forgetting(&self, key: &ProductKey, applying: db::Applying) -> Result<(), String> {
        let key = key.clone();
        let id = product_id(&key);
        let dataset = layout::dataset_id(&id);
        db::write_touching(
            &self.root,
            db::Touches::Some(vec![dataset]),
            applying,
            move |c| {
                c.execute("DELETE FROM products WHERE dataset = ?", [dataset])
                    .map(drop)
                    .map_err(|e| e.to_string())
            },
            move |c, ()| {
                let Some((from, _)) = catalog::range_span(c, dataset)? else {
                    return Ok(());
                };
                catalog::put_range(c, &key, (from, from), 0)
            },
            move |forgot| {
                if let Err(why) = forgot {
                    log::warn!("store: {id} not forgotten: {why}");
                }
            },
        )
    }

    /// The rows of `provider`'s own products (`<provider>.<name>`) held to
    /// `max` bytes of row text across them, the oldest instants dropped first
    /// and each span starting past them. Queued ([`db::write`]).
    ///
    /// # Errors
    /// The store's words.
    pub fn trim(&self, provider: ProviderId, max: u64) -> Result<(), String> {
        let id = provider.wire();
        let datasets = db::catalog(&self.root)
            .map_err(|e| e.to_string())?
            .read(|c| catalog::own_datasets(c, id))?;
        if datasets.is_empty() {
            return Ok(());
        }
        let within = (datasets.iter().map(i64::to_string))
            .collect::<Vec<_>>()
            .join(", ");
        db::write(
            &self.root,
            db::Applying::default(),
            move |c| trimmed(c, &within, max),
            move |c, cut| match cut {
                Some((cut, left)) => catalog::trimmed(c, &datasets, *cut, left),
                None => Ok(()),
            },
            move |trimmed| {
                if let Err(why) = trimmed {
                    log::warn!("store: {id}'s products not trimmed: {why}");
                }
            },
        )
    }

    /// [`Self::trim`] of `provider`'s products to `max`, once the bytes of row
    /// text written since its last trim, `written` the newest, reach a
    /// hundredth of `max`: the trim reads every row, a push one.
    ///
    /// # Errors
    /// The store's words.
    pub fn trim_after(&self, provider: ProviderId, written: u64, max: u64) -> Result<(), String> {
        {
            let mut since =
                (self.written.lock()).unwrap_or_else(std::sync::PoisonError::into_inner);
            let since = since.entry(provider).or_default();
            *since += written;
            if *since < max / 100 {
                return Ok(());
            }
            *since = 0;
        }
        self.trim(provider, max)
    }

    /// The tape's rows before `before_utc` dropped, each tape span starting
    /// past them; no other dataset is touched. Queued ([`db::write`]).
    ///
    /// # Errors
    /// The store's words.
    pub fn prune_tape(&self, before_utc: i64) -> Result<(), String> {
        let datasets = self.tape_datasets()?;
        if datasets.is_empty() {
            return Ok(());
        }
        let within = (datasets.iter().map(i64::to_string))
            .collect::<Vec<_>>()
            .join(", ");
        db::write(
            &self.root,
            db::Applying::default(),
            move |c| cut_before(c, &within, before_utc),
            move |c, left| catalog::trimmed(c, &datasets, before_utc, left),
            move |pruned| {
                if let Err(why) = pruned {
                    log::warn!("store: the tape not pruned: {why}");
                }
            },
        )
    }

    /// The bytes of row text the tape holds, uncompressed.
    #[must_use]
    pub fn tape_bytes(&self) -> u64 {
        let bytes = self.over_tape("coalesce(CAST(sum(strlen(\"row\")) AS BIGINT), 0)");
        u64::try_from(bytes.into_iter().sum::<i64>()).unwrap_or_default()
    }

    /// The UTC days, counted from the epoch, the tape holds a row of.
    #[must_use]
    pub fn tape_days(&self) -> std::collections::BTreeSet<i64> {
        self.over_tape("DISTINCT ts_utc // 86400")
            .into_iter()
            .collect()
    }

    /// `sql` selected over the tape's rows; empty where it holds none, or the
    /// read failed (logged).
    fn over_tape(&self, sql: &'static str) -> Vec<i64> {
        let answer = self.tape_datasets().and_then(|datasets| {
            if datasets.is_empty() {
                return Ok(Vec::new());
            }
            let within = (datasets.iter().map(i64::to_string))
                .collect::<Vec<_>>()
                .join(", ");
            db::read(&self.root, move |c| {
                let mut rows = c
                    .prepare(&format!(
                        "SELECT {sql} FROM products WHERE dataset IN ({within})"
                    ))
                    .map_err(|e| e.to_string())?;
                rows.query_map([], |r| r.get(0))
                    .map_err(|e| e.to_string())?
                    .collect::<Result<_, _>>()
                    .map_err(|e| e.to_string())
            })
        });
        answer.unwrap_or_else(|why| {
            log::warn!("store: the tape's {sql} ({why})");
            Vec::new()
        })
    }

    fn tape_datasets(&self) -> Result<Vec<i64>, String> {
        db::catalog(&self.root)
            .map_err(|e| e.to_string())?
            .read(catalog::tape_datasets)
    }

    /// `body`, the answer to `key`'s ask fetched at `fetched_at_utc`, appended
    /// to its history: one row, never a rewrite of those held, and what a second
    /// write of that instant replaces. The catalog span runs from the first
    /// fetch to just past the newest. Queued ([`db::write`]).
    ///
    /// # Errors
    /// The store's words, the write unqueued.
    pub fn append(
        &self,
        key: &ProductKey,
        fetched_at_utc: i64,
        body: &Value,
    ) -> Result<(), String> {
        let id = product_id(key);
        let dataset = layout::dataset_id(&id);
        let applying = self.behind(&range_pull(key, &id, fetched_at_utc, None), None, 1)?;
        let (key, text) = (key.clone(), body.to_string());
        db::write_touching(
            &self.root,
            db::Touches::Some(vec![dataset]),
            applying,
            move |c| now_row(c, dataset, fetched_at_utc, &text),
            move |c, &(first, newest, rows)| {
                catalog::put_range(
                    c,
                    &key,
                    (first, newest + 1),
                    rows.try_into().unwrap_or_default(),
                )
            },
            move |written| {
                if let Err(why) = written {
                    log::warn!("store: {id} not written: {why}");
                }
            },
        )
    }

    /// The newest answer in `key`'s history fetched at or before `at`, with
    /// its fetch instant.
    #[must_use]
    pub fn newest(&self, key: &ProductKey, at: i64) -> Option<(i64, Value)> {
        let dataset = layout::dataset_id(&product_id(key));
        let row: Option<(i64, String)> = db::read(&self.root, move |c| {
            c.query_row(
                "SELECT ts_utc, \"row\" FROM products WHERE dataset = ? AND ts_utc <= ? \
                 ORDER BY ts_utc DESC, seq DESC LIMIT 1",
                duckdb::params![dataset, at],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .map(Some)
            .or_else(|e| match e {
                duckdb::Error::QueryReturnedNoRows => Ok(None),
                e => Err(e.to_string()),
            })
        })
        .unwrap_or_else(|why| {
            log::warn!("store: {} ({why})", product_id(key));
            None
        });
        let (ts, text) = row?;
        Some((ts, serde_json::from_str(&text).ok()?))
    }

    /// The newest answer of each now history of `key`'s series, whatever it
    /// was asked (`key`'s own `asked` unread).
    #[must_use]
    pub fn newest_each(&self, key: &ProductKey) -> Vec<Value> {
        let series = ProductKey {
            asked: None,
            ..key.clone()
        };
        let prefix = format!("{}?", key_tail(&series));
        let asked: Vec<String> = db::catalog(&self.root)
            .map_err(|e| e.to_string())
            .and_then(|held| {
                held.read(|c| {
                    catalog::asked_of(
                        c,
                        series.product.wire(),
                        series.provider.wire(),
                        series.class.wire(),
                        &prefix,
                    )
                })
            })
            .unwrap_or_else(|why| {
                log::warn!("store: {} ({why})", product_id(&series));
                Vec::new()
            });
        asked
            .into_iter()
            .filter_map(|asked| {
                let key = ProductKey {
                    asked: Some(asked),
                    ..series.clone()
                };
                Some(self.newest(&key, i64::MAX)?.1)
            })
            .collect()
    }
}

/// The rows of `provider`'s `product` histories that no ask narrowed whose
/// text holds any of `needles`; none with no needle, and none where the
/// catalog names no such history or does not read.
///
/// # Errors
/// The store's words.
pub(in crate::hub) fn plain_rows_holding(
    root: &Path,
    product: DataProduct,
    provider: ProviderId,
    needles: &[String],
) -> Result<Vec<String>, String> {
    if needles.is_empty() {
        return Ok(Vec::new());
    }
    let held = db::catalog(root)
        .map_err(|e| e.to_string())
        .and_then(|held| held.read(|c| catalog::plain_ids(c, product.wire(), provider.wire())))
        .unwrap_or_default();
    if held.is_empty() {
        return Ok(Vec::new());
    }
    let sql = format!(
        "SELECT \"row\" FROM products WHERE dataset IN ({}) AND ({})",
        held.iter()
            .map(i64::to_string)
            .collect::<Vec<_>>()
            .join(", "),
        vec!["contains(\"row\", ?)"; needles.len()].join(" OR ")
    );
    let needles = needles.to_vec();
    db::read(root, move |c| {
        let mut statement = c.prepare(&sql).map_err(|e| e.to_string())?;
        let rows = statement
            .query_map(duckdb::params_from_iter(&needles), |r| {
                r.get::<_, String>(0)
            })
            .map_err(|e| e.to_string())?;
        rows.collect::<Result<Vec<_>, _>>()
            .map_err(|e| e.to_string())
    })
}

/// `dataset`'s rows in `table`.
fn count_of(c: &duckdb::Connection, table: &str, dataset: i64) -> Result<usize, String> {
    c.query_row(
        &format!("SELECT count(*) FROM {table} WHERE dataset = ?"),
        [dataset],
        |r| r.get::<_, i64>(0),
    )
    .map(|n| n.try_into().unwrap_or_default())
    .map_err(|e| e.to_string())
}

/// A registered table's rows, as a registration's pull keeps them.
const SERIES_FORMAT: &str = "agent.series.v1";
/// A registered `file`'s bytes verbatim, as a registration's pull keeps them.
const FILE_FORMAT: &str = "agent.files.v1";

/// `table`'s rows as a pull's body: each `ts`, its value count, its values,
/// little-endian, so a float replays to the bit.
fn table_body(table: &Table) -> Vec<u8> {
    let mut body = Vec::new();
    for (ts, values) in &table.rows {
        body.extend(ts.to_le_bytes());
        body.extend(
            u32::try_from(values.len())
                .unwrap_or(u32::MAX)
                .to_le_bytes(),
        );
        for value in values {
            body.extend(value.to_le_bytes());
        }
    }
    body
}

/// The rows [`table_body`] wrote.
fn table_rows(mut body: &[u8]) -> Result<Vec<(i64, Vec<f64>)>, String> {
    fn take<const N: usize>(body: &mut &[u8]) -> Result<[u8; N], String> {
        let (head, rest) = body.split_first_chunk().ok_or("a short series body")?;
        *body = rest;
        Ok(*head)
    }
    let mut rows = Vec::new();
    while !body.is_empty() {
        let ts = i64::from_le_bytes(take(&mut body)?);
        let n = u32::from_le_bytes(take(&mut body)?);
        let values = (0..n)
            .map(|_| take(&mut body).map(f64::from_le_bytes))
            .collect::<Result<_, _>>()?;
        rows.push((ts, values));
    }
    Ok(rows)
}

/// Whether a pull of `format` is a registration's: applied off its own body by
/// [`apply_registered`], as no vendor can fetch it again.
fn registers(format: &str) -> bool {
    format == SERIES_FORMAT || format == FILE_FORMAT
}

/// A registration's pull applied as its write applied it, off the declaration in
/// its ask and the rows or bytes in its body.
fn apply_registered(
    c: &rusqlite::Connection,
    rows: &mut duckdb::Connection,
    body: &[u8],
    pull: &pulls::Logged,
    format: &str,
) -> Result<(), String> {
    let p: Provenance =
        serde_json::from_value(pull.ask["provenance"].clone()).map_err(|e| e.to_string())?;
    let tx = rows.transaction().map_err(|e| e.to_string())?;
    if format == FILE_FORMAT {
        let name = pull.ask["file"].as_str().ok_or("no file in the ask")?;
        file_row(&tx, pull.dataset, name, body)?;
        tx.commit().map_err(|e| e.to_string())?;
        catalog::put(c, "series", &p, None)?;
        return catalog::put_file(c, pull.dataset, &p.id);
    }
    let table = Table {
        columns: serde_json::from_value(pull.ask["columns"].clone()).map_err(|e| e.to_string())?,
        rows: table_rows(body)?,
    };
    series_rows(&tx, pull.dataset, table_batch(pull.dataset, &table)?)?;
    tx.commit().map_err(|e| e.to_string())?;
    catalog::put(c, "series", &p, Some(&table.columns))
}

/// The free pull a registration is, its rows or bytes its body, refused where its
/// id is already written: a version once written is never rewritten.
fn registering(
    root: &Path,
    p: &Provenance,
    rows: usize,
    ask: Value,
    format: &'static str,
    body: Vec<u8>,
) -> Result<db::Applying, String> {
    let dataset = layout::dataset_id(&p.id);
    let written = db::catalog(root)
        .map_err(|e| e.to_string())?
        .read(|c| catalog::registered(c, dataset))?;
    if written {
        return Err(format!("dataset {} is already written", p.id));
    }
    let pull = db::pulls(root).map_err(|e| e.to_string())?.registered(
        &PullAsk {
            at_utc: p.fetched_at_utc,
            provider: "agent",
            product: "series",
            dataset: &p.id,
            ask,
            cost_usd: p.cost_usd,
        },
        rows,
        format,
        &body,
    )?;
    Ok(db::Applying {
        dataset,
        pulls: vec![pull],
    })
}

/// A registered dataset's rows, then its catalog row: one transaction.
///
/// # Errors
/// An existing dataset for this id, or the store's words.
pub fn write_table(root: &Path, provenance: &Provenance, table: &Table) -> Result<(), String> {
    let dataset = layout::dataset_id(&provenance.id);
    let batch = table_batch(dataset, table)?;
    let applying = registering(
        root,
        provenance,
        table.rows.len(),
        json!({"local": true, "provenance": provenance, "columns": table.columns}),
        SERIES_FORMAT,
        table_body(table),
    )?;
    let (provenance, columns) = (provenance.clone(), table.columns.clone());
    db::write_sync_touching(
        root,
        db::Touches::Some(vec![dataset]),
        applying,
        move |c| series_rows(c, dataset, batch.clone()),
        move |c, ()| catalog::put(c, "series", &provenance, Some(&columns)),
    )
}

/// `table`'s rows as the `series` table holds them.
fn table_batch(dataset: i64, table: &Table) -> Result<RecordBatch, String> {
    use arrow::array::{Float64Builder, ListBuilder};
    let mut values = ListBuilder::new(Float64Builder::new());
    for (_, row) in &table.rows {
        values.values().append_slice(row);
        values.append(true);
    }
    let n = table.rows.len();
    RecordBatch::try_from_iter([
        (
            "dataset",
            Arc::new(Int64Array::from(vec![dataset; n])) as ArrayRef,
        ),
        (
            "seq",
            Arc::new(Int64Array::from_iter_values(
                (0..n).map(|i| i64::try_from(i).unwrap_or(i64::MAX)),
            )),
        ),
        (
            "ts",
            Arc::new(Int64Array::from_iter_values(table.rows.iter().map(|r| r.0))),
        ),
        ("vals", Arc::new(values.finish())),
    ])
    .map_err(|e| e.to_string())
}

/// `batch` as all of `dataset`'s rows.
fn series_rows(c: &duckdb::Connection, dataset: i64, batch: RecordBatch) -> Result<(), String> {
    c.execute("DELETE FROM series WHERE dataset = ?", [dataset])
        .map_err(|e| e.to_string())?;
    db::append(c, "series", batch)
}

/// A registered `file`'s row.
fn file_row(c: &duckdb::Connection, dataset: i64, name: &str, bytes: &[u8]) -> Result<(), String> {
    c.execute(
        "INSERT OR REPLACE INTO files VALUES (?, ?, ?)",
        duckdb::params![dataset, name, bytes],
    )
    .map(drop)
    .map_err(|e| e.to_string())
}

/// A registered `file`'s bytes, verbatim under `name`, then its catalog row:
/// one transaction. Never read back — it is hashed and declarable
/// and nothing more.
///
/// # Errors
/// An existing dataset for this id, or the store's words.
pub fn write_bytes(
    root: &Path,
    provenance: &Provenance,
    name: &str,
    bytes: &[u8],
) -> Result<(), String> {
    let applying = registering(
        root,
        provenance,
        bytes.len(),
        json!({"local": true, "provenance": provenance, "file": name}),
        FILE_FORMAT,
        bytes.to_vec(),
    )?;
    let (provenance, name, bytes) = (provenance.clone(), name.to_string(), bytes.to_vec());
    let dataset = layout::dataset_id(&provenance.id);
    db::write_sync_touching(
        root,
        db::Touches::Some(vec![dataset]),
        applying,
        move |c| file_row(c, dataset, &name, &bytes),
        move |c, ()| {
            catalog::put(c, "series", &provenance, None)?;
            catalog::put_file(c, dataset, &provenance.id)
        },
    )
}

/// The registered table `id`, back as it was written.
///
/// # Errors
/// No such table, or the store's words.
pub fn read_table(root: &Path, id: &str) -> Result<Table, String> {
    let dataset = layout::dataset_id(id);
    let columns = db::catalog(root)
        .map_err(|e| e.to_string())?
        .read(|c| catalog::columns_of(c, dataset))?
        .ok_or_else(|| format!("{id}: no registered table"))?;
    db::read(root, move |c| table_of(c, dataset, columns))
}

fn table_of(c: &duckdb::Connection, dataset: i64, columns: Vec<String>) -> Result<Table, String> {
    use arrow::array::AsArray;
    use arrow::datatypes::Float64Type;
    let mut rows = Vec::new();
    for batch in db::query(
        c,
        "SELECT ts, vals FROM series WHERE dataset = ? ORDER BY seq",
        [dataset],
    )? {
        let ts = batch
            .column(0)
            .as_primitive_opt::<arrow::datatypes::Int64Type>()
            .ok_or("series `ts` is no integer")?;
        let vals = batch
            .column(1)
            .as_list_opt::<i32>()
            .ok_or("series `vals` is no list")?;
        for i in 0..batch.num_rows() {
            let values = vals.value(i);
            let values = values.as_primitive::<Float64Type>();
            rows.push((ts.value(i), values.values().to_vec()));
        }
    }
    Ok(Table { columns, rows })
}

/// A chain's rows ready to write, live ([`Store::put_chain`]) or off its pull's raw
/// answer.
pub(super) struct ChainWrite {
    pub(super) dataset: i64,
    id: String,
    second: i64,
    stamp: i64,
    date: jiff::civil::Date,
    day: String,
    provider: ProviderId,
    item: Subject,
    rows: usize,
    columns: Vec<ArrayRef>,
    feed: Option<String>,
}

impl ChainWrite {
    /// `chain`'s rows of the `underlying` item, a row under a root `roots_of` does
    /// not list dropped.
    ///
    /// # Errors
    /// A row no chain column carries.
    pub(super) fn of(chain: &Chain, underlying: &Subject) -> Result<Self, String> {
        if underlying.class().is_none() {
            return Err(format!("{underlying} has no chain"));
        }
        let roots = roots_of(&bare_underlying(&underlying.key()));
        let lines: Vec<ChainLine> = chain
            .rows
            .iter()
            .filter(|row| roots.contains(&row.root))
            .map(|row| ChainLine {
                row: row.clone(),
                listed: true,
                spot: chain.spot,
            })
            .collect();
        let date = chain
            .ts
            .in_tz("America/New_York")
            .map_err(|e| e.to_string())?
            .date();
        layout::ny_day(date).ok_or_else(|| format!("{date}: no New York day"))?;
        let id = chain_id(underlying, chain.provider);
        let mut columns = taji_brokerage::read::chain_columns(&lines)?;
        for (k, field) in taji_brokerage::read::chain_fields().iter().enumerate() {
            // An instant is µs in the store, as `ts_us` is.
            if matches!(field.data_type(), arrow::datatypes::DataType::Timestamp(..)) {
                columns[k] = arrow::compute::cast(&columns[k], &arrow::datatypes::DataType::Int64)
                    .map_err(|e| e.to_string())?;
                continue;
            }
            let Some(wide) = columns[k].as_any().downcast_ref::<Decimal128Array>() else {
                continue;
            };
            let narrowed = db::narrow(wide, chain::width(field.name())).map_err(|j| {
                let value = taji_brokerage::read::dec_at(wide, j).unwrap_or_default();
                let contract = &lines[j].row.contract;
                format!("{contract}: {} {value} is no store figure", field.name())
            })?;
            columns[k] = Arc::new(narrowed);
        }
        Ok(Self {
            dataset: layout::dataset_id(&id),
            id,
            second: chain.ts.as_second(),
            stamp: chain.ts.as_microsecond(),
            date,
            day: date.to_string(),
            provider: chain.provider,
            item: underlying.clone(),
            rows: lines.len(),
            columns,
            feed: chain.feed.clone(),
        })
    }

    /// Over the instant's rows: a pull repeats its stamp, so applying it twice is once.
    pub(super) fn rows(&self, c: &duckdb::Connection) -> Result<usize, String> {
        let (dataset, stamp, n) = (self.dataset, self.stamp, self.rows);
        for table in ["chains", "chain_feeds"] {
            c.execute(
                &format!(
                    "DELETE FROM {table} WHERE dataset = ? AND day = CAST(? AS DATE) AND ts_us = ?"
                ),
                duckdb::params![dataset, self.day, stamp],
            )
            .map_err(|e| e.to_string())?;
        }
        if let Some(feed) = &self.feed {
            c.execute(
                "INSERT INTO chain_feeds VALUES (?, CAST(? AS DATE), ?, ?)",
                duckdb::params![dataset, self.day, stamp, feed],
            )
            .map_err(|e| e.to_string())?;
        }
        if n > 0 {
            let next: i64 = c
                .query_row(
                    "SELECT coalesce(max(seq) + 1, 0) FROM chains WHERE dataset = ?",
                    [dataset],
                    |r| r.get(0),
                )
                .map_err(|e| e.to_string())?;
            let days = jiff::civil::date(1970, 1, 1)
                .until(self.date)
                .map_err(|e| e.to_string())?
                .get_days();
            let mut all: Vec<ArrayRef> = vec![
                Arc::new(Int64Array::from(vec![dataset; n])),
                Arc::new(Date32Array::from(vec![days; n])),
                Arc::new(Int64Array::from_iter_values(
                    (0..n).map(|i| next + i64::try_from(i).unwrap_or(i64::MAX)),
                )),
                Arc::new(Int64Array::from(vec![stamp; n])),
                Arc::new(Int64Array::from(vec![stamp; n])),
            ];
            all.extend(self.columns.iter().cloned());
            let fields = taji_brokerage::read::chain_fields();
            let names = ["dataset", "day", "seq", "ts_us", "knowable_us"]
                .into_iter()
                .map(str::to_string)
                .chain(fields.iter().map(|f| f.name().clone()));
            let batch = RecordBatch::try_from_iter(names.zip(all)).map_err(|e| e.to_string())?;
            db::append(c, "chains", batch)?;
        }
        count_of(c, "chains", dataset)
    }

    /// Its coverage, `rows` now held.
    pub(super) fn catalog(&self, c: &rusqlite::Connection, rows: usize) -> Result<(), String> {
        catalog::put_chain_day(c, self.dataset, self.provider, &self.item, rows, &self.day)
    }
}

impl Store {
    /// `chain`'s rows, of the `underlying` item, appended to its held chain under one transaction, each
    /// stamped `ts_us` and `knowable_us` at the chain's `ts`, its New York day
    /// added to its coverage. A second write of the instant replaces the first. A row under a root `roots_of` does not list
    /// is not held; a chain with no row left holds its day empty, so a
    /// replay reads the day as listing nothing rather than unheld. Queued
    /// ([`db::write`]).
    ///
    /// # Errors
    /// A row no chain column carries; the store's words, the write unqueued.
    pub fn put_chain(&self, chain: &Chain, underlying: &Subject) -> Result<(), String> {
        let write = ChainWrite::of(chain, underlying)?;
        let applying = self.behind(
            &PullAsk {
                at_utc: write.second,
                provider: write.provider.wire(),
                product: "chains",
                dataset: &write.id,
                ask: json!({"local": true, "underlying": write.item.to_string(), "day": write.day}),
                cost_usd: Decimal::ZERO,
            },
            None,
            write.rows,
        )?;
        let id = write.id.clone();
        let touches = db::Touches::Some(vec![write.dataset]);
        let write = Arc::new(write);
        let on_catalog = write.clone();
        db::write_touching(
            &self.root,
            touches,
            applying,
            move |c| write.rows(c),
            move |c, rows| on_catalog.catalog(c, *rows),
            move |written| {
                if let Err(why) = written {
                    log::warn!("store: {id} not written: {why}");
                }
            },
        )
    }
}

/// `p` as `product`'s catalog row, its rows untouched: a test's way to a
/// ledger no fetch makes.
///
/// # Errors
/// The store's words.
#[cfg(any(test, feature = "test-support"))]
pub fn put_ledger(root: &Path, product: &str, p: &Provenance) -> Result<(), String> {
    let store = Store::new(root.to_path_buf());
    for fetch in p.fetches() {
        store.seed_pull(&p.id, fetch)?;
    }
    let (vendor_dataset, tier) = match &p.origin {
        Origin::Provider {
            vendor_dataset,
            tier,
            ..
        } => (vendor_dataset.clone(), tier.clone()),
        Origin::Custom(_) => (None, None),
    };
    db::pulls(root).map_err(|e| e.to_string())?.local(
        &PullAsk {
            at_utc: p.fetched_at_utc,
            provider: "test",
            product: "test",
            dataset: &p.id,
            ask: json!({"local": true, "vendor_dataset": vendor_dataset, "tier": tier}),
            cost_usd: if p.custom().is_some() {
                p.cost_usd
            } else {
                Decimal::ZERO
            },
        },
        p.rows,
        None,
    )?;
    store.taken_in(&p.id, None);
    let (product, p) = (product.to_string(), p.clone());
    let put = db::write_sync(
        root,
        db::Applying::default(),
        |_| Ok(()),
        move |c, ()| catalog::put(c, &product, &p, None),
    );
    forget_sims();
    put
}

#[cfg(any(test, feature = "test-support"))]
impl Store {
    /// A pull already answered under the dataset `id`: a test's history.
    ///
    /// # Errors
    /// The log's words.
    pub fn seed_pull(&self, id: &str, fetch: &Fetch) -> Result<(), String> {
        self.seed_pull_in(id, fetch, (None, None))
    }

    fn seed_pull_in(
        &self,
        id: &str,
        fetch: &Fetch,
        vendor: (Option<&str>, Option<&str>),
    ) -> Result<(), String> {
        db::pulls(&self.root)
            .map_err(|e| e.to_string())?
            .seed(id, fetch, vendor)
    }

    /// [`Self::extend`] with `fetch` a pull of `series` first
    /// ([`Self::seed_pull`]), `replace` a [`Piece::replacing`], landed: the
    /// series as it then stands.
    ///
    /// # Errors
    /// As [`Self::extend`], or `not written` where the write failed.
    #[allow(clippy::too_many_arguments)]
    pub fn seed(
        &self,
        series: &Series,
        rows: &[OHLCV],
        piece: (i64, i64),
        replace: bool,
        fetch: Fetch,
        vendor_dataset: Option<String>,
        tier: Option<String>,
    ) -> Result<Provenance, String> {
        self.seed_pull_in(
            &series_id(series),
            &fetch,
            (vendor_dataset.as_deref(), tier.as_deref()),
        )?;
        let write = Piece::new(
            series.clone(),
            rows,
            piece,
            fetch.at_utc,
            vendor_dataset,
            tier,
        )?;
        self.extend(if replace { write.replacing() } else { write })?;
        self.settled()?;
        self.find_id(&series_id(series))
            .ok_or_else(|| "not written".to_string())
    }

    /// The log's rows, oldest first.
    ///
    /// # Errors
    /// The log's words.
    pub fn pull_rows(&self) -> Result<Vec<PullRow>, String> {
        db::pulls(&self.root).map_err(|e| e.to_string())?.rows()
    }

    /// How many times this root's open and writes read the dumps.
    #[cfg(test)]
    pub(in crate::hub) fn dumped_reads(&self) -> usize {
        db::pulls(&self.root).expect("the log").dumped_reads()
    }

    /// The store at a new root holding a copy of this one's log alone, opened:
    /// what deleting both derived files rebuilds.
    #[cfg(any(test, feature = "test-support"))]
    pub(in crate::hub) fn rebuilt(&self) -> (tempfile::TempDir, Self) {
        self.settled().expect("landed");
        self.checkpoint().expect("folded");
        let tmp = tempfile::tempdir().expect("a root");
        std::fs::copy(self.root.join(pulls::FILE), tmp.path().join(pulls::FILE)).expect("the log");
        let again = Self::new(tmp.path().to_path_buf());
        again.settled().expect("open");
        (tmp, again)
    }

    /// Every row of the derived files, per table, sorted, `applied` aside: the
    /// open's own record of what it took in.
    #[cfg(any(test, feature = "test-support"))]
    pub fn contents(&self) -> std::collections::BTreeMap<String, Vec<String>> {
        self.settled().expect("landed");
        let mut out = std::collections::BTreeMap::new();
        let tables: Vec<String> = db::read(&self.root, |c| {
            let mut tables = c
                .prepare(
                    "SELECT table_name FROM information_schema.tables \
                     WHERE table_catalog = ? AND table_name <> 'meta'",
                )
                .map_err(|e| e.to_string())?;
            tables
                .query_map([db::CATALOG], |r| r.get(0))
                .map_err(|e| e.to_string())?
                .collect::<Result<_, _>>()
                .map_err(|e| e.to_string())
        })
        .expect("the tables");
        for table in tables {
            let sql = format!("SELECT CAST(t AS VARCHAR) FROM \"{table}\" t ORDER BY 1");
            let rows: Vec<String> = db::read(&self.root, move |c| {
                let mut rows = c.prepare(&sql).map_err(|e| e.to_string())?;
                rows.query_map([], |r| r.get(0))
                    .map_err(|e| e.to_string())?
                    .collect::<Result<_, _>>()
                    .map_err(|e| e.to_string())
            })
            .expect("the rows");
            out.insert(format!("taji.duckdb {table}"), rows);
        }
        let catalog = db::catalog(&self.root).expect("the catalog");
        let tables: Vec<String> = catalog
            .read(|c| {
                let mut tables = c
                    .prepare(
                        "SELECT name FROM sqlite_master WHERE type = 'table' AND name <> 'applied'",
                    )
                    .map_err(|e| e.to_string())?;
                tables
                    .query_map([], |r| r.get(0))
                    .map_err(|e| e.to_string())?
                    .collect::<Result<_, _>>()
                    .map_err(|e| e.to_string())
            })
            .expect("the tables");
        for table in tables {
            let mut rows: Vec<String> = catalog
                .read(|c| {
                    let mut rows = c
                        .prepare(&format!("SELECT * FROM \"{table}\""))
                        .map_err(|e| e.to_string())?;
                    let n = rows.column_count();
                    rows.query_map([], |r| {
                        (0..n)
                            .map(|i| r.get::<_, rusqlite::types::Value>(i))
                            .collect::<Result<Vec<_>, _>>()
                            .map(|row| format!("{row:?}"))
                    })
                    .map_err(|e| e.to_string())?
                    .collect::<Result<_, _>>()
                    .map_err(|e| e.to_string())
                })
                .expect("the rows");
            rows.sort();
            out.insert(format!("catalog.db {table}"), rows);
        }
        out
    }

    /// The rebuild off this store's log alone holds what this store holds, table
    /// by table.
    #[cfg(any(test, feature = "test-support"))]
    pub fn assert_rebuilds(&self) {
        let live = self.contents();
        let (_tmp, again) = self.rebuilt();
        let rebuilt = again.contents();
        for table in live.keys().chain(rebuilt.keys()) {
            assert_eq!(
                live.get(table),
                rebuilt.get(table),
                "{table}: live, then rebuilt"
            );
        }
    }
}

/// `sql` run on `root`'s database: a test's way to a state no write makes.
///
/// # Errors
/// DuckDB's words.
#[cfg(any(test, feature = "test-support"))]
pub fn execute(root: &Path, sql: &str) -> Result<usize, String> {
    let sql = sql.to_string();
    db::write_sync(
        root,
        db::Applying::default(),
        move |c| c.execute(&sql, []).map_err(|e| e.to_string()),
        |_, done| Ok(*done),
    )
}

/// `sql` run on `root`'s catalog: a test's way to a state no write makes.
///
/// # Errors
/// SQLite's words.
#[cfg(any(test, feature = "test-support"))]
pub fn execute_catalog(root: &Path, sql: &str) -> Result<(), String> {
    let sql = sql.to_string();
    db::write_sync(
        root,
        db::Applying::default(),
        |_| Ok(()),
        move |c, ()| c.execute_batch(&sql).map_err(|e| e.to_string()),
    )
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::catalog::DUMPED;
    use super::pulls::Pulls;
    use super::*;

    fn spy() -> Subject {
        "equity:SPY".parse().unwrap()
    }

    fn d(v: &str) -> rust_decimal::Decimal {
        v.parse().expect("a decimal")
    }

    const DAY: i64 = 86_400;
    /// 2024-01-02 00:00 UTC.
    const JAN_2_2024: i64 = 1_704_153_600;
    /// 2024-01-31 14:30 UTC.
    const JAN_31_1430: i64 = 1_706_711_400;

    fn bar(time: i64) -> OHLCV {
        OHLCV {
            time,
            open: d("10.0"),
            high: d("11.0"),
            low: d("9.0"),
            close: d("10.5"),
            volume: d("100.0"),
            vwap: None,
            ..OHLCV::default()
        }
    }

    fn series(interval: Interval, adjustment: Adjustment, provider: ProviderId) -> Series {
        Series {
            symbol: "AAPL".into(),
            class: InstrumentClass::Equity,
            interval,
            adjustment,
            provider,
            session: EquitySession::Regular,
        }
    }

    fn fetch(at_utc: i64, from: i64, to: i64, cost_usd: Decimal) -> Fetch {
        Fetch {
            at_utc,
            from,
            to,
            rows: 1,
            cost_usd,
        }
    }

    /// `p` written straight to the catalog: a state no fetch makes.
    fn put_catalog(store: &Store, product: &'static str, p: Provenance) {
        db::write_sync(
            &store.root,
            db::Applying::default(),
            |_| Ok(()),
            move |c, ()| catalog::put(c, product, &p, None),
        )
        .expect("the catalog row");
    }

    fn store() -> (tempfile::TempDir, Store) {
        let tmp = tempfile::tempdir().expect("a temp cache");
        let store = Store::new(tmp.path().join("store"));
        (tmp, store)
    }

    fn registered(name: &str, version: u32, available: Available) -> Provenance {
        Provenance {
            id: custom_id(name, version),
            origin: Origin::Custom(Custom {
                name: name.into(),
                version,
                sha256: "0".repeat(64),
                kind: Kind::Series,
                columns: vec!["value".into()],
                source: "CBOE".into(),
                url: None,
                how: None,
                available: Some(available),
                from_utc: Some(JAN_2_2024),
                to_utc: Some(JAN_2_2024 + DAY),
                arrived: Vec::new(),
            }),
            fetched_at_utc: JAN_2_2024,
            cost_usd: Decimal::ZERO,
            rows: 2,
            desk_id: "desk-a".into(),
        }
    }

    /// The store's files and their logs count toward its size, a stranger in
    /// its directory does not, and a store in memory takes none.
    /// A temp store never opens a directory a dead test process left behind
    /// under a reused process id.
    #[test]
    fn a_temp_store_never_opens_a_leftover_directory() {
        let left: Vec<_> = (0..64)
            .map(|n| std::env::temp_dir().join(format!("taji-hub-{}-{n}", std::process::id())))
            .collect();
        for dir in &left {
            fs::create_dir_all(dir.join("datasets")).unwrap();
            fs::write(dir.join("datasets/left.txt"), "").unwrap();
        }
        let store = Store::temp();
        let opened = store.root.join("left.txt").exists();
        for dir in &left {
            fs::remove_dir_all(dir).unwrap();
        }
        assert!(!opened, "{}", store.root.display());
    }

    #[test]
    fn disk_bytes_are_the_store_files() {
        let (_tmp, store) = store();
        store.connect().expect("opens");
        store.checkpoint().expect("checkpoints");
        let named = [db::FILE, catalog::FILE, pulls::FILE];
        for file in named {
            assert!(store.root.join(file).exists(), "{file}");
        }
        fs::write(store.root.join("pulls.db-wal"), [0u8; 7]).unwrap();
        fs::write(store.root.join("notes.txt"), [0u8; 1_000]).unwrap();
        let on_disk: u64 = fs::read_dir(&store.root)
            .unwrap()
            .map(|e| e.unwrap())
            .filter(|e| e.file_name() != "notes.txt")
            .map(|e| e.metadata().unwrap().len())
            .sum();
        assert!(on_disk > 7);
        assert_eq!(store.disk_bytes(), on_disk);
        assert_eq!(Store::own_memory().disk_bytes(), 0);
    }

    /// The request cap bounds one vendor ask, not what a series holds: yearly
    /// pieces extend a one-minute series past three years.
    #[test]
    fn a_minute_series_holds_more_than_one_requests_span() {
        let (_tmp, store) = store();
        let key = series(
            Interval::OneMinute,
            Adjustment::Raw,
            taji_alpaca::provider(),
        );
        let year = |y: u32| {
            let at = |y| {
                chrono::NaiveDate::from_ymd_opt(y as i32, 1, 1)
                    .and_then(|d| d.and_hms_opt(0, 0, 0))
                    .expect("a date")
                    .and_utc()
                    .timestamp()
            };
            (at(y), at(y + 1))
        };
        let mut last = None;
        for y in 2021..2025 {
            let piece = year(y);
            last = Some(
                store
                    .seed(
                        &key,
                        &[bar(piece.0 + 3_600)],
                        piece,
                        false,
                        fetch(piece.1, piece.0, piece.1, Decimal::ZERO),
                        None,
                        None,
                    )
                    .unwrap_or_else(|e| panic!("{y}: {e}")),
            );
        }
        assert_eq!(last.expect("pieces").held(), [(year(2021).0, year(2024).1)]);
        // A closed day's piece holds no bar and is still held.
        let holiday = (year(2024).1, year(2024).1 + DAY);
        let held = store
            .seed(
                &key,
                &[],
                holiday,
                false,
                fetch(holiday.1, holiday.0, holiday.1, Decimal::ZERO),
                None,
                None,
            )
            .expect("an empty piece");
        assert_eq!(held.held(), [(year(2021).0, holiday.1)]);
    }

    #[test]
    fn a_daily_series_is_found_and_read_back_whole() {
        let (_tmp, store) = store();
        let (start, end) = (JAN_2_2024, JAN_2_2024 + 5 * DAY);
        let bars: Vec<OHLCV> = (0..5).map(|i| bar(start + i * DAY)).collect();
        let key = series(Interval::Daily, Adjustment::Raw, taji_databento::provider());
        let p = store
            .seed(
                &key,
                &bars,
                (start, end),
                false,
                fetch(end, start, end, Decimal::new(1, 1)),
                None,
                None,
            )
            .expect("written");
        assert_eq!(p.id, "bars:databento:AAPL:D:raw");
        assert!(store.root.join(FILE).is_file());
        assert_eq!(p.held(), [(start, end)]);

        let found = store
            .find(
                "aapl",
                Interval::Daily,
                Adjustment::Raw,
                None,
                EquitySession::Regular,
            )
            .expect("a hit");
        assert_eq!(found, p);
        assert!(covered(&found, start, end));
        assert!(!covered(&found, start - DAY, end), "a wider ask is a miss");
        assert!(
            store
                .find(
                    "AAPL",
                    Interval::OneMinute,
                    Adjustment::Raw,
                    None,
                    EquitySession::Regular
                )
                .is_none()
        );

        let rows = store
            .read(&found, Timeframe::Daily, start, end)
            .expect("the reader reads it");
        assert_eq!(rows.len(), 5);
        assert_eq!(rows[4].time, start + 4 * DAY);
        assert_eq!(rows[0].volume, d("100.0"));
        assert!(
            store
                .read(&found, Timeframe::Daily, start - 10 * DAY, start)
                .expect("a read outside the span")
                .is_empty(),
            "held is the clip"
        );
    }

    /// A crypto pair's `/` is not a path separator: the series round-trips.
    #[test]
    fn a_pair_with_a_slash_round_trips() {
        let (_tmp, store) = store();
        let bars: Vec<OHLCV> = (0..3).map(|i| bar(JAN_31_1430 + i * 60)).collect();
        let (start, end) = (JAN_31_1430, JAN_31_1430 + 180);
        let key = Series {
            symbol: "BTC/USD".into(),
            class: InstrumentClass::Crypto,
            ..series(
                Interval::OneMinute,
                Adjustment::SplitSpinoff,
                taji_alpaca::provider(),
            )
        };
        store
            .seed(
                &key,
                &bars,
                (start, end),
                false,
                fetch(end, start, end, Decimal::ZERO),
                None,
                None,
            )
            .expect("written");
        let found = store
            .find(
                "BTC/USD",
                Interval::OneMinute,
                Adjustment::SplitSpinoff,
                Some(taji_alpaca::provider()),
                EquitySession::Regular,
            )
            .expect("found");
        let rows = store
            .read(&found, Timeframe::OneMinute, start, end)
            .expect("read");
        assert_eq!(rows.len(), 3);
    }

    #[test]
    fn extend_replaces_only_its_piece() {
        let (_tmp, store) = store();
        // 60 minutes on Jan 31 and 60 on Feb 1, same wall hour.
        let feb_1_1430 = JAN_31_1430 + DAY;
        let bars: Vec<OHLCV> = (0..60)
            .map(|i| bar(JAN_31_1430 + i * 60))
            .chain((0..60).map(|i| bar(feb_1_1430 + i * 60)))
            .collect();
        let (start, end) = (JAN_31_1430, feb_1_1430 + 3600);
        let key = series(
            Interval::OneMinute,
            Adjustment::Raw,
            taji_databento::provider(),
        );
        let p = store
            .seed(
                &key,
                &bars,
                (start, end),
                false,
                fetch(end, start, end, Decimal::new(1, 1)),
                None,
                None,
            )
            .expect("written");
        let rows = store
            .read(&p, Timeframe::FiveMinute, start, end)
            .expect("the reader reads it");
        assert_eq!(rows.len(), 24);
        assert_eq!(rows[12].time, feb_1_1430);
        assert_eq!(rows[0].volume, d("500.0"));

        // A restated February replaces February's rows alone.
        let feb: Vec<OHLCV> = bars[60..]
            .iter()
            .map(|b| OHLCV {
                volume: d("7.0"),
                ..*b
            })
            .collect();
        store
            .seed(
                &key,
                &feb,
                (feb_1_1430, end),
                false,
                fetch(end, feb_1_1430, end, Decimal::ZERO),
                None,
                None,
            )
            .expect("rewritten");
        let p = find_id(&store.root, &p.id).expect("held");
        let rows = store
            .read(&p, Timeframe::OneMinute, start, end)
            .expect("the reader reads it");
        assert_eq!(rows.len(), 120);
        assert_eq!(rows[0].volume, d("100.0"), "January stays");
        assert_eq!(rows[60].volume, d("7.0"), "February is the restated answer");
    }

    /// The sim guard asks the catalog once per symbol, and a synthetic write
    /// clears what it answered: a catalog changed behind its back is not seen.
    #[test]
    fn the_sim_guard_asks_once_until_a_synthetic_write() {
        let (_tmp, store) = store();
        let (start, end) = (JAN_2_2024, JAN_2_2024 + 2 * DAY);
        assert!(!store.synthetic("aapl"));
        store
            .seed(
                &series(Interval::Daily, Adjustment::Raw, ProviderId::SYNTHETIC),
                &[bar(start)],
                (start, end),
                false,
                fetch(end, start, end, Decimal::ZERO),
                None,
                None,
            )
            .expect("written");
        assert!(
            store.synthetic("AAPL"),
            "the synthetic write cleared the cached no"
        );
        execute_catalog(&store.root, "DELETE FROM bars").expect("deleted");
        for _ in 0..3 {
            assert!(
                store.synthetic("AAPL"),
                "answered from memory, not asked again"
            );
        }
    }

    /// A write that fails part way leaves the rows and the ledger as they were.
    #[test]
    fn a_failed_write_leaves_nothing() {
        let (_tmp, store) = store();
        let (start, end) = (JAN_2_2024, JAN_2_2024 + 5 * DAY);
        let key = series(Interval::Daily, Adjustment::Raw, taji_databento::provider());
        let bars: Vec<OHLCV> = (0..5).map(|i| bar(start + i * DAY)).collect();
        let held = store
            .seed(
                &key,
                &bars,
                (start, end),
                false,
                fetch(end, start, end, Decimal::ZERO),
                None,
                None,
            )
            .expect("written");
        let refused: Result<(), String> = db::write_sync(
            &store.root,
            db::Applying::default(),
            |c| {
                c.execute("DELETE FROM bars_d", [])
                    .map_err(|e| e.to_string())?;
                Err("refused part way".into())
            },
            |_, ()| Ok(()),
        );
        assert!(refused.is_err());
        assert_eq!(find_id(&store.root, &held.id), Some(held.clone()));
        assert_eq!(
            store
                .read(&held, Timeframe::Daily, start, end)
                .expect("reads"),
            bars
        );
        let outside = Piece::new(
            key.clone(),
            &[bar(end + DAY)],
            (end, end + DAY),
            end,
            None,
            None,
        );
        assert!(outside.is_err(), "a row outside its piece");
        assert_eq!(find_id(&store.root, &held.id), Some(held));
    }

    /// A bars write that fails takes back the span it logged as answered
    /// when queued, so a composed read fetches it again.
    #[test]
    fn a_failed_bars_write_leaves_its_span_unanswered() {
        let (_tmp, store) = store();
        let key = Series {
            symbol: "UNWRITTEN".into(),
            ..series(Interval::Daily, Adjustment::Raw, taji_databento::provider())
        };
        let id = series_id(&key);
        FAILING.lock().expect("the list").push(id.clone());
        let piece = (JAN_2_2024, JAN_2_2024 + DAY);
        let write =
            Piece::new(key, &[bar(JAN_2_2024)], piece, piece.1, None, None).expect("a piece");
        store.extend(write).expect("queued");
        store.settled().expect("settled");
        FAILING
            .lock()
            .expect("the list")
            .retain(|failing| *failing != id);
        assert_eq!(store.added(&id), []);
    }

    /// A bar's trade count and up and down volume survive the store.
    #[test]
    fn a_bar_keeps_its_counts() {
        let (_tmp, store) = store();
        let (start, end) = (JAN_2_2024, JAN_2_2024 + DAY);
        let key = series(
            Interval::Daily,
            Adjustment::Raw,
            taji_tradestation::provider(),
        );
        let counted = OHLCV {
            trade_count: Some(d("534")),
            up_volume: Some(d("264")),
            down_volume: Some(d("316")),
            ..bar(start)
        };
        let held = store
            .seed(
                &key,
                &[counted],
                (start, end),
                false,
                fetch(end, start, end, Decimal::ZERO),
                None,
                None,
            )
            .expect("written");
        let read = store
            .read(&held, Timeframe::Daily, start, end)
            .expect("reads");
        assert_eq!(read, [counted]);
        let unfit = OHLCV {
            up_volume: Some(Decimal::from(10u64.pow(19))),
            ..bar(start)
        };
        assert_eq!(
            bars::batch("id", &[unfit]).err().as_deref(),
            Some("id: bar 1704153600's up_volume is no store figure")
        );
    }

    /// The file is attached at 30,720 rows a row group: 61,440 bars, two.
    #[test]
    fn a_stored_tier_keeps_30720_rows_a_row_group() {
        let (_tmp, store) = store();
        let bars: Vec<OHLCV> = (0..61_440).map(|i| bar(JAN_2_2024 + i * 60)).collect();
        db::write_sync(
            &store.root,
            db::Applying::default(),
            move |c| db::append(c, "bars_1m", bars::batch("rows", &bars)?),
            |_, ()| Ok(()),
        )
        .expect("written");
        let c = db::conn(&store.root).expect("the store");
        c.execute_batch("CHECKPOINT").expect("a checkpoint");
        let groups: i64 = c
            .query_row(
                "SELECT count(DISTINCT row_group_id) FROM pragma_storage_info('bars_1m')",
                [],
                |r| r.get(0),
            )
            .expect("the storage info");
        assert_eq!(groups, 2);
    }

    /// Rows the Appender flushed inside a transaction that then fails are
    /// rolled back with it.
    #[test]
    fn an_appended_batch_rolls_back_with_its_transaction() {
        let (_tmp, store) = store();
        let key = series(Interval::Daily, Adjustment::Raw, taji_databento::provider());
        let held = store
            .seed(
                &key,
                &[bar(JAN_2_2024)],
                (JAN_2_2024, JAN_2_2024 + DAY),
                false,
                fetch(JAN_2_2024, JAN_2_2024, JAN_2_2024 + DAY, Decimal::ZERO),
                None,
                None,
            )
            .expect("written");
        let more: Vec<OHLCV> = (1..4).map(|i| bar(JAN_2_2024 + i * DAY)).collect();
        let id = held.id.clone();
        let refused: Result<(), String> = db::write_sync(
            &store.root,
            db::Applying::default(),
            move |c| {
                db::append(c, "bars_d", bars::batch(&id, &more)?)?;
                Err("refused after the append".into())
            },
            |_, ()| Ok(()),
        );
        assert!(refused.is_err());
        let c = db::conn(&store.root).expect("the store");
        let rows: i64 = c
            .query_row(
                "SELECT count(*) FROM bars_d WHERE dataset = ?",
                [layout::dataset_id(&held.id)],
                |r| r.get(0),
            )
            .expect("a count");
        assert_eq!(rows, 1);
        assert_eq!(find_id(&store.root, &held.id), Some(held));
    }

    /// `store`'s writer held inside a job until the sender sends or drops.
    fn busy(store: &Store) -> std::sync::mpsc::Sender<()> {
        let (release, held) = std::sync::mpsc::channel::<()>();
        let (entered, inside) = std::sync::mpsc::channel::<()>();
        db::write(
            &store.root,
            db::Applying::default(),
            move |_| {
                let _ = entered.send(());
                let _ = held.recv();
                Ok(())
            },
            |_, ()| Ok(()),
            |_| {},
        )
        .expect("queued");
        inside.recv().expect("the writer busy");
        release
    }

    /// A piece committing between `find_over`'s two reads, the reader's queue
    /// and the catalog, is found: it stands in one of them.
    #[test]
    fn a_piece_landing_inside_a_find_is_found() {
        let (_tmp, store) = store();
        let key = series(Interval::Daily, Adjustment::Raw, taji_alpaca::provider());
        let piece = (JAN_2_2024, JAN_2_2024 + 2 * DAY);
        let landing = store.landing();
        let release = busy(&store);
        let write = Piece::new(key, &[bar(piece.0)], piece, piece.1, None, None).expect("a piece");
        landing.extend(write).expect("queued");
        let lands = landing.clone();
        BETWEEN_READS.with(|hook| {
            *hook.borrow_mut() = Some(Box::new(move || {
                drop(release);
                lands.settled().expect("landed");
            }));
        });
        let found = landing.find(
            "AAPL",
            Interval::Daily,
            Adjustment::Raw,
            Some(taji_alpaca::provider()),
            EquitySession::Regular,
        );
        assert!(
            BETWEEN_READS.with(|hook| hook.borrow().is_none()),
            "the hook ran"
        );
        assert_eq!(found.expect("the landed piece").held(), [piece]);
    }

    /// A piece queued on a landing store is read there before it commits, and
    /// only there; once it commits, the landing holds nothing and both agree.
    #[test]
    fn a_landing_store_reads_its_own_queued_piece() {
        let (_tmp, store) = store();
        let key = series(Interval::Daily, Adjustment::Raw, taji_alpaca::provider());
        let id = series_id(&key);
        let piece = (JAN_2_2024, JAN_2_2024 + 2 * DAY);
        let counted = OHLCV {
            vwap: Some(d("10.25")),
            trade_count: Some(d("534")),
            up_volume: Some(d("264")),
            down_volume: Some(d("316")),
            ..bar(piece.0 + DAY)
        };
        let rows = vec![bar(piece.0), counted];
        let landing = store.landing();
        let other = Store::new(store.root.clone());
        let release = busy(&store);
        let write = Piece::new(key.clone(), &rows, piece, piece.1, None, None).expect("a piece");
        landing.extend(write).expect("queued");
        let held = landing.find_id(&id).expect("its own piece");
        assert_eq!(held.held(), [piece]);
        assert_eq!(
            landing
                .read(&held, Timeframe::Daily, piece.0, piece.1)
                .expect("reads"),
            rows
        );
        assert!(other.find_id(&id).is_none(), "another store's queue");
        drop(release);
        landing.settled().expect("landed");
        let landed = landing.landed.as_ref().expect("a landing");
        assert!(landed.held().is_empty(), "gone at commit");
        let committed = other.find_id(&id).expect("committed");
        assert_eq!(landing.find_id(&id), Some(committed.clone()));
        assert_eq!(
            other
                .read(&committed, Timeframe::Daily, piece.0, piece.1)
                .expect("reads"),
            rows
        );
    }

    /// `(i, answer)` sent once the `i`th job of `jobs` on `store` has ended.
    #[allow(clippy::type_complexity)]
    fn queue_all(
        store: &Store,
        jobs: Vec<Box<dyn FnMut(&duckdb::Connection) -> Result<(), String> + Send>>,
    ) -> Vec<(usize, Result<(), String>)> {
        let (answered, answers) = std::sync::mpsc::channel();
        let n = jobs.len();
        let release = busy(store);
        for (i, job) in jobs.into_iter().enumerate() {
            let answered = answered.clone();
            db::write(
                &store.root,
                db::Applying::default(),
                job,
                |_, ()| Ok(()),
                move |out| {
                    let _ = answered.send((i, out));
                },
            )
            .expect("queued");
        }
        drop(release);
        let mut got: Vec<_> = answers.iter().take(n).collect();
        got.sort_by_key(|a| a.0);
        got
    }

    fn values(store: &Store) -> Vec<i32> {
        db::read(&store.root, |c| {
            let mut s = c
                .prepare("SELECT a FROM t ORDER BY a")
                .map_err(|e| e.to_string())?;
            let rows = s.query_map([], |r| r.get(0)).map_err(|e| e.to_string())?;
            rows.collect::<Result<Vec<i32>, _>>()
                .map_err(|e| e.to_string())
        })
        .expect("the table")
    }

    type Insert = Box<dyn FnMut(&duckdb::Connection) -> Result<(), String> + Send>;

    fn insert(a: i32) -> Insert {
        Box::new(move |c| {
            c.execute("INSERT INTO t VALUES (?)", [a])
                .map(drop)
                .map_err(|e| e.to_string())
        })
    }

    /// Writes queued while the writer is busy commit as one, each answered.
    #[test]
    fn writes_queued_together_commit_together() {
        let (_tmp, store) = store();
        execute(&store.root, "CREATE TABLE t(a INTEGER)").expect("a table");
        let before = db::commits(&store.root);
        let answers = queue_all(&store, (0..8).map(insert).collect());
        assert_eq!(answers, (0..8).map(|i| (i, Ok(()))).collect::<Vec<_>>());
        let after = db::commits(&store.root);
        assert_eq!(
            (after.0 - before.0, after.1 - before.1),
            (2, 2),
            "the busy job, then the eight in one, per file"
        );
        assert_eq!(values(&store), (0..8).collect::<Vec<_>>());
    }

    /// A write that fails inside a batch, an error DuckDB aborts the
    /// transaction on, is refused alone: the others are committed.
    #[test]
    fn a_failing_write_costs_its_batch_nothing() {
        let (_tmp, store) = store();
        execute(&store.root, "CREATE TABLE t(a INTEGER)").expect("a table");
        let failing: Insert = Box::new(|c| {
            c.execute("INSERT INTO t VALUES (2)", [])
                .map_err(|e| e.to_string())?;
            c.execute("INSERT INTO nowhere VALUES (1)", [])
                .map(drop)
                .map_err(|e| e.to_string())
        });
        let answers = queue_all(&store, vec![insert(1), failing, insert(3)]);
        assert_eq!(answers[0], (0, Ok(())));
        assert!(
            answers[1]
                .1
                .as_ref()
                .is_err_and(|why| why.contains("nowhere")),
            "{answers:?}"
        );
        assert_eq!(answers[2], (2, Ok(())));
        assert_eq!(values(&store), [1, 3], "the failed write's own row is gone");
    }

    /// Pieces queued while the writer is busy land in one ledger write, the
    /// ledger exactly as extends one by one leave it.
    #[test]
    fn persisted_pieces_land_as_one_ledger_write() {
        let (_tmp, store) = store();
        let (_other_tmp, other) = self::store();
        let key = series(Interval::Daily, Adjustment::Raw, taji_databento::provider());
        let pieces: Vec<(i64, i64)> = (0..3)
            .map(|k| (JAN_2_2024 + k * 2 * DAY, JAN_2_2024 + (k + 1) * 2 * DAY))
            .collect();
        let rows = |(from, to): (i64, i64)| vec![bar(from), bar(to - DAY)];
        let fetched = |(from, to): (i64, i64)| fetch(to, from, to, Decimal::new(1, 2));
        let mut expected = None;
        for &piece in &pieces {
            let p = other
                .seed(&key, &rows(piece), piece, false, fetched(piece), None, None)
                .expect("extended");
            expected = Some(p);
        }
        let release = busy(&store);
        for &piece in &pieces {
            let fetch = fetched(piece);
            store.seed_pull(&series_id(&key), &fetch).expect("a pull");
            let write = Piece::new(key.clone(), &rows(piece), piece, fetch.at_utc, None, None)
                .expect("a piece");
            store.extend(write).expect("queued");
        }
        drop(release);
        store.settled().expect("landed");
        let held = find_id(&store.root, &series_id(&key)).expect("written");
        assert_eq!(Some(held), expected);
    }

    /// `sql`'s one integer off the catalog.
    fn catalog_count(store: &Store, sql: &str) -> i64 {
        db::catalog(&store.root)
            .expect("the store")
            .read(|c| {
                c.query_row(sql, [], |r| r.get(0))
                    .map_err(|e| e.to_string())
            })
            .expect("a count")
    }

    /// Which row of `applied` the pull has, by its dataset's key.
    fn applied_errors(store: &Store, id: &str) -> Vec<Option<String>> {
        let dataset = layout::dataset_id(id);
        db::catalog(&store.root)
            .expect("the store")
            .read(|c| {
                let mut rows = c
                    .prepare("SELECT error FROM applied WHERE dataset = ? ORDER BY pull_id")
                    .map_err(|e| e.to_string())?;
                let rows = rows
                    .query_map([dataset], |r| r.get(0))
                    .map_err(|e| e.to_string())?;
                rows.collect::<Result<_, _>>().map_err(|e| e.to_string())
            })
            .expect("applied")
    }

    fn named(symbol: &str) -> Series {
        Series {
            symbol: symbol.into(),
            class: InstrumentClass::Equity,
            interval: Interval::Daily,
            adjustment: Adjustment::Raw,
            provider: taji_alpaca::provider(),
            session: EquitySession::Regular,
        }
    }

    /// A pull of `series` over `piece` answered `rows` rows, as the serve's.
    fn answered_pull(store: &Store, series: &Series, piece: (i64, i64), rows: usize) {
        costed_pull(store, series, piece, rows, Decimal::new(1, 2));
    }

    /// [`answered_pull`] at `cost_usd`.
    fn costed_pull(
        store: &Store,
        series: &Series,
        piece: (i64, i64),
        rows: usize,
        cost_usd: Decimal,
    ) {
        let id = series_id(series);
        store
            .pull(&PullAsk {
                at_utc: piece.1 + DAY,
                provider: series.provider.wire(),
                product: "bars",
                dataset: &id,
                ask: json!({
                    "symbol": series.symbol,
                    "class": series.class.wire(),
                    "interval": series.interval.wire(),
                    "adjustment": taji_brokerage::adjustment_word(series.adjustment),
                    "session": series.session.wire(),
                    "from": piece.0,
                    "to": piece.1,
                }),
                cost_usd,
            })
            .expect("begun")
            .answered(rows);
    }

    /// Eight pulls' applies queued together: one commit per file, each pull
    /// applied.
    #[test]
    fn eight_queued_applies_make_one_commit_per_file() {
        let (_tmp, store) = store();
        let piece = (JAN_2_2024, JAN_2_2024 + 2 * DAY);
        store.connect().expect("open");
        let symbols: Vec<String> = (0..8).map(|i| format!("S{i}")).collect();
        let before = db::commits(&store.root);
        let release = busy(&store);
        for symbol in &symbols {
            answered_pull(&store, &named(symbol), piece, 1);
            let write = Piece::new(named(symbol), &[bar(piece.0)], piece, piece.1, None, None)
                .expect("a piece");
            store.extend(write).expect("queued");
        }
        let (landed, ended) = std::sync::mpsc::channel();
        db::write(
            &store.root,
            db::Applying::default(),
            |_| Ok(()),
            |_, ()| Ok(()),
            move |_| {
                let _ = landed.send(());
            },
        )
        .expect("queued");
        drop(release);
        ended.recv().expect("the batch ended");
        let after = db::commits(&store.root);
        assert_eq!(
            (after.0 - before.0, after.1 - before.1),
            (2, 2),
            "the busy job, then the eight in one, per file"
        );
        for symbol in &symbols {
            assert_eq!(applied_errors(&store, &series_id(&named(symbol))), [None]);
            assert!(find_id(&store.root, &series_id(&named(symbol))).is_some());
        }
    }

    /// A poison pull in a batch: its `applied.error` set, the rest of the batch
    /// applied.
    #[test]
    fn a_poison_pull_is_marked_and_costs_its_batch_nothing() {
        let (_tmp, store) = store();
        let piece = (JAN_2_2024, JAN_2_2024 + 2 * DAY);
        let poison = named("POISON");
        let release = busy(&store);
        for symbol in ["A", "POISON", "B"] {
            answered_pull(&store, &named(symbol), piece, 1);
            let mut write = Piece::new(named(symbol), &[bar(piece.0)], piece, piece.1, None, None)
                .expect("a piece");
            if symbol == "POISON" {
                write.batch = RecordBatch::try_from_iter([(
                    "dataset",
                    Arc::new(Int64Array::from(vec![1_i64])) as ArrayRef,
                )])
                .expect("a batch no bars table takes");
            }
            store.extend(write).expect("queued");
        }
        drop(release);
        store.settled().expect("landed");
        let errors = applied_errors(&store, &series_id(&poison));
        assert_eq!(errors.len(), 1);
        assert!(errors[0].is_some(), "{errors:?}");
        assert!(find_id(&store.root, &series_id(&poison)).is_none());
        for symbol in ["A", "B"] {
            assert_eq!(applied_errors(&store, &series_id(&named(symbol))), [None]);
            assert!(find_id(&store.root, &series_id(&named(symbol))).is_some());
        }
    }

    /// Bodies that will not parse, a body that will not decompress and a format
    /// no parser reads each mark their pull and hold nothing, their range still
    /// to fetch; the pull beside them is applied, its rows and its coverage.
    #[test]
    fn a_body_that_will_not_parse_costs_only_its_pull() {
        let (_tmp, store) = store();
        let piece = (JAN_2_2024, JAN_2_2024 + 2 * DAY);
        let body = |text: &'static str| {
            pulls::Body::of(
                taji_alpaca::BARS_FORMAT,
                &[bytes::Bytes::from_static(text.as_bytes())],
            )
            .expect("a body")
        };
        let log = Pulls::open_for_test(&store.root);
        let seed =
            |symbol: &str, body| log.seed_body(&named(symbol), piece, Timeframe::Daily, body);
        seed("BAD", body("{\"bars\":{\"BAD\":[{\"t\":"));
        seed(
            "CORRUPT",
            pulls::Body {
                format: taji_alpaca::BARS_FORMAT,
                zstd: b"not zstd".to_vec(),
                len: 8,
            },
        );
        seed(
            "GOOD",
            body(
                r#"{"bars":{"GOOD":[{"t":"2024-01-02T05:00:00Z","o":10,"h":11,"l":9,"c":10.5,"v":100,"n":5,"vw":10}]}}"#,
            ),
        );
        seed(
            "LATER",
            pulls::Body {
                format: "alpaca.bars.v0",
                ..body("{}")
            },
        );
        drop(log);

        for symbol in ["BAD", "CORRUPT"] {
            let id = series_id(&named(symbol));
            let errors = applied_errors(&store, &id);
            assert!(
                matches!(errors.as_slice(), [Some(_)]),
                "{symbol} {errors:?}"
            );
            assert_ne!(errors[0].as_deref(), Some("no parser"));
            assert!(
                find_id(&store.root, &id).is_none(),
                "{symbol} is fetched again"
            );
        }
        let later = series_id(&named("LATER"));
        assert_eq!(
            applied_errors(&store, &later),
            [Some("no parser".to_string())]
        );

        let good = named("GOOD");
        assert_eq!(applied_errors(&store, &series_id(&good)), [None]);
        let held = find_id(&store.root, &series_id(&good)).expect("applied");
        assert_eq!(held.held(), [piece]);
        let read = store
            .read(&held, Timeframe::Daily, piece.0, piece.1)
            .expect("rows");
        assert_eq!(read.len(), 1);
        assert_eq!(read[0].time, JAN_2_2024, "stored at the day's UTC midnight");

        extended(&store, &named("BAD"), &[bar(piece.0)], piece, piece.1);
        assert_eq!(
            find_id(&store.root, &series_id(&named("BAD")))
                .expect("held")
                .held(),
            [piece]
        );
    }

    /// A run's reuse is keyed by the stamp: a series dumped and fetched anew never
    /// repeats one, whatever it now holds.
    #[test]
    fn a_stamp_is_never_repeated_after_a_dump() {
        let (_tmp, store) = store();
        let piece = (JAN_2_2024, JAN_2_2024 + 2 * DAY);
        let series = named("AAPL");
        let id = series_id(&series);
        let write = |bars: &[OHLCV]| extended(&store, &series, bars, piece, piece.1);
        write(&[bar(piece.0)]);
        let first = version(&store.root, &id).expect("held");
        store.dump(layout::dataset_id(&id)).expect("dumped");
        assert!(version(&store.root, &id).is_err(), "not held");
        write(&[bar(piece.0 + DAY)]);
        assert_ne!(version(&store.root, &id).expect("held"), first);
        let second = version(&store.root, &id).expect("held");
        write(&[bar(piece.0)]);
        assert_ne!(
            version(&store.root, &id).expect("held"),
            second,
            "a write moves it"
        );
    }

    #[test]
    fn a_restated_forget_moves_the_stamp() {
        let (_tmp, store) = store();
        let key = instrument(Some("AAPL"));
        let id = product_id(&key);
        store
            .write(&key, &[(1, "{}".into())], (0, 60), 100)
            .expect("rows");
        store.settled().expect("landed");
        let held = version(&store.root, &id).expect("held");
        store.forget_restated(&key).expect("forgotten");
        store.settled().expect("landed");
        assert_ne!(version(&store.root, &id).expect("its row stays"), held);
    }

    /// A restatement that answered nothing, and a metered one's wipe with no span,
    /// replace their series in a replay as they did live: what older pulls hold goes.
    #[test]
    fn a_replace_that_holds_no_rows_clears_the_series_on_replay() {
        let (_tmp, store) = store();
        let piece = (JAN_2_2024, JAN_2_2024 + 2 * DAY);
        let later = (piece.1, piece.1 + DAY);
        let body = |symbol: &str| {
            let text = format!(
                r#"{{"bars":{{"{symbol}":[{{"t":"2024-01-02T05:00:00Z","o":10,"h":11,"l":9,"c":10.5,"v":100,"n":5,"vw":10}}]}}}}"#
            );
            pulls::Body::of(taji_alpaca::BARS_FORMAT, &[bytes::Bytes::from(text)]).expect("a body")
        };
        let log = Pulls::open_for_test(&store.root);
        let lay = |symbol: &str, replace: (i64, i64)| {
            log.seed_body(&named(symbol), piece, Timeframe::Daily, body(symbol));
            log.replaced(log.seed_status("empty", &named(symbol), replace))
                .expect("marked");
        };
        lay("EMPTIED", later);
        lay("WIPED", (piece.0, piece.0));
        drop(log);

        let rows_of = |symbol: &str| -> i64 {
            let dataset = layout::dataset_id(&series_id(&named(symbol)));
            db::read(&store.root, move |c| {
                c.query_row(
                    "SELECT count(*) FROM bars_d WHERE dataset = ?",
                    [dataset],
                    |r| r.get(0),
                )
                .map_err(|e| e.to_string())
            })
            .expect("a count")
        };
        let emptied = find_id(&store.root, &series_id(&named("EMPTIED"))).expect("its span");
        assert_eq!(emptied.held(), [later]);
        assert_eq!(emptied.rows, 0);
        assert_eq!(rows_of("EMPTIED"), 0);
        let wiped = find_id(&store.root, &series_id(&named("WIPED"))).expect("its row");
        assert!(wiped.held().is_empty(), "{:?}", wiped.held());
        assert_eq!(rows_of("WIPED"), 0);
    }

    /// A kept answer a past life could not parse: an open whose parser reads it
    /// holds its rows and the pull stands `ok`; one that still does not marks the
    /// pull, its bytes and cost kept and its range to fetch.
    #[test]
    fn an_open_parses_an_unparsed_pull_again() {
        let (_tmp, store) = store();
        let piece = (JAN_2_2024, JAN_2_2024 + 2 * DAY);
        let body = |text: &'static str| {
            pulls::Body::of(
                taji_alpaca::BARS_FORMAT,
                &[bytes::Bytes::from_static(text.as_bytes())],
            )
            .expect("a body")
        };
        let log = Pulls::open_for_test(&store.root);
        log.seed_body(
            &named("GOOD"),
            piece,
            Timeframe::Daily,
            body(
                r#"{"bars":{"GOOD":[{"t":"2024-01-02T05:00:00Z","o":10,"h":11,"l":9,"c":10.5,"v":100,"n":5,"vw":10}]}}"#,
            ),
        );
        log.left_at("unparsed");
        log.seed_body(&named("BAD"), piece, Timeframe::Daily, body("not json"));
        log.left_at("unparsed");
        drop(log);

        let good = series_id(&named("GOOD"));
        assert_eq!(applied_errors(&store, &good), [None]);
        let held = find_id(&store.root, &good).expect("applied");
        assert_eq!(held.held(), [piece]);
        let read = store
            .read(&held, Timeframe::Daily, piece.0, piece.1)
            .expect("rows");
        assert_eq!(read.len(), 1);

        let bad = series_id(&named("BAD"));
        assert!(matches!(applied_errors(&store, &bad).as_slice(), [Some(_)]));
        assert!(find_id(&store.root, &bad).is_none());

        let rows = store.pull_rows().expect("the log");
        assert_eq!(rows[0].status, "ok", "{:?}", rows[0]);
        assert_eq!(rows[1].status, "unparsed", "{:?}", rows[1]);
        assert_eq!(rows[1].body.as_deref(), Some(&b"not json"[..]));
    }

    /// The pulls of a second life: every one in `applied` before the first read,
    /// an `empty` one's span held with no rows, `refused` and `lost` with no effect.
    #[test]
    fn every_pull_is_applied_before_the_first_read_on_reopen() {
        let (_tmp, store) = store();
        let log = Pulls::open_for_test(&store.root);
        let series = named("EMPTY");
        let piece = (JAN_2_2024, JAN_2_2024 + 2 * DAY);
        let begin = |status: &str, symbol: &str| {
            log.seed_status(status, &named(symbol), piece);
        };
        begin("empty", "EMPTY");
        begin("ok", "OK");
        begin("refused", "REFUSED");
        begin("pending", "LOST");
        drop(log);
        assert_eq!(catalog_count(&store, "SELECT count(*) FROM applied"), 4);
        let empty = find_id(&store.root, &series_id(&series)).expect("its coverage");
        assert_eq!(empty.held(), [piece]);
        assert_eq!(empty.rows, 0);
        assert_eq!(
            applied_errors(&store, &series_id(&named("OK"))),
            [Some("no parser".to_string())]
        );
        assert_eq!(
            applied_errors(&store, &series_id(&named("REFUSED"))),
            [None]
        );
        assert_eq!(applied_errors(&store, &series_id(&named("LOST"))), [None]);
        for symbol in ["OK", "REFUSED", "LOST"] {
            assert!(find_id(&store.root, &series_id(&named(symbol))).is_none());
        }
    }

    /// A clipped provider's `empty` minute pull replays to the span its serve held:
    /// the piece ends at the unrounded ceiling, and the minute starting before it
    /// is whole.
    #[test]
    fn an_empty_late_minute_pull_replays_to_the_minute_before_its_ceiling() {
        let (_tmp, store) = store();
        let series = Series {
            symbol: "MESH24".into(),
            class: InstrumentClass::Future,
            interval: Interval::OneMinute,
            adjustment: Adjustment::Raw,
            provider: taji_yahoo::provider(),
            session: EquitySession::Extended,
        };
        let id = series_id(&series);
        let at = JAN_31_1430 + 61;
        // Yahoo's future clip is 660 s: its ceiling at `at` is 14:20:01.
        let piece = (JAN_31_1430 - 3_600, at - 660);
        let log = Pulls::open_for_test(&store.root);
        log.local(
            &PullAsk {
                at_utc: at,
                provider: series.provider.wire(),
                product: "bars",
                dataset: &id,
                ask: json!({
                    "symbol": series.symbol,
                    "class": series.class.wire(),
                    "interval": series.interval.wire(),
                    "adjustment": taji_brokerage::adjustment_word(series.adjustment),
                    "session": series.session.wire(),
                    "from": piece.0,
                    "to": piece.1,
                    "timeframe": "1m",
                }),
                cost_usd: Decimal::ZERO,
            },
            0,
            None,
        )
        .expect("logged");
        drop(log);
        let held = find_id(&store.root, &id).expect("its coverage");
        assert_eq!(held.held(), [(piece.0, JAN_31_1430 - 540)]);
    }

    /// An `empty` pull's span, answered with rows by a later pull no parser reads,
    /// is not held after a rebuild: the rows are gone, so the span reads as a gap.
    #[test]
    fn a_later_answer_no_parser_reads_cuts_an_earlier_empty_pulls_coverage_on_replay() {
        let (_tmp, store) = store();
        let log = Pulls::open_for_test(&store.root);
        let series = named("GAP");
        let piece = (JAN_2_2024, JAN_2_2024 + 3 * DAY);
        log.seed_status("empty", &series, piece);
        log.seed_status("ok", &series, (JAN_2_2024 + DAY, JAN_2_2024 + 2 * DAY));
        drop(log);
        let held = find_id(&store.root, &series_id(&series)).expect("its coverage");
        assert_eq!(
            held.held(),
            [
                (JAN_2_2024, JAN_2_2024 + DAY),
                (JAN_2_2024 + 2 * DAY, piece.1)
            ]
        );
    }

    /// Delete the two derived files and reopen: the spend stands, and the catalog
    /// is what the log holds, the `empty` pull's coverage and every pull applied.
    #[test]
    fn a_rebuild_keeps_the_spend_and_the_catalog_of_the_log() {
        let tmp = tempfile::tempdir().expect("a root");
        let root = tmp.path().join("store");
        let first = std::process::Command::new(std::env::current_exe().expect("this test"))
            .args(["--exact", "hub::store::tests::rebuild_child", "--ignored"])
            .env("TAJI_STORE_CRASH_ROOT", &root)
            .output()
            .expect("the child");
        assert!(first.status.success(), "{first:?}");
        let spent = Store::new(root.clone());
        let before = read_only_spend(&root);
        for file in [catalog::FILE, FILE] {
            for suffix in ["", "-wal", "-shm", ".wal"] {
                let _ = fs::remove_file(root.join(format!("{file}{suffix}")));
            }
        }
        assert_eq!(spent.spend(), before);
        assert_eq!(before, Decimal::new(3, 2));
        assert_eq!(catalog_count(&spent, "SELECT count(*) FROM applied"), 3);
        let empty = find_id(&spent.root, &series_id(&named("EMPTY"))).expect("its coverage");
        assert_eq!(empty.held().len(), 1);
        assert!(find_id(&spent.root, &series_id(&named("AAPL"))).is_none());
        assert_eq!(
            applied_errors(&spent, &series_id(&named("AAPL"))),
            [Some("no parser".to_string())]
        );
    }

    /// `meta.schema` of the store at `root` set to `schema`, the file closed.
    fn set_schema(root: &Path, schema: i64) {
        let c = duckdb::Connection::open(root.join(FILE)).expect("the rows");
        c.execute("UPDATE meta SET schema = ?", [schema])
            .expect("stamped");
    }

    /// A store of an older schema is rebuilt from the log on open, not refused:
    /// the series reads to the bit under the same stamp and the spend stands.
    #[test]
    fn a_store_of_an_older_schema_is_rebuilt_from_the_log() {
        let (_tmp, store) = store();
        let root = store.root.clone();
        let table = Table {
            columns: vec!["a".into(), "b".into()],
            rows: vec![
                (JAN_2_2024, vec![0.1 + 0.2, f64::MIN_POSITIVE]),
                (JAN_2_2024 + DAY, vec![1e308, -0.0]),
            ],
        };
        let at_close = Available::LocalTime {
            local_time: "20:00".into(),
            zone: "UTC".into(),
        };
        let series = registered("vix1d", 1, at_close);
        write_table(&root, &series, &table).expect("the table");
        answered_pull(
            &store,
            &named("AAPL"),
            (JAN_2_2024, JAN_2_2024 + 2 * DAY),
            0,
        );
        store.settled().expect("landed");
        store.checkpoint().expect("folded");
        let (spent, stamp) = (store.spend(), version(&root, &series.id).expect("a stamp"));
        assert_eq!(spent, Decimal::new(1, 2));
        drop(store);
        set_schema(&root, db::SCHEMA - 1);

        let again = Store::new(root.clone());
        again.settled().expect("an older store opens");
        assert_eq!(read_table(&root, &series.id), Ok(table));
        assert_eq!(again.spend(), spent);
        assert_eq!(find_id(&root, &series.id).as_ref(), Some(&series));
        assert_eq!(version(&root, &series.id), Ok(stamp));
        drop(again);
        let c = duckdb::Connection::open(root.join(FILE)).expect("the rows");
        let held: i64 = c
            .query_row("SELECT max(schema) FROM meta", [], |r| r.get(0))
            .expect("a stamp");
        assert_eq!(held, db::SCHEMA);
    }

    /// What a damaged file holds in place of its bytes.
    fn damaged(file: &Path) -> [(&'static str, Vec<u8>); 3] {
        let whole = fs::read(file).expect("the file");
        [
            ("junk", b"not a database\n".repeat(1_000)),
            ("halved", whole[..whole.len() / 2].to_vec()),
            ("empty", Vec::new()),
        ]
    }

    fn unlogged(root: &Path, file: &str) {
        for suffix in [".wal", "-wal", "-shm"] {
            let _ = fs::remove_file(root.join(format!("{file}{suffix}")));
        }
    }

    /// `root`'s `file` overwritten, its logs gone.
    fn junk(root: &Path, file: &str) {
        unlogged(root, file);
        fs::write(root.join(file), "not a database\n".repeat(1_000)).expect("damaged");
    }

    /// The rows' file or the catalog's, damaged, is set aside and rebuilt from the
    /// log, each time beside those before it: the series reads to the bit and the
    /// spend stands.
    #[test]
    fn a_damaged_rows_or_catalog_file_is_set_aside_and_rebuilt() {
        for file in [FILE, catalog::FILE] {
            let (_tmp, store) = store();
            let root = store.root.clone();
            let table = Table {
                columns: vec!["a".into()],
                rows: vec![
                    (JAN_2_2024, vec![0.1 + 0.2]),
                    (JAN_2_2024 + DAY, vec![-0.0]),
                ],
            };
            let at_close = Available::LocalTime {
                local_time: "20:00".into(),
                zone: "UTC".into(),
            };
            let series = registered("vix1d", 1, at_close);
            write_table(&root, &series, &table).expect("the table");
            let piece = (JAN_2_2024, JAN_2_2024 + 2 * DAY);
            answered_pull(&store, &named("AAPL"), piece, 0);
            store.settled().expect("landed");
            store.checkpoint().expect("folded");
            let spent = store.spend();
            assert_eq!(spent, Decimal::new(1, 2));
            drop(store);

            let mut aside = Vec::new();
            for (how, bytes) in damaged(&root.join(file)) {
                unlogged(&root, file);
                fs::write(root.join(file), &bytes).expect("damaged");
                let again = Store::new(root.clone());
                again
                    .settled()
                    .unwrap_or_else(|e| panic!("{how} {file}: {e}"));
                assert_eq!(
                    read_table(&root, &series.id).as_ref(),
                    Ok(&table),
                    "{how} {file}"
                );
                assert_eq!(again.spend(), spent, "{how} {file}");
                again.checkpoint().expect("folded");
                drop(again);
                if !bytes.is_empty() {
                    aside.push(bytes);
                }
            }
            let kept =
                ["bad", "bad-2"].map(|as_| fs::read(root.join(format!("{file}.{as_}"))).ok());
            assert_eq!(
                kept.to_vec(),
                aside.into_iter().map(Some).collect::<Vec<_>>()
            );
        }
    }

    /// A damaged catalog is rebuilt beside the rows, those the log keeps no
    /// answer for among them: a pruned tape across a gap, a plugin's pushes, a
    /// vendor's and a stream's bars, a chain, a now history, a restated product.
    #[test]
    fn a_damaged_catalog_is_rebuilt_beside_the_rows() {
        let (_tmp, store) = store();
        let root = store.root.clone();
        let quotes = tape("catalog-lost-toy", DataProduct::Quotes);
        let settled = || store.settled().expect("landed");
        store.keep(&quotes, &seconds(100, 110), 110).expect("kept");
        settled();
        store.keep(&quotes, &seconds(500, 510), 510).expect("kept");
        settled();
        store.prune_tape(105).expect("pruned");
        let own = ProductKey {
            provider: quotes.provider,
            product: DataProduct::register(
                "catalog-lost-toy.prints",
                "",
                &[],
                Arc::new(arrow::datatypes::Schema::new(vec![
                    arrow::datatypes::Field::new(
                        "ts_utc",
                        arrow::datatypes::DataType::Int64,
                        false,
                    ),
                ])),
            )
            .expect("registered"),
            ..quotes.clone()
        };
        // As the host claims them: from the first held to now, and nothing beside a `history`.
        let answered = ProductKey {
            symbol: Some("QQQ".into()),
            ..own.clone()
        };
        for (from, to) in [(10, 20), (40, 50)] {
            for (key, span) in [(&own, (10, to + 5)), (&answered, (0, 0))] {
                (store.extend_rows(key, &seconds(from, to), span, to)).expect("pushed");
                settled();
            }
        }
        let news = ProductKey {
            product: DataProduct::News,
            ..quotes.clone()
        };
        store
            .write(&news, &seconds(100, 110), (100, 110), 110)
            .expect("written");
        settled();
        store.forget_restated(&news).expect("forgotten");
        settled();
        store
            .write(&news, &seconds(100, 104), (100, 110), 120)
            .expect("written");
        let piece = (JAN_2_2024, JAN_2_2024 + 2 * DAY);
        answered_pull(&store, &named("FETCHED"), piece, 2);
        for symbol in ["FETCHED", "STREAMED"] {
            let bars = [bar(piece.0), bar(piece.0 + DAY)];
            let write =
                Piece::new(named(symbol), &bars, piece, piece.1, None, None).expect("a piece");
            store.extend(write).expect("queued");
        }
        let chain = Chain {
            provider: quotes.provider,
            ..spy_chain(Some(2))
        };
        store.put_chain(&chain, &spy()).expect("held");
        for at in [100, 200] {
            (store.append(&instrument(Some("kind=x")), at, &json!({"n": at}))).expect("appended");
            settled();
        }
        store.checkpoint().expect("folded");
        let held = store.contents();
        drop(store);
        junk(&root, catalog::FILE);

        let again = Store::new(root.clone());
        let rebuilt = again.contents();
        for (table, rows) in &held {
            assert_eq!(rebuilt.get(table), Some(rows), "{table}");
        }
        assert!(root.join(format!("{}.bad", catalog::FILE)).exists());
        assert!(!root.join(format!("{FILE}.bad")).exists());
    }

    /// A pull whose rows never landed, its catalog damaged with it, is not held
    /// on the rows of an earlier one in its span: its range is to fetch.
    #[test]
    fn a_lost_write_is_not_held_by_the_rows_around_it() {
        let (_tmp, store) = store();
        let root = store.root.clone();
        let day = (JAN_2_2024, JAN_2_2024 + DAY);
        let write =
            Piece::new(named("AAPL"), &[bar(day.0)], day, day.1, None, None).expect("a piece");
        store.extend(write).expect("queued");
        store.settled().expect("landed");
        answered_pull(&store, &named("AAPL"), (day.0, day.1 + 2 * DAY), 3);
        store.checkpoint().expect("folded");
        drop(store);
        junk(&root, catalog::FILE);

        let again = Store::new(root.clone());
        again.settled().expect("open");
        let held = find_id(&root, &series_id(&named("AAPL"))).expect("its first day");
        assert_eq!((held.held(), held.rows), (&[][..], 1));
    }

    /// A damaged WAL is set aside alone: the rows it was to land in stay, the
    /// recorder's tape among them, held as far as they reach.
    #[test]
    fn a_damaged_wal_leaves_the_rows_beside_it() {
        let (_tmp, store) = store();
        let root = store.root.clone();
        let quotes = tape("wal-lost-toy", DataProduct::Quotes);
        store.keep(&quotes, &seconds(100, 110), 110).expect("kept");
        store.checkpoint().expect("folded");
        store.keep(&quotes, &seconds(110, 120), 120).expect("kept");
        store.settled().expect("landed");
        // As a crash leaves it: a close would fold the WAL.
        let c = db::conn(&root).expect("the rows");
        c.execute_batch("PRAGMA disable_checkpoint_on_shutdown")
            .expect("set");
        drop((c, store));
        let wal = root.join(format!("{FILE}.wal"));
        let mut bytes = fs::read(&wal).expect("the WAL");
        bytes[100..].fill(0xA5);
        fs::write(&wal, &bytes).expect("damaged");

        let again = Store::new(root.clone());
        assert_eq!(again.load(&quotes, 0, i64::MAX), Ok(seconds(100, 110)));
        assert_eq!(
            fs::read(root.join(format!("{FILE}.bad.wal"))).ok(),
            Some(bytes)
        );
        assert!(!root.join(format!("{FILE}.bad")).exists());
    }

    /// An older layout's rows are set aside whole, the recorder's tape, which the
    /// log cannot give back, among them.
    #[test]
    fn a_schema_upgrade_keeps_the_old_rows_aside() {
        let (_tmp, store) = store();
        let root = store.root.clone();
        let quotes = tape("upgrade-toy", DataProduct::Quotes);
        store.keep(&quotes, &seconds(100, 110), 110).expect("kept");
        store.checkpoint().expect("folded");
        drop(store);
        set_schema(&root, db::SCHEMA - 1);

        let again = Store::new(root.clone());
        assert!(again.load(&quotes, 0, i64::MAX).expect("read").is_empty());
        drop(again);
        let aside =
            duckdb::Connection::open(root.join(format!("{FILE}.bad"))).expect("the old rows");
        let rows: i64 = aside
            .query_row("SELECT count(*) FROM products", [], |r| r.get(0))
            .expect("a count");
        assert_eq!(rows, 10);
    }

    /// Nothing is set aside to be rebuilt from a log that does not open.
    #[test]
    fn a_damaged_log_sets_no_file_aside() {
        type Spoil = fn(&Path);
        let ways: [(&str, Spoil); 3] = [
            ("rows", |root| junk(root, FILE)),
            ("catalog", |root| junk(root, catalog::FILE)),
            ("an older layout", |root| set_schema(root, db::SCHEMA - 1)),
        ];
        for (how, spoil) in ways {
            let (_tmp, store) = store();
            let root = store.root.clone();
            let piece = (JAN_2_2024, JAN_2_2024 + 2 * DAY);
            answered_pull(&store, &named("AAPL"), piece, 0);
            store.checkpoint().expect("folded");
            drop(store);
            spoil(&root);
            junk(&root, pulls::FILE);
            let read = |file: &str| fs::read(root.join(file)).ok();
            let before = [FILE, catalog::FILE].map(read);
            let Err(Open::Failed(why)) = Store::new(root.clone()).connect() else {
                panic!("{how}: opened");
            };
            assert!(why.contains("pulls.db is damaged"), "{how}: {why}");
            assert!([FILE, catalog::FILE].map(read) == before, "{how}: moved");
        }
    }

    /// A new log starts with nothing applied: a purchase it records, lost before
    /// its rows were written, is replayed though the old log's pull of that
    /// number was applied.
    #[test]
    fn a_new_log_starts_with_nothing_applied() {
        let (_tmp, store) = store();
        let root = store.root.clone();
        let piece = (JAN_2_2024, JAN_2_2024 + 2 * DAY);
        for symbol in ["OLD1", "OLD2", "OLD3"] {
            answered_pull(&store, &named(symbol), piece, 0);
        }
        drop(store);
        let old = Store::new(root.clone());
        assert_eq!(applied_errors(&old, &series_id(&named("OLD1"))), [None]);
        old.checkpoint().expect("folded");
        drop(old);
        fs::rename(root.join(pulls::FILE), root.join("pulls.db.old")).expect("replaced");
        unlogged(&root, pulls::FILE);
        let new = Store::new(root.clone());
        new.settled().expect("a new log");
        drop(new);
        let log = Pulls::open_for_test(&root);
        log.seed_body(
            &named("BOUGHT"),
            piece,
            Timeframe::Daily,
            pulls::Body::of(
                taji_alpaca::BARS_FORMAT,
                &[bytes::Bytes::from_static(
                    br#"{"bars":{"BOUGHT":[{"t":"2024-01-02T05:00:00Z","o":10,"h":11,"l":9,"c":10.5,"v":100,"n":5,"vw":10}]}}"#,
                )],
            )
            .expect("a body"),
        );
        drop(log);

        let again = Store::new(root.clone());
        again.settled().expect("open");
        let held = find_id(&root, &series_id(&named("BOUGHT"))).expect("applied");
        assert_eq!((held.held(), held.rows), (&[piece][..], 1));
    }

    /// A damaged log is the person's to replace: the open names it, says what
    /// happened and what to do, and leaves all three files as they were.
    #[test]
    fn a_damaged_log_is_named_and_left() {
        let (_tmp, store) = store();
        let root = store.root.clone();
        let piece = (JAN_2_2024, JAN_2_2024 + 2 * DAY);
        answered_pull(&store, &named("AAPL"), piece, 0);
        store.settled().expect("landed");
        store.checkpoint().expect("folded");
        drop(store);
        let log = root.join(pulls::FILE);
        for (how, bytes) in damaged(&log).into_iter().filter(|(_, b)| !b.is_empty()) {
            unlogged(&root, pulls::FILE);
            fs::write(&log, &bytes).expect("damaged");
            let Err(Open::Failed(why)) = Store::new(root.clone()).connect() else {
                panic!("{how}: opened");
            };
            assert_eq!(
                why,
                format!(
                    "{} is damaged, and it is the only record of the data you paid for: restore \
                     it from a backup, or rename it and any pulls.db-wal beside it to start a new \
                     one",
                    log.display()
                ),
                "{how}"
            );
            assert_eq!(fs::read(&log).ok(), Some(bytes), "{how}");
            for file in [FILE, catalog::FILE] {
                assert!(root.join(file).exists(), "{how}: {file}");
                assert!(!root.join(format!("{file}.bad")).exists(), "{how}: {file}");
            }
        }
    }

    /// `flow.db` is outside the rebuild: a store of an older schema reopens with every segment read.
    #[test]
    fn a_store_of_an_older_schema_keeps_every_flow_segment() {
        use super::super::flow::db::tests::{T0, minute, recorded};
        let (_tmp, store) = store();
        let root = store.root.clone();
        let flow = store.flow().expect("flow.db");
        let item = taji_brokerage::read::parse_item("crypto:BTC/USD").expect("an item");
        let ds = flow.dataset(DataProduct::Depth, &item).expect("a dataset");
        for m in 0..3 {
            flow.seal(ds, &recorded("coinbase"), &minute(T0 + m * 60_000, m == 0))
                .expect("sealed");
        }
        let read = |flow: &Flow| {
            [0, 100, 1_000, 15_000].map(|tier| flow.segments(ds, tier, 0, i64::MAX, None))
        };
        let before = read(&flow);
        assert_eq!(before[1].as_ref().map(Vec::len), Ok(3));
        drop((flow, store));
        set_schema(&root, db::SCHEMA - 1);

        let again = Store::new(root.clone());
        again.settled().expect("an older store opens");
        let flow = again.flow().expect("flow.db");
        assert_eq!(flow.dataset(DataProduct::Depth, &item), Ok(ds));
        assert_eq!(read(&flow), before);
        drop((flow, again));
        let c = duckdb::Connection::open(root.join(FILE)).expect("the rows");
        let held: i64 = c
            .query_row("SELECT max(schema) FROM meta", [], |r| r.get(0))
            .expect("a stamp");
        assert_eq!(held, db::SCHEMA, "rebuilt");
    }

    /// Two stores at one in-memory root share one flow store, its reads seeing its seals.
    #[test]
    fn stores_at_one_root_share_their_flow_store() {
        use super::super::flow::db::tests::{T0, minute, recorded};
        let store = Store::own_memory();
        let flow = store.flow().expect("flow.db");
        let item = taji_brokerage::read::parse_item("crypto:BTC/USD").expect("an item");
        let ds = flow.dataset(DataProduct::Depth, &item).expect("a dataset");
        flow.seal(ds, &recorded("coinbase"), &minute(T0, true))
            .expect("sealed");
        let other = Store::new(store.root.clone()).flow().expect("flow.db");
        assert!(Arc::ptr_eq(&flow, &other));
        assert_eq!(other.covered(ds, 0, i64::MAX).map(|c| c.len()), Ok(1));
    }

    /// A store of a newer schema is refused, and its file is left as it was.
    #[test]
    fn a_store_of_a_newer_schema_is_refused_and_kept() {
        let (_tmp, store) = store();
        let root = store.root.clone();
        store.connect().expect("open");
        drop(store);
        set_schema(&root, db::SCHEMA + 1);
        let before = fs::read(root.join(FILE)).expect("the rows");

        let why = Store::new(root.clone())
            .connect()
            .expect_err("refused")
            .to_string();
        assert!(why.contains("newer"), "{why}");
        assert_eq!(fs::read(root.join(FILE)).expect("the rows"), before);
    }

    /// Deleting `taji.duckdb` alone, as the newer-store refusal says, takes the
    /// catalog with it, so no coverage names rows that are gone, the
    /// range is fetched again, and the log and its spend stand.
    #[test]
    fn deleting_the_rows_alone_rebuilds_the_catalog_from_the_log() {
        let tmp = tempfile::tempdir().expect("a root");
        let root = tmp.path().join("store");
        let first = std::process::Command::new(std::env::current_exe().expect("this test"))
            .args(["--exact", "hub::store::tests::rebuild_child", "--ignored"])
            .env("TAJI_STORE_CRASH_ROOT", &root)
            .output()
            .expect("the child");
        assert!(first.status.success(), "{first:?}");
        let before = read_only_spend(&root);
        assert_eq!(before, Decimal::new(3, 2));
        for suffix in ["", ".wal"] {
            let _ = fs::remove_file(root.join(format!("{FILE}{suffix}")));
        }
        let store = Store::new(root.clone());
        let series = named("AAPL");
        let id = series_id(&series);
        assert!(find_id(&root, &id).is_none(), "coverage with no rows");
        assert_eq!(applied_errors(&store, &id), [Some("no parser".to_string())]);
        assert_eq!(store.spend(), before);
        assert!(root.join(pulls::FILE).exists());
        let piece = (JAN_2_2024, JAN_2_2024 + 2 * DAY);
        answered_pull(&store, &series, piece, 1);
        extended(&store, &series, &[bar(piece.0)], piece, piece.1);
        assert_eq!(find_id(&root, &id).expect("held").held(), [piece]);
    }

    /// The first life of [`a_rebuild_keeps_the_spend_and_the_catalog_of_the_log`]:
    /// its process alone holds the store, and exits.
    #[test]
    #[ignore = "a rebuild test's child"]
    fn rebuild_child() {
        let Ok(root) = std::env::var("TAJI_STORE_CRASH_ROOT") else {
            return;
        };
        let store = Store::new(PathBuf::from(root));
        let piece = (JAN_2_2024, JAN_2_2024 + 2 * DAY);
        answered_pull(&store, &named("AAPL"), piece, 1);
        let write = Piece::new(named("AAPL"), &[bar(piece.0)], piece, piece.1, None, None)
            .expect("a piece");
        store.extend(write).expect("queued");
        answered_pull(&store, &named("EMPTY"), piece, 0);
        let write = Piece::new(named("EMPTY"), &[], piece, piece.1, None, None).expect("a piece");
        store.extend(write).expect("queued");
        answered_pull(&store, &named("LATER"), piece, 0);
        store.settled().expect("landed");
        store.checkpoint().expect("checkpointed");
    }

    /// `rows` over `piece`, fetched at `at`, written through [`Store::extend`]
    /// and landed.
    fn extended(store: &Store, series: &Series, rows: &[OHLCV], piece: (i64, i64), at: i64) {
        let write = Piece::new(series.clone(), rows, piece, at, None, None).expect("a piece");
        store.extend(write).expect("queued");
        store.settled().expect("landed");
    }

    /// `AAPL`'s daily rows in the store.
    fn aapl_rows(store: &Store) -> i64 {
        let dataset = layout::dataset_id(&series_id(&named("AAPL")));
        db::read(&store.root, move |c| {
            c.query_row(
                "SELECT count(*) FROM bars_d WHERE dataset = ?",
                [dataset],
                |r| r.get(0),
            )
            .map_err(|e| e.to_string())
        })
        .expect("a count")
    }

    /// `AAPL` pulled, written and applied.
    fn held_aapl(store: &Store, piece: (i64, i64)) {
        answered_pull(store, &named("AAPL"), piece, 1);
        extended(store, &named("AAPL"), &[bar(piece.0)], piece, piece.1);
    }

    /// A dump clears a dataset's rows and coverage, marks its `applied` rows
    /// dumped and keeps its pulls and the spend; an ask after it buys the dataset
    /// again, and only the new pull is applied clean.
    #[test]
    fn a_dump_clears_the_dataset_and_keeps_its_pulls_and_spend() {
        let (_tmp, store) = store();
        let piece = (JAN_2_2024, JAN_2_2024 + 2 * DAY);
        let id = series_id(&named("AAPL"));
        let dataset = layout::dataset_id(&id);
        let logged = |store: &Store| {
            db::pulls(&store.root)
                .expect("the log")
                .rows()
                .expect("rows")
                .len()
        };
        held_aapl(&store, piece);
        assert!(find_id(&store.root, &id).is_some());
        assert_eq!(aapl_rows(&store), 1);
        assert_eq!(store.added(&id), [piece]);
        let spent = store.spend();
        store.dump(dataset).expect("dumped");
        assert!(find_id(&store.root, &id).is_none(), "no coverage");
        assert_eq!(store.added(&id), [], "no span answered with rows");
        assert_eq!(aapl_rows(&store), 0, "no rows");
        assert_eq!(applied_errors(&store, &id), [Some(DUMPED.to_string())]);
        assert_eq!(
            (store.spend(), logged(&store)),
            (spent, 1),
            "the pull stays"
        );
        assert_eq!(store.dump(dataset), Err(Refused::Unknown));
        held_aapl(&store, piece);
        assert_eq!(find_id(&store.root, &id).expect("held").held(), [piece]);
        assert_eq!(aapl_rows(&store), 1);
        assert_eq!(
            applied_errors(&store, &id),
            [Some(DUMPED.to_string()), None],
            "the new pull alone clean"
        );
        assert_eq!((store.spend(), logged(&store)), (spent * Decimal::TWO, 2));
    }

    /// A source seated at another version of its plugin loses the free rows held
    /// of the products named, and keeps a paid answer; another provider's stand.
    /// The first version seen drops none, and a dataset a fetch holds is dropped
    /// at the next seat.
    #[test]
    fn a_new_version_of_a_source_drops_its_free_rows_and_keeps_a_paid_answer() {
        let (_tmp, store) = store();
        let piece = (JAN_2_2024, JAN_2_2024 + 2 * DAY);
        let free = named("FREE");
        let other = Series {
            provider: taji_schwab::provider(),
            ..free.clone()
        };
        let hold = |series: &Series, cost: Decimal| {
            costed_pull(&store, series, piece, 1, cost);
            extended(&store, series, &[bar(piece.0)], piece, piece.1);
        };
        hold(&free, Decimal::ZERO);
        hold(&other, Decimal::ZERO);
        hold(&named("PAID"), Decimal::new(1, 2));
        let held = || {
            [&free, &named("PAID"), &other]
                .map(|series| find_id(&store.root, &series_id(series)).is_some())
        };
        let seat = |version: &str, products: &[&str]| {
            store.reread(free.provider.wire(), version, products)
        };
        for _ in 0..2 {
            assert_eq!(seat("0.1.0", &["bars"]), Ok(()));
            assert_eq!(held(), [true; 3]);
        }
        let claim = store.fetching(&free).claim(&[piece]).expect("free");
        assert!(seat("0.2.0", &["bars"]).is_err());
        assert_eq!(held(), [true; 3]);
        drop(claim);
        assert_eq!(seat("0.2.0", &["bars"]), Ok(()));
        assert_eq!(held(), [false, true, true]);
        hold(&free, Decimal::ZERO);
        assert_eq!(seat("0.2.0", &["bars"]), Ok(()));
        assert_eq!(seat("0.3.0", &["earnings"]), Ok(()));
        assert_eq!(held(), [true; 3]);
    }

    /// A claim or a `pending` pull on the dataset refuses its dump.
    #[test]
    fn a_dump_waits_out_a_fetch_in_flight() {
        let (_tmp, store) = store();
        let piece = (JAN_2_2024, JAN_2_2024 + 2 * DAY);
        let series = named("AAPL");
        let dataset = layout::dataset_id(&series_id(&series));
        held_aapl(&store, piece);
        let claim = store.fetching(&series).claim(&[piece]).expect("free");
        assert_eq!(store.dump(dataset), Err(Refused::Busy));
        drop(claim);
        let pending = store
            .pull(&PullAsk {
                at_utc: piece.1,
                provider: series.provider.wire(),
                product: "bars",
                dataset: &series_id(&series),
                ask: json!({}),
                cost_usd: Decimal::ZERO,
            })
            .expect("begun");
        assert_eq!(store.dump(dataset), Err(Refused::Busy));
        drop(pending);
        assert_eq!(store.dump(dataset), Ok(()));
    }

    /// The dump children: `dump` holds `AAPL` and dumps it, `newer` pulls it again
    /// with an `empty` answer. Run by the dump tests below.
    #[test]
    #[ignore = "a dump test's child"]
    fn dump_child() {
        let Ok(root) = std::env::var("TAJI_STORE_CRASH_ROOT") else {
            return;
        };
        let store = Store::new(PathBuf::from(root));
        let piece = (JAN_2_2024, JAN_2_2024 + 2 * DAY);
        if std::env::var("TAJI_STORE_DUMP_STEP").is_ok_and(|step| step == "newer") {
            answered_pull(&store, &named("AAPL"), piece, 0);
            return;
        }
        held_aapl(&store, piece);
        store
            .dump(layout::dataset_id(&series_id(&named("AAPL"))))
            .expect("dumped");
        store.checkpoint().expect("checkpointed");
    }

    /// `steps` run in a child each, in a new root.
    fn dump_lives(steps: &[&str]) -> (tempfile::TempDir, Store) {
        let tmp = tempfile::tempdir().expect("a root");
        let root = tmp.path().join("store");
        for step in steps {
            let status = std::process::Command::new(std::env::current_exe().expect("this test"))
                .args(["--exact", "hub::store::tests::dump_child", "--ignored"])
                .env("TAJI_STORE_CRASH_ROOT", &root)
                .env("TAJI_STORE_DUMP_STEP", step)
                .output()
                .expect("the child")
                .status;
            assert!(status.success(), "{step}: {status:?}");
        }
        (tmp, Store::new(root))
    }

    /// Both derived files deleted after a dump: the rebuild does not bring the
    /// dataset back, its pull taken in as dumped, and a pull after the dump does.
    #[test]
    fn a_rebuild_does_not_resurrect_a_dump_but_a_newer_pull_stands() {
        for (steps, held) in [(vec!["dump"], false), (vec!["dump", "newer"], true)] {
            let (_tmp, store) = dump_lives(&steps);
            for file in [catalog::FILE, FILE] {
                for suffix in ["", "-wal", "-shm", ".wal"] {
                    let _ = fs::remove_file(store.root.join(format!("{file}{suffix}")));
                }
            }
            let found = find_id(&store.root, &series_id(&named("AAPL")));
            assert_eq!(found.is_some(), held, "{steps:?}");
            assert_eq!(
                catalog_count(&store, "SELECT count(*) FROM applied WHERE error IS NULL"),
                i64::from(held),
                "{steps:?}"
            );
            assert_eq!(
                applied_errors(&store, &series_id(&named("AAPL")))[0],
                Some(DUMPED.to_string()),
                "{steps:?}"
            );
            assert_eq!(aapl_rows(&store), 0, "{steps:?}");
            assert_eq!(read_only_pulls(&store.root), steps.len() as i64);
        }
    }

    /// A registered table, an empty one and a file read as before off `pulls.db`
    /// alone, to the bit and under the same stamp, and a dumped one stays gone.
    #[test]
    fn a_rebuild_brings_back_what_was_registered() {
        let (_tmp, store) = store();
        let root = store.root.clone();
        let table = Table {
            columns: vec!["a".into(), "b".into()],
            rows: vec![
                (JAN_2_2024, vec![0.1 + 0.2, f64::MIN_POSITIVE]),
                (JAN_2_2024 + DAY, vec![1e308, -0.0]),
            ],
        };
        let at_close = Available::LocalTime {
            local_time: "20:00".into(),
            zone: "UTC".into(),
        };
        let series = registered("vix1d", 1, at_close.clone());
        write_table(&root, &series, &table).expect("the table");
        let none = Provenance {
            rows: 0,
            ..registered("none", 1, at_close.clone())
        };
        let nothing = Table {
            columns: vec!["a".into()],
            rows: Vec::new(),
        };
        write_table(&root, &none, &nothing).expect("the empty table");
        let dumped = registered("dumped", 1, at_close.clone());
        write_table(&root, &dumped, &table).expect("the dumped table");
        store
            .dump(layout::dataset_id(&dumped.id))
            .expect("the dump");
        let mut file = registered("notes", 1, at_close.clone());
        file.rows = 0;
        if let Origin::Custom(custom) = &mut file.origin {
            custom.kind = Kind::File;
            custom.columns = Vec::new();
            custom.available = None;
        }
        write_bytes(&root, &file, "notes.txt", b"the bytes").expect("the file");
        let stamp = version(&root, &series.id).expect("a stamp");
        store.settled().expect("landed");
        store.checkpoint().expect("folded");

        let tmp = tempfile::tempdir().expect("a root");
        fs::copy(root.join(pulls::FILE), tmp.path().join(pulls::FILE)).expect("the log");
        let again = Store::new(tmp.path().to_path_buf());
        let root = &again.root;
        again.settled().expect("open");
        assert_eq!(read_table(root, &series.id), Ok(table.clone()));
        assert_eq!(find_id(root, &series.id).as_ref(), Some(&series));
        assert_eq!(version(root, &series.id), Ok(stamp));
        assert_eq!(read_table(root, &none.id), Ok(nothing));
        assert_eq!(find_id(root, &none.id).as_ref(), Some(&none));
        assert!(find_id(root, &dumped.id).is_none());
        assert!(read_table(root, &dumped.id).is_err());
        assert_eq!(find_id(root, &file.id).as_ref(), Some(&file));
        let dataset = layout::dataset_id(&file.id);
        let held: (String, Vec<u8>) = db::read(root, move |c| {
            c.query_row(
                "SELECT name, bytes FROM files WHERE dataset = ?",
                [dataset],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .map_err(|e| e.to_string())
        })
        .expect("its row");
        assert_eq!(held, ("notes.txt".to_string(), b"the bytes".to_vec()));
        for id in [&series.id, &none.id, &file.id] {
            assert_eq!(applied_errors(&again, id), [None], "{id}");
        }
    }

    /// The registration bodies `pulls.db` keeps, inline in a pull or apart.
    fn kept_bodies(store: &Store) -> i64 {
        let c = rusqlite::Connection::open(store.root.join(pulls::FILE)).expect("the log");
        let inline: i64 = c
            .query_row(
                "SELECT count(*) FROM pulls WHERE product = 'series' AND body IS NOT NULL",
                [],
                |r| r.get(0),
            )
            .expect("a count");
        let apart: bool = c
            .query_row(
                "SELECT count(*) > 0 FROM sqlite_master WHERE name = 'bodies'",
                [],
                |r| r.get(0),
            )
            .expect("a count");
        let apart: i64 = if apart {
            c.query_row("SELECT count(*) FROM bodies", [], |r| r.get(0))
                .expect("a count")
        } else {
            0
        };
        inline + apart
    }

    /// The same bytes registered under two rules are one body in the log; it stays
    /// while either version does and goes with the dump of the second. Each step
    /// rebuilds to what the live store holds.
    #[test]
    fn a_registered_body_is_kept_once_and_freed_by_the_last_dump_of_it() {
        let (_tmp, store) = store();
        let root = store.root.clone();
        let table = Table {
            columns: vec!["value".into()],
            rows: vec![(JAN_2_2024, vec![1.5]), (JAN_2_2024 + DAY, vec![2.5])],
        };
        let at_eight = |zone: &str| Available::LocalTime {
            local_time: "20:00".into(),
            zone: zone.into(),
        };
        let one = registered("vix1d", 1, at_eight("UTC"));
        let two = registered("vix1d", 2, at_eight("America/New_York"));
        write_table(&root, &one, &table).expect("version 1");
        write_table(&root, &two, &table).expect("version 2");
        assert_eq!(kept_bodies(&store), 1, "one body for two versions");
        store.assert_rebuilds();
        store
            .dump(layout::dataset_id(&one.id))
            .expect("version 1 dumped");
        assert_eq!(kept_bodies(&store), 1, "version 2 still holds it");
        store.assert_rebuilds();
        assert_eq!(read_table(&root, &two.id), Ok(table));
        store
            .dump(layout::dataset_id(&two.id))
            .expect("version 2 dumped");
        assert_eq!(kept_bodies(&store), 0, "freed");
        store.assert_rebuilds();
    }

    /// The log's pull count, read from its file with no store open.
    fn read_only_pulls(root: &Path) -> i64 {
        rusqlite::Connection::open(root.join(pulls::FILE))
            .expect("the log")
            .query_row("SELECT count(*) FROM pulls", [], |r| r.get(0))
            .expect("a count")
    }

    /// The log's spend, read from its file with no store open.
    fn read_only_spend(root: &Path) -> Decimal {
        let c = rusqlite::Connection::open(root.join(pulls::FILE)).expect("the log");
        let mut costs = c.prepare("SELECT cost_usd FROM pulls").expect("costs");
        let costs = costs
            .query_map([], |r| r.get::<_, String>(0))
            .expect("costs");
        costs.map(|cost| d(&cost.expect("a cost"))).sum()
    }

    /// `catalog.db` is STRICT, foreign keys on, WAL at `NORMAL`, and
    /// nothing of the catalog left in DuckDB.
    #[test]
    fn the_catalog_is_strict_and_duckdb_keeps_only_rows() {
        let (tmp, store) = store();
        store.connect().expect("open");
        let tables = [
            "bars",
            "bar_spans",
            "chains",
            "chain_days",
            "events",
            "event_spans",
            "series",
            "files",
            "applied",
        ];
        db::catalog(&store.root)
            .expect("the store")
            .read(|c| {
                for table in tables {
                    let strict: i64 = c
                        .query_row(
                            "SELECT strict FROM pragma_table_list WHERE name = ?",
                            [table],
                            |r| r.get(0),
                        )
                        .map_err(|e| format!("{table}: {e}"))?;
                    assert_eq!(strict, 1, "{table}");
                }
                let pragma = |name: &str| -> String {
                    c.query_row(&format!("PRAGMA {name}"), [], |r| {
                        r.get::<_, rusqlite::types::Value>(0)
                    })
                    .map(|v| match v {
                        rusqlite::types::Value::Integer(n) => n.to_string(),
                        rusqlite::types::Value::Text(t) => t,
                        v => format!("{v:?}"),
                    })
                    .expect("a pragma")
                };
                assert_eq!(pragma("journal_mode"), "wal");
                assert_eq!(pragma("synchronous"), "1");
                assert_eq!(pragma("foreign_keys"), "1");
                let view: i64 = c
                    .query_row(
                        "SELECT count(*) FROM sqlite_master WHERE type = 'view' AND name = 'datasets'",
                        [],
                        |r| r.get(0),
                    )
                    .map_err(|e| e.to_string())?;
                assert_eq!(view, 1);
                Ok(())
            })
            .expect("the schema");
        assert!(tmp.path().join("store").join(catalog::FILE).exists());
        let gone: i64 = db::read(&store.root, |c| {
            c.query_row(
                "SELECT count(*) FROM information_schema.tables \
                 WHERE table_name IN ('datasets', 'held', 'fetches')",
                [],
                |r| r.get(0),
            )
            .map_err(|e| e.to_string())
        })
        .expect("DuckDB's tables");
        assert_eq!(gone, 0);
    }

    /// An in-memory store's catalog is a memdb database, no file under its root.
    #[test]
    fn a_memory_stores_catalog_is_no_file() {
        let store = Store::memory();
        extended(
            &store,
            &named("MEMORY"),
            &[bar(JAN_2_2024)],
            (JAN_2_2024, JAN_2_2024 + DAY),
            JAN_2_2024,
        );
        assert!(find_id(&store.root, &series_id(&named("MEMORY"))).is_some());
        assert!(!store.root.join(catalog::FILE).exists());
    }

    /// `chains` holds `chain_fields()` by name and type, a decimal at its
    /// [`chain::width`], after its own five columns: rows append by position,
    /// so a drift would land a figure in its neighbour's column.
    #[test]
    fn the_chains_table_is_chain_fields_in_order() {
        use arrow::datatypes::DataType;
        fn duck(t: &DataType) -> String {
            match t {
                DataType::Utf8 => "VARCHAR".into(),
                DataType::Date32 => "DATE".into(),
                DataType::Boolean => "BOOLEAN".into(),
                DataType::Decimal128(p, s) => format!("DECIMAL({p},{s})"),
                // `ts` is µs in the store, as `ts_us` is.
                DataType::Timestamp(..) => "BIGINT".into(),
                DataType::List(f) => format!("{}[]", duck(f.data_type())),
                // A rung's decimals stay as the batch has them: nested, never narrowed.
                DataType::Struct(_) => {
                    r#"STRUCT("from" DECIMAL(38,10), "increment" DECIMAL(38,10))"#.into()
                }
                other => panic!("{other}: no store type"),
            }
        }
        let (_tmp, store) = store();
        let c = db::conn(&store.root).expect("the store");
        let mut statement = c
            .prepare("SELECT column_name, column_type FROM (DESCRIBE chains)")
            .expect("describe");
        let held: Vec<(String, String)> = statement
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
            .expect("columns")
            .collect::<Result<_, _>>()
            .expect("rows");
        let want: Vec<(String, String)> = taji_brokerage::read::chain_fields()
            .iter()
            .map(|f| match f.data_type() {
                DataType::Decimal128(..) => {
                    let (p, s) = chain::width(f.name());
                    (f.name().clone(), format!("DECIMAL({p},{s})"))
                }
                t => (f.name().clone(), duck(t)),
            })
            .collect();
        assert_eq!(held[5..], want[..]);
    }

    /// A range product's span is its one `held` row, as a series' coverage is.
    #[test]
    fn a_range_product_keeps_its_span_in_held() {
        let (_tmp, store) = store();
        let key = ProductKey {
            provider: taji_alpaca::provider(),
            product: DataProduct::Trades,
            class: InstrumentClass::Equity,
            symbol: Some("AAPL".into()),
            session: EquitySession::Regular,
            asked: None,
        };
        store
            .write(&key, &[(1, "{}".into())], (1, 30), 100)
            .expect("rows");
        store.settled().expect("landed");
        let id = layout::dataset_id(&product_id(&key));
        let span = db::catalog(&store.root)
            .expect("the store")
            .read(|c| catalog::range_span(c, id))
            .expect("the span");
        assert_eq!(span, Some((1, 30)));
        assert_eq!(
            store.range(&key).map(|h| (h.from_utc, h.to_utc)),
            Some((1, 30))
        );
    }

    /// A plugin's own products are held to their cap across their keys, the
    /// oldest instants dropped first and each span starting past them; its
    /// core products are not.
    #[test]
    fn a_plugins_own_products_drop_their_oldest_rows_past_its_cap() {
        use arrow::datatypes::{DataType, Field, Schema};
        let (_tmp, store) = store();
        let provider = ProviderId::register("trim-toy").expect("an id");
        let levels = DataProduct::register(
            "trim-toy.levels",
            "",
            &[],
            Arc::new(Schema::new(vec![Field::new(
                "ts_utc",
                DataType::Int64,
                false,
            )])),
        )
        .expect("registered");
        let key = |product, asked: &str| ProductKey {
            provider,
            product,
            class: InstrumentClass::Index,
            symbol: Some("$TOY".into()),
            session: EquitySession::Regular,
            asked: Some(asked.into()),
        };
        let (a, b) = (key(levels, "lens=a"), key(levels, "lens=b"));
        let core = key(DataProduct::Trades, "x");
        // Each row's text is 13 bytes.
        let row = |ts: i64| (ts, format!("{{\"ts_utc\":{ts}}}"));
        let held = |key: &ProductKey| {
            store.settled().expect("landed");
            let span = store.range(key).map(|h| (h.from_utc, h.to_utc));
            (store.load(key, 0, 100).expect("loaded"), span)
        };
        store
            .write(&a, &[row(10), row(20), row(30)], (10, 31), 0)
            .expect("a");
        store
            .write(&b, &[row(20), row(40)], (20, 41), 0)
            .expect("b");
        store.write(&core, &[row(5)], (5, 6), 0).expect("core");
        store.settled().expect("landed");

        store.trim(provider, 52).expect("trimmed");
        assert_eq!(held(&a), (vec![row(20), row(30)], Some((11, 31))));
        assert_eq!(held(&b), (vec![row(20), row(40)], Some((20, 41))));
        store.trim(provider, 26).expect("trimmed");
        assert_eq!(held(&a), (vec![row(30)], Some((21, 31))));
        assert_eq!(held(&b), (vec![row(40)], Some((21, 41))));
        store.trim(provider, 26).expect("nothing past it");
        assert_eq!(held(&b), (vec![row(40)], Some((21, 41))));
        assert_eq!(held(&core), (vec![row(5)], Some((5, 6))));
    }

    /// A plugin's own product keeps every identical row a write carries, in
    /// `ts_ms` order within a second; a write again of the same rows restates
    /// them, and only a copy past those held is added.
    #[test]
    fn a_plugin_products_identical_rows_are_each_kept_in_instant_order() {
        use arrow::datatypes::{DataType, Field, Schema};
        let (_tmp, store) = store();
        let key = ProductKey {
            provider: ProviderId::register("twin-toy").expect("an id"),
            product: DataProduct::register(
                "twin-toy.prints",
                "",
                &[],
                Arc::new(Schema::new(vec![
                    Field::new("ts_utc", DataType::Int64, false),
                    Field::new("ts_ms", DataType::Int64, false),
                ])),
            )
            .expect("registered"),
            class: InstrumentClass::Index,
            symbol: Some("$TOY".into()),
            session: EquitySession::Regular,
            asked: None,
        };
        let row = |ms: i64, p: &str| {
            (
                10,
                format!("{{\"ts_utc\":10,\"ts_ms\":{ms},\"p\":\"{p}\"}}"),
            )
        };
        let (a, b) = (row(328, "1"), row(614, "1"));
        let held = || {
            store.settled().expect("landed");
            store.load(&key, 0, 100).expect("loaded")
        };
        let write = |rows: &[(i64, String)]| {
            store.write(&key, rows, (10, 11), 0).expect("written");
        };
        write(&[b.clone(), a.clone(), b.clone()]);
        assert_eq!(held(), [a.clone(), b.clone(), b.clone()]);
        write(&[b.clone(), a.clone(), b.clone()]);
        assert_eq!(held(), [a.clone(), b.clone(), b.clone()]);
        write(&[b.clone(), b.clone(), b.clone()]);
        assert_eq!(held(), [a, b.clone(), b.clone(), b]);
    }

    /// A push is new events: an identical row pushed again at the same instant
    /// is a row of its own, where a write of it restates the held one.
    #[test]
    fn a_pushed_twin_in_a_later_push_is_a_row_of_its_own() {
        use arrow::datatypes::{DataType, Field, Schema};
        let (_tmp, store) = store();
        let key = ProductKey {
            provider: ProviderId::register("push-twin-toy").expect("an id"),
            product: DataProduct::register(
                "push-twin-toy.prints",
                "",
                &[],
                Arc::new(Schema::new(vec![
                    Field::new("ts_utc", DataType::Int64, false),
                    Field::new("ts_ms", DataType::Int64, false),
                ])),
            )
            .expect("registered"),
            class: InstrumentClass::Index,
            symbol: Some("$TOY".into()),
            session: EquitySession::Regular,
            asked: None,
        };
        let a = (10, "{\"ts_utc\":10,\"ts_ms\":328}".to_string());
        let held = || {
            store.settled().expect("landed");
            store.load(&key, 0, 100).expect("loaded")
        };
        store
            .extend_rows(&key, std::slice::from_ref(&a), (10, 11), 0)
            .expect("pushed");
        store
            .extend_rows(&key, std::slice::from_ref(&a), (10, 11), 0)
            .expect("pushed");
        assert_eq!(held(), [a.clone(), a.clone()]);
        store
            .write(&key, std::slice::from_ref(&a), (10, 11), 0)
            .expect("restated");
        assert_eq!(held(), [a.clone(), a]);
    }

    /// Adjacent pushes of a plugin's own product grow one pull, its newest
    /// answer the last push's; a push past a gap logs a second.
    #[test]
    fn adjacent_pushes_of_an_own_product_are_one_pull() {
        let (_tmp, store) = store();
        let key = ProductKey {
            provider: ProviderId::register("run-toy").expect("an id"),
            product: DataProduct::register(
                "run-toy.levels",
                "",
                &[],
                Arc::new(arrow::datatypes::Schema::new(vec![
                    arrow::datatypes::Field::new(
                        "ts_utc",
                        arrow::datatypes::DataType::Int64,
                        false,
                    ),
                ])),
            )
            .expect("registered"),
            class: InstrumentClass::Index,
            symbol: Some("$TOY".into()),
            session: EquitySession::Regular,
            asked: None,
        };
        let dataset = layout::dataset_id(&product_id(&key));
        let push = |ts: i64, from: i64| {
            let row = (ts, format!("{{\"ts_utc\":{ts}}}"));
            store
                .write(&key, &[row], (from, ts + 1), ts)
                .expect("pushed");
            store.settled().expect("landed");
            (store.pull_rows().expect("the log").into_iter())
                .filter(|pull| pull.dataset == dataset)
                .map(|pull| (pull.rows, pull.ask["from"].clone(), pull.ask["to"].clone()))
                .collect::<Vec<_>>()
        };
        push(10, 10);
        push(11, 10);
        assert_eq!(push(12, 10), vec![(Some(3), json!(10), json!(13))]);
        assert_eq!(store.range(&key).map(|h| h.fetched_at_utc), Some(12));
        assert_eq!(
            push(20, 20),
            vec![
                (Some(3), json!(10), json!(13)),
                (Some(1), json!(20), json!(21))
            ]
        );
    }

    fn tape(provider: &str, product: DataProduct) -> ProductKey {
        ProductKey::tape(
            ProviderId::register(provider).expect("an id"),
            product,
            &spy(),
        )
        .expect("a class")
    }

    fn seconds(from: i64, to: i64) -> Vec<(i64, String)> {
        (from..to).map(|s| (s, format!("{{\"s\":{s}}}"))).collect()
    }

    /// 120 keeps of one tape, a second apart, are one free pull of 120 rows.
    #[test]
    fn tape_store_a_run_of_keeps_is_one_pull() {
        let (_tmp, store) = store();
        let key = tape("tape-run-toy", DataProduct::Quotes);
        let dataset = layout::dataset_id(&product_id(&key));
        for (s, row) in seconds(1_000, 1_120) {
            store.keep(&key, &[(s, row)], s + 1).expect("kept");
            store.settled().expect("landed");
        }
        let pulls: Vec<_> = (store.pull_rows().expect("the log").into_iter())
            .filter(|pull| pull.dataset == dataset)
            .map(|pull| {
                (
                    pull.rows,
                    pull.cost_usd,
                    pull.ask["from"].clone(),
                    pull.ask["to"].clone(),
                )
            })
            .collect();
        assert_eq!(
            pulls,
            [(Some(120), Decimal::ZERO, json!(1_000), json!(1_120))]
        );
        assert_eq!(
            store.load(&key, 0, i64::MAX).expect("loaded"),
            seconds(1_000, 1_120)
        );
    }

    /// Holders list each provider's first instant and rows, the one whose rows
    /// reach latest first, and no other product's or symbol's; a kept span runs
    /// across a gap.
    #[test]
    fn tape_store_holders_order_by_reach() {
        let (_tmp, store) = store();
        let early = tape("tape-early-toy", DataProduct::Quotes);
        let late = tape("tape-late-toy", DataProduct::Quotes);
        store.keep(&early, &seconds(100, 110), 110).expect("kept");
        store.keep(&late, &seconds(50, 53), 200).expect("kept");
        store.keep(&late, &seconds(198, 200), 200).expect("kept");
        store
            .keep(
                &tape("tape-depth-toy", DataProduct::Depth),
                &seconds(500, 510),
                510,
            )
            .expect("kept");
        let qqq = ProductKey::tape(
            early.provider,
            DataProduct::Quotes,
            &"equity:QQQ".parse().unwrap(),
        )
        .expect("a class");
        store.keep(&qqq, &seconds(900, 910), 910).expect("kept");
        store.settled().expect("landed");
        assert_eq!(
            store.tape_holders(DataProduct::Quotes, &spy()),
            [(late.provider, 50, 5), (early.provider, 100, 10)]
        );
        assert!(store.tape_holders(DataProduct::Trades, &spy()).is_empty());
        let across = [seconds(50, 53), seconds(198, 200)].concat();
        assert_eq!(store.load(&late, 0, i64::MAX).expect("loaded"), across);
    }

    /// A prune drops the tape's rows before the cut, moving each span's start
    /// and count, and leaves every other dataset whole.
    #[test]
    fn tape_store_prune_drops_only_tape_rows_before_the_cut() {
        let (_tmp, store) = store();
        let quotes = tape("tape-prune-toy", DataProduct::Quotes);
        let trades = tape("tape-prune-toy", DataProduct::Trades);
        let news = ProductKey {
            product: DataProduct::News,
            ..quotes.clone()
        };
        store.keep(&quotes, &seconds(100, 110), 110).expect("kept");
        store.keep(&trades, &seconds(100, 103), 110).expect("kept");
        store
            .write(&news, &seconds(100, 110), (100, 110), 110)
            .expect("written");
        store.settled().expect("landed");
        store.prune_tape(105).expect("pruned");
        store.settled().expect("landed");
        assert_eq!(
            store.load(&quotes, 0, i64::MAX).expect("loaded"),
            seconds(105, 110)
        );
        let span = |key: &ProductKey| store.range(key).map(|held| (held.from_utc, held.to_utc));
        assert_eq!(span(&quotes), Some((105, 110)));
        assert_eq!(
            store.tape_holders(DataProduct::Quotes, &spy()),
            [(quotes.provider, 105, 5)]
        );
        assert!(store.load(&trades, 0, i64::MAX).expect("loaded").is_empty());
        assert!(store.tape_holders(DataProduct::Trades, &spy()).is_empty());
        assert_eq!(
            store.load(&news, 0, i64::MAX).expect("loaded"),
            seconds(100, 110)
        );
        assert_eq!(span(&news), Some((100, 110)));
    }

    /// The tape's bytes are its row text alone.
    #[test]
    fn tape_store_bytes_are_the_tapes_row_text() {
        let (_tmp, store) = store();
        assert_eq!(store.tape_bytes(), 0);
        let quotes = tape("tape-bytes-toy", DataProduct::Quotes);
        let depth = tape("tape-bytes-toy", DataProduct::Depth);
        let news = ProductKey {
            product: DataProduct::News,
            ..quotes.clone()
        };
        store.keep(&quotes, &seconds(100, 110), 110).expect("kept");
        store
            .keep(&depth, &[(100, "[1,2,3]".into())], 110)
            .expect("kept");
        store
            .write(&news, &seconds(100, 110), (100, 110), 110)
            .expect("written");
        store.settled().expect("landed");
        let text: usize = seconds(100, 110).iter().map(|(_, row)| row.len()).sum();
        assert_eq!(store.tape_bytes(), u64::try_from(text + 7).unwrap());
    }

    /// A trim runs once a hundredth of its cap is written since the last,
    /// not on each write.
    #[test]
    fn a_trim_runs_once_a_hundredth_of_its_cap_is_written() {
        let (_tmp, store) = store();
        let provider = ProviderId::register("trim-after-toy").expect("an id");
        let key = ProductKey {
            provider,
            product: DataProduct::register(
                "trim-after-toy.levels",
                "",
                &[],
                Arc::new(arrow::datatypes::Schema::new(vec![
                    arrow::datatypes::Field::new(
                        "ts_utc",
                        arrow::datatypes::DataType::Int64,
                        false,
                    ),
                ])),
            )
            .expect("registered"),
            class: InstrumentClass::Index,
            symbol: Some("$TOY".into()),
            session: EquitySession::Regular,
            asked: None,
        };
        // Each row's text is 14 bytes: 101 rows are over a cap of 1,400.
        let rows: Vec<_> = (100..=200_i64)
            .map(|ts| (ts, format!("{{\"ts_utc\":{ts}}}")))
            .collect();
        store.write(&key, &rows, (100, 201), 0).expect("written");
        let held = || {
            store.settled().expect("landed");
            store.load(&key, 0, 1_000).expect("loaded").len()
        };
        store.trim_after(provider, 13, 1_400).expect("not due");
        assert_eq!(held(), 101);
        store.trim_after(provider, 1, 1_400).expect("due");
        assert_eq!(held(), 100);
        store
            .write(&key, &[(201, "{\"ts_utc\":201}".into())], (201, 202), 0)
            .expect("written");
        store
            .trim_after(provider, 13, 1_400)
            .expect("counted from the trim");
        assert_eq!(held(), 101);
    }

    /// A write past the newest held row appends, the held
    /// rows untouched (their `rowid`s kept); a repeated newest row is held once
    /// and an earlier row is joined in order.
    #[test]
    fn a_write_past_the_newest_row_appends() {
        let (_tmp, store) = store();
        let key = ProductKey {
            provider: taji_alpaca::provider(),
            product: DataProduct::Trades,
            class: InstrumentClass::Equity,
            symbol: Some("AAPL".into()),
            session: EquitySession::Regular,
            asked: None,
        };
        let row = |ts: i64| (ts, format!("{{\"ts_utc\":{ts}}}"));
        let dataset = layout::dataset_id(&product_id(&key));
        let read = |sql: &'static str| {
            store.settled().expect("landed");
            db::read(&store.root, move |c| {
                let mut statement = c.prepare(sql).map_err(|e| e.to_string())?;
                let rows = statement
                    .query_map([dataset], |r| {
                        Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?))
                    })
                    .map_err(|e| e.to_string())?;
                rows.collect::<Result<Vec<_>, _>>()
                    .map_err(|e| e.to_string())
            })
            .expect("read")
        };
        let held =
            || read("SELECT seq, ts_utc FROM products WHERE dataset = ? ORDER BY ts_utc, seq");
        let rowids =
            || read("SELECT rowid, ts_utc FROM products WHERE dataset = ? ORDER BY ts_utc, seq");
        store
            .write(&key, &[row(20), row(10)], (10, 21), 0)
            .expect("a");
        let first = rowids();
        store
            .write(&key, &[row(40), row(30)], (30, 41), 0)
            .expect("b");
        assert_eq!(held(), vec![(0, 10), (0, 20), (0, 30), (0, 40)]);
        assert_eq!(rowids()[..2], first[..], "the held rows untouched");
        store.write(&key, &[row(40)], (40, 41), 0).expect("again");
        assert_eq!(held(), vec![(0, 10), (0, 20), (0, 30), (0, 40)]);
        store
            .write(&key, &[row(15), row(50)], (15, 51), 0)
            .expect("c");
        assert_eq!(
            held(),
            vec![(0, 10), (0, 15), (0, 20), (0, 30), (0, 40), (0, 50)]
        );
        assert_eq!(store.range(&key).map(|h| h.to_utc), Some(51));
    }

    fn instrument(asked: Option<&str>) -> ProductKey {
        ProductKey {
            provider: taji_massive::provider(),
            product: DataProduct::Instrument,
            class: InstrumentClass::Equity,
            symbol: Some("AAPL".into()),
            session: EquitySession::Regular,
            asked: asked.map(String::from),
        }
    }

    /// A now answer appends; `newest` answers the latest fetched at or
    /// before the instant, and nothing before the first.
    #[test]
    fn a_now_history_answers_the_newest_at_or_before() {
        let (_tmp, store) = store();
        let key = instrument(Some("kind=x"));
        store
            .append(&key, 100, &json!({"n": 1}))
            .expect("the first");
        store
            .append(&key, 200, &json!({"n": 2}))
            .expect("the second");
        store.settled().expect("landed");
        let held = store.range(&key).expect("held");
        assert_eq!((held.from_utc, held.to_utc), (100, 201));
        assert_eq!(store.newest(&key, 99), None);
        assert_eq!(store.newest(&key, 100), Some((100, json!({"n": 1}))));
        assert_eq!(store.newest(&key, 150), Some((100, json!({"n": 1}))));
        assert_eq!(store.newest(&key, 200), Some((200, json!({"n": 2}))));
        assert_eq!(store.newest(&key, i64::MAX), Some((200, json!({"n": 2}))));
        assert!(
            product_id(&key).ends_with("?kind=x"),
            "{}",
            product_id(&key)
        );
    }

    /// The in-memory store appends and reads as a file does.
    #[test]
    fn a_memory_store_appends_and_reads() {
        let store = Store::memory();
        let key = instrument(Some("memory=append"));
        store
            .append(&key, 7, &json!({"m": true}))
            .expect("appended");
        store.settled().expect("landed");
        assert_eq!(store.newest(&key, 7), Some((7, json!({"m": true}))));
    }

    /// A range key and a now key of one product and symbol are two datasets:
    /// a range write leaves the now rows.
    #[test]
    fn a_range_key_and_a_now_key_are_two_datasets() {
        let (_tmp, store) = store();
        let (range, now) = (instrument(None), instrument(Some(String::new().as_str())));
        assert_ne!(product_id(&range), product_id(&now));
        store
            .append(&now, 50, &json!({"now": 1}))
            .expect("appended");
        store
            .write(&range, &[(10, "{}".into())], (10, 20), 60)
            .expect("written");
        store.settled().expect("landed");
        assert_eq!(store.newest(&now, 60), Some((50, json!({"now": 1}))));
        assert_eq!(
            store.load(&range, 0, 100).expect("loaded"),
            [(10, "{}".to_string())]
        );
    }

    /// A bar whose vwap no store column carries is refused, named, as its
    /// prices are.
    #[test]
    fn an_unfit_vwap_is_refused() {
        let (_tmp, store) = store();
        let key = series(Interval::Daily, Adjustment::Raw, taji_databento::provider());
        let mut wide = bar(JAN_2_2024);
        wide.vwap = Some(d("100000000000000000000"));
        let refused = store
            .seed(
                &key,
                &[wide],
                (JAN_2_2024, JAN_2_2024 + DAY),
                false,
                fetch(JAN_2_2024, JAN_2_2024, JAN_2_2024 + DAY, Decimal::ZERO),
                None,
                None,
            )
            .expect_err("no store figure");
        assert!(refused.contains("vwap"), "{refused}");
    }

    /// A price column carries 9 places under 1e9, a count 6 places under
    /// 1e12: a bar just inside reads back exactly, one just past either bound
    /// is refused, named.
    #[test]
    fn a_bar_figure_past_its_column_is_refused() {
        let (_tmp, store) = store();
        let key = series(Interval::Daily, Adjustment::Raw, taji_databento::provider());
        let put = |row: OHLCV| {
            store.seed(
                &key,
                &[row],
                (JAN_2_2024, JAN_2_2024 + DAY),
                true,
                fetch(JAN_2_2024, JAN_2_2024, JAN_2_2024 + DAY, Decimal::ZERO),
                None,
                None,
            )
        };
        let priced = |price: &str, count: &str| OHLCV {
            open: d(price),
            high: d(price),
            low: d(price),
            close: d(price),
            trade_count: Some(d(count)),
            ..bar(JAN_2_2024)
        };
        let inside = priced("999999999.999999999", "999999999999.999999");
        let p = put(inside).expect("inside");
        let read = store
            .read(&p, Timeframe::Daily, JAN_2_2024, JAN_2_2024 + DAY)
            .expect("read");
        assert_eq!(read, [inside]);
        for (field, past) in [
            ("open", priced("1000000000", "1")),
            ("open", priced("10.0000000001", "1")),
            ("trade_count", priced("10", "1000000000000")),
            ("trade_count", priced("10", "1.0000001")),
        ] {
            let refused = put(past).expect_err(field);
            assert!(refused.contains(&format!("'s {field} ")), "{refused}");
        }
    }

    /// `held` is the truth, not its hull: an ask over a gap is a miss, and the
    /// rows a gap still holds stay invisible.
    #[test]
    fn a_gap_in_held_is_a_miss_and_reads_no_rows() {
        let (_tmp, store) = store();
        let (start, end) = (JAN_2_2024, JAN_2_2024 + 5 * DAY);
        let bars: Vec<OHLCV> = (0..5).map(|i| bar(start + i * DAY)).collect();
        let key = series(Interval::Daily, Adjustment::Raw, taji_databento::provider());
        let mut p = store
            .seed(
                &key,
                &bars,
                (start, end),
                false,
                fetch(end, start, end, Decimal::ZERO),
                None,
                None,
            )
            .expect("written");
        let Origin::Provider { held, .. } = &mut p.origin else {
            panic!("a provider series")
        };
        *held = vec![(start, start + 2 * DAY), (start + 3 * DAY, end)];
        let held = p.clone();
        put_catalog(&store, "bars", held);

        assert!(covered(&p, start, start + 2 * DAY));
        assert!(!covered(&p, start, end), "the hull is not coverage");
        let rows = store
            .read(&p, Timeframe::Daily, start, end)
            .expect("the reader reads it");
        let times: Vec<i64> = rows.iter().map(|b| b.time).collect();
        assert_eq!(
            times,
            [start, start + DAY, start + 3 * DAY, start + 4 * DAY]
        );
    }

    /// A series on another basis is a miss, not an answer: the ask names its
    /// adjustment, and each cached basis answers its own ask alone. A named
    /// provider's ask is answered by that provider's series alone.
    #[test]
    fn a_raw_series_does_not_answer_a_split_spinoff_ask() {
        let (_tmp, store) = store();
        let (start, end) = (JAN_2_2024, JAN_2_2024 + DAY);
        let write = |adjustment, provider| {
            store
                .seed(
                    &series(Interval::Daily, adjustment, provider),
                    &[bar(start)],
                    (start, end),
                    false,
                    fetch(end, start, end, Decimal::ZERO),
                    None,
                    None,
                )
                .expect("written")
        };
        let raw = write(Adjustment::Raw, taji_databento::provider());
        let ask = |adjustment, provider| {
            store.find(
                "AAPL",
                Interval::Daily,
                adjustment,
                provider,
                EquitySession::Regular,
            )
        };
        assert_eq!(ask(Adjustment::Raw, None), Some(raw.clone()));
        assert!(
            ask(Adjustment::SplitSpinoff, None).is_none(),
            "a raw series answered a split-spinoff ask"
        );

        let alpaca = write(Adjustment::SplitSpinoff, taji_alpaca::provider());
        assert_eq!(ask(Adjustment::SplitSpinoff, None), Some(alpaca.clone()));
        assert_eq!(
            ask(Adjustment::SplitSpinoff, Some(taji_alpaca::provider())),
            Some(alpaca)
        );
        assert!(
            ask(Adjustment::SplitSpinoff, Some(taji_databento::provider())).is_none(),
            "alpaca's series answered an ask naming databento"
        );
        assert_eq!(ask(Adjustment::Raw, None), Some(raw));
    }

    /// The spend is the sum over the FETCHES, each once, not over the series:
    /// one growing series carries every fetch that grew it.
    #[test]
    fn spend_sums_the_fetches() {
        let (_tmp, store) = store();
        let key = series(Interval::Daily, Adjustment::Raw, taji_databento::provider());
        for (i, cost) in [Decimal::new(25, 2), Decimal::new(5, 1), Decimal::from(9)]
            .into_iter()
            .enumerate()
        {
            let end = JAN_2_2024 + (i as i64 + 1) * DAY;
            store
                .seed(
                    &key,
                    &[bar(JAN_2_2024)],
                    (JAN_2_2024, end),
                    false,
                    fetch(end, JAN_2_2024, end, cost),
                    None,
                    None,
                )
                .expect("written");
        }
        assert_eq!(store.spend(), Decimal::new(975, 2));
        let listed = list(&store.root);
        assert_eq!(listed.len(), 1, "one growing series, not three datasets");
        assert_eq!(listed[0].fetches().len(), 3);
        assert_eq!(listed[0].cost_usd, Decimal::new(975, 2));
    }

    /// A DOUBLE column holds each cost; reading it back and summing in `Decimal` is exact where
    /// `0.1 + 0.2` as doubles is `0.30000000000000004`.
    #[test]
    fn spend_is_exact_over_fractional_costs() {
        let (_tmp, store) = store();
        let key = series(Interval::Daily, Adjustment::Raw, taji_databento::provider());
        for (i, cost) in ["0.1", "0.2", "0.105"].into_iter().enumerate() {
            let end = JAN_2_2024 + (i as i64 + 1) * DAY;
            store
                .seed(
                    &key,
                    &[bar(JAN_2_2024)],
                    (JAN_2_2024, end),
                    false,
                    fetch(end, JAN_2_2024, end, cost.parse().unwrap()),
                    None,
                    None,
                )
                .expect("written");
        }
        assert_eq!(store.spend().to_string(), "0.405");
        assert_eq!(list(&store.root)[0].cost_usd.to_string(), "0.405");
    }

    /// Bars fetches and a product buy sum into one spend; the sidecar and the
    /// series row name a fetch's cost, not who paid.
    #[test]
    fn spend_is_the_ledgers_total() {
        let (_tmp, store) = store();
        let key = series(Interval::Daily, Adjustment::Raw, taji_databento::provider());
        let rows = [
            Decimal::new(25, 2),
            Decimal::new(5, 1),
            Decimal::ONE,
            Decimal::TWO,
        ];
        for (i, cost) in rows.into_iter().enumerate() {
            let end = JAN_2_2024 + (i as i64 + 1) * DAY;
            store
                .seed(
                    &key,
                    &[bar(JAN_2_2024)],
                    (JAN_2_2024, end),
                    false,
                    fetch(end, JAN_2_2024, end, cost),
                    None,
                    None,
                )
                .expect("written");
        }
        let product = ProductKey {
            provider: taji_databento::provider(),
            product: DataProduct::Trades,
            class: InstrumentClass::Equity,
            symbol: Some("AAPL".into()),
            session: EquitySession::Regular,
            asked: None,
        };
        store
            .seed_pull(
                &product_id(&product),
                &fetch(100, 0, 60, Decimal::new(40, 1)),
            )
            .expect("charged");

        assert_eq!(store.spend(), Decimal::new(775, 2));
        let sidecar = serde_json::to_value(provenance_row(&list(&store.root)[0])).expect("a row");
        assert_eq!(
            sidecar["fetches"][0],
            json!({ "at_utc": JAN_2_2024 + DAY, "from": JAN_2_2024, "to": JAN_2_2024 + DAY, "rows": 1, "cost_usd": "0.25" }),
            "{sidecar}"
        );
        let row = series_row(&list(&store.root)[0]);
        assert_eq!(row["cost_usd"], "3.75", "{row}");
        assert!(row.get("paid_by").is_none(), "{row}");
        assert_eq!(row["timeframe"], "D", "{row}");
    }

    /// A lookup is the series id, not a scan: a boot asking history per roster
    /// name must not pay the whole store's size per ask. Held to the SQLite VM
    /// steps of the same find on a store of two datasets, which no machine load
    /// moves. Two: a seek's index walk steps past a following row, where there is one.
    #[test]
    fn find_does_not_scale_with_the_stores_size() {
        let key = series(Interval::Daily, Adjustment::Raw, taji_databento::provider());
        let steps = |others: usize| {
            let (_tmp, store) = store();
            let target = store
                .seed(
                    &key,
                    &[bar(JAN_2_2024)],
                    (JAN_2_2024, JAN_2_2024 + DAY),
                    false,
                    fetch(JAN_2_2024, JAN_2_2024, JAN_2_2024 + DAY, Decimal::ZERO),
                    None,
                    None,
                )
                .expect("written");
            let (catalog, series) = (target.clone(), key.clone());
            db::write_sync(
                &store.root,
                db::Applying::default(),
                |_| Ok(()),
                move |c, ()| {
                    for i in 0..others {
                        let symbol = format!("SYM{i:04}");
                        let mut other = catalog.clone();
                        other.id = series_id(&Series {
                            symbol: symbol.clone(),
                            ..series.clone()
                        });
                        if let Origin::Provider { request, .. } = &mut other.origin {
                            request.item = Subject::of_row(series.class, &symbol)?;
                        }
                        catalog::put(c, "bars", &other, None)?;
                    }
                    Ok(())
                },
            )
            .expect("the other catalog rows");
            let count = db::catalog(&store.root).expect("the catalog").count_steps();
            let find = || {
                store.find(
                    "AAPL",
                    Interval::Daily,
                    Adjustment::Raw,
                    None,
                    EquitySession::Regular,
                )
            };
            // The first find's prepares read the schema; the second runs cached.
            assert_eq!(find(), Some(target.clone()));
            count.store(0, std::sync::atomic::Ordering::Relaxed);
            assert_eq!(find(), Some(target.clone()));
            count.load(std::sync::atomic::Ordering::Relaxed)
        };
        let two = steps(1);
        assert!(two > 0, "the count counts");
        assert_eq!(
            steps(3000),
            two,
            "VM steps over 3,001 datasets, against two"
        );
    }

    /// The first and second `list` of the store at `STORE_LIST_ROOT`, printed.
    #[test]
    #[ignore = "reads a seeded store named by STORE_LIST_ROOT"]
    fn list_times_on_a_seeded_store() {
        let root = PathBuf::from(std::env::var("STORE_LIST_ROOT").expect("STORE_LIST_ROOT"));
        for call in ["first", "second"] {
            let started = std::time::Instant::now();
            let n = list(&root).len();
            println!("{call} list: {n} datasets in {:?}", started.elapsed());
        }
    }

    /// A root holding only an older kernel's file tree, rows and sidecar per
    /// dataset directory, lists nothing.
    #[test]
    fn an_older_file_tree_lists_nothing() {
        let (_tmp, store) = store();
        let old = store.root.join("bars/databento/equity/MSFT/1d_raw");
        fs::create_dir_all(&old).expect("an old tree");
        fs::write(old.join("rows"), b"PAR1").expect("rows");
        fs::write(old.join("sidecar.json"), b"{}").expect("a sidecar");
        assert!(list(&store.root).is_empty());
    }

    /// A registration round-trips through `series`, an ask answers the
    /// NEWEST version, and a `find` for bars never sees either.
    #[test]
    fn a_registered_table_round_trips_and_the_newest_version_answers() {
        let (_tmp, store) = store();
        let root = &store.root;
        let table = |value: f64| Table {
            columns: vec!["value".into()],
            rows: vec![
                (JAN_2_2024, vec![value]),
                (JAN_2_2024 + DAY, vec![value + 1.0]),
            ],
        };
        let at_eight = |zone: &str| Available::LocalTime {
            local_time: "20:00".into(),
            zone: zone.into(),
        };
        let one = registered("vix1d", 1, at_eight("UTC"));
        let two = registered("vix1d", 2, at_eight("America/New_York"));
        write_table(root, &one, &table(10.0)).expect("version 1");
        write_table(root, &two, &table(20.0)).expect("version 2");
        assert!(
            write_table(root, &one, &table(10.0)).is_err(),
            "a registration is written once"
        );

        let newest = find_custom(root, "vix1d", None).expect("a hit");
        assert_eq!(find_custom(root, "vix1d", Some(1)).as_ref(), Some(&one));
        assert!(find_custom(root, "vix1d", Some(3)).is_none());
        assert_eq!(newest.custom().expect("custom").version, 2);
        assert_eq!(find_id(root, &one.id).as_ref(), Some(&one));
        assert!(find_custom(root, "nope", None).is_none());
        let listed = list(root);
        for (name, version) in [
            ("vix1d", None),
            ("vix1d", Some(1)),
            ("vix1d", Some(3)),
            ("nope", None),
        ] {
            assert_eq!(
                pick_custom(&listed, name, version),
                find_custom(root, name, version).as_ref()
            );
        }
        assert!(
            store
                .find(
                    "VIX1D",
                    Interval::Daily,
                    Adjustment::Raw,
                    None,
                    EquitySession::Regular
                )
                .is_none(),
            "a registered dataset is no answer to a bars request"
        );
        assert_eq!(store.spend(), Decimal::ZERO, "a registration cost nothing");

        let read = read_table(root, &two.id).expect("the rows");
        assert_eq!(read, table(20.0));
        let column = |name: &str| Available::Column {
            column: name.into(),
        };
        assert_eq!(
            release_at(&at_eight("UTC"), &read.columns, &read.rows[0]),
            Some(JAN_2_2024 + 20 * 3_600)
        );
        // 2024-01-02 is EST and 2024-07-02 EDT: 20:00 New York is 01:00 and
        // 00:00 UTC the next day.
        assert_eq!(
            release_at(&at_eight("America/New_York"), &read.columns, &read.rows[0]),
            Some(JAN_2_2024 + 25 * 3_600)
        );
        let jul_2_2024 = JAN_2_2024 + 182 * DAY;
        assert_eq!(
            release_at(
                &at_eight("America/New_York"),
                &[],
                &(jul_2_2024 + 600, vec![])
            ),
            Some(jul_2_2024 + 24 * 3_600),
            "the row's UTC date, at 20:00 New York on it, whatever its time"
        );
        assert_eq!(
            release_at(&column("value"), &read.columns, &read.rows[0]),
            Some(60),
            "the row's own column, read as UTC seconds and rounded up to the minute"
        );
        assert_eq!(
            release_at(&column("missing"), &read.columns, &read.rows[0]),
            None,
            "a column that is not there withholds the row"
        );
        assert_eq!(
            release_at(
                &column("value"),
                &read.columns,
                &(JAN_2_2024, vec![f64::NAN])
            ),
            None,
            "a NaN is no instant: it withholds the row rather than reading as the epoch"
        );
        assert!(at_eight("Mars/Olympus").check().is_err());
        assert!(
            serde_json::from_value::<Available>(serde_json::json!("at_ts")).is_err(),
            "two forms only"
        );
        assert_eq!(
            serde_json::to_value(at_eight("UTC")).unwrap(),
            serde_json::json!({"local_time": "20:00", "zone": "UTC"})
        );
    }

    /// Unpinned, `find` ranks what each series holds in the asked session, its
    /// own session's spans first: an extended read takes Databento's extended
    /// Jan 31, whole, over Alpaca's regular Jan 31 and Feb 1, which reach
    /// further with regular minutes alone; a regular read takes Alpaca's; a
    /// pinned series holding nothing of the session is absent.
    #[test]
    fn find_ranks_a_sessions_own_holder_first() {
        let (_tmp, store) = store();
        let (open, day) = (JAN_31_1430, 86_400);
        let (four, eight) = (open - 19_800, open + 37_800);
        let put = |provider, session, (from, to): (i64, i64)| {
            let key = Series {
                session,
                ..series(Interval::OneMinute, Adjustment::SplitSpinoff, provider)
            };
            store
                .seed(
                    &key,
                    &[bar(from)],
                    (from, to),
                    false,
                    fetch(to, from, to, Decimal::ZERO),
                    None,
                    None,
                )
                .expect("written")
        };
        let regular = EquitySession::Regular;
        put(
            taji_databento::provider(),
            EquitySession::Extended,
            (four, eight),
        );
        put(taji_alpaca::provider(), regular, (open, open + 23_400));
        put(
            taji_alpaca::provider(),
            regular,
            (open + day, open + day + 23_400),
        );
        let find = |provider, session| {
            store.find(
                "AAPL",
                Interval::OneMinute,
                Adjustment::SplitSpinoff,
                provider,
                session,
            )
        };
        let id = |provider, session| find(provider, session).map(|p| p.id);
        let (alpaca, databento) = (
            Some("bars:alpaca:AAPL:1m:split-spinoff"),
            Some("bars:databento:AAPL:1m:split-spinoff"),
        );
        let extended = find(None, EquitySession::Extended).expect("a series");
        assert_eq!(Some(extended.id.as_str()), databento);
        assert!(covered(&extended, four, eight));
        assert_eq!(id(None, regular).as_deref(), alpaca);
        assert_eq!(id(None, EquitySession::Pre).as_deref(), databento);
        // Alpaca's regular minutes are held in the extended view too.
        assert_eq!(
            find(Some(taji_alpaca::provider()), EquitySession::Extended).map(|p| p.held().to_vec()),
            Some(vec![
                (open, open + 23_400),
                (open + day, open + day + 23_400)
            ])
        );
        assert_eq!(id(Some(taji_alpaca::provider()), EquitySession::Pre), None);
    }

    /// A daily id names no session, and a 1m series is one per (provider,
    /// The catalog's words are the `DataProduct` and `Timeframe` words:
    /// `chains` for a chain, `D` for the daily tier, `series` for a registration.
    #[test]
    fn a_dataset_id_says_the_wire_words() {
        let (_tmp, store) = store();
        assert_eq!(
            chain_id(&spy(), taji_schwab::provider()),
            "chains:schwab:equity:SPY"
        );
        store.put_chain(&spy_chain(Some(2)), &spy()).expect("held");
        store.settled().expect("landed");
        let products: Vec<String> = list(&store.root).iter().map(|p| p.id.clone()).collect();
        assert_eq!(products, ["chains:schwab:equity:SPY"]);
        assert_eq!(list_product(&store.root, "chains").len(), 1);
        assert_eq!(custom_id("vix", 2), "series:vix@2");
    }

    /// symbol, adjustment): `find` reads it in any session its spans cover.
    #[test]
    fn a_bars_id_names_no_session() {
        let (_tmp, store) = store();
        assert_eq!(
            series_id(&series(
                Interval::Daily,
                Adjustment::SplitSpinoff,
                taji_alpaca::provider()
            )),
            "bars:alpaca:AAPL:D:split-spinoff"
        );
        let regular = series(
            Interval::OneMinute,
            Adjustment::SplitSpinoff,
            taji_tradestation::provider(),
        );
        let extended = Series {
            session: EquitySession::Extended,
            ..regular.clone()
        };
        assert_eq!(series_id(&regular), series_id(&extended));
        assert_eq!(
            series_id(&regular),
            "bars:tradestation:AAPL:1m:split-spinoff"
        );
        let (start, end) = (JAN_31_1430, JAN_31_1430 + 60);
        let put = |key: &Series| {
            store
                .seed(
                    key,
                    &[bar(start)],
                    (start, end),
                    false,
                    fetch(end, start, end, Decimal::ZERO),
                    None,
                    None,
                )
                .expect("written")
        };
        let find = |session| {
            store
                .find(
                    "AAPL",
                    Interval::OneMinute,
                    Adjustment::SplitSpinoff,
                    Some(taji_tradestation::provider()),
                    session,
                )
                .expect("the series")
        };
        put(&regular);
        assert_eq!(find(EquitySession::Regular).held(), &[(start, end)]);
        // A regular minute is held in the extended view too.
        assert_eq!(find(EquitySession::Extended).held(), &[(start, end)]);
        put(&extended);
        assert_eq!(find(EquitySession::Extended).held(), &[(start, end)]);
        assert_eq!(find(EquitySession::Regular).rows, 1);

        let trades = ProductKey {
            provider: taji_alpaca::provider(),
            product: DataProduct::Trades,
            class: InstrumentClass::Equity,
            symbol: Some("AAPL".into()),
            session: EquitySession::Regular,
            asked: None,
        };
        assert_eq!(product_id(&trades), "trades:alpaca:equity:AAPL:regular");
        let h24 = ProductKey {
            session: EquitySession::H24,
            asked: None,
            ..trades.clone()
        };
        assert_eq!(product_id(&h24), "trades:alpaca:equity:AAPL:24h");
        store
            .write(&h24, &[(start, "{}".into())], (start, end), end)
            .expect("rows");
        store.settled().expect("landed");
        assert!(store.range(&trades).is_none());
        assert_eq!(
            store.range(&h24).map(|held| held.session),
            Some(EquitySession::H24)
        );
    }

    fn et(date: jiff::civil::Date, hour: i8, minute: i8) -> i64 {
        date.at(hour, minute, 0, 0)
            .in_tz("America/New_York")
            .expect("ET")
            .timestamp()
            .as_second()
    }

    /// An hour tier's Regular bars start at 09:30 and its Extended bars on the
    /// clock: an Extended span answers no Regular read, and with both held each
    /// session reads its own grid alone.
    #[test]
    fn an_hour_tier_keeps_its_sessions_grid() {
        let day = jiff::civil::date(2024, 1, 31);
        for (interval, hours) in [(Interval::Hour, 1), (Interval::FourHour, 4)] {
            let (_tmp, store) = store();
            let starts =
                |from: i64, to: i64| -> Vec<i64> { (from..to).step_by(hours * 3_600).collect() };
            let clock = starts(et(day, 4, 0), et(day, 20, 0));
            let regular = starts(et(day, 9, 30), et(day, 16, 0));
            let put = |session, times: &[i64], span: (i64, i64)| {
                let key = Series {
                    session,
                    ..series(
                        interval,
                        Adjustment::SplitSpinoff,
                        taji_tradestation::provider(),
                    )
                };
                let rows: Vec<OHLCV> = times.iter().map(|&t| bar(t)).collect();
                store
                    .seed(
                        &key,
                        &rows,
                        span,
                        false,
                        fetch(span.1, span.0, span.1, Decimal::ZERO),
                        None,
                        None,
                    )
                    .expect("written")
            };
            let find = |session| {
                store.find(
                    "AAPL",
                    interval,
                    Adjustment::SplitSpinoff,
                    Some(taji_tradestation::provider()),
                    session,
                )
            };
            let read = |session| -> Vec<i64> {
                let p = find(session).expect("the series");
                (store.read(&p, interval.timeframe(), et(day, 0, 0), et(day, 23, 0)))
                    .expect("rows")
                    .iter()
                    .map(|b| b.time)
                    .collect()
            };
            put(
                EquitySession::Extended,
                &clock,
                (et(day, 4, 0), et(day, 20, 0)),
            );
            assert_eq!(
                find(EquitySession::Regular),
                None,
                "{interval:?}: an Extended span is a Regular read's gap"
            );
            // As the hub's merge writes: the Extended rows in the piece beside its own.
            let span = (et(day, 9, 30), et(day, 16, 0));
            let mut merged: Vec<i64> = (clock.iter().copied())
                .filter(|t| (span.0..span.1).contains(t))
                .chain(regular.iter().copied())
                .collect();
            merged.sort_unstable();
            put(EquitySession::Regular, &merged, span);
            assert_eq!(read(EquitySession::Regular), regular, "{interval:?}");
            assert_eq!(read(EquitySession::Extended), clock, "{interval:?}");
        }
    }

    /// [`super::cut`] of an equity's minutes.
    fn cut(bars: Vec<OHLCV>, session: EquitySession) -> Vec<OHLCV> {
        super::cut(bars, "SPY", InstrumentClass::Equity, session)
    }

    /// A minute bar is kept where it OPENS inside the session: 09:30 through
    /// 15:59 regular, 04:00 through 19:59 extended, `24h` every one, and a
    /// half day ends at 13:00.
    #[test]
    fn cut_keeps_the_sessions_own_minutes() {
        let day = jiff::civil::date(2026, 9, 1);
        let minutes = |date, at: &[(i8, i8)]| -> Vec<OHLCV> {
            at.iter().map(|(h, m)| bar(et(date, *h, *m))).collect()
        };
        let four = minutes(day, &[(9, 29), (9, 30), (15, 59), (16, 0)]);
        let times = |bars: Vec<OHLCV>| bars.iter().map(|b| b.time).collect::<Vec<_>>();
        assert_eq!(
            times(cut(four.clone(), EquitySession::Regular)),
            vec![et(day, 9, 30), et(day, 15, 59)]
        );
        assert_eq!(cut(four.clone(), EquitySession::Extended), four);
        assert_eq!(cut(four.clone(), EquitySession::H24), four);
        let night = minutes(day, &[(3, 59), (4, 0), (19, 59), (20, 0)]);
        assert_eq!(cut(night.clone(), EquitySession::H24), night);
        assert_eq!(
            times(cut(
                minutes(day, &[(3, 59), (19, 59), (20, 0)]),
                EquitySession::Extended
            )),
            vec![et(day, 19, 59)]
        );
        let half = jiff::civil::date(2025, 11, 28);
        assert_eq!(
            times(cut(
                minutes(half, &[(12, 59), (13, 0)]),
                EquitySession::Regular
            )),
            vec![et(half, 12, 59)]
        );
    }

    /// Every provider's extended ask is a superset tape this one cut trims:
    /// a whole ET day of minutes keeps exactly 04:00 to 20:00, 17:00 on a
    /// half day.
    #[test]
    fn cut_extended_keeps_four_to_four_hours_past_the_close() {
        for (day, close) in [
            (jiff::civil::date(2026, 9, 25), 20),
            (jiff::civil::date(2026, 11, 27), 17),
        ] {
            let tape: Vec<OHLCV> = (0..24 * 60).map(|m| bar(et(day, 0, 0) + m * 60)).collect();
            let kept: Vec<i64> = cut(tape, EquitySession::Extended)
                .iter()
                .map(|b| b.time)
                .collect();
            let want: Vec<i64> = (et(day, 4, 0)..et(day, close, 0)).step_by(60).collect();
            assert_eq!(kept, want, "{day}");
        }
    }

    /// A write records the span held under its lock grown by its own, never
    /// the caller's alone: a narrower later write does not shrink it, and a
    /// span apart from it is not claimed.
    #[test]
    fn a_product_write_never_shrinks_or_gaps_the_held_span() {
        let tmp = tempfile::tempdir().expect("a temp cache");
        let store = Store::new(tmp.path().join("store"));
        let key = ProductKey {
            provider: taji_alpaca::provider(),
            product: DataProduct::Trades,
            class: InstrumentClass::Equity,
            symbol: Some("AAPL".into()),
            session: EquitySession::Regular,
            asked: None,
        };
        let row = |ts: i64| (ts, format!("{{\"ts_utc\":{ts}}}"));
        let span = |store: &Store| {
            store.settled().expect("landed");
            let held = store.range(&key).expect("held");
            (held.from_utc, held.to_utc)
        };
        store.write(&key, &[row(1)], (1, 30), 100).expect("rows");
        store
            .write(&key, &[row(6)], (5, 8), 100)
            .expect("a narrower write");
        assert_eq!(span(&store), (1, 30));
        store
            .write(&key, &[row(41)], (40, 50), 100)
            .expect("a disjoint write");
        assert_eq!(span(&store), (1, 30));
        store
            .write(&key, &[row(31)], (30, 35), 100)
            .expect("a touching write");
        assert_eq!(span(&store), (1, 35));
    }

    /// A lock nobody holds is dropped from its map, so a sweep of many series
    /// leaves no entry per series; one held stays the one every asker gets.
    #[test]
    fn a_lock_map_keeps_only_the_locks_in_use() {
        let map = Shared::<tokio::sync::Mutex<()>>::default();
        let root = Path::new("/store");
        let held = shared_in(&map, root, "held");
        for n in 0..5_000 {
            drop(shared_in(&map, root, &format!("bars:{n}")));
        }
        assert!(map.lock().expect("map").len() < 2_000);
        assert!(Arc::ptr_eq(&held, &shared_in(&map, root, "held")));
    }

    /// A product write touches only the rows in the window it carries: the
    /// held rows outside it are not rewritten, and a read still serves all in order.
    #[test]
    fn a_product_write_leaves_held_rows_outside_its_window_alone() {
        let (_tmp, store) = store();
        let key = ProductKey {
            provider: taji_alpaca::provider(),
            product: DataProduct::Trades,
            class: InstrumentClass::Equity,
            symbol: Some("AAPL".into()),
            session: EquitySession::Regular,
            asked: None,
        };
        let row = |ts: i64| (ts, format!("{{\"ts_utc\":{ts}}}"));
        let late: Vec<_> = (10..13).map(row).collect();
        let early: Vec<_> = (1..4).map(row).collect();
        store.write(&key, &late, (10, 13), 100).expect("late rows");
        store.write(&key, &early, (1, 10), 100).expect("early rows");
        store.settled().expect("landed");
        let all = store.load(&key, 0, 100).expect("rows");
        assert_eq!(
            all.iter().map(|r| r.0).collect::<Vec<_>>(),
            [1, 2, 3, 10, 11, 12]
        );
    }

    /// A row's `seq` counts within its instant, so a write whose window holds the
    /// instant with more or fewer neighbours numbers it as any other does.
    #[test]
    fn a_rows_seq_counts_within_its_instant_whatever_the_window() {
        let (_tmp, store) = store();
        let key = ProductKey {
            provider: taji_alpaca::provider(),
            product: DataProduct::Trades,
            class: InstrumentClass::Equity,
            symbol: Some("AAPL".into()),
            session: EquitySession::Regular,
            asked: None,
        };
        let row = |ts: i64, n: i64| (ts, format!("{{\"ts_utc\":{ts},\"n\":{n}}}"));
        let seqs = || -> Vec<(i64, i64)> {
            db::read(&store.root, |c| {
                let mut q = c
                    .prepare("SELECT ts_utc, seq FROM products ORDER BY ts_utc, seq")
                    .map_err(|e| e.to_string())?;
                let rows = q
                    .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
                    .map_err(|e| e.to_string())?;
                rows.collect::<Result<_, _>>().map_err(|e| e.to_string())
            })
            .expect("seqs")
        };
        store
            .write(&key, &[row(1, 0), row(2, 0)], (1, 3), 100)
            .expect("two instants");
        store.settled().expect("landed");
        assert_eq!(seqs(), [(1, 0), (2, 0)]);
        store
            .write(&key, &[row(2, 0), row(2, 1)], (2, 3), 100)
            .expect("one instant, two rows");
        store.settled().expect("landed");
        assert_eq!(seqs(), [(1, 0), (2, 0), (2, 1)]);
    }

    /// What a product buy paid stays spent through a grown span and a
    /// restatement that drops the rows.
    #[test]
    fn a_product_ledger_outlives_its_rows() {
        let tmp = tempfile::tempdir().expect("a temp cache");
        let store = Store::new(tmp.path().join("store"));
        let key = ProductKey {
            provider: taji_databento::provider(),
            product: DataProduct::Trades,
            class: InstrumentClass::Equity,
            symbol: Some("AAPL".into()),
            session: EquitySession::Regular,
            asked: None,
        };
        let paid = |cost_usd: Decimal| Fetch {
            at_utc: 100,
            from: 0,
            to: 60,
            rows: 1,
            cost_usd,
        };
        let row = |ts: i64| (ts, format!("{{\"ts_utc\":{ts}}}"));
        store.write(&key, &[row(1)], (0, 60), 100).expect("rows");
        store
            .seed_pull(&product_id(&key), &paid(Decimal::new(25, 2)))
            .expect("charged");
        store.write(&key, &[row(61)], (0, 120), 200).expect("grown");
        assert_eq!(store.spend(), Decimal::new(25, 2));
        store.forget(&key).expect("forgotten");
        store.settled().expect("landed");
        assert!(store.load(&key, 0, 120).expect("no rows").is_empty());
        store
            .seed_pull(&product_id(&key), &paid(Decimal::new(5, 1)))
            .expect("charged again");
        assert_eq!(store.spend(), Decimal::new(75, 2));
    }

    /// Two quotes in one second read back in `timestamp_ns` order, not in
    /// their JSON text's.
    #[test]
    fn rows_in_one_second_order_by_their_nanoseconds() {
        let (_tmp, store) = store();
        let key = ProductKey {
            provider: taji_alpaca::provider(),
            product: DataProduct::Quotes,
            class: InstrumentClass::Equity,
            symbol: Some("AAPL".into()),
            session: EquitySession::Regular,
            asked: None,
        };
        let row = |bid: u8, ns: i64| {
            let text = format!("{{\"bid\":{bid},\"timestamp_ns\":{ns},\"ts_utc\":1}}");
            (1, text)
        };
        let rows = [row(1, 1_000_000_985), row(2, 1_000_000_955)];
        store.write(&key, &rows, (0, 60), 100).expect("rows");
        store.settled().expect("landed");
        let held = store.load(&key, 0, 60).expect("held");
        assert_eq!(held, vec![rows[1].clone(), rows[0].clone()]);
    }

    /// A Schwab SPY chain at 2024-01-02 15:00 UTC of one call bid `bid`.
    fn spy_chain(bid: Option<i64>) -> Chain {
        let mut row = taji_brokerage::chain::ChainRow::listing("SPY", "SPY   240119C00470000")
            .expect("a SPY call");
        // A held row states its facts' `expiry` as its own: the table has no column for it.
        row.facts.expiry = Some(row.expiry);
        row.bid = bid.map(rust_decimal::Decimal::from);
        Chain {
            underlying: "SPY".into(),
            provider: taji_schwab::provider(),
            spot: Some(470.into()),
            ts: jiff::Timestamp::from_second(JAN_2_2024 + 15 * 3_600).expect("an instant"),
            expiries: Vec::new(),
            rows: vec![row],
            warnings: Vec::new(),
            feed: None,
        }
    }

    fn chain_day(store: &Store) -> Vec<StampedRow> {
        store.settled().expect("landed");
        read_chain(
            &store.root,
            &chain_id(&spy(), taji_schwab::provider()),
            "2024-01-02",
            i64::MIN,
            i64::MAX,
            i64::MAX,
        )
        .expect("the day")
    }

    /// A served chain keeps its ledger's provenance: only rows, the hull and
    /// `fetched_at_utc` move.
    #[test]
    fn a_held_chain_keeps_its_ledgers_provenance() {
        let (_tmp, store) = store();
        let id = chain_id(&spy(), taji_schwab::provider());
        let first = Provenance {
            id: id.clone(),
            origin: Origin::Provider {
                request: DataRequest {
                    item: spy(),
                    interval: Interval::OneMinute,
                    start: JAN_2_2024,
                    end: JAN_2_2024 + 60,
                    adjustment: Adjustment::Raw,
                    session: EquitySession::Regular,
                },
                provider: taji_schwab::provider(),
                held: Vec::new(),
                sessions: Vec::new(),
                vendor_dataset: Some("chains".into()),
                tier: Some("plan".into()),
                fetches: vec![fetch(
                    JAN_2_2024,
                    JAN_2_2024,
                    JAN_2_2024 + 60,
                    Decimal::new(15, 1),
                )],
            },
            fetched_at_utc: JAN_2_2024,
            cost_usd: Decimal::new(15, 1),
            rows: 3,
            desk_id: "desk-a".into(),
        };
        put_ledger(&store.root, "chains", &first).expect("a ledger");
        store.put_chain(&spy_chain(Some(2)), &spy()).expect("held");
        store.settled().expect("landed");
        let at = JAN_2_2024 + 15 * 3_600;
        let mut want = first;
        let Origin::Provider { request, held, .. } = &mut want.origin else {
            unreachable!()
        };
        let day = layout::ny_day(jiff::civil::date(2024, 1, 2)).expect("a day");
        request.start = day.0;
        request.end = day.1;
        *held = vec![day];
        want.desk_id = String::new();
        // The rows the table holds, not the ledger's claim.
        want.rows = 1;
        want.fetched_at_utc = at;
        assert_eq!(find_id(&store.root, &id), Some(want));
        assert_eq!(chain_day(&store).len(), 1);
    }

    /// Unpinned chain lookup checks the build's ties first, then any other
    /// provider in the catalog by wire id, then `SYNTHETIC` last.
    #[test]
    fn a_process_source_chain_is_found_after_ties_and_before_synthetic() {
        let (_tmp, store) = store();
        let zeta = ProviderId::register("zeta-feed").expect("zeta");
        let alpha = ProviderId::register("alpha-feed").expect("alpha");
        let tie = taji_schwab::provider();
        assert!(crate::hub::ties::build().chains.contains(&tie.wire()));
        assert!(!crate::hub::ties::build().chains.contains(&zeta.wire()));
        assert!(!crate::hub::ties::build().chains.contains(&alpha.wire()));

        let hold = |provider: ProviderId| {
            let chain = Chain {
                provider,
                ..spy_chain(Some(2))
            };
            store.put_chain(&chain, &spy()).expect("held");
            store.settled().expect("landed");
        };
        let found = || {
            (
                layout::find_chain(&store.root, &spy()).map(|p| p.id),
                layout::chain_day(&store.root, &spy(), "2024-01-02").map(|p| p.id),
            )
        };
        let both = |p| (Some(chain_id(&spy(), p)), Some(chain_id(&spy(), p)));

        hold(ProviderId::SYNTHETIC);
        assert_eq!(found(), both(ProviderId::SYNTHETIC));

        hold(zeta);
        assert_eq!(found(), both(zeta));

        hold(alpha);
        assert_eq!(found(), both(alpha));

        hold(tie);
        assert_eq!(found(), both(tie));
    }

    /// A chains-day pull a past life left out of `applied`, by a provider no
    /// plugin of this process registered, is replayed and holds its day.
    #[test]
    fn an_unregistered_words_chain_day_is_replayed() {
        const WORD: &str = "stored-only";
        let tmp = tempfile::tempdir().expect("a dir");
        let root = tmp.path().join("store");
        let store = Store::new(root.clone());
        let empty = Chain {
            rows: Vec::new(),
            ..spy_chain(None)
        };
        store.put_chain(&empty, &spy()).expect("held");
        store.settled().expect("landed");
        drop(store);
        assert!(!db::opened(&root));
        let sql = |file: &str, sql: &str| {
            rusqlite::Connection::open(root.join(file))
                .and_then(|c| c.execute_batch(sql))
                .expect("committed");
        };
        sql(
            pulls::FILE,
            &format!("UPDATE pulls SET provider = '{WORD}'"),
        );
        sql(
            catalog::FILE,
            &format!(
                "DELETE FROM applied; DELETE FROM chain_days; UPDATE chains SET provider = '{WORD}'"
            ),
        );
        assert!(ProviderId::from_wire(WORD).is_none());
        let store = Store::new(root.clone());
        let id = chain_id(&spy(), empty.provider);
        assert_eq!(applied_errors(&store, &id), [None]);
        let held = db::catalog(&root)
            .expect("the store")
            .read(|c| catalog::holds_day(c, layout::dataset_id(&id), "2024-01-02"))
            .expect("the day");
        assert!(held);
    }

    /// The store's figures are the vendor's: a 9-dp price and a crypto
    /// volume of `0.0001` read back exactly.
    #[test]
    fn decimals_round_trip_exactly() {
        let (_tmp, store) = store();
        let price: rust_decimal::Decimal = "187.987654321".parse().expect("9 dp");
        let volume: rust_decimal::Decimal = "0.0001".parse().expect("a crypto size");
        let row = OHLCV {
            open: price,
            vwap: Some(price),
            volume,
            ..bar(JAN_31_1430)
        };
        let key = Series {
            symbol: "BTC/USD".into(),
            class: InstrumentClass::Crypto,
            ..series(
                Interval::OneMinute,
                Adjustment::Raw,
                taji_alpaca::provider(),
            )
        };
        let p = store
            .seed(
                &key,
                &[row],
                (JAN_31_1430, JAN_31_1430 + 60),
                false,
                fetch(JAN_31_1430, JAN_31_1430, JAN_31_1430 + 60, Decimal::ZERO),
                None,
                None,
            )
            .expect("written");
        let read = store
            .read(&p, Timeframe::OneMinute, JAN_31_1430, JAN_31_1430 + 60)
            .expect("read");
        assert_eq!(read, vec![row]);
        assert_eq!(read[0].open.to_string(), "187.987654321");
        assert_eq!(read[0].volume.to_string(), "0.0001");
    }

    /// A chain row comes back as it was held, every stated figure exact, and a
    /// listing quoting no bid or ask is held as given.
    #[test]
    fn a_chain_row_round_trips_exactly() {
        let mut quoted = spy_chain(Some(2));
        let row = &mut quoted.rows[0];
        row.ask = Some("2.051234567".parse().expect("9 dp"));
        row.volume = Some(12);
        row.open_interest = Some(3_400);
        (row.bid_size, row.ask_size, row.last_size) = (Some(7), Some(0), Some(2));
        row.probability = Some(taji_brokerage::chain::Probability {
            itm: None,
            otm: None,
            be: None,
            itm_iv: None,
            otm_iv: None,
            be_iv: Some(d("0.4")),
            be_short_iv: Some(d("0.6")),
        });
        row.iv = Some(d("0.183412345"));
        row.bid_iv = Some(d("0.18"));
        row.ask_iv = Some(d("0.19"));
        row.delta = Some(d("-0.512345678"));
        row.gamma = Some(d("0.000000001"));
        row.theta = Some(d("-123.456789012"));
        row.vega = Some(d("0.2"));
        row.rho = Some(d("0.034"));
        row.breakeven = Some(d("472.351234567"));
        row.ts = Some(quoted.ts);
        for (case, chain) in [("quoted", quoted), ("unquoted", spy_chain(None))] {
            eprintln!("case: {case}");
            let (_tmp, store) = store();
            store.put_chain(&chain, &spy()).expect("held");
            let read = chain_day(&store);
            assert_eq!(read.len(), 1, "{case}");
            let stamp = chain.ts.as_microsecond();
            assert_eq!((read[0].0, read[0].1), (stamp, stamp), "{case}");
            assert_eq!(read[0].2.row, chain.rows[0], "{case}");
            assert_eq!(read[0].2.spot, chain.spot, "{case}");
            assert!(
                layout::chain_day(&store.root, &spy(), "2024-01-02").is_some(),
                "{case}: the day is held"
            );
        }
    }

    /// A chain's price, IV and greek columns carry 9 places under 1e9, its
    /// counts under 1e12: a row just inside is held exactly, one just past is
    /// refused, named, and nothing of it held.
    #[test]
    fn a_chain_figure_past_its_column_is_refused() {
        let (_tmp, store) = store();
        let chain = |ask: &str, open_interest: u64| {
            let mut chain = spy_chain(Some(2));
            chain.rows[0].ask = Some(d(ask));
            chain.rows[0].open_interest = Some(open_interest);
            chain
        };
        let inside = chain("999999999.999999999", 999_999_999_999);
        store.put_chain(&inside, &spy()).expect("inside");
        assert_eq!(chain_day(&store)[0].2.row, inside.rows[0]);
        for (field, past) in [
            ("ask", chain("1000000000", 1)),
            ("ask", chain("2.0000000001", 1)),
            ("open_interest", chain("2", 1_000_000_000_000)),
            ("delta", {
                let mut c = chain("2", 1);
                c.rows[0].delta = Some(d("-1000000000"));
                c
            }),
        ] {
            let refused = store.put_chain(&past, &spy()).expect_err(field);
            assert!(refused.contains(&format!(" {field} ")), "{refused}");
        }
        assert_eq!(chain_day(&store).len(), 1);
    }

    /// A vendor's empty answer over a piece is held: the piece is covered and
    /// reads no rows.
    #[test]
    fn held_empty_answers_empty() {
        let (_tmp, store) = store();
        let key = series(Interval::Daily, Adjustment::Raw, taji_databento::provider());
        let (a, b) = (JAN_2_2024, JAN_2_2024 + 5 * DAY);
        let p = store
            .seed(
                &key,
                &[],
                (a, b),
                false,
                fetch(b, a, b, Decimal::ZERO),
                None,
                None,
            )
            .expect("a ledger");
        assert_eq!(p.held(), [(a, b)]);
        assert!(covered(&p, a, b));
        assert!(
            store
                .read(&p, Timeframe::Daily, a, b)
                .expect("read")
                .is_empty()
        );
    }

    /// A registered series keeps the column its rule reads, by name.
    #[test]
    fn a_series_keeps_its_availability_column() {
        let (_tmp, store) = store();
        let mut p = registered(
            "earnings",
            1,
            Available::Column {
                column: "released".into(),
            },
        );
        if let Origin::Custom(custom) = &mut p.origin {
            custom.columns = vec!["eps".into(), "released".into()];
        }
        let table = Table {
            columns: vec!["eps".into(), "released".into()],
            rows: vec![(JAN_2_2024, vec![1.5, (JAN_2_2024 + 3_600) as f64])],
        };
        write_table(&store.root, &p, &table).expect("written");
        assert_eq!(read_table(&store.root, &p.id).expect("read"), table);
        assert_eq!(find_id(&store.root, &p.id), Some(p));
    }

    /// The test binary, run again on one ignored test with `env` set.
    fn child(test: &str, env: (&str, &Path)) -> std::process::Output {
        std::process::Command::new(std::env::current_exe().expect("this binary"))
            .args(["--exact", test, "--ignored", "--nocapture"])
            .env(env.0, env.1)
            .output()
            .expect("a child")
    }

    /// Another process's `connect` on a held store is [`Open::Held`], and sets
    /// no file aside.
    #[test]
    fn a_held_store_refuses_a_second_process() {
        let (_tmp, store) = store();
        store.connect().expect("this process holds it");
        let out = child(
            "hub::store::tests::connect_in_a_child",
            ("TAJI_HELD_STORE", &store.root),
        );
        assert!(
            out.status.success() && String::from_utf8_lossy(&out.stdout).contains("1 passed"),
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        for file in [db::FILE, catalog::FILE, pulls::FILE] {
            assert!(store.root.join(file).exists(), "{file}");
            assert!(!store.root.join(format!("{file}.bad")).exists(), "{file}");
        }
    }

    #[test]
    #[ignore = "a_held_store_refuses_a_second_process's child"]
    fn connect_in_a_child() {
        let root = PathBuf::from(std::env::var_os("TAJI_HELD_STORE").expect("TAJI_HELD_STORE"));
        let held = Store::new(root).connect();
        assert!(matches!(held, Err(Open::Held(_))), "{held:?}");
    }

    /// A spend log that will not open refuses every buy to pay, in words that
    /// say so, and still answers a quote and a free read.
    #[test]
    fn a_log_that_will_not_open_refuses_a_buy() {
        use crate::hub::budget::gate;
        use taji_brokerage::ReadError;

        let tmp = tempfile::tempdir().expect("a temp dir");
        let blocked = tmp.path().join("a-file");
        fs::write(&blocked, "").expect("a file where the root would be");
        let store = Store::new(blocked);
        let ceiling = Decimal::TEN;

        let refused = gate(&store, ceiling, Decimal::ONE, false, None, None);
        assert!(
            matches!(&refused, Err(ReadError::Budget { reason, .. })
                if reason.contains("spend log would not open") && !reason.contains("refuses")),
            "{refused:?}"
        );
        assert!(
            gate(&store, ceiling, Decimal::ONE, true, None, None).is_ok(),
            "a quote"
        );
        assert!(
            gate(&store, ceiling, Decimal::ZERO, false, None, None).is_ok(),
            "free"
        );
    }

    /// `plugin`'s buy on desk `D1` under a ceiling of `ceiling` dollars.
    fn buyer(plugin: &str, ceiling: i64) -> Buyer {
        Buyer {
            plugin: plugin.into(),
            ceiling: Decimal::from(ceiling),
            desk: "D1".into(),
        }
    }

    /// A pull of `cost_usd` on `buyer`'s buy.
    fn bought(cost_usd: Decimal) -> PullAsk<'static> {
        PullAsk {
            at_utc: 1,
            provider: "databento",
            product: "bars",
            dataset: "bars:AAPL",
            ask: json!({}),
            cost_usd,
        }
    }

    /// Two $0.60 buys of one plugin gated at once under its $1 ceiling, the
    /// device's far above: one passes, and what it holds keeps the other off
    /// until it drops. Another plugin's buy is held to its own ceiling alone.
    #[test]
    fn two_buys_never_pass_the_plugins_ceiling_together() {
        use crate::hub::budget::gate;
        use taji_brokerage::ReadError;

        let (_tmp, store) = crate::hub::fake::store();
        let p = buyer("p", 1);
        let its = Some((p.plugin.as_str(), p.ceiling));
        let buy = Decimal::new(60, 2);
        let barrier = std::sync::Barrier::new(2);
        let gates: Vec<_> = std::thread::scope(|s| {
            let gating: Vec<_> = (0..2)
                .map(|_| {
                    s.spawn(|| {
                        barrier.wait();
                        gate(&store, Decimal::ONE_HUNDRED, buy, false, None, its)
                    })
                })
                .collect();
            gating
                .into_iter()
                .map(|g| g.join().expect("a gate"))
                .collect()
        });
        let [held] = gates
            .iter()
            .filter_map(|g| g.as_ref().ok()?.1.clone())
            .collect::<Vec<_>>()
            .try_into()
            .unwrap_or_else(|_| panic!("one passed: {gates:?}"));
        let refused = gates
            .iter()
            .find_map(|g| g.as_ref().err())
            .expect("one refused");
        assert!(
            matches!(refused, ReadError::Budget { spent_usd, budget_usd, reason, .. }
                if *spent_usd == buy && *budget_usd == Decimal::ONE
                    && reason.starts_with("the data budget of p refuses $0.6, $0.6 spent of $1;")
                    && reason.ends_with("raise it in Taji's window: Plugins")),
            "{refused:?}"
        );
        let q = buyer("q", 1);
        gate(
            &store,
            Decimal::ONE_HUNDRED,
            buy,
            false,
            None,
            Some(("q", q.ceiling)),
        )
        .expect("q's own ceiling");
        drop((held, gates));
        gate(&store, Decimal::ONE_HUNDRED, buy, false, None, its).expect("the hold dropped");
    }

    /// A plugin's spend is what its own pulls cost, the device's every pull,
    /// as the log a store opens holds them and as pulls are begun; its ceiling
    /// holds it alone.
    #[test]
    fn a_plugins_spend_counts_only_its_own_pulls() {
        let tmp = tempfile::tempdir().expect("a root");
        let root = tmp.path().join("store");
        let log = Pulls::open_for_test(&root);
        let (p, q) = (buyer("p", 1), buyer("q", 1));
        log.local(&bought(Decimal::new(25, 2)), 1, Some(&p))
            .expect("p's");
        log.local(&bought(Decimal::new(50, 2)), 1, Some(&q))
            .expect("q's");
        log.local(&bought(Decimal::ONE), 1, None)
            .expect("the window's");
        drop(log);

        let store = Store::new(root);
        assert_eq!(store.spend_of("p"), Decimal::new(25, 2));
        assert_eq!(store.spend_of("q"), Decimal::new(50, 2));
        assert_eq!(store.spend(), Decimal::new(175, 2));
        (store.buying(Some(&p)).pull(&bought(Decimal::new(10, 2))))
            .expect("begun")
            .answered(1);
        assert_eq!(store.spend_of("p"), Decimal::new(35, 2));
        assert_eq!(store.spend_of("q"), Decimal::new(50, 2));
        let half = Some(("p", Decimal::new(50, 2)));
        let over = store.reserve(Decimal::new(20, 2), Decimal::TEN, false, half);
        assert!(
            matches!(over, Err(Declined::Plugin(spent)) if spent == Decimal::new(35, 2)),
            "{over:?}"
        );
        (store.reserve(Decimal::new(15, 2), Decimal::TEN, false, half)).expect("on its ceiling");
    }

    /// What the vendor bills above a plugin's pull's quote counts in the
    /// plugin's spend, as the store runs and as a log opened again reads it,
    /// so its next buy is held to what was billed.
    #[test]
    fn a_billed_raise_counts_in_the_plugins_spend() {
        let tmp = tempfile::tempdir().expect("a root");
        let root = tmp.path().join("store");
        let store = Store::new(root.clone());
        let p = buyer("p", 1);
        let mut pull = (store.buying(Some(&p)).pull(&bought(Decimal::new(20, 2)))).expect("begun");
        let raw = taji_brokerage::traits::Raw {
            format: "test",
            pages: Vec::new(),
            request: Vec::new(),
        };
        pull.stored(1, &raw);
        pull.billed(Decimal::new(90, 2));
        assert_eq!(store.spend_of("p"), Decimal::new(90, 2));
        let over = store.reserve(
            Decimal::new(20, 2),
            Decimal::TEN,
            false,
            Some(("p", p.ceiling)),
        );
        assert!(
            matches!(over, Err(Declined::Plugin(spent)) if spent == Decimal::new(90, 2)),
            "{over:?}"
        );
        assert_eq!(
            Pulls::open_for_test(&root).spend_of("p"),
            Decimal::new(90, 2)
        );
    }

    /// `table`'s rows at `root`.
    fn rows_in(root: &Path, table: &'static str) -> i64 {
        db::read(root, move |c| {
            c.query_row(&format!("SELECT count(*) FROM {table}"), [], |r| r.get(0))
                .map_err(|e| e.to_string())
        })
        .expect("a count")
    }

    /// `sql` committed at `root`.
    fn committed(root: &Path, sql: &'static str) {
        db::write_sync(
            root,
            db::Applying::default(),
            move |c| c.execute_batch(sql).map_err(|e| e.to_string()),
            |_, ()| Ok(()),
        )
        .expect("committed");
    }

    #[test]
    fn a_root_closes_with_its_last_store() {
        let tmp = tempfile::tempdir().expect("a dir");
        let store = Store::new(tmp.path().to_path_buf());
        store.connect().expect("opened");
        assert!(db::opened(tmp.path()));
        committed(
            &store.root,
            "CREATE TABLE kept(x INT); INSERT INTO kept VALUES (1)",
        );
        let clone = store.clone();
        drop(store);
        assert!(db::opened(tmp.path()), "a clone holds it");
        drop(clone);
        assert!(!db::opened(tmp.path()), "closed as the last store drops");
        let store = Store::new(tmp.path().to_path_buf());
        assert_eq!(rows_in(&store.root, "kept"), 1);
    }

    /// The last store's drop is back once a write queued before it has ended,
    /// its end reaching the root by path as [`Store::extend`]'s does, and the
    /// root's files are closed: no store query outlives its owner.
    #[test]
    fn the_last_store_drops_once_its_queued_write_ends() {
        let tmp = tempfile::tempdir().expect("a dir");
        let store = Store::new(tmp.path().to_path_buf());
        let (tx, rx) = std::sync::mpsc::channel();
        let root = store.root.clone();
        let dropping = Arc::downgrade(&store.handle);
        db::write(
            &store.root,
            db::Applying::default(),
            move |c| {
                // In flight until the last store's drop has begun, which must then wait for it.
                taji_types::testing::until("the store dropped", || dropping.strong_count() == 0);
                c.execute_batch("CREATE TABLE late(x INT); INSERT INTO late VALUES (1)")
                    .map_err(|e| e.to_string())
            },
            |_, ()| Ok(()),
            move |written| {
                let pulls = db::pulls(&root).map(drop).map_err(|e| e.to_string());
                let _ = tx.send(written.and(pulls));
            },
        )
        .expect("queued");
        drop(store);
        assert_eq!(rx.try_recv(), Ok(Ok(())));
        assert!(!db::opened(tmp.path()));
        let store = Store::new(tmp.path().to_path_buf());
        assert_eq!(rows_in(&store.root, "late"), 1);
    }

    #[test]
    fn a_temp_store_removes_its_dir() {
        let store = Store::temp();
        store.connect().expect("opened");
        committed(
            &store.root,
            "CREATE TABLE t(x INT); INSERT INTO t VALUES (1)",
        );
        let dir = store.root.parent().expect("its dir").to_path_buf();
        assert!(dir.join("datasets").join(FILE).exists());
        drop(store);
        assert!(!dir.exists());
    }

    /// The memory store writes, logs and lists, and leaves no file behind.
    #[test]
    fn the_memory_store_writes_no_file() {
        let store = Store::memory();
        let key = Series {
            symbol: "MEMORYONLY".into(),
            ..series(Interval::Daily, Adjustment::Raw, taji_databento::provider())
        };
        let p = store
            .seed(
                &key,
                &[bar(JAN_2_2024)],
                (JAN_2_2024, JAN_2_2024 + DAY),
                false,
                fetch(JAN_2_2024, JAN_2_2024, JAN_2_2024 + DAY, Decimal::ZERO),
                None,
                None,
            )
            .expect("written");
        assert!(list(&store.root).contains(&p));
        store
            .pull(&PullAsk {
                at_utc: 100,
                dataset: "bars:memory",
                ask: json!({"from": 0, "to": 60}),
                ..bought(Decimal::new(25, 2))
            })
            .expect("begun")
            .answered(1);
        let dataset = layout::dataset_id("bars:memory");
        assert!(
            (store.pull_rows().expect("the log").iter())
                .any(|row| row.dataset == dataset && row.status == "ok"),
            "the log holds the pull"
        );
        assert!(!store.root.join(pulls::FILE).exists());
        assert!(!store.root.exists());
    }

    /// A refetch of the same rows after a `forget` is a new write: its stamp moves.
    #[test]
    fn a_refetch_after_forget_moves_the_stamp() {
        let (_tmp, store) = store();
        let key = ProductKey {
            provider: taji_alpaca::provider(),
            product: DataProduct::Trades,
            class: InstrumentClass::Equity,
            symbol: Some("AAPL".into()),
            session: EquitySession::Regular,
            asked: None,
        };
        let rows = [(1, "{\"ts_utc\":1}".to_string())];
        store.write(&key, &rows, (0, 60), 100).expect("rows");
        store.settled().expect("landed");
        let first = version(&store.root, &product_id(&key)).expect("a stamp");
        store.forget(&key).expect("forgotten");
        store
            .write(&key, &rows, (0, 60), 200)
            .expect("the same rows");
        store.settled().expect("landed");
        assert!(version(&store.root, &product_id(&key)).expect("a stamp") > first);
        assert_eq!(
            version(&store.root, "trades:alpaca:equity:MSFT:regular"),
            Err("trades:alpaca:equity:MSFT:regular: not held".into())
        );
    }

    /// No product's read answers a row knowable after its cut.
    #[test]
    fn no_read_answers_past_its_cut() {
        let (_tmp, store) = store();
        let at = JAN_31_1430 + 120;
        let key = series(
            Interval::OneMinute,
            Adjustment::Raw,
            taji_databento::provider(),
        );
        let p = store
            .seed(
                &key,
                &(0..4)
                    .map(|i| bar(JAN_31_1430 + i * 60))
                    .collect::<Vec<_>>(),
                (JAN_31_1430, JAN_31_1430 + 240),
                false,
                fetch(at, JAN_31_1430, JAN_31_1430 + 240, Decimal::ZERO),
                None,
                None,
            )
            .expect("bars");
        assert!(
            store
                .read(&p, Timeframe::OneMinute, JAN_31_1430, at)
                .expect("bars")
                .iter()
                .all(|b| b.time < at)
        );

        let mut early = spy_chain(Some(2));
        let mut late = spy_chain(Some(3));
        late.ts = early
            .ts
            .checked_add(jiff::SignedDuration::from_mins(1))
            .expect("later");
        early.rows[0].ts = Some(early.ts);
        store.put_chain(&early, &spy()).expect("early");
        store.put_chain(&late, &spy()).expect("late");
        store.settled().expect("landed");
        let cut = early.ts.as_microsecond();
        let rows = read_chain(
            &store.root,
            &chain_id(&spy(), taji_schwab::provider()),
            "2024-01-02",
            i64::MIN,
            i64::MAX,
            cut,
        )
        .expect("the day");
        assert_eq!(rows.len(), 1);
        assert!(rows.iter().all(|r| r.1 <= cut));

        let mut custom = registered(
            "vix1d",
            1,
            Available::Column {
                column: "released".into(),
            },
        );
        if let Origin::Custom(c) = &mut custom.origin {
            c.columns = vec!["value".into(), "released".into()];
        }
        let table = Table {
            columns: vec!["value".into(), "released".into()],
            rows: vec![
                (JAN_2_2024, vec![1.0, (JAN_2_2024 + 60) as f64]),
                (JAN_2_2024 + DAY, vec![2.0, (JAN_2_2024 + DAY + 60) as f64]),
            ],
        };
        write_table(&store.root, &custom, &table).expect("a series");
        let (_, rows) = stamped(&store.root, &list(&store.root), "vix1d", None)
            .expect("stamped")
            .expect("registered");
        let cut = JAN_2_2024 + 60;
        assert_eq!(
            rows.iter().filter(|r| r.0 <= cut).count(),
            1,
            "one row knowable by the cut"
        );

        let trades = ProductKey {
            provider: taji_alpaca::provider(),
            product: DataProduct::Trades,
            class: InstrumentClass::Equity,
            symbol: Some("AAPL".into()),
            session: EquitySession::Regular,
            asked: None,
        };
        let row = |ts: i64| (ts, format!("{{\"ts_utc\":{ts}}}"));
        store
            .write(&trades, &[row(10), row(20), row(30)], (0, 60), 100)
            .expect("trades");
        store.settled().expect("landed");
        assert_eq!(store.load(&trades, 0, 20).expect("trades"), vec![row(10)]);
    }

    /// The datasets the writes queued past `window`'s watermark declared, and
    /// whether one declared none.
    fn declared(window: &Window) -> (Vec<i64>, bool) {
        let writes = window.held.writes.lock().expect("the ledger");
        let mut ids: Vec<i64> = (writes.touched.iter())
            .filter(|(_, seq)| **seq > window.from)
            .map(|(id, _)| *id)
            .collect();
        ids.sort_unstable();
        (ids, writes.all > window.from)
    }

    /// `ids` declared, and no write undeclared.
    fn only(mut ids: Vec<i64>) -> (Vec<i64>, bool) {
        ids.sort_unstable();
        (ids, false)
    }

    /// A write of nothing at all, declared on `touches`, landed.
    fn touching(store: &Store, touches: db::Touches) {
        db::write_sync_touching(
            &store.root,
            touches,
            db::Applying::default(),
            |_| Ok(()),
            |_, ()| Ok(()),
        )
        .expect("written");
    }

    /// A write that holds the writer from its rows until the sender answered
    /// drops: back once it holds it.
    fn holding(store: &Store) -> std::sync::mpsc::Sender<()> {
        let (began, begun) = std::sync::mpsc::channel();
        let (release, held) = std::sync::mpsc::channel::<()>();
        db::write_touching(
            &store.root,
            db::Touches::None,
            db::Applying::default(),
            move |_| {
                let _ = began.send(());
                let _ = held.recv();
                Ok(())
            },
            |_, ()| Ok(()),
            |_| {},
        )
        .expect("queued");
        begun.recv().expect("the writer held");
        release
    }

    fn trades() -> ProductKey {
        ProductKey {
            provider: taji_alpaca::provider(),
            product: DataProduct::Trades,
            class: InstrumentClass::Equity,
            symbol: Some("AAPL".into()),
            session: EquitySession::Regular,
            asked: None,
        }
    }

    fn trades_tail() -> ProductKey {
        ProductKey {
            asked: Some("tail=1".into()),
            ..trades()
        }
    }

    fn vix1d() -> (Provenance, Table) {
        let at_close = Available::LocalTime {
            local_time: "20:00".into(),
            zone: "UTC".into(),
        };
        let table = Table {
            columns: vec!["value".into()],
            rows: vec![(JAN_2_2024, vec![1.0]), (JAN_2_2024 + DAY, vec![2.0])],
        };
        (registered("vix1d", 1, at_close), table)
    }

    /// A write moves a window opened before it was queued, landed or not, and
    /// leaves one opened once it has ended.
    #[test]
    fn a_write_moves_the_window_opened_before_it_alone() {
        let (_tmp, store) = store();
        let before = store.window().expect("a window");
        touching(&store, db::Touches::Some(vec![7]));
        let moved = before.untouched(&[7]).expect_err("moved");
        assert_eq!(moved.dataset, Some(7));
        assert!(moved.seq > before.from);
        let after = store.window().expect("a window");
        assert!(after.from >= moved.seq, "the watermark is past the write");
        assert_eq!(after.untouched(&[7]), Ok(()));
        store.settled().expect("landed");
        assert_eq!(
            before.untouched(&[7]),
            Err(moved),
            "landed, it still moved the window"
        );
    }

    /// A window opened after a write's rows committed and before its catalog
    /// half did is moved by it, alone and in a batch.
    #[test]
    fn a_write_between_its_rows_and_its_catalog_moves_the_window() {
        for batched in [false, true] {
            let (_tmp, store) = store();
            let hold = batched.then(|| holding(&store));
            let (began, begun) = std::sync::mpsc::channel();
            let (release, held) = std::sync::mpsc::channel::<()>();
            let (ended, end) = std::sync::mpsc::channel();
            db::write_touching(
                &store.root,
                db::Touches::Some(vec![7]),
                db::Applying::default(),
                |_| Ok(()),
                move |_, ()| {
                    let _ = began.send(());
                    let _ = held.recv();
                    Ok(())
                },
                move |written| {
                    let _ = ended.send(written);
                },
            )
            .expect("queued");
            if batched {
                touching_queued(&store, db::Touches::None, Beside::Clean);
            }
            let (rows, _) = db::commits(&store.root);
            drop(hold);
            begun.recv().expect("its rows committed");
            let window = store.window().expect("a window");
            drop(release);
            end.recv().expect("ended").expect("written");
            if batched {
                assert_eq!(
                    db::commits(&store.root).0,
                    rows + 2,
                    "the hold's rows, then the batch's"
                );
            }
            assert_eq!(
                window.untouched(&[7]).map_err(|m| m.dataset),
                Err(Some(7)),
                "batched: {batched}"
            );
        }
    }

    #[test]
    fn an_undeclared_write_moves_every_window() {
        let (_tmp, store) = store();
        let first = store.window().expect("a window");
        touching(&store, db::Touches::Some(vec![7]));
        let second = store.window().expect("a window");
        touching(&store, db::Touches::All);
        for window in [&first, &second] {
            assert_eq!(window.untouched(&[8]).map_err(|m| m.dataset), Err(None));
            assert_eq!(window.untouched(&[]).map_err(|m| m.dataset), Err(None));
        }
        assert_eq!(declared(&second), (Vec::new(), true));
    }

    /// A settle and a checkpoint take their turn on the writer and end past the
    /// watermark, but move no window.
    #[test]
    fn a_settle_and_a_checkpoint_move_no_window() {
        type Act = fn(&Store) -> Result<(), String>;
        let acts: [(&str, Act); 2] = [
            ("settled", Store::settled),
            ("checkpoint", Store::checkpoint),
        ];
        for (case, act) in acts {
            eprintln!("case: {case}");
            let (_tmp, store) = store();
            let window = store.window().expect("a window");
            act(&store).expect(case);
            assert_eq!(declared(&window), (Vec::new(), false), "{case}");
            assert_eq!(window.untouched(&[7]), Ok(()), "{case}");
            assert!(
                store.window().expect("a window").from > window.from,
                "{case}: past the watermark"
            );
            touching(&store, db::Touches::Some(vec![7]));
            assert!(
                window.untouched(&[7]).is_err(),
                "{case}: a write that touches it moves it"
            );
        }
    }

    /// A write moves a window on each dataset it writes, as it is queued, and on
    /// no other. A tail alone applies its pull under its range; a tail's dump
    /// deletes its rows and catalog rows alone, so its range is not declared.
    #[test]
    fn a_write_declares_only_what_it_writes() {
        type Act = fn(&Store);
        const PIECE: (i64, i64) = (JAN_2_2024, JAN_2_2024 + 2 * DAY);
        fn ranged(store: &Store) {
            store
                .write(&trades(), &[(1, "{}".into())], (1, 30), 100)
                .expect("queued");
        }
        fn tailed(store: &Store) {
            store
                .write_with_tail(
                    &trades(),
                    Some((&[(1, "{}".into())], (1, 30))),
                    Some((&trades_tail(), &json!({"n": 1}))),
                    100,
                )
                .expect("queued");
        }
        fn landed(store: &Store) {
            store.settled().expect("landed");
        }
        fn file() -> Provenance {
            let (mut file, _) = vix1d();
            file.rows = 0;
            if let Origin::Custom(custom) = &mut file.origin {
                custom.kind = Kind::File;
                custom.columns = Vec::new();
                custom.available = None;
            }
            file
        }
        let of = layout::dataset_id;
        let [range, tail] = [trades(), trades_tail()].map(|key| of(&product_id(&key)));
        let [aapl, msft] = ["AAPL", "MSFT"].map(|symbol| of(&series_id(&named(symbol))));
        let nothing: Act = |_| {};
        // Each row: what the store holds before the window opens, the write, what it declares.
        let writes: [(&str, Act, Act, Vec<i64>); 14] = [
            ("a range", nothing, ranged, vec![range]),
            ("a range and its tail", nothing, tailed, vec![range, tail]),
            (
                "a tail alone",
                |store| {
                    ranged(store);
                    landed(store);
                },
                |store| {
                    store
                        .write_with_tail(
                            &trades(),
                            None,
                            Some((&trades_tail(), &json!({"n": 1}))),
                            100,
                        )
                        .expect("queued");
                },
                vec![range, tail],
            ),
            (
                "a series extended",
                nothing,
                |store| {
                    let write =
                        Piece::new(named("AAPL"), &[bar(PIECE.0)], PIECE, PIECE.1, None, None)
                            .expect("a piece");
                    store.extend(write).expect("queued");
                },
                vec![aapl],
            ),
            (
                "a series pulled, extended and landed",
                nothing,
                |store| held_aapl(store, PIECE),
                vec![aapl],
            ),
            (
                "a series dumped",
                |store| held_aapl(store, PIECE),
                |store| {
                    let aapl = layout::dataset_id(&series_id(&named("AAPL")));
                    store.dump(aapl).expect("dumped");
                },
                vec![aapl],
            ),
            (
                "a tail dumped",
                |store| {
                    tailed(store);
                    landed(store);
                },
                |store| {
                    let tail = layout::dataset_id(&product_id(&trades_tail()));
                    store.dump(tail).expect("dumped");
                },
                vec![tail],
            ),
            (
                "an answer appended",
                nothing,
                |store| {
                    store
                        .append(&instrument(Some("kind=x")), 100, &json!({"n": 1}))
                        .expect("queued");
                },
                vec![of(&product_id(&instrument(Some("kind=x"))))],
            ),
            (
                "a range forgotten",
                |store| {
                    ranged(store);
                    landed(store);
                },
                |store| store.forget(&trades()).expect("queued"),
                vec![range],
            ),
            (
                "a range forgotten, then restated",
                |store| {
                    ranged(store);
                    landed(store);
                    store.forget(&trades()).expect("queued");
                    landed(store);
                },
                |store| store.forget_restated(&trades()).expect("queued"),
                vec![range],
            ),
            (
                "a pull taken in",
                |store| answered_pull(store, &named("AAPL"), PIECE, 0),
                |store| store.taken_in(&series_id(&named("AAPL")), None),
                vec![aapl],
            ),
            (
                "a chain",
                nothing,
                |store| {
                    store
                        .put_chain(&spy_chain(Some(2)), &spy())
                        .expect("queued");
                },
                vec![of(&chain_id(&spy(), taji_schwab::provider()))],
            ),
            (
                "a registered table",
                nothing,
                |store| {
                    let (series, table) = vix1d();
                    write_table(&store.root, &series, &table).expect("the table");
                },
                vec![of(&vix1d().0.id)],
            ),
            (
                "a registered file",
                nothing,
                |store| {
                    write_bytes(&store.root, &file(), "notes.txt", b"the bytes").expect("the file");
                },
                vec![of(&file().id)],
            ),
        ];
        let others = [msft, of(&product_id(&instrument(None)))];
        for (case, before, write, ids) in writes {
            eprintln!("case: {case}");
            let (_tmp, store) = store();
            before(&store);
            let window = store.window().expect("a window");
            write(&store);
            let moved = |asked: &[i64]| window.untouched(asked).map_err(|m| m.dataset);
            assert_eq!(declared(&window), only(ids.clone()), "{case}");
            for id in ids {
                assert_eq!(moved(&[id]), Err(Some(id)), "{case}");
                assert_eq!(moved(&[msft, id]), Err(Some(id)), "{case}");
            }
            assert_eq!(moved(&others), Ok(()), "{case}: another dataset");
        }
    }

    /// Where the write that moved a window fails alone, beside it in its batch.
    #[derive(Clone, Copy, PartialEq, Eq, Debug)]
    enum Beside {
        Clean,
        RowsFail,
        CatalogFails,
    }

    /// The wait for the write that moved a window, held behind another, ends
    /// once it has, in the batch path and both fallbacks; it is pending until.
    #[tokio::test]
    async fn a_window_waits_out_the_write_that_moved_it() {
        use futures_util::FutureExt;
        for beside in [Beside::Clean, Beside::RowsFail, Beside::CatalogFails] {
            let (_tmp, store) = store();
            let window = store.window().expect("a window");
            let release = holding(&store);
            touching_queued(&store, db::Touches::Some(vec![7]), Beside::Clean);
            touching_queued(&store, db::Touches::None, beside);
            let moved = window.untouched(&[7]).expect_err("moved");
            assert!(
                window.wait_out(&moved).now_or_never().is_none(),
                "{beside:?}: pending while the write is held"
            );
            drop(release);
            tokio::time::timeout(std::time::Duration::from_secs(60), window.wait_out(&moved))
                .await
                .unwrap_or_else(|_| panic!("{beside:?}: the wait hung"))
                .expect("waited out");
            assert_eq!(
                store.window().expect("a window").untouched(&[7]),
                Ok(()),
                "{beside:?}: the watermark is past it"
            );
        }
    }

    /// A write of nothing declared on `touches`, queued, failing as `beside` says.
    fn touching_queued(store: &Store, touches: db::Touches, beside: Beside) {
        db::write_touching(
            &store.root,
            touches,
            db::Applying::default(),
            move |_| match beside {
                Beside::RowsFail => Err("rows failed by a test".to_string()),
                _ => Ok(()),
            },
            move |_, ()| match beside {
                Beside::CatalogFails => Err("catalog failed by a test".to_string()),
                _ => Ok(()),
            },
            |_| {},
        )
        .expect("queued");
    }
}
