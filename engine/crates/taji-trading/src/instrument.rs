//! What an item is and trades by, from its kind: the class, its
//! [`Facts::table`] facts, whether it prints in 32nds, and whether an order can
//! name it. The chart's `instrument` reads it;
//! a venue-stated multiplier still wins over it in
//! [`crate::TradingModel::per_point`].

use rust_decimal::Decimal;
use taji_brokerage::facts::{self, Facts};
use taji_brokerage::{InstrumentClass, Subject};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Spec {
    pub class: InstrumentClass,
    pub facts: Facts,
    pub thirty_seconds: bool,
    /// `false` for an index, a forex pair and a continuous roll.
    pub orderable: bool,
    /// A future in an exchange's micro product family.
    pub micro: bool,
}

impl Spec {
    /// The one increment; `None` for a laddered contract (an equity, an
    /// option) or one with no tick.
    #[must_use]
    pub fn tick(&self) -> Option<Decimal> {
        match self.facts.ticks.as_ref()?.0.as_slice() {
            [one] => Some(one.increment),
            _ => None,
        }
    }

    /// The increment at `price`: a ladder's rung there, a lone tick itself; `None` with no ticks.
    #[must_use]
    pub fn tick_at(&self, price: Decimal) -> Option<Decimal> {
        Some(self.facts.ticks.as_ref()?.at(price))
    }
}

/// `item`'s spec off its own kind; `None` for a series, which trades by
/// nothing.
#[must_use]
pub fn of_item(item: &Subject) -> Option<Spec> {
    let (class, symbol) = (item.class()?, item.key());
    let (instrument, legs) = match item {
        Subject::Instrument(i) => (Some(i.clone()), None),
        Subject::Spread(legs) => (None, Some(legs.as_slice())),
        _ => (None, None),
    };
    let root = (class == InstrumentClass::Future).then(|| future_root(&symbol));
    // A spread is charted, never ordered (the draft stages its legs); its ladder is its first leg's.
    let first_leg = legs
        .and_then(|legs| legs.first())
        .map(|leg| leg.instrument.clone());
    let facts = match (instrument.or(first_leg), root) {
        (Some(instrument), _) => Facts::table(&instrument),
        (None, Some(root)) => Facts::of_future_root(root),
        (None, None) => Facts::default(),
    };
    Some(Spec {
        class,
        thirty_seconds: root.is_some_and(facts::thirty_seconds),
        orderable: match item {
            Subject::Spread(_) | Subject::Continuous { .. } | Subject::Parent { .. } => false,
            _ => !matches!(class, InstrumentClass::Index | InstrumentClass::Forex),
        },
        micro: root.is_some_and(facts::is_micro),
        facts,
    })
}

/// `price` on `item`'s ticks where Taji knows them, else the cent for an
/// equity or an option, else as given: a cent is no unlisted future's,
/// forex pair's or coin's grid, and the venue refuses an off-tick price in
/// its own words.
#[must_use]
pub fn snap(item: &Subject, price: Decimal) -> Decimal {
    match of_item(item).and_then(|spec| spec.facts.ticks) {
        Some(ticks) => ticks.snap(price),
        None if matches!(
            item.class(),
            Some(InstrumentClass::Equity | InstrumentClass::Option)
        ) =>
        {
            price.round_dp(2)
        }
        None => price,
    }
}

/// `item`'s tick at `price`: its ladder's rung or its one increment;
/// `None` where Taji knows none (a crypto pair, a forex pair, a series),
/// never a rounding grid passed off as a tick.
#[must_use]
pub fn tick_at(item: &Subject, price: Decimal) -> Option<Decimal> {
    of_item(item)?.tick_at(price)
}

/// Why `price` is off `tick`, in the words a place, a reprice and a fallback
/// are refused in; `None` on it.
#[must_use]
pub(crate) fn off_tick(price: Decimal, tick: Decimal) -> Option<String> {
    (!tick.is_zero() && !(price % tick).is_zero()).then(|| {
        format!(
            "{} is off the tick of {}",
            price.normalize(),
            tick.normalize()
        )
    })
}

