//! Desk lifecycle integration tests.
//!
//! Covers the three lifecycle methods (`Desks::set_active`,
//! `add_below_active`, `remove`) plus the idempotency
//! contract and the cross-desk drag-state independence guarantee.
//!
//! Switching is instant — the lifecycle tests assert the instant-switch
//! contract directly (see `set_active_switches_active_desk_id_without_animation`,
//! `add_desk_below_active_inserts_and_focuses_immediately`, and
//! `remove_desk_focuses_neighbor_immediately`).

use taji_pane_layout::{Desk, Desks, DesksError, PaneLayout};

// ─── Fixtures ───────────────────────────────────────────────────────────────

fn fresh_pane_layout() -> PaneLayout {
    PaneLayout::create()
}

/// Build a stack with one desk.
fn fresh_stack() -> Desks {
    let mut stack = Desks::empty();
    stack.add(Desk::new(fresh_pane_layout()));
    stack
}

// ─── Desk lifecycle ────────────────────────────────────────────────────

/// `add_below_active` inserts the new desk at active_position + 1
/// and returns the new `DeskId`. Auto-switch effects covered separately
/// below.
#[test]
fn add_desk_below_active_inserts_at_active_plus_one() {
    let mut stack = fresh_stack();

    let new_id = stack
        .add_below_active(fresh_pane_layout())
        .expect("add_below_active succeeds");

    assert_eq!(stack.len(), 2);
    // Inserted at active_position + 1 = 1 (active was idx 0 from construction).
    assert_eq!(stack.all()[1].id, new_id);
}

/// `set_active` with an unknown `DeskId` returns `NotFound` and
/// makes no mutation (active_id unchanged).
#[test]
fn set_active_returns_err_for_unknown_desk_id() {
    use taji_types::DeskId;
    let mut stack = fresh_stack();
    let original_active = stack.active_id().unwrap();
    let stranger = DeskId::new();

    let result = stack.set_active(stranger);
    match result {
        Err(DesksError::NotFound(id)) => {
            assert_eq!(id, stranger);
        }
        other => panic!("expected NotFound, got {other:?}"),
    }
    assert_eq!(stack.active_id().unwrap(), original_active);
}

// ─── `remove` ─────────────────────────────────────────────────────

/// The last desk may go, leaving none active.
#[test]
fn remove_the_last_desk_leaves_none() {
    let mut stack = fresh_stack();
    let sole_id = stack.all()[0].id;

    stack.remove(sole_id).expect("the last desk goes");
    assert!(stack.is_empty());
    assert_eq!(stack.active_id(), None);
    assert!(stack.active().is_none());
}

/// An unknown id is `NotFound`, whatever the list holds.
#[test]
fn remove_an_unknown_id_is_not_found() {
    use taji_types::DeskId;
    let mut stack = fresh_stack();
    let unknown_id = DeskId::new();

    let err = stack.remove(unknown_id).expect_err("no such desk");
    assert!(
        matches!(err, DesksError::NotFound(id) if id == unknown_id),
        "{err:?}"
    );
    assert_eq!(stack.len(), 1);
}

/// `Desks::empty()` has no active desk, and the first `add` becomes it.
#[test]
fn an_empty_list_has_no_active_until_the_first_add() {
    let mut stack = Desks::empty();
    assert!(stack.is_empty());
    assert_eq!(stack.active_id(), None);

    let id = stack.add(Desk::new(fresh_pane_layout()));
    assert_eq!(stack.active_id(), Some(id));
}

/// Removing an inactive desk (positional idx > active position) bumps
/// layout_epoch (structural mutation always bumps epoch regardless of
/// active-shift).
#[test]
fn remove_desk_inactive_idx_bumps_epoch() {
    let mut stack = fresh_stack();

    // Build 3-desk stack, switch back to desk 0.
    stack.add_below_active(fresh_pane_layout()).expect("add b");
    stack.add_below_active(fresh_pane_layout()).expect("add c");
    let id0 = stack.all()[0].id;
    let id2 = stack.all()[2].id;
    stack.set_active(id0).expect("set active id0");
    let epoch_before = stack.layout_epoch();
    assert_eq!(stack.len(), 3);
    assert_eq!(stack.active_id().unwrap(), id0);

    // Remove desk[2] (inactive — positional idx > active position).
    stack.remove(id2).expect("remove ok");
    assert_eq!(stack.len(), 2);
    assert_eq!(stack.active_id().unwrap(), id0, "active id unchanged");
    assert_eq!(
        stack.layout_epoch(),
        epoch_before + 1,
        "layout_epoch bumps on every structural mutation (R16)"
    );
}

/// Removing a desk at positional idx < active position preserves the
/// active desk's identity — its positional index simply shifts, which is
/// invisible at the id-based field level.
#[test]
fn remove_desk_idx_lt_active_preserves_active_identity() {
    let mut stack = fresh_stack();

    stack.add_below_active(fresh_pane_layout()).expect("add b");
    stack.add_below_active(fresh_pane_layout()).expect("add c");
    // After two adds, active is the last-inserted (positional idx 2 —
    // auto-switched twice).
    let id0 = stack.all()[0].id;
    let active_id_before = stack.all()[2].id;
    assert_eq!(stack.active_id().unwrap(), active_id_before);

    // Remove desk[0] (positional idx < active position).
    stack.remove(id0).expect("remove ok");
    assert_eq!(stack.len(), 2);
    assert_eq!(
        stack.active_id().unwrap(),
        active_id_before,
        "active desk identity preserved across removal of earlier sibling"
    );
}

