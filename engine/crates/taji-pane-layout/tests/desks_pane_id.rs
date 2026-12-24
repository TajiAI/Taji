//! Pane-id global-uniqueness invariants.
//!
//! Tests the lifted `next_pane_id` allocator on `Desks`. The counter
//! lives at stack level (not per-`PaneLayout`), so
//! every `PaneId` minted across the stack is globally unique. Cross-desk
//! tile DnD demands this invariant — receiving desk
//! adopts the source pane's existing id (no rebind, no resubscribe).

use std::any::Any;

use taji_chart::{DirtyReasons, Pane, PaneEvent, PaneId};
use taji_pane_layout::{Desk, Desks, PaneLayout};

// ─── Stub Pane ──────────────────────────────────────────────────────────────

struct StubPane {
    id: PaneId,
}

impl Pane for StubPane {
    fn id(&self) -> PaneId {
        self.id
    }
    fn version(&self) -> u64 {
        1
    }
    fn handle_event(&mut self, _event: &PaneEvent) -> DirtyReasons {
        DirtyReasons::empty()
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}

// ─── Fixtures ───────────────────────────────────────────────────────────────

fn fresh_pane_layout() -> PaneLayout {
    PaneLayout::create()
}

fn fresh_stack() -> Desks {
    let mut stack = Desks::empty();
    stack.add(Desk::new(fresh_pane_layout()));
    stack
}

// ─── Group 9 ────────────────────────────────────────────────────────────────

/// Every mint draws from the one stack-level counter, so no two desks' panes
/// share an id.
#[test]
fn mint_pane_id_monotonic_across_1000_calls() {
    let mut stack = fresh_stack();
    let mut prev: PaneId = 0;
    for _ in 0..1000 {
        let id = stack.mint_pane_id();
        assert!(
            id > prev,
            "mint_pane_id must be strictly increasing — prev={prev}, got={id}",
        );
        prev = id;
    }
    // First mint returns 1 (matches `Desks::empty` initializer per the
    // rustdoc contract); after 1000 mints the counter must be at 1001.
    assert_eq!(stack.next_pane_id(), 1001);
}

/// Caller-mint API contract: `insert_pane_with(id, build)` stores
/// the pane at the caller-supplied id verbatim — no internal renumbering.
/// Verifies the GROW path of [`PaneLayout::insert_pane_with`].
#[test]
fn insert_pane_with_caller_supplied_id_persists_verbatim() {
    let mut stack = fresh_stack();
    let id = stack.mint_pane_id();
    stack
        .active_mut()
        .unwrap()
        .layout
        .as_grid_mut()
        .expect("test fixture constructs Grid")
        .insert_pane_with(id, |closure_id| {
            assert_eq!(
                closure_id, id,
                "build closure receives the caller-supplied id"
            );
            Box::new(StubPane { id: closure_id })
        });
    assert!(
        stack
            .active()
            .unwrap()
            .layout
            .as_grid()
            .expect("test fixture stays Grid")
            .pane(id)
            .is_some(),
        "pane is reachable at the supplied id post-insert"
    );
}

/// Duplicate `PaneId` in `insert_pane_with` panics in
/// release builds (NOT just debug). Defense-in-depth against the
/// cross-desk tile DnD bug class — a buggy DnD path
/// that fails to remove the source pane before insertion at the destination
/// would silently overwrite the destination's pane via `HashMap::insert`'s
/// replacement semantics. The `Entry::Occupied` panic catches this even in
/// release.
#[test]
#[should_panic(expected = "duplicate mint or DnD reuse without remove")]
fn insert_pane_with_collision_panics_in_release() {
    let mut stack = fresh_stack();
    let id = stack.mint_pane_id();
    stack
        .active_mut()
        .unwrap()
        .layout
        .as_grid_mut()
        .expect("test fixture constructs Grid")
        .insert_pane_with(id, |id| Box::new(StubPane { id }));
    // Re-using `id` instead of minting a fresh one — simulates the DnD
    // collision class this protects against. MUST panic in release;
    // `debug_assert!` would be insufficient.
    stack
        .active_mut()
        .unwrap()
        .layout
        .as_grid_mut()
        .expect("test fixture constructs Grid")
        .insert_pane_with(id, |id| Box::new(StubPane { id }));
}