/// A dated (`6EZ26`) or continuous (`@ES`, `ES1!`, `ES.c.0`) future's root.
fn future_root(symbol: &str) -> &str {
    match taji_brokerage::dated_future_parts(symbol) {
        Some((root, ..)) => root,
        None => symbol.rsplit_once(".c.").map_or_else(
            || {
                symbol
                    .trim_start_matches('@')
                    .trim_end_matches('!')
                    .trim_end_matches(|c: char| c.is_ascii_digit())
            },
            |(root, _)| root,
        ),
    }
}

#[cfg(test)]
mod tests {
    use rust_decimal::Decimal;
    use taji_brokerage::Subject;

    use super::{Spec, off_tick, snap, tick_at};

    fn d(s: &str) -> Decimal {
        s.parse().unwrap()
    }

    fn it(text: &str) -> Subject {
        text.parse().expect("an item")
    }

    fn spec(text: &str) -> Spec {
        super::of_item(&it(text)).expect("a spec")
    }

    #[test]
    fn a_symbols_tick_is_its_ladders_or_none() {
        assert_eq!(tick_at(&it("equity:AAPL"), d("200")), Some(d("0.01")));
        assert_eq!(tick_at(&it("equity:AAPL"), d("0.5")), Some(d("0.0001")));
        assert_eq!(tick_at(&it("future:ESZ26"), d("5000")), Some(d("0.25")));
        assert_eq!(tick_at(&it("crypto:BTC/USD"), d("60000")), None);
        assert_eq!(tick_at(&it("forex:EUR/USD"), d("1.1")), None);
        assert_eq!(tick_at(&it("series:GDP"), d("1")), None);
    }

    /// A listed future keeps its own tick (6E's 0.00005, ZN's 1/64); a share
    /// goes to its ladder; an unlisted future, a forex pair and a coin keep
    /// the price as given.
    #[test]
    fn a_price_snaps_to_its_ticks_else_the_cent_for_a_share_else_as_given() {
        assert_eq!(snap(&it("future:6EZ26"), d("1.08345")), d("1.08345"));
        assert_eq!(snap(&it("future:ZNZ26"), d("110.52")), d("110.515625"));
        assert_eq!(snap(&it("equity:AAPL"), d("200.123")), d("200.12"));
        assert_eq!(snap(&it("future:XYZZ26"), d("1.08345")), d("1.08345"));
        assert_eq!(snap(&it("forex:EUR/USD"), d("1.08345")), d("1.08345"));
        let coin = d("0.000012345678");
        assert_eq!(snap(&it("crypto:BTC/USD"), coin), coin);
    }

    #[test]
    fn the_tick_at_a_price_is_the_ladders_rung() {
        let equity = spec("equity:AAPL");
        assert_eq!(equity.tick_at(d("0.5")), Some(d("0.0001")));
        assert_eq!(equity.tick_at(d("1")), Some(d("0.01")));
        assert_eq!(equity.tick_at(d("100.5")), Some(d("0.01")));
        let option = spec("option:AAPL261218C00200000");
        assert_eq!(option.tick_at(d("2.95")), Some(d("0.01")));
        assert_eq!(option.tick_at(d("3")), Some(d("0.05")));
        assert_eq!(spec("future:ESZ26").tick_at(d("5000")), Some(d("0.25")));
    }

    /// A price off the contract's tick is said so: the venue refuses it.
    #[test]
    fn a_price_off_the_tick_is_named() {
        let ticks = taji_brokerage::facts::Ticks::penny();
        let off = |price: &str| off_tick(d(price), ticks.at(d(price)));
        assert_eq!(off("3.120"), Some("3.12 is off the tick of 0.05".into()));
        assert_eq!(off("3.15"), None);
        assert_eq!(off("2.12"), None);
    }

    #[test]
    fn a_micro_is_named_by_its_root() {
        assert!(spec("future:MESZ26").micro);
        assert!(!spec("future:ESZ26").micro);
        assert!(spec("continuous:@MNQ").micro);
    }

    /// A venue routes a future option (IBKR's `FOP`), so one is orderable; a
    /// roll and a spread are not.
    #[test]
    fn a_future_option_is_orderable() {
        assert!(spec("future_option:NQZ26 C30750").orderable);
        assert!(!spec("continuous:@ES").orderable);
        assert!(!spec("spread:buy:1:AAPL261218C00200000,sell:1:AAPL261218C00210000").orderable);
    }
}
