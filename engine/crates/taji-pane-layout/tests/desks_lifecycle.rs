//! `Desks`' lifecycle: adding, switching, removing and reordering desks.

use taji_pane_layout::{Desk, Desks, DesksError, PaneLayout};
use taji_types::DeskId;

fn fresh_pane_layout() -> PaneLayout {
    PaneLayout::create()
}

/// Build a stack with one desk.
fn fresh_stack() -> Desks {
    let mut stack = Desks::empty();
    stack.add(Desk::new(fresh_pane_layout()));
    stack
}

fn ids(stack: &Desks) -> Vec<DeskId> {
    stack.all().iter().map(|desk| desk.id).collect()
}

#[test]
fn an_added_desk_goes_below_the_active_one_and_is_focused() {
    let mut stack = Desks::empty();
    assert!(stack.is_empty());
    assert_eq!(stack.active_id(), None);

    let first = stack.add(Desk::new(fresh_pane_layout()));
    assert_eq!(ids(&stack), [first]);
    assert_eq!(stack.active_id(), Some(first));

    let second = stack.add_below_active(fresh_pane_layout()).expect("add ok");
    assert_eq!(ids(&stack), [first, second]);
    assert_eq!(stack.active_id(), Some(second));

    stack.set_active(first).expect("held");
    let third = stack.add_below_active(fresh_pane_layout()).expect("add ok");
    assert_eq!(ids(&stack), [first, third, second]);
    assert_eq!(stack.active_id(), Some(third));
}

#[test]
fn set_active_switches_to_a_held_desk_and_changes_nothing_for_the_active_or_an_unknown_one() {
    let mut stack = fresh_stack();
    let sole = stack.all()[0].id;
    let epoch = stack.layout_epoch();
    let last_active = stack.all()[0].last_active_at;
    assert_eq!(stack.active_id(), Some(sole));

    stack.set_active(sole).expect("already active");
    assert_eq!(stack.layout_epoch(), epoch, "the active one: epoch");
    assert_eq!(
        stack.all()[0].last_active_at,
        last_active,
        "the active one: last_active_at"
    );

    let stranger = DeskId::new();
    let refused = stack.set_active(stranger);
    assert!(
        matches!(refused, Err(DesksError::NotFound(id)) if id == stranger),
        "{refused:?}"
    );
    assert_eq!(stack.active_id(), Some(sole), "an unknown one");

    stack.add_below_active(fresh_pane_layout()).expect("add b");
    stack.add_below_active(fresh_pane_layout()).expect("add c");
    assert_eq!(stack.active_id(), Some(stack.all()[2].id));
    let epoch = stack.layout_epoch();
    stack.set_active(sole).expect("held");
    assert_eq!(stack.active_id(), Some(sole), "a held one");
    assert_eq!(stack.layout_epoch(), epoch + 1, "a held one: epoch");
}

#[test]
fn remove_moves_focus_only_off_the_removed_desk_and_refuses_an_unknown_one() {
    let mut stack = fresh_stack();
    let stranger = DeskId::new();
    let err = stack.remove(stranger).expect_err("no such desk");
    assert!(
        matches!(err, DesksError::NotFound(id) if id == stranger),
        "{err:?}"
    );
    assert_eq!(stack.len(), 1);

    // Desks by their place before the removal.
    for (case, desks, active, removed, focused) in [
        ("one below the active", 3, 0, 2, Some(0)),
        ("one above the active", 3, 2, 0, Some(2)),
        ("the active, to the one above", 3, 1, 1, Some(0)),
        ("the active first, to the one below", 3, 0, 0, Some(1)),
        ("the only one", 1, 0, 0, None),
    ] {
        let mut stack = fresh_stack();
        for _ in 1..desks {
            stack.add_below_active(fresh_pane_layout()).expect("add");
        }
        let held = ids(&stack);
        stack.set_active(held[active]).expect("held");
        assert_eq!(stack.active_id(), Some(held[active]), "{case}");
        let epoch = stack.layout_epoch();

        stack.remove(held[removed]).expect("held");
        let focused = focused.map(|at: usize| held[at]);
        assert_eq!(stack.active_id(), focused, "{case}");
        assert_eq!(stack.active().map(|desk| desk.id), focused, "{case}");
        assert_eq!(stack.len(), desks - 1, "{case}");
        assert_eq!(stack.is_empty(), desks == 1, "{case}");
        assert_eq!(stack.layout_epoch(), epoch + 1, "{case}: epoch");
    }
}

/// `reorder` takes exactly the held ids, each once; the active desk stays active
/// and a refused set moves nothing.
#[test]
fn reorder_takes_the_held_set_once_and_keeps_the_active_desk() {
    let mut stack = fresh_stack();
    stack.add(Desk::new(fresh_pane_layout()));
    stack.add(Desk::new(fresh_pane_layout()));
    let held = ids(&stack);
    let active = stack.active_id();
    let epoch = stack.layout_epoch();

    for wrong in [
        vec![held[0], held[1]],
        vec![held[0], held[0], held[1]],
        vec![held[0], held[1], DeskId::new()],
    ] {
        assert!(!stack.reorder(&wrong));
        assert_eq!(ids(&stack), held);
        assert_eq!(stack.layout_epoch(), epoch);
    }
    let flipped = vec![held[2], held[0], held[1]];
    assert!(stack.reorder(&flipped));
    assert_eq!(ids(&stack), flipped);
    assert_eq!(stack.active_id(), active);
}
