//! A strategy module run in the kernel (A2 decision 3): its own engine, never the indicator lane's, metered by
//! fuel at wasmtime's per-operator costs ([`COST_TABLE`]) and by an epoch deadline, NaNs canonical, memory
//! capped at 64 MiB. A module passes the lane's shape caps before it compiles and a native-size cap after;
//! nothing is cached, so an armed module compiles from its snapshot's bytes. The ABI is `taji-strategy-abi`'s.

use std::sync::LazyLock;
use std::time::Duration;

use crate::wasm::JSON_CAP;
use taji_strategy_abi::{Batch, Turn, decode, encode};
use wasmtime::{Config, Engine, Instance, Memory, Module, ResourceLimiter, Store, Trap, TypedFunc};

/// One batch's fuel.
pub const FUEL: u64 = 50_000_000;
/// One batch's epoch deadline, in ticks of [`TICK`].
pub const DEADLINE: u64 = 20;
const TICK: Duration = Duration::from_millis(10);
/// Whose per-operator fuel costs [`FUEL`] counts, which a log records beside it.
pub const COST_TABLE: &str = "wasmtime 51.0.1";
const MEMORY_CAP: usize = 64 << 20;
const NATIVE_CAP: usize = 16 << 20;
/// Bounds a hand-built module's table, as the lane's does.
const TABLE_CAP: usize = 1 << 16;
const EXPORTS: [&str; 4] = ["abi_1_0", "alloc", "on_batch", "memory"];
/// A fault's detail, clipped, as it may quote what the module answered.
const DETAIL_CAP: usize = 200;

