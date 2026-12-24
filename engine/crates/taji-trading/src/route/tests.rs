//! The rule, one case per clause, on stand-in venues and their fees.

use super::*;
use crate::config::venue_fee;
use crate::slippage::Sample;
use crate::venues::standin::{first, paperless, second};

const SIM: &str = "taji_sim";
const PAPER: &str = "first_paper_le01";
const NO_PAPER: &str = "paperless_live_1234";
const LIVE: &str = "first_live_9999";

fn row(account: &str, venue: Option<Venue>, live: bool) -> RouteRow {
    RouteRow {
        account: account.to_string(),
        alias: account.to_string(),
        venue,
        live,
        bound: true,
        approved: true,
        holds: false,
        buying_power: None,
        can: Capable::default(),
        asset: AssetFacts::default(),
        shorting_enabled: None,
        options_level: None,
        sample: Sample::default(),
    }
}

fn paper() -> RouteRow {
    row(PAPER, Some(first()), false)
}

fn sim() -> RouteRow {
    row(SIM, None, false)
}

fn buy() -> RouteIntent {
    RouteIntent {
        class: InstrumentClass::Equity,
        qty: Decimal::new(100, 0),
        contracts: Decimal::ZERO,
        micro: false,
        order_type: "limit".to_string(),
        bracket: false,
        pairs: 0,
        exits: false,
        point_value: Some(Decimal::ONE),
        session: "regular".to_string(),
        tif: "DAY".to_string(),
        legs: 1,
        short: false,
        notional: false,
        cost: None,
        sell: false,
        sale: None,
        fractional: false,
        constraints: Vec::new(),
        live: false,
        owned: false,
        account: None,
        prices: Vec::new(),
    }
}

/// [`paper`] with `set` done to it.
fn paper_with(set: impl FnOnce(&mut RouteRow)) -> RouteRow {
    let mut row = paper();
    set(&mut row);
    row
}

/// [`buy`] with `set` done to it.
fn buy_with(set: impl FnOnce(&mut RouteIntent)) -> RouteIntent {
    let mut intent = buy();
    set(&mut intent);
    intent
}

/// The skipped rows of an answer, `(account, reason)`.
fn skipped(rows: &[Verdict]) -> Vec<(&str, &str)> {
    rows.iter()
        .filter(|row| row.verdict == Standing::Skipped)
        .map(|row| {
            (
                row.account.as_str(),
                row.reason.as_deref().unwrap_or_default(),
            )
        })
        .collect()
}

/// `row` alone is skipped for `want` and nothing else, or takes `intent`
/// where `want` is `None`.
#[track_caller]
fn assert_alone(case: &str, row: &RouteRow, intent: &RouteIntent, want: Option<&str>) {
    let routed = route(intent, std::slice::from_ref(row), None, false, venue_fee);
    let got = match &routed {
        Ok(routed) => Ok(routed.account.as_str()),
        Err(Refusal::NoRoute { rows, .. }) => Err(skipped(rows)),
        Err(other) => panic!("{case}: {other:?}"),
    };
    let account = row.account.as_str();
    let want = want.map_or(Ok(account), |why| Err(vec![(account, why)]));
    assert_eq!(got, want, "{case}");
}

fn reason(rows: &[RouteRow], intent: &RouteIntent) -> Vec<String> {
    match route(intent, rows, None, false, venue_fee) {
        Err(Refusal::NoRoute { rows, .. }) => rows.into_iter().filter_map(|s| s.reason).collect(),
        other => panic!("{other:?}"),
    }
}

/// A calendar, option legs at two expiries: the `cross_expiry` word.
fn calendar() -> RouteIntent {
    let leg =
        |item: &str, side: &str| serde_json::json!({"instrument": item, "side": side, "ratio": 1});
    let kind: OrderKind = serde_json::from_value(serde_json::json!({"Spread": {
        "legs": [leg("option:AAPL261016C00190000", "Sell"), leg("option:AAPL261120C00190000", "Buy")],
        "qty": "1", "net": {"Debit": "1.20"}, "tif": "Day"
    }}))
    .expect("a calendar");
    RouteIntent::of(&kind, &[], false, None)
}

