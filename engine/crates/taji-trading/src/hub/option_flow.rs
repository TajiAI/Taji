//! `get/option_flow`'s rows: each [`OptionPrint`] as its row, the kernel's side and premium
//! on it, a span's answer folded through one [`Flow`] ([`classed`]) and a live hold's prints
//! fed one by one through its own (`hub::stream`). The side is [`taji_brokerage::side`]'s
//! rule, one tape per contract; the OPRA letters of [`UNQUOTED`] (cancels, late or
//! out-of-sequence prints, multi-leg prints) are not read against the single-leg quote and
//! leave their contract's tape unmoved. The exclusion reads OPRA letters only, so a source
//! that states its own ids has those prints classed.

use std::collections::HashMap;

use chrono::NaiveDate;
use taji_brokerage::read::OptionPrint;
use taji_brokerage::reference::option_flow::Row;
use taji_brokerage::side::Tape;
use taji_brokerage::{Instrument, OptionRight};

/// OPRA letters whose price is not read against the single-leg quote: cancels A C E G;
/// late or out of sequence B D F H; multi-leg f..=t; legacy multi-leg K L M P Q.
const UNQUOTED: &[&str] = &[
    "A", "C", "E", "G", "B", "D", "F", "H", "f", "g", "h", "i", "j", "k", "l", "m", "n", "o", "p",
    "q", "r", "s", "t", "K", "L", "M", "P", "Q",
];

/// The tick rule's memory over the prints classed so far, one `side::Tape` per contract:
/// a span folds its answer through one, a live hold feeds one print by print.
#[derive(Default)]
pub(crate) struct Flow {
    tapes: HashMap<String, Tape>,
}

impl Flow {
    /// `print` as its row: `side`/`side_by` off its contract's tape
    /// (`Tape::side(price, None, bid, ask)`), null and the tape unmoved for a print with an
    /// UNQUOTED condition; `contract` = `option:` + `Instrument::of_symbol(contract).id()`;
    /// `call`/`expiry`/`strike` from that `Instrument::Option`; `ts_utc` =
    /// `ts_init.div_euclid(1e9)`; `premium` when size and multiplier are `Some`. `None` for
    /// a print whose contract is no option.
    pub(crate) fn row(&mut self, p: OptionPrint) -> Option<Row> {
        let option @ Instrument::Option {
            expiry,
            strike,
            right,
            ..
        } = Instrument::of_symbol(&p.contract)?
        else {
            return None;
        };
        let id = option.id();
        let unquoted = p
            .conditions
            .as_ref()
            .is_some_and(|c| c.iter().any(|c| UNQUOTED.contains(&c.as_str())));
        let side = if unquoted {
            None
        } else {
            self.tapes
                .entry(id.clone())
                .or_default()
                .side(p.price, None, p.bid, p.ask)
        };
        Some(Row {
            symbol: p.symbol,
            contract: format!("option:{id}"),
            ts_event: p.ts_event,
            ts_init: p.ts_init,
            ts_utc: p.ts_init.div_euclid(1_000_000_000),
            call: Some(right == OptionRight::Call),
            expiry: NaiveDate::from_ymd_opt(
                i32::from(expiry.year()),
                u32::try_from(expiry.month()).unwrap_or(0),
                u32::try_from(expiry.day()).unwrap_or(0),
            ),
            strike: Some(strike),
            price: p.price,
            size: p.size,
            bid: p.bid,
            ask: p.ask,
            side: side.map(|s| s.sign),
            side_by: side.map(|s| s.by.word().to_owned()),
            multiplier: p.multiplier,
            premium: p.size.zip(p.multiplier).map(|(s, m)| p.price * s * m),
            exchange: p.exchange,
            conditions: p.conditions,
            delayed: p.delayed,
        })
    }
}

/// Each print as its row ([`Flow::row`]), in input order, over one [`Flow`]. A print whose
/// contract is no option is dropped, logged at warn with the count.
pub(crate) fn classed(prints: Vec<OptionPrint>) -> Vec<Row> {
    let total = prints.len();
    let mut flow = Flow::default();
    let rows: Vec<Row> = prints.into_iter().filter_map(|p| flow.row(p)).collect();
    if rows.len() < total {
        log::warn!(
            "option_flow: {} prints of no option contract dropped",
            total - rows.len()
        );
    }
    rows
}

#[cfg(test)]
mod tests {
    use rust_decimal::Decimal;

    use super::*;

    fn d(s: &str) -> Decimal {
        s.parse().unwrap()
    }

    const SPY: &str = "SPY   261218C00600000";
    const QQQ: &str = "QQQ   261218P00500000";

    fn print(contract: &str, price: &str, quote: Option<(&str, &str)>) -> OptionPrint {
        OptionPrint {
            symbol: "SPY".into(),
            contract: contract.into(),
            price: d(price),
            size: None,
            bid: quote.map(|q| d(q.0)),
            ask: quote.map(|q| d(q.1)),
            multiplier: None,
            exchange: None,
            conditions: None,
            ts_event: 1,
            ts_init: 1,
            delayed: None,
        }
    }

    fn with(mut p: OptionPrint, conditions: &[&str]) -> OptionPrint {
        p.conditions = Some(conditions.iter().map(|c| (*c).to_owned()).collect());
        p
    }

