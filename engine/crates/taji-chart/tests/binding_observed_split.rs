//! `ChartBinding` + `ChartPane` binding/observed
//! split tests: atomic bootstrap regression (PaneBootstrapState transitions
//! incl. set_binding regression).

use taji_chart::{ChartBinding, ChartEngine, ChartPane, Pane, PaneBootstrapState};
use taji_types::ohlcv::Timeframe;

fn item(symbol: &str) -> taji_brokerage::Subject {
    format!("equity:{symbol}").parse().unwrap()
}

fn fresh_pane() -> ChartPane {
    ChartPane::new(
        7,
        ChartEngine::new(1000.0, 600.0),
        ChartBinding::new(item("RKLB"), Timeframe::Daily),
    )
}

// ── Test 1 ─────────────────────────────────────────────────────────────────

#[test]
fn binding_set_at_construction() {
    assert_eq!(
        fresh_pane().binding(),
        &ChartBinding::new(item("RKLB"), Timeframe::Daily),
    );
}

// ── Test 2 ─────────────────────────────────────────────────────────────────

#[test]
fn set_binding_updates_binding() {
    let mut cp = fresh_pane();
    let new = ChartBinding::new(item("AAPL"), Timeframe::OneHour);
    assert!(
        cp.set_binding(new.clone()),
        "set_binding to a new binding returns true"
    );
    assert_eq!(cp.binding(), &new);
}

// ── Test 3 ─────────────────────────────────────────────────────────────────
//
// `set_binding` to a DIFFERENT key while in `Ready`
// MUST atomically regress bootstrap to `AwaitingFirstAtomicLoad` so the
// skeleton re-shows. This prevents the visual bug "stale ticker bars under
// the new symbol label" while the new subscription's first AtomicLoad is in
// flight.

#[test]
fn set_binding_to_different_key_regresses_bootstrap() {
    let mut cp = fresh_pane();
    // Establish the Ready state via the standard two-step (set_binding, then
    // set_bootstrap_state(Ready) as App's AtomicLoad reveal does).
    let initial = ChartBinding::new(item("RKLB"), Timeframe::Daily);
    cp.set_binding(initial);
    cp.set_bootstrap_state(PaneBootstrapState::Ready);
    assert_eq!(
        cp.bootstrap_state(),
        PaneBootstrapState::Ready,
        "precondition: pane is Ready before the binding change"
    );
    let v_before = cp.version();

    // Atomic regression: set_binding to a different key.
    let new = ChartBinding::new(item("AAPL"), Timeframe::OneHour);
    let changed = cp.set_binding(new);
    assert!(changed, "set_binding to a different key returns true");
    assert_eq!(
        cp.bootstrap_state(),
        PaneBootstrapState::AwaitingFirstAtomicLoad,
        "D7 atomic regression: Ready → AwaitingFirstAtomicLoad on key change \
         inside set_binding (no manual set_bootstrap_state call needed)"
    );
    // Version-bump contract on a real key-change set_binding: TWO bumps
    // (one for the binding write inside set_binding; one
    // inside the set_bootstrap_state regression call). Pinning the
    // exact count, not just `> v_before`, prevents regression where the
    // intentional double-bump documented in pane_impl.rs is silently lost
    // (e.g., if a future refactor folds the regression into the same
    // version atomic).
    assert_eq!(
        cp.version(),
        v_before + 2,
        "set_binding key change bumps version twice — once for binding write, once for D7 regression's set_bootstrap_state"
    );
}

// ── Test 4 ─────────────────────────────────────────────────────────────────
//
// `set_binding` to the SAME key MUST NOT regress
// bootstrap. A redundant write (e.g., App accidentally calls apply_switch
// with the same symbol/tf) is a safe no-op for bootstrap state — no
// gratuitous skeleton re-show.

#[test]
fn set_binding_to_same_key_no_op_does_not_regress_bootstrap() {
    let mut cp = fresh_pane();
    let binding = ChartBinding::new(item("RKLB"), Timeframe::Daily);
    cp.set_binding(binding.clone());
    cp.set_bootstrap_state(PaneBootstrapState::Ready);
    let v_after_setup = cp.version();
    assert_eq!(cp.bootstrap_state(), PaneBootstrapState::Ready);

    // Redundant set_binding to the same binding — full-state no-op.
    let changed = cp.set_binding(binding);
    assert!(
        !changed,
        "set_binding to the same binding returns false (full-state no-op)"
    );
    assert_eq!(
        cp.bootstrap_state(),
        PaneBootstrapState::Ready,
        "no-op set_binding does NOT regress bootstrap (D7 same-key invariant)"
    );
    assert_eq!(
        cp.version(),
        v_after_setup,
        "no-op set_binding does NOT bump version (V10 idempotency)"
    );
}

// ── Test 5 ─────────────────────────────────────────────────────────────────
//
// `set_binding` to the SAME key is a full-state no-op
// (same-key invariant). The bootstrap state must NOT regress and version
// must NOT bump (idempotency).

