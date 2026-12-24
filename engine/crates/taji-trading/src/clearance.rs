//! One check between a close and every other order of its symbol: an order holds
//! a [`Clearance`] from before it reads a price, or cancels what it stands in
//! for, until its answer, and [`crate::TradingRoot::place_phased`] sends nothing
//! without one. None is given while a close it would cross is out
//! ([`CloseOut`]), and that close first waits for each given before it
//! ([`CloseOut::waits_on`]).

use std::collections::BTreeMap;
use std::collections::btree_map::Entry;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use stadium::actor::order_legs;
use taji_brokerage::intent::{OrderKind, Side};
use uuid::Uuid;

use crate::error::TradingError;

/// What an order going out is to a close of its symbol.
#[derive(Debug, Clone)]
enum Going {
    /// A new order under its id: barred by a close on the side it trades a symbol
    /// on alone, both trading the same shares, and waited on until the book reads
    /// it.
    New(Uuid, Box<OrderKind>),
    /// What stands in for orders on these symbols a close withdraws whichever
    /// their side, or is several orders: barred by any close, and waited on until
    /// it is answered. With the one order it places, where it places one.
    InStead(Vec<String>, Option<(Uuid, Box<OrderKind>)>),
}

#[derive(Debug, Default)]
struct Out {
    /// The number the next one out takes.
    next: u64,
    /// The side and number of each close out, by account and symbol.
    closes: BTreeMap<(String, String), (Side, u64)>,
    /// Each order going out, by its number, with its account.
    going: BTreeMap<u64, (String, Going)>,
}

/// Every close and order going out, on every account.
#[derive(Debug, Clone, Default)]
pub(crate) struct Clearances(Arc<Mutex<Out>>);

impl Clearances {
    /// A leaf lock: nothing else is taken under it.
    fn lock(&self) -> MutexGuard<'_, Out> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// `kind` under `id` may go out on `account`.
    ///
    /// # Errors
    /// `Refused` while a close of one of its symbols is out on its side.
    pub(crate) fn new_order(
        &self,
        account: &str,
        id: Uuid,
        kind: &OrderKind,
    ) -> Result<Clearance, TradingError> {
        self.clear(account, Going::New(id, Box::new(kind.clone())))
    }

    /// What stands in for orders resting or held on `symbols` may go out,
    /// `order` the one order it places.
    ///
    /// # Errors
    /// `Refused` while a close of one of them is out.
    pub(crate) fn in_stead(
        &self,
        account: &str,
        symbols: Vec<String>,
        order: Option<(Uuid, &OrderKind)>,
    ) -> Result<Clearance, TradingError> {
        let order = order.map(|(id, kind)| (id, Box::new(kind.clone())));
        self.clear(account, Going::InStead(symbols, order))
    }

    fn clear(&self, account: &str, going: Going) -> Result<Clearance, TradingError> {
        let mut out = self.lock();
        let close = |on: &String| out.closes.get(&(account.to_string(), on.clone()));
        let barred = match &going {
            Going::New(_, kind) => (order_legs(kind).into_iter())
                .map(|(on, side)| (on.id(), side))
                .find(|(on, side)| close(on).is_some_and(|(closes, _)| closes == side))
                .map(|(on, _)| on),
            Going::InStead(symbols, _) => symbols.iter().find(|on| close(on).is_some()).cloned(),
        };
        if let Some(symbol) = barred {
            return Err(TradingError::Refused(format!(
                "a close of {symbol} is in flight; nothing sent"
            )));
        }
        let number = out.number();
        out.going.insert(number, (account.to_string(), going));
        Ok(Clearance(Some((self.clone(), number))))
    }

    /// `account`'s close of `symbol` going out on `side`; `None` while another is.
    pub(crate) fn close(&self, account: &str, symbol: &str, side: Side) -> Option<CloseOut> {
        let mut out = self.lock();
        let number = out.number();
        match (out.closes).entry((account.to_string(), symbol.to_string())) {
            Entry::Occupied(_) => None,
            Entry::Vacant(seat) => {
                seat.insert((side, number));
                Some(CloseOut {
                    clearances: self.clone(),
                    account: account.to_string(),
                    symbol: symbol.to_string(),
                    number,
                })
            }
        }
    }

    /// Whether a close of `account`'s position in `symbol` is out.
    pub(crate) fn closing(&self, account: &str, symbol: &str) -> bool {
        (self.lock().closes).contains_key(&(account.to_string(), symbol.to_string()))
    }

    /// `(symbol, account)` of every close out.
    #[cfg(test)]
    pub(crate) fn closes(&self) -> Vec<(String, String)> {
        (self.lock().closes.keys())
            .map(|(account, symbol)| (symbol.clone(), account.clone()))
            .collect()
    }

    fn end_close(&self, account: &str, symbol: &str) {
        (self.lock().closes).remove(&(account.to_string(), symbol.to_string()));
    }

    /// Seats or clears a long's close, for a test across the crate edge.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_closing(&self, account: &str, symbol: &str, on: bool) {
        if on {
            std::mem::forget(self.close(account, symbol, Side::Sell));
        } else {
            self.end_close(account, symbol);
        }
    }
}

impl Out {
    fn number(&mut self) -> u64 {
        self.next += 1;
        self.next
    }
}

/// One order's leave to go out, given back when dropped.
#[derive(Debug)]
#[must_use = "a close waits only while it is held"]
pub(crate) struct Clearance(Option<(Clearances, u64)>);

