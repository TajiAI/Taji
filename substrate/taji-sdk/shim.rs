//! A written indicator's module: Taji's code, compiled per write as the
//! `cdylib` against the author's rlib (crate `indicator`, whose
//! `taji::export!` names `__TajiIndicator`) and the SDK. The only
//! `unsafe` a module holds is here. It imports nothing; every export forwards
//! to the SDK's `taji::rt::Run`, one per instance.
//!
//! The host binds inputs by name (`__bind_num`, `__bind_str`) before
//! `__manifest` and `__setup`, places each plot's and fill's columns with
//! `__slot`, each fed input's and `data` entry's feed columns with `__place`
//! and each product column and event field with `__column`, gives the
//! symbol with `__sym_num` and `__sym_str`, then runs history chunks
//! (`__bars`, `__rows`, `__pool`, `__history`, `__results`) and live steps
//! (`__row`, `__pool`, `__step`, `__outs`). A string answer is packed
//! `ptr << 32 | len`. A panic records `__panic`'s JSON and traps; after a
//! trap in a history, `__index` names the bar.
#![no_std]

use core::cell::UnsafeCell;
use core::fmt::{self, Write};
use core::panic::PanicInfo;

use taji::rt::{self, Run};

type Author = indicator::__TajiIndicator;

#[global_allocator]
static ALLOC: rt::GlobalDlmalloc = rt::GlobalDlmalloc;

struct G<T>(UnsafeCell<T>);
// SAFETY: wasm32-unknown-unknown has no threads: one caller at a time.
unsafe impl<T> Sync for G<T> {}
impl<T> G<T> {
    fn get(&self) -> &mut T {
        // SAFETY: one thread, and no export holds a borrow past its return or calls another.
        unsafe { &mut *self.0.get() }
    }

    fn read(&self) -> &T {
        // SAFETY: as `get`, and no `&mut` from `get` is live while an export reads.
        unsafe { &*self.0.get() }
    }
}

static RUN: G<Option<Run<Author>>> = G(UnsafeCell::new(None));

/// Zeroed, so it lies in no data segment and costs no resident page until the host writes to it.
static SCRATCH: G<[u8; rt::SCRATCH]> = G(UnsafeCell::new([0; rt::SCRATCH]));

const PANIC_CAP: usize = 4096;
/// The message's share of [`PANIC_CAP`]; the file and the rest fit in what is left.
const MESSAGE_CAP: usize = 3072;
static PANIC: G<([u8; PANIC_CAP], usize)> = G(UnsafeCell::new(([0; PANIC_CAP], 0)));

fn run() -> &'static mut Run<Author> {
    RUN.get().get_or_insert_with(Run::default)
}

/// The `len` bytes of the scratch at `from`, as text.
fn named(from: usize, len: i32) -> &'static str {
    rt::scratch_text(SCRATCH.read(), from, len as usize)
}

fn pack(ptr: *const u8, len: usize) -> i64 {
    ((ptr as u32 as i64) << 32) | len as i64
}

fn text(s: &str) -> i64 {
    pack(s.as_ptr(), s.len())
}

struct PanicBuf;
impl Write for PanicBuf {
    fn write_str(&mut self, s: &str) -> fmt::Result {
        let (buf, len) = PANIC.get();
        let end = *len + s.len();
        if end > PANIC_CAP {
            return Err(fmt::Error);
        }
        buf[*len..end].copy_from_slice(s.as_bytes());
        *len = end;
        Ok(())
    }
}

#[panic_handler]
fn on_panic(info: &PanicInfo<'_>) -> ! {
    PANIC.get().1 = 0;
    let at = info.location().map(|l| (l.file(), l.line(), l.column()));
    // The caps keep the JSON within the buffer.
    let _ = rt::panic_json(&mut PanicBuf, &info.message(), at, MESSAGE_CAP);
    core::arch::wasm32::unreachable()
}

#[unsafe(no_mangle)]
pub extern "C" fn __abi() -> u32 {
    rt::ABI
}

