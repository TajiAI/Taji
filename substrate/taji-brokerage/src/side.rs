//! A print's side, one rule for every trade Taji serves (`trades`, `option_flow`):
//! the venue's where it states one; else its distance to the bid and ask standing
//! at it, the nearer side, read only for a valid quote and a price off its exact mid;
//! else the tick rule (Lee–Ready).

use rust_decimal::Decimal;

use crate::read::{Aggressor, QuoteTick, TradeTick};

/// How a side was reached.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SideBy {
    Stated,
    Quote,
    Tick,
}

impl SideBy {
    /// The `side_by` column's word: `stated`, `quote` or `tick`.
    #[must_use]
    pub const fn word(self) -> &'static str {
        match self {
            Self::Stated => "stated",
            Self::Quote => "quote",
            Self::Tick => "tick",
        }
    }
}

/// A print's side: `sign` 1 buyer-initiated, -1 seller-initiated.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TradeSide {
    pub sign: i64,
    pub by: SideBy,
}

/// One ordered tape's tick-rule memory: its last price and the sign of its last change.
#[derive(Debug, Clone, Default)]
pub struct Tape {
    last: Option<Decimal>,
    sign: i64,
}

impl Tape {
    /// `price`'s side by the module's rule; `None` when nothing decides. Every call
    /// advances the tape, whichever branch decides.
    pub fn side(
        &mut self,
        price: Decimal,
        stated: Option<Aggressor>,
        bid: Option<Decimal>,
        ask: Option<Decimal>,
    ) -> Option<TradeSide> {
        if let Some(last) = self.last {
            if price > last {
                self.sign = 1;
            } else if price < last {
                self.sign = -1;
            }
        }
        self.last = Some(price);

        let side = |sign, by| Some(TradeSide { sign, by });
        if let Some(a) = stated {
            let sign = match a {
                Aggressor::Buy => 1,
                Aggressor::Sell => -1,
            };
            return side(sign, SideBy::Stated);
        }
        if let (Some(bid), Some(ask)) = (bid, ask) {
            let off_mid = price * Decimal::TWO - (bid + ask);
            if bid >= Decimal::ZERO && bid < ask && !off_mid.is_zero() {
                let sign = if off_mid.is_sign_positive() { 1 } else { -1 };
                return side(sign, SideBy::Quote);
            }
        }
        (self.sign != 0).then_some(TradeSide {
            sign: self.sign,
            by: SideBy::Tick,
        })
    }
}