/// The strategy engine, and the one thread that ticks its epoch.
fn engine() -> &'static Engine {
    static ENGINE: LazyLock<Engine> = LazyLock::new(|| {
        let mut config = Config::new();
        config
            .consume_fuel(true)
            .epoch_interruption(true)
            .cranelift_nan_canonicalization(true)
            .wasm_relaxed_simd(false)
            .wasm_memory64(false)
            .wasm_multi_memory(false)
            .wasm_features(wasmtime::WasmFeatures::FUNCTION_REFERENCES, false)
            .wasm_gc(false)
            .wasm_tail_call(false);
        let engine = Engine::new(&config).expect("the strategy engine");
        let ticked = engine.clone();
        std::thread::Builder::new()
            .name("taji-strategy-epoch".into())
            .spawn(move || {
                loop {
                    std::thread::sleep(TICK);
                    ticked.increment_epoch();
                }
            })
            .expect("the strategy epoch thread");
        engine
    });
    &ENGINE
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FaultKind {
    /// Refused before it ran: unreadable, past a shape cap, or its native code past 16 MiB.
    Module,
    Import,
    /// An export of the ABI missing or of the wrong type.
    Export,
    Memory,
    Fuel,
    Epoch,
    Trap,
    /// A pointer or length it answered lies past its memory.
    Pointer,
    Json,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fault {
    pub kind: FaultKind,
    pub detail: String,
}

impl Fault {
    fn new(kind: FaultKind, detail: impl Into<String>) -> Fault {
        Fault {
            kind,
            detail: detail.into().chars().take(DETAIL_CAP).collect(),
        }
    }
}

#[derive(Default)]
struct Limits {
    memory_hit: bool,
}

impl ResourceLimiter for Limits {
    fn memory_growing(
        &mut self,
        _current: usize,
        desired: usize,
        _maximum: Option<usize>,
    ) -> wasmtime::Result<bool> {
        self.memory_hit = desired > MEMORY_CAP;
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

/// One instance of a strategy module, in its own store, run on the caller's thread.
pub struct Strategy {
    store: Store<Limits>,
    memory: Memory,
    alloc: TypedFunc<u32, u32>,
    on_batch: TypedFunc<(u32, u32), u32>,
    /// The first fault's kind: past it the instance's memory is whatever the fault left.
    faulted: Option<FaultKind>,
}

impl Strategy {
    /// `bytes` compiled and instantiated, once it imports nothing and exports the ABI's three functions and
    /// its memory.
    pub fn new(bytes: &[u8]) -> Result<Strategy, Fault> {
        taji_types::stage::heavy("a wasm compile");
        crate::wasm::shaped(bytes)
            .map_err(|past| Fault::new(FaultKind::Module, format!("the module: {past}")))?;
        let module = Module::new(engine(), bytes)
            .map_err(|e| Fault::new(FaultKind::Module, format!("the module: {e:#}")))?;
        let image = module.image_range();
        let native = image.end.addr() - image.start.addr();
        if native > NATIVE_CAP {
            return Err(Fault::new(
                FaultKind::Module,
                format!("the module's native code: {native} bytes, past {NATIVE_CAP}"),
            ));
        }
        if let Some(import) = module.imports().next() {
            return Err(Fault::new(
                FaultKind::Import,
                format!(
                    "{}.{}: a strategy imports nothing",
                    import.module(),
                    import.name()
                ),
            ));
        }
        if let Some(name) = EXPORTS.iter().find(|n| module.get_export(n).is_none()) {
            return Err(Fault::new(
                FaultKind::Export,
                format!("the module exports no `{name}`"),
            ));
        }
        let mut store = Store::new(engine(), Limits::default());
        store.limiter(|limits| limits);
        metered(&mut store)?;
        let instance = Instance::new(&mut store, &module, &[]).map_err(|e| guest(&store, &e))?;
        let export = |e: wasmtime::Error| Fault::new(FaultKind::Export, format!("{e:#}"));
        instance
            .get_typed_func::<(), ()>(&mut store, "abi_1_0")
            .map_err(export)?;
        Ok(Strategy {
            memory: instance
                .get_memory(&mut store, "memory")
                .ok_or_else(|| Fault::new(FaultKind::Export, "`memory` is not a memory"))?,
            alloc: instance
                .get_typed_func(&mut store, "alloc")
                .map_err(export)?,
            on_batch: instance
                .get_typed_func(&mut store, "on_batch")
                .map_err(export)?,
            store,
            faulted: None,
        })
    }

    /// `batch` handed to `on_batch` on [`FUEL`] and [`DEADLINE`], and the turn it answers; after a fault, that
    /// fault's kind again. Fuel is the deterministic bound: an `Epoch` fault rides the clock and the machine's
    /// load, so it does not replay.
    pub fn turn(&mut self, batch: &Batch) -> Result<Turn, Fault> {
        if let Some(kind) = self.faulted {
            return Err(Fault::new(kind, "faulted on an earlier batch"));
        }
        self.run(batch).inspect_err(|f| self.faulted = Some(f.kind))
    }

    fn run(&mut self, batch: &Batch) -> Result<Turn, Fault> {
        let json =
            encode(batch).map_err(|e| Fault::new(FaultKind::Json, format!("the batch: {e}")))?;
        let len = u32::try_from(json.len())
            .map_err(|_| Fault::new(FaultKind::Memory, "the batch is past 4 GiB"))?;
        metered(&mut self.store)?;
        let at = self.alloc.call(&mut self.store, len);
        let at = at.map_err(|e| guest(&self.store, &e))?;
        self.memory
            .write(&mut self.store, at as usize, &json)
            .map_err(|_| past(at, len))?;
        let at = self.on_batch.call(&mut self.store, (at, len));
        let at = at.map_err(|e| guest(&self.store, &e))?;
        let memory = self.memory.data(&self.store);
        let mut head = [0; 4];
        head.copy_from_slice(
            memory
                .get(at as usize..at as usize + 4)
                .ok_or_else(|| past(at, 4))?,
        );
        let n = u32::from_le_bytes(head);
        if n as usize > JSON_CAP {
            return Err(Fault::new(
                FaultKind::Json,
                format!("the turn: {n} bytes, past {JSON_CAP}"),
            ));
        }
        let body = (at as usize + 4)
            .checked_add(n as usize)
            .and_then(|end| memory.get(at as usize + 4..end))
            .ok_or_else(|| past(at, n))?;
        decode(body).map_err(|e| Fault::new(FaultKind::Json, format!("the turn: {e}")))
    }
}

/// A fresh batch's fuel and deadline.
fn metered(store: &mut Store<Limits>) -> Result<(), Fault> {
    store.data_mut().memory_hit = false;
    store
        .set_fuel(FUEL)
        .map_err(|e| Fault::new(FaultKind::Trap, format!("taji: {e:#}")))?;
    store.set_epoch_deadline(DEADLINE);
    Ok(())
}

/// Fuel or the deadline run out; else, once this call was refused a growth past the cap, memory; else the trap.
fn guest(store: &Store<Limits>, e: &wasmtime::Error) -> Fault {
    let trap = e.downcast_ref::<Trap>();
    if store.data().memory_hit && !matches!(trap, Some(Trap::OutOfFuel | Trap::Interrupt)) {
        return Fault::new(FaultKind::Memory, "memory past 64 MiB");
    }
    match trap {
        Some(Trap::OutOfFuel) => Fault::new(
            FaultKind::Fuel,
            format!("ran past its fuel ({FUEL} on one batch)"),
        ),
        Some(Trap::Interrupt) => Fault::new(
            FaultKind::Epoch,
            format!(
                "ran past its deadline ({} ms on one batch)",
                DEADLINE * TICK.as_millis() as u64
            ),
        ),
        // `e`'s own message is the backtrace wasmtime wraps a trap in.
        Some(t) => Fault::new(FaultKind::Trap, t.to_string()),
        None => Fault::new(FaultKind::Trap, format!("{e:#}")),
    }
}

fn past(at: u32, len: u32) -> Fault {
    Fault::new(
        FaultKind::Pointer,
        format!("the module answered {len} bytes at {at}, past its memory"),
    )
}

#[cfg(test)]
mod heavy_tests {
    use taji_strategy_abi::{Event, Facts, Position};
    use wasm_encoder::{
        CodeSection, ConstExpr, DataSection, EntityType, ExportKind, ExportSection, Function,
        FunctionSection, ImportSection, InstructionSink, MemArg, MemorySection, MemoryType,
        TypeSection, ValType,
    };

    use super::*;

    /// A module laid by `Guest`, each field naming one way it differs from the ABI's.
    struct Guest<'a> {
        import: bool,
        two_memories: bool,
        on_batch: bool,
        pages: u64,
        data: &'a [u8],
        body: &'a dyn Fn(&mut InstructionSink),
    }

    const ECHO: &dyn Fn(&mut InstructionSink) = &|f| {
        let word = MemArg {
            offset: 0,
            align: 2,
            target: wasm_encoder::MemArgTarget::Memory(0),
            ordering: None,
        };
        f.local_get(0)
            .i32_const(4)
            .i32_sub()
            .local_get(1)
            .i32_store(word)
            .local_get(0)
            .i32_const(4)
            .i32_sub();
    };

    impl Default for Guest<'_> {
        /// `on_batch` hands the batch back behind its length, so the turn reads its `save`.
        fn default() -> Self {
            Guest {
                import: false,
                two_memories: false,
                on_batch: true,
                pages: 1,
                data: &[],
                body: ECHO,
            }
        }
    }

    impl Guest<'_> {
        fn wasm(&self) -> Vec<u8> {
            let mut module = wasm_encoder::Module::new();
            let mut types = TypeSection::new();
            types.ty().function([], []);
            types.ty().function([ValType::I32], [ValType::I32]);
            types
                .ty()
                .function([ValType::I32, ValType::I32], [ValType::I32]);
            module.section(&types);
            let base = u32::from(self.import);
            if self.import {
                let mut imports = ImportSection::new();
                imports.import("env", "clock", EntityType::Function(0));
                module.section(&imports);
            }
            let mut funcs = FunctionSection::new();
            funcs.function(0).function(1).function(2);
            module.section(&funcs);
            let mut memories = MemorySection::new();
            for _ in 0..1 + u32::from(self.two_memories) {
                memories.memory(MemoryType {
                    minimum: self.pages,
                    maximum: None,
                    memory64: false,
                    shared: false,
                    page_size_log2: None,
                });
            }
            module.section(&memories);
            let mut exports = ExportSection::new();
            exports
                .export("abi_1_0", ExportKind::Func, base)
                .export("alloc", ExportKind::Func, base + 1)
                .export("memory", ExportKind::Memory, 0);
            if self.on_batch {
                exports.export("on_batch", ExportKind::Func, base + 2);
            }
            module.section(&exports);
            let mut code = CodeSection::new();
            let mut abi = Function::new([]);
            abi.instructions().end();
            let mut alloc = Function::new([]);
            alloc.instructions().i32_const(1024).end();
            let mut on_batch = Function::new([]);
            (self.body)(&mut on_batch.instructions());
            on_batch.instructions().end();
            code.function(&abi).function(&alloc).function(&on_batch);
            module.section(&code);
            if !self.data.is_empty() {
                let mut data = DataSection::new();
                data.active(0, &ConstExpr::i32_const(0), self.data.iter().copied());
                module.section(&data);
            }
            module.finish()
        }

        fn fault_at_new(&self) -> Fault {
            Strategy::new(&self.wasm())
                .err()
                .expect("the module is refused")
        }

        fn fault_at_turn(&self) -> Fault {
            Strategy::new(&self.wasm())
                .unwrap()
                .turn(&Batch::default())
                .expect_err("the turn faults")
        }
    }

    #[test]
    fn a_batch_reaches_the_module_and_its_answer_is_the_turn() {
        let mut s = Strategy::new(&Guest::default().wasm()).unwrap();
        for seq in 0..2 {
            let batch = Batch {
                seq,
                now_ms: 1_700_000_000_000,
                seed: 9,
                events: vec![Event::Fired {
                    trigger: 0,
                    symbol: "SPY".into(),
                    t_ms: 1,
                    close: 501.37,
                }],
                facts: Facts {
                    position: vec![Position {
                        symbol: "SPY".into(),
                        qty: 1.0,
                        avg: 500.0,
                    }],
                    open: vec![3],
                },
                save: Some(vec![0, 255, seq as u8]),
            };
            let turn = s.turn(&batch).unwrap();
            assert_eq!(
                turn,
                Turn {
                    save: batch.save,
                    ..Turn::default()
                }
            );
        }
    }

    #[test]
    fn a_trap_is_a_trap_fault() {
        let fault = Guest {
            body: &|f| {
                f.unreachable();
            },
            ..Guest::default()
        }
        .fault_at_turn();
        assert_eq!(fault.kind, FaultKind::Trap, "{fault:?}");
    }

    #[test]
    fn a_loop_past_its_fuel_is_a_fuel_fault() {
        // A thousand operators an iteration, so the fuel runs out in microseconds, long before the deadline.
        let fault = Guest {
            body: &|f| {
                f.loop_(wasm_encoder::BlockType::Empty);
                for _ in 0..1000 {
                    f.i32_const(0).drop();
                }
                f.br(0).end().unreachable();
            },
            ..Guest::default()
        }
        .fault_at_turn();
        assert_eq!(
            fault,
            Fault::new(FaultKind::Fuel, "ran past its fuel (50000000 on one batch)")
        );
    }

    #[test]
    fn a_refused_growth_the_module_survives_then_a_loop_past_its_fuel_is_a_fuel_fault() {
        let fault = Guest {
            body: &|f| {
                f.i32_const((MEMORY_CAP >> 16) as i32)
                    .memory_grow(0)
                    .drop()
                    .loop_(wasm_encoder::BlockType::Empty);
                for _ in 0..1000 {
                    f.i32_const(0).drop();
                }
                f.br(0).end().unreachable();
            },
            ..Guest::default()
        }
        .fault_at_turn();
        assert_eq!(fault.kind, FaultKind::Fuel, "{fault:?}");
    }

    #[test]
    fn a_trap_after_a_refused_growth_is_a_memory_fault() {
        let fault = Guest {
            body: &|f| {
                f.i32_const((MEMORY_CAP >> 16) as i32)
                    .memory_grow(0)
                    .drop()
                    .unreachable();
            },
            ..Guest::default()
        }
        .fault_at_turn();
        assert_eq!(fault, Fault::new(FaultKind::Memory, "memory past 64 MiB"));
    }

    #[test]
    fn after_a_fault_every_turn_is_refused_with_its_kind() {
        let mut s = Strategy::new(
            &Guest {
                body: &|f| {
                    f.unreachable();
                },
                ..Guest::default()
            }
            .wasm(),
        )
        .unwrap();
        assert_eq!(s.turn(&Batch::default()).unwrap_err().kind, FaultKind::Trap);
        assert_eq!(
            s.turn(&Batch::default()).unwrap_err(),
            Fault::new(FaultKind::Trap, "faulted on an earlier batch")
        );
    }

    #[test]
    fn a_module_of_two_memories_is_a_module_fault() {
        let fault = Guest {
            two_memories: true,
            ..Guest::default()
        }
        .fault_at_new();
        assert_eq!(fault.kind, FaultKind::Module, "{fault:?}");
        assert!(fault.detail.contains("multiple memories"), "{fault:?}");
    }

    #[test]
    fn a_loop_past_its_deadline_is_an_epoch_fault() {
        // Every operator costs fuel, a bulk one by the byte, so this loop runs on fuel without end to meet the deadline.
        let mut s = Strategy::new(
            &Guest {
                body: &|f| {
                    f.loop_(wasm_encoder::BlockType::Empty)
                        .br(0)
                        .end()
                        .unreachable();
                },
                ..Guest::default()
            }
            .wasm(),
        )
        .unwrap();
        metered(&mut s.store).unwrap();
        s.store.set_fuel(u64::MAX).unwrap();
        let e = s.on_batch.call(&mut s.store, (1024, 0)).unwrap_err();
        assert_eq!(
            guest(&s.store, &e),
            Fault::new(
                FaultKind::Epoch,
                "ran past its deadline (200 ms on one batch)"
            )
        );
    }

    #[test]
    fn a_module_importing_a_function_is_an_import_fault() {
        let fault = Guest {
            import: true,
            ..Guest::default()
        }
        .fault_at_new();
        assert_eq!(
            fault,
            Fault::new(FaultKind::Import, "env.clock: a strategy imports nothing")
        );
    }

    #[test]
    fn a_module_without_on_batch_is_an_export_fault() {
        let fault = Guest {
            on_batch: false,
            ..Guest::default()
        }
        .fault_at_new();
        assert_eq!(
            fault,
            Fault::new(FaultKind::Export, "the module exports no `on_batch`")
        );
    }

    #[test]
    fn a_memory_past_64_mib_is_a_memory_fault() {
        let fault = Guest {
            pages: (MEMORY_CAP >> 16) as u64 + 1,
            ..Guest::default()
        }
        .fault_at_new();
        assert_eq!(fault, Fault::new(FaultKind::Memory, "memory past 64 MiB"));
    }

    #[test]
    fn an_answer_that_is_not_a_turn_is_a_json_fault() {
        let fault = Guest {
            data: b"\x03\0\0\0no!",
            body: &|f| {
                f.i32_const(0);
            },
            ..Guest::default()
        }
        .fault_at_turn();
        assert_eq!(fault.kind, FaultKind::Json, "{fault:?}");
    }

    #[test]
    fn a_length_past_1_mib_is_a_json_fault_before_any_read() {
        let fault = Guest {
            data: &(JSON_CAP as u32 + 1).to_le_bytes(),
            body: &|f| {
                f.i32_const(0);
            },
            ..Guest::default()
        }
        .fault_at_turn();
        assert_eq!(
            fault,
            Fault::new(FaultKind::Json, "the turn: 1048577 bytes, past 1048576")
        );
    }

    #[test]
    fn a_fault_quoting_a_long_answer_is_clipped() {
        // Below 1024, where `alloc` lays the batch.
        let mut data = vec![0; 4];
        data.extend(br#"{"acts":""#);
        data.extend([b'x'; 900]);
        data.extend(br#""}"#);
        let n = (data.len() - 4) as u32;
        data[..4].copy_from_slice(&n.to_le_bytes());
        let fault = Guest {
            data: &data,
            body: &|f| {
                f.i32_const(0);
            },
            ..Guest::default()
        }
        .fault_at_turn();
        assert_eq!(fault.kind, FaultKind::Json, "{fault:?}");
        assert_eq!(fault.detail.chars().count(), DETAIL_CAP, "{fault:?}");
    }

    #[test]
    fn a_length_past_memory_is_a_pointer_fault() {
        let fault = Guest {
            data: &(1_u32 << 16).to_le_bytes(),
            body: &|f| {
                f.i32_const(0);
            },
            ..Guest::default()
        }
        .fault_at_turn();
        assert_eq!(fault.kind, FaultKind::Pointer, "{fault:?}");
    }

    #[test]
    fn the_cost_table_names_the_locked_wasmtime() {
        let lock = include_str!("../../../../Cargo.lock");
        let version = lock
            .split("[[package]]")
            .find(|p| p.contains("\nname = \"wasmtime\"\n"))
            .and_then(|p| p.lines().find_map(|l| l.strip_prefix("version = ")))
            .unwrap()
            .trim_matches('"');
        assert_eq!(COST_TABLE, format!("wasmtime {version}"));
    }
}