/// Every reason the filter drops a row for, each seen alone, beside what the
/// same row takes. What nobody declared is not measured, and it passes.
#[test]
fn a_row_is_skipped_for_what_it_cannot_take_and_passes_what_is_not_measured() {
    let short = || buy_with(|o| o.short = true);
    let option = |legs| {
        buy_with(|o| {
            o.class = InstrumentClass::Option;
            o.legs = legs;
        })
    };
    let constrained = |words: &[&str]| {
        buy_with(|o| o.constraints = words.iter().map(|w| w.to_string()).collect())
    };
    let aon = || paper_with(|r| r.can.constraints = Some(vec!["all_or_none".to_string()]));
    let whole = || {
        paper_with(|r| {
            r.can.notional = Some(false);
            r.can.fractional = Some(false);
        })
    };
    let unfractionable = || with_asset(None, None, Some(false));
    let step = || paper_with(|r| r.asset.facts.qty_step = Some(Decimal::ONE));
    let cents = || {
        paper_with(|r| {
            r.asset.facts.ticks = Some(taji_brokerage::facts::Ticks::one(Decimal::new(1, 2)));
        })
    };
    let level = |level| paper_with(|r| r.options_level = Some(level));
    for (case, row, intent, want) in [
        (
            "a class it does not trade",
            paper_with(|r| r.can.trade = Some(false)),
            buy(),
            Some("does not trade equity"),
        ),
        (
            "a spread",
            paper_with(|r| r.can.multi_leg = Some(false)),
            buy_with(|o| o.legs = 4),
            Some("no multi-leg orders"),
        ),
        (
            "a spread, not measured",
            paper(),
            buy_with(|o| o.legs = 4),
            None,
        ),
        (
            "a spread is the multi-leg cell's, whatever the kinds",
            paper_with(|r| {
                r.can.multi_leg = Some(true);
                r.can.order_kinds = Some(Vec::new());
            }),
            option(4),
            None,
        ),
        (
            "a bracket",
            paper_with(|r| r.can.native_pair = Some(false)),
            buy_with(|o| o.bracket = true),
            Some("no native bracket"),
        ),
        (
            "a short",
            paper_with(|r| r.can.short = Some(false)),
            short(),
            Some("no short selling"),
        ),
        ("a short, nothing measured", paper(), short(), None),
        (
            "a stop",
            paper_with(|r| r.can.order_kinds = Some(vec!["market".into(), "limit".into()])),
            buy_with(|o| o.order_type = "stop".to_string()),
            Some("no stop order"),
        ),
        (
            "a time in force",
            paper_with(|r| r.can.tifs = Some(vec!["DAY".into()])),
            buy_with(|o| o.tif = "GTC".to_string()),
            Some("equity takes DAY, not GTC"),
        ),
        (
            "a session",
            paper_with(|r| r.can.sessions = Some(vec!["regular".into()])),
            buy_with(|o| o.session = "24h".to_string()),
            Some("not in the 24h session"),
        ),
        (
            "two constraints, one of them held",
            aon(),
            constrained(&["all_or_none", "book_only"]),
            Some("does not hold book_only"),
        ),
        (
            "the constraint it holds",
            aon(),
            constrained(&["all_or_none"]),
            None,
        ),
        ("no constraint", aon(), buy(), None),
        (
            "constraints, not measured",
            sim(),
            constrained(&["all_or_none", "book_only"]),
            None,
        ),
        (
            "a calendar",
            paper_with(|r| r.can.constraints = Some(Vec::new())),
            calendar(),
            Some("does not hold cross_expiry"),
        ),
        (
            "a dollar order",
            whole(),
            buy_with(|o| o.notional = true),
            Some("no notional orders"),
        ),
        (
            "a fraction",
            whole(),
            buy_with(|o| o.fractional = true),
            Some("no fractional shares"),
        ),
        (
            "exit pairs at a tif no bracket has",
            sim(),
            buy_with(|o| {
                o.pairs = 2;
                o.tif = "IOC".to_string();
            }),
            Some("a bracket is day or gtc"),
        ),
        (
            "no exit pairs, on a row that sends none",
            paper_with(|r| r.can.pair = Some(false)),
            buy(),
            None,
        ),
        (
            "a short of a name not shortable",
            with_asset(Some(false), Some(false), None),
            short(),
            Some("not shortable"),
        ),
        (
            "a short of a name hard to borrow",
            with_asset(Some(true), Some(false), None),
            short(),
            Some("not easy to borrow"),
        ),
        (
            "a fraction of a whole-share name",
            unfractionable(),
            buy_with(|o| o.fractional = true),
            Some("this name trades whole shares only"),
        ),
        (
            "dollars of a whole-share name",
            unfractionable(),
            buy_with(|o| o.notional = true),
            Some("this name trades whole shares only"),
        ),
        (
            "whole shares of a whole-share name",
            unfractionable(),
            buy(),
            None,
        ),
        (
            "an untradable name",
            paper_with(|r| r.asset.tradable = Some(false)),
            buy(),
            Some("not tradable"),
        ),
        (
            "a halted name",
            paper_with(|r| r.asset.halted = Some(true)),
            buy(),
            Some("halted"),
        ),
        (
            "shares off the step",
            step(),
            buy_with(|o| o.qty = Decimal::new(15, 1)),
            Some("qty 1.5 is off the step of 1"),
        ),
        (
            "contracts off the step",
            step(),
            buy_with(|o| {
                o.class = InstrumentClass::Future;
                o.qty = Decimal::ZERO;
                o.contracts = Decimal::new(5, 1);
            }),
            Some("qty 0.5 is off the step of 1"),
        ),
        (
            "dollars, which no step weighs",
            step(),
            buy_with(|o| {
                o.qty = Decimal::new(15, 1);
                o.notional = true;
            }),
            None,
        ),
        (
            "a size under the minimum",
            paper_with(|r| r.asset.facts.min_qty = Decimal::from_str_exact("0.0001").ok()),
            buy_with(|o| o.qty = Decimal::new(1, 5)),
            Some("qty 0.00001 is under the minimum of 0.0001"),
        ),
        (
            "the second price off the tick",
            cents(),
            buy_with(|o| o.prices = vec![Decimal::new(100, 0), Decimal::new(100_003, 3)]),
            Some("100.003 is off the tick of 0.01"),
        ),
        (
            "a price on the tick",
            cents(),
            buy_with(|o| o.prices = vec![Decimal::new(10_001, 2)]),
            None,
        ),
        (
            "a short on an account that shorts nothing",
            paper_with(|r| r.shorting_enabled = Some(false)),
            short(),
            Some("shorting disabled"),
        ),
        (
            "a buy on an account that shorts nothing",
            paper_with(|r| r.shorting_enabled = Some(false)),
            buy(),
            None,
        ),
        (
            "an option at level 0",
            level(0),
            option(1),
            Some("no options level"),
        ),
        ("an option at level 2", level(2), option(1), None),
        (
            "a spread at level 2",
            level(2),
            option(2),
            Some("options level under spreads"),
        ),
        ("a spread at level 3", level(3), option(2), None),
        (
            "a short option spread off any step or tick, nothing measured",
            paper(),
            buy_with(|o| {
                o.class = InstrumentClass::Option;
                o.legs = 4;
                o.short = true;
                o.prices = vec![Decimal::new(100_003, 3)];
                o.qty = Decimal::new(15, 1);
                o.contracts = Decimal::new(15, 1);
            }),
            None,
        ),
    ] {
        assert_alone(case, &row, &intent, want);
    }
}

/// Rule 2: what already exists goes back to whoever holds it, and two holders
/// with no `account` is `ambiguous`.
#[test]
fn an_order_that_exists_goes_to_the_row_that_owns_it() {
    let mut second = row("first_paper_other", Some(first()), false);
    second.holds = true;
    let mut owned = buy();
    owned.owned = true;
    let routed =
        route(&owned, &[paper(), second.clone()], None, false, venue_fee).expect("one holder");
    assert_eq!(routed.account, "first_paper_other");
    assert!(
        routed.why.starts_with("first_paper_other owns it"),
        "{}",
        routed.why
    );

    let mut first = paper();
    first.holds = true;
    assert_eq!(
        route(
            &owned,
            &[first.clone(), second.clone()],
            None,
            false,
            venue_fee
        ),
        Err(Refusal::Ambiguous {
            holders: vec![PAPER.to_string(), "first_paper_other".to_string()],
        })
    );
    // A holder is a holder whichever side it is on: the position exists on the
    // row that holds it, so the live-intent rule refuses the order rather than letting rule 4
    // open a fresh one somewhere else.
    let mut live_holder = row(NO_PAPER, Some(paperless()), true);
    live_holder.holds = true;
    assert_eq!(
        route(&owned, &[paper(), live_holder], None, false, venue_fee),
        Err(Refusal::LiveIntent {
            word: Word::LiveIntent,
            detail: format!("{NO_PAPER} is a live account; send live: true"),
        })
    );

    // Naming one settles it, and rule 3 is checked before rule 2.
    let mut named = owned.clone();
    named.account = Some(PAPER.to_string());
    assert_eq!(
        route(&named, &[first, second], None, false, venue_fee)
            .expect("the named row")
            .account,
        PAPER
    );
}

