//! A tick upstream's channel: a `broadcast` whose sender numbers each print,
//! so a receiver that falls behind counts the prints it lost, never a `Shut`
//! or any other frame. A by-order provider's events ride a side channel of
//! its own, bounded and lossless, to the one book attached.

use std::sync::atomic::{AtomicI64, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use tokio::sync::broadcast::{self, error};
use tokio::sync::mpsc;

use super::{OrderEvent, TickEvent};

/// Whether `event` is a print, which a lag counts.
fn is_print(event: &TickEvent) -> bool {
    matches!(event, TickEvent::Trade(_) | TickEvent::OptionPrint(_))
}

/// One frame, with the prints its upstream sent up to and with it.
#[derive(Debug, Clone)]
struct Stamped {
    prints: u64,
    event: TickEvent,
}

/// A tick upstream's sender, as a `broadcast::Sender` is.
#[derive(Debug, Clone)]
pub struct TickTx {
    tx: broadcast::Sender<Stamped>,
    shared: Arc<Shared>,
    /// The attached book's events, where one is ([`Self::with_orders`]).
    orders: Option<mpsc::Sender<OrderEvent>>,
}

/// A [`TickTx`] that keeps its channel open no longer than the strong ones.
#[derive(Debug, Clone)]
pub struct WeakTickTx {
    tx: broadcast::WeakSender<Stamped>,
    shared: Arc<Shared>,
}

/// What a channel's senders and receivers share.
#[derive(Debug)]
struct Shared {
    /// Prints sent so far; held across a send so numbers follow channel order.
    prints: Mutex<u64>,
    /// Subscribes so far ([`TickTx::subscribed`]).
    joins: AtomicU64,
    /// The newest instant the provider heard its vendor ([`TickTx::hear`]).
    heard: AtomicI64,
}

/// A tick upstream's receiver. Its `Lagged(n)` is `n` prints lost, said
/// before the frame it resumes at; a lag over other frames alone says nothing.
#[derive(Debug)]
pub struct TickRx {
    rx: broadcast::Receiver<Stamped>,
    /// The prints sent up to the last frame heard.
    seen: u64,
    /// The frame a lag was said before, boxed: a lag is rare.
    next: Option<Box<TickEvent>>,
    shared: Arc<Shared>,
}

/// A tick upstream's channel keeping `capacity` frames, as
/// `broadcast::channel`.
#[must_use]
pub fn tick_channel(capacity: usize) -> (TickTx, TickRx) {
    let (tx, rx) = broadcast::channel(capacity);
    let tx = TickTx {
        tx,
        shared: Arc::new(Shared {
            prints: Mutex::default(),
            joins: AtomicU64::default(),
            heard: AtomicI64::new(UNHEARD),
        }),
        orders: None,
    };
    let shared = tx.shared.clone();
    (tx, TickRx::new(rx, 0, shared))
}

/// `heard`'s value before the first [`TickTx::hear`].
const UNHEARD: i64 = i64::MIN;

impl TickTx {
    fn count(&self) -> std::sync::MutexGuard<'_, u64> {
        self.shared
            .prints
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// `event` to every receiver, as `broadcast::Sender::send`: how many.
    ///
    /// # Errors
    /// Where no receiver is left.
    pub fn send(&self, event: TickEvent) -> Result<usize, error::SendError<()>> {
        let mut prints = self.count();
        if is_print(&event) {
            *prints += 1;
        }
        let stamped = Stamped {
            prints: *prints,
            event,
        };
        self.tx.send(stamped).map_err(|_| error::SendError(()))
    }

    /// This sender with a book attached, holding `capacity` events; the book's
    /// receiver. A clone made after carries it, a weak one's upgrade does not.
    #[must_use]
    pub fn with_orders(self, capacity: usize) -> (Self, mpsc::Receiver<OrderEvent>) {
        let (orders, rx) = mpsc::channel(capacity);
        (
            Self {
                orders: Some(orders),
                ..self
            },
            rx,
        )
    }

    /// `event` to the attached book, waiting while its channel is full:
    /// nothing is dropped.
    ///
    /// # Errors
    /// Where no book is attached or it is gone.
    pub async fn order(&self, event: OrderEvent) -> Result<(), error::SendError<()>> {
        let orders = self.orders.as_ref().ok_or(error::SendError(()))?;
        orders.send(event).await.map_err(|_| error::SendError(()))
    }

    /// `n` prints lost before this channel heard them (a relay's lag): its
    /// receivers count them at the next frame.
    pub fn lost(&self, n: u64) {
        *self.count() += n;
    }

    /// The vendor was heard at `at_ns` (Taji's clock): kept if the newest.
    /// Never called, [`TickRx::heard`] stays `None`: liveness unknown.
    pub fn hear(&self, at_ns: i64) {
        self.shared.heard.fetch_max(at_ns, Ordering::Relaxed);
    }

    /// A receiver of every frame sent from now on.
    #[must_use]
    pub fn subscribe(&self) -> TickRx {
        let prints = self.count();
        self.shared.joins.fetch_add(1, Ordering::Relaxed);
        TickRx::new(self.tx.subscribe(), *prints, self.shared.clone())
    }

    /// How many receivers [`Self::subscribe`] has made, ever: a join shows
    /// here even where a drop hides it from [`Self::receiver_count`].
    #[must_use]
    pub fn subscribed(&self) -> u64 {
        self.shared.joins.load(Ordering::Relaxed)
    }

    /// The receivers open, as `broadcast::Sender::receiver_count`.
    #[must_use]
    pub fn receiver_count(&self) -> usize {
        self.tx.receiver_count()
    }

    /// Frames sent that a receiver has not yet taken, as `broadcast::Sender::len`.
    #[must_use]
    pub fn queued(&self) -> usize {
        self.tx.len()
    }

    /// A sender that keeps the channel open no longer than the strong ones.
    #[must_use]
    pub fn downgrade(&self) -> WeakTickTx {
        WeakTickTx {
            tx: self.tx.downgrade(),
            shared: self.shared.clone(),
        }
    }
}

impl WeakTickTx {
    /// The sender, while a strong one is left.
    #[must_use]
    pub fn upgrade(&self) -> Option<TickTx> {
        Some(TickTx {
            tx: self.tx.upgrade()?,
            shared: self.shared.clone(),
            orders: None,
        })
    }
}

impl TickRx {
    fn new(rx: broadcast::Receiver<Stamped>, seen: u64, shared: Arc<Shared>) -> Self {
        Self {
            rx,
            seen,
            next: None,
            shared,
        }
    }

    /// The newest instant the provider reported hearing its vendor, or `None`
    /// until it first did.
    #[must_use]
    pub fn heard(&self) -> Option<i64> {
        Some(self.shared.heard.load(Ordering::Relaxed)).filter(|&at| at != UNHEARD)
    }

    /// `stamped`'s frame, else the prints lost before it, its frame kept for
    /// the next call.
    fn account(&mut self, stamped: Stamped) -> Result<TickEvent, u64> {
        let print = u64::from(is_print(&stamped.event));
        let lost = (stamped.prints - print).saturating_sub(self.seen);
        self.seen = stamped.prints;
        if lost == 0 {
            return Ok(stamped.event);
        }
        self.next = Some(Box::new(stamped.event));
        Err(lost)
    }

    /// The next frame, as `broadcast::Receiver::recv`; cancel-safe.
    ///
    /// # Errors
    /// `Lagged(n)` for `n` prints lost; `Closed` once every sender dropped.
    pub async fn recv(&mut self) -> Result<TickEvent, error::RecvError> {
        if let Some(event) = self.next.take() {
            return Ok(*event);
        }
        loop {
            match self.rx.recv().await {
                Ok(stamped) => return self.account(stamped).map_err(error::RecvError::Lagged),
                // The frame resumed at says what was lost.
                Err(error::RecvError::Lagged(_)) => {}
                Err(error::RecvError::Closed) => return Err(error::RecvError::Closed),
            }
        }
    }

    /// As [`Self::recv`], never waiting.
    ///
    /// # Errors
    /// As [`Self::recv`], and `Empty` for nothing yet.
    pub fn try_recv(&mut self) -> Result<TickEvent, error::TryRecvError> {
        if let Some(event) = self.next.take() {
            return Ok(*event);
        }
        loop {
            match self.rx.try_recv() {
                Ok(stamped) => return self.account(stamped).map_err(error::TryRecvError::Lagged),
                Err(error::TryRecvError::Lagged(_)) => {}
                Err(e) => return Err(e),
            }
        }
    }

    /// Frames waiting, a lag's dropped ones included, as
    /// `broadcast::Receiver::len`.
    #[must_use]
    pub fn len(&self) -> usize {
        self.rx.len() + usize::from(self.next.is_some())
    }

    /// Whether nothing waits.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.next.is_none() && self.rx.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn print() -> TickEvent {
        TickEvent::Trade(taji_brokerage::TradeTick {
            symbol: "SPY".into(),
            class: taji_brokerage::InstrumentClass::Equity,
            provider: taji_brokerage::ProviderId::SYNTHETIC,
            price: rust_decimal::Decimal::ONE,
            size: None,
            exchange: None,
            conditions: Vec::new(),
            last_eligible: None,
            aggressor: None,
            off_exchange: None,
            bid: None,
            ask: None,
            side: None,
            ts_event: None,
            ts_init: 0,
            delayed: None,
        })
    }

    fn shut() -> TickEvent {
        TickEvent::Shut("closed".into())
    }

    fn option_print() -> TickEvent {
        TickEvent::OptionPrint(taji_brokerage::read::OptionPrint {
            symbol: "SPY".into(),
            contract: "SPY261218C00600000".into(),
            price: rust_decimal::Decimal::ONE,
            size: None,
            bid: None,
            ask: None,
            multiplier: None,
            exchange: None,
            conditions: None,
            ts_event: 0,
            ts_init: 0,
            delayed: None,
        })
    }

    #[test]
    fn a_receiver_counts_the_prints_it_lost_since_its_subscribe_and_no_other_frame() {
        let lagged = |prints| Err(error::TryRecvError::Lagged(prints));
        for (case, capacity, relay_lost, sent, want) in [
            (
                "3 prints and 3 shuts dropped, the 4 kept starting at a shut",
                4,
                0,
                vec![
                    print(),
                    shut(),
                    print(),
                    shut(),
                    shut(),
                    print(),
                    shut(),
                    print(),
                    print(),
                    shut(),
                ],
                vec![lagged(3), Ok(shut()), Ok(print())],
            ),
            (
                "other frames alone dropped",
                2,
                0,
                vec![shut(), shut(), shut(), print()],
                vec![Ok(shut()), Ok(print())],
            ),
            (
                "a relay's lost prints, at the next frame",
                4,
                5,
                vec![print()],
                vec![lagged(5), Ok(print())],
            ),
            (
                "2 option prints dropped",
                2,
                0,
                vec![
                    option_print(),
                    shut(),
                    option_print(),
                    option_print(),
                    shut(),
                ],
                vec![lagged(2), Ok(option_print())],
            ),
        ] {
            let (tx, mut rx) = tick_channel(capacity);
            if relay_lost > 0 {
                tx.lost(relay_lost);
            }
            for event in sent {
                tx.send(event).unwrap();
            }
            let got: Vec<_> = want.iter().map(|_| rx.try_recv()).collect();
            assert_eq!(got, want, "{case}");
        }

        let (tx, _rx) = tick_channel(4);
        tx.send(print()).unwrap();
        let mut late = tx.subscribe();
        tx.send(print()).unwrap();
        assert_eq!(late.try_recv(), Ok(print()), "a print before the subscribe");
    }

    fn event(order_id: u64) -> OrderEvent {
        OrderEvent {
            ts_event: 0,
            action: crate::vendor::OrderAction::Add,
            order_id,
            bid: true,
            price: rust_decimal::Decimal::ONE,
            size: rust_decimal::Decimal::ONE,
            last: true,
        }
    }

    #[tokio::test]
    async fn order_events_arrive_in_the_order_sent_a_full_channel_waiting_not_dropping() {
        let (tx, _rx) = tick_channel(4);
        let (tx, mut orders) = tx.with_orders(4);
        for id in 1..=3 {
            tx.order(event(id)).await.unwrap();
        }
        for id in 1..=3 {
            assert_eq!(orders.recv().await, Some(event(id)));
        }

        let (tx, _rx) = tick_channel(4);
        let (tx, mut orders) = tx.with_orders(1);
        tx.order(event(1)).await.unwrap();
        let mut second = Box::pin(tx.order(event(2)));
        let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
        assert!(second.as_mut().poll(&mut cx).is_pending());
        assert_eq!(orders.recv().await, Some(event(1)));
        second.await.unwrap();
        assert_eq!(orders.recv().await, Some(event(2)));
    }

    #[tokio::test]
    async fn order_errs_with_no_book_attached_or_one_gone() {
        let (tx, _rx) = tick_channel(4);
        assert!(tx.order(event(1)).await.is_err());
        let (tx, orders) = tx.with_orders(4);
        drop(orders);
        assert!(tx.order(event(1)).await.is_err());
        let weak = tx.downgrade();
        let (_tx, _orders) = tx.with_orders(4);
        assert!(weak.upgrade().unwrap().order(event(1)).await.is_err());
    }

    #[test]
    fn heard_is_the_newest_hear_of_any_sender_and_none_before_the_first() {
        let (tx, rx) = tick_channel(4);
        assert_eq!(rx.heard(), None);
        tx.hear(7);
        tx.hear(3);
        assert_eq!(rx.heard(), Some(7));
        tx.hear(9);
        assert_eq!(rx.heard(), Some(9));

        let (tx, _rx) = tick_channel(4);
        let sub = tx.subscribe();
        let weak = tx.downgrade();
        let (with, _orders) = tx.with_orders(4);
        weak.upgrade().unwrap().hear(5);
        assert_eq!(sub.heard(), Some(5), "off a weak upgrade");
        with.hear(8);
        assert_eq!(sub.heard(), Some(8), "off an orders sender");
        assert_eq!(with.subscribe().heard(), Some(8), "by a later subscriber");
    }
}
