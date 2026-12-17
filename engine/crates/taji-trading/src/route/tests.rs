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

/// The skipped rows of an answer, `(account, reason)`.
fn skipped(rows: &[Verdict]) -> Vec<(String, String)> {
    rows.iter()
        .filter(|row| row.verdict == Standing::Skipped)
        .map(|row| (row.account.clone(), row.reason.clone().unwrap_or_default()))
        .collect()
}

fn reason(rows: &[RouteRow], intent: &RouteIntent) -> Vec<String> {
    match route(intent, rows, None, false, venue_fee) {
        Err(Refusal::NoRoute { rows, .. }) => rows.into_iter().filter_map(|s| s.reason).collect(),
        other => panic!("{other:?}"),
    }
}

/// Every reason the filter drops a row for, each seen alone.
#[test]
fn each_skip_reason_is_its_own_word() {
    let mut no_trade = paper();
    no_trade.can.trade = Some(false);
    assert_eq!(reason(&[no_trade], &buy()), ["does not trade equity"]);

    let mut single_leg = paper();
    single_leg.can.multi_leg = Some(false);
    let mut spread = buy();
    spread.legs = 4;
    assert_eq!(reason(&[single_leg], &spread), ["no multi-leg orders"]);

    let mut unpaired = paper();
    unpaired.can.native_pair = Some(false);
    let mut bracketed = buy();
    bracketed.bracket = true;
    assert_eq!(reason(&[unpaired], &bracketed), ["no native bracket"]);

    let mut long_only = paper();
    long_only.can.short = Some(false);
    let mut sell_short = buy();
    sell_short.short = true;
    assert_eq!(reason(&[long_only], &sell_short), ["no short selling"]);

    let mut no_stop = paper();
    no_stop.can.order_kinds = Some(vec!["market".into(), "limit".into()]);
    let mut stopped = buy();
    stopped.order_type = "stop".to_string();
    assert_eq!(reason(&[no_stop], &stopped), ["no stop order"]);

    let mut day_only = paper();
    day_only.can.tifs = Some(vec!["DAY".into()]);
    let mut gtc = buy();
    gtc.tif = "GTC".to_string();
    assert_eq!(reason(&[day_only], &gtc), ["equity takes DAY, not GTC"]);

    let mut rth = paper();
    rth.can.sessions = Some(vec!["regular".into()]);
    let mut h24 = buy();
    h24.session = "24h".to_string();
    assert_eq!(reason(&[rth], &h24), ["not in the 24h session"]);

    // A capability nobody declared is `not measured`, and it passes.
    assert_eq!(
        route(&spread, &[paper()], None, false, venue_fee)
            .expect("not measured passes")
            .account,
        PAPER
    );
    assert_eq!(
        route(&sell_short, &[paper()], None, false, venue_fee)
            .expect("an unmeasured short passes")
            .account,
        PAPER
    );
}

/// A constrained order skips a row that does not declare its words, naming
/// the ones missing; an undeclared row passes.
#[test]
fn route_skips_a_row_that_does_not_hold_constraints() {
    let mut plain = paper();
    plain.can.constraints = Some(vec!["all_or_none".to_string()]);
    let mut held = buy();
    held.constraints = vec!["all_or_none".to_string(), "book_only".to_string()];
    assert_eq!(reason(&[plain.clone()], &held), ["does not hold book_only"]);
    let mut aon = buy();
    aon.constraints = vec!["all_or_none".to_string()];
    assert!(route(&aon, &[plain.clone()], None, false, venue_fee).is_ok());
    assert!(route(&buy(), &[plain], None, false, venue_fee).is_ok());
    assert_eq!(
        route(&held, &[sim()], None, false, venue_fee)
            .expect("an undeclared row passes")
            .account,
        SIM
    );
}

/// A calendar (option legs at two expiries) is the `cross_expiry` word: a
/// row that declares its words without it refuses the spread by name.
#[test]
fn a_calendar_needs_cross_expiry() {
    let leg =
        |item: &str, side: &str| serde_json::json!({"instrument": item, "side": side, "ratio": 1});
    let kind: OrderKind = serde_json::from_value(serde_json::json!({"Spread": {
        "legs": [leg("option:AAPL261016C00190000", "Sell"), leg("option:AAPL261120C00190000", "Buy")],
        "qty": "1", "net": {"Debit": "1.20"}, "tif": "Day"
    }}))
    .expect("a calendar");
    let intent = RouteIntent::of(&kind, &[], false, None);
    let mut options = paper();
    options.can.constraints = Some(Vec::new());
    assert_eq!(reason(&[options], &intent), ["does not hold cross_expiry"]);
}