/// Rule 3's named row: unknown is 404, unbound is 409, the paper/live line
/// still holds, and a class it does not trade is never sent.
#[test]
fn a_named_row_is_the_whole_answer_or_the_whole_refusal() {
    let unbound = paper_with(|r| r.bound = false);
    for (case, account, live, row, want) in [
        (
            "no such row",
            "first_paper_none",
            false,
            paper(),
            (404, "account"),
        ),
        ("not bound", PAPER, false, unbound, (409, "not_bound")),
        (
            "a live order on a paper row",
            PAPER,
            true,
            paper(),
            (409, "not_live"),
        ),
        (
            "an unflagged order on a live row",
            NO_PAPER,
            false,
            row(NO_PAPER, Some(paperless()), true),
            (409, "live_intent"),
        ),
    ] {
        let named = buy_with(|o| {
            o.account = Some(account.to_string());
            o.live = live;
        });
        let refusal = route(&named, &[row], None, false, venue_fee).expect_err(case);
        assert_eq!((refusal.status(), refusal.word()), want, "{case}");
    }

    let mut futures = row("second_paper_futx", Some(second()), false);
    futures.can.trade = Some(false);
    let named = buy_with(|o| o.account = Some(futures.account.clone()));
    let refusal = route(&named, &[futures], None, false, venue_fee).expect_err("never sent");
    assert_eq!((refusal.status(), refusal.word()), (409, "no_route"));
    assert_eq!(
        refusal.to_string(),
        "second_paper_futx does not trade equity"
    );
    let Refusal::NoRoute { rows, .. } = refusal else {
        unreachable!()
    };
    assert_eq!(
        skipped(&rows),
        [("second_paper_futx", "does not trade equity")]
    );
}

/// Rule 4: the lowest estimated fee, a tie in link order, the sim row after
/// every real one though it charges nothing. Every bound row has a verdict: the
/// winner `chosen`, a row that qualified and lost `passed` with what it lost to.
#[test]
fn the_cheapest_row_wins_a_tie_is_link_order_and_the_sim_is_the_last_choice() {
    use Standing::{Chosen, Passed, Skipped};
    const FREE: &str = "lowest fee: $0 on this order,";
    const TIE: Option<&str> = Some("fee $0 tie: link order");
    const LAST: Option<&str> = Some("the sim row only when nothing else is");
    const ZERO: Option<Decimal> = Some(Decimal::ZERO);
    let future_fee = Some(Decimal::new(175, 2));
    let live = || buy_with(|o| o.live = true);
    let contracts = |class, contracts| {
        buy_with(|o| {
            o.class = class;
            o.qty = Decimal::ZERO;
            o.contracts = contracts;
        })
    };
    let future = || contracts(InstrumentClass::Future, Decimal::ONE);
    let first_live = || row(LIVE, Some(first()), true);
    let futures = || row(FUTURES, Some(second()), false);
    for (case, intent, rows, prefer, won, why, verdicts) in [
        (
            "two free live rows",
            live(),
            vec![first_live(), row(NO_PAPER, Some(paperless()), true)],
            None,
            (LIVE, Rule::Auto, ZERO),
            FREE,
            vec![(LIVE, Chosen, None, ZERO), (NO_PAPER, Passed, TIE, ZERO)],
        ),
        (
            "two free paper rows",
            buy(),
            vec![paper(), row("first_paper_lexx", Some(first()), false)],
            None,
            (PAPER, Rule::Auto, ZERO),
            FREE,
            vec![
                (PAPER, Chosen, None, ZERO),
                ("first_paper_lexx", Passed, TIE, ZERO),
            ],
        ),
        (
            "the sim linked before a free paper row",
            buy(),
            vec![sim(), paper()],
            None,
            (PAPER, Rule::Auto, ZERO),
            FREE,
            vec![(SIM, Passed, LAST, ZERO), (PAPER, Chosen, None, ZERO)],
        ),
        (
            "the sim beside a live row",
            live(),
            vec![first_live(), sim()],
            None,
            (LIVE, Rule::Auto, ZERO),
            FREE,
            vec![
                (LIVE, Chosen, None, ZERO),
                (SIM, Skipped, Some("paper row, order is live"), None),
            ],
        ),
        (
            "the sim alone",
            buy(),
            vec![sim()],
            None,
            (SIM, Rule::Auto, ZERO),
            "taji_sim: the sim charges no fee",
            vec![(SIM, Chosen, None, ZERO)],
        ),
        (
            "two option contracts at $0.50",
            contracts(InstrumentClass::Option, Decimal::new(2, 0)),
            vec![paper()],
            None,
            (PAPER, Rule::Auto, Some(Decimal::ONE)),
            "lowest fee: $1",
            vec![(PAPER, Chosen, None, Some(Decimal::ONE))],
        ),
        (
            "a future, the sim linked first",
            future(),
            vec![sim(), futures()],
            None,
            (FUTURES, Rule::Auto, future_fee),
            "lowest fee: $1.75",
            vec![
                (SIM, Passed, LAST, ZERO),
                (FUTURES, Chosen, None, future_fee),
            ],
        ),
        (
            "a future, the sim alone",
            future(),
            vec![sim()],
            None,
            (SIM, Rule::Auto, ZERO),
            "taji_sim: the sim charges no fee",
            vec![(SIM, Chosen, None, ZERO)],
        ),
        (
            "a future, the sim preferred",
            future(),
            vec![sim(), futures()],
            Some(SIM),
            (SIM, Rule::Prefer, ZERO),
            "link.prefer names taji_sim",
            vec![
                (SIM, Chosen, None, ZERO),
                (
                    FUTURES,
                    Passed,
                    Some("link.prefer names taji_sim"),
                    future_fee,
                ),
            ],
        ),
    ] {
        let routed = route(&intent, &rows, prefer, false, venue_fee).expect(case);
        assert_eq!(
            (routed.account.as_str(), routed.rule, routed.fee),
            won,
            "{case}"
        );
        assert!(routed.why.starts_with(why), "{case}: {}", routed.why);
        let got: Vec<_> = (routed.rows.iter())
            .map(|row| {
                (
                    row.account.as_str(),
                    row.verdict,
                    row.reason.as_deref(),
                    row.fee,
                )
            })
            .collect();
        assert_eq!(got, verdicts, "{case}");
    }
    let alone = route(&buy(), &[sim()], None, false, venue_fee).expect("the only row");
    assert_eq!(alone.why, "taji_sim: the sim charges no fee");
}

/// `$1` an order on `cheap`, `$2` on any other venue.
fn flat(venue: Venue, cheap: Venue) -> Option<Fee> {
    Some(Fee {
        per_order: Decimal::from(if venue == cheap { 1 } else { 2 }),
        per_share: Decimal::ZERO,
        per_contract: Decimal::ZERO,
        per_micro: None,
        source: "a test's table",
        as_of: "",
    })
}