    type Side = (Option<i64>, Option<String>);

    /// Each row's (side, side_by).
    fn sides(prints: Vec<OptionPrint>) -> Vec<Side> {
        classed(prints)
            .into_iter()
            .map(|r| (r.side, r.side_by))
            .collect()
    }

    fn by(sign: i64, how: &str) -> Side {
        (Some(sign), Some(how.into()))
    }

    fn none() -> Side {
        (None, None)
    }

    const Q: Option<(&str, &str)> = Some(("10", "10.10"));

    /// Off its quote where that leans, else its contract's last print; an
    /// excluded print neither way. A live flow classes print by print as a span
    /// does.
    #[test]
    fn a_print_is_sided_off_its_quote_else_its_contracts_ticks() {
        for (case, prints, expected) in [
            (
                "nearer the ask, nearer the bid",
                vec![print(SPY, "10.07", Q), print(SPY, "10.02", Q)],
                vec![by(1, "quote"), by(-1, "quote")],
            ),
            (
                "the mid with no print before it",
                vec![print(SPY, "10.05", Q)],
                vec![none()],
            ),
            (
                "the mid above the last print",
                vec![print(SPY, "9", None), print(SPY, "10.05", Q)],
                vec![none(), by(1, "tick")],
            ),
            (
                "the mid below the last print",
                vec![print(SPY, "11", None), print(SPY, "10.05", Q)],
                vec![none(), by(-1, "tick")],
            ),
            (
                "another contract's prints between",
                vec![
                    print(SPY, "9", None),
                    print(QQQ, "20", None),
                    print(QQQ, "30", None),
                    print(SPY, "10.05", Q),
                ],
                vec![none(), none(), by(1, "tick"), by(1, "tick")],
            ),
            (
                "one contract in two spellings",
                vec![
                    print("SPY261218C00600000", "9", None),
                    print(SPY, "10.05", Q),
                ],
                vec![none(), by(1, "tick")],
            ),
            (
                "an excluded print's own quote",
                vec![with(print(SPY, "10.09", Q), &["A"])],
                vec![none()],
            ),
        ] {
            assert_eq!(sides(prints), expected, "{case}");
        }
        for code in ["A", "D", "f", "t", "K"] {
            let rows = sides(vec![
                print(SPY, "9", None),
                with(print(SPY, "12", None), &[code]),
                print(SPY, "10.05", Q),
            ]);
            assert_eq!(
                rows,
                [none(), none(), by(1, "tick")],
                "{code} is null and leaves the tape unmoved"
            );
        }
        for conditions in [&["a"][..], &["S"], &["I"], &[], &["209"]] {
            let rows = sides(vec![with(print(SPY, "10.09", Q), conditions)]);
            assert_eq!(rows, [by(1, "quote")], "{conditions:?} is classed");
        }

        let mut p = with(print(SPY, "10.07", Q), &["S"]);
        p.size = Some(d("2"));
        p.multiplier = Some(d("100"));
        let prints = vec![
            print(SPY, "9", None),
            print(QQQ, "20", None),
            p,
            print("SPY", "1", None),
            with(print(SPY, "12", None), &["A"]),
            print(SPY, "10.05", Q),
        ];
        let mut flow = Flow::default();
        let live: Vec<Row> = prints.iter().cloned().filter_map(|p| flow.row(p)).collect();
        assert_eq!(live, classed(prints), "print by print");
    }

    #[test]
    fn a_row_states_its_contracts_parts_its_premium_and_its_second() {
        let rows = classed(vec![print(SPY, "2.5", None), print(QQQ, "2.5", None)]);
        assert_eq!(rows[0].contract, "option:SPY261218C00600000");
        assert_eq!(rows[0].call, Some(true));
        assert_eq!(rows[0].expiry, NaiveDate::from_ymd_opt(2026, 12, 18));
        assert_eq!(rows[0].strike, Some(d("600")));
        assert_eq!(rows[1].call, Some(false));

        let rows = classed(vec![print("SPY", "2.5", None), print(SPY, "2.5", None)]);
        assert_eq!(rows.len(), 1, "an equity's print is dropped");
        assert_eq!(rows[0].contract, "option:SPY261218C00600000");

        let mut p = print(SPY, "2.5", None);
        p.size = Some(d("3"));
        p.multiplier = Some(d("100"));
        let mut no_size = p.clone();
        no_size.size = None;
        let mut no_multiplier = p.clone();
        no_multiplier.multiplier = None;
        let rows = classed(vec![p, no_size, no_multiplier]);
        assert_eq!(
            rows.iter().map(|r| r.premium).collect::<Vec<_>>(),
            [Some(d("750")), None, None],
            "price x size x multiplier, else null"
        );

        let mut p = print(SPY, "2.5", None);
        p.ts_init = 1_700_000_000_999_999_999;
        let mut before = print(SPY, "2.5", None);
        before.ts_init = -1;
        let rows = classed(vec![p, before]);
        assert_eq!(
            (rows[0].ts_utc, rows[1].ts_utc),
            (1_700_000_000, -1),
            "the second of ts_init"
        );
    }
}
