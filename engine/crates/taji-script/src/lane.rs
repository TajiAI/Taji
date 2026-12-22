use std::collections::HashMap;
use std::fmt;
use std::hash::{BuildHasher, Hasher};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};

use sha2::{Digest, Sha256};
use taji_indicators::manifest::{Feed, Manifest};
use taji_indicators::stream::Bar;

use crate::rustc::{self, Diagnostic};
use crate::wasm::{self, SEATS, Seats};

/// A registry of [`wasm::Def`]s and [`wasm::Instance`]s, each run on its caller's thread; clones share it.
/// Every lane's instances count against one process-wide cap, and every lane reads and fills the
/// process's disk cache ([`set_cache`]).
#[derive(Clone)]
pub struct Lane {
    registry: Arc<Mutex<Registry>>,
    seats: &'static Seats,
    /// A cache of this lane's own in place of the process's.
    cache: Option<Arc<Disk>>,
}

impl Default for Lane {
    fn default() -> Self {
        Lane {
            registry: Arc::default(),
            seats: &SEATS,
            cache: None,
        }
    }
}

/// A MAC of its input under a key no other program holds, `None` while there is none (a locked vault).
pub type Seal = Box<dyn Fn(&[u8]) -> Option<[u8; 32]> + Send + Sync>;

/// A cache directory and what its files are sealed by, and a package's directory of modules beside it,
/// read where the cache has none and never written.
struct Disk {
    dir: PathBuf,
    seal: Seal,
    packaged: Option<PathBuf>,
}

static CACHE: OnceLock<Disk> = OnceLock::new();

/// `dir` as the process's cache of compiled modules (M7i decision 17), read by every [`Lane`], each file
/// loaded only under `seal`'s MAC of its name and bytes, then `packaged`, the modules `stage.sh` laid in the
/// package under the same names; the first call alone sets it. Unset, nothing is cached on disk.
pub fn set_cache(dir: PathBuf, packaged: Option<PathBuf>, seal: Seal) {
    let _ = std::fs::create_dir_all(&dir);
    // A compile directory a killed kernel left beside it: none lives past the compiler's wall.
    let old = |p: &std::path::Path| {
        let made = std::fs::metadata(p).and_then(|m| m.modified()).ok();
        made.and_then(|m| m.elapsed().ok())
            .is_some_and(|age| age > std::time::Duration::from_secs(600))
    };
    let beside = dir.parent().and_then(|p| std::fs::read_dir(p).ok());
    for left in beside.into_iter().flatten().flatten() {
        if left.file_name().to_string_lossy().starts_with("build-") && old(&left.path()) {
            let _ = std::fs::remove_dir_all(left.path());
        }
    }
    let _ = CACHE.set(Disk {
        dir,
        seal,
        packaged,
    });
}

/// `source` compiled by the bundle `bundle` (a `taji-rustc/` whose `bin/rustc` runs on this host) and written in
/// `out` as the cache holds it, under the name a kernel beside that bundle's `taji/` looks it up by on any OS: how
/// `stage.sh` lays a package's `indicators/` where it cannot run the package's kernel.
///
/// # Errors
/// The bundle's id unread, rustc's first error, or the module not written.
pub fn lay(bundle: &Path, source: &str, out: &Path) -> Result<(), String> {
    // rustc runs in its build directory, where a relative bundle names nothing.
    let bundle = std::path::absolute(bundle).map_err(|e| format!("{}: {e}", bundle.display()))?;
    let toolchain = || rustc::Toolchain::of(&bundle);
    let disk = Disk {
        dir: out.to_path_buf(),
        seal: Box::new(|_| None),
        packaged: None,
    };
    let cache = Cache {
        disk: &disk,
        id: Some(toolchain().bundle_id()?),
    };
    let wasm = rustc::compile_by(source, || Ok(toolchain()))
        .map_err(|d| d.first().map_or_else(String::new, |d| d.message.clone()))?;
    let path = cache.wasm(source).expect("an id");
    cache.put(&path, &wasm);
    match cache.read(&path) {
        Some(_) => Ok(()),
        None => Err(format!("{}: not written", path.display())),
    }
}

/// Where a compile makes its directory: beside the process's cache, `None` with none set.
pub(crate) fn builds() -> Option<PathBuf> {
    Some(CACHE.get()?.dir.parent()?.to_path_buf())
}

/// Held only to look an id up, never across a run.
#[derive(Default)]
struct Registry {
    defs: HashMap<DefId, wasm::Def>,
    by_source: HashMap<String, DefId>,
    instances: HashMap<InstanceId, Arc<Mutex<wasm::Instance>>>,
    scratches: HashMap<DefId, Scratched>,
    next: u32,
}

/// A live scratch definition's source, and its module as rustc built it where that is to be written to
/// the cache if it is kept.
struct Scratched {
    source: String,
    unstored: Option<Vec<u8>>,
}

impl Registry {
    fn id(&mut self) -> u32 {
        self.next += 1;
        self.next
    }

    /// A definition of `source` held already, kept or a live scratch's, and its module unstored.
    fn held(&self, source: &str) -> Option<(wasm::Def, Option<Vec<u8>>)> {
        if let Some(def) = self.by_source.get(source) {
            return Some((self.defs.get(def)?.clone(), None));
        }
        let (def, scratched) = self.scratches.iter().find(|(_, s)| s.source == source)?;
        Some((self.defs.get(def)?.clone(), scratched.unstored.clone()))
    }
}

#[derive(Clone, Debug)]
pub struct Compiled {
    pub def: DefId,
    pub manifest: Manifest,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct DefId(u32);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct InstanceId {
    pub(crate) def: DefId,
    pub(crate) local: u32,
}

/// `at` is the bar whose `next` faulted, None in `setup`; `line` and `column`
/// (1-based) only when a panic placed it in the script's own file. A Budget or
/// Memory fault's `message` names the limit it crossed: the fuel it ran out of,
/// `memory past 4 MiB` or `too many indicator instances (<N>)`.
#[derive(Clone, Debug, PartialEq)]
pub struct Fault {
    pub kind: FaultKind,
    pub message: String,
    pub at: Option<i64>,
    pub line: Option<u32>,
    pub column: Option<u32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FaultKind {
    Threw,
    Budget,
    Memory,
}

impl Fault {
    pub(crate) fn threw(message: String) -> Fault {
        Fault {
            kind: FaultKind::Threw,
            message,
            at: None,
            line: None,
            column: None,
        }
    }
}

impl fmt::Display for Fault {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match (self.kind, self.at) {
            (FaultKind::Threw, Some(t)) => write!(f, "threw at {}: {}", utc(t), self.message)?,
            (FaultKind::Threw, None) => write!(f, "threw in setup: {}", self.message)?,
            (_, Some(t)) => f.write_str(&faulted_at(&self.message, &format!("at {}", utc(t))))?,
            (_, None) => f.write_str(&faulted_at(&self.message, "in setup"))?,
        }
        if let (Some(line), Some(column)) = (self.line, self.column) {
            write!(f, " (line {line}:{column})")?;
        }
        Ok(())
    }
}

/// `message`, its first sentence ending on where it happened.
#[must_use]
pub fn faulted_at(message: &str, place: &str) -> String {
    match message.split_once(". ") {
        Some((what, advice)) => format!("{what} {place}. {advice}"),
        None => format!("{message} {place}"),
    }
}

/// UTC seconds as RFC 3339, by Hinnant's `civil_from_days`.
pub(crate) fn utc(t: i64) -> String {
    let (days, s) = (t.div_euclid(86_400), t.rem_euclid(86_400));
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!(
        "{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z",
        s / 3600,
        s % 3600 / 60,
        s % 60
    )
}

/// A history's columns: one per output, then one colour column per
/// [`Manifest::slot_keys`] entry, a palette slot or a computed colour's
/// `0xRRGGBBAA`, NaN where `next` gave none; its
/// drawings and tables at the end as the wire's `drawings` JSON, [`NO_DRAWINGS`]
/// when it holds none; and whether it read a `data` series' `.forming`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Batch {
    pub values: Vec<Vec<f64>>,
    pub paints: Vec<Vec<f64>>,
    pub drawings: String,
    pub repaints: bool,
}

