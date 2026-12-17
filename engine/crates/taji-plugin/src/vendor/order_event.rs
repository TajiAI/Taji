//! A by-order book's events, as a provider sends them down its
//! [`TickTx::order`](super::TickTx::order) side channel to the book the kernel
//! builds. Never a wire shape: no client, plugin or route sees one.

use rust_decimal::Decimal;

/// One order-book event of one symbol, as its venue states it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct OrderEvent {
    /// The venue's stamp, ns.
    pub ts_event: i64,
    /// What it does to the book.
    pub action: OrderAction,
    /// 0 on `Clear`, `Gap`, `Nothing`.
    pub order_id: u64,
    /// Read on `Add`, `Modify`.
    pub bid: bool,
    /// Read on `Add`, `Modify`.
    pub price: Decimal,
    /// `Add`: its size. `Modify`: its new size. `Reduce`: the size removed.
    /// `Fill`: the size traded.
    pub size: Decimal,
    /// The book is whole once this event is applied.
    pub last: bool,
}

/// What an [`OrderEvent`] does to the book.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OrderAction {
    /// Every order of the symbol is gone; a snapshot follows.
    Clear,
    /// Events before this one may be missing.
    Gap,
    /// A new resting order.
    Add,
    /// The order's price and size are now these; an unknown id is an `Add`.
    Modify,
    /// `size` leaves the order; at zero it is gone.
    Reduce,
    /// The whole order is gone.
    Remove,
    /// `size` of the order traded; the book changes by the `Reduce`, `Remove`
    /// or `Modify` that follows.
    Fill,
    /// No change; sent only to carry `last`.
    Nothing,
}
