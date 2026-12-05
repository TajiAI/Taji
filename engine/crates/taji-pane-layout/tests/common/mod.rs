//! Shared test fixtures for `taji-pane-layout` integration tests.
//!
//! `TestPaneIdMinter` standardizes pane-id minting
//! across the test files. Production code mints via
//! `Desks::mint_pane_id`; tests construct `PaneLayout` directly
//! (without a containing stack), so they need a local counter that mirrors
//! the stack's monotonic-from-1 contract.
//!
//! Each test
//! file declares this module via `#[path = "common/mod.rs"] mod common;`
//! and imports per-name (`use common::TestPaneIdMinter;`) — never wildcard.

use taji_chart::PaneId;

/// Monotonic-from-1 PaneId counter for tests. Mirrors
/// `Desks::mint_pane_id`'s contract (allocation starts at 1, never
/// reused, panics on `u32::MAX` overflow). Each test instantiates its own
/// minter so test independence is preserved (no global state).
pub struct TestPaneIdMinter {
    next: PaneId,
}

impl TestPaneIdMinter {
    #[must_use]
    pub fn new() -> Self {
        Self { next: 1 }
    }

    pub fn mint(&mut self) -> PaneId {
        let id = self.next;
        self.next = self
            .next
            .checked_add(1)
            .expect("invariant: TestPaneIdMinter exhausted u32 space — test bug");
        id
    }
}

impl Default for TestPaneIdMinter {
    fn default() -> Self {
        Self::new()
    }
}
