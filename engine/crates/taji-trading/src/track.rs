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
    use jiff::Timestamp;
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
        NetQuote::new(d(bid), d(ask), Timestamp::UNIX_EPOCH)
    }

    #[test]
    fn a_penny_wide_mid_is_the_passive_side() {
        let (aapl, q) = (it("equity:AAPL"), quote("200.32", "200.33"));
        assert_eq!(priced(Track::Mid, &aapl, Side::Buy, &q), d("200.32"));
        assert_eq!(priced(Track::Mid, &aapl, Side::Sell, &q), d("200.33"));
    }

    #[test]
    fn an_option_mid_rounds_to_its_rung_passively() {
        let (opt, q) = (it("option:AAPL261218C00200000"), quote("3.00", "3.15"));
        assert_eq!(priced(Track::Mid, &opt, Side::Buy, &q), d("3.05"));
        assert_eq!(priced(Track::Mid, &opt, Side::Sell, &q), d("3.10"));
    }

    #[test]
    fn an_index_option_rounds_on_the_rung_the_value_sits_on() {
        let spx = it("option:SPXW261120C06000000");
        let at = |side, bid, ask| priced(Track::Mid, &spx, side, &quote(bid, ask));
        assert_eq!(at(Side::Buy, "3.03", "3.05"), d("3.00"));
        assert_eq!(at(Side::Sell, "2.95", "2.99"), d("3.00"));
        assert_eq!(at(Side::Buy, "2.95", "2.99"), d("2.95"));
        assert_eq!(at(Side::Sell, "3.00", "3.02"), d("3.10"));
    }

    #[test]
    fn a_mid_on_the_grid_and_bid_and_ask_pass_through() {
        let (aapl, q) = (it("equity:AAPL"), quote("200.30", "200.34"));
        assert_eq!(priced(Track::Mid, &aapl, Side::Buy, &q), d("200.32"));
        assert_eq!(priced(Track::Mid, &aapl, Side::Sell, &q), d("200.32"));
        assert_eq!(priced(Track::Bid, &aapl, Side::Buy, &q), d("200.30"));
        assert_eq!(priced(Track::Ask, &aapl, Side::Sell, &q), d("200.34"));
    }

    #[test]
    fn a_pair_with_no_known_tick_takes_the_quotes_decimals() {
        let (coin, q) = (it("crypto:BTC/USD"), quote("100.05", "100.2"));
        assert_eq!(priced(Track::Mid, &coin, Side::Buy, &q), d("100.12"));
        assert_eq!(priced(Track::Mid, &coin, Side::Sell, &q), d("100.13"));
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