impl Clearance {
    /// For what no close waits on and none bars: a close's own order, what it
    /// puts back, and an id already journaled, which the actor answers without
    /// sending.
    pub(crate) fn exempt() -> Self {
        Self(None)
    }

    /// Each order cleared before this one on its account and still going out,
    /// new or in another's stead, once an id: two at once never each miss the
    /// other.
    pub(crate) fn before(&self) -> Vec<(Uuid, OrderKind)> {
        let Some((clearances, number)) = &self.0 else {
            return Vec::new();
        };
        let out = clearances.lock();
        let Some((account, _)) = out.going.get(number) else {
            return Vec::new();
        };
        let before: BTreeMap<Uuid, OrderKind> = (out.going.range(..number))
            .filter(|(_, (on, _))| on == account)
            .filter_map(|(_, (_, going))| match going {
                Going::New(id, kind) | Going::InStead(_, Some((id, kind))) => {
                    Some((*id, (**kind).clone()))
                }
                Going::InStead(_, None) => None,
            })
            .collect();
        before.into_iter().collect()
    }
}

impl Drop for Clearance {
    fn drop(&mut self) {
        if let Some((clearances, number)) = &self.0 {
            clearances.lock().going.remove(number);
        }
    }
}

/// One close out: until it is dropped, nothing it bars goes out.
#[derive(Debug)]
pub(crate) struct CloseOut {
    clearances: Clearances,
    account: String,
    symbol: String,
    number: u64,
}

impl CloseOut {
    /// Whether an order on its symbol was cleared before it and is not answered
    /// yet, nor, a new one, `booked`.
    pub(crate) fn waits_on(&self, booked: impl Fn(Uuid) -> bool) -> bool {
        // `booked` reads the book: never under the lock.
        let before: Vec<Going> = (self.clearances.lock().going.range(..self.number))
            .filter(|(_, (account, _))| *account == self.account)
            .map(|(_, (_, going))| going.clone())
            .collect();
        before.into_iter().any(|going| match going {
            Going::New(id, kind) => {
                (order_legs(&kind).iter()).any(|(on, _)| on.id() == self.symbol) && !booked(id)
            }
            Going::InStead(symbols, _) => symbols.contains(&self.symbol),
        })
    }
}

impl Drop for CloseOut {
    fn drop(&mut self) {
        self.clearances.end_close(&self.account, &self.symbol);
    }
}

#[cfg(test)]
mod tests {
    use taji_brokerage::intent::Instrument;

    use super::*;

    fn market(symbol: &str, side: Side) -> OrderKind {
        let instrument = Instrument::of_symbol(symbol).expect("a symbol");
        crate::model::market_kind(instrument, side, rust_decimal::Decimal::ONE, None)
    }

    #[test]
    fn a_close_bars_its_side_and_whatever_stands_in_for_an_order() {
        let out = Clearances::default();
        let id = Uuid::nil();
        let close = out.close("a", "AMD", Side::Sell).expect("none is out");
        assert!(out.close("a", "AMD", Side::Sell).is_none(), "one a symbol");
        let refused = (out.new_order("a", id, &market("AMD", Side::Sell))).expect_err("its side");
        assert_eq!(
            refused.to_string(),
            "refused: a close of AMD is in flight; nothing sent"
        );
        assert!(
            out.in_stead("a", vec!["SPY".into(), "AMD".into()], None)
                .is_err()
        );

        assert!(out.new_order("a", id, &market("AMD", Side::Buy)).is_ok());
        assert!(out.new_order("a", id, &market("SPY", Side::Sell)).is_ok());
        assert!(out.new_order("b", id, &market("AMD", Side::Sell)).is_ok());
        drop(close);
        assert!(out.in_stead("a", vec!["AMD".into()], None).is_ok());
    }

    /// Of two going out at once the later is told of the earlier, never the
    /// other way: its own account's, once however often it was cleared, until it
    /// is answered.
    #[test]
    fn an_order_is_told_of_each_cleared_before_it() {
        let out = Clearances::default();
        let sell = market("AMD", Side::Sell);
        let new = |account, id| (out.new_order(account, Uuid::from_u128(id), &sell)).expect("free");
        let first = new("a", 1);
        let again = new("a", 1);
        let _elsewhere = new("b", 2);
        let id = Uuid::from_u128;
        let instead = |order| (out.in_stead("a", vec!["AMD".into()], order)).expect("free");
        let _several = instead(None);
        let one = instead(Some((id(4), &sell)));
        let second = new("a", 3);
        assert_eq!(first.before(), []);
        assert_eq!(
            second.before(),
            [(id(1), sell.clone()), (id(4), sell.clone())],
            "one that stands in for another is an order too"
        );
        drop((first, again, one));
        assert_eq!(second.before(), []);
        assert_eq!(Clearance::exempt().before(), []);
    }

    #[test]
    fn a_close_waits_for_what_was_cleared_before_it() {
        let out = Clearances::default();
        let id = Uuid::from_u128(1);
        let elsewhere = out.in_stead("a", vec!["SPY".into()], None);
        let new = out.new_order("a", id, &market("AMD", Side::Buy));
        let instead = out.in_stead("a", vec!["AMD".into()], None);
        let close = out.close("a", "AMD", Side::Sell).expect("none is out");
        assert!(close.waits_on(|_| true), "what stands in, until answered");
        drop(instead);
        assert!(close.waits_on(|_| false), "a new order, until booked");
        assert!(!close.waits_on(|booked| booked == id));
        drop(new);
        let after = out.new_order("a", id, &market("AMD", Side::Buy));
        assert!(!close.waits_on(|_| false), "none cleared after it");
        drop((after, elsewhere));
    }
}
