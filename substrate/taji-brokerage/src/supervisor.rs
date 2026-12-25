//! The supervisor's pure half: whether a watched price level is reached.
//!
//! Pure, exactly as [`crate::order`], [`crate::fsm`] and [`crate::residency`]
//! are: no I/O, no async, no wall clock, no state, no venue identity. It
//! monitors price for a level and says whether that price has reached it.
//! Nothing else -- no trailing, no anticipation, no partial-fill arithmetic, no
//! time-based rule. Three reads: a print or a quote side, the price a judge
//! reads off one update ([`price_of`]) against one level ([`reached`]), on the
//! stream [`product`] names; a closed bar's range against levels ([`trips`]).
//!
//! # Where the levels come from
//!
//! [`crate::residency::compile`] returns the legs no venue will hold
//! ([`ResidencySplit::supervised`]). Those legs carry a tranche id and a
//! quantity but no PRICE -- the price lives on the plan's tranche, because that
//! is the one place it is edited. [`levels`] is the join, and it is the only
//! constructor a caller should use: it derives the exit side and the trigger
//! direction rather than taking them, so neither can be typed wrong.

use rust_decimal::Decimal;

use crate::InstrumentClass;
use crate::capabilities::DataProduct;
use crate::intent::Side;
use crate::order::{ExitPlan, Leg};
use crate::read::{Subject, Update};
use crate::residency::ResidencySplit;

/// Which way price has to move for a level to be reached.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TriggerDirection {
    AtOrBelow,
    AtOrAbove,
}

/// One watched price level and the order to send when it is reached.
#[derive(Debug, Clone, PartialEq)]
pub struct SupervisedLevel {
    pub tranche_id: String,
    pub leg: Leg,
    /// The side of the ORDER to send, never the position's: a long's exits sell.
    pub side: Side,
    pub qty: Decimal,
    pub level: Decimal,
    pub direction: TriggerDirection,
    pub on: Option<On>,
}

/// The side of a quote a judge reads: `bid`, `ask` or `mid`, halfway between them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum QuoteSide {
    Bid,
    Ask,
    Mid,
}

/// Wire form: "tick" | {"quote": "bid"|"ask"|"mid"} (externally tagged).
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum Judge {
    Tick,
    Quote(QuoteSide),
}

/// How the judged price is compared with the level: `le` reaches it at or below, `ge` at or above.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
// `Predicate` is a price rule's comparison in the wire's schema.
#[cfg_attr(feature = "schema", schemars(rename = "OnPredicate"))]
#[serde(rename_all = "snake_case")]
pub enum Predicate {
    Le,
    Ge,
}

/// Another symbol's stream a stop is judged on; `Tranche.stop` is then in
/// `symbol`'s points and the direction is `predicate`'s, never derived.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct On {
    /// The item as a read spells it, `equity:AAPL`.
    #[cfg_attr(feature = "schema", schemars(with = "String"))]
    pub symbol: Subject,
    pub judge: Judge,
    pub predicate: Predicate,
}

impl On {
    pub fn direction(&self) -> TriggerDirection {
        match self.predicate {
            Predicate::Le => TriggerDirection::AtOrBelow,
            Predicate::Ge => TriggerDirection::AtOrAbove,
        }
    }
}

/// The stream product `judge` reads of `symbol`: `Quote(_)` reads quotes;
/// `Tick` reads trades, but an index's, an option's and a future option's
/// prints ride their quotes stream: no linked provider streams their trades
/// live, and some providers' quote frames carry the last as a paired trade.
pub fn product(symbol: &Subject, judge: Judge) -> DataProduct {
    match judge {
        Judge::Quote(_) => DataProduct::Quotes,
        Judge::Tick => match symbol.class() {
            Some(
                InstrumentClass::Index | InstrumentClass::Option | InstrumentClass::FutureOption,
            ) => DataProduct::Quotes,
            _ => DataProduct::Trades,
        },
    }
}