/// Each of `ticks`, read in order as one tape, its `side` set ([`Tape::side`])
/// against the last of `quotes` at or before it (each at its `ts_event`, else
/// `ts_init`), that quote read only where its `delayed` is the print's. A print's
/// own `bid` and `ask`, both stated, win over it.
pub fn class_span(ticks: &mut [TradeTick], quotes: &[QuoteTick]) {
    let at = |event: Option<i64>, init: i64| event.unwrap_or(init);
    let mut standing: Vec<&QuoteTick> = quotes.iter().collect();
    standing.sort_by_key(|q| at(q.ts_event, q.ts_init));
    let mut tape = Tape::default();
    for tick in ticks {
        let when = at(tick.ts_event, tick.ts_init);
        let quote = standing
            .partition_point(|q| at(q.ts_event, q.ts_init) <= when)
            .checked_sub(1)
            .map(|last| standing[last])
            .filter(|q| q.delayed == tick.delayed);
        let (bid, ask) = match (tick.bid, tick.ask) {
            (Some(bid), Some(ask)) => (Some(bid), Some(ask)),
            _ => (
                quote.and_then(|q| q.bid_price),
                quote.and_then(|q| q.ask_price),
            ),
        };
        tick.side = tape.side(tick.price, tick.aggressor, bid, ask);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::str::FromStr;

    use Aggressor::{Buy, Sell};
    use SideBy::{Quote, Stated, Tick};

    fn d(s: &str) -> Decimal {
        Decimal::from_str(s).unwrap()
    }

    /// (price, stated, bid, ask) of one print.
    type Step = (
        &'static str,
        Option<Aggressor>,
        Option<&'static str>,
        Option<&'static str>,
    );

    /// A named case: its prints on one tape and the last print's side.
    type Row = (&'static str, Vec<Step>, Option<(i64, SideBy)>);

    /// Against the standing 10 / 10.10 quote.
    fn quoted(price: &'static str) -> Step {
        (price, None, Some("10"), Some("10.10"))
    }

    fn bare(price: &'static str) -> Step {
        (price, None, None, None)
    }

    fn with(price: &'static str, bid: Option<&'static str>, ask: Option<&'static str>) -> Step {
        (price, None, bid, ask)
    }

    /// The side of the last of `steps`, all on one tape.
    fn last(steps: &[Step]) -> Option<(i64, SideBy)> {
        let mut tape = Tape::default();
        let mut out = None;
        for &(p, stated, bid, ask) in steps {
            out = tape.side(d(p), stated, bid.map(d), ask.map(d));
        }
        out.map(|s| (s.sign, s.by))
    }

    /// A print at `ts_event`, of `delayed`.
    fn print(
        price: &str,
        aggressor: Option<Aggressor>,
        ts_event: i64,
        delayed: Option<bool>,
    ) -> TradeTick {
        TradeTick {
            symbol: "SPY".into(),
            class: crate::InstrumentClass::Equity,
            provider: crate::ProviderId::SYNTHETIC,
            price: d(price),
            size: None,
            exchange: None,
            conditions: Vec::new(),
            ts_event: Some(ts_event),
            ts_init: ts_event + 5,
            delayed,
            last_eligible: None,
            aggressor,
            off_exchange: None,
            bid: None,
            ask: None,
            side: None,
        }
    }

    /// `span` sided against `quotes`, each side as `(sign, by)`.
    fn sided(mut span: Vec<TradeTick>, quotes: &[QuoteTick]) -> Vec<Option<(i64, SideBy)>> {
        class_span(&mut span, quotes);
        span.iter()
            .map(|t| t.side.map(|s| (s.sign, s.by)))
            .collect()
    }

    #[test]
    fn a_span_is_one_tape() {
        let span = vec![
            print("10", Some(Buy), 0, None),
            print("10.1", None, 0, None),
            print("10.1", None, 0, None),
            print("9.9", None, 0, None),
        ];
        assert_eq!(
            sided(span, &[]),
            [
                Some((1, Stated)),
                Some((1, Tick)),
                Some((1, Tick)),
                Some((-1, Tick))
            ]
        );
    }

    /// Each print takes the last quote at or before its `ts_event`, of its
    /// `delayed`: tick before the first, and a later quote or another feed's
    /// is never read.
    #[test]
    fn a_span_takes_the_quote_standing_at_each_print() {
        let quote = |ts_event: i64, bid: &str, ask: &str| QuoteTick {
            volume: None,
            day: None,
            symbol: "SPY".into(),
            class: crate::InstrumentClass::Equity,
            provider: crate::ProviderId::SYNTHETIC,
            bid_price: Some(d(bid)),
            ask_price: Some(d(ask)),
            bid_size: None,
            ask_size: None,
            ts_event: Some(ts_event),
            ts_init: ts_event + 5,
            delayed: None,
            halted: None,
            session: None,
        };
        // Out of order: the join reads them by instant.
        let quotes = [quote(5, "10.20", "10.30"), quote(3, "10", "10.10")];
        let span = vec![
            print("10.05", None, 1, None),
            print("10.08", None, 2, None),
            print("10.02", None, 3, None),
            print("10.09", None, 4, Some(true)),
            print("10.21", None, 5, None),
        ];
        assert_eq!(
            sided(span, &quotes),
            [
                None,
                Some((1, Tick)),
                Some((-1, Quote)),
                Some((1, Tick)),
                Some((-1, Quote))
            ]
        );
    }

    /// A print's own bid and ask, both stated, beat the joined quote; one
    /// alone does not.
    #[test]
    fn a_prints_own_quote_wins_over_the_joined_one() {
        let joined = QuoteTick {
            volume: None,
            day: None,
            symbol: "SPY".into(),
            class: crate::InstrumentClass::Equity,
            provider: crate::ProviderId::SYNTHETIC,
            bid_price: Some(d("10")),
            ask_price: Some(d("10.10")),
            bid_size: None,
            ask_size: None,
            ts_event: Some(0),
            ts_init: 5,
            delayed: None,
            halted: None,
            session: None,
        };
        let own = |bid: Option<&str>, ask: Option<&str>| {
            let mut t = print("10.20", None, 1, None);
            (t.bid, t.ask) = (bid.map(d), ask.map(d));
            t
        };
        // 10.20 is at the joined ask (a buy) but at the own bid (a sell).
        let span = vec![
            own(Some("10.20"), Some("10.30")),
            own(Some("10.20"), None),
            own(None, None),
        ];
        assert_eq!(
            sided(span, &[joined]),
            [Some((-1, Quote)), Some((1, Quote)), Some((1, Quote))]
        );
    }

    #[test]
    fn the_rule() {
        let rows: Vec<Row> = vec![
            (
                "stated buy",
                vec![("9.90", Some(Buy), Some("10"), Some("10.10"))],
                Some((1, Stated)),
            ),
            (
                "stated sell",
                vec![("10.20", Some(Sell), Some("10"), Some("10.10"))],
                Some((-1, Stated)),
            ),
            ("at the ask", vec![quoted("10.10")], Some((1, Quote))),
            ("above the ask", vec![quoted("10.12")], Some((1, Quote))),
            ("nearer the ask", vec![quoted("10.06")], Some((1, Quote))),
            ("nearer the bid", vec![quoted("10.04")], Some((-1, Quote))),
            ("at the bid", vec![quoted("10.00")], Some((-1, Quote))),
            ("below the bid", vec![quoted("9.98")], Some((-1, Quote))),
            (
                "mid after a rise",
                vec![bare("10.00"), quoted("10.05")],
                Some((1, Tick)),
            ),
            (
                "mid after a fall",
                vec![bare("10.07"), quoted("10.05")],
                Some((-1, Tick)),
            ),
            ("mid as the first", vec![quoted("10.05")], None),
            (
                "a zero bid is valid",
                vec![with("0.04", Some("0"), Some("0.05"))],
                Some((1, Quote)),
            ),
            (
                "locked",
                vec![bare("10.00"), with("10.05", Some("10"), Some("10"))],
                Some((1, Tick)),
            ),
            (
                "crossed",
                vec![bare("10.00"), with("10.05", Some("10.10"), Some("10"))],
                Some((1, Tick)),
            ),
            (
                "no bid",
                vec![bare("10.00"), with("10.05", None, Some("10.10"))],
                Some((1, Tick)),
            ),
            (
                "no ask",
                vec![bare("10.00"), with("10.05", Some("10"), None)],
                Some((1, Tick)),
            ),
            (
                "negative bid",
                vec![bare("10.00"), with("10.05", Some("-0.01"), Some("10.10"))],
                Some((1, Tick)),
            ),
            ("up", vec![bare("10.00"), bare("10.05")], Some((1, Tick))),
            ("down", vec![bare("10.05"), bare("10.00")], Some((-1, Tick))),
            (
                "equal after up",
                vec![bare("10.00"), bare("10.05"), bare("10.05")],
                Some((1, Tick)),
            ),
            (
                "equal at the start",
                vec![bare("10.00"), bare("10.00")],
                None,
            ),
            (
                "the tape advances on a stated print",
                vec![("10.00", Some(Buy), None, None), bare("9.90")],
                Some((-1, Tick)),
            ),
            (
                "the zero-tick keeps a quote-classed change",
                vec![bare("10.00"), quoted("10.10"), bare("10.10")],
                Some((1, Tick)),
            ),
        ];
        for (name, steps, want) in rows {
            assert_eq!(last(&steps), want, "{name}");
        }
    }
}
