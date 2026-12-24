//! The side of its live quote a draft's limit follows until Send: [`Track::price`]
//! for a lone instrument, [`Track::net`] for a spread.

use rust_decimal::Decimal;
use taji_brokerage::facts::Ticks;
use taji_brokerage::intent::Side;
use taji_brokerage::spread::NetQuote;
use taji_brokerage::{InstrumentClass, Subject};

/// The side of its live quote a draft's limit follows.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize, schemars::JsonSchema,
)]
#[serde(rename_all = "lowercase")]
pub enum Track {
    Bid,
    Mid,
    Ask,
}

impl Track {
    /// A lone instrument's limit at this side of `quote`, on `ticks` (`item`'s ladder), the passive tick where it falls between two.
    #[must_use]
    pub fn price(
        self,
        item: &Subject,
        ticks: Option<&Ticks>,
        side: Side,
        quote: &NetQuote,
    ) -> Decimal {
        let value = match self {
            Self::Bid => quote.bid,
            Self::Mid => quote.mid,
            Self::Ask => quote.ask,
        };
        let tick = ticks
            .map(|ticks| ticks.at(value))
            .or_else(|| {
                matches!(
                    item.class(),
                    Some(InstrumentClass::Equity | InstrumentClass::Option)
                )
                .then(|| Decimal::new(1, 2))
            })
            .unwrap_or_else(|| Decimal::new(1, quote.bid.scale().max(quote.ask.scale())));
        let steps = value / tick;
        if steps.fract().is_zero() {
            return value;
        }
        let steps = match side {
            Side::Buy => steps.floor(),
            Side::Sell => steps.ceil(),
        };
        steps * tick
    }

    /// A spread's signed net (negative a credit) at this side of `quote`, off the grid; `None` for
    /// Bid or Ask on a net straddling zero, where the side would flip with the mid's sign.
    #[must_use]
    pub fn net(self, quote: &NetQuote) -> Option<Decimal> {
        if self != Self::Mid && quote.bid < Decimal::ZERO && quote.ask > Decimal::ZERO {
            return None;
        }
        Some(match (self, quote.mid < Decimal::ZERO) {
            (Self::Mid, _) => quote.mid,
            (Self::Bid, false) | (Self::Ask, true) => quote.bid,
            (Self::Ask, false) | (Self::Bid, true) => quote.ask,
        })
    }
}

#[cfg(test)]
mod tests {
    use rust_decimal::Decimal;
    use taji_brokerage::Subject;
    use taji_brokerage::intent::Side;
    use taji_brokerage::spread::NetQuote;

    use super::Track;
    use crate::instrument::of_item;

    fn d(s: &str) -> Decimal {
        s.parse().unwrap()
    }

    fn it(text: &str) -> Subject {
        text.parse().expect("an item")
    }

    /// `track`'s price on Taji's table ladder for `item`.
    fn priced(track: Track, item: &Subject, side: Side, q: &NetQuote) -> Decimal {
        let ticks = of_item(item).and_then(|spec| spec.facts.ticks);
        track.price(item, ticks.as_ref(), side, q)
    }

    fn quote(bid: &str, ask: &str) -> NetQuote {
        NetQuote::new(d(bid), d(ask), None)
    }

    #[test]
    fn price_rounds_passively_on_the_instruments_tick_ladder() {
        for (case, track, item, side, bid, ask, want) in [
            (
                "penny-wide equity mid buy",
                Track::Mid,
                "equity:AAPL",
                Side::Buy,
                "200.32",
                "200.33",
                "200.32",
            ),
            (
                "penny-wide equity mid sell",
                Track::Mid,
                "equity:AAPL",
                Side::Sell,
                "200.32",
                "200.33",
                "200.33",
            ),
            (
                "option mid buy on rung",
                Track::Mid,
                "option:AAPL261218C00200000",
                Side::Buy,
                "3.00",
                "3.15",
                "3.05",
            ),
            (
                "option mid sell on rung",
                Track::Mid,
                "option:AAPL261218C00200000",
                Side::Sell,
                "3.00",
                "3.15",
                "3.10",
            ),
            (
                "index option mid buy above $3",
                Track::Mid,
                "option:SPXW261120C06000000",
                Side::Buy,
                "3.03",
                "3.05",
                "3.00",
            ),
            (
                "index option mid sell below $3",
                Track::Mid,
                "option:SPXW261120C06000000",
                Side::Sell,
                "2.95",
                "2.99",
                "3.00",
            ),
            (
                "index option mid buy below $3",
                Track::Mid,
                "option:SPXW261120C06000000",
                Side::Buy,
                "2.95",
                "2.99",
                "2.95",
            ),
            (
                "index option mid sell above $3",
                Track::Mid,
                "option:SPXW261120C06000000",
                Side::Sell,
                "3.00",
                "3.02",
                "3.10",
            ),
            (
                "mid on grid buy",
                Track::Mid,
                "equity:AAPL",
                Side::Buy,
                "200.30",
                "200.34",
                "200.32",
            ),
            (
                "mid on grid sell",
                Track::Mid,
                "equity:AAPL",
                Side::Sell,
                "200.30",
                "200.34",
                "200.32",
            ),
            (
                "bid pass-through",
                Track::Bid,
                "equity:AAPL",
                Side::Buy,
                "200.30",
                "200.34",
                "200.30",
            ),
            (
                "ask pass-through",
                Track::Ask,
                "equity:AAPL",
                Side::Sell,
                "200.30",
                "200.34",
                "200.34",
            ),
            (
                "unknown-tick crypto mid buy",
                Track::Mid,
                "crypto:BTC/USD",
                Side::Buy,
                "100.05",
                "100.2",
                "100.12",
            ),
            (
                "unknown-tick crypto mid sell",
                Track::Mid,
                "crypto:BTC/USD",
                Side::Sell,
                "100.05",
                "100.2",
                "100.13",
            ),
        ] {
            assert_eq!(
                priced(track, &it(item), side, &quote(bid, ask)),
                d(want),
                "{case}"
            );
        }
    }

    #[test]
    fn a_nets_sides_follow_its_sign() {
        let credit = quote("-1.10", "-1.00");
        assert_eq!(Track::Bid.net(&credit), Some(d("-1.00")));
        assert_eq!(Track::Ask.net(&credit), Some(d("-1.10")));
        assert_eq!(Track::Mid.net(&credit), Some(d("-1.05")));
        let debit = quote("1.00", "1.10");
        assert_eq!(Track::Bid.net(&debit), Some(d("1.00")));
        assert_eq!(Track::Ask.net(&debit), Some(d("1.10")));
        assert_eq!(Track::Mid.net(&debit), Some(d("1.05")));
    }
}