/// The price `judge` reads off `update` and its UTC second (`ts_event`, else `ts_init`,
/// ns floored to s). `None` for an update this judge does not read, a tick marked
/// `delayed: Some(true)`, a print marked `last_eligible: Some(false)`, a share's or an
/// option's print at zero, a quote marked `halted: Some(true)`, one whose bid is over its
/// ask, or one missing a side it needs (mid needs both); a zero side is a missing one.
pub fn price_of(judge: Judge, update: &Update) -> Option<(Decimal, i64)> {
    let second = |event: Option<i64>, init: i64| event.unwrap_or(init).div_euclid(1_000_000_000);
    // A one-sided quote's empty side comes as 0 from some vendors.
    let side = |price: Option<Decimal>| price.filter(|p| !p.is_zero());
    let crossed = |q: &crate::QuoteTick| matches!((side(q.bid_price), side(q.ask_price)), (Some(bid), Some(ask)) if bid > ask);
    match (judge, update) {
        // Never judged on a delayed print: a stop is a live-price rule.
        (Judge::Tick, Update::Trade(t)) if t.delayed == Some(true) => None,
        (Judge::Quote(_), Update::Quote(q))
            if q.delayed == Some(true) || q.halted == Some(true) || crossed(q) =>
        {
            None
        }
        // An odd lot or an out-of-sequence print never moves the last a chart shows.
        (Judge::Tick, Update::Trade(t)) if t.last_eligible == Some(false) => None,
        // A future's last may be zero or below.
        (Judge::Tick, Update::Trade(t))
            if t.price.is_zero()
                && matches!(
                    t.class,
                    InstrumentClass::Equity
                        | InstrumentClass::Option
                        | InstrumentClass::FutureOption
                ) =>
        {
            None
        }
        (Judge::Tick, Update::Trade(t)) => Some((t.price, second(t.ts_event, t.ts_init))),
        (Judge::Quote(quote_side), Update::Quote(q)) => {
            let price = match quote_side {
                QuoteSide::Bid => side(q.bid_price)?,
                QuoteSide::Ask => side(q.ask_price)?,
                QuoteSide::Mid => (side(q.bid_price)? + side(q.ask_price)?) / Decimal::TWO,
            };
            Some((price, second(q.ts_event, q.ts_init)))
        }
        _ => None,
    }
}

/// `price` is at or through `level` in `direction` (`trips` of one price, one level).
pub fn reached(level: Decimal, direction: TriggerDirection, price: Decimal) -> bool {
    match direction {
        TriggerDirection::AtOrBelow => price <= level,
        TriggerDirection::AtOrAbove => price >= level,
    }
}

/// The trigger direction of one leg of a position on `position` side.
///
/// Derived, never hand-typed: a long's stop and a short's target sit BELOW the
/// price and are reached falling; a short's stop and a long's target sit above
/// and are reached rising. `position` is the side of the POSITION (what
/// [`ExitPlan::side`] carries), not of the exit order.
pub fn direction(leg: Leg, position: Side) -> TriggerDirection {
    match (leg, position) {
        (Leg::Stop, Side::Buy) | (Leg::Take, Side::Sell) => TriggerDirection::AtOrBelow,
        (Leg::Stop, Side::Sell) | (Leg::Take, Side::Buy) => TriggerDirection::AtOrAbove,
    }
}

/// The side of the ORDER that closes a position on `position` side.
///
/// A long's exits sell and a short's buy to close. Derived here rather than
/// spelled at each call site for the same reason [`direction`] is: it is one
/// mapping, and a caller that types it has typed it wrong at least once.
pub fn exit_side(position: Side) -> Side {
    match position {
        Side::Buy => Side::Sell,
        Side::Sell => Side::Buy,
    }
}