/// Rule 4 between two venues is the fee table's alone: each table's cheaper
/// venue wins whichever is linked first, and though its slippage makes its
/// all-in the higher. An unmeasured fee ranks after every measured one; two of
/// them tie in link order.
#[test]
fn the_fee_alone_ranks_two_venues() {
    let one = row("first_paper_xxxx", Some(first()), false);
    let two = row("second_paper_xxxx", Some(second()), false);
    let tables: [(FeeTable, &RouteRow); 2] = [
        (|venue, _| flat(venue, first()), &one),
        (|venue, _| flat(venue, second()), &two),
    ];
    for (fees, cheaper) in tables {
        for rows in [[one.clone(), two.clone()], [two.clone(), one.clone()]] {
            let routed = route(&buy(), &rows, None, false, fees).expect("a row");
            assert_eq!(
                (routed.account.as_str(), routed.fee),
                (cheaper.account.as_str(), Some(Decimal::ONE)),
                "{} linked first",
                rows[0].account
            );
        }
    }

    for rows in [[one.clone(), two.clone()], [two.clone(), one.clone()]] {
        let ranked = |fees: FeeTable| {
            let routed = route(&buy(), &rows, None, false, fees).expect("a row");
            let lost = (routed
                .rows
                .iter()
                .find(|row| row.verdict == Standing::Passed))
            .expect("the loser");
            (routed.account, routed.fee, lost.reason.clone(), lost.fee)
        };
        assert_eq!(
            ranked(|venue, _| flat(venue, first()).filter(|_| venue == second())),
            (
                two.account.clone(),
                Some(Decimal::from(2)),
                Some("fee not measured".to_string()),
                None
            ),
            "{} linked first",
            rows[0].account
        );
        assert_eq!(
            ranked(|_, _| None),
            (
                rows[0].account.clone(),
                None,
                Some("fee not measured: link order".to_string()),
                None
            )
        );
    }

    let fees: FeeTable = |venue, _| flat(venue, first());
    let rows = [sampled(one, "1", 40), two];
    let routed = route(&nq_bracket("1"), &rows, None, false, fees).expect("a row");
    assert_eq!(routed.account, "first_paper_xxxx", "the higher all-in");
    let all_in: Vec<Option<Decimal>> = routed
        .rows
        .iter()
        .map(|row| row.cost.as_ref().and_then(|c| c.all_in))
        .collect();
    assert_eq!(
        all_in,
        [Some(Decimal::new(2200, 2)), Some(Decimal::new(400, 2))]
    );
}

/// A venue pricing a micro future apart from a regular one is paid its micro
/// figure: `MESZ6` at $0.50 a contract, `ESZ6` at $1.75.
#[test]
fn a_micro_future_pays_the_micro_commission() {
    let rows = [row("second_paper_simx", Some(second()), false)];
    let fee = |symbol: &str| {
        let kind: OrderKind = serde_json::from_value(serde_json::json!({"Order": {
            "instrument": (taji_brokerage::Instrument::of_symbol(symbol).unwrap()),
            "side": "Buy", "qty": "3", "entry": {"Limit": "5000"}, "tif": "Day"
        }}))
        .expect("a future order");
        let intent = RouteIntent::of(&kind, &[], false, None);
        route(&intent, &rows, None, false, venue_fee)
            .expect("the paper row")
            .fee
    };
    assert_eq!(fee("MESZ6"), Some(Decimal::new(150, 2)));
    assert_eq!(fee("ESZ6"), Some(Decimal::new(525, 2)));
}

/// A preference on the wrong side is ignored, and `why` says so rather than
/// leaving the reader to wonder which rule chose.
#[test]
fn a_preference_serves_or_says_why_it_did_not() {
    let rows = [paper(), row(LIVE, Some(first()), true)];
    let routed = route(&buy(), &rows, Some(PAPER), false, venue_fee).expect("the preferred row");
    assert_eq!(routed.account, PAPER);
    assert!(
        routed.why.starts_with("link.prefer names first_paper_le01"),
        "{}",
        routed.why
    );

    let mut live = buy();
    live.live = true;
    let routed = route(&live, &rows, Some(PAPER), false, venue_fee).expect("a live row");
    assert_eq!(routed.account, LIVE);
    assert!(
        routed.why.starts_with(
            "link.prefer names first_paper_le01: paper row, order is live, so the rule chose"
        ),
        "{}",
        routed.why
    );

    // A preference naming a row that cannot take this order, and one naming a
    // row this device never linked.
    let mut long_only = paper();
    long_only.account = "first_paper_other".to_string();
    long_only.can.short = Some(false);
    let mut sell_short = buy();
    sell_short.short = true;
    let routed = route(
        &sell_short,
        &[paper(), long_only],
        Some("first_paper_other"),
        false,
        venue_fee,
    )
    .expect("the other row");
    assert_eq!(routed.account, PAPER);
    assert!(
        routed.why.contains("which cannot take this order"),
        "{}",
        routed.why
    );

    let routed = route(
        &buy(),
        &[paper()],
        Some("second_paper_xxxx"),
        false,
        venue_fee,
    )
    .expect("the only row");
    assert!(routed.why.contains("which is not linked"), "{}", routed.why);

    // `intelligent` is the absence of a preference, not a handle.
    assert_eq!(
        route(&buy(), &[paper()], Some(INTELLIGENT), false, venue_fee)
            .expect("the only row")
            .why,
        route(&buy(), &[paper()], None, false, venue_fee)
            .expect("the only row")
            .why
    );
}

/// Rule 5: one entry per BOUND row, a row on the other side of the line saying
/// so, and an unbound one is never a candidate and never a skip line either: it
/// is not this root's to refuse for.
#[test]
fn no_route_names_every_bound_row_it_passed_over() {
    let no_trade = paper_with(|r| r.can.trade = Some(false));
    let mut unbound = row("second_paper_xxxx", Some(second()), false);
    unbound.bound = false;
    for (case, intent, rows, want) in [
        (
            "a live order, two paper rows",
            buy_with(|o| o.live = true),
            vec![sim(), paper()],
            vec![
                (SIM, "paper row, order is live"),
                (PAPER, "paper row, order is live"),
            ],
        ),
        (
            "an unflagged order, a live row",
            buy(),
            vec![row(NO_PAPER, Some(paperless()), true)],
            vec![(NO_PAPER, "live row, order is not live")],
        ),
        (
            "an unbound row",
            buy(),
            vec![no_trade, unbound],
            vec![(PAPER, "does not trade equity")],
        ),
    ] {
        let refusal = route(&intent, &rows, None, false, venue_fee).expect_err(case);
        assert_eq!(
            (refusal.status(), refusal.word()),
            (409, "no_route"),
            "{case}"
        );
        let Refusal::NoRoute { rows, .. } = refusal else {
            unreachable!()
        };
        assert_eq!(skipped(&rows), want, "{case}");
    }
}

