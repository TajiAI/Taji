//! One provider's door to its vendor: every vendor call of a read awaits
//! [`Gate::call`]. The provider's shared permits plus one reserved for
//! [`Lane::Live`], bulk ([`Lane::Bulk`], [`Lane::Run`]) holding at most half
//! the shared and calling a Python worker on a lane of its own; a vendor's
//! rates are its adapter's budgets, and its
//! `retry_after` a not-before every later call waits out. The wait to reach
//! the vendor is bounded per lane ([`deadline`]), answered as
//! [`VendorError::RateLimited`]; the call itself never is. A composed read's
//! next member starts at [`first_page`], at once where the first is
//! [`Gate::silent`].

use std::future::Future;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use taji_brokerage::Lane;
use tokio::sync::{AcquireError, Semaphore, SemaphorePermit};
use tokio::time::Instant;

use super::VendorError;

/// The read a vendor call serves: its lane, and whether anyone still waits on it.
#[derive(Clone)]
pub struct Read {
    /// The lane the read runs on.
    pub lane: Lane,
    /// Cleared once nobody waits on the read.
    pub wanted: Arc<AtomicBool>,
}

tokio::task_local! {
    /// The read the running task serves; outside one, an interactive read
    /// that is always wanted.
    pub static READ: Read;
}

/// `fut` as a read on `lane`, always wanted, unless it runs inside one
/// already, whose lane it keeps.
pub async fn within<F: Future>(lane: Lane, fut: F) -> F::Output {
    if READ.try_with(|_| ()).is_ok() {
        return fut.await;
    }
    let read = Read {
        lane,
        wanted: Arc::new(AtomicBool::new(true)),
    };
    READ.scope(read, fut).await
}

/// The longest `lane` waits to reach a vendor; `None` waits its turn.
pub fn deadline(lane: Lane) -> Option<Duration> {
    match lane {
        Lane::Live => Some(Duration::from_secs(10)),
        Lane::Interactive => Some(Duration::from_secs(30)),
        Lane::Bulk | Lane::Run => None,
    }
}

/// About twice the slowest healthy first page measured (a gateway venue's equity 1m, 2.8 s
/// max, 2026-11-01).
const FIRST_PAGE: Duration = Duration::from_secs(5);

/// How long the running read's member has to answer before the next is asked
/// too; `None` on a bulk lane, which waits its turn.
pub fn first_page() -> Option<Duration> {
    let lane = READ.try_with(|r| r.lane).unwrap_or(Lane::Interactive);
    matches!(lane, Lane::Interactive | Lane::Live).then_some(FIRST_PAGE)
}

/// The wait answered when the deadline passes with no not-before to name.
const BUSY_MS: u64 = 1_000;

/// The Python worker lane a bulk read's calls run on.
const BULK_LANE: &str = "bulk";

/// A vendor's call gate: how many of its calls run at once, by lane, and when it may be called again.
pub struct Gate {
    shared: Semaphore,
    live: Semaphore,
    bulk: Semaphore,
    not_before: Mutex<Option<Instant>>,
    silent: AtomicBool,
}

/// Where a vendor documents no concurrency limit: bounds sockets only.
pub const SOCKETS: usize = 16;

impl Gate {
    /// `cap` shared permits, at least 2 so bulk holds one and never all.
    pub fn new(cap: usize) -> Self {
        Self {
            shared: Semaphore::new(cap),
            live: Semaphore::new(1),
            bulk: Semaphore::new(cap / 2),
            not_before: Mutex::new(None),
            silent: AtomicBool::new(false),
        }
    }

    /// Whether a composed read's member went unanswered past [`first_page`]
    /// ([`Self::hush`]) and no call has been answered since.
    pub fn silent(&self) -> bool {
        self.silent.load(Ordering::Relaxed)
    }

    /// A composed read's member went unanswered past [`first_page`].
    pub fn hush(&self) {
        self.silent.store(true, Ordering::Relaxed);
    }