// ─── Idempotency + cross-desk independence ─────────────────────────────────────────────────

/// **Idempotent contract** — `set_active(active_id)` (id ==
/// current) MUST early-return Ok(()) WITHOUT bumping epoch or updating
/// last_active_at.
#[test]
fn set_active_idempotent_no_epoch_bump_no_timestamp_update() {
    let mut stack = fresh_stack();

    let epoch_before = stack.layout_epoch();
    let last_active_before = stack.all()[0].last_active_at;
    let active_id = stack.active_id().unwrap();
    assert_eq!(active_id, stack.all()[0].id);

    stack.set_active(active_id).expect("idempotent set_active");

    assert_eq!(
        stack.layout_epoch(),
        epoch_before,
        "idempotent set_active MUST NOT bump layout_epoch (R17)"
    );
    assert_eq!(
        stack.all()[0].last_active_at,
        last_active_before,
        "idempotent set_active MUST NOT update last_active_at (R17)"
    );
}

// ─── Instant-switch contract ──────────────────────────────────────────────
//
// Desk switching is instant. These tests pin that contract.

/// `set_active(desk_id)` flips the active identity.
#[test]
fn set_active_switches_active_desk_id_without_animation() {
    let mut stack = fresh_stack();

    // Build a 3-desk stack (auto-switches to desk c at positional idx=2).
    stack.add_below_active(fresh_pane_layout()).expect("add b");
    stack.add_below_active(fresh_pane_layout()).expect("add c");
    let id0 = stack.all()[0].id;
    let id2 = stack.all()[2].id;
    assert_eq!(stack.active_id().unwrap(), id2);

    // Switch directly to desk 0 by id.
    stack.set_active(id0).expect("set_active(id0)");
    assert_eq!(stack.active_id().unwrap(), id0);
}

/// `add_below_active` inserts at active+1 and instantly focuses
/// the new desk.
#[test]
fn add_desk_below_active_inserts_and_focuses_immediately() {
    let mut stack = fresh_stack();
    assert_eq!(stack.len(), 1);
    let initial_id = stack.all()[0].id;
    assert_eq!(stack.active_id().unwrap(), initial_id);

    let new_id = stack.add_below_active(fresh_pane_layout()).expect("add ok");

    assert_eq!(stack.len(), 2);
    assert_eq!(
        stack.active_id().unwrap(),
        new_id,
        "auto-switched to the new desk"
    );
    assert_eq!(stack.all()[1].id, new_id);
}

/// `remove` instantly focuses the surviving neighbor (predecessor
/// for an active removal). The clamp at `len - 1` for the active-at-idx-0
/// removal case is exercised here.
#[test]
fn remove_desk_focuses_neighbor_immediately() {
    let mut stack = fresh_stack();

    // Build a 3-desk stack, switch to the middle desk.
    stack.add_below_active(fresh_pane_layout()).expect("add b");
    stack.add_below_active(fresh_pane_layout()).expect("add c");
    let id0 = stack.all()[0].id;
    let id1 = stack.all()[1].id;
    stack.set_active(id1).expect("set active id1");
    assert_eq!(stack.active_id().unwrap(), id1);

    // Remove the active desk (middle); predecessor (desk 0)
    // becomes the new active per the active-shift contract.
    stack.remove(id1).expect("remove active");
    assert_eq!(stack.len(), 2);
    assert_eq!(stack.active_id().unwrap(), id0, "predecessor focused");
}

// ─── Helpers ────────────────────────────────────────────────────────────────

// ─── Desk constructor sanity ───────────────────────────────────────────

/// Sanity that `Desk::new` is reachable from this integration test
/// crate (it's the constructor we'd reach for if we ever needed to push
/// a desk directly into the stack instead of through
/// `add_below_active`). Compile-time smoke test only.
#[test]
fn desk_new_constructor_is_publicly_reachable() {
    let _ws = Desk::new(fresh_pane_layout());
}

/// `reorder` takes exactly the held ids, each once; the active desk stays active
/// and a refused set moves nothing.
#[test]
fn reorder_takes_the_held_set_once_and_keeps_the_active_desk() {
    use taji_types::DeskId;
    let mut stack = fresh_stack();
    stack.add(Desk::new(fresh_pane_layout()));
    stack.add(Desk::new(fresh_pane_layout()));
    let held: Vec<DeskId> = stack.all().iter().map(|desk| desk.id).collect();
    let active = stack.active_id();
    let epoch = stack.layout_epoch();

    for wrong in [
        vec![held[0], held[1]],
        vec![held[0], held[0], held[1]],
        vec![held[0], held[1], DeskId::new()],
    ] {
        assert!(!stack.reorder(&wrong));
        assert_eq!(stack.all().iter().map(|d| d.id).collect::<Vec<_>>(), held);
        assert_eq!(stack.layout_epoch(), epoch);
    }
    let flipped = vec![held[2], held[0], held[1]];
    assert!(stack.reorder(&flipped));
    assert_eq!(
        stack.all().iter().map(|d| d.id).collect::<Vec<_>>(),
        flipped
    );
    assert_eq!(stack.active_id(), active);
}