/// A row that cannot take the order loses it to one that can: `rows` carries it
/// with its reason and no cost, and `why` names only the rule that decided.
#[test]
fn the_answer_carries_what_it_skipped() {
    let whole = paper_with(|r| {
        r.can.notional = Some(false);
        r.can.fractional = Some(false);
    });
    let mut sends_both = sim();
    sends_both.can.notional = Some(true);
    sends_both.can.fractional = Some(true);
    let mut unpaired = paper_with(|r| r.can.native_pair = Some(false));
    unpaired.account = "first_paper_other".to_string();
    let mut paired = sim();
    paired.can.pair = Some(true);
    let curb_option: OrderKind = serde_json::from_value(serde_json::json!({"Order": {
        "instrument": {"Option": {"root": "SPX", "expiry": "2026-10-16", "strike": "7500",
            "right": "Call"}},
        "side": "Buy", "qty": "1", "entry": {"Limit": "0.05"}, "tif": "Day",
        "session": "extended", "effect": "Open"
    }}))
    .expect("an option kind");
    let mut regular = row("second_live_xxxx", Some(second()), true);
    regular.can.sessions = Some(vec!["regular".into()]);
    let mut curb = row(NO_PAPER, Some(paperless()), true);
    curb.can.sessions = Some(vec!["regular".into(), "extended".into(), "24h".into()]);
    let mut no_trade = sampled(paper(), "0.01", 40);
    no_trade.can.trade = Some(false);
    for (case, intent, rows, won, passed_over) in [
        (
            "a bracket",
            buy_with(|o| o.bracket = true),
            [unpaired, paper()],
            PAPER,
            ("first_paper_other", "no native bracket"),
        ),
        (
            "a dollar order",
            buy_with(|o| o.notional = true),
            [whole.clone(), sends_both.clone()],
            SIM,
            (PAPER, "no notional orders"),
        ),
        (
            "a fraction",
            buy_with(|o| o.fractional = true),
            [whole, sends_both],
            SIM,
            (PAPER, "no fractional shares"),
        ),
        (
            "two exit pairs",
            buy_with(|o| o.pairs = 2),
            [paper_with(|r| r.can.pair = Some(false)), paired],
            SIM,
            (PAPER, "first_paper_le01 does not send bracket"),
        ),
        (
            "more than its buying power",
            equity(aapl("Buy", "10", serde_json::json!({"Limit": "50"})), &[]),
            [with_power(paper(), 100), with_power(sim(), 10_000)],
            SIM,
            (PAPER, "buying_power"),
        ),
        (
            "an option in the curb session",
            RouteIntent::of(&curb_option, &[], true, None),
            [regular, curb],
            NO_PAPER,
            ("second_live_xxxx", "not in the extended session"),
        ),
        (
            "a class a sampled row does not trade",
            buy(),
            [no_trade, sim()],
            SIM,
            (PAPER, "does not trade equity"),
        ),
    ] {
        let routed = route(&intent, &rows, None, false, venue_fee).expect(case);
        assert_eq!(routed.account, won, "{case}");
        assert_eq!(skipped(&routed.rows), [passed_over], "{case}");
        assert!(!routed.why.contains("skipped"), "{case}: {}", routed.why);
        let skipped = (routed.rows.iter())
            .find(|row| row.verdict == Standing::Skipped)
            .expect(case);
        assert_eq!(skipped.cost, None, "{case}");
        assert_eq!(
            serde_json::to_value(skipped).unwrap().get("cost"),
            Some(&serde_json::Value::Null),
            "{case}"
        );
    }
}

/// Approval: an unnamed live order passes over a live row the user has not
/// approved, with the reason; a preference for one is passed over too; naming
/// it reaches it (the live-intent rule still demands `live`); a holder that is not approved
/// is no route rather than a silent owner.
#[test]
fn an_unapproved_live_row_is_reached_only_by_name() {
    let mut live = buy();
    live.live = true;
    let mut unapproved = row(LIVE, Some(first()), true);
    unapproved.approved = false;
    assert_eq!(reason(&[unapproved.clone()], &live), ["not approved"]);

    let approved = row(NO_PAPER, Some(paperless()), true);
    let routed = route(
        &live,
        &[unapproved.clone(), approved],
        Some(LIVE),
        false,
        venue_fee,
    )
    .expect("the approved row");
    assert_eq!(
        (routed.account.as_str(), routed.rule),
        (NO_PAPER, Rule::Auto)
    );
    assert!(
        routed.why.contains("which is not approved"),
        "{}",
        routed.why
    );
    assert!(!routed.why.contains("skipped"), "{}", routed.why);

    let mut named = live.clone();
    named.account = Some(LIVE.to_string());
    let routed = route(&named, &[unapproved.clone()], None, false, venue_fee).expect("named");
    assert_eq!((routed.account.as_str(), routed.rule), (LIVE, Rule::Named));
    named.live = false;
    assert_eq!(
        route(&named, &[unapproved.clone()], None, false, venue_fee)
            .expect_err("the live-intent rule")
            .word(),
        "live_intent"
    );

    let mut holder = unapproved;
    holder.holds = true;
    let mut owned = live;
    owned.owned = true;
    assert_eq!(
        route(&owned, &[holder], None, false, venue_fee)
            .expect_err("not approved")
            .word(),
        "no_route"
    );
}

/// `explicit`: a choice the rule would make is `account_required`, carrying
/// every bound row and where `auto` would have sent it; a named row and an
/// owner are facts, not choices, and still resolve.
#[test]
fn explicit_routing_asks_for_the_account() {
    let rows = [sim(), paper()];
    match route(&buy(), &rows, None, true, venue_fee) {
        Err(Refusal::AccountRequired { rows: named, would }) => {
            assert_eq!(named, [SIM, PAPER]);
            assert_eq!((would.account.as_str(), would.rule), (PAPER, Rule::Auto));
        }
        other => panic!("{other:?}"),
    }
    let refusal = route(&buy(), &rows, Some(PAPER), true, venue_fee).expect_err("prefer");
    assert_eq!(
        (refusal.status(), refusal.word()),
        (409, "account_required")
    );

    let mut named = buy();
    named.account = Some(SIM.to_string());
    assert_eq!(
        route(&named, &rows, None, true, venue_fee)
            .expect("named")
            .rule,
        Rule::Named
    );

    let mut holder = paper();
    holder.holds = true;
    let mut owned = buy();
    owned.owned = true;
    let routed = route(&owned, &[sim(), holder], None, true, venue_fee).expect("owner");
    assert_eq!((routed.account.as_str(), routed.rule), (PAPER, Rule::Owner));
}

