//! The wasm lane (M7i decisions 9 to 14): a module `rustc` built from an author's `indicator.rs` and the
//! SDK's `shim.rs`, run under wasmtime with fuel and every memory capped at [`CAP`]. It imports nothing. A
//! history runs inside it in chunks of [`CHUNK`] bars and a live event is one `__step`; commit and restore
//! are the module's own. Every guest call is metered: [`STEP_FUEL`] for a step, a setup or a read, a
//! history that plus [`BAR_FUEL`] a bar. Nothing the guest hands back is trusted: each pointer and length is
//! checked against its memory before a read (constraint P7), and every NaN it answers reads back as
//! [`f64::NAN`].

use std::cell::Cell;
use std::hash::{Hash, Hasher};
use std::sync::LazyLock;
use std::sync::atomic::{AtomicUsize, Ordering};

use serde::de::DeserializeOwned;
use serde_json::Value;
use sha2::{Digest, Sha256};
use taji_indicators::manifest::{Feed, InputKind, Manifest, event_fields};
use taji_indicators::stream::Bar;
use wasmtime::{Config, Engine, Memory, Module, ResourceLimiter, Store, Trap, TypedFunc};

use crate::lane::{Batch, Fault, FaultKind, NO_DRAWINGS, Stepped};
use crate::rustc::{Diagnostic, refused};

/// The fuel of `setup`, one step, or one read of the manifest, drawings or logs.
pub const STEP_FUEL: u64 = 134_000_000;
/// A history's fuel per bar, on top of [`STEP_FUEL`].
pub const BAR_FUEL: u64 = 25_000;
/// Each instance's memory.
const CAP: usize = 4 << 20;
/// rustc's function table never grows; this bounds a hand-built module's.
const TABLE_CAP: usize = 1 << 16;
pub(crate) const JSON_CAP: usize = 1 << 20;
const SCRATCH: usize = 64 << 10;
/// The most bars one `__history` call runs (decision 12). Guest pages never shrink, so a chunk's bar and result
/// buffers stay resident: after a 20,480-bar history `perf` measured 60 to 78 KB an instance at 256 against 128 to
/// 142 KB at 1,024, the history no slower.
pub(crate) const CHUNK: usize = 256;
/// The most pool values one history call carries past its first bar's: 1 MiB of the module's 4.
const POOL: usize = 1 << 17;
/// `__abi`'s answer for a module of this shim.
const ABI: u32 = 1;
/// `__history`'s `tail`: the history ends closed; ends with a forming bar; goes on past this chunk.
const ENDS_CLOSED: i32 = 0;
const ENDS_FORMING: i32 = 1;
const GOES_ON: i32 = 2;
/// The file rustc names the author's source.
const AUTHOR: &str = "indicator.rs";
const MEMORY: &str = "memory past 4 MiB";
/// The ceiling on live instances (decision 11).
const MOST: usize = 50_000;
/// A module's shape caps, checked before wasmtime compiles it: rustc's indicators stay far inside them, and the
/// module shapes behind Cranelift's escapes lie past them.
const MODULE_CAP: usize = 2 << 20;
const BODY_CAP: usize = 256 << 10;
const BR_TABLE_CAP: u32 = 4096;
const LOCALS_CAP: u64 = 50_000;

/// The one engine (decision 13): metered, and the cap's reservation, so each instance holds little address
/// space. The proposals rustc never emits for an indicator are off, so no module reaches their compiler paths.
fn engine() -> &'static Engine {
    static ENGINE: LazyLock<Engine> = LazyLock::new(|| {
        let mut config = Config::new();
        config
            .consume_fuel(true)
            .wasm_relaxed_simd(false)
            .wasm_memory64(false)
            // The limiter sees one memory at a time, so a module of many would pass each check.
            .wasm_multi_memory(false)
            // `wasm_function_references` is built only with wasmtime's `gc` feature, which Taji leaves off.
            .wasm_features(wasmtime::WasmFeatures::FUNCTION_REFERENCES, false)
            .wasm_gc(false)
            .wasm_tail_call(false)
            .cranelift_nan_canonicalization(false)
            .memory_reservation(CAP as u64)
            .memory_guard_size(64 << 10)
            .memory_reservation_for_growth(1 << 20);
        Engine::new(&config).expect("the wasm engine")
    });
    &ENGINE
}

/// What the fuel of a call was, for its fault's message.
#[derive(Clone, Copy)]
enum Budget {
    Step,
    History(usize),
    /// The write check's history: its bars' fuel alone (M6 decision 9).
    Fixture(usize),
}

impl Budget {
    /// What a call starts on: a history's chunks each add their bars' fuel to it, and the fixture's every bar's
    /// is there from its first chunk, so a check means [`BAR_FUEL`] a bar over the whole fixture at any [`CHUNK`].
    fn fuel(self) -> u64 {
        match self {
            Budget::Step | Budget::History(_) => STEP_FUEL,
            Budget::Fixture(n) => n as u64 * BAR_FUEL,
        }
    }

    /// What a chunk of `k` bars adds before it runs.
    fn chunk(self, k: usize) -> u64 {
        match self {
            Budget::History(_) => k as u64 * BAR_FUEL,
            Budget::Step | Budget::Fixture(_) => 0,
        }
    }

    fn message(self) -> String {
        match self {
            Budget::Step => format!(
                "ran past its budget ({} fuel on one bar)",
                grouped(STEP_FUEL)
            ),
            Budget::History(n) | Budget::Fixture(n) => format!(
                "ran past its budget ({} fuel a bar over {} bars). Heavier per-bar work is a Python plugin with a layer",
                grouped(BAR_FUEL),
                grouped(n as u64)
            ),
        }
    }
}

fn grouped(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, d) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(d);
    }
    out
}

/// The count of live instances in the process, refused past its cap with `memory` (decision 11).
pub(crate) struct Seats {
    cap: usize,
    live: AtomicUsize,
}