/// Every supervised leg of `split`, joined to the price its tranche carries.
///
/// Order-preserving: `split.supervised` is in rail order, so these are too. A
/// leg whose tranche the plan no longer holds -- or a target leg on a tranche
/// that has since become the runner -- yields no level rather than a panic.
pub fn levels(plan: &ExitPlan, split: &ResidencySplit) -> Vec<SupervisedLevel> {
    let side = exit_side(plan.side);
    split
        .supervised
        .iter()
        .filter_map(|supervised| {
            let tranche = plan
                .tranches
                .iter()
                .find(|t| t.id == supervised.tranche_id)?;
            let (level, on) = match supervised.leg {
                Leg::Take => (tranche.take?, None),
                Leg::Stop => (tranche.stop, tranche.on.clone()),
            };
            Some(SupervisedLevel {
                tranche_id: supervised.tranche_id.clone(),
                leg: supervised.leg,
                side,
                qty: supervised.qty,
                level,
                direction: on
                    .as_ref()
                    .map_or_else(|| direction(supervised.leg, plan.side), On::direction),
                on,
            })
        })
        .collect()
}

/// Indices into `levels` that a bar spanning `low..=high` has reached. Total;
/// order-preserving. One price is `(p, p)`.
///
/// The boundary is INCLUSIVE in both directions -- at the level IS reached.
pub fn trips(levels: &[SupervisedLevel], low: Decimal, high: Decimal) -> Vec<usize> {
    levels
        .iter()
        .enumerate()
        .filter(|(_, l)| match l.direction {
            TriggerDirection::AtOrBelow => low <= l.level,
            TriggerDirection::AtOrAbove => high >= l.level,
        })
        .map(|(i, _)| i)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::capabilities::ProtectionCapability;
    use crate::order::{PlanAnchor, Tranche};
    use crate::residency::{PositionStructure, ResidencyCtx, compile};

    fn d(n: i64) -> Decimal {
        Decimal::new(n, 0)
    }

    fn level(id: &str, leg: Leg, at: i64, direction: TriggerDirection) -> SupervisedLevel {
        SupervisedLevel {
            tranche_id: id.to_string(),
            leg,
            side: Side::Sell,
            qty: d(100),
            level: d(at),
            direction,
            on: None,
        }
    }

    /// A long 200-share plan: one target tranche at 110 over a stop at 90, and a
    /// runner over the same stop.
    fn long_plan() -> ExitPlan {
        ExitPlan::from_tranches(
            PlanAnchor::Position { qty: d(200) },
            Side::Buy,
            d(1),
            vec![
                Tranche::take("t1", d(100), d(110), d(90)),
                Tranche::runner("run", d(100), d(90)),
            ],
        )
        .expect("the fixture conserves")
    }

    /// Every fact defaults to `Unverified`, which `tier()` compiles to
    /// SUPERVISED-ONLY: every leg is the supervisor's.
    fn supervised_only() -> ProtectionCapability {
        ProtectionCapability::default()
    }

    fn ctx() -> ResidencyCtx {
        ResidencyCtx {
            class: crate::InstrumentClass::Equity,
            structure: PositionStructure::SingleLeg,
            placement_et_min: None,
        }
    }

    #[test]
    fn a_long_stop_and_a_short_target_are_reached_falling() {
        assert_eq!(
            direction(Leg::Stop, Side::Buy),
            TriggerDirection::AtOrBelow,
            "a long's stop sits below the price"
        );
        assert_eq!(
            direction(Leg::Take, Side::Sell),
            TriggerDirection::AtOrBelow,
            "a short's target sits below the price"
        );
    }

    #[test]
    fn a_short_stop_and_a_long_target_are_reached_rising() {
        assert_eq!(
            direction(Leg::Stop, Side::Sell),
            TriggerDirection::AtOrAbove,
            "a short's stop sits above the price"
        );
        assert_eq!(
            direction(Leg::Take, Side::Buy),
            TriggerDirection::AtOrAbove,
            "a long's target sits above the price"
        );
    }

    #[test]
    fn the_boundary_is_inclusive_in_both_directions() {
        let at = [
            level("t1", Leg::Stop, 90, TriggerDirection::AtOrBelow),
            level("t1", Leg::Take, 110, TriggerDirection::AtOrAbove),
        ];
        assert_eq!(
            trips(&at[..1], d(90), d(90)),
            vec![0],
            "at the stop IS reached"
        );
        assert_eq!(
            trips(&at[1..], d(110), d(110)),
            vec![0],
            "at the target IS reached"
        );
        assert!(
            trips(&at[..1], d(91), d(91)).is_empty(),
            "above the stop is not"
        );
        assert!(
            trips(&at[1..], d(109), d(109)).is_empty(),
            "below the target is not"
        );
    }

    #[test]
    fn a_level_inside_the_bars_range_trips() {
        let stop = [level("t1", Leg::Stop, 95, TriggerDirection::AtOrBelow)];
        assert_eq!(
            trips(&stop, d(94), d(101)),
            vec![0],
            "a low of 94 touched the stop at 95 though the bar closed at 100"
        );
        assert!(
            trips(&stop, d(100), d(100)).is_empty(),
            "the close alone does not"
        );
        let target = [level("t1", Leg::Take, 101, TriggerDirection::AtOrAbove)];
        assert_eq!(
            trips(&target, d(94), d(101)),
            vec![0],
            "and a high reaches a target"
        );
    }

    #[test]
    fn no_levels_is_no_trips_and_no_allocation() {
        let out = trips(&[], d(100), d(100));
        assert!(out.is_empty());
        assert_eq!(out.capacity(), 0, "an empty tick must not allocate");
    }

    #[test]
    fn two_levels_reached_by_one_price_come_back_in_rail_order() {
        let at = [
            level("t1", Leg::Stop, 90, TriggerDirection::AtOrBelow),
            level("run", Leg::Stop, 85, TriggerDirection::AtOrBelow),
        ];
        assert_eq!(trips(&at, d(80), d(80)), vec![0, 1]);
    }

    #[test]
    fn only_the_levels_the_price_reached_come_back() {
        let at = [
            level("t1", Leg::Stop, 90, TriggerDirection::AtOrBelow),
            level("run", Leg::Stop, 85, TriggerDirection::AtOrBelow),
        ];
        assert_eq!(trips(&at, d(88), d(88)), vec![0]);
    }

    #[test]
    fn every_supervised_leg_takes_its_price_from_its_own_tranche() {
        let plan = long_plan();
        let split = compile(&plan, &supervised_only(), &ctx());
        let out = levels(&plan, &split);

        assert_eq!(
            out.len(),
            split.supervised.len(),
            "every supervised leg becomes exactly one level"
        );
        for l in &out {
            assert_eq!(l.side, Side::Sell, "a long's exits sell");
            let want = match l.leg {
                Leg::Take => d(110),
                Leg::Stop => d(90),
            };
            assert_eq!(l.level, want, "{l:?} took the wrong price off its tranche");
            assert_eq!(l.direction, direction(l.leg, plan.side));
        }
        assert_eq!(
            out.iter()
                .map(|l| (l.tranche_id.as_str(), l.leg))
                .collect::<Vec<_>>(),
            vec![("t1", Leg::Take), ("t1", Leg::Stop), ("run", Leg::Stop)],
            "rail order, and the runner carries a stop leg with no target"
        );
    }

    #[test]
    fn a_supervised_leg_whose_tranche_left_the_plan_yields_no_level() {
        let plan = long_plan();
        let mut split = compile(&plan, &supervised_only(), &ctx());
        for leg in &mut split.supervised {
            leg.tranche_id = "gone".to_string();
        }
        assert!(
            levels(&plan, &split).is_empty(),
            "an unmatched tranche id is dropped, never guessed at and never a panic"
        );
    }

    fn trade(price: i64, event: Option<i64>, init: i64, delayed: Option<bool>) -> Update {
        Update::Trade(crate::TradeTick {
            symbol: "SPX".into(),
            class: InstrumentClass::Index,
            provider: crate::ProviderId::SYNTHETIC,
            price: d(price),
            size: None,
            exchange: None,
            conditions: Vec::new(),
            ts_event: event,
            ts_init: init,
            delayed,
            last_eligible: None,
            aggressor: None,
            off_exchange: None,
            bid: None,
            ask: None,
            side: None,
        })
    }

    fn quote(bid: Option<i64>, ask: Option<i64>) -> Update {
        Update::Quote(crate::QuoteTick {
            volume: None,
            symbol: "SPX".into(),
            class: InstrumentClass::Index,
            provider: crate::ProviderId::SYNTHETIC,
            bid_price: bid.map(d),
            ask_price: ask.map(d),
            bid_size: None,
            ask_size: None,
            ts_event: Some(7_000_000_000),
            ts_init: 9_000_000_000,
            delayed: Some(false),
            halted: None,
            session: None,
        })
    }

    fn on(item: &str, judge: Judge, predicate: Predicate) -> On {
        On {
            symbol: crate::parse_item(item).expect("an item"),
            judge,
            predicate,
        }
    }

    #[test]
    fn tick_reads_a_trade_and_ignores_a_quote() {
        assert_eq!(
            price_of(Judge::Tick, &trade(5800, Some(3_500_000_000), 9, None)),
            Some((d(5800), 3)),
            "the instant prefers ts_event, floored to the second"
        );
        assert_eq!(
            price_of(Judge::Tick, &trade(5800, None, 4_200_000_000, Some(false))),
            Some((d(5800), 4)),
            "else ts_init"
        );
        assert_eq!(price_of(Judge::Tick, &quote(Some(1), Some(3))), None);
    }

    #[test]
    fn a_quote_judge_reads_its_side_and_ignores_a_trade() {
        let q = quote(Some(5799), Some(5801));
        assert_eq!(
            price_of(Judge::Quote(QuoteSide::Bid), &q),
            Some((d(5799), 7))
        );
        assert_eq!(
            price_of(Judge::Quote(QuoteSide::Ask), &q),
            Some((d(5801), 7))
        );
        assert_eq!(
            price_of(Judge::Quote(QuoteSide::Mid), &q),
            Some((d(5800), 7))
        );
        assert_eq!(
            price_of(Judge::Quote(QuoteSide::Bid), &trade(5800, None, 1, None)),
            None
        );
        assert_eq!(
            price_of(Judge::Quote(QuoteSide::Mid), &quote(Some(5799), None)),
            None,
            "mid needs both sides"
        );
        assert_eq!(
            price_of(Judge::Quote(QuoteSide::Ask), &quote(Some(5799), None)),
            None
        );
    }

    #[test]
    fn a_delayed_tick_is_never_a_price() {
        assert_eq!(
            price_of(Judge::Tick, &trade(5800, None, 1, Some(true))),
            None
        );
        let Update::Quote(mut q) = quote(Some(1), Some(3)) else {
            unreachable!()
        };
        q.delayed = Some(true);
        assert_eq!(
            price_of(Judge::Quote(QuoteSide::Mid), &Update::Quote(q)),
            None
        );
    }

    #[test]
    fn a_print_its_provider_says_sets_no_last_is_never_a_price() {
        let Update::Trade(mut t) = trade(5800, None, 1_000_000_000, None) else {
            unreachable!()
        };
        t.last_eligible = Some(false);
        assert_eq!(price_of(Judge::Tick, &Update::Trade(t.clone())), None);
        t.last_eligible = Some(true);
        assert_eq!(price_of(Judge::Tick, &Update::Trade(t)), Some((d(5800), 1)));
    }

    #[test]
    fn a_quotes_zero_side_is_no_price() {
        let q = quote(Some(0), Some(5801));
        assert_eq!(price_of(Judge::Quote(QuoteSide::Bid), &q), None);
        assert_eq!(price_of(Judge::Quote(QuoteSide::Mid), &q), None);
        assert_eq!(
            price_of(Judge::Quote(QuoteSide::Ask), &q),
            Some((d(5801), 7))
        );
        let q = quote(Some(5799), Some(0));
        assert_eq!(price_of(Judge::Quote(QuoteSide::Ask), &q), None);
        assert_eq!(price_of(Judge::Quote(QuoteSide::Mid), &q), None);
    }

    /// A halted quote, a crossed one and an equity's print at zero are no price a
    /// stop is judged on; a locked quote and a future's print at zero are.
    #[test]
    fn a_halted_crossed_or_zero_price_judges_no_stop() {
        let quoted = |bid, ask, halted| {
            let Update::Quote(q) = quote(Some(bid), Some(ask)) else {
                unreachable!()
            };
            Update::Quote(crate::QuoteTick { halted, ..q })
        };
        let Update::Trade(print) = trade(0, None, 1_000_000_000, Some(false)) else {
            unreachable!()
        };
        let zero = Update::Trade(crate::TradeTick {
            symbol: "AMD".into(),
            class: InstrumentClass::Equity,
            ..print
        });
        let (ask, mid) = (Judge::Quote(QuoteSide::Ask), Judge::Quote(QuoteSide::Mid));
        let judged = [
            ("halted", ask, quoted(93, 94, Some(true))),
            ("crossed, its ask", ask, quoted(100, 94, Some(false))),
            ("crossed, its mid", mid, quoted(100, 88, Some(false))),
            ("a print at zero", Judge::Tick, zero),
        ]
        .map(|(case, judge, update)| (case, price_of(judge, &update).map(|(price, _)| price)));
        assert_eq!(judged, judged.map(|(case, _)| (case, None)));
        let locked = price_of(ask, &quoted(94, 94, Some(false)));
        assert_eq!(locked, Some((d(94), 7)));
        let Update::Trade(print) = trade(0, None, 1_000_000_000, Some(false)) else {
            unreachable!()
        };
        let future = Update::Trade(crate::TradeTick {
            symbol: "CLM26".into(),
            class: InstrumentClass::Future,
            ..print
        });
        assert_eq!(price_of(Judge::Tick, &future), Some((d(0), 1)));
    }

    #[test]
    fn a_tick_reads_trades_or_the_quotes_its_prints_ride_per_class() {
        let product_of = |item: &str, judge| product(&crate::parse_item(item).expect(item), judge);
        for item in [
            "index:SPX",
            "option:SPXW261106C07700000",
            "future_option:NQZ26 C30750",
        ] {
            assert_eq!(product_of(item, Judge::Tick), DataProduct::Quotes, "{item}");
        }
        for item in [
            "equity:SPY",
            "future:MNQZ26",
            "crypto:BTC/USD",
            "forex:EUR/USD",
        ] {
            assert_eq!(product_of(item, Judge::Tick), DataProduct::Trades, "{item}");
        }
        assert_eq!(
            product_of("equity:SPY", Judge::Quote(QuoteSide::Bid)),
            DataProduct::Quotes
        );
    }

    #[test]
    fn reached_is_inclusive_one_price_one_level() {
        assert!(reached(d(90), TriggerDirection::AtOrBelow, d(90)));
        assert!(!reached(d(90), TriggerDirection::AtOrBelow, d(91)));
        assert!(reached(d(90), TriggerDirection::AtOrAbove, d(90)));
        assert!(!reached(d(90), TriggerDirection::AtOrAbove, d(89)));
    }

    #[test]
    fn a_ge_stop_on_another_symbol_over_a_long_is_reached_rising() {
        let mut plan = long_plan();
        for t in &mut plan.tranches {
            if t.is_runner() {
                *t = t.clone().on(on("index:SPX", Judge::Tick, Predicate::Ge));
            }
        }
        let split = compile(&plan, &supervised_only(), &ctx());
        let out = levels(&plan, &split);
        let run = out
            .iter()
            .find(|l| l.tranche_id == "run")
            .expect("the runner's stop");
        assert_eq!(run.direction, TriggerDirection::AtOrAbove);
        assert_eq!(run.on.as_ref().map(|o| o.predicate), Some(Predicate::Ge));
        let t1 = out
            .iter()
            .find(|l| l.tranche_id == "t1" && l.leg == Leg::Stop)
            .expect("t1's stop");
        assert_eq!(t1.direction, TriggerDirection::AtOrBelow);
        assert_eq!(t1.on, None);
    }

    #[test]
    fn judge_wire_form() {
        assert_eq!(
            serde_json::to_value(Judge::Tick).unwrap(),
            serde_json::json!("tick")
        );
        assert_eq!(
            serde_json::to_value(Judge::Quote(QuoteSide::Bid)).unwrap(),
            serde_json::json!({"quote": "bid"})
        );
    }
}
