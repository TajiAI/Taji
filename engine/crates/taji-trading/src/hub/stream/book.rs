//! A by-order provider's `depth` upstream: its order events fold into one
//! [`OrderBook`] inside the upstream, ahead of the broadcast, and the book
//! goes out whole on a [`FRAME`] grid. The provider-to-book hop is lossless
//! and bounded ([`ORDERS_HELD`]): a stalled book backpressures the provider.
//! What its provider heard passes on each tick; a joiner's book is the held
//! stage's ([`super::held`]).

use std::time::Duration;

use taji_brokerage::ProviderId;
use taji_plugin::vendor::{OrderAction, OrderEvent};
use tokio::sync::{broadcast, mpsc};

use super::{Aborts, TICK_DEPTH, TickAsk, TickEvent, TickRx, TickTx, tick_channel};
use crate::error::TradingError;
use crate::hub::{Hub, now_ns};
use crate::order_book::OrderBook;

/// Order events a book holds unapplied before its provider waits.
const ORDERS_HELD: usize = 65_536;

/// The book's cadence: a time grid, never every event.
pub(super) const FRAME: Duration = Duration::from_millis(100);

impl Hub {
    /// `provider`'s task sending `ask`'s depth as order events, framed onto
    /// `tx` by a book of this upstream's own.
    pub(super) fn open_book(
        &self,
        ask: &TickAsk,
        provider: ProviderId,
        tx: TickTx,
    ) -> Result<tokio::task::AbortHandle, TradingError> {
        let (inner, rx) = tick_channel(TICK_DEPTH);
        let (inner, orders) = inner.with_orders(ORDERS_HELD);
        let task = Aborts(self.source_ticks(ask, provider, inner)?);
        let book = OrderBook::new(ask.symbol());
        Ok(self
            .runtime
            .spawn(framed(task, rx, orders, tx, book))
            .abort_handle())
    }
}

/// Applies each order event to `book` and forwards every other event onto
/// `tx`, ending after a terminal one; frames the book once a [`FRAME`] tick
/// has passed and it changed and is whole. A `Shut` goes out behind the
/// book's last frame, and no frame follows it until an order event changes
/// the book.
async fn framed(
    _task: Aborts,
    mut rx: TickRx,
    mut orders: mpsc::Receiver<OrderEvent>,
    tx: TickTx,
    mut book: OrderBook,
) {
    let mut grid = tokio::time::interval(FRAME);
    grid.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    // A tick passed since the last frame.
    let mut due = false;
    // A `Shut` went out and no order has changed the book since.
    let mut shut = false;
    loop {
        tokio::select! {
            Some(event) = orders.recv() => {
                book.apply(&event);
                if matches!(
                    event.action,
                    OrderAction::Add
                        | OrderAction::Modify
                        | OrderAction::Reduce
                        | OrderAction::Remove
                        | OrderAction::Clear
                ) {
                    shut = false;
                }
            }
            event = rx.recv() => {
                let event = match event {
                    Ok(end @ (TickEvent::Lapsed(_) | TickEvent::Refused { .. } | TickEvent::PlanRefused(_))) => {
                        let _ = tx.send(end);
                        return;
                    }
                    Ok(TickEvent::Shut(reason)) => {
                        if book.ready() && tx.send(TickEvent::Batch(book.frame(now_ns()))).is_err() {
                            return;
                        }
                        shut = true;
                        TickEvent::Shut(reason)
                    }
                    Ok(event) => event,
                    Err(broadcast::error::RecvError::Lagged(n)) => {
                        tx.lost(n);
                        continue;
                    }
                    Err(broadcast::error::RecvError::Closed) => {
                        let _ = tx.send(TickEvent::Lapsed("the book's upstream ended".into()));
                        return;
                    }
                };
                if tx.send(event).is_err() {
                    return;
                }
                continue;
            }
            _ = grid.tick() => {
                if let Some(at) = rx.heard() {
                    tx.hear(at);
                }
                due = true;
            }
        }
        if due && !shut && book.ready() {
            if tx.send(TickEvent::Batch(book.frame(now_ns()))).is_err() {
                return;
            }
            due = false;
        }
    }
}
