use jiff::civil::Date;
use serde_json::{Value, json};
use std::cell::RefCell;
use taji_gex::model::{self, Contract, Right};
use taji_gex::{
    Day, Priced, curve, expiries, history, levels, live_close, opts, price_batch, price_snapshots,
    prior_close, read_day, strikes,
};
use taji_sdk::Refusal;

use taji_sdk::Decimal;
use taji_sdk::hub::{Bars, Batch, Chain, Chains};

const FIXTURE: &str = include_str!("fixture.json");
const US: i64 = 1_000_000;

fn fixture() -> Value {
    serde_json::from_str(FIXTURE).expect("fixture.json")
}

/// The fixture's contracts as chain rows of the snapshot at `snapshot_s`, `spot` stated on each.
fn chain_rows(fixture: &Value, snapshot_s: i64, spot: Option<&str>) -> Vec<Chain> {
    fixture["contracts"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| {
            let num = |k: &str| c[k].as_f64().unwrap().to_string();
            serde_json::from_value(json!({
                "underlying": "$SPX",
                "snapshot_dt": snapshot_s * US,
                "contract": "SPX",
                "root": "SPX",
                "expiry": c["expiry"],
                "strike": num("strike"),
                "right": c["right"],
                "listed": true,
                "settlement": "PM",
                "multiplier": num("multiplier"),
                "spot": spot,
                "open_interest": num("oi"),
                "iv": num("iv"),
                "computed": [],
            }))
            .unwrap()
        })
        .collect()
}

fn contracts(fixture: &Value) -> Vec<Contract> {
    fixture["contracts"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| Contract {
            strike: c["strike"].as_f64().unwrap(),
            right: if c["right"] == "call" {
                Right::Call
            } else {
                Right::Put
            },
            expiry: c["expiry"].as_str().unwrap().parse().unwrap(),
            expires_utc: c["expires_utc"].as_i64().unwrap(),
            iv: Some(c["iv"].as_f64().unwrap()),
            oi: c["oi"].as_f64().unwrap(),
            multiplier: c["multiplier"].as_f64().unwrap(),
        })
        .collect()
}

fn batch(rows: Vec<Chain>, knowable_utc: i64, spot: Option<Decimal>) -> Batch<Chains> {
    Batch {
        rows,
        knowable_utc,
        knowable_ms: knowable_utc * 1000,
        symbol: None,
        shut: None,
        gap: None,
        spot,
        scope: None,
        cursor: None,
        provider: None,
        sampled: false,
        delay_s: None,
    }
}

fn price(v: f64) -> Decimal {
    Decimal::try_from(v).unwrap()
}

#[test]
fn a_batch_makes_each_products_row_from_the_models_figures() {
    let fixture = fixture();
    let now_utc = fixture["now_utc"].as_i64().unwrap();
    let spot = fixture["spot"].as_f64().unwrap();
    let o = opts("gamma", "all", "usd", 4.0, 15.0, false);
    let want = model::snapshot(&contracts(&fixture), spot, now_utc, &o).unwrap();

    let b = batch(
        chain_rows(&fixture, now_utc, None),
        now_utc,
        Some(price(spot)),
    );
    let priced = price_batch(&b, &o).expect("a priced batch");

    let l = levels(&priced);
    assert_eq!(l.ts_utc, now_utc);
    assert_eq!(l.spot, price(spot));
    assert_eq!(
        [
            l.net,
            l.calls,
            l.puts,
            l.same_day,
            l.above_spot,
            l.below_spot
        ],
        [
            want.levels.net,
            want.levels.calls,
            want.levels.puts,
            want.levels.same_day,
            want.levels.above_spot,
            want.levels.below_spot,
        ]
    );
    let dec = |p: Option<f64>| p.map(price);
    assert_eq!(l.flip, dec(want.levels.flip));
    assert_eq!(l.call_wall, dec(want.levels.call_wall));
    assert_eq!(l.put_wall, dec(want.levels.put_wall));
    assert_eq!(l.magnet, dec(want.levels.magnet));
    assert_eq!(l.max_pain, dec(want.levels.max_pain));
    assert_eq!(l.oi_date, None);

    let s = strikes(&priced);
    assert_eq!(s.ts_utc, now_utc);
    assert!(!want.strikes.is_empty());
    assert_eq!(
        s.price,
        want.strikes
            .iter()
            .map(|r| price(r.price))
            .collect::<Vec<_>>()
    );
    let col = |f: fn(&model::StrikeRow) -> f64| want.strikes.iter().map(f).collect::<Vec<_>>();
    assert_eq!(s.value, col(|r| r.value));
    assert_eq!(s.calls, col(|r| r.calls));
    assert_eq!(s.puts, col(|r| r.puts));
    assert_eq!(s.d0, col(|r| r.d0));
    assert_eq!(s.d1_7, col(|r| r.d1_7));
    assert_eq!(s.d8_30, col(|r| r.d8_30));
    assert_eq!(s.d31_60, col(|r| r.d31_60));
    assert_eq!(s.d61_120, col(|r| r.d61_120));
    assert_eq!(s.d121, col(|r| r.d121));

    let c = curve(&priced);
    assert_eq!(c.ts_utc, now_utc);
    assert_eq!(
        c.price,
        want.curve
            .iter()
            .map(|(p, _)| price(*p))
            .collect::<Vec<_>>()
    );
    assert_eq!(
        c.value,
        want.curve.iter().map(|(_, v)| *v).collect::<Vec<_>>()
    );

    let e = expiries(&priced);
    assert_eq!(e.ts_utc, now_utc);
    assert_eq!(
        e.expiry,
        want.expiries
            .iter()
            .map(|r| r.expiry_utc)
            .collect::<Vec<_>>()
    );
    assert_eq!(
        e.net,
        want.expiries.iter().map(|r| r.net).collect::<Vec<_>>()
    );
    assert_eq!(
        e.calls,
        want.expiries.iter().map(|r| r.calls).collect::<Vec<_>>()
    );
    assert_eq!(
        e.puts,
        want.expiries.iter().map(|r| r.puts).collect::<Vec<_>>()
    );
}

