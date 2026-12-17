use super::*;

const AT: i64 = 1_796_398_200;

fn bar(t: i64, close: &str) -> Bar {
    Bar {
        t,
        close: Decimal::from_str(close).unwrap(),
    }
}

fn price(text: &str) -> Decimal {
    Decimal::from_str(text).unwrap()
}

#[test]
fn a_refused_feed_is_tried_again_after_a_wait_doubling_to_thirty_seconds() {
    let waits: Vec<u64> = (0..8).map(|n| backoff(n).as_secs()).collect();
    assert_eq!(waits, [1, 2, 4, 8, 16, 30, 30, 30]);
    assert_eq!(backoff(u32::MAX), BACKOFF_CAP);
}

#[test]
fn it_waits_for_the_first_bar_closing_at_its_time() {
    let mut plan = Plan::new(AT);
    assert_eq!(plan.bar(bar(AT - 2 * WIDTH, "142.10")), Step::Wait);
    assert_eq!(
        plan.bar(bar(AT - WIDTH, "142.20")),
        Step::Buy(price("142.20"))
    );
}

#[test]
fn a_working_buy_is_repriced_after_two_bars_and_cancelled_after_five() {
    let mut plan = Plan::new(AT);
    plan.working("i1");
    let steps: Vec<Step> = (1..=6)
        .map(|n| plan.bar(bar(AT + n * WIDTH, &format!("142.{n}0"))))
        .collect();
    assert_eq!(
        steps,
        [
            Step::Wait,
            Step::Reprice(price("142.20")),
            Step::Wait,
            Step::Wait,
            Step::Cancel,
            Step::Cancel,
        ]
    );
    plan.done();
    assert_eq!(plan.bar(bar(AT + 7 * WIDTH, "142.70")), Step::Wait);
}

#[test]
fn its_own_fill_or_end_finishes_it_and_another_does_not() {
    let mut plan = Plan::new(AT);
    plan.working("i1");
    plan.fact(&Fact::Filled("other".into()));
    assert_eq!(plan.intent(), Some("i1"));
    plan.fact(&Fact::Ended("i1".into()));
    assert!(plan.is_done());
    assert_eq!(plan.bar(bar(AT, "142.00")), Step::Wait);
}

#[test]
fn a_fact_is_read_off_the_kernels_event() {
    let filled = json!({"Filled": {"id": 1, "kind": {"kind": "LegFilled", "intent_id": "i1"}}});
    let ended = json!({"Ended": {"id": 2, "kind": {"kind": "OrderTerminated", "intent_id": "i1"}}});
    let halt = json!({"Halt": {"latched": null, "held": {}, "breaks": []}});
    assert_eq!(Fact::of(&filled), Fact::Filled("i1".into()));
    assert_eq!(Fact::of(&ended), Fact::Ended("i1".into()));
    assert_eq!(Fact::of(&halt), Fact::Other);
}

#[test]
fn a_bar_is_read_off_a_bars_line() {
    let line = json!({"t": AT, "o": "142.0", "h": "142.5", "l": "141.9", "c": "142.3", "v": "100"});
    assert_eq!(Bar::of(&line), Some(bar(AT, "142.3")));
    assert_eq!(Bar::of(&json!({"t": AT})), None);
}

#[test]
fn a_sight_holding_the_symbol_is_told_from_one_that_does_not() {
    let spy = |qty: &str| json!({"instrument": {"Equity": {"symbol": "SPY"}}, "qty": qty});
    assert!(holds(&[spy("1")], "SPY"));
    assert!(!holds(&[spy("0")], "SPY"));
    assert!(!holds(&[spy("1")], "QQQ"));
    assert!(!holds(&[], "SPY"));
}

#[test]
fn both_rows_are_armable_shapes_on_a_sim_account() {
    let [scheduled, on_call] = proposals("d1", SIM, AT);
    for p in [&scheduled, &on_call] {
        let name = p.name.as_bytes();
        assert!(
            name[0].is_ascii_lowercase() && name.len() <= 32,
            "{}",
            p.name
        );
        assert!(
            name.iter()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || *b == b'_')
        );
        assert_eq!((p.desk.as_str(), p.account.as_str()), ("d1", SIM));
        assert_eq!(p.orders.kinds, ["limit"]);
        assert!(p.says.len() <= 4096);
    }
    assert_eq!(scheduled.runner, Runner::Child);
    assert_eq!(scheduled.program.as_deref(), Some(PROGRAM));
    assert_eq!(scheduled.params["at"], AT);
    assert_eq!(scheduled.reads, ["bars"]);
    assert_eq!(on_call.reads, ["bars"]);
    assert!(scheduled.orders.reprice);
    assert_eq!(on_call.runner, Runner::Process);
    assert_eq!(on_call.program, None);
    assert!(!on_call.orders.reprice);
}

#[test]
fn a_limit_buy_is_the_kernels_order_shape() {
    let order = limit_buy("SPY", price("142.62"));
    assert_eq!(order["Order"]["entry"], json!({"Limit": "142.62"}));
    assert_eq!(order["Order"]["instrument"]["Equity"]["symbol"], "SPY");
    assert_eq!(order["Order"]["qty"], "1");
}

#[test]
fn a_bar_read_again_after_a_reopen_is_not_counted_twice() {
    let mut plan = Plan::new(AT);
    assert_eq!(plan.from(), AT - WIDTH);
    assert_eq!(plan.bar(bar(AT - WIDTH, "1")), Step::Buy(price("1")));
    plan.working("i");
    assert_eq!(plan.from(), AT);
    assert_eq!(plan.bar(bar(AT - WIDTH, "1")), Step::Wait);
    assert_eq!(plan.bar(bar(AT, "2")), Step::Wait);
    assert_eq!(plan.bar(bar(AT, "2")), Step::Wait);
    assert_eq!(plan.bar(bar(AT + WIDTH, "2")), Step::Reprice(price("2")));
}