#[test]
fn set_binding_to_same_key_is_full_state_noop() {
    let mut cp = fresh_pane();
    let binding = ChartBinding::new(item("RKLB"), Timeframe::Daily);
    cp.set_binding(binding.clone());
    cp.set_bootstrap_state(PaneBootstrapState::Ready);
    let v_after_setup = cp.version();

    let changed = cp.set_binding(binding.clone());
    assert!(!changed, "same-key set_binding is a full-state no-op");
    assert_eq!(
        cp.bootstrap_state(),
        PaneBootstrapState::Ready,
        "no-op set_binding preserves Ready bootstrap (no D7 regression)",
    );
    assert_eq!(
        cp.version(),
        v_after_setup,
        "no-op set_binding does NOT bump version",
    );
}

// ── Frozen historical-window binding identity ─────
//
// The window joins `ChartBinding` AND its `key()`, so `set_binding`'s
// regression covers every frozen transition mechanically. These tests pin the
// THREE transitions the design calls out — especially the same-(symbol, tf)
// live→frozen case that motivated putting the window in the key (an App-side
// side-table would treat it as a full-state identity and silently keep the
// live bars under the frozen label).

#[test]
fn set_binding_live_to_frozen_same_pair_regresses_bootstrap() {
    let mut cp = fresh_pane();
    cp.set_binding(ChartBinding::new(item("RKLB"), Timeframe::Daily));
    cp.set_bootstrap_state(PaneBootstrapState::Ready);

    // Same (symbol, timeframe) — ONLY the window differs.
    let frozen = ChartBinding::frozen(
        item("RKLB"),
        Timeframe::Daily,
        taji_types::HistoricalWindow::new(1_700_000_000, 1_701_000_000),
        None,
    );
    let changed = cp.set_binding(frozen.clone());
    assert!(changed, "live→frozen on the same pair is NOT a no-op");
    assert_eq!(
        cp.bootstrap_state(),
        PaneBootstrapState::AwaitingFirstAtomicLoad,
        "live→frozen on the same (symbol, tf) MUST regress — the live bars \
         must not render under the frozen window's label (no-stale-reveal)",
    );
}

#[test]
fn set_binding_frozen_to_frozen_different_window_regresses_bootstrap() {
    let mut cp = fresh_pane();
    cp.set_binding(ChartBinding::frozen(
        item("RKLB"),
        Timeframe::Daily,
        taji_types::HistoricalWindow::new(1_600_000_000, 1_601_000_000),
        None,
    ));
    cp.set_bootstrap_state(PaneBootstrapState::Ready);

    let changed = cp.set_binding(ChartBinding::frozen(
        item("RKLB"),
        Timeframe::Daily,
        taji_types::HistoricalWindow::new(1_700_000_000, 1_701_000_000),
        None,
    ));
    assert!(changed, "frozen→frozen across windows is NOT a no-op");
    assert_eq!(
        cp.bootstrap_state(),
        PaneBootstrapState::AwaitingFirstAtomicLoad,
        "frozen→frozen across windows MUST regress — window A's bars must \
         not render under window B's label",
    );
}

#[test]
fn set_binding_frozen_to_live_same_pair_regresses_bootstrap() {
    let mut cp = fresh_pane();
    cp.set_binding(ChartBinding::frozen(
        item("RKLB"),
        Timeframe::Daily,
        taji_types::HistoricalWindow::new(1_700_000_000, 1_701_000_000),
        None,
    ));
    cp.set_bootstrap_state(PaneBootstrapState::Ready);

    // The user ticker/tf switch path constructs a WINDOWLESS binding —
    // un-freezing back to the ordinary live path.
    let changed = cp.set_binding(ChartBinding::new(item("RKLB"), Timeframe::Daily));
    assert!(changed, "frozen→live on the same pair is NOT a no-op");
    assert_eq!(
        cp.bootstrap_state(),
        PaneBootstrapState::AwaitingFirstAtomicLoad,
        "frozen→live MUST regress — the frozen exhibit's bars must not \
         masquerade as the live chart while the subscription loads",
    );
}

#[test]
fn set_binding_identical_frozen_is_full_state_noop() {
    let mut cp = fresh_pane();
    let frozen = ChartBinding::frozen(
        item("RKLB"),
        Timeframe::Daily,
        taji_types::HistoricalWindow::new(1_700_000_000, 1_701_000_000),
        None,
    );
    cp.set_binding(frozen.clone());
    cp.set_bootstrap_state(PaneBootstrapState::Ready);

    let changed = cp.set_binding(frozen);
    assert!(!changed, "identical frozen rebind is a full-state no-op");
    assert_eq!(
        cp.bootstrap_state(),
        PaneBootstrapState::Ready,
        "identical frozen rebind does NOT regress",
    );
}
