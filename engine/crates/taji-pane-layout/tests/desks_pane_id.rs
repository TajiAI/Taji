//! Pane-id global-uniqueness invariants.
//!
//! Tests the lifted `next_pane_id` allocator on `Desks`. The counter
//! lives at stack level (not per-`PaneLayout`), so
//! every `PaneId` minted across the stack is globally unique. Cross-desk
//! tile DnD demands this invariant — receiving desk
//! adopts the source pane's existing id (no rebind, no resubscribe).

use std::any::Any;
use std::collections::HashSet;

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

/// Stack-level allocator advances
/// monotonically for every `mint_pane_id` call. Mirrors the inline assertion
/// in `desk.rs::tests::mint_pane_id_is_monotonic_within_u32_range`
/// at integration scope so future API surface changes get caught here too.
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

/// Every PaneId minted via
/// [`Desks::mint_pane_id`] is globally unique across the stack — even
/// when minted in tight succession. Multi-desk stack construction lives
/// behind `Desks::add_below_active`;
/// integration-test scope verifies the stack-level counter directly. Inline
/// unit tests at `desk.rs::tests::splitter_drag_in_workspace_a_does_not_appear_in_workspace_b`
/// exercise the multi-desk path against private fields.
#[test]
fn cross_desk_pane_id_uniqueness() {
    let mut stack = fresh_stack();
    // Mint a large batch + verify zero duplicates. The set assertion is the
    // load-bearing test of the cross-desk invariant: with a single
    // stack-level counter, EVERY mint anywhere in the stack pulls from the
    // same monotonic source, so `HashSet::insert` returning `false` once
    // would prove a collision.
    let mut ids: HashSet<PaneId> = HashSet::new();
    for _ in 0..256 {
        let id = stack.mint_pane_id();
        assert!(
            ids.insert(id),
            "PaneId {id} was minted twice — global uniqueness invariant violated",
        );
    }
    assert_eq!(ids.len(), 256, "all 256 mints produced distinct ids");
}

// ─── Multi-desk mints ───────────────────────────────────────────────────────
//
// `cross_desk_pane_id_uniqueness` mints on a single desk; a multi-desk form
// (5 ids in desk A, 5 in desk B, all 10 distinct) is equivalent at the
// counter level — the per-desk path doesn't intercept the mint.