/// One live instance's place in its [`Seats`], given back when it drops.
pub(crate) struct Seat(&'static Seats);

impl Seats {
    pub(crate) const fn new(cap: usize) -> Seats {
        Seats {
            cap,
            live: AtomicUsize::new(0),
        }
    }

    pub(crate) fn take(&'static self) -> Result<Seat, Fault> {
        self.live
            .try_update(Ordering::SeqCst, Ordering::SeqCst, |n| {
                (n < self.cap).then_some(n + 1)
            })
            .map(|_| Seat(self))
            .map_err(|_| Fault {
                kind: FaultKind::Memory,
                message: format!("too many indicator instances ({})", self.cap),
                at: None,
                line: None,
                column: None,
            })
    }
}

impl Drop for Seat {
    fn drop(&mut self) {
        self.0.live.fetch_sub(1, Ordering::SeqCst);
    }
}

/// Every [`Lane`](crate::Lane)'s: min(50,000, (`vm.max_map_count` − 16,384) / 4), an instance holding about
/// four maps and the rest of the process's keeping 16,384. `perf` measured an instance at 40 to 54 KB resident after
/// setup and 60 to 78 KB after a 20,480-bar history, 176 KB for one that calls `d.drawings()` (its bar-time ring), so
/// 50,000 instances are about 3 to 3.7 GB, 8.4 GB if every one draws.
pub(crate) static SEATS: LazyLock<Seats> = LazyLock::new(|| {
    #[cfg(target_os = "linux")]
    if let Some(maps) = std::fs::read_to_string("/proc/sys/vm/max_map_count")
        .ok()
        .and_then(|s| s.trim().parse::<usize>().ok())
    {
        return Seats::new(MOST.min(maps.saturating_sub(16_384) / 4));
    }
    Seats::new(MOST)
});

#[derive(Default)]
struct Data {
    /// The limiter refused a memory past [`CAP`] during the running call.
    memory_hit: bool,
    traced: Option<Traced>,
}

/// `__panic` and `__index`, and the memory `__panic`'s JSON is in: what a trap is read by.
#[derive(Clone)]
struct Traced {
    panic: TypedFunc<(), i64>,
    index: TypedFunc<(), u32>,
    memory: Memory,
}

impl ResourceLimiter for Data {
    /// An allocator may ask for more than it needs, then for what it needs: a granted growth clears a
    /// refused one's `memory_hit`.
    fn memory_growing(
        &mut self,
        _current: usize,
        desired: usize,
        _maximum: Option<usize>,
    ) -> wasmtime::Result<bool> {
        self.memory_hit = desired > CAP;
        Ok(!self.memory_hit)
    }

    fn table_growing(
        &mut self,
        _current: usize,
        desired: usize,
        _maximum: Option<usize>,
    ) -> wasmtime::Result<bool> {
        Ok(desired <= TABLE_CAP)
    }
}

/// What [`Instance::unused`] reads after the check's history: each plot never written; `inputs` is always
/// empty, since a Rust input is read when declared (decision 15).
#[derive(Clone, Debug, Default, PartialEq, serde::Deserialize)]
pub struct Unused {
    pub inputs: Vec<String>,
    pub plots: Vec<String>,
}

/// A compiled script: its module and its manifest at the defaults.
#[derive(Clone)]
pub struct Def {
    module: Module,
    pub manifest: Manifest,
}

thread_local! {
    // Per thread, as `rustc_runs` is.
    static COMPILES: Cell<u64> = const { Cell::new(0) };
}

/// How many modules this thread has compiled with wasmtime.
#[cfg(test)]
pub(crate) fn module_compiles() -> u64 {
    COMPILES.get()
}

#[cfg(test)]
thread_local! {
    static FUEL: Cell<u64> = const { Cell::new(0) };
}

/// The fuel this thread's guest calls have used, which `perf` prints beside its timings.
#[cfg(test)]
pub(crate) fn fuel_used() -> u64 {
    FUEL.get()
}

/// `wasm` compiled for the run engine.
pub(crate) fn compiled(wasm: &[u8]) -> Result<Module, Vec<Diagnostic>> {
    taji_types::stage::heavy("a wasm compile");
    COMPILES.set(COMPILES.get() + 1);
    shaped(wasm).map_err(|past| refused(format!("taji: the module: {past}")))?;
    Module::new(engine(), wasm).map_err(|e| refused(format!("taji: the module: {e:#}")))
}

/// `Err` naming the first of the shape caps `wasm` is past. A module wasmparser cannot read passes, for
/// wasmtime to refuse.
pub(crate) fn shaped(wasm: &[u8]) -> Result<(), String> {
    use wasmparser::{Operator, Parser, Payload};
    if wasm.len() > MODULE_CAP {
        return Err(format!("{} bytes, past {MODULE_CAP}", wasm.len()));
    }
    for payload in Parser::new(0).parse_all(wasm) {
        let Ok(Payload::CodeSectionEntry(body)) = payload else {
            continue;
        };
        let range = body.range();
        let size = range.end - range.start;
        if size > BODY_CAP as u64 {
            return Err(format!("a function body of {size} bytes, past {BODY_CAP}"));
        }
        let Ok(locals) = body.get_locals_reader() else {
            continue;
        };
        let mut count = 0_u64;
        for local in locals {
            let Ok((n, _)) = local else { break };
            count += u64::from(n);
        }
        if count > LOCALS_CAP {
            return Err(format!("a function of {count} locals, past {LOCALS_CAP}"));
        }
        let Ok(mut operators) = body.get_operators_reader() else {
            continue;
        };
        while !operators.eof() {
            match operators.read() {
                Ok(Operator::BrTable { targets }) if targets.len() > BR_TABLE_CAP => {
                    let n = targets.len();
                    return Err(format!("a br_table of {n} targets, past {BR_TABLE_CAP}"));
                }
                Ok(_) => {}
                Err(_) => break,
            }
        }
    }
    Ok(())
}

/// What `wasm`'s precompiled module is cached by (decision 17): the sha256 of it and the run engine's
/// compatibility hash, so another engine's never matches.
pub(crate) fn precompiled_key(wasm: &[u8]) -> [u8; 32] {
    struct Fed(Sha256);
    impl Hasher for Fed {
        fn finish(&self) -> u64 {
            0
        }
        fn write(&mut self, bytes: &[u8]) {
            self.0.update(bytes);
        }
    }
    let mut fed = Fed(Sha256::new());
    fed.0.update((wasm.len() as u64).to_le_bytes());
    fed.0.update(wasm);
    engine().precompile_compatibility_hash().hash(&mut fed);
    fed.0.finalize().into()
}

/// A module read back from what [`Def::precompiled`] answered, as the cache's seal vouches for it.
pub(crate) fn precompiled(bytes: &[u8]) -> Option<Module> {
    // SAFETY: the cache hands over only bytes headed by the seal of their file name and themselves, a
    // MAC no other program can make, so they are what `Module::serialize` answered in a Taji of this
    // key, and the name carries the run engine's compatibility hash (`precompiled_key`).
    unsafe { Module::deserialize(engine(), bytes) }.ok()
}

impl Def {
    /// Refuses a module that imports anything or answers another ABI, then reads its manifest at the
    /// defaults.
    pub fn new(wasm: &[u8]) -> Result<Def, Vec<Diagnostic>> {
        Def::of(compiled(wasm)?)
    }

    /// [`Def::new`] of a module compiled already.
    pub(crate) fn of(module: Module) -> Result<Def, Vec<Diagnostic>> {
        let imports: Vec<Diagnostic> = module
            .imports()
            .map(|i| Diagnostic {
                line: 0,
                column: 0,
                message: format!("{}.{}: an indicator imports nothing", i.module(), i.name()),
            })
            .collect();
        if !imports.is_empty() {
            return Err(imports);
        }
        let manifest = Guest::start(&module)
            .and_then(|mut g| {
                g.abi()?;
                g.manifest()
            })
            .map_err(|f| {
                vec![Diagnostic {
                    line: f.line.unwrap_or(0),
                    column: f.column.unwrap_or(0),
                    message: f.message,
                }]
            })?;
        Ok(Def { module, manifest })
    }

    /// The module as [`precompiled`] reads it: wasmtime's serialized bytes.
    pub(crate) fn precompiled(&self) -> Option<Vec<u8>> {
        self.module.serialize().ok()
    }

    /// The manifest with its `data` under `params`.
    pub fn manifest(&self, params: &Value) -> Result<Manifest, Fault> {
        if !self.manifest.computed {
            return Ok(self.manifest.clone());
        }
        let params = self.manifest.params(params).map_err(Fault::threw)?;
        let mut g = Guest::start(&self.module)?;
        g.tell(&binds(&self.manifest, &params)?)?;
        g.manifest()
    }
}

/// `__step(time, open, high, low, close, volume, date, phase, flags)`.
type Step = TypedFunc<(f64, f64, f64, f64, f64, f64, f64, i32, i32), i32>;

/// The shim's exports.
struct Exports {
    abi: TypedFunc<(), u32>,
    scratch: TypedFunc<(), u32>,
    bind_num: TypedFunc<(i32, f64), ()>,
    bind_str: TypedFunc<(i32, i32), ()>,
    manifest: TypedFunc<(), i64>,
    slot: TypedFunc<(i32, i32, i32), ()>,
    place: TypedFunc<(i32, i32, i32), ()>,
    column: TypedFunc<(i32, i32, i32, i32), ()>,
    sym_num: TypedFunc<(i32, f64), ()>,
    sym_str: TypedFunc<(i32, i32), ()>,
    setup: TypedFunc<(), ()>,
    row: TypedFunc<i32, u32>,
    pool: TypedFunc<i32, u32>,
    bars: TypedFunc<u32, u32>,
    rows: TypedFunc<u32, u32>,
    results: TypedFunc<(), u32>,
    history: TypedFunc<(u32, i32), ()>,
    step: Step,
    outs: TypedFunc<(), u32>,
    drawings: TypedFunc<(), i64>,
    logs: TypedFunc<(), i64>,
    repaints: TypedFunc<(), i32>,
    unused: TypedFunc<(), i64>,
}

/// One store and the module's instance in it.
struct Guest {
    store: Store<Data>,
    memory: Memory,
    f: Exports,
    scratch: u32,
}

/// `ptr << 32 | len`.
fn unpack(packed: i64) -> (usize, usize) {
    ((packed as u64 >> 32) as usize, packed as u32 as usize)
}

impl Guest {
    fn start(module: &Module) -> Result<Guest, Fault> {
        let mut store = Store::new(engine(), Data::default());
        store.limiter(|d| d);
        store.set_fuel(STEP_FUEL).map_err(internal)?;
        let instance = wasmtime::Instance::new(&mut store, module, &[]).map_err(internal)?;
        let memory = instance
            .get_memory(&mut store, "memory")
            .ok_or_else(|| Fault::threw("taji: the module exports no memory".into()))?;
        macro_rules! get {
            ($name:literal) => {
                instance
                    .get_typed_func(&mut store, $name)
                    .map_err(|e| Fault::threw(format!("taji: {}: {e}", $name)))?
            };
        }
        store.data_mut().traced = Some(Traced {
            panic: get!("__panic"),
            index: get!("__index"),
            memory,
        });
        let f = Exports {
            abi: get!("__abi"),
            scratch: get!("__scratch"),
            bind_num: get!("__bind_num"),
            bind_str: get!("__bind_str"),
            manifest: get!("__manifest"),
            slot: get!("__slot"),
            place: get!("__place"),
            column: get!("__column"),
            sym_num: get!("__sym_num"),
            sym_str: get!("__sym_str"),
            setup: get!("__setup"),
            row: get!("__row"),
            pool: get!("__pool"),
            bars: get!("__bars"),
            rows: get!("__rows"),
            results: get!("__results"),
            history: get!("__history"),
            step: get!("__step"),
            outs: get!("__outs"),
            drawings: get!("__drawings"),
            logs: get!("__logs"),
            repaints: get!("__repaints"),
            unused: get!("__unused"),
        };
        let mut g = Guest {
            store,
            memory,
            f,
            scratch: 0,
        };
        g.scratch = call(&mut g.store, Budget::Step, None, |s| {
            g.f.scratch.call(s, ())
        })?;
        Ok(g)
    }

    fn abi(&mut self) -> Result<(), Fault> {
        let abi = call(&mut self.store, Budget::Step, None, |s| {
            self.f.abi.call(s, ())
        })?;
        if abi == ABI {
            return Ok(());
        }
        Err(Fault::threw(format!(
            "taji: the module's ABI is {abi}, this kernel's {ABI}"
        )))
    }

    /// `parts` written one after another at the scratch buffer; their byte lengths.
    fn write_scratch<const N: usize>(&mut self, parts: [&str; N]) -> Result<[i32; N], Fault> {
        let total: usize = parts.iter().map(|p| p.len()).sum();
        if total > SCRATCH {
            return Err(Fault::threw(format!(
                "a name or value past {SCRATCH} bytes"
            )));
        }
        let mut at = self.scratch as usize;
        let mut lens = [0; N];
        for (p, len) in parts.iter().zip(&mut lens) {
            self.bytes_mut(at, p.len())?.copy_from_slice(p.as_bytes());
            at += p.len();
            *len = p.len() as i32;
        }
        Ok(lens)
    }

    fn bytes_mut(&mut self, at: usize, len: usize) -> Result<&mut [u8], Fault> {
        self.memory
            .data_mut(&mut self.store)
            .get_mut(at..at.saturating_add(len))
            .ok_or_else(|| out_of_range(at, len))
    }

    fn write_f64s(&mut self, at: u32, xs: &[f64]) -> Result<(), Fault> {
        let bytes = self.bytes_mut(at as usize, xs.len() * 8)?;
        for (b, x) in bytes.as_chunks_mut::<8>().0.iter_mut().zip(xs) {
            b.copy_from_slice(&x.to_le_bytes());
        }
        Ok(())
    }

    /// Outputs, each NaN as [`f64::NAN`] (decision 14).
    fn read_f64s(&self, at: u32, out: &mut [f64]) -> Result<(), Fault> {
        let (at, len) = (at as usize, out.len() * 8);
        let bytes = self
            .memory
            .data(&self.store)
            .get(at..at.saturating_add(len))
            .ok_or_else(|| out_of_range(at, len))?;
        for (x, b) in out.iter_mut().zip(bytes.as_chunks::<8>().0) {
            let v = f64::from_le_bytes(*b);
            *x = if v.is_nan() { f64::NAN } else { v };
        }
        Ok(())
    }

    /// The JSON at a packed `ptr << 32 | len`, at most [`JSON_CAP`] bytes.
    fn json<T: DeserializeOwned>(&self, packed: i64, what: &str) -> Result<T, Fault> {
        let (at, len) = unpack(packed);
        if len > JSON_CAP {
            return Err(Fault::threw(format!("{what}: past 1 MiB")));
        }
        let bytes = self
            .memory
            .data(&self.store)
            .get(at..at.saturating_add(len))
            .ok_or_else(|| out_of_range(at, len))?;
        serde_json::from_slice(bytes).map_err(|e| Fault::threw(format!("{what}: {e}")))
    }

    fn manifest(&mut self) -> Result<Manifest, Fault> {
        let packed = call(&mut self.store, Budget::Step, None, |s| {
            self.f.manifest.call(s, ())
        })?;
        let m: Manifest = self.json(packed, "manifest")?;
        m.check().map_err(Fault::threw)?;
        Ok(m)
    }

    /// Each call of `told`, through the scratch.
    fn tell(&mut self, told: &[Told]) -> Result<(), Fault> {
        for t in told {
            match t {
                Told::BindNum(name, v) => {
                    let [n] = self.write_scratch([name])?;
                    call(&mut self.store, Budget::Step, None, |s| {
                        self.f.bind_num.call(s, (n, *v))
                    })?;
                }
                Told::BindStr(name, value) => {
                    let [n, len] = self.write_scratch([name, value])?;
                    call(&mut self.store, Budget::Step, None, |s| {
                        self.f.bind_str.call(s, (n, len))
                    })?;
                }
                Told::Slot(name, value, colour) => {
                    let [n] = self.write_scratch([name])?;
                    call(&mut self.store, Budget::Step, None, |s| {
                        self.f.slot.call(s, (n, *value, *colour))
                    })?;
                }
                Told::Place(kind, name, offset) => {
                    let [n] = self.write_scratch([name])?;
                    call(&mut self.store, Budget::Step, None, |s| {
                        self.f.place.call(s, (*kind, n, *offset))
                    })?;
                }
                Told::Column(entry, column, kind, index) => {
                    let [e, c] = self.write_scratch([entry, column])?;
                    call(&mut self.store, Budget::Step, None, |s| {
                        self.f.column.call(s, (e, c, *kind, *index))
                    })?;
                }
            }
        }
        Ok(())
    }

    /// `ctx.index` of the bar the module ran last: after a trap in a history, the bar it trapped on.
    fn index(&mut self) -> Option<usize> {
        let index = self.store.data().traced.as_ref()?.index.clone();
        traced_call(&mut self.store, |s| index.call(s, ())).map(|i| i as usize)
    }
}

/// Each `data.product` entry's columns, `[column, kind]` in pool order.
pub type Columns = std::collections::BTreeMap<String, Vec<(String, String)>>;

/// One call the host makes on a module before `__setup`, by the export it names; [`told`] lists them, so
/// a native build of the same source is told exactly what the module is (M7i R1, `tests/native.rs`).
#[derive(Clone, Debug, PartialEq)]
pub enum Told {
    /// `__bind_num(name, value)`.
    BindNum(String, f64),
    /// `__bind_str(name, value)`.
    BindStr(String, String),
    /// `__slot(name, value, colour)`.
    Slot(String, i32, i32),
    /// `__place(kind, name, offset)`.
    Place(i32, String, i32),
    /// `__column(entry, column, kind, index)`.
    Column(String, String, i32, i32),
}

/// Each resolved param into its input: a number or bool by `__bind_num`, text by `__bind_str`; a null is
/// the SDK's own default already. A source or anchor is fed per bar, so binds nothing.
fn binds(manifest: &Manifest, params: &Value) -> Result<Vec<Told>, Fault> {
    let mut told = Vec::new();
    for (name, input) in &manifest.inputs {
        if matches!(
            input.kind,
            InputKind::Source { .. } | InputKind::Anchor { .. }
        ) {
            continue;
        }
        told.push(match &params[name] {
            Value::Null => continue,
            Value::Bool(b) => Told::BindNum(name.clone(), f64::from(u8::from(*b))),
            Value::Number(n) => Told::BindNum(name.clone(), n.as_f64().unwrap_or(f64::NAN)),
            Value::String(s) => Told::BindStr(name.clone(), s.clone()),
            _ => return Err(Fault::threw(format!("input {name}: not a value"))),
        });
    }
    Ok(told)
}

/// What the host tells an instance of `manifest` before `__setup`, in order, under `params` as
/// [`Manifest::params`] resolves them and each product's `columns`: the binds, each plot's and fill's
/// slots, each feed's place (an event's fields its columns) and the product columns; and the width of a
/// feed row.
pub fn told(
    manifest: &Manifest,
    params: &Value,
    columns: Option<&Columns>,
) -> Result<(Vec<Told>, usize), Fault> {
    let mut told = binds(manifest, params)?;
    let outputs = manifest.outputs().count();
    let keys = manifest.slot_keys();
    let colour = |name: &str| {
        keys.iter()
            .position(|(k, _)| *k == name)
            .map_or(-1, |k| (outputs + k) as i32)
    };
    let mut at = 0;
    for (name, plot) in &manifest.plots {
        let value = if plot.columns() == 0 { -1 } else { at as i32 };
        at += plot.columns();
        told.push(Told::Slot(name.clone(), value, colour(name)));
    }
    for (name, _) in &manifest.fills {
        told.push(Told::Slot(name.clone(), -1, colour(name)));
    }
    let mut offset = 0;
    for feed in manifest.feeds() {
        let (kind, name) = match feed {
            Feed::Source(n) | Feed::Anchor(n) => (0, n),
            Feed::Bars(n, _) | Feed::Events(n, _) | Feed::Product(n) => (1, n),
        };
        told.push(Told::Place(kind, name.into(), offset as i32));
        if let Feed::Events(_, event) = feed {
            // An event's columns are its date, these fields, then `changed`.
            for (k, field) in event_fields(event).iter().enumerate() {
                told.push(Told::Column(name.into(), (*field).into(), 0, k as i32 + 1));
            }
        }
        offset += feed.width();
    }
    for (entry, cols) in columns.into_iter().flatten() {
        for (index, (column, kind)) in cols.iter().enumerate() {
            let kind = match kind.as_str() {
                "number" => 0,
                "bool" => 1,
                "list" => 2,
                k => return Err(Fault::threw(format!("columns: kind {k}"))),
            };
            told.push(Told::Column(
                entry.clone(),
                column.clone(),
                kind,
                index as i32,
            ));
        }
    }
    Ok((told, offset))
}

/// Runs `f` on `budget`'s fuel; a trap is the fault of the bar at `at`.
fn call<T>(
    store: &mut Store<Data>,
    budget: Budget,
    at: Option<i64>,
    f: impl FnOnce(&mut Store<Data>) -> wasmtime::Result<T>,
) -> Result<T, Fault> {
    store.set_fuel(budget.fuel()).map_err(internal)?;
    run(store, budget, at, f)
}

/// [`call`] on the fuel left.
fn run<T>(
    store: &mut Store<Data>,
    budget: Budget,
    at: Option<i64>,
    f: impl FnOnce(&mut Store<Data>) -> wasmtime::Result<T>,
) -> Result<T, Fault> {
    store.data_mut().memory_hit = false;
    #[cfg(test)]
    let before = store.get_fuel().unwrap_or(0);
    let done = f(store);
    #[cfg(test)]
    FUEL.set(FUEL.get() + before.saturating_sub(store.get_fuel().unwrap_or(0)));
    done.map_err(|e| fault(store, &e, budget, at))
}

/// `fuel` added to what the store has left.
fn add_fuel(store: &mut Store<Data>, fuel: u64) -> Result<(), Fault> {
    let left = store.get_fuel().map_err(internal)?;
    store.set_fuel(left.saturating_add(fuel)).map_err(internal)
}

/// A read after a trap, on its own [`STEP_FUEL`].
fn traced_call<T>(
    store: &mut Store<Data>,
    f: impl FnOnce(&mut Store<Data>) -> wasmtime::Result<T>,
) -> Option<T> {
    store.set_fuel(STEP_FUEL).ok()?;
    f(store).ok()
}

/// What a panic's `__panic` JSON holds.
#[derive(serde::Deserialize)]
struct Panicked {
    message: String,
    file: Option<String>,
    line: Option<u32>,
    column: Option<u32>,
}

/// The panic the module recorded before it trapped, if one did.
fn panicked(store: &mut Store<Data>) -> Option<Panicked> {
    let Traced { panic, memory, .. } = store.data().traced.clone()?;
    let packed = traced_call(store, |s| panic.call(s, ()))?;
    let (at, len) = unpack(packed);
    let bytes = memory.data(&store).get(at..at.checked_add(len)?)?;
    serde_json::from_slice(bytes).ok()
}

/// Memory past the cap, fuel run out, a panic or a trap, in that order; placed at the panic's line and
/// column when it names the author's file.
fn fault(store: &mut Store<Data>, e: &wasmtime::Error, budget: Budget, at: Option<i64>) -> Fault {
    let trap = e.downcast_ref::<Trap>();
    let panic = panicked(store);
    let place = panic
        .as_ref()
        .filter(|p| p.file.as_deref() == Some(AUTHOR))
        .and_then(|p| p.line.zip(p.column));
    let (kind, message) = if store.data().memory_hit {
        (FaultKind::Memory, MEMORY.into())
    } else if matches!(trap, Some(Trap::OutOfFuel)) {
        (FaultKind::Budget, budget.message())
    } else if let Some(p) = panic {
        (FaultKind::Threw, p.message)
    } else if let Some(t) = trap {
        // `e`'s own message is the backtrace wasmtime wraps a trap in.
        (FaultKind::Threw, t.to_string())
    } else {
        (FaultKind::Threw, e.to_string())
    };
    Fault {
        kind,
        message,
        at,
        line: place.map(|p| p.0),
        column: place.map(|p| p.1),
    }
}

fn internal(e: wasmtime::Error) -> Fault {
    Fault::threw(format!("taji: {e:#}"))
}

fn out_of_range(at: usize, len: usize) -> Fault {
    Fault::threw(format!(
        "the script answered {len} bytes at {at}, past its memory"
    ))
}

/// A bound script, run on the caller's thread. A fault drops its store, and each call after answers that
/// fault but a history, which starts from `setup` anyway.
pub struct Instance {
    running: Result<Running, Fault>,
    /// What a history boots it from.
    module: Module,
    manifest: Manifest,
    params: Value,
    syminfo: Option<Value>,
    columns: Option<Columns>,
    _seat: Seat,
}

/// Where a bar's pool values lie, so a history's pool is written chunk by chunk: each finer series'
/// intrabar count, then each product's count of pool rows and whether each of its columns is a list, as
/// the SDK reads them (decision 12).
#[derive(Default)]
struct Pooled {
    intrabars: Vec<usize>,
    products: Vec<(usize, Vec<bool>)>,
}

impl Pooled {
    fn new(manifest: &Manifest, columns: Option<&Columns>) -> Pooled {
        let mut pooled = Pooled::default();
        let mut offset = 0;
        for feed in manifest.feeds() {
            match feed {
                Feed::Bars(..) => pooled.intrabars.push(offset + feed.width() - 1),
                Feed::Product(name) => {
                    let lists = columns
                        .and_then(|c| c.get(name))
                        .map(|cols| cols.iter().map(|(_, k)| k == "list").collect())
                        .unwrap_or_default();
                    pooled.products.push((offset + 1, lists));
                }
                _ => {}
            }
            offset += feed.width();
        }
        pooled
    }

    /// Where the pool of the bar whose feed row is `row` ends, its first value at `at`; at most `pool`'s end.
    fn end(&self, row: &[f64], pool: &[f64], mut at: usize) -> usize {
        for &c in &self.intrabars {
            let n = row[c];
            if !n.is_nan() {
                at = at.saturating_add((n as usize).saturating_mul(6));
            }
        }
        for (c, lists) in &self.products {
            for _ in 0..row[*c] as usize {
                if at >= pool.len() {
                    break;
                }
                for &list in lists {
                    at += match pool.get(at) {
                        Some(v) if list && !v.is_nan() => 1 + *v as usize,
                        _ => 1,
                    };
                }
            }
        }
        at.min(pool.len())
    }
}

/// One store holding the script's instance.
struct Running {
    guest: Guest,
    /// It ran a history or a step since `setup`.
    stepped: bool,
    outputs: usize,
    paints: usize,
    width: usize,
    pooled: Pooled,
    row: u32,
    outs: u32,
    /// A forming step ran since the last commit: the module restores before the next.
    dirty: bool,
    /// The module answers its drawings only when they differ from its memo, which a restore rolls back:
    /// `sent` is that memo, `kept` its value at the last commit, `shown` what was last served.
    sent: String,
    kept: String,
    shown: String,
    /// Whether it read a `data` series' `.forming` since the history.
    repaints: bool,
}

/// `Lane::syminfo`'s keys, in the SDK's numbering; the two numbers go through `__sym_num`.
const SYMINFO: [&str; 7] = [
    "tickerid",
    "type",
    "currency",
    "mintick",
    "pointvalue",
    "timezone",
    "session",
];

impl Instance {
    /// `manifest` is `def`'s under `params` ([`Def::manifest`]).
    pub(crate) fn new(
        def: &Def,
        manifest: &Manifest,
        params: &Value,
        seat: Seat,
    ) -> Result<Instance, Fault> {
        let params = manifest.params(params).map_err(Fault::threw)?;
        let running = Running::boot(&def.module, manifest, &params, None)?;
        Ok(Instance {
            running: Ok(running),
            module: def.module.clone(),
            manifest: manifest.clone(),
            params,
            syminfo: None,
            columns: None,
            _seat: seat,
        })
    }

    /// `f` on the running store; its fault drops the store.
    fn on<T>(&mut self, f: impl FnOnce(&mut Running) -> Result<T, Fault>) -> Result<T, Fault> {
        let running = self.running.as_mut().map_err(|f| f.clone())?;
        let done = f(running);
        if let Err(f) = &done {
            self.running = Err(f.clone());
        }
        done
    }

    /// Every bar closed, from `setup`, but a `tail_forming` last bar, which runs as a forming step after the
    /// closes commit; `feeds` as [`Lane::history`](crate::Lane::history) takes them.
    pub fn history(
        &mut self,
        bars: &[Bar],
        feeds: &[Vec<f64>],
        tail_forming: bool,
    ) -> Result<Batch, Fault> {
        let budget = Budget::History(bars.len());
        self.chunked(bars, feeds, tail_forming, CHUNK, budget)
    }

    /// A closed history on exactly [`BAR_FUEL`] a bar: the write check's, so a script that passes it passes
    /// any longer history unless its cost per bar grows.
    pub fn fixture(&mut self, bars: &[Bar], feeds: &[Vec<f64>]) -> Result<Batch, Fault> {
        let budget = Budget::Fixture(bars.len());
        self.chunked(bars, feeds, false, CHUNK, budget)
    }

    /// A history in calls of at most `chunk` bars, on `budget`.
    fn chunked(
        &mut self,
        bars: &[Bar],
        feeds: &[Vec<f64>],
        tail_forming: bool,
        chunk: usize,
        budget: Budget,
    ) -> Result<Batch, Fault> {
        if !matches!(&self.running, Ok(r) if !r.stepped) {
            self.running = self.boot();
        }
        self.on(|r| r.history(bars, feeds, tail_forming, chunk, budget))
    }

    /// A store as `setup` left it, with the syminfo and columns.
    fn boot(&self) -> Result<Running, Fault> {
        let mut r = Running::boot(
            &self.module,
            &self.manifest,
            &self.params,
            self.columns.as_ref(),
        )?;
        if let Some(info) = &self.syminfo {
            r.syminfo(info)?;
        }
        Ok(r)
    }

    /// A live bar, `closed` or a forming tick of it; `feed` is its row of the feed columns, then its pool.
    /// Each runs from the last close's state; a close commits.
    pub fn step(&mut self, bar: &Bar, feed: &[f64], closed: bool) -> Result<Stepped, Fault> {
        self.on(|r| r.step(bar, feed, closed))
    }

    /// `info` as `ctx.syminfo` for the runs after it: an object keyed by the SDK's `Syminfo`; a null or
    /// absent key leaves the SDK's.
    pub fn syminfo(&mut self, info: &Value) -> Result<(), Fault> {
        self.syminfo = Some(info.clone());
        self.on(|r| r.syminfo(info))
    }

    /// Each `data.product` entry's columns: an object of entry name to `[[column, kind], …]` in pool order,
    /// `kind` `number` (0), `bool` (1) or `list` (2). The store boots again: the SDK checks its column handles
    /// against them in `setup`.
    pub fn columns(&mut self, columns: &Value) -> Result<(), Fault> {
        let columns: Columns = serde_json::from_value(columns.clone())
            .map_err(|e| Fault::threw(format!("columns: {e}")))?;
        self.columns = Some(columns);
        self.running = self.boot();
        self.running.as_ref().map(|_| ()).map_err(Fault::clone)
    }

    /// The newest log lines.
    pub fn logs(&mut self) -> Result<Vec<String>, Fault> {
        self.on(Running::logs)
    }

    pub fn unused(&mut self) -> Result<Unused, Fault> {
        self.on(Running::unused)
    }
}

impl Running {
    fn boot(
        module: &Module,
        manifest: &Manifest,
        params: &Value,
        columns: Option<&Columns>,
    ) -> Result<Running, Fault> {
        let mut g = Guest::start(module)?;
        let (told, offset) = told(manifest, params, columns)?;
        g.tell(&told)?;
        call(&mut g.store, Budget::Step, None, |s| g.f.setup.call(s, ()))?;
        let row = call(&mut g.store, Budget::Step, None, |s| {
            g.f.row.call(s, offset as i32)
        })?;
        let outs = call(&mut g.store, Budget::Step, None, |s| g.f.outs.call(s, ()))?;
        Ok(Running {
            guest: g,
            stepped: false,
            outputs: manifest.outputs().count(),
            paints: manifest.slot_keys().len(),
            width: offset,
            pooled: Pooled::new(manifest, columns),
            row,
            outs,
            dirty: false,
            sent: NO_DRAWINGS.into(),
            kept: NO_DRAWINGS.into(),
            shown: NO_DRAWINGS.into(),
            repaints: false,
        })
    }

    /// `values` written to the buffer the export `buffer` answers for `n`, on the fuel left of `budget`.
    fn fill(
        &mut self,
        buffer: impl FnOnce(&Exports) -> TypedFunc<u32, u32>,
        n: usize,
        values: &[f64],
        budget: Budget,
    ) -> Result<(), Fault> {
        let g = &mut self.guest;
        let f = buffer(&g.f);
        let at = run(&mut g.store, budget, None, |s| f.call(s, n as u32))?;
        g.write_f64s(at, values)
    }

    /// On the fuel left of `budget`.
    fn pool(&mut self, values: &[f64], budget: Budget, at: Option<i64>) -> Result<(), Fault> {
        let g = &mut self.guest;
        let p = run(&mut g.store, budget, at, |s| {
            g.f.pool.call(s, values.len() as i32)
        })?;
        g.write_f64s(p, values)
    }

    fn history(
        &mut self,
        bars: &[Bar],
        feeds: &[Vec<f64>],
        tail_forming: bool,
        chunk: usize,
        budget: Budget,
    ) -> Result<Batch, Fault> {
        let (n, w) = (bars.len(), self.width);
        if !((w..=w + 1).contains(&feeds.len()) && feeds[..w].iter().all(|c| c.len() == n)) {
            return Err(Fault::threw(format!("feeds: expected {w} columns of {n}")));
        }
        self.stepped = true;
        let pool = feeds.get(w).map_or(&[][..], Vec::as_slice);
        let width = self.outputs + self.paints;
        let mut cols = vec![Vec::with_capacity(n); width];
        let mut out = Vec::new();
        let (mut start, mut at) = (0, 0);
        self.guest.store.set_fuel(budget.fuel()).map_err(internal)?;
        loop {
            let mut rows = Vec::with_capacity(chunk.min(n - start) * w);
            let from = at;
            let mut end = start;
            while end < n && end - start < chunk {
                let begins = rows.len();
                rows.extend(feeds[..w].iter().map(|c| c[end]));
                let next = self.pooled.end(&rows[begins..], pool, at);
                if end > start && next - from > POOL {
                    rows.truncate(begins);
                    break;
                }
                at = next;
                end += 1;
            }
            let k = end - start;
            let laid: Vec<f64> = bars[start..end]
                .iter()
                .flat_map(|b| {
                    [
                        b.time as f64,
                        b.open,
                        b.high,
                        b.low,
                        b.close,
                        b.volume,
                        b.date,
                        b.phase,
                    ]
                })
                .collect();
            add_fuel(&mut self.guest.store, budget.chunk(k))?;
            self.pool(&pool[from..at], budget, None)?;
            self.fill(|f| f.bars.clone(), k, &laid, budget)?;
            self.fill(|f| f.rows.clone(), k, &rows, budget)?;
            let tail = match (end < n, tail_forming) {
                (true, _) => GOES_ON,
                (false, true) => ENDS_FORMING,
                (false, false) => ENDS_CLOSED,
            };
            let g = &mut self.guest;
            run(&mut g.store, budget, None, |s| {
                g.f.history.call(s, (k as u32, tail))
            })
            .map_err(|mut f| {
                f.at = g.index().and_then(|i| bars.get(i)).map(|b| b.time);
                f
            })?;
            let results = run(&mut g.store, budget, None, |s| g.f.results.call(s, ()))?;
            out.resize(k * width, 0.0);
            g.read_f64s(results, &mut out)?;
            for (c, col) in cols.iter_mut().enumerate() {
                col.extend(out.iter().skip(c).step_by(width.max(1)).take(k));
            }
            if end == n {
                break;
            }
            start = end;
        }
        self.drawings()?;
        self.dirty = tail_forming && n > 0;
        if !self.dirty {
            self.kept.clone_from(&self.sent);
        }
        let paints = cols.split_off(self.outputs);
        Ok(Batch {
            values: cols,
            paints,
            drawings: self.shown.clone(),
            repaints: self.repaints()?,
        })
    }

    fn step(&mut self, bar: &Bar, feed: &[f64], closed: bool) -> Result<Stepped, Fault> {
        let w = self.width;
        if feed.len() < w {
            return Err(Fault::threw(format!("feeds: expected {w} columns of 1")));
        }
        self.stepped = true;
        if self.dirty {
            self.sent.clone_from(&self.kept);
        }
        let at = Some(bar.time);
        self.guest.write_f64s(self.row, &feed[..w])?;
        // The event's `__pool` and `__step` share one step's fuel.
        let budget = Budget::Step;
        self.guest.store.set_fuel(budget.fuel()).map_err(internal)?;
        self.pool(&feed[w..], budget, at)?;
        let flags = if closed { 1 | 2 | 4 } else { 2 | 4 };
        let args = (
            bar.time as f64,
            bar.open,
            bar.high,
            bar.low,
            bar.close,
            bar.volume,
            bar.date,
            if bar.phase.is_nan() {
                -1
            } else {
                bar.phase as i32
            },
            flags,
        );
        let g = &mut self.guest;
        let answer = run(&mut g.store, budget, at, |s| g.f.step.call(s, args))?;
        self.dirty = !closed;
        let mut row = vec![0.0; self.outputs + self.paints];
        self.guest.read_f64s(self.outs, &mut row)?;
        if answer & 1 != 0 {
            self.redrawn()?;
        }
        if closed {
            self.kept.clone_from(&self.sent);
        }
        self.repaints |= answer & 2 != 0;
        let paints = row.split_off(self.outputs);
        Ok(Stepped {
            values: row,
            paints,
            drawings: self.shown(),
            repaints: self.repaints,
        })
    }

    fn syminfo(&mut self, info: &Value) -> Result<(), Fault> {
        let Value::Object(m) = info else {
            return Err(Fault::threw("syminfo: not an object".into()));
        };
        for (k, key) in SYMINFO.iter().enumerate() {
            let k = k as i32;
            match m.get(*key) {
                Some(Value::Number(v)) if k == 3 || k == 4 => {
                    let v = v.as_f64().unwrap_or(f64::NAN);
                    call(&mut self.guest.store, Budget::Step, None, |s| {
                        self.guest.f.sym_num.call(s, (k, v))
                    })?;
                }
                Some(Value::String(v)) if k != 3 && k != 4 => {
                    let [len] = self.guest.write_scratch([v])?;
                    call(&mut self.guest.store, Budget::Step, None, |s| {
                        self.guest.f.sym_str.call(s, (k, len))
                    })?;
                }
                None | Some(Value::Null) => {}
                Some(_) => return Err(Fault::threw(format!("syminfo.{key}: wrong type"))),
            }
        }
        Ok(())
    }

    /// The module's drawings into `sent`, when it answers them changed.
    fn redrawn(&mut self) -> Result<(), Fault> {
        let packed = call(&mut self.guest.store, Budget::Step, None, |s| {
            self.guest.f.drawings.call(s, ())
        })?;
        if packed != 0 {
            let v: Value = self.guest.json(packed, "drawings")?;
            self.sent = v.to_string();
        }
        Ok(())
    }

    /// `sent`, when it is not what was last served.
    fn shown(&mut self) -> Option<String> {
        if self.sent == self.shown {
            return None;
        }
        self.shown.clone_from(&self.sent);
        Some(self.shown.clone())
    }

    fn drawings(&mut self) -> Result<(), Fault> {
        self.redrawn()?;
        self.shown();
        Ok(())
    }

    fn logs(&mut self) -> Result<Vec<String>, Fault> {
        let packed = call(&mut self.guest.store, Budget::Step, None, |s| {
            self.guest.f.logs.call(s, ())
        })?;
        self.guest.json(packed, "logs")
    }

    fn repaints(&mut self) -> Result<bool, Fault> {
        self.repaints |= call(&mut self.guest.store, Budget::Step, None, |s| {
            self.guest.f.repaints.call(s, ())
        })? != 0;
        Ok(self.repaints)
    }

    fn unused(&mut self) -> Result<Unused, Fault> {
        let packed = call(&mut self.guest.store, Budget::Step, None, |s| {
            self.guest.f.unused.call(s, ())
        })?;
        self.guest.json(packed, "unused")
    }
}

#[cfg(test)]
pub(crate) mod heavy_tests {
    use super::*;
    use crate::{fixture, rustc};
    use serde_json::json;
    use taji_indicators::stream::{Ema, Rma, Rsi, Sma};
    use taji_indicators::ta::{Change, CrossOver, CrossUnder};

    fn def(source: &str) -> Result<Def, Vec<Diagnostic>> {
        Def::new(&rustc::compile(source)?)
    }

    /// An instance of `d` under `params`.
    fn bound(d: &Def, params: &Value) -> Result<Instance, Fault> {
        let manifest = d.manifest(params)?;
        Instance::new(d, &manifest, params, SEATS.take()?)
    }

    fn instance(source: &str) -> Instance {
        let d = def(source).unwrap_or_else(|d| panic!("{d:?}"));
        bound(&d, &Value::Null).unwrap()
    }

    /// An indicator `S` holding `fields`, whose `new` is `new` and whose `next` is `next`.
    pub(crate) fn script(fields: &str, new: &str, next: &str) -> String {
        format!(
            "use taji::*;\n\n#[derive(Clone)]\npub struct S {{\n    {fields}\n}}\n\nimpl Indicator for S {{\n    const NAME: &'static str = \"S\";\n    const PANE: Pane = Pane::Own;\n    fn new(d: &mut Declare) -> Self {{\n        {new}\n    }}\n    fn next(&mut self, bar: &Bar, ctx: &Ctx, out: &mut Out<'_>) {{\n        {next}\n    }}\n}}\n\ntaji::export!(S);\n"
        )
    }

    /// `S` with one plot `out`: `next` runs `body`, then sets `out` to the close.
    fn plain(body: &str) -> String {
        script(
            "out: Plot,",
            "S { out: d.plot(\"out\", Kind::Line) }",
            &format!("{body}\n        out.set(self.out, bar.close);"),
        )
    }

    /// The 1-based line and column of `mark` in `source`.
    fn place(source: &str, mark: &str) -> (u32, u32) {
        source
            .lines()
            .enumerate()
            .find_map(|(i, l)| l.find(mark).map(|c| (i as u32 + 1, c as u32 + 1)))
            .expect("the mark")
    }

    /// A source or anchor input is fed per bar: a `{binding, plot}` param is no value to bind.
    #[test]
    fn a_source_param_naming_a_plot_instantiates() {
        let d = def(&script(
            "out: Plot,\n    src: Source,",
            "let src = d.source(\"src\", \"close\");\n        let _ = d.length(\"length\", 9);\n        S { out: d.plot(\"out\", Kind::Line), src }",
            "out.set(self.out, ctx.source(self.src));",
        ))
        .unwrap_or_else(|d| panic!("{d:?}"));
        bound(
            &d,
            &json!({"src": {"binding": "b", "plot": "p"}, "length": 9}),
        )
        .unwrap();
    }

    #[test]
    fn a_panic_in_the_authors_file_is_a_fault_at_its_bar_and_line() {
        let source = plain("if ctx.index == 2 { panic!(\"stop\"); }");
        let (line, column) = place(&source, "panic!");
        let bars = &fixture()[..5];
        let f = instance(&source).history(bars, &[], false).unwrap_err();
        assert_eq!(
            f,
            Fault {
                kind: FaultKind::Threw,
                message: "stop".into(),
                at: Some(bars[2].time),
                line: Some(line),
                column: Some(column),
            }
        );
    }

    #[test]
    fn an_overflow_in_next_faults_at_its_line() {
        let source = plain(
            "let big = core::hint::black_box(i64::MAX);\n        if ctx.index == 1 { out.set(self.out, (big + 1) as f64); }",
        );
        let (line, column) = place(&source, "(big + 1)");
        let bars = &fixture()[..5];
        let f = instance(&source).history(bars, &[], false).unwrap_err();
        assert_eq!(
            (f.kind, f.message.as_str(), f.at, f.line, f.column),
            (
                FaultKind::Threw,
                "attempt to add with overflow",
                Some(bars[1].time),
                Some(line),
                Some(column)
            )
        );
    }

    const HOST: &str = r#"use taji::*;

#[derive(Clone)]
pub struct Host {
    length: i64,
    word: String,
    src: Source,
    mid: Plot,
    tone: Plot,
    candle: OhlcPlot,
    band: Fill,
}

impl Indicator for Host {
    const NAME: &'static str = "Host";
    const PANE: Pane = Pane::Price;
    fn new(d: &mut Declare) -> Self {
        let length = d.int("length", 3);
        d.min(1);
        let word = d.text("word", "a");
        let src = d.source("src", "close");
        let mid = d.plot("mid", Kind::Line);
        d.palette(mid, &[Color::hex(0xff0000), Color::hex(0x00ff00)]);
        let tone = d.plot("tone", Kind::Line);
        d.bar_colors(tone);
        let candle = d.ohlc("box", Ohlc::Candle);
        d.levels("lvl", &[1.0, 2.0]);
        let band = d.fill("band", mid, tone);
        d.palette(band, &[Color::hex(0x0000ff)]);
        Host { length, word, src, mid, tone, candle, band }
    }
    fn next(&mut self, bar: &Bar, ctx: &Ctx, out: &mut Out<'_>) {
        out.set(self.mid, ctx.source(self.src) * self.length as f64);
        out.paint(self.mid, usize::from(bar.close > bar.open));
        out.set(self.tone, bar.close);
        out.color(self.tone, Color::rgba(0x11, 0x22, 0x33, 0x44));
        out.ohlc(self.candle, bar.open, bar.high, bar.low, bar.close);
        out.paint(self.band, 0);
        if ctx.last {
            let s = ctx.syminfo();
            let ticker = s.tickerid.clone().unwrap_or_default();
            out.log(&format!("{} {} {} {}", self.word, ticker, s.mintick, ctx.index));
        }
    }
}

taji::export!(Host);
"#;

    #[test]
    fn every_host_call_reaches_the_script() {
        let d = def(HOST).unwrap_or_else(|d| panic!("{d:?}"));
        let params = json!({"length": 2, "word": "hi"});
        let manifest = d.manifest(&params).unwrap();
        assert_eq!(manifest.outputs().count(), 6);
        assert_eq!(
            manifest.slot_keys(),
            [("mid", false), ("tone", true), ("band", false)]
        );
        let bars = &fixture()[..100];
        let source = vec![bars.iter().map(|b| b.close).collect::<Vec<_>>()];
        let info = json!({"tickerid": "TICK", "mintick": 0.01});

        let mut i = bound(&d, &params).unwrap();
        i.syminfo(&info).unwrap();
        let batch = i.history(bars, &source, false).unwrap();
        for (k, b) in bars.iter().enumerate() {
            let values: Vec<f64> = batch.values.iter().map(|c| c[k]).collect();
            assert_eq!(
                values,
                [b.close * 2.0, b.close, b.open, b.high, b.low, b.close]
            );
            let paints: Vec<f64> = batch.paints.iter().map(|c| c[k]).collect();
            let up = f64::from(u8::from(b.close > b.open));
            assert_eq!(paints, [up, f64::from(0x1122_3344_u32), 0.0]);
        }
        assert_eq!(
            (batch.drawings.as_str(), batch.repaints),
            (NO_DRAWINGS, false)
        );
        assert_eq!(i.logs().unwrap(), ["hi TICK 0.01 99"]);
        assert_eq!(i.unused().unwrap(), Unused::default());

        let mut stepped = bound(&d, &params).unwrap();
        stepped.syminfo(&info).unwrap();
        for (k, b) in bars.iter().enumerate() {
            let row = stepped.step(b, &[b.close], true).unwrap();
            let values: Vec<f64> = batch.values.iter().map(|c| c[k]).collect();
            let paints: Vec<f64> = batch.paints.iter().map(|c| c[k]).collect();
            assert_eq!((row.values, row.paints), (values, paints));
        }
        assert_eq!(stepped.history(bars, &source, false).unwrap(), batch);
    }

    const PRODUCT: &str = r#"use taji::*;

#[derive(Clone)]
pub struct P {
    out: Plot,
    n: NumberColumn,
}

impl Indicator for P {
    const NAME: &'static str = "Product";
    const PANE: Pane = Pane::Own;
    fn new(d: &mut Declare) -> Self {
        let p = d.product("p", "toy.levels").done();
        let n = d.number(p, "n");
        P { out: d.plot("out", Kind::Line), n }
    }
    fn next(&mut self, _: &Bar, ctx: &Ctx, out: &mut Out<'_>) {
        out.set(self.out, ctx.number(self.n));
    }
}

taji::export!(P);
"#;

    /// A column handle is bound to the columns the host gives after the instance, and one the product does
    /// not serve faults there.
    #[test]
    fn a_column_handle_binds_to_the_columns_given_after_the_instance() {
        let mut i = instance(PRODUCT);
        i.columns(&json!({"p": [["m", "number"], ["n", "number"]]}))
            .unwrap();
        let bars = &fixture()[..2];
        // Bar 0 holds one row from before it, bar 1 pushes one; each row is `[m, n]`.
        let feeds = vec![
            vec![0.0, 1.0],
            vec![1.0, 1.0],
            vec![1.0, 2.0],
            vec![1.0, 2.0, 3.0, 4.0],
        ];
        assert_eq!(i.history(bars, &feeds, false).unwrap().values, [[2.0, 4.0]]);

        let mut gone = instance(PRODUCT);
        let fault = gone.columns(&json!({"p": [["m", "number"]]})).unwrap_err();
        assert_eq!(fault.message, "data p: toy.levels serves no column n");
    }

    /// A bar closing at `close`: the scripts below read no other field.
    fn closing(close: f64) -> Bar {
        Bar {
            close,
            ..fixture()[0]
        }
    }

    /// `feed`'s first step answers `message`.
    fn threw(i: &mut Instance, close: f64, feed: &[f64], message: &str) {
        let fault = i.step(&closing(close), feed, true).unwrap_err();
        assert_eq!(
            (fault.kind, fault.message.as_str()),
            (FaultKind::Threw, message)
        );
    }

    const NAN: f64 = f64::NAN;

    const SERIES: &str = r#"use taji::*;

#[derive(Clone)]
pub struct B {
    out: Plot,
    h: Series,
    l: Series,
}

impl Indicator for B {
    const NAME: &'static str = "Bars";
    const PANE: Pane = Pane::Own;
    fn new(d: &mut Declare) -> Self {
        let _ = d.interval("frame", "1h");
        let h = d.bars("h").interval_input("frame").symbol("SPY").depth(3).asof(Asof::Open).done();
        let l = d.bars("l").interval("1m").done();
        B { out: d.plot("out", Kind::Line), h, l }
    }
    fn next(&mut self, _: &Bar, ctx: &Ctx, out: &mut Out<'_>) {
        let changed = if ctx.changed(self.h) { 0.5 } else { 0.0 };
        let v = ctx.last(self.h).close * 1000.0 + ctx.at(self.h, 2).close * 100.0 + ctx.at(self.h, 1).open;
        out.set(self.out, v + changed);
        let f = ctx.forming(self.h);
        if f.high > 0.0 {
            out.log(&format!("forming {}", f.high));
        }
        let b = ctx.intrabars(self.l);
        let last = b.last().map_or(String::from("-"), |x| format!("{}", x.volume));
        out.log(&format!("intrabars {} {last}", b.len()));
    }
}

taji::export!(B);
"#;

    #[test]
    fn a_series_renders_its_manifest_and_reads_its_row_forming_and_intrabars() {
        let d = def(SERIES).unwrap_or_else(|d| panic!("{d:?}"));
        assert!(d.manifest.computed);
        assert_eq!(
            json!(d.manifest.data),
            json!([
                ["h", {"kind": "bars", "interval": "1h", "symbol": "SPY", "depth": 3, "asof": "open"}],
                ["l", {"kind": "bars", "interval": "1m"}],
            ])
        );
        let params = json!({"frame": "4h"});
        let manifest = d.manifest(&params).unwrap();
        assert_eq!(json!(manifest.data)[0][1]["interval"], "4h");
        let mut i = bound(&d, &params).unwrap();
        // h (27 columns): last, changed, two older bars, forming, nests, no intrabar count; l (15): all NaN
        // but the count. Then the pool: l's two intrabars.
        let mut feed = vec![
            1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 1.0, 10.0, 11.0, 12.0, 13.0, 14.0, 15.0, 20.0, 21.0,
            22.0, 23.0, 24.0, 25.0, 30.0, 31.0, 32.0, 33.0, 34.0, 35.0, 1.0, NAN,
        ];
        feed.extend([NAN; 14]);
        feed.push(2.0);
        feed.extend([1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 2.0, 2.0, 2.0, 2.0, 2.0, 7.0]);
        let row = i.step(&closing(1.0), &feed, true).unwrap();
        assert_eq!(
            (row.values, row.repaints),
            (vec![5.0 * 1000.0 + 24.0 * 100.0 + 11.0 + 0.5], true)
        );
        assert_eq!(i.logs().unwrap(), ["forming 32", "intrabars 2 7"]);
    }

    /// `S` with series `a` (`.interval(…)` as `spec`) and plot `p`; `next` runs `body`.
    fn series(spec: &str, body: &str) -> Instance {
        instance(&script(
            "p: Plot,\n    a: Series,",
            &format!(
                "let a = d.bars(\"a\"){spec}.done();\n        S {{ p: d.plot(\"p\", Kind::Line), a }}"
            ),
            body,
        ))
    }

    #[test]
    fn a_finer_series_serves_only_intrabars_and_a_coarser_none() {
        let mut finer = series(
            ".interval(\"1m\")",
            "out.set(self.p, ctx.intrabars(self.a).len() as f64);\n        out.set(self.p, ctx.last(self.a).close);",
        );
        let mut feed = vec![NAN; 15];
        feed[14] = 0.0;
        threw(
            &mut finer,
            1.0,
            &feed,
            "ctx.last(a): 1m is finer than the interval it computes on: read ctx.intrabars(a)",
        );
        let mut coarse = series("", "out.set(self.p, ctx.intrabars(self.a).len() as f64);");
        threw(
            &mut coarse,
            1.0,
            &[NAN; 15],
            "ctx.intrabars(a): the chart's interval is not finer than the interval it computes on",
        );
    }

    #[test]
    fn at_past_depth_and_a_forming_bar_that_does_not_nest_panic() {
        let reach = || {
            series(
                "",
                "if bar.close == 1.0 { out.set(self.p, ctx.at(self.a, 1).close); } else { out.set(self.p, ctx.forming(self.a).close); }",
            )
        };
        let mut feed = vec![1.0; 6];
        feed.extend([0.0; 8]);
        feed.push(NAN);
        threw(
            &mut reach(),
            1.0,
            &feed,
            "ctx.at(a, 1): k outside 0..0; .depth(n) on d.bars reaches further",
        );
        threw(
            &mut reach(),
            2.0,
            &feed,
            "ctx.forming(a): the chart's bars do not nest in the chart's interval",
        );
    }

    #[test]
    fn an_events_entry_reads_its_date_fields_and_change() {
        let d = def(&script(
            "p: Plot,\n    s: Events,\n    from: EventNumber,\n    to: EventNumber,",
            "let s = d.events(\"s\", Event::Splits);\n        let from = d.event_number(s, \"ratio_from\");\n        let to = d.event_number(s, \"ratio_to\");\n        S { p: d.plot(\"p\", Kind::Line), s, from, to }",
            "let changed = if ctx.event_changed(self.s) { 0.5 } else { 0.0 };\n        out.set(self.p, ctx.event_date(self.s) * 10000.0 + ctx.event(self.from) * 100.0 + ctx.event(self.to) + changed);",
        ))
        .unwrap_or_else(|d| panic!("{d:?}"));
        assert_eq!(
            json!(d.manifest.data),
            json!([["s", {"kind": "events", "event": "splits"}]])
        );
        assert!(!d.manifest.computed);
        let mut i = bound(&d, &Value::Null).unwrap();
        let row = i.step(&closing(1.0), &[1.0, 2.0, 3.0, 1.0], true).unwrap();
        assert_eq!(row.values, [10000.0 + 200.0 + 3.0 + 0.5]);
    }

    #[test]
    fn an_event_field_the_host_does_not_serve_panics_at_setup() {
        let d = def(&script(
            "",
            "let s = d.events(\"s\", Event::Dividends);\n        let _ = d.event_number(s, \"bogus\");\n        S {}",
            "",
        ))
        .unwrap_or_else(|d| panic!("{d:?}"));
        let fault = bound(&d, &Value::Null).err().expect("bogus bound");
        assert_eq!(fault.message, "data s: dividends has no field bogus");
    }

    const WORDS: &str = r#"use taji::*;

#[derive(Clone)]
pub struct P {
    p: Plot,
    g: Product,
    net: NumberColumn,
    up: BoolColumn,
    walls: ListColumn,
}

impl Indicator for P {
    const NAME: &'static str = "Product";
    const PANE: Pane = Pane::Own;
    fn new(d: &mut Declare) -> Self {
        let _ = d.choice("lens", "gamma", &["gamma", "delta"]);
        let _ = d.int("days", 7);
        let _ = d.bool("on", true);
        let g = d
            .product("g", "gex.levels")
            .word_input("lens", "lens")
            .word_input("days", "days")
            .word_input("on", "on")
            .word("fixed", 1.5)
            .word("flag", false)
            .word("kind", "x")
            .done();
        let net = d.number(g, "net");
        let up = d.boolean(g, "up");
        let walls = d.list(g, "walls");
        P { p: d.plot("p", Kind::Line), g, net, up, walls }
    }
    fn next(&mut self, _: &Bar, ctx: &Ctx, out: &mut Out<'_>) {
        let up = if ctx.boolean(self.up) { 1000.0 } else { 0.0 };
        let changed = if ctx.product_changed(self.g) { 0.5 } else { 0.0 };
        let walls = ctx.list(self.walls).len() as f64 * 10.0;
        out.set(self.p, ctx.number(self.net) + up + walls + changed + ctx.rows(self.g) as f64);
    }
}

taji::export!(P);
"#;

    fn gex_columns() -> Value {
        json!({"g": [["net", "number"], ["up", "bool"], ["walls", "list"]]})
    }

    #[test]
    fn a_products_words_name_inputs_and_its_columns_are_read_by_kind() {
        let d = def(WORDS).unwrap_or_else(|d| panic!("{d:?}"));
        let words = json!({"lens": "gamma", "days": 7, "on": true, "fixed": 1.5, "flag": false, "kind": "x"});
        assert_eq!(
            json!(d.manifest.data),
            json!([["g", {"kind": "product", "product": "gex.levels", "words": words}]])
        );
        assert!(d.manifest.computed);
        let params = json!({"lens": "delta", "days": 30});
        let manifest = d.manifest(&params).unwrap();
        let bound_words = &json!(manifest.data)[0][1]["words"];
        assert_eq!(
            (&bound_words["lens"], &bound_words["days"]),
            (&json!("delta"), &json!(30))
        );
        let mut i = bound(&d, &params).unwrap();
        i.columns(&gex_columns()).unwrap();
        // Bar 1: two rows held, `.last` the second: net 5, up, a list of two. Bar 2: no row moved.
        let feed = [2.0, 2.0, 2.0, 1.0, 0.0, 0.0, 5.0, 1.0, 2.0, 8.0, 9.0];
        let row = i.step(&closing(1.0), &feed, true).unwrap();
        assert_eq!(row.values, [5.0 + 1000.0 + 20.0 + 0.5 + 2.0]);
        let row = i.step(&closing(1.0), &[0.0, 0.0, 2.0], true).unwrap();
        assert_eq!(row.values, [5.0 + 1000.0 + 20.0]);
    }

    /// Each bar's pool rows reach it whether the history runs in one call or one call a bar.
    #[test]
    fn a_historys_pool_is_read_on_from_bar_to_bar_in_one_chunk_or_many() {
        // Each bar pushes one row: (1, false, []), then (5, true, [8, 9]).
        let feeds = vec![
            vec![1.0, 1.0],
            vec![1.0, 1.0],
            vec![1.0, 2.0],
            vec![1.0, 0.0, 0.0, 5.0, 1.0, 2.0, 8.0, 9.0],
        ];
        for chunk in [CHUNK, 1] {
            let mut i = instance(WORDS);
            i.columns(&gex_columns()).unwrap();
            let batch = i
                .chunked(&fixture()[..2], &feeds, false, chunk, Budget::History(2))
                .unwrap();
            assert_eq!(
                batch.values,
                [[1.0 + 0.5 + 1.0, 5.0 + 1000.0 + 20.0 + 0.5 + 1.0]],
                "chunks of {chunk}"
            );
        }
    }

    #[test]
    fn a_null_cell_is_none_and_at_reads_the_rows_oldest_first() {
        let mut i = instance(&script(
            "p: Plot,\n    g: Product,\n    net: NumberColumn,\n    up: BoolColumn,\n    walls: ListColumn,",
            "let g = d.product(\"g\", \"gex.levels\").done();\n        let (net, up, walls) = (d.number(g, \"net\"), d.boolean(g, \"up\"), d.list(g, \"walls\"));\n        S { p: d.plot(\"p\", Kind::Line), g, net, up, walls }",
            "let n = ctx.rows(self.g);\n        if n > 0 {\n            out.log(&format!(\"{n} {} {} {} {} {} {}\", ctx.number_at(self.net, 0), ctx.none_at(self.net, 1), ctx.none_at(self.up, 1), ctx.boolean_at(self.up, 0), ctx.none_at(self.walls, 0), ctx.list_at(self.walls, 1).len()));\n            out.log(&format!(\"{} {}\", ctx.none(self.net), ctx.none(self.walls)));\n        }\n        out.set(self.p, ctx.number(self.net));",
        ));
        i.columns(&gex_columns()).unwrap();
        // Three rows held, the last two reachable: (null, null, null), (3, true, [4, 5]).
        let feed = [
            2.0, 3.0, 2.0, 9.0, 0.0, 0.0, NAN, NAN, NAN, 3.0, 1.0, 2.0, 4.0, 5.0,
        ];
        i.step(&closing(1.0), &feed, true).unwrap();
        assert_eq!(
            i.logs().unwrap(),
            ["2 NaN false false false true 2", "false false"]
        );
        // No row moved on the forming bar: the newest row is the closed bar's, whatever the pool holds now.
        let row = i
            .step(&closing(1.0), &[0.0, 0.0, 2.0, 7.0, 7.0], false)
            .unwrap();
        assert_eq!(row.values, [3.0]);
    }

    fn column(name: &str) -> Instance {
        instance(&script(
            "",
            &format!(
                "let g = d.product(\"g\", \"gex.levels\").done();\n        let _ = d.number(g, \"{name}\");\n        S {{}}"
            ),
            "",
        ))
    }

    #[test]
    fn a_setup_before_the_host_gives_columns_checks_none_and_a_column_of_another_kind_panics() {
        column("net");
        let fault = column("walls")
            .columns(&json!({"g": [["walls", "list"]]}))
            .unwrap_err();
        assert_eq!(
            fault.message,
            "data g: column walls is a list, not a number"
        );
    }

    const TA: &str = r#"use taji::*;

#[derive(Clone)]
pub struct Seven {
    p: [Plot; 7],
    sma: ta::Sma,
    ema: ta::Ema,
    rma: ta::Rma,
    rsi: ta::Rsi,
    change: ta::Change,
    up: ta::CrossOver,
    down: ta::CrossUnder,
}

impl Indicator for Seven {
    const NAME: &'static str = "ta";
    const PANE: Pane = Pane::Own;
    fn new(d: &mut Declare) -> Self {
        let p = ["sma", "ema", "rma", "rsi", "change", "up", "down"].map(|n| d.plot(n, Kind::Line));
        Seven {
            p,
            sma: ta::Sma::new(14),
            ema: ta::Ema::new(14),
            rma: ta::Rma::new(14),
            rsi: ta::Rsi::new(14),
            change: ta::Change::new(3),
            up: ta::CrossOver::new(),
            down: ta::CrossUnder::new(),
        }
    }
    fn next(&mut self, bar: &Bar, _: &Ctx, out: &mut Out<'_>) {
        let x = bar.close;
        let own = [
            self.sma.next(x),
            self.ema.next(x),
            self.rma.next(x),
            self.rsi.next(x),
            self.change.next(x),
            f64::from(u8::from(self.up.next(x, bar.open))),
            f64::from(u8::from(self.down.next(x, bar.open))),
        ];
        for (p, v) in self.p.iter().zip(own) {
            out.set(*p, v);
        }
    }
}

taji::export!(Seven);
"#;

    /// `n` bars of a reproducible walk.
    fn walk(n: usize) -> Vec<Bar> {
        let base = fixture()[0];
        let mut state = 0x2545_F491_4F6C_DD1D_u64;
        let mut close = 100.0_f64;
        (0..n)
            .map(|k| {
                state ^= state << 13;
                state ^= state >> 7;
                state ^= state << 17;
                let open = close;
                close =
                    (close + ((state >> 11) as f64 / (1_u64 << 53) as f64 - 0.5) * 2.0).max(1.0);
                Bar {
                    time: base.time + k as i64 * 900,
                    open,
                    high: open.max(close) + 0.25,
                    low: open.min(close) - 0.25,
                    close,
                    ..base
                }
            })
            .collect()
    }

    #[test]
    fn the_linked_ta_equals_the_substrates_bit_for_bit_over_20480_bars() {
        let bars = walk(20_480);
        let batch = instance(TA).history(&bars, &[], false).unwrap();
        let (mut sma, mut ema, mut rma, mut rsi) =
            (Sma::new(14), Ema::new(14), Rma::new(14), Rsi::new(14));
        let (mut change, mut up, mut down) = (Change::new(3), CrossOver::new(), CrossUnder::new());
        for (k, b) in bars.iter().enumerate() {
            let own = [
                sma.next(b.close),
                ema.next(b.close),
                rma.next(b.close),
                rsi.next(b.close),
                change.next(b.close),
                f64::from(u8::from(up.next(b.close, b.open))),
                f64::from(u8::from(down.next(b.close, b.open))),
            ];
            for (c, x) in batch.values.iter().zip(own) {
                assert!(crate::check::same(c[k], x), "bar {k}: {} vs {x}", c[k]);
            }
        }
        assert!(batch.values[5].contains(&1.0) && batch.values[6].contains(&1.0));
    }

    #[test]
    fn a_history_in_one_chunk_equals_20_chunks_bit_for_bit() {
        let bars = fixture();
        let one = instance(TA)
            .chunked(bars, &[], false, bars.len(), Budget::History(bars.len()))
            .unwrap();
        let twenty = instance(TA)
            .chunked(
                bars,
                &[],
                false,
                bars.len().div_ceil(20),
                Budget::History(bars.len()),
            )
            .unwrap();
        assert_eq!(bits(&one.values), bits(&twenty.values));
        assert_eq!(one.drawings, twenty.drawings);
    }

    const INTRABARS: &str = r#"use taji::*;

#[derive(Clone)]
pub struct I {
    sum: Plot,
    l: Series,
}

impl Indicator for I {
    const NAME: &'static str = "Intrabars";
    const PANE: Pane = Pane::Own;
    fn new(d: &mut Declare) -> Self {
        let l = d.bars("l").interval("1m").done();
        I { sum: d.plot("sum", Kind::Line), l }
    }
    fn next(&mut self, _: &Bar, ctx: &Ctx, out: &mut Out<'_>) {
        let b = ctx.intrabars(self.l);
        out.set(self.sum, b.iter().map(|x| x.close).sum::<f64>() + b.len() as f64 * 1e6);
    }
}

taji::export!(I);
"#;

    /// `n` bars' feeds for [`INTRABARS`], bar `i` holding `1 + i % per` intrabars of close `i`.
    fn intrabars(n: usize, per: usize) -> Vec<Vec<f64>> {
        let mut feeds = vec![vec![NAN; n]; 14];
        feeds.push((0..n).map(|i| (1 + i % per) as f64).collect());
        let pool = (0..n)
            .flat_map(|i| (0..=i % per).flat_map(move |_| [0.0, 1.0, 1.0, 1.0, i as f64, 1.0]))
            .collect();
        feeds.push(pool);
        feeds
    }

    #[test]
    fn an_intrabar_pool_past_the_cap_in_all_runs_chunk_by_chunk() {
        let bars = walk(20_480);
        let feeds = intrabars(bars.len(), 30);
        assert!(feeds[15].len() * 8 > CAP, "{} values", feeds[15].len());
        let batch = instance(INTRABARS).history(&bars, &feeds, false).unwrap();
        for (i, v) in batch.values[0].iter().enumerate() {
            let n = (1 + i % 30) as f64;
            assert_eq!(*v, n * i as f64 + n * 1e6, "bar {i}");
        }

        let (bars, feeds) = (&bars[..1_000], intrabars(1_000, 7));
        let one = instance(INTRABARS)
            .chunked(bars, &feeds, false, 1_000, Budget::History(1_000))
            .unwrap();
        let twenty = instance(INTRABARS)
            .chunked(bars, &feeds, false, 50, Budget::History(1_000))
            .unwrap();
        assert_eq!(bits(&one.values), bits(&twenty.values));
    }

    /// 300 daily bars of 390 one-minute intrabars: 256 of them are 4.8 MB of pool, past the memory's cap.
    #[test]
    fn a_chunk_ends_at_its_pool_budget_so_a_days_intrabars_fit() {
        let bars = walk(300);
        let mut feeds = vec![vec![NAN; 300]; 14];
        feeds.push(vec![390.0; 300]);
        feeds.push(
            (0..300)
                .flat_map(|i| (0..390).flat_map(move |_| [0.0, 1.0, 1.0, 1.0, i as f64, 1.0]))
                .collect(),
        );
        assert!(feeds[15].len() / 300 * 256 * 8 > CAP);
        let batch = instance(INTRABARS).history(&bars, &feeds, false).unwrap();
        for (i, v) in batch.values[0].iter().enumerate() {
            assert_eq!(*v, 390.0 * i as f64 + 390.0 * 1e6, "bar {i}");
        }
        let one = instance(INTRABARS)
            .chunked(&bars, &feeds, false, 1, Budget::History(300))
            .unwrap();
        assert_eq!(bits(&batch.values), bits(&one.values));
    }

    fn pages(i: &Instance) -> usize {
        let g = &i.running.as_ref().unwrap().guest;
        g.memory.data_size(&g.store) >> 16
    }

    /// The bar `b` as its `k`-th forming tick, of 3.
    fn tick(b: &Bar, k: usize) -> Bar {
        let part = (k + 1) as f64 / 4.0;
        let close = b.open + (b.close - b.open) * part;
        Bar {
            high: b.open.max(close),
            low: b.open.min(close),
            close,
            volume: b.volume * part,
            ..*b
        }
    }

    fn bits(cols: &[Vec<f64>]) -> Vec<Vec<u64>> {
        cols.iter()
            .map(|c| c.iter().map(|x| x.to_bits()).collect())
            .collect()
    }

    fn last_row(b: &Batch) -> Vec<u64> {
        b.values.iter().map(|c| c[c.len() - 1].to_bits()).collect()
    }

    const FORMING: &str = r#"use taji::*;

#[derive(Clone)]
pub struct Forming {
    p: [Plot; 3],
    rsi: ta::Rsi,
    n: f64,
    seen: Vec<f64>,
}

impl Indicator for Forming {
    const NAME: &'static str = "Forming";
    const PANE: Pane = Pane::Own;
    fn new(d: &mut Declare) -> Self {
        let p = ["rsi", "n", "seen"].map(|n| d.plot(n, Kind::Line));
        Forming { p, rsi: ta::Rsi::new(14), n: 0.0, seen: Vec::new() }
    }
    fn next(&mut self, bar: &Bar, _: &Ctx, out: &mut Out<'_>) {
        self.n += 1.0;
        self.seen.push(bar.close);
        out.set(self.p[0], self.rsi.next(bar.close));
        out.set(self.p[1], self.n);
        out.set(self.p[2], self.seen.len() as f64);
    }
}

taji::export!(Forming);
"#;

    #[test]
    fn ticks_then_a_close_equal_the_historys_row() {
        let bars = &fixture()[..200];
        let n = bars.len();
        let mut live = instance(FORMING);
        let mut reference = instance(FORMING);
        let head = live.history(&bars[..n - 1], &[], false).unwrap();
        for k in 0..3 {
            let t = tick(&bars[n - 1], k);
            let row = live.step(&t, &[], false).unwrap();
            let mut tail: Vec<Bar> = bars[..n - 1].to_vec();
            tail.push(t);
            let tailed = reference.history(&tail, &[], true).unwrap();
            let got: Vec<u64> = row.values.iter().map(|x| x.to_bits()).collect();
            assert_eq!(got, last_row(&tailed), "tick {k}");
            for (c, h) in tailed.values.iter().zip(&head.values) {
                assert_eq!(
                    bits(&[c[..n - 1].to_vec()]),
                    bits(std::slice::from_ref(h)),
                    "tick {k}'s prefix"
                );
            }
        }
        let closed = live.step(&bars[n - 1], &[], true).unwrap();
        let whole = reference.history(bars, &[], false).unwrap();
        let got: Vec<u64> = closed.values.iter().map(|x| x.to_bits()).collect();
        assert_eq!(got, last_row(&whole));
        assert_eq!(closed.values[1], n as f64);
        let next = live.step(&tick(&bars[0], 0), &[], false).unwrap();
        assert_eq!(next.values[1..], [(n + 1) as f64, (n + 1) as f64]);
    }

    /// A forming tick that grows the memory by 600 KB is rolled back: the close after three of them equals the
    /// close alone, and the memory stays where the first tick took it.
    #[test]
    fn a_forming_tick_that_allocates_rolls_back_and_the_close_equals_the_close_alone() {
        let source = script(
            "p: Plot,\n    n: f64,\n    hold: Vec<f64>,",
            "S { p: d.plot(\"p\", Kind::Line), n: 0.0, hold: Vec::new() }",
            "self.n += 1.0;\n        if !ctx.closed {\n            self.hold.clear();\n            self.hold.resize(75_000, bar.close);\n        }\n        out.set(self.p, self.n + self.hold.len() as f64);",
        );
        let bars = fixture();
        let n = bars.len() - 25;
        let mut ticked = instance(&source);
        let mut closed = instance(&source);
        ticked.history(&bars[..n], &[], false).unwrap();
        closed.history(&bars[..n], &[], false).unwrap();
        let before = pages(&ticked);
        let mut first = 0;
        for (k, b) in bars[n..].iter().enumerate() {
            for t in 0..3 {
                let row = ticked.step(&tick(b, t), &[], false).unwrap();
                assert_eq!(row.values, [(n + k + 1 + 75_000) as f64]);
                if k == 0 && t == 0 {
                    first = pages(&ticked);
                    assert!(
                        first > before,
                        "{first} pages after one tick, {before} before"
                    );
                }
                assert_eq!(pages(&ticked), first, "bar {k} tick {t}");
            }
            let got = ticked.step(b, &[], true).unwrap();
            assert_eq!(got.values, [(n + k + 1) as f64]);
            assert_eq!(got, closed.step(b, &[], true).unwrap(), "bar {k}");
        }
    }

    #[test]
    fn a_script_that_allocates_nothing_holds_its_pages_from_20480_bars_to_100000() {
        let source = plain("");
        let bars = walk(100_000);
        let mut short = instance(&source);
        short.history(&bars[..20_480], &[], false).unwrap();
        let mut long = instance(&source);
        long.history(&bars, &[], false).unwrap();
        assert_eq!(pages(&long), pages(&short));
    }

    /// Per bar, a restored tick and a close that each allocate and free add nothing.
    #[test]
    fn allocating_and_freeing_holds_memory_flat_across_ticks_and_closes() {
        let mut i = instance(&script(
            "out: Plot,",
            "S { out: d.plot(\"out\", Kind::Line) }",
            "let a = vec![bar.close; 8];\n        out.set(self.out, a[0]);",
        ));
        let bars = walk(22_528);
        i.history(&bars[..20_480], &[], false).unwrap();
        let after = pages(&i);
        for (k, b) in bars[20_480..].iter().enumerate() {
            for t in 0..3 {
                i.step(&tick(b, t), &[], false).unwrap();
            }
            assert_eq!(i.step(b, &[], true).unwrap().values, [b.close], "bar {k}");
        }
        assert_eq!(pages(&i), after);
    }

    #[test]
    fn a_tick_that_draws_nothing_serves_the_drawing_of_the_tick_before_gone() {
        let mut i = instance(&script(
            "out: Plot,",
            "d.drawings();\n        S { out: d.plot(\"out\", Kind::Line) }",
            "if !ctx.closed && bar.close > bar.open {\n            out.label(Label { x: ctx.index as f64, y: bar.close, text: \"up\".into(), ..Label::default() });\n        }\n        out.set(self.out, bar.close);",
        ));
        let bars = fixture();
        let n = bars.len() - 1;
        assert_eq!(
            i.history(&bars[..n], &[], false).unwrap().drawings,
            NO_DRAWINGS
        );
        let b = bars[n];
        let up = Bar {
            close: b.open + 1.0,
            ..b
        };
        let down = Bar {
            close: b.open - 1.0,
            ..b
        };
        let drawn = i.step(&up, &[], false).unwrap().drawings.unwrap();
        assert!(drawn.contains(r#""text":"up""#), "{drawn}");
        assert_eq!(i.step(&up, &[], false).unwrap().drawings, None);
        assert_eq!(
            i.step(&down, &[], false).unwrap().drawings.as_deref(),
            Some(NO_DRAWINGS)
        );
        assert_eq!(i.step(&down, &[], false).unwrap().drawings, None);
    }

    /// A history runs out its fuel at the bar that loops, naming its bars; a step runs out a step's, and the
    /// instance answers that fault while a sibling of the same definition steps on.
    #[test]
    fn a_runaway_stops_at_its_fuel_and_a_sibling_steps_on() {
        let d = def(&script(
            "out: Plot,\n    from: i64,",
            "let from = d.int(\"from\", 3);\n        S { out: d.plot(\"out\", Kind::Line), from }",
            "if ctx.index as i64 >= self.from {\n            loop {}\n        }\n        out.set(self.out, bar.close);",
        ))
        .unwrap_or_else(|d| panic!("{d:?}"));
        let bars = &fixture()[..10];
        let mut runaway = bound(&d, &Value::Null).unwrap();
        let f = runaway.history(bars, &[], false).unwrap_err();
        assert_eq!(
            (f.kind, f.message.as_str(), f.at, f.line),
            (
                FaultKind::Budget,
                "ran past its budget (25,000 fuel a bar over 10 bars). Heavier per-bar work is a Python plugin with a layer",
                Some(bars[3].time),
                None
            )
        );
        assert_eq!(
            f.to_string(),
            format!(
                "ran past its budget (25,000 fuel a bar over 10 bars) at {}. Heavier per-bar work is a Python plugin with a layer",
                crate::lane::utc(bars[3].time)
            )
        );

        let mut sibling = bound(&d, &json!({"from": 1000})).unwrap();
        runaway.history(&bars[..3], &[], false).unwrap();
        sibling.history(&bars[..3], &[], false).unwrap();
        let f = runaway.step(&bars[3], &[], true).unwrap_err();
        assert_eq!(
            (f.kind, f.message.as_str(), f.at),
            (
                FaultKind::Budget,
                "ran past its budget (134,000,000 fuel on one bar)",
                Some(bars[3].time)
            )
        );
        assert_eq!(runaway.step(&bars[4], &[], true).unwrap_err(), f);
        for b in &bars[3..] {
            assert_eq!(sibling.step(b, &[], true).unwrap().values, [b.close]);
        }
    }

    /// A bar whose phase the kernel does not know reads -1, in a history and on a live step.
    #[test]
    fn an_unknown_phase_reads_minus_one_in_a_history_and_on_a_step() {
        let source = script(
            "out: Plot,",
            "S { out: d.plot(\"out\", Kind::Line) }",
            "out.set(self.out, f64::from(bar.phase));",
        );
        let mut i = instance(&source);
        let mut bars = fixture()[..3].to_vec();
        bars[1].phase = f64::NAN;
        bars[2].phase = 0.0;
        let first = bars[0].phase;
        let batch = i.history(&bars, &[], false).unwrap();
        assert_eq!(batch.values, [[first, -1.0, 0.0]]);
        let unknown = Bar {
            phase: f64::NAN,
            ..bars[2]
        };
        assert_eq!(i.step(&unknown, &[], true).unwrap().values, [-1.0]);
        assert_eq!(i.step(&bars[2], &[], true).unwrap().values, [0.0]);
    }

    /// A panic drops the instance's store: every call answers its fault until a history, which runs from
    /// `setup` again; a sibling of the same definition steps on throughout.
    #[test]
    fn a_faulted_instance_answers_its_fault_until_the_next_history_which_runs() {
        let d = def(&plain("if bar.phase == 7 { panic!(\"seven\"); }"))
            .unwrap_or_else(|d| panic!("{d:?}"));
        let bars = &fixture()[..10];
        let mut i = bound(&d, &Value::Null).unwrap();
        let mut sibling = bound(&d, &Value::Null).unwrap();
        i.history(&bars[..3], &[], false).unwrap();
        sibling.history(&bars[..3], &[], false).unwrap();
        let seven = Bar {
            phase: 7.0,
            ..bars[3]
        };
        let f = i.step(&seven, &[], true).unwrap_err();
        assert_eq!(
            (f.kind, f.message.as_str(), f.at),
            (FaultKind::Threw, "seven", Some(bars[3].time))
        );
        assert_eq!(i.step(&bars[3], &[], true).unwrap_err(), f);
        assert_eq!(i.logs().unwrap_err(), f);
        for b in &bars[3..] {
            assert_eq!(sibling.step(b, &[], true).unwrap().values, [b.close]);
        }
        let batch = i.history(bars, &[], false).unwrap();
        assert_eq!(batch.values[0][9], bars[9].close);
        assert_eq!(i.step(&bars[9], &[], true).unwrap().values, [bars[9].close]);
    }

    #[test]
    fn allocating_past_the_cap_is_a_memory_fault_on_a_close_and_a_forming_bar() {
        let hoard = script(
            "out: Plot,\n    kept: Vec<Vec<f64>>,",
            "S { out: d.plot(\"out\", Kind::Line), kept: Vec::new() }",
            "if ctx.closed && ctx.index == 2 {\n            loop { self.kept.push(vec![0.0; 1000]); }\n        }\n        // 4 MB: with what the last close holds, past the cap.\n        if !ctx.closed { self.kept.push(vec![0.0; 500_000]); }\n        out.set(self.out, bar.close);",
        );
        let bars = &fixture()[..5];
        let mut i = instance(&hoard);
        let f = i.history(bars, &[], false).unwrap_err();
        assert_eq!(
            (f.kind, f.message.as_str(), f.at),
            (FaultKind::Memory, MEMORY, Some(bars[2].time))
        );
        i.history(&bars[..2], &[], false).unwrap();
        let f = i.step(&tick(&bars[2], 0), &[], false).unwrap_err();
        assert_eq!(
            (f.kind, f.message.as_str(), f.at),
            (FaultKind::Memory, MEMORY, Some(bars[2].time))
        );
    }

    #[test]
    fn an_index_out_of_bounds_is_a_fault_at_the_authors_line() {
        let source = plain("let a = vec![0.0; 2];\n        out.set(self.out, a[ctx.index + 2]);");
        // rustc places an index's panic at its brackets.
        let (line, column) = place(&source, "[ctx.index + 2]");
        let bars = &fixture()[..5];
        let f = instance(&source).history(bars, &[], false).unwrap_err();
        assert_eq!(
            (f.kind, f.message.as_str(), f.at, f.line, f.column),
            (
                FaultKind::Threw,
                "index out of bounds: the len is 2 but the index is 2",
                Some(bars[0].time),
                Some(line),
                Some(column)
            )
        );
    }

    /// A trap that is no panic names the trap, and no line.
    #[test]
    fn a_trap_without_a_panic_is_a_fault_named_by_its_trap() {
        let unreachable = plain("if bar.close > 0.0 { core::arch::wasm32::unreachable(); }");
        let recursion = script(
            "out: Plot,",
            "S { out: d.plot(\"out\", Kind::Line) }",
            "fn deep(n: f64, s: &mut [f64; 64]) -> f64 {\n            s[0] = n;\n            if n > 1e12 { n } else { deep(n + 1.0, &mut [n; 64]) + core::hint::black_box(s)[63] }\n        }\n        out.set(self.out, deep(bar.close, &mut [0.0; 64]));",
        );
        let bars = &fixture()[..5];
        for (source, message) in [
            (
                unreachable,
                "wasm trap: wasm `unreachable` instruction executed",
            ),
            (recursion, "wasm trap: "),
        ] {
            let f = instance(&source).history(bars, &[], false).unwrap_err();
            assert!(f.message.starts_with(message), "{f:?}");
            assert_eq!(
                (f.kind, f.at, f.line, f.column),
                (FaultKind::Threw, Some(bars[0].time), None, None)
            );
        }
    }

    /// Two plots of a NaN of each sign, made at run time.
    #[test]
    fn a_nan_the_author_writes_reads_back_as_f64_nans_bits() {
        let source = script(
            "a: Plot,\n    b: Plot,",
            "S { a: d.plot(\"a\", Kind::Line), b: d.plot(\"b\", Kind::Line) }",
            "let z = bar.close - bar.close;\n        out.set(self.a, z / z);\n        out.set(self.b, -(z / z));",
        );
        let bars = &fixture()[..3];
        let mut i = instance(&source);
        let batch = i.history(bars, &[], false).unwrap();
        let row = i.step(&bars[2], &[], true).unwrap();
        for v in batch.values.iter().flatten().chain(&row.values) {
            assert_eq!(v.to_bits(), f64::NAN.to_bits());
        }
    }

    /// A module of one function `body` builds, its type `() -> ()`, importing `import` when given.
    fn module(
        import: Option<(&str, &str)>,
        body: impl FnOnce(&mut wasm_encoder::InstructionSink),
    ) -> Vec<u8> {
        use wasm_encoder::*;
        let mut module = wasm_encoder::Module::new();
        let mut types = TypeSection::new();
        types.ty().function([], []);
        module.section(&types);
        if let Some((m, n)) = import {
            let mut imports = ImportSection::new();
            imports.import(m, n, EntityType::Function(0));
            module.section(&imports);
        }
        let mut funcs = FunctionSection::new();
        funcs.function(0);
        module.section(&funcs);
        let mut code = CodeSection::new();
        let mut f = Function::new([]);
        body(&mut f.instructions());
        f.instructions().end();
        code.function(&f);
        module.section(&code);
        module.finish()
    }

    #[test]
    fn a_module_importing_a_function_is_refused_naming_it() {
        let d = Def::new(&module(Some(("env", "clock")), |_| {}))
            .err()
            .expect("an import is refused");
        assert_eq!(
            d,
            [Diagnostic {
                line: 0,
                column: 0,
                message: "env.clock: an indicator imports nothing".into()
            }]
        );
    }

    #[test]
    fn a_module_of_two_memories_is_refused() {
        use wasm_encoder::{MemorySection, MemoryType};
        let mut memories = MemorySection::new();
        for _ in 0..2 {
            memories.memory(MemoryType {
                minimum: 1,
                maximum: None,
                memory64: false,
                shared: false,
                page_size_log2: None,
            });
        }
        let mut wasm = wasm_encoder::Module::new();
        wasm.section(&memories);
        let d = compiled(&wasm.finish()).expect_err("two memories are refused");
        assert!(d[0].message.contains("multiple memories"), "{d:?}");
    }

    #[test]
    fn a_relaxed_simd_module_is_refused() {
        let wasm = module(None, |f| {
            f.v128_const(0)
                .v128_const(0)
                .v128_const(0)
                .f32x4_relaxed_madd()
                .drop();
        });
        wasmtime::Module::new(&Engine::default(), &wasm).expect("the default engine takes it");
        let d = Def::new(&wasm).err().expect("relaxed SIMD is refused");
        assert!(d[0].message.contains("relaxed SIMD"), "{d:?}");
        assert_eq!((d.len(), d[0].line), (1, 0));
    }

    /// A module of one function of `locals` i32s that `body` builds, and a custom section of `pad` bytes.
    fn shaped_module(
        locals: u32,
        pad: usize,
        body: impl FnOnce(&mut wasm_encoder::InstructionSink),
    ) -> Vec<u8> {
        use wasm_encoder::*;
        let mut module = wasm_encoder::Module::new();
        let mut types = TypeSection::new();
        types.ty().function([], []);
        let mut funcs = FunctionSection::new();
        funcs.function(0);
        let mut code = CodeSection::new();
        let mut f = Function::new([(locals, ValType::I32)]);
        body(&mut f.instructions());
        f.instructions().end();
        code.function(&f);
        let padding = vec![0; pad];
        module.section(&types).section(&funcs).section(&code);
        if pad > 0 {
            module.section(&CustomSection {
                name: "pad".into(),
                data: padding.into(),
            });
        }
        module.finish()
    }

    /// Past a cap is refused with its sentence; at it, wasmtime compiles the module.
    fn capped(past: Vec<u8>, at: Vec<u8>, sentence: &str) {
        let d = Def::new(&past).err().expect("past the cap is refused");
        assert_eq!(
            (d.len(), d[0].line, d[0].message.as_str()),
            (1, 0, sentence)
        );
        compiled(&at).expect("at the cap compiles");
    }

    #[test]
    fn a_module_past_2_mib_is_refused() {
        let base = shaped_module(0, 0, |_| {}).len();
        // A custom section's header at this size: its id, its size (3), and its name (4).
        let at = shaped_module(0, MODULE_CAP - base - 8, |_| {});
        assert_eq!(at.len(), MODULE_CAP);
        let past = shaped_module(0, MODULE_CAP - base - 7, |_| {});
        capped(past, at, "taji: the module: 2097153 bytes, past 2097152");
    }

    #[test]
    fn a_function_body_past_256_kib_is_refused() {
        // A body's bytes: its one locals declaration (3), the nops, and `end`.
        let nops = |n: usize| {
            shaped_module(1, 0, move |f| {
                for _ in 0..n {
                    f.nop();
                }
            })
        };
        capped(
            nops(BODY_CAP - 3),
            nops(BODY_CAP - 4),
            "taji: the module: a function body of 262145 bytes, past 262144",
        );
    }

    #[test]
    fn a_br_table_past_4096_targets_is_refused() {
        let table = |n: usize| {
            shaped_module(0, 0, move |f| {
                f.block(wasm_encoder::BlockType::Empty)
                    .i32_const(0)
                    .br_table(vec![0; n], 0)
                    .end();
            })
        };
        capped(
            table(4097),
            table(4096),
            "taji: the module: a br_table of 4097 targets, past 4096",
        );
    }

    #[test]
    fn a_function_past_50000_locals_is_refused() {
        capped(
            shaped_module(50_001, 0, |_| {}),
            shaped_module(50_000, 0, |_| {}),
            "taji: the module: a function of 50001 locals, past 50000",
        );
    }

    /// A module with the shim's exports, each answering a sound value but `lie`, which answers `value`; a
    /// lying export with no answer traps.
    pub(crate) fn liar(lie: &str, value: i64) -> Vec<u8> {
        use wasm_encoder::ValType::{F64, I32, I64};
        use wasm_encoder::*;
        let json = [
            r#"{"name":"Liar","pane":"own","inputs":[],"plots":[["out",{"kind":"line"}]]}"#,
            "[]",
            r#"{"inputs":[],"plots":[]}"#,
        ];
        let mut packed = vec![];
        let mut data = vec![];
        for j in json {
            packed.push(((4096 + data.len() as i64) << 32) | j.len() as i64);
            data.extend_from_slice(j.as_bytes());
        }
        /// A name, its params, and its result's type and sound value.
        type Export = (&'static str, &'static [ValType], Option<(ValType, i64)>);
        let exports: [Export; 25] = [
            ("__abi", &[], Some((I32, 1))),
            ("__panic", &[], Some((I64, 0))),
            ("__index", &[], Some((I32, 0))),
            ("__scratch", &[], Some((I32, 0))),
            ("__bind_num", &[I32, F64], None),
            ("__bind_str", &[I32, I32], None),
            ("__manifest", &[], Some((I64, packed[0]))),
            ("__slot", &[I32; 3], None),
            ("__place", &[I32; 3], None),
            ("__column", &[I32; 4], None),
            ("__sym_num", &[I32, F64], None),
            ("__sym_str", &[I32, I32], None),
            ("__setup", &[], None),
            ("__row", &[I32], Some((I32, 1024))),
            ("__pool", &[I32], Some((I32, 1536))),
            ("__bars", &[I32], Some((I32, 8192))),
            ("__rows", &[I32], Some((I32, 1024))),
            ("__results", &[], Some((I32, 2048))),
            ("__history", &[I32, I32], None),
            (
                "__step",
                &[F64, F64, F64, F64, F64, F64, F64, I32, I32],
                Some((I32, 1)),
            ),
            ("__outs", &[], Some((I32, 2048))),
            ("__drawings", &[], Some((I64, 0))),
            ("__logs", &[], Some((I64, packed[1]))),
            ("__repaints", &[], Some((I32, 0))),
            ("__unused", &[], Some((I64, packed[2]))),
        ];
        let (mut types, mut funcs, mut code, mut names) = (
            TypeSection::new(),
            FunctionSection::new(),
            CodeSection::new(),
            ExportSection::new(),
        );
        for (k, (name, params, result)) in exports.into_iter().enumerate() {
            let k = k as u32;
            types
                .ty()
                .function(params.iter().copied(), result.map(|r| r.0));
            funcs.function(k);
            names.export(name, ExportKind::Func, k);
            let mut f = Function::new([]);
            let mut sink = f.instructions();
            match result {
                Some((I32, v)) => sink.i32_const(if name == lie { value } else { v } as i32),
                Some((_, v)) => sink.i64_const(if name == lie { value } else { v }),
                None if name == lie => sink.unreachable(),
                None => &mut sink,
            };
            sink.end();
            code.function(&f);
        }
        names.export("memory", ExportKind::Memory, 0);
        let mut memory = MemorySection::new();
        memory.memory(MemoryType {
            minimum: 1,
            maximum: Some(1),
            memory64: false,
            shared: false,
            page_size_log2: None,
        });
        let mut segments = DataSection::new();
        segments.active(0, &ConstExpr::i32_const(4096), data);
        let mut module = wasm_encoder::Module::new();
        module
            .section(&types)
            .section(&funcs)
            .section(&memory)
            .section(&names)
            .section(&code)
            .section(&segments);
        module.finish()
    }

    /// Defines, binds and runs `wasm` through every read; the first fault's message.
    fn run_all(wasm: Vec<u8>) -> Result<(), String> {
        let d = Def::new(&wasm).map_err(|d| d[0].message.clone())?;
        let bars = &fixture()[..3];
        let mut i = bound(&d, &Value::Null).map_err(|f| f.message)?;
        i.history(bars, &[], false).map_err(|f| f.message)?;
        i.step(&bars[2], &[], true).map_err(|f| f.message)?;
        i.logs().map_err(|f| f.message)?;
        i.unused().map_err(|f| f.message)?;
        Ok(())
    }

    #[test]
    fn a_module_answering_past_its_memory_is_a_fault_not_a_panic() {
        assert_eq!(run_all(liar("", 0)), Ok(()));
        let past = 1_i64 << 48 | 8;
        for (lie, value) in [
            ("__manifest", past),
            ("__scratch", -1),
            ("__row", -1),
            ("__pool", -1),
            ("__bars", -1),
            ("__rows", -1),
            ("__results", -8),
            ("__outs", -8),
            ("__drawings", past),
            ("__logs", past),
            ("__unused", past),
        ] {
            let message = run_all(liar(lie, value)).unwrap_err();
            assert!(message.contains("past its memory"), "{lie}: {message}");
        }
        assert_eq!(
            run_all(liar("__logs", 2 << 20)).unwrap_err(),
            "logs: past 1 MiB"
        );
        assert_eq!(
            run_all(liar("__abi", 2)).unwrap_err(),
            "taji: the module's ABI is 2, this kernel's 1"
        );
        for lie in ["__history", "__setup"] {
            let message = run_all(liar(lie, 0)).unwrap_err();
            assert!(message.starts_with("wasm trap: "), "{lie}: {message}");
        }
    }
}
