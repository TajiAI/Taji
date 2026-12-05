//! A tick upstream's channel: a `broadcast` whose sender numbers each print,
//! so a receiver that falls behind counts the prints it lost, never a `Shut`
//! or any other frame.

use std::sync::{Arc, Mutex, PoisonError};

use tokio::sync::broadcast::{self, error};

use super::TickEvent;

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
    /// Prints sent so far; held across a send so numbers follow channel order.
    prints: Arc<Mutex<u64>>,
}

/// A [`TickTx`] that keeps its channel open no longer than the strong ones.
#[derive(Debug, Clone)]
pub struct WeakTickTx {
    tx: broadcast::WeakSender<Stamped>,
    prints: Arc<Mutex<u64>>,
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
}

/// A tick upstream's channel keeping `capacity` frames, as
/// `broadcast::channel`.
#[must_use]
pub fn tick_channel(capacity: usize) -> (TickTx, TickRx) {
    let (tx, rx) = broadcast::channel(capacity);
    let tx = TickTx {
        tx,
        prints: Arc::default(),
    };
    (tx, TickRx::new(rx, 0))
}

impl TickTx {
    fn count(&self) -> std::sync::MutexGuard<'_, u64> {
        self.prints.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// `event` to every receiver, as `broadcast::Sender::send`: how many.
    ///
    /// # Errors
    /// Where no receiver is left.
    pub fn send(&self, event: TickEvent) -> Result<usize, error::SendError<()>> {
        let mut prints = self.count();
        if matches!(event, TickEvent::Trade(_)) {
            *prints += 1;
        }
        let stamped = Stamped {
            prints: *prints,
            event,
        };
        self.tx.send(stamped).map_err(|_| error::SendError(()))
    }

    /// `n` prints lost before this channel heard them (a relay's lag): its
    /// receivers count them at the next frame.
    pub fn lost(&self, n: u64) {
        *self.count() += n;
    }

    /// A receiver of every frame sent from now on.
    #[must_use]
    pub fn subscribe(&self) -> TickRx {
        let prints = self.count();
        TickRx::new(self.tx.subscribe(), *prints)
    }

    /// The receivers open, as `broadcast::Sender::receiver_count`.
    #[must_use]
    pub fn receiver_count(&self) -> usize {
        self.tx.receiver_count()
    }

    /// A sender that keeps the channel open no longer than the strong ones.
    #[must_use]
    pub fn downgrade(&self) -> WeakTickTx {
        WeakTickTx {
            tx: self.tx.downgrade(),
            prints: self.prints.clone(),
        }
    }
}

impl WeakTickTx {
    /// The sender, while a strong one is left.
    #[must_use]
    pub fn upgrade(&self) -> Option<TickTx> {
        Some(TickTx {
            tx: self.tx.upgrade()?,
            prints: self.prints.clone(),
        })
    }
}

impl TickRx {
    fn new(rx: broadcast::Receiver<Stamped>, seen: u64) -> Self {
        Self {
            rx,
            seen,
            next: None,
        }
    }

    /// `stamped`'s frame, else the prints lost before it, its frame kept for
    /// the next call.
    fn heard(&mut self, stamped: Stamped) -> Result<TickEvent, u64> {
        let print = u64::from(matches!(stamped.event, TickEvent::Trade(_)));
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
                Ok(stamped) => return self.heard(stamped).map_err(error::RecvError::Lagged),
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
                Ok(stamped) => return self.heard(stamped).map_err(error::TryRecvError::Lagged),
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

    #[test]
    fn a_lag_counts_the_prints_it_dropped_alone() {
        let (tx, mut rx) = tick_channel(4);
        // 3 prints and 3 shuts dropped; the 4 kept start at a shut.
        for event in [print(), shut(), print(), shut(), shut(), print()] {
            tx.send(event).unwrap();
        }
        for event in [shut(), print(), print(), shut()] {
            tx.send(event).unwrap();
        }
        assert_eq!(rx.try_recv(), Err(error::TryRecvError::Lagged(3)));
        assert_eq!(rx.try_recv(), Ok(shut()));
        assert_eq!(rx.try_recv(), Ok(print()));
    }

    #[test]
    fn a_lag_over_other_frames_alone_says_nothing() {
        let (tx, mut rx) = tick_channel(2);
        for event in [shut(), shut(), shut(), print()] {
            tx.send(event).unwrap();
        }
        assert_eq!(rx.try_recv(), Ok(shut()));
        assert_eq!(rx.try_recv(), Ok(print()));
    }

    #[test]
    fn a_relays_lost_prints_are_counted_at_the_next_frame() {
        let (tx, mut rx) = tick_channel(4);
        tx.lost(5);
        tx.send(print()).unwrap();
        assert_eq!(rx.try_recv(), Err(error::TryRecvError::Lagged(5)));
        assert_eq!(rx.try_recv(), Ok(print()));
    }

    #[test]
    fn a_late_receiver_counts_from_its_subscribe() {
        let (tx, _rx) = tick_channel(4);
        tx.send(print()).unwrap();
        let mut late = tx.subscribe();
        tx.send(print()).unwrap();
        assert_eq!(late.try_recv(), Ok(print()));
    }
}
