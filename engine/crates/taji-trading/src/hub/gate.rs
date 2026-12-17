//! Each provider's [`Gate`] (the contract's, `taji_plugin::vendor`): its
//! shared permits ([`gates`]).

use std::collections::HashMap;
use std::sync::Arc;

use taji_brokerage::ProviderId;
use taji_plugin::vendor::Source;
pub(crate) use taji_plugin::vendor::{Gate, READ, Read, SOCKETS, first_page, within};

/// Each provider's shared permits: its vendor's documented concurrency limit
/// (the cited line in `plugins/<v>/README.md`), else [`SOCKETS`]; at least
/// twice its adapter's `reach_share`, so a reach's chunks all fit in half its
/// count and leave half the shared to the provider's other reads. A source's
/// are its [`Facts::permits`](super::plugin::Facts::permits).
const CAPS: [(ProviderId, usize); 1] = [(ProviderId::SYNTHETIC, SOCKETS)];

/// One gate per provider: [`CAPS`]' and each of `sources`', of its own
/// permits.
pub(crate) fn gates(sources: &[Arc<dyn Source>]) -> HashMap<ProviderId, Arc<Gate>> {
    let sourced = (sources.iter().map(|source| source.facts()))
        .filter_map(|facts| Some((ProviderId::from_wire(facts.id)?, facts.permits)));
    (CAPS.iter().copied().chain(sourced))
        .map(|(p, permits)| (p, Arc::new(Gate::new(permits))))
        .collect()
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicBool, Ordering};

    use taji_brokerage::Lane;
    use tokio::sync::oneshot;

    use super::*;
    use taji_plugin::vendor::VendorError;

    fn read(lane: Lane) -> Read {
        Read {
            lane,
            wanted: Arc::new(AtomicBool::new(true)),
        }
    }

    /// The gates of a hub over the built-in sources.
    fn builtin() -> HashMap<ProviderId, Arc<Gate>> {
        gates(&crate::hub::Vendors::builtin().seat().0)
    }

    /// A call on `gate` under `lane` that holds its permits until `release`
    /// fires; it has started once `started` is.
    fn held(
        gate: &Arc<Gate>,
        lane: Lane,
    ) -> (
        tokio::task::JoinHandle<Result<(), VendorError>>,
        oneshot::Sender<()>,
        Arc<AtomicBool>,
    ) {
        let (tx, rx) = oneshot::channel();
        let started = Arc::new(AtomicBool::new(false));
        let (gate, on) = (gate.clone(), started.clone());
        let task = tokio::spawn(READ.scope(read(lane), async move {
            gate.call(async move {
                on.store(true, Ordering::Release);
                let _ = rx.await;
                Ok(())
            })
            .await
        }));
        (task, tx, started)
    }

    async fn settle() {
        for _ in 0..10 {
            tokio::task::yield_now().await;
        }
    }

    /// `n` calls on `lane` held open; how many have started.
    async fn hold(gate: &Arc<Gate>, lane: Lane, n: usize) -> (Vec<oneshot::Sender<()>>, usize) {
        let holds: Vec<_> = (0..n).map(|_| held(gate, lane)).collect();
        settle().await;
        let started = holds
            .iter()
            .filter(|(_, _, s)| s.load(Ordering::Acquire))
            .count();
        (
            holds.into_iter().map(|(_, release, _)| release).collect(),
            started,
        )
    }

    /// Tradovate's reads spend the user budget its orders do; its gate admits
    /// 16 at once and holds the 17th.
    #[tokio::test(start_paused = true)]
    async fn the_tradovate_gate_admits_16_and_holds_the_17th() {
        let gate = Arc::new(
            builtin()
                .remove(&taji_tradovate::provider())
                .expect("a gate"),
        );
        let (_held, started) = hold(&gate, Lane::Interactive, 17).await;
        assert_eq!(started, 16);
    }

    /// Robinhood agentic's reads go to the one host its orders do; its gate
    /// admits 20 at once and holds the 21st.
    #[tokio::test(start_paused = true)]
    async fn the_robinhood_agentic_gate_admits_20_and_holds_the_21st() {
        let gate = Arc::new(
            builtin()
                .remove(&taji_robinhood::provider())
                .expect("a gate"),
        );
        let (_held, started) = hold(&gate, Lane::Interactive, 21).await;
        assert_eq!(started, 20);
    }

    /// Every built-in source's and `CAPS` entry's shared permits keep bulk in
    /// `1..permits`: at least one bulk permit, and never every shared permit.
    #[test]
    fn bulk_never_holds_every_shared_permit() {
        for (provider, permits) in CAPS {
            assert!((1..permits).contains(&(permits / 2)), "{}", provider.wire());
        }
        for source in crate::hub::Vendors::builtin().seat().0 {
            let facts = source.facts();
            assert!(
                (1..facts.permits).contains(&(facts.permits / 2)),
                "{}",
                facts.id
            );
        }
    }
}