impl Batch {
    /// Whether `self` and `other` hold the same values, paints (any NaN equal
    /// to any NaN) and final drawings.
    #[must_use]
    pub fn same(&self, other: &Batch) -> bool {
        let cols = |x: &[Vec<f64>], y: &[Vec<f64>]| {
            x.len() == y.len()
                && (x.iter().zip(y)).all(|(x, y)| {
                    x.len() == y.len() && x.iter().zip(y).all(|(&a, &b)| crate::check::same(a, b))
                })
        };
        cols(&self.values, &other.values)
            && cols(&self.paints, &other.paints)
            && self.drawings == other.drawings
    }
}

/// A step's row, split as [`Batch`]; `drawings` only when the step moved them;
/// `repaints` since the last history.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Stepped {
    pub values: Vec<f64>,
    pub paints: Vec<f64>,
    pub drawings: Option<String>,
    pub repaints: bool,
}

/// The `drawings` of a script holding no drawing or table.
pub const NO_DRAWINGS: &str = r#"{"lines":[],"labels":[],"boxes":[],"polylines":[],"tables":[]}"#;

impl Lane {
    pub fn start() -> Lane {
        Lane::default()
    }

    pub fn shared() -> &'static Lane {
        static LANE: OnceLock<Lane> = OnceLock::new();
        LANE.get_or_init(Lane::start)
    }

    /// `source` compiled by rustc, or the definition an earlier compile of it left.
    pub fn compile(&self, source: &str) -> Result<Compiled, Vec<Diagnostic>> {
        self.compiled(source, true)
    }

    /// `source` for the caller alone, which [`drop_def`](Self::drop_def)s it: no other caller's release can
    /// drop it between two of its calls. A module this lane holds of `source`, or the cache's, runs no rustc;
    /// the floor's refusals stand all the same.
    pub fn scratch(&self, source: &str) -> Result<Compiled, Vec<Diagnostic>> {
        self.compiled(source, false)
    }

    /// Refused with `memory` past the process's count of instances (M7i decision 11).
    pub fn instance(&self, def: DefId, params: &serde_json::Value) -> Result<InstanceId, Fault> {
        let d = self.def(def)?;
        let seat = self.seats.take()?;
        let instance = wasm::Instance::new(&d, &d.manifest(params)?, params, seat)?;
        let mut r = self.registry();
        let id = InstanceId { def, local: r.id() };
        r.instances.insert(id, Arc::new(Mutex::new(instance)));
        Ok(id)
    }

    /// `feeds` is one column per bar for each of the manifest's
    /// [`feeds`](Manifest::feeds) columns, in that order, then the bars'
    /// intrabars, if any, as one column.
    pub fn history(
        &self,
        id: InstanceId,
        bars: &[Bar],
        feeds: &[Vec<f64>],
        tail_forming: bool,
    ) -> Result<Batch, Fault> {
        self.on(id, |i| i.history(bars, feeds, tail_forming))
    }

    /// `feed` is this bar's row of the feed columns, then its intrabars.
    pub fn step(
        &self,
        id: InstanceId,
        bar: &Bar,
        feed: &[f64],
        closed: bool,
    ) -> Result<Stepped, Fault> {
        self.on(id, |i| i.step(bar, feed, closed))
    }

    /// `info` as the instance's `ctx.syminfo` for the runs after it: an object keyed by the SDK's `Syminfo`, a
    /// key it lacks null.
    pub fn syminfo(&self, id: InstanceId, info: &serde_json::Value) -> Result<(), Fault> {
        self.on(id, |i| i.syminfo(info))
    }

    /// Each `data.product` entry's columns for the runs after it: an object of
    /// entry name to `[[column, kind], …]`, `kind` `number`, `bool` or `list`,
    /// in the order its pool rows hold them ([`PRODUCT_WIDTH`](taji_indicators::manifest::PRODUCT_WIDTH)).
    pub fn columns(&self, id: InstanceId, columns: &serde_json::Value) -> Result<(), Fault> {
        self.on(id, |i| i.columns(columns))
    }

    pub fn drop_instance(&self, id: InstanceId) {
        self.registry().instances.remove(&id);
    }

    /// A later compile of `source` compiles it afresh; its instances run on.
    pub fn release(&self, source: &str) {
        let mut r = self.registry();
        if let Some(def) = r.by_source.remove(source) {
            r.defs.remove(&def);
        }
    }

    /// A [`scratch`](Self::scratch) definition goes; its instances run on.
    pub fn drop_def(&self, def: DefId) {
        let mut r = self.registry();
        r.defs.remove(&def);
        r.scratches.remove(&def);
    }

    /// A [`scratch`](Self::scratch) definition of `source` kept as the one
    /// [`compile`](Self::compile) answers for it, rustc unrun; dropped when a
    /// compile holds one already.
    pub fn keep(&self, def: DefId, source: &str) {
        let mut r = self.registry();
        let wasm = r.scratches.remove(&def).and_then(|s| s.unstored);
        if r.by_source.contains_key(source) {
            r.defs.remove(&def);
            return;
        }
        r.by_source.insert(source.into(), def);
        let kept = r.defs.get(&def).cloned();
        drop(r);
        if let (Some(cache), Some(wasm), Some(kept)) = (self.cache(), wasm, kept) {
            cache.fill(source, &wasm, &kept);
        }
    }

    /// Whether [`compile`](Self::compile) answers `source` without rustc.
    pub fn holds(&self, source: &str) -> bool {
        self.registry().by_source.contains_key(source)
    }

    /// `def`'s manifest with its `data` under `params`, checked.
    pub fn bound(&self, def: DefId, params: &serde_json::Value) -> Result<Manifest, Fault> {
        self.def(def)?.manifest(params)
    }

    /// The newest log lines.
    pub(crate) fn logs(&self, id: InstanceId) -> Result<Vec<String>, Fault> {
        self.on(id, wasm::Instance::logs)
    }

    /// A closed history on the write check's strict fuel ([`wasm::Instance::fixture`]).
    pub(crate) fn fixture_history(
        &self,
        id: InstanceId,
        bars: &[Bar],
        feeds: &[Vec<f64>],
    ) -> Result<Batch, Fault> {
        self.on(id, |i| i.fixture(bars, feeds))
    }

    /// The inputs never read and plots never written since `setup`.
    pub(crate) fn unused(&self, id: InstanceId) -> Result<wasm::Unused, Fault> {
        self.on(id, wasm::Instance::unused)
    }

    fn registry(&self) -> MutexGuard<'_, Registry> {
        self.registry.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn compiled(&self, source: &str, shared: bool) -> Result<Compiled, Vec<Diagnostic>> {
        let cached = |r: &Registry| {
            let def = *r.by_source.get(source)?;
            let manifest = r.defs.get(&def)?.manifest.clone();
            Some(Compiled { def, manifest })
        };
        if shared && let Some(c) = cached(&self.registry()) {
            return Ok(c);
        }
        // The bundle id does not cover the floor, so a module held or cached passed an older one.
        if !shared {
            let found = crate::floor::refused(source);
            if !found.is_empty() {
                return Err(found);
            }
        }
        // Before the cache: a warm cache on one machine must not hide the seam another pays.
        taji_types::stage::heavy("a script compile");
        let held = (!shared).then(|| self.registry().held(source)).flatten();
        // A write's scratch fills the cache only once its source is stored (`keep`).
        let (built, unstored) = match (held, self.cache()) {
            (Some(held), _) => held,
            (None, Some(cache)) if shared => (cache.def(source)?, None),
            (None, Some(cache)) => match cache.stored(source, false) {
                Some(def) => (def, None),
                None => {
                    let wasm = rustc::compile(source)?;
                    (wasm::Def::new(&wasm)?, Some(wasm))
                }
            },
            (None, None) => (wasm::Def::new(&rustc::compile(source)?)?, None),
        };
        let mut r = self.registry();
        // Another caller compiled it meanwhile: theirs is the one by source.
        if shared && let Some(c) = cached(&r) {
            return Ok(c);
        }
        let def = DefId(r.id());
        let manifest = built.manifest.clone();
        r.defs.insert(def, built);
        if shared {
            r.by_source.insert(source.into(), def);
        } else {
            let source = source.into();
            r.scratches.insert(def, Scratched { source, unstored });
        }
        Ok(Compiled { def, manifest })
    }

    fn cache(&self) -> Option<Cache<'_>> {
        self.cache
            .as_deref()
            .or_else(|| CACHE.get())
            .map(|disk| Cache {
                disk,
                id: rustc::bundle_id().ok(),
            })
    }

    fn def(&self, def: DefId) -> Result<wasm::Def, Fault> {
        self.registry()
            .defs
            .get(&def)
            .cloned()
            .ok_or_else(|| Fault::threw(format!("no definition {}", def.0)))
    }

    /// `f` on `id`'s instance, the registry unlocked while it runs.
    fn on<T>(
        &self,
        id: InstanceId,
        f: impl FnOnce(&mut wasm::Instance) -> Result<T, Fault>,
    ) -> Result<T, Fault> {
        let instance = self
            .registry()
            .instances
            .get(&id)
            .cloned()
            .ok_or_else(|| Fault::threw(format!("no instance {}", id.local)))?;
        let mut instance = instance.lock().unwrap_or_else(PoisonError::into_inner);
        f(&mut instance)
    }
}