#[test]
fn no_spot_is_no_row() {
    let fixture = fixture();
    let now_utc = fixture["now_utc"].as_i64().unwrap();
    let o = opts("gamma", "all", "usd", 4.0, 15.0, false);
    let b = batch(chain_rows(&fixture, now_utc, None), now_utc, None);
    assert!(price_batch(&b, &o).is_none());
}

/// Each product's row off a delayed live batch says how late it runs; a held day's, read off the
/// same delayed feed, is a recorded figure and says nothing.
#[test]
fn a_delayed_live_batchs_rows_are_marked_a_held_days_are_not() {
    let fixture = fixture();
    let now_utc = fixture["now_utc"].as_i64().unwrap();
    let o = opts("gamma", "all", "usd", 4.0, 15.0, false);
    let mut b = batch(chain_rows(&fixture, now_utc, Some("6000")), now_utc, None);
    b.delay_s = Some(900);
    let marks = |p: &Priced| {
        [
            (levels(p).delayed, levels(p).delay_s),
            (strikes(p).delayed, strikes(p).delay_s),
            (curve(p).delayed, curve(p).delay_s),
            (expiries(p).delayed, expiries(p).delay_s),
        ]
    };
    let live = price_batch(&b, &o).expect("a priced batch");
    assert_eq!(marks(&live), [(Some(true), Some(900)); 4]);
    let held = price_snapshots(
        &mut Day::default(),
        b.clone(),
        |_| unreachable!("every row states its spot"),
        &o,
    )
    .unwrap();
    assert_eq!(marks(&held[0]), [(None, None); 4]);
    b.delay_s = None;
    let live = price_batch(&b, &o).expect("a priced batch");
    assert_eq!(marks(&live), [(None, None); 4]);
}

#[test]
fn a_read_of_two_held_snapshots_is_two_rows_stamped_by_their_own_time() {
    let fixture = fixture();
    let now_utc = fixture["now_utc"].as_i64().unwrap();
    let o = opts("gamma", "all", "usd", 4.0, 15.0, false);
    let mut rows = chain_rows(&fixture, now_utc - 3_600, Some("6000"));
    rows.extend(chain_rows(&fixture, now_utc, Some("6000")));
    // The kernel stamps a read's `knowable_utc` with its own clock.
    let b = batch(rows, now_utc + 86_400 * 30, None);

    let priced = price_snapshots(
        &mut Day::default(),
        b,
        |_| unreachable!("every row states its spot"),
        &o,
    )
    .unwrap();
    assert_eq!(
        priced.iter().map(|p| p.ts_utc).collect::<Vec<_>>(),
        [now_utc - 3_600, now_utc]
    );
    let at = |ts: i64| {
        let o = opts("gamma", "all", "usd", 4.0, 15.0, false);
        let spot = fixture["spot"].as_f64().unwrap();
        model::snapshot(&contracts(&fixture), spot, ts, &o).unwrap()
    };
    assert_eq!(priced[0].snapshot, at(now_utc - 3_600));
    assert_eq!(priced[1].snapshot, at(now_utc));
}

