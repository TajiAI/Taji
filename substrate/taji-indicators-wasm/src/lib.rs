//! The `ta` primitives of `taji-indicators` as wasm32, the exact Rust the
//! built-ins run. An instance holds one script's primitives twice, `working`
//! (every tick) and `committed` (the last close); `inst_commit` and
//! `inst_restore` copy one over the other without allocating. Handles are
//! indices; refusals answer -1, unknown handles NaN.

use std::cell::{Cell, RefCell};
use taji_indicators::stream::{Ema, Rma, Rsi, Sma};
use taji_indicators::ta::{Change, CrossOver, CrossUnder};

enum Prim {
    Sma(Sma),
    Ema(Ema),
    Rma(Rma),
    Rsi(Rsi),
    Change(Change),
    CrossOver(CrossOver),
    CrossUnder(CrossUnder),
}

impl Clone for Prim {
    fn clone(&self) -> Self {
        match self {
            Prim::Sma(p) => Prim::Sma(p.clone()),
            Prim::Ema(p) => Prim::Ema(p.clone()),
            Prim::Rma(p) => Prim::Rma(p.clone()),
            Prim::Rsi(p) => Prim::Rsi(p.clone()),
            Prim::Change(p) => Prim::Change(p.clone()),
            Prim::CrossOver(p) => Prim::CrossOver(p.clone()),
            Prim::CrossUnder(p) => Prim::CrossUnder(p.clone()),
        }
    }

    fn clone_from(&mut self, source: &Self) {
        match (&mut *self, source) {
            (Prim::Sma(a), Prim::Sma(b)) => a.clone_from(b),
            (Prim::Ema(a), Prim::Ema(b)) => a.clone_from(b),
            (Prim::Rma(a), Prim::Rma(b)) => a.clone_from(b),
            (Prim::Rsi(a), Prim::Rsi(b)) => a.clone_from(b),
            (Prim::Change(a), Prim::Change(b)) => a.clone_from(b),
            (Prim::CrossOver(a), Prim::CrossOver(b)) => a.clone_from(b),
            (Prim::CrossUnder(a), Prim::CrossUnder(b)) => a.clone_from(b),
            _ => *self = source.clone(),
        }
    }
}

impl Prim {
    fn next(&mut self, x: f64, y: f64) -> f64 {
        match self {
            Prim::Sma(p) => p.next(x),
            Prim::Ema(p) => p.next(x),
            Prim::Rma(p) => p.next(x),
            Prim::Rsi(p) => p.next(x),
            Prim::Change(p) => p.next(x),
            Prim::CrossOver(p) => f64::from(p.next(x, y)),
            Prim::CrossUnder(p) => f64::from(p.next(x, y)),
        }
    }
}

/// Maximum single primitive length.
const MAX_LENGTH: usize = 100_000;
/// Maximum primitives held by one instance.
const MAX_PRIMS: usize = 4_096;
/// Maximum bytes every instance's primitives hold together: half the module's 64 MiB memory cap (taji-script's
/// build.rs), the rest the allocator's headroom. Reaching the cap traps mid-borrow, which leaves `INSTS` borrowed
/// and every later call trapping, so the budget is the module's, not an instance's.
const MAX_HELD: usize = 32 << 20;

/// What a primitive of `kind` and length `n` holds: its buffered f64s and its slot in a `Vec` that may have doubled,
/// in both copies.
fn held(kind: u32, n: usize) -> usize {
    let floats = match kind {
        0..=2 => n,
        3 => 2 * n,
        4 => n + 1,
        _ => 0,
    };
    2 * (2 * std::mem::size_of::<Prim>() + 8 * floats)
}

#[derive(Default)]
struct Inst {
    working: Vec<Prim>,
    committed: Vec<Prim>,
    held: usize,
}

thread_local! {
    static INSTS: RefCell<Vec<Option<Inst>>> = const { RefCell::new(Vec::new()) };
    static HELD: Cell<usize> = const { Cell::new(0) };
}

fn with_inst<T>(inst: u32, f: impl FnOnce(&mut Inst) -> T) -> Option<T> {
    INSTS.with_borrow_mut(|v| v.get_mut(inst as usize)?.as_mut().map(f))
}

