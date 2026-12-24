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

/// RKLB daily, frozen on `[start, end]`.
fn frozen(start: i64, end: i64) -> ChartBinding {
    ChartBinding::frozen(
        item("RKLB"),
        Timeframe::Daily,
        taji_types::HistoricalWindow::new(start, end),
        None,
    )
}

/// A pane bound to `binding` and `Ready`, as App's AtomicLoad reveal leaves it.
fn ready_pane(binding: ChartBinding) -> ChartPane {
    let mut cp = fresh_pane();
    cp.set_binding(binding);
    cp.set_bootstrap_state(PaneBootstrapState::Ready);
    cp
}

#[test]
fn a_pane_holds_the_binding_it_was_built_with_until_set_binding_replaces_it() {
    let mut cp = fresh_pane();
    assert_eq!(
        cp.binding(),
        &ChartBinding::new(item("RKLB"), Timeframe::Daily),
        "at construction"
    );
    let new = ChartBinding::new(item("AAPL"), Timeframe::OneHour);
    assert!(
        cp.set_binding(new.clone()),
        "set_binding to a new binding returns true"
    );
    assert_eq!(cp.binding(), &new);
}

// The old key's bars must not render under the new key's label while the new
// load is in flight. The window is part of the key: a rebind on the same
// (symbol, timeframe) that changes only the window regresses too.
#[test]
fn set_binding_to_different_key_regresses_bootstrap() {
    let live = ChartBinding::new(item("RKLB"), Timeframe::Daily);
    for (case, from, to) in [
        (
            "another symbol and timeframe",
            live.clone(),
            ChartBinding::new(item("AAPL"), Timeframe::OneHour),
        ),
        (
            "live to frozen, same pair",
            live.clone(),
            frozen(1_700_000_000, 1_701_000_000),
        ),
        (
            "frozen to another window",
            frozen(1_600_000_000, 1_601_000_000),
            frozen(1_700_000_000, 1_701_000_000),
        ),
        (
            "frozen to live, same pair",
            frozen(1_700_000_000, 1_701_000_000),
            live,
        ),
    ] {
        let mut cp = ready_pane(from);
        assert_eq!(
            cp.bootstrap_state(),
            PaneBootstrapState::Ready,
            "{case}: precondition"
        );
        let v_before = cp.version();

        assert!(cp.set_binding(to), "{case}: is no no-op");
        assert_eq!(
            cp.bootstrap_state(),
            PaneBootstrapState::AwaitingFirstAtomicLoad,
            "{case}"
        );
        assert_eq!(
            cp.version(),
            v_before + 2,
            "{case}: one bump for the binding, one for the regression"
        );
    }
}

#[test]
fn set_binding_to_the_same_binding_is_a_full_state_no_op() {
    for (case, binding) in [
        ("live", ChartBinding::new(item("RKLB"), Timeframe::Daily)),
        ("frozen", frozen(1_700_000_000, 1_701_000_000)),
    ] {
        let mut cp = ready_pane(binding.clone());
        assert_eq!(
            cp.bootstrap_state(),
            PaneBootstrapState::Ready,
            "{case}: precondition"
        );
        let v_after_setup = cp.version();

        assert!(!cp.set_binding(binding), "{case}: returns false");
        assert_eq!(
            cp.bootstrap_state(),
            PaneBootstrapState::Ready,
            "{case}: bootstrap does not regress"
        );
        assert_eq!(cp.version(), v_after_setup, "{case}: no version bump");

        assert!(
            cp.set_binding(ChartBinding::new(item("AAPL"), Timeframe::Daily)),
            "{case}: another binding is no no-op"
        );
        assert_eq!(
            cp.bootstrap_state(),
            PaneBootstrapState::AwaitingFirstAtomicLoad,
            "{case}: another binding regresses"
        );
    }
}