fn snapshot_at(fixture: &Value, spot: f64, ts: i64) -> model::Snapshot {
    let o = opts("gamma", "all", "usd", 4.0, 15.0, false);
    model::snapshot(&contracts(fixture), spot, ts, &o).unwrap()
}

#[test]
fn two_snapshots_held_in_one_second_are_two_each_at_its_own_spot() {
    let fixture = fixture();
    let now_utc = fixture["now_utc"].as_i64().unwrap();
    let o = opts("gamma", "all", "usd", 4.0, 15.0, false);
    let mut rows = chain_rows(&fixture, now_utc, Some("6000"));
    let mut later = chain_rows(&fixture, now_utc, Some("6100"));
    later.iter_mut().for_each(|c| c.snapshot_dt += 500_000);
    rows.extend(later);
    // The batch's own spot is no snapshot's.
    let b = batch(rows, now_utc + 86_400, Some(price(5000.0)));

    let priced = price_snapshots(
        &mut Day::default(),
        b,
        |_| unreachable!("every row states its spot"),
        &o,
    )
    .unwrap();
    assert_eq!(priced.len(), 2);
    assert_eq!(
        priced.iter().map(|p| p.ts_utc).collect::<Vec<_>>(),
        [now_utc, now_utc]
    );
    assert_eq!(priced[0].spot, price(6000.0));
    assert_eq!(priced[1].spot, price(6100.0));
    assert_eq!(priced[0].snapshot, snapshot_at(&fixture, 6000.0, now_utc));
    assert_eq!(priced[1].snapshot, snapshot_at(&fixture, 6100.0, now_utc));
}

#[test]
fn snapshots_in_different_seconds_are_priced_each_at_its_own_spot() {
    let fixture = fixture();
    let now_utc = fixture["now_utc"].as_i64().unwrap();
    let o = opts("gamma", "all", "usd", 4.0, 15.0, false);
    let mut rows = chain_rows(&fixture, now_utc - 60, Some("5950"));
    rows.extend(chain_rows(&fixture, now_utc, Some("6050")));
    let b = batch(rows, now_utc + 86_400, Some(price(5000.0)));

    let priced = price_snapshots(
        &mut Day::default(),
        b,
        |_| unreachable!("every row states its spot"),
        &o,
    )
    .unwrap();
    assert_eq!(priced.len(), 2);
    assert_eq!(
        priced[0].snapshot,
        snapshot_at(&fixture, 5950.0, now_utc - 60)
    );
    assert_eq!(priced[1].snapshot, snapshot_at(&fixture, 6050.0, now_utc));
}

#[test]
fn a_day_of_two_pages_is_read_whole() {
    let fixture = fixture();
    let now_utc = fixture["now_utc"].as_i64().unwrap();
    let o = opts("gamma", "all", "usd", 4.0, 15.0, false);
    let first = chain_rows(&fixture, now_utc - 60, Some("6000"));
    let second = chain_rows(&fixture, now_utc, Some("6000"));
    let asked = RefCell::new(Vec::new());
    let priced = read_day(
        now_utc + 86_400,
        |_, from| {
            asked.borrow_mut().push(from);
            let rows = match from {
                None => first.clone(),
                Some(f) if f == now_utc - 59 => second.clone(),
                Some(_) => vec![],
            };
            Ok(batch(rows, now_utc + 86_400, None))
        },
        &o,
    )
    .unwrap();

    assert_eq!(
        priced.iter().map(|p| p.ts_utc).collect::<Vec<_>>(),
        [now_utc - 60, now_utc]
    );
    assert_eq!(
        *asked.borrow(),
        [None, Some(now_utc - 59), Some(now_utc + 1)]
    );
}

/// 10:00 in New York on Monday 2026-11-30.
const TEN: i64 = 1_796_050_800;