#[unsafe(no_mangle)]
pub extern "C" fn inst_new() -> u32 {
    INSTS.with_borrow_mut(|v| match v.iter().position(Option::is_none) {
        Some(i) => {
            v[i] = Some(Inst::default());
            i as u32
        }
        None => {
            v.push(Some(Inst::default()));
            (v.len() - 1) as u32
        }
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn inst_drop(inst: u32) {
    INSTS.with_borrow_mut(|v| {
        if let Some(i) = v.get_mut(inst as usize).and_then(Option::take) {
            HELD.set(HELD.get() - i.held);
        }
    });
}

/// The instances held: what the lane's leak tests count.
#[unsafe(no_mangle)]
pub extern "C" fn inst_live() -> u32 {
    INSTS.with_borrow(|v| v.iter().flatten().count() as u32)
}

#[unsafe(no_mangle)]
pub extern "C" fn inst_commit(inst: u32) {
    with_inst(inst, |i| {
        for (c, w) in i.committed.iter_mut().zip(&i.working) {
            c.clone_from(w);
        }
    });
}

#[unsafe(no_mangle)]
pub extern "C" fn inst_restore(inst: u32) {
    with_inst(inst, |i| {
        for (w, c) in i.working.iter_mut().zip(&i.committed) {
            w.clone_from(c);
        }
    });
}

/// Kinds 0 `Sma`, 1 `Ema`, 2 `Rma`, 3 `Rsi`, 4 `Change` (length an integer in
/// 1..=100_000), 5 `CrossOver`, 6 `CrossUnder` (length ignored). Refuses with -1
/// once an instance would pass [`MAX_PRIMS`] or the module [`MAX_HELD`].
#[unsafe(no_mangle)]
pub extern "C" fn prim_new(inst: u32, kind: u32, length: f64) -> i32 {
    let n = length as usize;
    let sized = length.fract() == 0.0 && (1.0..=MAX_LENGTH as f64).contains(&length);
    let cost = match kind {
        0..=4 if sized => held(kind, n),
        5 | 6 => held(kind, 0),
        _ => return -1,
    };
    with_inst(inst, |i| {
        if i.working.len() >= MAX_PRIMS || HELD.get() + cost > MAX_HELD {
            return -1;
        }
        let prim = match kind {
            0 => Prim::Sma(Sma::new(n)),
            1 => Prim::Ema(Ema::new(n)),
            2 => Prim::Rma(Rma::new(n)),
            3 => Prim::Rsi(Rsi::new(n)),
            4 => Prim::Change(Change::new(n)),
            5 => Prim::CrossOver(CrossOver::new()),
            _ => Prim::CrossUnder(CrossUnder::new()),
        };
        i.held += cost;
        HELD.set(HELD.get() + cost);
        i.working.push(prim.clone());
        i.committed.push(prim);
        (i.working.len() - 1) as i32
    })
    .unwrap_or(-1)
}

/// `y` is the second series of a cross, unused by the rest; a cross answers
/// 1.0 or 0.0.
#[unsafe(no_mangle)]
pub extern "C" fn prim_next(inst: u32, prim: u32, x: f64, y: f64) -> f64 {
    with_inst(inst, |i| {
        i.working.get_mut(prim as usize).map(|p| p.next(x, y))
    })
    .flatten()
    .unwrap_or(f64::NAN)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn series(n: usize, seed: u64) -> Vec<f64> {
        let mut s = seed;
        (0..n)
            .map(|i| {
                s = s
                    .wrapping_mul(6364136223846793005)
                    .wrapping_add(1442695040888963407);
                if i % 37 == 5 {
                    f64::NAN
                } else {
                    100.0 + ((s >> 33) % 2000) as f64 / 100.0 - 10.0
                }
            })
            .collect()
    }

    fn same(a: f64, b: f64) -> bool {
        (a.is_nan() && b.is_nan()) || a.to_bits() == b.to_bits()
    }

    fn direct(kind: u32, len: usize) -> Prim {
        match kind {
            0 => Prim::Sma(Sma::new(len)),
            1 => Prim::Ema(Ema::new(len)),
            2 => Prim::Rma(Rma::new(len)),
            3 => Prim::Rsi(Rsi::new(len)),
            4 => Prim::Change(Change::new(len)),
            5 => Prim::CrossOver(CrossOver::new()),
            _ => Prim::CrossUnder(CrossUnder::new()),
        }
    }

    #[test]
    fn every_kind_equals_the_direct_struct() {
        let xs = series(500, 1);
        let ys = series(500, 2);
        for kind in 0..=6 {
            let inst = inst_new();
            let h = prim_new(inst, kind, 9.0) as u32;
            let mut want = direct(kind, 9);
            for (&x, &y) in xs.iter().zip(&ys) {
                let (g, w) = (prim_next(inst, h, x, y), want.next(x, y));
                assert!(same(g, w), "kind {kind}: got {g}, want {w}");
            }
            inst_drop(inst);
        }
    }

    #[test]
    fn restore_returns_to_the_committed_state() {
        let xs = series(200, 3);
        let ys = series(200, 4);
        for kind in 0..=6 {
            let inst = inst_new();
            let h = prim_new(inst, kind, 5.0) as u32;
            let mut want = direct(kind, 5);
            for i in 0..100 {
                prim_next(inst, h, xs[i], ys[i]);
                want.next(xs[i], ys[i]);
            }
            inst_commit(inst);
            for i in 100..110 {
                prim_next(inst, h, xs[i], ys[i]);
            }
            inst_restore(inst);
            for i in 100..200 {
                let (g, w) = (prim_next(inst, h, xs[i], ys[i]), want.next(xs[i], ys[i]));
                assert!(same(g, w), "kind {kind} i={i}: got {g}, want {w}");
            }
            inst_drop(inst);
        }
    }

    #[test]
    fn refusals() {
        let inst = inst_new();
        for (kind, len) in [
            (0, 0.0),
            (0, -1.0),
            (1, 1.5),
            (2, f64::NAN),
            (3, f64::INFINITY),
            (4, 100_001.0),
            (7, 5.0),
        ] {
            assert_eq!(prim_new(inst, kind, len), -1, "kind {kind} length {len}");
        }
        assert_eq!(prim_new(inst, 0, 100_000.0), 0);
        assert_eq!(prim_new(inst, 5, f64::NAN), 1, "a cross ignores length");
        assert_eq!(prim_new(inst + 1, 0, 5.0), -1, "unknown instance");
        assert!(prim_next(inst + 1, 0, 1.0, 1.0).is_nan());
        assert!(prim_next(inst, 2, 1.0, 1.0).is_nan(), "unknown primitive");
        inst_drop(inst);
        assert_eq!(prim_new(inst, 0, 5.0), -1, "dropped instance");
        assert!(prim_next(inst, 0, 1.0, 1.0).is_nan());
    }

    #[test]
    fn a_dropped_slot_is_reused() {
        let (a, b) = (inst_new(), inst_new());
        assert_ne!(a, b);
        inst_drop(a);
        assert_eq!(inst_new(), a);
        let h = prim_new(a, 0, 3.0) as u32;
        assert!(
            prim_next(a, h, 1.0, 0.0).is_nan(),
            "a reused slot starts empty"
        );
        inst_drop(a);
        inst_drop(b);
    }

    #[test]
    fn the_module_holds_at_most_its_budget_and_an_instance_its_count() {
        let (a, b) = (inst_new(), inst_new());
        let fit = MAX_HELD / held(0, MAX_LENGTH);
        for k in 0..fit {
            assert!(prim_new([a, b][k % 2], 0, MAX_LENGTH as f64) >= 0);
        }
        assert_eq!(
            prim_new(b, 0, MAX_LENGTH as f64),
            -1,
            "past the module's budget, shared by its instances"
        );
        inst_drop(a);
        assert!(
            prim_new(b, 0, MAX_LENGTH as f64) >= 0,
            "a drop returns its share"
        );
        inst_drop(b);
        let crosses = inst_new();
        for _ in 0..MAX_PRIMS {
            assert!(prim_new(crosses, 5, 0.0) >= 0);
        }
        assert_eq!(prim_new(crosses, 5, 0.0), -1, "past the count");
        inst_drop(crosses);
    }
}