/// The last panic's JSON, 0 when none.
#[unsafe(no_mangle)]
pub extern "C" fn __panic() -> i64 {
    let (buf, len) = PANIC.get();
    if *len == 0 {
        0
    } else {
        pack(buf.as_ptr(), *len)
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn __scratch() -> u32 {
    SCRATCH.get().as_mut_ptr() as u32
}

#[unsafe(no_mangle)]
pub extern "C" fn __bind_num(name_len: i32, v: f64) {
    run().bind_num(named(0, name_len), v);
}

#[unsafe(no_mangle)]
pub extern "C" fn __bind_str(name_len: i32, value_len: i32) {
    run().bind_str(named(0, name_len), named(name_len as usize, value_len));
}

#[unsafe(no_mangle)]
pub extern "C" fn __manifest() -> i64 {
    text(run().manifest())
}

#[unsafe(no_mangle)]
pub extern "C" fn __slot(name_len: i32, value: i32, colour: i32) {
    run().slot(named(0, name_len), value, colour);
}

/// `kind` 0: a fed input (source, anchor) at `offset` of the feed row; 1: a `data` entry.
#[unsafe(no_mangle)]
pub extern "C" fn __place(kind: i32, name_len: i32, offset: i32) {
    run().place(kind, named(0, name_len), offset);
}

/// The entry's name is the scratch's first `entry_len` bytes, the column's the `column_len` after it.
#[unsafe(no_mangle)]
pub extern "C" fn __column(entry_len: i32, column_len: i32, kind: i32, index: i32) {
    run().column(
        named(0, entry_len),
        named(entry_len as usize, column_len),
        kind,
        index,
    );
}

#[unsafe(no_mangle)]
pub extern "C" fn __sym_num(key: i32, v: f64) {
    run().sym_num(key, v);
}

#[unsafe(no_mangle)]
pub extern "C" fn __sym_str(key: i32, len: i32) {
    run().sym_str(key, named(0, len));
}

#[unsafe(no_mangle)]
pub extern "C" fn __setup() {
    run().setup();
}

#[unsafe(no_mangle)]
pub extern "C" fn __row(n: i32) -> u32 {
    run().row(n as usize).as_mut_ptr() as u32
}

#[unsafe(no_mangle)]
pub extern "C" fn __pool(n: i32) -> u32 {
    run().pool(n as usize).as_mut_ptr() as u32
}

#[unsafe(no_mangle)]
pub extern "C" fn __bars(n: u32) -> u32 {
    run().bars(n as usize).as_mut_ptr() as u32
}

#[unsafe(no_mangle)]
pub extern "C" fn __rows(n: u32) -> u32 {
    run().rows(n as usize).as_mut_ptr() as u32
}

#[unsafe(no_mangle)]
pub extern "C" fn __results() -> u32 {
    run().results().as_mut_ptr() as u32
}

/// `tail`: 0 the history ends here closed, then commits; 1 it ends here, its
/// last bar a forming step after the commit; 2 it goes on past this chunk.
#[unsafe(no_mangle)]
pub extern "C" fn __history(n: u32, tail: i32) {
    run().history(n as usize, tail);
}

/// `ctx.index` of the bar running or last run: after a trap in `__history`, the bar it trapped on.
#[unsafe(no_mangle)]
pub extern "C" fn __index() -> u32 {
    run().index()
}

#[unsafe(no_mangle)]
pub extern "C" fn __step(
    time: f64,
    open: f64,
    high: f64,
    low: f64,
    close: f64,
    volume: f64,
    date: f64,
    phase: i32,
    flags: i32,
) -> i32 {
    let bar = taji::Bar {
        time: time as i64,
        open,
        high,
        low,
        close,
        volume,
        date,
        phase,
    };
    run().step(&bar, flags)
}

#[unsafe(no_mangle)]
pub extern "C" fn __outs() -> u32 {
    run().outs().as_mut_ptr() as u32
}

/// The drawings JSON, 0 when the last `__step` or history's end left it as answered before.
#[unsafe(no_mangle)]
pub extern "C" fn __drawings() -> i64 {
    run().drawings().map_or(0, text)
}

#[unsafe(no_mangle)]
pub extern "C" fn __logs() -> i64 {
    text(run().logs())
}

#[unsafe(no_mangle)]
pub extern "C" fn __repaints() -> i32 {
    i32::from(run().repaints())
}

#[unsafe(no_mangle)]
pub extern "C" fn __unused() -> i64 {
    text(run().unused())
}