/// A kind reads as the intent a route asks with: class, size, shape, session,
/// tif, legs, short and fractional off the kind itself.
#[test]
fn a_kind_is_its_route_intent() {
    let kind: OrderKind = serde_json::from_value(serde_json::json!({"Order": {
        "instrument": {"Equity": {"symbol": "AAPL"}}, "side": "Sell", "qty": "1.5", "entry": {"Limit": "180"},
        "tif": "Gtc", "session": "extended"
    }}))
    .expect("an equity kind");
    let intent = RouteIntent::of(&kind, &[], true, None);
    assert_eq!(intent.class, InstrumentClass::Equity);
    assert_eq!(intent.qty, Decimal::new(15, 1));
    assert_eq!(
        (
            intent.order_type.as_str(),
            intent.session.as_str(),
            intent.tif.as_str()
        ),
        ("limit", "extended", "gtc")
    );
    assert!(intent.short && intent.fractional && intent.live && !intent.owned);
    assert_eq!(intent.prices, [Decimal::new(180, 0)]);
    let held = RouteIntent::of(&kind, &[PAPER.to_string()], false, None);
    assert!(
        !held.short && held.owned,
        "a sell against a holding closes it"
    );
    let ratio: OrderKind = serde_json::from_value(serde_json::json!({"Spread": {
        "legs": [{"instrument": "future:ESZ26", "side": "Buy", "ratio": 1},
            {"instrument": "future:ESH27", "side": "Sell", "ratio": 1}],
        "qty": "1", "net": {"Debit": "1.20"}, "tif": "Day"
    }}))
    .expect("a futures spread");
    let futures = RouteIntent::of(&ratio, &[], false, None);
    assert_eq!(
        (calendar().legs, futures.legs, intent.legs),
        (2, 1, 1),
        "the legs of an option spread alone"
    );
}

fn with_power(mut row: RouteRow, dollars: i64) -> RouteRow {
    row.buying_power = Some(Decimal::new(dollars, 0));
    row
}

fn equity(json: serde_json::Value, holders: &[String]) -> RouteIntent {
    let kind: OrderKind = serde_json::from_value(json).expect("an equity kind");
    RouteIntent::of(&kind, holders, false, None)
}

/// A day order for `qty` AAPL shares, as the wire states it.
fn aapl(side: &str, qty: &str, entry: serde_json::Value) -> serde_json::Value {
    serde_json::json!({"Order": {"instrument": {"Equity": {"symbol": "AAPL"}}, "side": side,
        "qty": qty, "entry": entry, "tif": "Day"}})
}

/// `kind`, stated to close what is held.
fn closing(mut kind: serde_json::Value) -> serde_json::Value {
    kind["Order"]["effect"] = "Close".into();
    kind
}

/// Rule 4 weighs buying power against what the order states it spends, a buy's
/// or a short's qty × limit: never `None` for one `validate` passes, which would
/// pass the screen. A closing sell spends nothing and a market buy states no
/// price, so neither is weighed; a row whose buying power is unknown passes.
#[test]
fn a_row_short_of_what_the_order_spends_is_skipped() {
    use taji_brokerage::intent::{MAX_PRICE, MAX_SIZE};
    let limit = || serde_json::json!({"Limit": "50"});
    let ceiling = serde_json::json!({"Order": {
        "instrument": {"Crypto": {"pair": "BTC/USD"}}, "side": "Buy", "qty": MAX_SIZE,
        "entry": {"Limit": MAX_PRICE}, "tif": "Gtc"}});
    let kind: OrderKind = serde_json::from_value(ceiling.clone()).expect("a crypto kind");
    assert_eq!(kind.validate(), Ok(()));
    let spends = Some(Decimal::new(500, 0));
    let short_of_it = Some("buying_power");
    for (case, kind, power, short, cost, want) in [
        (
            "a buy",
            aapl("Buy", "10", limit()),
            Some(100),
            false,
            spends,
            short_of_it,
        ),
        (
            "a buy, buying power unknown",
            aapl("Buy", "10", limit()),
            None,
            false,
            spends,
            None,
        ),
        (
            "a buy at the ceiling",
            ceiling,
            Some(1),
            false,
            Some(MAX_SIZE * MAX_PRICE),
            short_of_it,
        ),
        (
            "a market buy",
            aapl("Buy", "10", "Market".into()),
            Some(1),
            false,
            None,
            None,
        ),
        (
            "a closing sell",
            closing(aapl("Sell", "10", limit())),
            Some(1),
            false,
            None,
            None,
        ),
        (
            "a short",
            aapl("Sell", "10", limit()),
            Some(1),
            true,
            spends,
            short_of_it,
        ),
    ] {
        let intent = equity(kind, &[]);
        assert_eq!((intent.short, intent.cost), (short, cost), "{case}");
        let row = match power {
            Some(dollars) => with_power(paper(), dollars),
            None => paper(),
        };
        assert_alone(case, &row, &intent, want);
    }
}

/// A touched order states its trigger and an auction its price; a trail-limit
/// states none, its offset being a distance, and a VOL order none, its figure
/// being a volatility. A limit (a touched one's, an auction's) is what a buy
/// spends.
#[test]
fn each_shape_states_its_prices_and_what_a_buy_spends() {
    let d = |n| Decimal::new(n, 0);
    let buy = |exec| aapl("Buy", "10", exec);
    let vol = serde_json::json!({"Order": {
        "instrument": {"Option": {"root": "SPY", "expiry": "2026-10-16", "strike": "600",
            "right": "Call"}},
        "side": "Buy", "qty": "1", "tif": "Day", "effect": "Open",
        "entry": {"Vol": {"volatility": "0.25", "per": "annual"}}
    }});
    for (word, kind, prices, cost) in [
        (
            "mit",
            buy(serde_json::json!({"Mit": "50"})),
            vec![d(50)],
            None,
        ),
        (
            "lit",
            buy(serde_json::json!({"Lit": {"trigger": "50", "limit": "51"}})),
            vec![d(50), d(51)],
            Some(d(510)),
        ),
        (
            "auction",
            buy(serde_json::json!({"Auction": "50"})),
            vec![d(50)],
            Some(d(500)),
        ),
        ("mtl", buy(serde_json::json!("Mtl")), vec![], None),
        (
            "trailing_stop_limit",
            buy(
                serde_json::json!({"TrailingStopLimit": {"trail": {"Percent": "5"}, "limit_offset": "1"}}),
            ),
            vec![],
            None,
        ),
        ("vol", vol, vec![], None),
    ] {
        let intent = equity(kind, &[]);
        assert_eq!(intent.order_type, word);
        assert_eq!((intent.prices, intent.cost), (prices, cost), "{word}");
    }
}