    /// `fut` once the read's lane holds its permits and any not-before has
    /// passed; a rate limit it answers holds every later call back.
    ///
    /// # Errors
    /// `RateLimited` where the wait outlasts the lane's [`deadline`] or the
    /// read is no longer wanted (no call made), else `fut`'s own.
    pub async fn call<T>(
        &self,
        fut: impl Future<Output = Result<T, VendorError>>,
    ) -> Result<T, VendorError> {
        let (lane, wanted) = READ
            .try_with(|r| (r.lane, Some(r.wanted.clone())))
            .unwrap_or((Lane::Interactive, None));
        let start = Instant::now();
        let budget = deadline(lane);
        if let (Some(until), Some(budget)) = (self.not_before(), budget)
            && until > start + budget
        {
            return Err(VendorError::RateLimited {
                retry_after_ms: ms(until - start),
            });
        }
        let enter = async {
            while let Some(until) = self.not_before().filter(|u| *u > Instant::now()) {
                tokio::time::sleep_until(until).await;
            }
            self.permits(lane).await
        };
        let permits = match budget {
            None => enter.await,
            Some(budget) => match tokio::time::timeout(budget, enter).await {
                Ok(permits) => permits,
                Err(_) => {
                    let now = Instant::now();
                    let retry_after_ms = self
                        .not_before()
                        .filter(|u| *u > now)
                        .map_or(BUSY_MS, |u| ms(u - now));
                    return Err(VendorError::RateLimited { retry_after_ms });
                }
            },
        };
        if wanted.is_some_and(|w| !w.load(Ordering::Acquire)) {
            return Err(VendorError::RateLimited { retry_after_ms: 0 });
        }
        // A Python source's worker runs each lane's calls one at a time, so
        // on the default lane a bulk read's calls would hold every
        // interactive call behind them, whatever the permits.
        let answer = match lane {
            Lane::Bulk | Lane::Run => taji_python::background(BULK_LANE, fut).await,
            Lane::Live | Lane::Interactive => fut.await,
        };
        self.silent.store(false, Ordering::Relaxed);
        if let Err(
            VendorError::RateLimited { retry_after_ms }
            | VendorError::RateLimitedPart { retry_after_ms, .. },
        ) = &answer
        {
            let until = Instant::now() + Duration::from_millis(*retry_after_ms);
            let mut held = self
                .not_before
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            *held = Some(held.map_or(until, |h| h.max(until)));
        }
        drop(permits);
        answer
    }

    fn not_before(&self) -> Option<Instant> {
        *self
            .not_before
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    async fn permits(&self, lane: Lane) -> Vec<SemaphorePermit<'_>> {
        match lane {
            Lane::Live => vec![held(tokio::select! {
                p = self.live.acquire() => p,
                p = self.shared.acquire() => p,
            })],
            Lane::Interactive => vec![held(self.shared.acquire().await)],
            Lane::Bulk | Lane::Run => {
                let bulk = held(self.bulk.acquire().await);
                vec![bulk, held(self.shared.acquire().await)]
            }
        }
    }
}