/// A directory of compiled modules (M7i decision 17): `<sha256 of the bundle id and source>.wasm`, the
/// module rustc built, headed by its sha256, and `<`[`wasm::precompiled_key`]`>.cwasm`, wasmtime's
/// compile of it, native code, headed by the seal of its name and bytes. A file whose head does not
/// match, or one that does not load, is compiled again and replaced; a `.cwasm` with no seal, or a write
/// that fails, is a miss.
struct Cache<'a> {
    disk: &'a Disk,
    /// [`rustc::bundle_id`], `None` where it could not be read.
    id: Option<[u8; 32]>,
}

impl Cache<'_> {
    /// `source`'s definition: its module read from the cache, else compiled and written there.
    fn def(&self, source: &str) -> Result<wasm::Def, Vec<Diagnostic>> {
        // A module of another ABI, or one that no longer loads, is compiled again from its source.
        if let Some(def) = self.stored(source, true) {
            return Ok(def);
        }
        let wasm = rustc::compile(source)?;
        let def = self.module(&wasm, true)?;
        if let Some(path) = self.wasm(source) {
            self.put(&path, &wasm);
        }
        Ok(def)
    }

    /// `source`'s definition from its module in the cache, else the package's, `None` where there is none
    /// that loads; a `.cwasm` compiled again is written in the cache only where `fill`.
    fn stored(&self, source: &str, fill: bool) -> Option<wasm::Def> {
        let name = self.name(source)?;
        let packaged = || self.read(&self.disk.packaged.as_ref()?.join(&name));
        let wasm = self.read(&self.disk.dir.join(&name)).or_else(packaged)?;
        self.module(&wasm, fill).ok()
    }

    /// `wasm`'s definition, its module loaded from its `.cwasm`, else compiled, and written there where
    /// `fill`.
    fn module(&self, wasm: &[u8], fill: bool) -> Result<wasm::Def, Vec<Diagnostic>> {
        let path = self.cwasm(wasm);
        if let Some(module) = self.read(&path).and_then(|bytes| wasm::precompiled(&bytes)) {
            return wasm::Def::of(module);
        }
        let def = wasm::Def::new(wasm)?;
        if fill && let Some(bytes) = def.precompiled() {
            self.put(&path, &bytes);
        }
        Ok(def)
    }

    /// A stored scratch definition's two files.
    fn fill(&self, source: &str, wasm: &[u8], def: &wasm::Def) {
        if let (Some(path), Some(bytes)) = (self.wasm(source), def.precompiled()) {
            self.put(&self.cwasm(wasm), &bytes);
            self.put(&path, wasm);
        }
    }

    /// `path`'s bytes, `None` unless the file is headed by their [`head`](Self::head).
    fn read(&self, path: &Path) -> Option<Vec<u8>> {
        let file = std::fs::read(path).ok()?;
        let (head, bytes) = file.split_at_checked(32)?;
        (self.head(path, bytes)? == head).then(|| bytes.to_vec())
    }

    /// `bytes` as `path` headed by their [`head`](Self::head); nothing written without one.
    fn put(&self, path: &Path, bytes: &[u8]) {
        if let Some(head) = self.head(path, bytes) {
            write(path, &[&head[..], bytes].concat());
        }
    }

    /// A `.cwasm`'s seal of its file name and `bytes`, since it loads as native code; any other file's
    /// sha256 of `bytes`, which catches damage: a module swapped in still runs only in the wasm sandbox.
    fn head(&self, path: &Path, bytes: &[u8]) -> Option<[u8; 32]> {
        if path.extension().is_some_and(|e| e == "cwasm") {
            let name = path.file_name()?.as_encoded_bytes();
            (self.disk.seal)(&[name, bytes].concat())
        } else {
            Some(Sha256::digest(bytes).into())
        }
    }

    /// `source`'s module's file; `None` without a bundle id, a miss that is not written.
    fn wasm(&self, source: &str) -> Option<PathBuf> {
        Some(self.disk.dir.join(self.name(source)?))
    }

    /// `source`'s module's file name, the cache's and the package's.
    fn name(&self, source: &str) -> Option<String> {
        let mut sha = Sha256::new();
        sha.update(self.id?);
        sha.update(source.as_bytes());
        Some(format!("{}.wasm", hex(&sha.finalize())))
    }

    fn cwasm(&self, wasm: &[u8]) -> PathBuf {
        self.disk
            .dir
            .join(format!("{}.cwasm", hex(&wasm::precompiled_key(wasm))))
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// `bytes` as `path`, through `<name>.<pid>-<random>.tmp` written, synced and renamed, so a reader sees a
/// whole file or none; a write that fails leaves nothing.
fn write(path: &Path, bytes: &[u8]) {
    let random = std::hash::RandomState::new().build_hasher().finish();
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(format!(".{}-{random:016x}.tmp", std::process::id()));
    let tmp = path.with_file_name(name);
    let written = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&tmp)
        .and_then(|mut file| {
            file.write_all(bytes)?;
            file.sync_all()
        })
        .and_then(|()| std::fs::rename(&tmp, path));
    if written.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
}