/// Rule 3 is not second-guessed: a named row is taken whatever its buying
/// power, and even where its flags say the venue will refuse: the venue's
/// refusal is the answer.
#[test]
fn a_named_row_is_not_skipped_for_its_buying_power_or_its_asset_flags() {
    for (case, row, intent) in [
        (
            "buying power under the cost",
            with_power(paper(), 1),
            buy_with(|o| o.cost = Some(Decimal::new(500, 0))),
        ),
        (
            "a name not shortable",
            with_asset(Some(false), None, None),
            buy_with(|o| o.short = true),
        ),
    ] {
        let routed = route(&named(intent), &[row], None, false, venue_fee).expect(case);
        assert_eq!(
            (routed.account.as_str(), routed.rule),
            (PAPER, Rule::Named),
            "{case}"
        );
    }
}

/// Exits ride a market, limit, stop or stop-limit entry; a trailing stop or
/// an auction entry is refused in the ticket's words.
#[test]
fn a_bracket_rides_a_stop_entry() {
    for entry in ["market", "limit", "stop", "stop_limit"] {
        assert_eq!(drops(SIM, true, entry, "day", false), None, "{entry}");
    }
    for entry in ["trailing_stop", "moo", "loc"] {
        assert_eq!(
            drops(SIM, true, entry, "day", false).as_deref(),
            Some("a bracket's entry is market, limit, stop or stop limit"),
            "{entry}"
        );
    }
}

fn with_asset(
    shortable: Option<bool>,
    easy_to_borrow: Option<bool>,
    fractionable: Option<bool>,
) -> RouteRow {
    let mut row = paper();
    row.asset = AssetFacts {
        shortable,
        easy_to_borrow,
        fractionable,
        ..AssetFacts::default()
    };
    row
}

/// A row's asset facts as Alpaca's published rules state them: the 2-decimal
/// ladder from $1, 9 decimals of quantity, a USD pair's $10 minimum.
fn ruled(qty_step: &str, min_qty: &str, min_notional: Option<i64>) -> RouteRow {
    let mut row = paper();
    row.asset.facts.qty_step = qty_step.parse().ok();
    row.asset.facts.min_qty = min_qty.parse().ok();
    row.asset.facts.ticks = Some(taji_brokerage::facts::Ticks(vec![
        taji_brokerage::facts::Rung {
            from: Decimal::ZERO,
            increment: Decimal::new(1, 4),
        },
        taji_brokerage::facts::Rung {
            from: Decimal::ONE,
            increment: Decimal::new(1, 2),
        },
    ]));
    row.asset.min_notional = min_notional.map(Decimal::from);
    row
}

fn named(mut intent: RouteIntent) -> RouteIntent {
    intent.account = Some(PAPER.to_string());
    intent
}

/// Rule 3 refuses on the named row what the venue certainly refuses, in one
/// sentence, and answers the row's own verdict.
#[test]
fn a_named_row_refuses_what_the_venue_refuses() {
    let whole = ruled("1", "1", None);
    let refuse = |row: &RouteRow, intent: RouteIntent| match route(
        &named(intent),
        std::slice::from_ref(row),
        None,
        false,
        venue_fee,
    ) {
        Err(Refusal::NoRoute { detail, rows }) => {
            assert_eq!(skipped(&rows), [(PAPER, detail.as_str())]);
            detail
        }
        other => panic!("{other:?}"),
    };

    let mut half = buy();
    half.qty = Decimal::new(15, 1);
    assert_eq!(refuse(&whole, half), "qty 1.5 is off the step of 1");

    let mut off = buy();
    off.prices = vec![Decimal::new(10_005, 3)];
    assert_eq!(
        refuse(&whole, off.clone()),
        "10.005 is off the tick of 0.01"
    );
    off.prices = vec![Decimal::new(5012, 4)];
    assert!(
        route(
            &named(off),
            std::slice::from_ref(&whole),
            None,
            false,
            venue_fee
        )
        .is_ok()
    );

    for (px, said) in [(0, "0"), (-5, "-5")] {
        let mut free = buy();
        free.prices = vec![Decimal::new(px, 0)];
        assert_eq!(
            refuse(&whole, free),
            format!("a price must be above 0, got {said}")
        );
    }

    let mut cheap = buy();
    cheap.qty = Decimal::new(1, 0);
    cheap.notional = true;
    cheap.cost = Some(Decimal::new(50, 2));
    assert_eq!(
        refuse(&ruled("1", "1", Some(10)), cheap),
        "$0.50 is under the minimum order of $10"
    );

    let pair = ruled("0.000000001", "0.000016656", Some(10));
    let mut dust = buy();
    dust.class = InstrumentClass::Crypto;
    dust.qty = Decimal::new(1, 6);
    assert_eq!(
        refuse(&pair, dust.clone()),
        "qty 0.000001 is under the minimum of 0.000016656"
    );

    let mut coin = pair.clone();
    coin.can.tifs = Some(vec!["GTC".into(), "IOC".into()]);
    let mut day = dust;
    day.qty = Decimal::ONE;
    assert_eq!(refuse(&coin, day), "crypto takes GTC or IOC, not DAY");

    let mut whole_only = whole;
    whole_only.asset.fractionable = Some(false);
    let mut dollars = buy();
    dollars.notional = true;
    assert_eq!(
        refuse(&whole_only, dollars),
        "this name trades whole shares only"
    );
}

/// Rule 2's single holder is weighed the same, and a buy under the dollar
/// minimum is refused where it states its cost.
#[test]
fn a_holder_row_refuses_what_the_venue_refuses() {
    let mut holder = ruled("1", "1", Some(10));
    holder.holds = true;
    let mut owned = buy();
    owned.owned = true;
    owned.qty = Decimal::new(15, 1);
    assert_eq!(
        reason(&[holder.clone()], &owned),
        ["qty 1.5 is off the step of 1"]
    );
    owned.qty = Decimal::ONE;
    owned.cost = Some(Decimal::new(250, 2));
    assert_eq!(
        reason(&[holder.clone()], &owned),
        ["$2.50 is under the minimum order of $10"]
    );
    owned.cost = None;
    assert_eq!(
        route(&owned, &[holder], None, false, venue_fee)
            .expect("a whole share")
            .rule,
        Rule::Owner
    );
}

/// The venue's dollar minimum is read off its instrument row.
#[test]
fn asset_facts_read_the_venues_minimum_order() {
    let row = serde_json::json!({"min_notional": "10", "tradable": true});
    assert_eq!(AssetFacts::of(&row).min_notional, Some(Decimal::new(10, 0)));
    assert_eq!(
        AssetFacts::of(&serde_json::json!({"min_notional": null})).min_notional,
        None
    );
}

const FUTURES: &str = "second_paper_simx";