/// A whole chain read at [`TEN`], then an hour later a read of the 4 December expiry's 6000
/// strike alone, each at its own spot.
fn a_whole_read_then_one_expiry() -> [Vec<Chain>; 2] {
    let row = |at: i64,
               spot: &str,
               root: &str,
               expiry: &str,
               strike: &str,
               right: &str,
               oi: &str,
               iv: &str| {
        serde_json::from_value::<Chain>(json!({
            "underlying": "$SPX", "snapshot_dt": at * US,
            "contract": format!("{root} {expiry} {right} {strike}"),
            "root": root, "expiry": expiry, "strike": strike, "right": right, "listed": true,
            "settlement": "PM", "multiplier": "100", "spot": spot, "open_interest": oi, "iv": iv,
            "computed": [],
        }))
        .unwrap()
    };
    let later = TEN + 3_600;
    [
        vec![
            row(
                TEN,
                "6000",
                "SPXW",
                "2026-12-04",
                "6000",
                "call",
                "1000",
                "0.2",
            ),
            row(
                TEN,
                "6000",
                "SPXW",
                "2026-12-04",
                "5900",
                "put",
                "2000",
                "0.22",
            ),
            row(
                TEN,
                "6000",
                "SPX",
                "2026-12-18",
                "6100",
                "call",
                "3000",
                "0.18",
            ),
        ],
        vec![row(
            later,
            "6010",
            "SPXW",
            "2026-12-04",
            "6000",
            "call",
            "1500",
            "0.21",
        )],
    ]
}

/// What the day holds an hour after [`TEN`], at 6010 and 4%: phi(d1) / (S sigma sqrt(T)) x OI x
/// 100 x S^2 x 0.01 of the newer 6000 call (1500 at 0.21), less the 5900 put's (2000 at 0.22),
/// plus the 18 December 6100 call's (3000 at 0.18), worked outside this crate.
const CALL_6000: f64 = 158_608_829.950_074_82;
const PUT_5900: f64 = -145_830_025.590_983_54;
const CALL_6100: f64 = 171_042_135.750_489_74;

fn assert_the_whole_day(p: &Priced) {
    let close = |got: f64, want: f64| {
        assert!((got / want - 1.0).abs() < 1e-9, "{got} vs {want}");
    };
    assert_eq!((p.ts_utc, p.spot), (TEN + 3_600, price(6010.0)));
    let net = CALL_6000 + PUT_5900 + CALL_6100;
    let l = levels(p);
    close(l.net, net);
    close(l.calls, CALL_6000 + CALL_6100);
    close(l.puts, PUT_5900);
    assert_eq!(
        (l.call_wall, l.put_wall),
        (Some(price(6100.0)), Some(price(5900.0)))
    );
    let s = strikes(p);
    assert_eq!(s.price, [price(5900.0), price(6000.0), price(6100.0)]);
    for (got, want) in s.value.iter().zip([PUT_5900, CALL_6000, CALL_6100]) {
        close(*got, want);
    }
    let c = curve(p);
    let at_spot = c.price.iter().position(|s| *s == price(6010.0)).unwrap();
    close(c.value[at_spot], net);
    let e = expiries(p);
    assert_eq!(e.net.len(), 2);
    close(e.net[0], CALL_6000 + PUT_5900);
    close(e.net[1], CALL_6100);
}

#[test]
fn a_read_of_one_expiry_leaves_the_rest_of_its_day_in_the_row() {
    let [whole, one] = a_whole_read_then_one_expiry();
    let o = opts("gamma", "all", "usd", 4.0, 15.0, false);
    let end = TEN + 7_200;
    // Both snapshots on one page, then one a page.
    let priced = read_day(
        end,
        |_, from| {
            let rows = if from.is_none() {
                [&whole[..], &one[..]].concat()
            } else {
                vec![]
            };
            Ok(batch(rows, end, None))
        },
        &o,
    )
    .unwrap();
    assert_eq!(priced.len(), 2);
    assert_the_whole_day(&priced[1]);
    let priced = read_day(
        end,
        |_, from| {
            let rows = match from {
                None => whole.clone(),
                Some(from) if from == TEN + 1 => one.clone(),
                Some(_) => vec![],
            };
            Ok(batch(rows, end, None))
        },
        &o,
    )
    .unwrap();
    assert_eq!(priced.len(), 2);
    assert_the_whole_day(&priced[1]);
}

/// Where no source streams chains, a live batch is every snapshot Taji holds of today.
#[test]
fn a_live_batch_of_several_snapshots_counts_each_contract_once() {
    let o = opts("gamma", "all", "usd", 4.0, 15.0, false);
    let rows = a_whole_read_then_one_expiry().concat();
    let live = price_batch(&batch(rows, TEN + 3_600, None), &o).expect("a priced batch");
    assert_the_whole_day(&live);
}

