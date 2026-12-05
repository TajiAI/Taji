//! An account actor with the refresh loop root runs, less its seats.

use std::sync::Arc;

use stadium::actor::{AccountActor, AccountSignals, StadiumHandle};
use stadium::clock::Clock;
use stadium::gate::RiskGate;
use stadium::halt::HaltController;
use stadium::journal::Journal;
use stadium::reconcile::listed_pass;
use stadium::reconcile_ops::{ReconcileOps, ReconcileView};
use taji_brokerage::traits::ExecutionOps;

/// [`AccountActor::spawn`], plus a pass on each write's answer and every 20 ms,
/// each announced on `changed`.
pub fn spawn_with_passes<J: Journal + 'static>(
    account: &str,
    journal: Arc<J>,
    gate: RiskGate,
    ops: Arc<dyn ExecutionOps>,
    token: &str,
    clock: Clock,
    halt: Arc<HaltController<J>>,
) -> StadiumHandle {
    let signals = AccountSignals::new();
    let handle = AccountActor::spawn(
        account,
        journal.clone(),
        gate,
        ops.clone(),
        token,
        clock.clone(),
        halt.clone(),
        signals.clone(),
    );
    let (account, token) = (account.to_string(), token.to_string());
    let view: Arc<dyn ReconcileOps> = Arc::new(ReconcileView::new(ops));
    tokio::spawn(async move {
        loop {
            tokio::select! {
                () = signals.refresh.notified() => {}
                () = tokio::time::sleep(std::time::Duration::from_millis(20)) => {}
            }
            // Past every row already stamped: the pass reads `[UNIX_EPOCH, now)`.
            let now = clock.now() + jiff::SignedDuration::from_millis(1);
            let _ = listed_pass(&account, &journal, &view, None, &token, now, &halt).await;
            let _ = signals.changed.send(());
        }
    });
    handle
}