/// A bracketed buy of `qty` NQZ6, as a kind reads.
fn nq_bracket(qty: &str) -> RouteIntent {
    let kind: OrderKind = serde_json::from_value(serde_json::json!({"Order": {
        "instrument": (taji_brokerage::Instrument::of_symbol("NQZ6").unwrap()),
        "side": "Buy", "qty": qty, "entry": {"Limit": "21470"}, "tif": "Day",
        "exits": [{"qty": qty, "take": "21500", "stop": {"price": "21450"}}]
    }}))
    .expect("a bracketed future");
    RouteIntent::of(&kind, &[], false, None)
}

fn sampled(mut row: RouteRow, points: &str, fills: u32) -> RouteRow {
    row.sample = Sample {
        points: (fills >= 20).then(|| points.parse().unwrap()),
        fills,
        fill_rate: Some(Decimal::new(64, 2)),
        limits: 25,
    };
    row
}

fn chosen_cost(intent: &RouteIntent, rows: &[RouteRow], fees: FeeTable) -> RouteCost {
    let routed = route(intent, rows, None, false, fees).expect("a route");
    routed
        .rows
        .into_iter()
        .find(|row| row.verdict == Standing::Chosen)
        .and_then(|row| row.cost)
        .expect("the chosen row's cost")
}

/// A bracket pays its fee both ways plus the row's measured exit slippage: 2 NQ
/// at $1.75 each way, 0.2 pts × 20 × 2. Under 20 stop fills the slippage is not
/// stated and all-in is the fees; with no stop there is the fee once and no
/// slippage, however full the sample. The sim's fee is a measured $0.
#[test]
fn an_order_costs_its_fees_and_the_exit_slippage_its_row_measured() {
    let intent = nq_bracket("2");
    assert_eq!(intent.point_value, Some(Decimal::from(20)));
    let futures = |fills| sampled(row(FUTURES, Some(second()), false), "0.2", fills);
    for (case, intent, row, want) in [
        (
            "a bracket, 40 stop fills",
            intent.clone(),
            futures(40),
            serde_json::json!({"fees": "7.00", "slippage": {"points": "0.2000", "usd": "8.00"},
                "fills": 40, "fill_rate": "0.64", "limits": 25, "all_in": "15.00", "paper": true,
                "basis": "fees $7.00 both ways + exit slippage 0.2000 pts ($8.00), mean of the last 40 stop fills, paper"}),
        ),
        (
            "a bracket, 7 stop fills",
            intent,
            futures(7),
            serde_json::json!({"fees": "7.00", "slippage": null,
                "fills": 7, "fill_rate": "0.64", "limits": 25, "all_in": "7.00", "paper": true,
                "basis": "fees $7.00 both ways; exit slippage not measured: 7 stop fills of 20"}),
        ),
        (
            "no stop",
            buy(),
            sampled(paper(), "0.01", 40),
            serde_json::json!({"fees": "0.00", "slippage": null,
                "fills": 40, "fill_rate": "0.64", "limits": 25, "all_in": "0.00", "paper": true,
                "basis": "fees $0.00; no stop, no exit slippage"}),
        ),
        (
            "the sim",
            buy(),
            sim(),
            serde_json::json!({"fees": "0.00", "slippage": null,
                "fills": 0, "fill_rate": null, "limits": 0, "all_in": "0.00", "paper": true,
                "basis": "fees $0.00; no stop, no exit slippage"}),
        ),
    ] {
        let cost = chosen_cost(&intent, &[row], venue_fee);
        assert_eq!(serde_json::to_value(&cost).unwrap(), want, "{case}");
    }
}

/// The SEC Section 31 fee falls on a sale: 100 sh at $50 is $5,000 of
/// proceeds, × $20.60 per million = $0.103, rounded half away from zero to the
/// cent: $0.10. A buy and a futures sale carry none. It is not measured where a
/// market sale states no proceeds or the venue declares no levy, and stated
/// beside a commission that is unknown. A short names the borrow it does not
/// measure.
#[test]
fn a_sale_adds_its_sec_fee_or_says_it_is_not_measured() {
    let known: FeeTable = venue_fee;
    let unknown: FeeTable = |_, _| None;
    let limit = || serde_json::json!({"Limit": "50"});
    let sale = || closing(aapl("Sell", "100", limit()));
    let futures = || row(FUTURES, Some(second()), false);
    let nq = serde_json::json!({"Order": {
        "instrument": (taji_brokerage::Instrument::of_symbol("NQZ6").unwrap()),
        "side": "Sell", "qty": "2", "entry": {"Limit": "21470"}, "tif": "Day"}});
    let cents = |n| Some(Decimal::new(n, 2));
    for (case, kind, holder, row, table, fees, basis) in [
        (
            "a sale",
            sale(),
            Some(PAPER),
            paper(),
            known,
            cents(10),
            "fees $0.10 (SEC fee $0.10); no stop, no exit slippage",
        ),
        (
            "a buy",
            closing(aapl("Buy", "100", limit())),
            None,
            paper(),
            known,
            cents(0),
            "fees $0.00; no stop, no exit slippage",
        ),
        (
            "a future's sale",
            nq,
            None,
            futures(),
            known,
            cents(350),
            "fees $3.50; no stop, no exit slippage",
        ),
        (
            "a short",
            aapl("Sell", "100", limit()),
            None,
            paper(),
            known,
            cents(10),
            "fees $0.10 (SEC fee $0.10); no stop, no exit slippage; borrow not measured",
        ),
        (
            "a market sale",
            closing(aapl("Sell", "100", "Market".into())),
            Some(PAPER),
            paper(),
            known,
            cents(0),
            "fees $0.00; no stop, no exit slippage; SEC fee not measured: no price",
        ),
        (
            "a venue that declares no levy",
            sale(),
            Some(FUTURES),
            futures(),
            known,
            cents(0),
            "fees $0.00; no stop, no exit slippage; SEC fee not measured",
        ),
        (
            "an unknown commission",
            sale(),
            Some(PAPER),
            paper(),
            unknown,
            None,
            "commission not measured; SEC fee $0.10",
        ),
    ] {
        let holders: Vec<String> = holder.into_iter().map(String::from).collect();
        let cost = chosen_cost(&equity(kind, &holders), &[row], table);
        assert_eq!(
            (cost.fees, cost.all_in, cost.basis.as_str()),
            (fees, fees, basis),
            "{case}"
        );
    }

    // An option's proceeds count its multiplier: 10 contracts at $2.50.
    let option = equity(
        serde_json::json!({"Order": {"instrument": (taji_brokerage::Instrument::of_symbol("AAPL  271217C00200000").unwrap()),
            "side": "Sell", "qty": "10", "entry": {"Limit": "2.50"}, "tif": "Day"}}),
        &[],
    );
    assert_eq!(option.sale, Some(Decimal::new(2500, 0)));
}
