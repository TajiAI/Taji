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

    /// A broker's reads spend what its orders do (Tradovate's user budget,
    /// Robinhood agentic's one host): its gate admits its permits at once and
    /// holds the next.
    #[tokio::test(start_paused = true)]
    async fn a_brokers_gate_admits_its_permits_and_holds_the_next() {
        let mut gates = builtin();
        for (provider, asked, admitted) in [
            (taji_tradovate::provider(), 17, 16),
            (taji_robinhood::provider(), 21, 20),
        ] {
            let gate = gates.remove(&provider).expect("a gate");
            let (_held, started) = hold(&gate, Lane::Interactive, asked).await;
            assert_eq!(started, admitted, "{}", provider.wire());
        }
    }

    /// Every built-in source's and `CAPS` entry's gate runs a bulk read, and
    /// with bulk reads enough to take every shared permit waiting still runs an
    /// interactive one.
    #[tokio::test(start_paused = true)]
    async fn bulk_never_holds_every_shared_permit() {
        let sources = crate::hub::Vendors::builtin().seat().0;
        let facts = (sources.iter().map(|source| source.facts()))
            .filter_map(|facts| Some((ProviderId::from_wire(facts.id)?, facts.permits)));
        let gates = gates(&sources);
        for (provider, permits) in CAPS.into_iter().chain(facts) {
            let gate = &gates[&provider];
            let (_bulk, started) = hold(gate, Lane::Bulk, permits).await;
            assert!(started > 0, "{}: no bulk read runs", provider.wire());
            let (_read, started) = hold(gate, Lane::Interactive, 1).await;
            assert_eq!(started, 1, "{}: bulk holds every permit", provider.wire());
        }
    }
}