#[test]
fn the_levels_row_carries_the_expected_move_off_the_prior_close() {
    let fixture = fixture();
    let now_utc = fixture["now_utc"].as_i64().unwrap();
    let spot = fixture["spot"].as_f64().unwrap();
    let o = opts("gamma", "all", "usd", 4.0, 15.0, false);
    let b = batch(
        chain_rows(&fixture, now_utc, None),
        now_utc,
        Some(price(spot)),
    );
    let mut priced = price_batch(&b, &o).unwrap();

    let none = levels(&priced);
    assert_eq!(
        (none.move_low, none.move_high, none.r#move, none.move_used),
        (None, None, None, None)
    );

    priced.reference = Some(price(spot));
    let want = model::expected_move(priced.snapshot.front_iv, Some(spot), spot).unwrap();
    let l = levels(&priced);
    assert_eq!(l.move_low, Some(price(want.low)));
    assert_eq!(l.move_high, Some(price(want.high)));
    assert_eq!(l.r#move, Some(price(want.half)));
    assert_eq!(l.move_used, Some(0));
}

fn et(day: Date, hour: i8) -> i64 {
    day.at(hour, 0, 0, 0)
        .in_tz("America/New_York")
        .unwrap()
        .timestamp()
        .as_second()
}

/// A future's daily bars, each session 18:00 to 17:00 ET stamped at its date's UTC midnight and
/// knowable at its close, as a read at `at` answers them: none still forming at `at`.
fn future_bars(at: i64, _from: i64) -> Result<Batch<Bars>, Refusal> {
    let rows = [(6, "100"), (7, "101"), (8, "102"), (9, "103")]
        .into_iter()
        .map(|(d, close)| {
            let day = Date::constant(2026, 12, d);
            let stamp = day
                .at(0, 0, 0, 0)
                .in_tz("UTC")
                .unwrap()
                .timestamp()
                .as_second();
            let closes = et(day, 17);
            json!({
                "symbol": "NQZ26", "start_dt": stamp * US, "knowable": closes * US,
                "open": close, "high": close, "low": close, "close": close, "volume": "0",
            })
        })
        .filter(|b| b["knowable"].as_i64().unwrap() <= at * US)
        .map(|b| serde_json::from_value(b).unwrap())
        .collect();
    Ok(Batch {
        rows,
        knowable_utc: at,
        knowable_ms: at * 1000,
        symbol: None,
        shut: None,
        gap: None,
        spot: None,
        scope: None,
        cursor: None,
        provider: None,
        sampled: false,
        delay_s: None,
    })
}

fn moves(priced: &Priced) -> [Option<Decimal>; 3] {
    let l = levels(priced);
    [l.move_low, l.move_high, l.r#move]
}

fn priced() -> Priced {
    let fixture = fixture();
    let now_utc = fixture["now_utc"].as_i64().unwrap();
    let spot = fixture["spot"].as_f64().unwrap();
    let o = opts("gamma", "all", "usd", 4.0, 15.0, false);
    let b = batch(
        chain_rows(&fixture, now_utc, None),
        now_utc,
        Some(price(spot)),
    );
    price_batch(&b, &o).unwrap()
}

#[test]
fn a_future_read_after_its_evening_open_takes_the_session_just_closed() {
    let tuesday = Date::constant(2026, 12, 8);
    let at = |t: i64| prior_close(t, t, future_bars).unwrap().unwrap().at(t);
    assert_eq!(at(et(tuesday, 20)), Some(price(102.0)));
    assert_eq!(at(et(tuesday, 10)), Some(price(101.0)));
}

#[test]
fn a_refused_live_bars_read_is_said_and_the_next_batch_asks_again() {
    let t = et(Date::constant(2026, 12, 8), 10);
    for status in [409, 422, 429, 503] {
        let refused = |_, _| Err(Refusal::new(status, "vendor", "the vendor is down"));
        assert_eq!(prior_close(t, t, refused).unwrap_err().status, status);

        let said = RefCell::new(None);
        let close = live_close(t, refused, |r| *said.borrow_mut() = Some(r.clone()));
        assert_eq!(close, None);
        assert_eq!(said.borrow().as_ref().map(|r| r.status), Some(status));

        let mut priced = priced();
        priced.reference = live_close(t + 60, future_bars, |r| panic!("said {r:?}"));
        assert_eq!(priced.reference, Some(price(101.0)));
        assert!(moves(&priced).iter().all(Option::is_some));
    }
}

#[test]
fn a_refused_history_bars_read_refuses_the_ask() {
    let t = et(Date::constant(2026, 12, 8), 10);
    let day = |_| {
        Ok(vec![Priced {
            ts_utc: t,
            ..priced()
        }])
    };
    let refused = |_, _| Err(Refusal::new(429, "rate_limited", "the vendor is busy"));
    let r = history(t - 3_600, t + 3_600, usize::MAX, day, refused, || Ok(true)).map(|_| ());
    assert_eq!(r.unwrap_err().status, 429);
}

/// A span holding no chain day answers why, not an empty table.
#[test]
fn a_history_of_no_held_chain_day_says_what_starts_one() {
    let t = et(Date::constant(2026, 12, 8), 10);
    let unheld = |_| Err(Refusal::new(409, "fetch_first", "fetch the span first"));
    let bars = |_, _| -> Result<Batch<Bars>, Refusal> { panic!("no snapshot, no bars read") };
    let r = history(t - 86_400, t, usize::MAX, unheld, bars, || Ok(false)).map(|_| ());
    let r = r.unwrap_err();
    assert_eq!((r.status, r.error.as_str()), (409, "not_held"));
    assert!(r.reason.contains("get/chains"), "{}", r.reason);
}

/// A span holding no chain day of an item that holds others has no rows: the kernel asks a
/// product's uncovered head alone, which may end before the item's first held day.
#[test]
fn a_history_of_a_span_before_the_first_held_day_answers_none() {
    let t = et(Date::constant(2026, 12, 8), 10);
    let unheld = |_| Err(Refusal::new(409, "fetch_first", "fetch the span first"));
    let bars = |_, _| -> Result<Batch<Bars>, Refusal> { panic!("no snapshot, no bars read") };
    let rows = history(t - 86_400, t, usize::MAX, unheld, bars, || Ok(true)).unwrap();
    assert!(rows.is_empty());
}

/// A read asking no row answers none, held days or not.
#[test]
fn a_history_of_no_rows_asked_answers_none() {
    let t = et(Date::constant(2026, 12, 8), 10);
    let held = |_| Ok(Vec::new());
    let bars = |_, _| -> Result<Batch<Bars>, Refusal> { panic!("no snapshot, no bars read") };
    assert!(
        history(t - 86_400, t, 0, held, bars, || Ok(false))
            .unwrap()
            .is_empty()
    );
}

#[test]
fn an_unserved_bars_read_leaves_the_move_null_and_the_rest_of_the_row() {
    let t = et(Date::constant(2026, 12, 8), 10);
    for (status, error) in [(404, "not_listed"), (501, "not_served")] {
        let refused = |_, _| Err(Refusal::new(status, error, "no daily bars"));
        assert_eq!(prior_close(t, t, refused).unwrap(), None);
        let mut priced = priced();
        priced.reference = live_close(t, refused, |r| panic!("said {r:?}"));
        assert_eq!(moves(&priced), [None, None, None]);
        let l = levels(&priced);
        assert!(l.call_wall.is_some() || l.put_wall.is_some());
        assert!(l.flip.is_some());
    }
}

#[test]
fn a_history_of_many_snapshots_reads_the_daily_bars_once() {
    let (tuesday, wednesday) = (Date::constant(2026, 12, 8), Date::constant(2026, 12, 9));
    let held = [et(tuesday, 10), et(tuesday, 20), et(wednesday, 10)];
    let day = |at: i64| {
        Ok(held
            .iter()
            .filter(|&&t| t <= at && t > at - 86_400)
            .map(|&t| Priced {
                ts_utc: t,
                ..priced()
            })
            .collect())
    };
    let reads = RefCell::new(0);
    let bars = |at, from| {
        *reads.borrow_mut() += 1;
        future_bars(at, from)
    };
    let rows = history(
        et(tuesday, 0),
        et(wednesday, 12),
        usize::MAX,
        day,
        bars,
        || Ok(true),
    )
    .unwrap();
    assert_eq!(
        rows.iter()
            .map(|p| (p.ts_utc, p.reference))
            .collect::<Vec<_>>(),
        [
            (held[0], Some(price(101.0))),
            (held[1], Some(price(102.0))),
            (held[2], Some(price(102.0))),
        ]
    );
    assert_eq!(*reads.borrow(), 1);
}