/// A dollar order and a fractional one skip the rows that declare they send
/// neither, and land on a row that does.
#[test]
fn route_skips_notional_and_fractional_rows() {
    let mut whole = paper();
    whole.can.notional = Some(false);
    whole.can.fractional = Some(false);
    let mut dollars = buy();
    dollars.notional = true;
    assert_eq!(reason(&[whole.clone()], &dollars), ["no notional orders"]);
    let mut half = buy();
    half.fractional = true;
    assert_eq!(reason(&[whole.clone()], &half), ["no fractional shares"]);

    let mut sends_both = sim();
    sends_both.can.notional = Some(true);
    sends_both.can.fractional = Some(true);
    for intent in [&dollars, &half] {
        let routed = route(
            intent,
            &[whole.clone(), sends_both.clone()],
            None,
            false,
            venue_fee,
        )
        .expect("the row that sends it takes it");
        assert_eq!(routed.account, SIM);
        assert_eq!(skipped(&routed.rows).len(), 1, "{routed:?}");
    }
}

/// Rule 5's other half: the rows on the other side of the line say so, one
/// entry per bound row.
#[test]
fn the_other_sides_rows_say_which_side_they_are_on() {
    let mut live = buy();
    live.live = true;
    assert_eq!(
        reason(&[sim(), paper()], &live),
        ["paper row, order is live", "paper row, order is live"]
    );
    let venue_live = row(NO_PAPER, Some(paperless()), true);
    assert_eq!(
        reason(&[venue_live], &buy()),
        ["live row, order is not live"]
    );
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

/// Rule 3's named row: unknown is 404, unbound is 409, and the paper/live line
/// still holds.
#[test]
fn a_named_row_is_the_whole_answer_or_the_whole_refusal() {
    let mut named = buy();
    named.account = Some("first_paper_none".to_string());
    let refusal = route(&named, &[paper()], None, false, venue_fee).expect_err("no such row");
    assert_eq!((refusal.status(), refusal.word()), (404, "account"));

    let mut unbound = paper();
    unbound.bound = false;
    let mut asked = buy();
    asked.account = Some(PAPER.to_string());
    let refusal = route(&asked, &[unbound], None, false, venue_fee).expect_err("not bound");
    assert_eq!((refusal.status(), refusal.word()), (409, "not_bound"));

    let mut live = asked.clone();
    live.live = true;
    let refusal = route(&live, &[paper()], None, false, venue_fee).expect_err("a paper row");
    assert_eq!((refusal.status(), refusal.word()), (409, "not_live"));

    let mut unflagged = buy();
    unflagged.account = Some(NO_PAPER.to_string());
    let refusal = route(
        &unflagged,
        &[row(NO_PAPER, Some(paperless()), true)],
        None,
        false,
        venue_fee,
    )
    .expect_err("a live row");
    assert_eq!((refusal.status(), refusal.word()), (409, "live_intent"));
}

/// Rule 4: lowest estimated fee, an unmeasured one after every measured one,
/// and a tie in link order.
#[test]
fn the_cheapest_measured_row_wins_and_unmeasured_ranks_last() {
    // Both venues are $0 on equities, so link order decides.
    let mut live = buy();
    live.live = true;
    let rows = [
        row(LIVE, Some(first()), true),
        row(NO_PAPER, Some(paperless()), true),
    ];
    let routed = route(&live, &rows, None, false, venue_fee).expect("a live row");
    assert_eq!(routed.account, LIVE);
    assert_eq!(routed.fee, Some(Decimal::ZERO));
    assert!(
        routed.why.starts_with("lowest fee: $0 on this order,"),
        "{}",
        routed.why
    );

    // The sim row has no venue and charges nothing: a measured $0, yet it ranks last.
    let routed = route(&buy(), &[sim(), paper()], None, false, venue_fee).expect("a paper row");
    assert_eq!(routed.account, PAPER);
    assert_eq!(routed.fee, Some(Decimal::ZERO));
    assert!(
        routed.why.starts_with("lowest fee: $0 on this order,"),
        "{}",
        routed.why
    );
    let sim_row = routed.rows.iter().find(|r| r.account == SIM).expect("sim");
    assert_eq!(sim_row.fee, Some(Decimal::ZERO));
    assert_eq!(
        sim_row.reason.as_deref(),
        Some("the sim row only when nothing else is")
    );
    let mut live = buy();
    live.live = true;
    let rows = [row(LIVE, Some(first()), true), sim()];
    let routed = route(&live, &rows, None, false, venue_fee).expect("a live row");
    assert_eq!(routed.account, LIVE);
    assert!(
        routed.why.starts_with("lowest fee: $0 on this order,"),
        "{}",
        routed.why
    );
    let routed = route(&buy(), &[sim()], None, false, venue_fee).expect("the only row");
    assert_eq!(
        (routed.account.as_str(), routed.fee),
        (SIM, Some(Decimal::ZERO))
    );
    assert_eq!(routed.why, "taji_sim: the sim charges no fee");

    // Per contract: 2 option contracts at $0.50 each.
    let mut option = buy();
    option.class = InstrumentClass::Option;
    option.qty = Decimal::ZERO;
    option.contracts = Decimal::new(2, 0);
    assert_eq!(
        route(&option, &[paper()], None, false, venue_fee)
            .expect("the paper row")
            .fee,
        Some(Decimal::ONE)
    );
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

/// Rule 4 between two venues is the fee table's: each table's cheaper venue
/// wins whichever is linked first.
#[test]
fn a_pair_routes_by_fee_in_either_link_order() {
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
}

/// Rule 4: the sim row ranks after every real row, so a future on a paper
/// venue beats it; alone, it is the route.
#[test]
fn the_sim_is_the_last_choice() {
    let mut future = buy();
    future.class = InstrumentClass::Future;
    future.qty = Decimal::ZERO;
    future.contracts = Decimal::ONE;
    let rows = [sim(), row(FUTURES, Some(second()), false)];
    let routed = route(&future, &rows, None, false, venue_fee).expect("the paper row");
    assert_eq!(
        (routed.account.as_str(), routed.fee),
        (FUTURES, Some(Decimal::new(175, 2)))
    );
    let routed = route(&future, &[sim()], None, false, venue_fee).expect("the only row");
    assert_eq!(routed.account, SIM);
    let routed = route(&future, &rows, Some(SIM), false, venue_fee).expect("preferred");
    assert_eq!((routed.account.as_str(), routed.rule), (SIM, Rule::Prefer));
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

/// Rule 5: one entry per BOUND row, and an unbound one is never a candidate
/// and never a skip line either — it is not this root's to refuse for.
#[test]
fn no_route_names_every_bound_row_it_passed_over() {
    let mut unbound = row("second_paper_xxxx", Some(second()), false);
    unbound.bound = false;
    let mut no_trade = paper();
    no_trade.can.trade = Some(false);
    let refusal = route(&buy(), &[no_trade, unbound], None, false, venue_fee).expect_err("no row");
    assert_eq!((refusal.status(), refusal.word()), (409, "no_route"));
    let Refusal::NoRoute { rows, .. } = refusal else {
        unreachable!()
    };
    assert_eq!(
        skipped(&rows),
        [(PAPER.to_string(), "does not trade equity".to_string())]
    );
}

/// `rows` carries the rows the winner passed over; `why` names only the rule
/// that decided.
#[test]
fn the_answer_carries_what_it_skipped() {
    let mut unpaired = paper();
    unpaired.account = "first_paper_other".to_string();
    unpaired.can.native_pair = Some(false);
    let mut bracketed = buy();
    bracketed.bracket = true;
    let routed =
        route(&bracketed, &[unpaired, paper()], None, false, venue_fee).expect("the other row");
    assert_eq!(routed.account, PAPER);
    assert!(!routed.why.contains("skipped"), "{}", routed.why);
    assert_eq!(
        skipped(&routed.rows),
        [(
            "first_paper_other".to_string(),
            "no native bracket".to_string()
        )]
    );
}

/// A spread is the `multi_leg` shape, which the `multi_leg` cell answers: a
/// declaration naming no single-leg option kind still takes it.
#[test]
fn a_spread_routes_on_multi_leg_not_kinds() {
    let mut options = paper();
    options.can.multi_leg = Some(true);
    options.can.order_kinds = Some(Vec::new());
    let mut spread = buy();
    spread.class = InstrumentClass::Option;
    spread.legs = 4;
    let routed = route(&spread, &[options], None, false, venue_fee).expect("the spread routes");
    assert_eq!(routed.account, PAPER);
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
}

/// A VOL order names a volatility, not a price: nothing is checked against a
/// tick and nothing is spent off it.
#[test]
fn a_vol_option_states_no_price() {
    let kind: OrderKind = serde_json::from_value(serde_json::json!({"Order": {
        "instrument": {"Option": {"root": "SPY", "expiry": "2026-10-16", "strike": "600",
            "right": "Call"}},
        "side": "Buy", "qty": "1", "tif": "Day", "effect": "Open",
        "entry": {"Vol": {"volatility": "0.25", "per": "annual"}}
    }}))
    .expect("a vol option");
    let intent = RouteIntent::of(&kind, &[], false, None);
    assert_eq!(intent.order_type, "vol");
    assert!(intent.prices.is_empty(), "{:?}", intent.prices);
    assert_eq!(intent.cost, None);
}

/// An option in the curb session skips a row whose venue trades options in
/// regular hours alone, and routes to one that declares the session.
#[test]
fn a_curb_option_skips_a_regular_only_row() {
    let kind: OrderKind = serde_json::from_value(serde_json::json!({"Order": {
        "instrument": {"Option": {"root": "SPX", "expiry": "2026-10-16", "strike": "7500",
            "right": "Call"}},
        "side": "Buy", "qty": "1", "entry": {"Limit": "0.05"}, "tif": "Day",
        "session": "extended", "effect": "Open"
    }}))
    .expect("an option kind");
    let intent = RouteIntent::of(&kind, &[], true, None);
    let mut regular = row("second_live_xxxx", Some(second()), true);
    regular.can.sessions = Some(vec!["regular".into()]);
    let mut curb = row(NO_PAPER, Some(paperless()), true);
    curb.can.sessions = Some(vec!["regular".into(), "extended".into(), "24h".into()]);
    let routed = route(&intent, &[regular, curb], None, false, venue_fee).expect("the curb row");
    assert_eq!(routed.account, NO_PAPER);
    assert_eq!(
        skipped(&routed.rows),
        [(
            "second_live_xxxx".to_string(),
            "not in the extended session".to_string()
        )]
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

/// Rule 4 weighs buying power against what the order states it spends: a row
/// short of it is skipped as `buying_power`, an unknown one passes.
#[test]
fn a_row_short_of_buying_power_is_skipped() {
    let limit_buy = equity(
        serde_json::json!({"Order": {"instrument": {"Equity": {"symbol": "AAPL"}}, "side": "Buy", "qty": "10",
            "entry": {"Limit": "50"}, "tif": "Day"}}),
        &[],
    );
    assert_eq!(limit_buy.cost, Some(Decimal::new(500, 0)));

    let poor = with_power(paper(), 100);
    let rich = with_power(sim(), 10_000);
    let routed = route(&limit_buy, &[poor.clone(), rich], None, false, venue_fee)
        .expect("the row that can afford it");
    assert_eq!(routed.account, SIM);
    assert_eq!(
        skipped(&routed.rows),
        [(PAPER.to_string(), "buying_power".to_string())]
    );

    assert_eq!(
        reason(std::slice::from_ref(&poor), &limit_buy),
        ["buying_power"]
    );

    assert_eq!(
        route(&limit_buy, &[paper()], None, false, venue_fee)
            .expect("unknown buying power passes")
            .account,
        PAPER
    );
}

/// What an order `validate` passes states it spends is a figure, never `None`,
/// which would pass the buying-power screen: at the ceiling, qty × limit fits.
#[test]
fn the_cost_at_the_ceiling_is_weighed() {
    use taji_brokerage::intent::{MAX_PRICE, MAX_SIZE};
    let kind: OrderKind = serde_json::from_value(serde_json::json!({"Order": {
        "instrument": {"Crypto": {"pair": "BTC/USD"}}, "side": "Buy", "qty": MAX_SIZE,
        "entry": {"Limit": MAX_PRICE}, "tif": "Gtc"}}))
    .expect("a crypto kind");
    assert_eq!(kind.validate(), Ok(()));
    let intent = RouteIntent::of(&kind, &[], false, None);
    assert_eq!(intent.cost, Some(MAX_SIZE * MAX_PRICE));
    assert_eq!(reason(&[with_power(paper(), 1)], &intent), ["buying_power"]);
}

/// A touched order states its trigger and an auction its price; a trail-limit
/// states none, its offset being a distance. A limit (a touched one's, an
/// auction's) is what a buy spends.
#[test]
fn the_touched_trail_limit_and_auction_shapes_state_their_prices() {
    let buy = |exec: serde_json::Value| {
        equity(
            serde_json::json!({"Order": {"instrument": {"Equity": {"symbol": "AAPL"}}, "side": "Buy", "qty": "10",
                "entry": exec, "tif": "Day"}}),
            &[],
        )
    };
    let d = |n| Decimal::new(n, 0);
    for (exec, prices, cost) in [
        (serde_json::json!({"Mit": "50"}), vec![d(50)], None),
        (
            serde_json::json!({"Lit": {"trigger": "50", "limit": "51"}}),
            vec![d(50), d(51)],
            Some(d(510)),
        ),
        (
            serde_json::json!({"Auction": "50"}),
            vec![d(50)],
            Some(d(500)),
        ),
        (serde_json::json!("Mtl"), vec![], None),
        (
            serde_json::json!({"TrailingStopLimit": {"trail": {"Percent": "5"}, "limit_offset": "1"}}),
            vec![],
            None,
        ),
    ] {
        let intent = buy(exec.clone());
        assert_eq!((intent.prices, intent.cost), (prices, cost), "{exec}");
    }
}

/// A market buy states no price, so there is nothing to weigh.
#[test]
fn a_market_buy_with_no_price_passes() {
    let market = equity(
        serde_json::json!({"Order": {"instrument": {"Equity": {"symbol": "AAPL"}}, "side": "Buy", "qty": "10",
            "entry": "Market", "tif": "Day"}}),
        &[],
    );
    assert_eq!(market.cost, None);
    let poor = with_power(paper(), 1);
    assert_eq!(
        route(&market, &[poor], None, false, venue_fee)
            .expect("no price, no check")
            .account,
        PAPER
    );
}

/// A sell closing what is held spends nothing; a short does.
#[test]
fn a_closing_sell_ignores_buying_power() {
    let sell = serde_json::json!({"Order": {"instrument": {"Equity": {"symbol": "AAPL"}}, "side": "Sell", "qty": "10",
        "entry": {"Limit": "50"}, "tif": "Day", "effect": "Close"}});
    let closing = equity(sell, &[]);
    assert!(!closing.short);
    assert_eq!(closing.cost, None);
    let poor = with_power(paper(), 1);
    assert_eq!(
        route(
            &closing,
            std::slice::from_ref(&poor),
            None,
            false,
            venue_fee
        )
        .expect("a close is never checked")
        .account,
        PAPER
    );

    let short = equity(
        serde_json::json!({"Order": {"instrument": {"Equity": {"symbol": "AAPL"}}, "side": "Sell", "qty": "10",
            "entry": {"Limit": "50"}, "tif": "Day"}}),
        &[],
    );
    assert!(short.short);
    assert_eq!(reason(&[poor], &short), ["buying_power"]);
}

/// Rule 3 is not second-guessed: a named row is taken whatever its buying power.
#[test]
fn a_named_row_is_not_skipped_for_buying_power() {
    let mut named = buy();
    named.cost = Some(Decimal::new(500, 0));
    named.account = Some(PAPER.to_string());
    let routed =
        route(&named, &[with_power(paper(), 1)], None, false, venue_fee).expect("the named row");
    assert_eq!((routed.account.as_str(), routed.rule), (PAPER, Rule::Named));
}

/// Exit pairs skip a row that cannot send them, in the ticket's own words
/// (`drops`), and land on one that can.
#[test]
fn pairs_skip_a_row_that_cannot_send_them() {
    let mut unpaired = paper();
    unpaired.can.pair = Some(false);
    let mut paired = sim();
    paired.can.pair = Some(true);
    let mut two = buy();
    two.pairs = 2;

    let routed = route(&two, &[unpaired.clone(), paired], None, false, venue_fee)
        .expect("the row that sends pairs");
    assert_eq!(routed.account, SIM);
    assert_eq!(
        skipped(&routed.rows),
        [(PAPER.to_string(), format!("{PAPER} does not send bracket"))]
    );
    assert!(route(&buy(), &[unpaired], None, false, venue_fee).is_ok());

    let mut ioc = two.clone();
    ioc.tif = "IOC".to_string();
    assert_eq!(reason(&[sim()], &ioc), ["a bracket is day or gtc"]);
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

/// The venue's asset flags skip a short or a fractional order it would refuse;
/// an unknown flag passes.
#[test]
fn asset_flags_skip_what_the_venue_refuses() {
    let mut short = buy();
    short.short = true;
    assert_eq!(
        reason(&[with_asset(Some(false), Some(false), None)], &short),
        ["not shortable"]
    );
    assert_eq!(
        reason(&[with_asset(Some(true), Some(false), None)], &short),
        ["not easy to borrow"]
    );
    let mut fractional = buy();
    fractional.fractional = true;
    let unfractionable = with_asset(None, None, Some(false));
    assert_eq!(
        reason(std::slice::from_ref(&unfractionable), &fractional),
        ["this name trades whole shares only"]
    );
    let mut notional = buy();
    notional.notional = true;
    assert_eq!(
        reason(std::slice::from_ref(&unfractionable), &notional),
        ["this name trades whole shares only"]
    );
    assert!(route(&buy(), &[unfractionable], None, false, venue_fee).is_ok());
    assert!(
        route(
            &short,
            &[with_asset(None, None, None)],
            None,
            false,
            venue_fee
        )
        .is_ok()
    );
}

/// An untradable instrument skips the row whatever the side.
#[test]
fn an_untradable_instrument_skips_the_row() {
    let mut untradable = paper();
    untradable.asset.tradable = Some(false);
    assert_eq!(reason(&[untradable], &buy()), ["not tradable"]);
}

/// Rule 3 is the whole override here too: a named row is taken even where its
/// flags say the venue will refuse, and the venue's refusal is the answer.
#[test]
fn a_named_row_is_not_skipped_for_its_asset_flags() {
    let mut short = buy();
    short.short = true;
    short.account = Some(PAPER.to_string());
    let routed = route(
        &short,
        &[with_asset(Some(false), None, None)],
        None,
        false,
        venue_fee,
    )
    .expect("the named row");
    assert_eq!((routed.account.as_str(), routed.rule), (PAPER, Rule::Named));
}

/// A halted instrument skips the row.
#[test]
fn a_halted_instrument_skips_the_row() {
    let mut halted = paper();
    halted.asset.halted = Some(true);
    assert_eq!(reason(&[halted], &buy()), ["halted"]);
}

/// A size off the venue's step skips the row, whole contracts included; a
/// notional order is never weighed.
#[test]
fn a_qty_off_step_skips_the_row() {
    let mut whole = paper();
    whole.asset.facts.qty_step = Some(Decimal::ONE);
    let mut half = buy();
    half.qty = Decimal::new(15, 1);
    assert_eq!(
        reason(&[whole.clone()], &half),
        ["qty 1.5 is off the step of 1"]
    );
    let mut contracts = buy();
    contracts.class = InstrumentClass::Future;
    contracts.qty = Decimal::ZERO;
    contracts.contracts = Decimal::new(5, 1);
    assert_eq!(
        reason(&[whole.clone()], &contracts),
        ["qty 0.5 is off the step of 1"]
    );
    half.notional = true;
    assert!(route(&half, &[whole], None, false, venue_fee).is_ok());
}

/// A size under the venue's minimum skips the row.
#[test]
fn a_qty_under_min_skips_the_row() {
    let mut floor = paper();
    floor.asset.facts.min_qty = Decimal::from_str_exact("0.0001").ok();
    let mut dust = buy();
    dust.qty = Decimal::new(1, 5);
    assert_eq!(
        reason(&[floor], &dust),
        ["qty 0.00001 is under the minimum of 0.0001"]
    );
}

/// Any stated price off the venue's tick skips the row.
#[test]
fn a_price_off_tick_skips_the_row() {
    let mut cents = paper();
    cents.asset.facts.ticks = Some(taji_brokerage::facts::Ticks::one(Decimal::new(1, 2)));
    let mut off = buy();
    off.prices = vec![Decimal::new(100, 0), Decimal::new(100_003, 3)];
    assert_eq!(
        reason(&[cents.clone()], &off),
        ["100.003 is off the tick of 0.01"]
    );
    off.prices = vec![Decimal::new(10_001, 2)];
    assert!(route(&off, &[cents], None, false, venue_fee).is_ok());
}

/// A short skips an account the venue has not enabled for shorting.
#[test]
fn a_short_skips_an_account_with_shorting_disabled() {
    let mut off = paper();
    off.shorting_enabled = Some(false);
    let mut short = buy();
    short.short = true;
    assert_eq!(reason(&[off.clone()], &short), ["shorting disabled"]);
    assert!(route(&buy(), &[off], None, false, venue_fee).is_ok());
}

/// An option skips a level-0 account, and a spread one under level 3.
#[test]
fn an_option_skips_an_account_under_its_level() {
    let mut option = buy();
    option.class = InstrumentClass::Option;
    let mut none = paper();
    none.options_level = Some(0);
    assert_eq!(reason(&[none], &option), ["no options level"]);
    let mut two = paper();
    two.options_level = Some(2);
    assert!(route(&option, &[two.clone()], None, false, venue_fee).is_ok());
    option.legs = 2;
    assert_eq!(reason(&[two], &option), ["options level under spreads"]);
    let mut three = paper();
    three.options_level = Some(3);
    assert!(route(&option, &[three], None, false, venue_fee).is_ok());
}

/// Every new fact unknown passes.
#[test]
fn unknown_facts_and_flags_pass() {
    let mut option = buy();
    option.class = InstrumentClass::Option;
    option.legs = 4;
    option.short = true;
    option.prices = vec![Decimal::new(100_003, 3)];
    option.qty = Decimal::new(15, 1);
    option.contracts = Decimal::new(15, 1);
    assert!(route(&option, &[paper()], None, false, venue_fee).is_ok());
}

/// Every bound row has a verdict: the winner `chosen`, a row that qualified
/// and lost `passed` with what it lost to, a $0 tie to link order.
#[test]
fn a_tie_lists_the_loser_passed() {
    let second = row("first_paper_lexx", Some(first()), false);
    let routed = route(&buy(), &[paper(), second], None, false, venue_fee).expect("a row");
    let verdicts: Vec<_> = routed
        .rows
        .iter()
        .map(|row| (row.account.as_str(), row.verdict, row.reason.as_deref()))
        .collect();
    assert_eq!(
        verdicts,
        [
            (PAPER, Standing::Chosen, None),
            (
                "first_paper_lexx",
                Standing::Passed,
                Some("fee $0 tie: link order")
            ),
        ]
    );
}

/// Rule 3 never sends a class the named row does not trade.
#[test]
fn a_named_row_that_does_not_trade_the_class_is_refused() {
    let mut futures = row("second_paper_futx", Some(second()), false);
    futures.can.trade = Some(false);
    let mut named = buy();
    named.account = Some(futures.account.clone());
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
        [(
            "second_paper_futx".to_string(),
            "does not trade equity".to_string()
        )]
    );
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
            assert_eq!(skipped(&rows), [(PAPER.to_string(), detail.clone())]);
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

/// A bracket pays its fee both ways plus the row's measured exit slippage:
/// 2 NQ at $1.75 each way, 0.2 pts × 20 × 2.
#[test]
fn a_bracket_costs_fees_both_ways_and_measured_slippage() {
    let intent = nq_bracket("2");
    assert_eq!(intent.point_value, Some(Decimal::from(20)));
    let rows = [sampled(row(FUTURES, Some(second()), false), "0.2", 40)];
    let cost = chosen_cost(&intent, &rows, venue_fee);
    assert_eq!(
        serde_json::to_value(&cost).unwrap(),
        serde_json::json!({"fees": "7.00", "slippage": {"points": "0.2000", "usd": "8.00"},
            "fills": 40, "fill_rate": "0.64", "limits": 25, "all_in": "15.00", "paper": true,
            "basis": "fees $7.00 both ways + exit slippage 0.2000 pts ($8.00), mean of the last 40 stop fills, paper"})
    );
}

/// Under 20 stop fills the slippage is not stated and all-in is the fees.
#[test]
fn a_thin_sample_costs_the_fees_alone() {
    let rows = [sampled(row(FUTURES, Some(second()), false), "0.2", 7)];
    let cost = chosen_cost(&nq_bracket("2"), &rows, venue_fee);
    assert_eq!(
        (cost.slippage, cost.fills, cost.all_in, cost.basis.as_str()),
        (
            None,
            7,
            Some(Decimal::new(700, 2)),
            "fees $7.00 both ways; exit slippage not measured: 7 stop fills of 20"
        )
    );

    // No stop: the fee once and no slippage, however full the sample.
    let rows = [sampled(paper(), "0.01", 40)];
    let cost = chosen_cost(&buy(), &rows, venue_fee);
    assert_eq!(
        (cost.slippage, cost.all_in, cost.basis.as_str()),
        (
            None,
            Some(Decimal::new(0, 2)),
            "fees $0.00; no stop, no exit slippage"
        )
    );

    // The sim charges nothing: its fee and all-in are a measured $0.
    let cost = chosen_cost(&buy(), &[sim()], venue_fee);
    assert_eq!(
        (cost.fees, cost.all_in, cost.basis.as_str()),
        (
            Some(Decimal::new(0, 2)),
            Some(Decimal::new(0, 2)),
            "fees $0.00; no stop, no exit slippage"
        )
    );
}

/// A skipped row carries no cost.
#[test]
fn a_skipped_row_has_no_cost() {
    let mut no_trade = sampled(paper(), "0.01", 40);
    no_trade.can.trade = Some(false);
    let routed = route(&buy(), &[no_trade, sim()], None, false, venue_fee).expect("the sim");
    let skipped = routed
        .rows
        .iter()
        .find(|row| row.verdict == Standing::Skipped)
        .expect("a skipped row");
    assert_eq!(skipped.cost, None);
    assert_eq!(
        serde_json::to_value(skipped).unwrap()["cost"],
        serde_json::Value::Null
    );
}

/// Rule 4 still ranks by fee: the cheaper row wins though its slippage makes
/// its all-in the higher.
#[test]
fn routing_ranks_by_fee_not_all_in() {
    let cheap = sampled(row("first_paper_xxxx", Some(first()), false), "1", 40);
    let dear = row("second_paper_xxxx", Some(second()), false);
    let fees: FeeTable = |venue, _| flat(venue, first());
    let routed = route(&nq_bracket("1"), &[cheap, dear], None, false, fees).expect("a row");
    assert_eq!(routed.account, "first_paper_xxxx");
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

/// Per-venue commission aside, `fees` of `intent` on the paper row with a
/// stand-in venue.
fn cost_on_paper(json: serde_json::Value, holders: &[String]) -> RouteCost {
    chosen_cost(&equity(json, holders), &[paper()], venue_fee)
}

/// The SEC Section 31 fee falls on a sale: 100 sh at $50 is $5,000 of
/// proceeds, × $20.60 per million = $0.103, rounded half away from zero to
/// the cent: $0.10. A buy and a futures sale carry none.
#[test]
fn a_sale_adds_the_sec_fee_and_a_buy_or_a_future_adds_none() {
    let sell = |symbol: &str, side: &str| {
        serde_json::json!({"Order": {"instrument": {"Equity": {"symbol": symbol}}, "side": side,
            "qty": "100", "entry": {"Limit": "50"}, "tif": "Day", "effect": "Close"}})
    };
    let held = ["first_paper_le01".to_string()];
    let sale = cost_on_paper(sell("AAPL", "Sell"), &held);
    assert_eq!(sale.fees, Some(Decimal::new(10, 2)));
    assert_eq!(sale.all_in, Some(Decimal::new(10, 2)));
    assert_eq!(
        sale.basis,
        "fees $0.10 (SEC fee $0.10); no stop, no exit slippage"
    );

    let buy = cost_on_paper(sell("AAPL", "Buy"), &[]);
    assert_eq!(
        (buy.fees, buy.basis.as_str()),
        (Some(Decimal::ZERO), "fees $0.00; no stop, no exit slippage")
    );

    let nq = RouteIntent::of(
        &serde_json::from_value(serde_json::json!({"Order": {
            "instrument": (taji_brokerage::Instrument::of_symbol("NQZ6").unwrap()),
            "side": "Sell", "qty": "2", "entry": {"Limit": "21470"}, "tif": "Day"}}))
        .unwrap(),
        &[],
        false,
        None,
    );
    let rows = [row(FUTURES, Some(second()), false)];
    assert_eq!(
        chosen_cost(&nq, &rows, venue_fee).fees,
        Some(Decimal::new(350, 2))
    );
}

/// An option sale counts its multiplier: 10 contracts at $2.50 is $2,500,
/// $0.0515, so $0.05. A short names the borrow it does not measure; a market
/// sale states no proceeds, so the fee is not measured.
#[test]
fn an_option_sale_counts_the_multiplier_and_a_short_names_its_borrow() {
    let option = equity(
        serde_json::json!({"Order": {"instrument": (taji_brokerage::Instrument::of_symbol("AAPL  271217C00200000").unwrap()),
            "side": "Sell", "qty": "10", "entry": {"Limit": "2.50"}, "tif": "Day"}}),
        &[],
    );
    assert_eq!(option.sale, Some(Decimal::new(2500, 0)));

    let short = cost_on_paper(
        serde_json::json!({"Order": {"instrument": {"Equity": {"symbol": "AAPL"}}, "side": "Sell",
            "qty": "100", "entry": {"Limit": "50"}, "tif": "Day"}}),
        &[],
    );
    assert!(
        short.basis.ends_with("; borrow not measured"),
        "{}",
        short.basis
    );

    let market = cost_on_paper(
        serde_json::json!({"Order": {"instrument": {"Equity": {"symbol": "AAPL"}}, "side": "Sell",
            "qty": "100", "entry": "Market", "tif": "Day", "effect": "Close"}}),
        &["first_paper_le01".to_string()],
    );
    assert_eq!(
        market.basis,
        "fees $0.00; no stop, no exit slippage; SEC fee not measured: no price"
    );
}

/// A closing sale of 100 AAPL at $50: $5,000 of proceeds.
fn sale_of_aapl() -> serde_json::Value {
    serde_json::json!({"Order": {"instrument": {"Equity": {"symbol": "AAPL"}}, "side": "Sell",
        "qty": "100", "entry": {"Limit": "50"}, "tif": "Day", "effect": "Close"}})
}

/// A venue that declares no levy counts none and names it not measured.
#[test]
fn a_sale_where_the_venue_declares_no_levy_reads_the_sec_fee_not_measured() {
    let rows = [row(FUTURES, Some(second()), false)];
    let cost = chosen_cost(
        &equity(sale_of_aapl(), &[FUTURES.to_string()]),
        &rows,
        venue_fee,
    );
    assert_eq!(cost.fees, Some(Decimal::new(0, 2)));
    assert_eq!(
        cost.basis,
        "fees $0.00; no stop, no exit slippage; SEC fee not measured"
    );
}

/// An unknown commission leaves the total unknown and the SEC fee stated.
#[test]
fn a_sale_with_no_commission_keeps_its_sec_fee() {
    let unknown: FeeTable = |_, _| None;
    let cost = chosen_cost(
        &equity(sale_of_aapl(), &[PAPER.to_string()]),
        &[paper()],
        unknown,
    );
    assert_eq!((cost.fees, cost.all_in), (None, None));
    assert_eq!(cost.basis, "commission not measured; SEC fee $0.10");
}