/// The semaphores are never closed.
fn held(p: Result<SemaphorePermit<'_>, AcquireError>) -> SemaphorePermit<'_> {
    p.expect("an open semaphore")
}

fn ms(d: Duration) -> u64 {
    u64::try_from(d.as_millis()).unwrap_or(u64::MAX)
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::AtomicUsize;

    use tokio::sync::oneshot;

    use super::*;

    /// Shared permits from the smallest a gate takes to past the largest a
    /// source declares.
    const CAPS: [usize; 9] = [2, 3, 4, SOCKETS, 20, 32, 40, 50, 100];

    fn read(lane: Lane) -> Read {
        Read {
            lane,
            wanted: Arc::new(AtomicBool::new(true)),
        }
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

    #[tokio::test]
    async fn only_a_chart_lane_hedges() {
        assert_eq!(first_page(), Some(FIRST_PAGE));
        for (lane, hedges) in [
            (Lane::Live, true),
            (Lane::Interactive, true),
            (Lane::Bulk, false),
            (Lane::Run, false),
        ] {
            let page = READ.scope(read(lane), async { first_page() }).await;
            assert_eq!(page.is_some(), hedges, "{lane:?}");
        }
    }

    /// A read inside one keeps the outer read's lane.
    #[tokio::test]
    async fn within_keeps_the_running_reads_lane() {
        let inner = within(Lane::Bulk, async { READ.with(|r| r.lane) }).await;
        assert_eq!(inner, Lane::Bulk);
        let nested = READ
            .scope(
                read(Lane::Live),
                within(Lane::Bulk, async { READ.with(|r| r.lane) }),
            )
            .await;
        assert_eq!(nested, Lane::Live);
    }

    #[tokio::test(start_paused = true)]
    async fn a_gate_admits_its_cap_half_of_it_bulk_and_always_a_live_call() {
        for cap in CAPS {
            for (case, holds, next) in [
                (
                    "interactive alone",
                    &[(Lane::Interactive, cap + 1, cap)][..],
                    None,
                ),
                (
                    "bulk alone",
                    &[(Lane::Bulk, cap, cap / 2)][..],
                    Some(Lane::Interactive),
                ),
                (
                    "bulk and interactive at full load",
                    &[
                        (Lane::Bulk, cap * 2, cap / 2),
                        (Lane::Interactive, cap, cap - cap / 2),
                    ][..],
                    Some(Lane::Live),
                ),
            ] {
                let gate = Arc::new(Gate::new(cap));
                let mut releases = Vec::new();
                for &(lane, calls, admitted) in holds {
                    let (release, started) = hold(&gate, lane, calls).await;
                    releases.push(release);
                    assert_eq!(started, admitted, "{case}, cap {cap}: {lane:?}");
                }
                if let Some(lane) = next {
                    let answer = READ.scope(read(lane), gate.call(async { Ok(7) })).await;
                    assert_eq!(answer.unwrap(), 7, "{case}, cap {cap}: {lane:?}");
                }
            }
        }
    }

    /// A source whose facts leave `permits` unset (Coinbase, Kraken, Bitstamp) answered no
    /// interactive or bulk call: its gate had none to give.
    #[tokio::test(start_paused = true)]
    async fn a_gate_of_unset_permits_admits_each_lane() {
        let gate = Arc::new(Gate::new(crate::vendor::Facts::NONE.permits));
        for lane in [Lane::Interactive, Lane::Bulk, Lane::Run] {
            let (_held, started) = hold(&gate, lane, 1).await;
            assert_eq!(started, 1, "{lane:?}");
        }
    }

    #[tokio::test(start_paused = true)]
    async fn not_before_holds() {
        let gate = Gate::new(SOCKETS);
        let limited = READ
            .scope(
                read(Lane::Interactive),
                gate.call(async {
                    Err::<(), _>(VendorError::RateLimited {
                        retry_after_ms: 20_000,
                    })
                }),
            )
            .await;
        assert!(matches!(limited, Err(VendorError::RateLimited { .. })));
        let calls = AtomicUsize::new(0);
        // The not-before ends past a live read's 10 s: refused at once, no call.
        let start = Instant::now();
        let live = READ
            .scope(
                read(Lane::Live),
                gate.call(async {
                    calls.fetch_add(1, Ordering::Relaxed);
                    Ok(())
                }),
            )
            .await;
        assert!(
            matches!(
                live,
                Err(VendorError::RateLimited {
                    retry_after_ms: 20_000
                })
            ),
            "{live:?}"
        );
        assert_eq!(Instant::now(), start);
        assert_eq!(calls.load(Ordering::Relaxed), 0);
        let interactive = READ
            .scope(
                read(Lane::Interactive),
                gate.call(async {
                    calls.fetch_add(1, Ordering::Relaxed);
                    Ok(Instant::now())
                }),
            )
            .await;
        assert_eq!(interactive.unwrap(), start + Duration::from_secs(20));
        assert_eq!(calls.load(Ordering::Relaxed), 1);
    }

    #[tokio::test(start_paused = true)]
    async fn deadline_answers_rate_limited() {
        let gate = Arc::new(Gate::new(4));
        let mut holds = Vec::new();
        // The shared permits first, so the held live call takes the reserved one.
        for lane in [Lane::Bulk, Lane::Bulk, Lane::Interactive, Lane::Interactive] {
            holds.push(held(&gate, lane));
        }
        settle().await;
        holds.push(held(&gate, Lane::Live));
        settle().await;
        assert!(holds.iter().all(|(_, _, s)| s.load(Ordering::Acquire)));
        let calls = AtomicUsize::new(0);
        let start = Instant::now();
        let live = READ
            .scope(
                read(Lane::Live),
                gate.call(async {
                    calls.fetch_add(1, Ordering::Relaxed);
                    Ok(())
                }),
            )
            .await;
        assert!(
            matches!(
                live,
                Err(VendorError::RateLimited {
                    retry_after_ms: BUSY_MS
                })
            ),
            "{live:?}"
        );
        assert_eq!(Instant::now(), start + Duration::from_secs(10));
        assert_eq!(calls.load(Ordering::Relaxed), 0);
    }

    #[tokio::test(start_paused = true)]
    async fn unwanted_makes_no_call() {
        let gate = Gate::new(SOCKETS);
        let calls = AtomicUsize::new(0);
        let gone = Read {
            lane: Lane::Interactive,
            wanted: Arc::new(AtomicBool::new(false)),
        };
        let answer = READ
            .scope(
                gone,
                gate.call(async {
                    calls.fetch_add(1, Ordering::Relaxed);
                    Ok(())
                }),
            )
            .await;
        assert!(matches!(
            answer,
            Err(VendorError::RateLimited { retry_after_ms: 0 })
        ));
        assert_eq!(calls.load(Ordering::Relaxed), 0);
    }

    /// A hushed gate is silent until a call through it is answered, an error
    /// included.
    #[tokio::test]
    async fn a_hushed_gate_is_silent_until_a_call_answers() {
        let gate = Gate::new(SOCKETS);
        assert!(!gate.silent());
        gate.hush();
        assert!(gate.silent());
        let answer = gate
            .call(async { Err::<(), _>(VendorError::NoSource("down".into())) })
            .await;
        assert!(matches!(answer, Err(VendorError::NoSource(_))));
        assert!(!gate.silent());
    }
}