/// The manifest's feed column count.
pub(crate) fn width(manifest: &Manifest) -> usize {
    manifest.feeds().iter().map(Feed::width).sum()
}

#[cfg(test)]
mod heavy_tests {
    use super::*;
    use crate::check::{fixture, same};
    use serde_json::Value;
    use taji_indicators::stream::{Rsi, Sma};
    use taji_indicators::ta::CrossOver;

    const RSI: &str = include_str!("../examples/rsi.rs");
    const CROSS: &str = include_str!("../examples/rsi_ma_cross.rs");
    const DIALOG: &str = include_str!("../examples/dialog_inputs.rs");
    const ANCHORED_VWAP: &str = include_str!("../examples/anchored_vwap.rs");

    fn assert_bitwise(got: &[f64], want: &[f64], what: &str) {
        assert_eq!(got.len(), want.len(), "{what}: length");
        for (i, (&g, &w)) in got.iter().zip(want).enumerate() {
            assert!(same(g, w), "{what} row {i}: got {g}, want {w}");
        }
    }
    fn rust_cross(bars: &[Bar]) -> Vec<Vec<f64>> {
        let (mut rsi, mut ma, mut up) = (Rsi::new(14), Sma::new(9), CrossOver::new());
        let mut cols = vec![Vec::new(), Vec::new(), Vec::new()];
        for b in bars {
            let r = rsi.next(b.close);
            let m = ma.next(r);
            cols[0].push(r);
            cols[1].push(m);
            cols[2].push(if up.next(r, m) { r } else { f64::NAN });
        }
        cols
    }

    fn full(source: &str, bars: &[Bar]) -> Vec<Vec<f64>> {
        let lane = Lane::shared();
        let def = lane.compile(source).unwrap().def;
        let id = lane.instance(def, &Value::Null).unwrap();
        let cols = lane.history(id, bars, &[], false).unwrap().values;
        lane.drop_instance(id);
        cols
    }

    /// History to n−10, then three ticks and a close for each of the last ten
    /// bars. Each tick equals a fresh history ending in it as the forming tail.
    fn replay(source: &str, bars: &[Bar], want: &[Vec<f64>]) {
        let lane = Lane::shared();
        let def = lane.compile(source).unwrap().def;
        let id = lane.instance(def, &Value::Null).unwrap();
        let fresh = lane.instance(def, &Value::Null).unwrap();
        let n = bars.len();
        let head = lane
            .history(id, &bars[..n - 10], &[], false)
            .unwrap()
            .values;
        for (k, col) in head.iter().enumerate() {
            assert_bitwise(col, &want[k][..n - 10], "history");
        }
        for (i, bar) in bars.iter().enumerate().skip(n - 10) {
            for f in [0.25, 1.5, -0.5] {
                let close = bar.open + (bar.close - bar.open) * f;
                let tick = Bar {
                    close,
                    high: bar.high.max(close),
                    low: bar.low.min(close),
                    ..*bar
                };
                let got = lane.step(id, &tick, &[], false).unwrap().values;
                let mut prefix = bars[..i].to_vec();
                prefix.push(tick);
                let cols = lane.history(fresh, &prefix, &[], true).unwrap().values;
                for (k, &x) in got.iter().enumerate() {
                    let w = cols[k][i];
                    assert!(same(x, w), "tick {i} col {k}: got {x}, want {w}");
                }
            }
            let row = lane.step(id, bar, &[], true).unwrap().values;
            for (k, &x) in row.iter().enumerate() {
                assert!(
                    same(x, want[k][i]),
                    "close {i} col {k}: got {x}, want {}",
                    want[k][i]
                );
            }
        }
        lane.drop_instance(id);
        lane.drop_instance(fresh);
    }

    #[test]
    fn ticks_then_close_equal_the_close() {
        let bars = fixture();
        replay(RSI, bars, &full(RSI, bars));
    }

    #[test]
    fn rsi_ma_cross_is_rsi_sma_crossover() {
        let bars = fixture();
        let want = rust_cross(bars);
        let got = full(CROSS, bars);
        for (k, col) in got.iter().enumerate() {
            assert_bitwise(col, &want[k], "rsi_ma_cross");
        }
        assert!(want[2].iter().any(|x| !x.is_nan()), "no cross in the bars");
        replay(CROSS, bars, &want);
    }

    fn refused(src: &str) -> Diagnostic {
        let mut d = Lane::shared().compile(src).unwrap_err();
        assert_eq!(d.len(), 1, "{d:?}");
        d.remove(0)
    }

    /// The landing film's card script, which `ui/mock/app/site/zones.ts` shows, compiles as a custom does.
    #[test]
    fn the_films_card_script_compiles() {
        let source = include_str!("../../../../ui/mock/app/site/zones.rs");
        let compiled = Lane::start().compile(source).expect("zones.rs compiles");
        assert_eq!(compiled.manifest.name, "Call wall · session zones");
    }

    #[test]
    fn a_released_or_dropped_definition_is_compiled_afresh_and_its_instances_run_on() {
        let lane = Lane::start();
        let bars = fixture();
        let def = lane.compile(RSI).unwrap().def;
        let id = lane.instance(def, &Value::Null).unwrap();
        let batch = lane.history(id, &bars[..100], &[], false).unwrap();
        assert!(batch.values[0].iter().any(|x| !x.is_nan()));
        assert!(!lane.step(id, &bars[100], &[], true).unwrap().values[0].is_nan());
        lane.drop_instance(id);
        assert_eq!(lane.compile(RSI).unwrap().def, def);

        let scratch = lane.scratch(RSI).unwrap().def;
        assert_ne!(scratch, def, "a scratch compile has an id of its own");
        let id = lane.instance(scratch, &Value::Null).unwrap();
        lane.drop_def(scratch);
        assert!(lane.instance(scratch, &Value::Null).is_err());
        assert!(
            lane.history(id, bars, &[], false).is_ok(),
            "its instance runs on"
        );
        lane.drop_instance(id);
        assert!(lane.history(id, bars, &[], false).is_err());
        lane.release(RSI);
        assert!(lane.instance(def, &Value::Null).is_err());
        assert_ne!(lane.compile(RSI).unwrap().def, def);
    }

