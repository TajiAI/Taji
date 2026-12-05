use serde_json::{Value, json};
use std::cell::RefCell;
use taji_gex::model::{self, Contract, Right};
use taji_gex::{curve, expiries, levels, opts, price_batch, price_snapshots, read_day, strikes};

use taji_sdk::Decimal;
use taji_sdk::hub::{Batch, Chain, Chains};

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

#[test]
fn a_read_of_two_held_snapshots_is_two_rows_stamped_by_their_own_time() {
    let fixture = fixture();
    let now_utc = fixture["now_utc"].as_i64().unwrap();
    let o = opts("gamma", "all", "usd", 4.0, 15.0, false);
    let mut rows = chain_rows(&fixture, now_utc - 3_600, Some("6000"));
    rows.extend(chain_rows(&fixture, now_utc, Some("6000")));
    // The kernel stamps a read's `knowable_utc` with its own clock.
    let b = batch(rows, now_utc + 86_400 * 30, None);

    let priced = price_snapshots(&b, |_| unreachable!("every row states its spot"), &o).unwrap();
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

    let priced = price_snapshots(&b, |_| unreachable!("every row states its spot"), &o).unwrap();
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

    let priced = price_snapshots(&b, |_| unreachable!("every row states its spot"), &o).unwrap();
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