    #[test]
    fn a_kept_scratch_definition_is_the_one_a_compile_answers() {
        let lane = Lane::start();
        let kept = lane.scratch(RSI).unwrap().def;
        assert!(!lane.holds(RSI));
        lane.keep(kept, RSI);
        assert!(lane.holds(RSI));
        assert_eq!(lane.compile(RSI).unwrap().def, kept);
        let second = lane.scratch(RSI).unwrap().def;
        lane.keep(second, RSI);
        assert!(
            lane.instance(second, &Value::Null).is_err(),
            "a second is dropped"
        );
        assert_eq!(lane.compile(RSI).unwrap().def, kept);
    }

    /// Past the process's instance count an instance faults `memory`, whatever its definition; a dropped
    /// one gives its place back.
    #[test]
    fn past_the_instance_count_an_instance_faults_until_one_drops() {
        let lane = Lane {
            seats: Box::leak(Box::new(Seats::new(3))),
            ..Lane::start()
        };
        let def = lane.compile(RSI).unwrap().def;
        let scratch = lane.scratch(RSI).unwrap().def;
        let three = [
            lane.instance(def, &Value::Null).unwrap(),
            lane.instance(scratch, &Value::Null).unwrap(),
            lane.instance(def, &Value::Null).unwrap(),
        ];
        for d in [def, scratch] {
            let f = lane.instance(d, &Value::Null).unwrap_err();
            assert_eq!(
                (f.kind, f.message.as_str()),
                (FaultKind::Memory, "too many indicator instances (3)")
            );
        }
        lane.drop_instance(three[1]);
        let fourth = lane.instance(def, &Value::Null).unwrap();
        let batch = lane.history(fourth, &fixture()[..20], &[], false).unwrap();
        assert_eq!(batch.values[0].len(), 20);
    }

    /// A length below 1 bound to `rsi_ma_cross` faults in setup at the author's line.
    #[test]
    fn rsi_ma_cross_refuses_a_length_below_one_at_its_line() {
        let lane = Lane::shared();
        let def = lane.compile(CROSS).unwrap().def;
        for (name, n) in [
            ("length", 0),
            ("length", -1),
            ("ma_length", 0),
            ("ma_length", -1),
        ] {
            let at = format!(".expect(\"input {name}: ");
            let line = CROSS.lines().position(|l| l.contains(&at)).unwrap() + 1;
            let fault = lane
                .instance(def, &serde_json::json!({ name: n }))
                .unwrap_err();
            assert_eq!(
                (fault.kind, fault.message.as_str(), fault.at, fault.line),
                (
                    FaultKind::Threw,
                    format!("input {name}: want 1 or more").as_str(),
                    None,
                    Some(line as u32)
                ),
                "{name} = {n}"
            );
        }
    }

    /// `dialog_inputs` plots its texts' UTF-16 length, as its golden holds: an emoji is two.
    #[test]
    fn dialog_inputs_plots_utf16_units() {
        let lane = Lane::shared();
        let def = lane.compile(DIALOG).unwrap().def;
        let id = lane
            .instance(def, &serde_json::json!({"label": "ab\u{1F600}"}))
            .unwrap();
        let n = lane
            .history(id, &fixture()[..1], &[], false)
            .unwrap()
            .values[0][0];
        lane.drop_instance(id);
        assert_eq!(n, 4.0 + 9.0 + 2.0 + 3.0);
    }

    /// A cache directory of its own, emptied first and removed after.
    struct Dir(std::path::PathBuf);

    impl Dir {
        fn new(name: &str) -> Dir {
            let dir =
                std::env::temp_dir().join(format!("taji-cache-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            Dir(dir)
        }

        /// Its file names, sorted.
        fn files(&self) -> Vec<String> {
            let mut names: Vec<String> = std::fs::read_dir(&self.0)
                .unwrap()
                .map(|e| e.unwrap().file_name().into_string().unwrap())
                .collect();
            names.sort();
            names
        }

        /// The one file ending `ext`.
        fn one(&self, ext: &str) -> std::path::PathBuf {
            let found: Vec<_> = self
                .files()
                .into_iter()
                .filter(|n| n.ends_with(ext))
                .collect();
            assert_eq!(found.len(), 1, "{found:?}");
            self.0.join(&found[0])
        }
    }

    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// A stand-in for the vault's MAC.
    fn seal() -> Seal {
        Box::new(|bytes| {
            Some(
                Sha256::new()
                    .chain_update(b"key")
                    .chain_update(bytes)
                    .finalize()
                    .into(),
            )
        })
    }

    /// A lane of its own over `dir`'s cache, sealed by `seal`.
    fn sealed(dir: &Dir, seal: Seal) -> Lane {
        let dir = dir.0.clone();
        Lane {
            cache: Some(Arc::new(Disk {
                dir,
                seal,
                packaged: None,
            })),
            ..Lane::start()
        }
    }

    /// A lane of its own over `dir`'s cache.
    fn over(dir: &Dir) -> Lane {
        sealed(dir, seal())
    }

    /// This thread's rustc runs and module compiles.
    fn compiles() -> (u64, u64) {
        (rustc::rustc_runs(), wasm::module_compiles())
    }

    /// `RSI` under a comment of its own, so no lane holds it yet.
    fn own(what: &str) -> String {
        format!("{RSI}// {what} {}\n", std::process::id())
    }

    /// `source`'s first column over the fixture's first 50 bars on `lane`.
    fn rsi_on(lane: &Lane, source: &str) -> Vec<f64> {
        let def = lane.compile(source).unwrap().def;
        let id = lane.instance(def, &Value::Null).unwrap();
        let cols = lane
            .history(id, &fixture()[..50], &[], false)
            .unwrap()
            .values;
        lane.drop_instance(id);
        cols[0].clone()
    }

    /// A lane of its own over `dir`'s cache and `packaged`'s modules.
    fn beside(dir: &Dir, packaged: &Dir) -> Lane {
        Lane {
            cache: Some(Arc::new(Disk {
                dir: dir.0.clone(),
                seal: seal(),
                packaged: Some(packaged.0.clone()),
            })),
            ..Lane::start()
        }
    }

    /// `stage.sh` lays the `.wasm` a boot wrote to its cache: the name a lookup of the same source reads.
    #[test]
    fn a_packaged_module_is_named_as_the_cache_looks_it_up() {
        let laid = Dir::new("laid");
        let source = own("laid");
        over(&laid).compile(&source).unwrap();
        let wasm = laid.one(".wasm");
        let looked = Dir::new("looked");
        let lane = beside(&looked, &laid);
        let name = lane.cache().unwrap().name(&source).unwrap();
        assert_eq!(wasm.file_name().unwrap().to_str(), Some(name.as_str()));
    }

    /// What `lay` writes from a bundle, a cross stage's way, is what a kernel beside that bundle reads in its package
    /// without running rustc.
    #[test]
    fn a_laid_module_is_read_from_the_package_without_rustc() {
        let laid = Dir::new("lay");
        let source = own("lay");
        let rustc = format!("taji-rustc/bin/rustc{}", std::env::consts::EXE_SUFFIX);
        let bundle = taji_bun::beside(&rustc).unwrap();
        crate::lay(bundle.ancestors().nth(2).unwrap(), &source, &laid.0).unwrap();
        laid.one(".wasm");
        let own = Dir::new("lay-own");
        let before = compiles();
        beside(&own, &laid).compile(&source).unwrap();
        assert_eq!(compiles().0, before.0, "rustc ran");
    }

    /// An empty cache beside a package holding the module runs no rustc and writes nothing in the package.
    #[test]
    fn an_empty_cache_beside_a_packaged_module_compiles_nothing() {
        let package = Dir::new("package");
        let source = own("package");
        let first = rsi_on(&over(&package), &source);
        std::fs::remove_file(package.one(".cwasm")).unwrap();
        let laid = package.files();
        let own = Dir::new("own");
        let before = compiles();
        let second = rsi_on(&beside(&own, &package), &source);
        assert_eq!(compiles().0, before.0, "rustc ran");
        assert_bitwise(&second, &first, "the packaged module");
        assert_eq!(package.files(), laid, "the package written");
        assert!(
            own.files().iter().all(|f| !f.ends_with(".wasm")),
            "{:?}",
            own.files()
        );
    }

    #[test]
    fn a_second_lane_over_the_same_cache_compiles_nothing() {
        let dir = Dir::new("second");
        let source = own("second");
        let before = compiles();
        let first = rsi_on(&over(&dir), &source);
        assert_eq!(compiles(), (before.0 + 2, before.1 + 1));
        assert_eq!(dir.files().len(), 2, "{:?}", dir.files());
        dir.one(".wasm");
        dir.one(".cwasm");
        let before = compiles();
        let second = rsi_on(&over(&dir), &source);
        assert_eq!(compiles(), before, "rustc and wasmtime each ran");
        assert_bitwise(&second, &first, "the cached module");
    }

    #[test]
    fn a_started_lane_reads_what_the_shared_one_wrote() {
        let cache = shared_then_started();
        // The process's cache is set once and every later compile here builds beside it.
        assert!(cache.is_dir(), "the cache outlives the test that set it");
        assert_ne!(
            builds().map(|dir| dir.canonicalize().unwrap()),
            Some(std::env::temp_dir().canonicalize().unwrap()),
            "its compiles build, and its sweep looks, in a directory of their own"
        );
    }

    /// The shared lane's module read by a started one, the process's cache returned: in a directory of
    /// its own, never removed, so no compile's build directory beside it is deleted mid-compile and its
    /// sweep reaches no other process's in the temp dir.
    fn shared_then_started() -> std::path::PathBuf {
        let kept = std::env::temp_dir().join(format!("taji-cache-shared-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&kept);
        let cache = kept.join("cache");
        crate::set_cache(cache.clone(), None, seal());
        let source = own("shared");
        let first = rsi_on(Lane::shared(), &source);
        let before = compiles();
        let second = rsi_on(&Lane::start(), &source);
        assert_eq!(compiles(), before);
        assert_bitwise(&second, &first, "the cached module");
        cache
    }

    #[test]
    fn a_cached_module_of_another_abi_is_compiled_again_and_replaced() {
        let dir = Dir::new("abi");
        let source = own("abi");
        let first = rsi_on(&over(&dir), &source);
        let wasm = dir.one(".wasm");
        let built = std::fs::read(&wasm).unwrap();
        let lane = over(&dir);
        lane.cache()
            .unwrap()
            .put(&wasm, &wasm::heavy_tests::liar("__abi", 2));
        let before = compiles();
        let second = rsi_on(&over(&dir), &source);
        assert_eq!(compiles().0, before.0 + 2, "rustc ran again");
        assert_eq!(std::fs::read(&wasm).unwrap(), built);
        assert_bitwise(&second, &first, "the module compiled again");
    }

    /// Each ELF section header's name and byte range in `elf`, a 64-bit little-endian object.
    fn sections(elf: &[u8]) -> Vec<(String, std::ops::Range<usize>)> {
        let word = |at: usize, n: usize| {
            let mut v = 0u64;
            for (i, b) in elf[at..at + n].iter().enumerate() {
                v |= u64::from(*b) << (8 * i);
            }
            v as usize
        };
        let (table, size, count, names) =
            (word(0x28, 8), word(0x3a, 2), word(0x3c, 2), word(0x3e, 2));
        let header = |k: usize| table + k * size;
        let strings = word(header(names) + 0x18, 8);
        (0..count)
            .map(|k| {
                let at = strings + word(header(k), 4);
                let end = at + elf[at..].iter().position(|&b| b == 0).unwrap();
                let name = String::from_utf8(elf[at..end].to_vec()).unwrap();
                let offset = word(header(k) + 0x18, 8);
                (name, offset..offset + word(header(k) + 0x20, 8))
            })
            .collect()
    }

    #[test]
    fn a_truncated_or_flipped_precompiled_module_is_compiled_again_and_replaced_never_loaded() {
        let dir = Dir::new("damaged");
        let source = own("damaged");
        let first = rsi_on(&over(&dir), &source);
        let cwasm = dir.one(".cwasm");
        let whole = std::fs::read(&cwasm).unwrap();
        // The file is its seal, then the module wasmtime wrote, an ELF object.
        let text = sections(&whole[32..])
            .into_iter()
            .find(|(name, _)| name == ".text")
            .expect("a .text section")
            .1;
        assert!(text.len() > 64, "{text:?}");
        let mut flipped = whole.clone();
        flipped[32 + text.start + text.len() / 2] ^= 0x40;
        for (what, damaged) in [
            ("truncated", whole[..whole.len() / 2].to_vec()),
            ("flipped", flipped),
        ] {
            std::fs::write(&cwasm, &damaged).unwrap();
            let before = compiles();
            let again = rsi_on(&over(&dir), &source);
            assert_eq!(
                compiles(),
                (before.0, before.1 + 1),
                "{what}: compiled again, rustc not run"
            );
            assert_eq!(
                std::fs::read(&cwasm).unwrap().len(),
                whole.len(),
                "{what}: replaced"
            );
            assert_bitwise(&again, &first, what);
            let before = compiles();
            rsi_on(&over(&dir), &source);
            assert_eq!(compiles(), before, "{what}: the replacement loads");
        }
    }

    #[test]
    fn two_threads_filling_one_key_at_once_both_load() {
        let dir = Dir::new("race");
        let source = own("race");
        let barrier = std::sync::Barrier::new(2);
        let both: Vec<Vec<f64>> = std::thread::scope(|s| {
            let threads: Vec<_> = (0..2)
                .map(|_| {
                    s.spawn(|| {
                        barrier.wait();
                        rsi_on(&over(&dir), &source)
                    })
                })
                .collect();
            threads.into_iter().map(|t| t.join().unwrap()).collect()
        });
        assert_bitwise(&both[0], &both[1], "the two fills");
        assert_eq!(dir.files().len(), 2, "{:?}", dir.files());
        let before = compiles();
        rsi_on(&over(&dir), &source);
        assert_eq!(compiles(), before);
    }

    /// A reader of a key being rewritten sees one whole file or the other, never a part, and no `.tmp` stays.
    #[test]
    fn a_key_read_while_it_is_rewritten_is_whole() {
        let dir = Dir::new("rewritten");
        let path = dir.0.join("key.cwasm");
        let files = [vec![1u8; 1 << 18], vec![2u8; 3 << 17]];
        write(&path, &files[0]);
        let done = std::sync::atomic::AtomicBool::new(false);
        let reads = std::thread::scope(|s| {
            let reader = s.spawn(|| {
                let mut reads = 0;
                while !done.load(std::sync::atomic::Ordering::Relaxed) {
                    let read = std::fs::read(&path).unwrap();
                    assert!(files.contains(&read), "a part: {} bytes", read.len());
                    reads += 1;
                }
                reads
            });
            for k in 0..200 {
                write(&path, &files[k % 2]);
            }
            done.store(true, std::sync::atomic::Ordering::Relaxed);
            reader.join().unwrap()
        });
        assert!(reads > 0);
        assert_eq!(dir.files(), ["key.cwasm"]);
    }

    /// Without a bundle id a module cannot be named by its source: it compiles as a miss, and none is kept
    /// by source.
    #[test]
    fn a_cache_without_a_bundle_id_compiles_as_a_miss() {
        let dir = Dir::new("unnamed");
        let source = own("unnamed");
        let disk = Disk {
            dir: dir.0.clone(),
            seal: seal(),
            packaged: None,
        };
        let cache = Cache {
            disk: &disk,
            id: None,
        };
        let before = compiles();
        cache.def(&source).expect("compiled");
        assert_eq!(compiles().0, before.0 + 2, "rustc ran");
        assert!(
            dir.files().iter().all(|f| !f.ends_with(".wasm")),
            "{:?}",
            dir.files()
        );
    }

    /// A refused write leaves the cache as it was; a stored one fills it, so the next lane compiles nothing.
    #[test]
    fn a_write_the_check_refuses_leaves_the_cache_dir_unchanged() {
        use crate::wasm::heavy_tests::script;
        let dir = Dir::new("write");
        let lane = over(&dir);
        let refused = script("v: Plot,", "S { v: d.plot(\"v\", Kind::Line) }", "loop {}");
        let def = lane.scratch(&refused).unwrap().def;
        assert!(lane.check(def, &Value::Null, &Value::Null).fault.is_some());
        lane.drop_def(def);
        let unbuilt = script("v: Plot,", "loop {}", "out.set(self.v, 1.0);");
        assert!(lane.scratch(&unbuilt).is_err());
        assert_eq!(dir.files(), Vec::<String>::new());
        // Passed and stored: kept, and only then written.
        let source = own("write");
        let def = lane.scratch(&source).unwrap().def;
        assert!(lane.check(def, &Value::Null, &Value::Null).fault.is_none());
        assert_eq!(dir.files(), Vec::<String>::new());
        lane.keep(def, &source);
        assert_eq!(dir.files().len(), 2, "{:?}", dir.files());
        let before = compiles();
        rsi_on(&over(&dir), &source);
        assert_eq!(compiles(), before);
    }

    /// A scratch compile of a source a live scratch holds takes its module under an id of its own, and
    /// carries its rustc build, so whichever is kept fills the cache.
    #[test]
    fn a_second_scratch_compile_of_a_source_runs_rustc_for_nothing() {
        let dir = Dir::new("twice");
        let lane = over(&dir);
        let source = own("twice");
        let first = lane.scratch(&source).unwrap();
        let before = compiles();
        let second = lane.scratch(&source).unwrap();
        assert_eq!(compiles(), before, "rustc or wasmtime ran again");
        assert_ne!(second.def, first.def);
        assert_eq!(second.manifest, first.manifest);
        lane.drop_def(first.def);
        let id = lane.instance(second.def, &Value::Null).unwrap();
        lane.drop_instance(id);
        assert_eq!(dir.files(), Vec::<String>::new());
        lane.keep(second.def, &source);
        assert_eq!(dir.files().len(), 2, "{:?}", dir.files());
    }

    /// A scratch compile of a source kept on this lane, or kept by another into the cache, runs rustc for
    /// nothing; a `.cwasm` gone is compiled again by wasmtime alone, and not written back.
    #[test]
    fn a_scratch_compile_of_a_source_already_kept_runs_rustc_for_nothing() {
        let dir = Dir::new("kept");
        let lane = over(&dir);
        let source = own("kept");
        let kept = lane.scratch(&source).unwrap().def;
        lane.keep(kept, &source);
        let files = dir.files();
        let before = compiles();
        let again = lane.scratch(&source).unwrap().def;
        assert_eq!(compiles(), before, "held by source");
        assert_ne!(again, kept);
        lane.drop_def(again);
        assert_eq!(
            lane.compile(&source).unwrap().def,
            kept,
            "its compile runs on"
        );

        let other = over(&dir);
        let scratch = other.scratch(&source).unwrap().def;
        assert_eq!(compiles(), before, "read from the cache");
        assert!(!other.holds(&source));
        other.drop_def(scratch);

        std::fs::remove_file(dir.one(".cwasm")).unwrap();
        let read = over(&dir).scratch(&source).unwrap();
        assert_eq!(compiles(), (before.0, before.1 + 1), "wasmtime alone");
        assert_eq!(read.manifest, lane.compile(&source).unwrap().manifest);
        assert_eq!(dir.files().len(), files.len() - 1, "{:?}", dir.files());
    }

    /// Neither a miss nor a module read without its `.cwasm` writes the cache: a scratch fills it only once
    /// kept.
    #[test]
    fn a_scratch_never_fills_the_disk_cache() {
        let dir = Dir::new("never");
        let source = own("never");
        let lane = over(&dir);
        let missed = lane.scratch(&source).unwrap().def;
        assert_eq!(dir.files(), Vec::<String>::new());
        lane.drop_def(missed);
        over(&dir).compile(&source).unwrap();
        let wasm = dir.one(".wasm");
        std::fs::remove_file(dir.one(".cwasm")).unwrap();
        over(&dir).scratch(&source).unwrap();
        assert_eq!(dir.files(), [wasm.file_name().unwrap().to_str().unwrap()]);
    }

    /// A source the floor refuses is refused by a scratch compile though the disk cache has its module
    /// (one stored before the floor named it) or the lane holds it, and no rustc or wasmtime runs.
    #[test]
    fn a_scratch_compile_of_a_source_the_floor_refuses_is_refused_though_its_module_is_held() {
        let dir = Dir::new("floor");
        let source = own("floor");
        let lane = over(&dir);
        let kept = lane.scratch(&source).unwrap().def;
        lane.keep(kept, &source);
        let refused = format!("{source}pub fn f() {{ let path = 1; let _ = path; }}\n");
        let floor = crate::floor::refused(&refused);
        assert_eq!(floor.len(), 2, "{floor:?}");
        let cache = lane.cache().unwrap();
        let wasm = cache.read(&cache.wasm(&source).unwrap()).unwrap();
        cache.put(&cache.wasm(&refused).unwrap(), &wasm);
        let before = compiles();
        assert_eq!(
            over(&dir).scratch(&refused).unwrap_err(),
            floor,
            "read from the cache"
        );
        let holding = over(&dir);
        holding.compile(&refused).unwrap();
        assert_eq!(compiles(), before);
        assert_eq!(
            holding.scratch(&refused).unwrap_err(),
            floor,
            "held by source"
        );
        assert_eq!(compiles(), before);
    }

    /// A `.cwasm` another program wrote, headed by the sha256 of its rest, is never loaded: native code
    /// another program planted would run in the kernel.
    #[test]
    fn a_planted_precompiled_module_is_never_loaded() {
        let dir = Dir::new("planted-cwasm");
        let source = own("planted-cwasm");
        let first = rsi_on(&over(&dir), &source);
        let cwasm = dir.one(".cwasm");
        let module = std::fs::read(&cwasm).unwrap()[32..].to_vec();
        let mut planted = Sha256::digest(&module).to_vec();
        planted.extend_from_slice(&module);
        std::fs::write(&cwasm, &planted).unwrap();
        let before = compiles();
        let again = rsi_on(&over(&dir), &source);
        assert_eq!(
            compiles(),
            (before.0, before.1 + 1),
            "the planted file loaded"
        );
        assert_bitwise(&again, &first, "compiled again");
    }

    /// With the vault locked a second lane over the cache runs rustc for nothing, pays wasmtime's
    /// compile, and neither reads nor writes a `.cwasm`.
    #[test]
    fn a_cache_with_no_seal_skips_rustc_and_leaves_the_cwasm_alone() {
        let dir = Dir::new("unsealed");
        let source = own("unsealed");
        let locked = || sealed(&dir, Box::new(|_| None));
        let first = rsi_on(&locked(), &source);
        let wasm = dir.one(".wasm");
        assert_eq!(dir.files().len(), 1, "{:?}", dir.files());
        rsi_on(&over(&dir), &source);
        let cwasm = dir.one(".cwasm");
        // One an open vault sealed is not loaded while it is locked, nor replaced.
        let made = std::fs::read(&cwasm).unwrap();
        let before = compiles();
        let again = rsi_on(&locked(), &source);
        assert_eq!(
            compiles(),
            (before.0, before.1 + 1),
            "rustc ran, or the .cwasm loaded"
        );
        assert_bitwise(&again, &first, "compiled from the cached module");
        assert_eq!(std::fs::read(&cwasm).unwrap(), made, "the .cwasm written");
        assert!(wasm.is_file());
    }

    /// Every dialog option and string kind reaches the manifest; a bad one is refused naming the input, at write and at bind.
    #[test]
    fn dialog_inputs_reach_the_manifest_and_refuse() {
        let m = Lane::shared().compile(DIALOG).unwrap().manifest;
        let json = serde_json::to_value(&m).unwrap();
        assert_eq!(
            json["inputs"][1][1],
            serde_json::json!({"kind": "text", "default": "ab", "title": "Label", "group": "Look", "inline": "row", "active": "show"})
        );
        assert_eq!(json["inputs"][0][1]["tooltip"], "Draws the plot.");
        assert_eq!(
            json["inputs"][6][1]["options"],
            serde_json::json!(["fast", "slow"])
        );
        let lane = Lane::shared();
        let def = lane.compile(DIALOG).unwrap().def;
        let id = lane
            .instance(def, &serde_json::json!({"label": "abc", "hue": "#00ff00"}))
            .unwrap();
        lane.drop_instance(id);
        for (bad, why) in [
            (
                serde_json::json!({"hue": "red"}),
                "input hue: red: want #rrggbb or #rrggbbaa",
            ),
            (
                serde_json::json!({"hours": "9:30"}),
                "input hours: 9:30: want HHMM-HHMM",
            ),
            (
                serde_json::json!({"frame": "7"}),
                "input frame: 7 is not an interval word",
            ),
            (
                serde_json::json!({"ticker": ""}),
                "input ticker: empty symbol",
            ),
        ] {
            let fault = lane.instance(def, &bad).unwrap_err();
            assert!(fault.message.contains(why), "{bad}: {}", fault.message);
        }
        for (from, to, why) in [
            (
                ".active(\"show\")",
                ".active(\"nope\")",
                "input label: active nope is not a bool input",
            ),
            (
                ".active(\"show\")",
                ".active(\"hue\")",
                "input label: active hue is not a bool input",
            ),
            (
                "d.session(\"hours\", \"0930-1600\")",
                "d.session(\"hours\", \"0930\")",
                "input hours: 0930: want HHMM-HHMM",
            ),
            (
                "d.interval(\"frame\", \"1h\")",
                "d.interval(\"frame\", \"60s\")",
                "input frame: 60s is not an interval word",
            ),
        ] {
            assert!(DIALOG.contains(from), "{from}");
            let d = refused(&DIALOG.replace(from, to));
            assert!(d.message.contains(why), "{to}: {d:?}");
        }
    }

    /// `d.time`, `d.price` and `confirm` and anchor `time`
    /// reach the manifest; a bind leaving a confirm input unset is refused naming it, a bad one is refused at write.
    #[test]
    fn time_price_and_confirm_reach_the_manifest_and_refuse() {
        let lane = Lane::shared();
        let compiled = lane.compile(ANCHORED_VWAP).unwrap();
        let json = serde_json::to_value(&compiled.manifest).unwrap();
        assert_eq!(
            json["inputs"],
            serde_json::json!([
                ["start", {"kind": "time", "title": "Anchor", "confirm": true}],
                ["anchor", {"kind": "anchor", "default": "time", "at": "start"}]
            ])
        );
        let src = crate::wasm::heavy_tests::script(
            "v: Plot,\n    sum: f64,",
            "let p = d.price(\"p\", Some(101.5));
        d.confirm().inline(\"pt\");
        let t = d.time(\"t\", Some(1_700_000_000));
        d.inline(\"pt\");
        S { v: d.plot(\"v\", Kind::Line), sum: p.unwrap_or(NA) + t.map_or(NA, |t| t as f64) }",
            "out.set(self.v, self.sum);",
        );
        let json = serde_json::to_value(lane.compile(&src).unwrap().manifest).unwrap();
        assert_eq!(
            json["inputs"][0][1],
            serde_json::json!({"kind": "price", "default": 101.5, "inline": "pt", "confirm": true})
        );
        assert_eq!(
            json["inputs"][1][1],
            serde_json::json!({"kind": "time", "default": 1_700_000_000_000_i64, "inline": "pt"})
        );
        assert_eq!(
            compiled.manifest.bindable(&Value::Null).unwrap_err(),
            "set start: no default; the window picks confirm inputs on the chart"
        );
        for (from, to, why) in [
            (".confirm();", ";", "input start: no default takes confirm"),
            (
                "d.at(\"start\");",
                "d.at(\"anchor\");",
                "input anchor: at anchor is not a time input",
            ),
            (
                "d.at(\"start\");",
                "",
                "input anchor: default time takes at",
            ),
        ] {
            assert!(ANCHORED_VWAP.contains(from), "{from}");
            let d = refused(&ANCHORED_VWAP.replace(from, to));
            assert!(d.message.contains(why), "{to}: {d:?}");
        }
    }
}
