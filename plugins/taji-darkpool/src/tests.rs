use jiff::civil::date;

use super::*;

fn d(s: &str) -> Decimal {
    s.parse().unwrap()
}

fn trade(ts_s: i64, price: &str, size: &str, off: Option<bool>, aggressor: Option<&str>) -> Trade {
    Trade {
        symbol: "DARK".into(),
        ts_event: Some(ts_s * NS),
        ts_init: ts_s * NS + 40_000,
        price: d(price),
        size: Some(d(size)),
        exchange: None,
        conditions: vec![],
        delayed: None,
        aggressor: aggressor.map(String::from),
        off_exchange: off,
    }
}

/// The fixture's trades, batch by batch.
fn fixture() -> Vec<Vec<Trade>> {
    let text = std::fs::read_to_string(concat!(
        env!("TAJI_CHECKOUT"),
        "/plugins/taji-darkpool/fixtures/trades.jsonl"
    ))
    .unwrap();
    text.lines()
        .skip(1)
        .map(|line| {
            let batch: serde_json::Value = serde_json::from_str(line).unwrap();
            serde_json::from_value(batch["rows"].clone()).unwrap()
        })
        .collect()
}

const MIN: &str = "1000000";

#[test]
fn a_print_is_off_exchange_at_the_notional_and_carries_its_size_notional_and_side() {
    let min = d(MIN);
    for (case, size, off) in [
        ("under the notional", "9999", Some(true)),
        ("on an exchange", "10000", Some(false)),
        ("off_exchange unstated", "10000", None),
    ] {
        assert!(
            print(&trade(0, "100", size, off, None), min).is_none(),
            "{case}"
        );
    }
    for (case, price, aggressor, notional, side) in [
        ("sold", "100.5", Some("sell"), 1_005_000.0, -1),
        ("bought", "100", Some("buy"), 1_000_000.0, 1),
        ("aggressor unstated", "100", None, 1_000_000.0, 0),
    ] {
        let p = print(&trade(7, price, "10000", Some(true), aggressor), min).expect(case);
        assert_eq!((p.ts_utc, p.ts_ms), (7, 7_000), "{case}");
        assert_eq!(
            (p.size, p.notional, p.side),
            (10_000.0, notional, side),
            "{case}"
        );
    }
}

#[test]
fn the_profile_sums_notional_by_price_and_starts_over_each_new_york_day() {
    let mut s = Session::default();
    let min = d(MIN);
    let day = 1796221800; // 2026-12-02 09:30 ET
    let a = s.add(
        &[
            trade(day, "100", "10000", Some(true), None),
            trade(day + 1, "101", "10000", Some(true), None),
        ],
        min,
    );
    assert_eq!(a.unwrap().ts_utc, day + 1);
    let b = s
        .add(&[trade(day + 2, "100", "20000", Some(true), None)], min)
        .unwrap();
    assert_eq!(
        (b.price, b.value),
        (vec![d("100"), d("101")], vec![3_000_000.0, 1_010_000.0])
    );
    assert!(
        s.add(&[trade(day + 3, "100", "10", Some(true), None)], min)
            .is_none()
    );
    let next = s
        .add(
            &[trade(day + 86_400, "102", "10000", Some(true), None)],
            min,
        )
        .unwrap();
    assert_eq!(
        (next.price, next.value),
        (vec![d("102")], vec![1_020_000.0])
    );
}

#[test]
fn a_minute_is_one_row_of_its_stated_prints_stamped_at_its_start_and_pushed_when_it_closes() {
    let t0 = 1796221800;
    for (case, prints) in [
        (
            "every print stated",
            vec![
                (1, "300", Some(true), None),
                (30, "700", Some(false), None),
                (61, "5", Some(false), Some((t0, 0.3, 1_000.0))),
            ],
        ),
        (
            "an unstated print counts on neither side, and a minute of them has no row",
            vec![
                (0, "300", Some(true), None),
                (1, "9000", None, None),
                (60, "9000", None, Some((t0, 1.0, 300.0))),
                (120, "1", Some(true), None),
            ],
        ),
    ] {
        let mut m = Minute::default();
        for (at, size, off, closed) in prints {
            let row = m.add(&trade(t0 + at, "100", size, off, None));
            assert_eq!(
                row.map(|r| (r.ts_utc, r.share, r.volume)),
                closed,
                "{case}: the print {at} s in"
            );
        }
    }
}

#[test]
fn the_new_york_day_follows_daylight_time() {
    for (ts, day) in [
        (1796187599, date(2026, 12, 1)), // 2026-12-01 23:59:59 EST
        (1796187600, date(2026, 12, 2)),
        (1773028799, date(2026, 3, 8)), // 2026-03-08 23:59:59 EDT, a day after the clocks went forward
        (1773028800, date(2026, 3, 9)),
        (1782878399, date(2026, 6, 30)), // 2026-06-30 23:59:59 EDT
        (1782878400, date(2026, 7, 1)),
        (1793595599, date(2026, 11, 1)), // 2026-11-01 23:59:59 EST, a day after the clocks went back
        (1793595600, date(2026, 11, 2)),
    ] {
        assert_eq!(ny_day(ts), Some(day), "{ts}");
    }
}

#[test]
fn the_fixture_is_a_day_of_log_normal_sizes_about_a_third_off_exchange_with_a_few_blocks() {
    let trades: Vec<Trade> = fixture().into_iter().flatten().collect();
    let n = trades.len() as f64;
    let off = trades
        .iter()
        .filter(|t| t.off_exchange == Some(true))
        .count() as f64;
    assert!(
        (0.25..0.4).contains(&(off / n)),
        "off-exchange share {}",
        off / n
    );
    assert!(
        trades.iter().any(|t| t.off_exchange.is_none()),
        "some unstated"
    );
    let mut sizes: Vec<f64> = trades
        .iter()
        .map(|t| f64::try_from(t.size.unwrap()).unwrap())
        .collect();
    sizes.sort_by(f64::total_cmp);
    let (p05, p95) = (sizes[sizes.len() / 20], sizes[sizes.len() * 19 / 20]);
    assert!((6.0..16.0).contains(&(p95 / p05)), "p95/p05 {}", p95 / p05);
    let blocks = trades.iter().filter(|t| block(t, d(MIN)).is_some()).count();
    assert!((3..=15).contains(&blocks), "{blocks} blocks");
}

#[test]
fn the_fixture_profile_totals_the_prints_and_the_shares_stay_between_zero_and_one() {
    let batches = fixture();
    let (mut session, mut minute) = (Session::default(), Minute::default());
    let (mut prints, mut last, mut shares) = (0.0, None, vec![]);
    for rows in &batches {
        prints += rows
            .iter()
            .filter_map(|t| print(t, d(MIN)))
            .map(|p| p.notional)
            .sum::<f64>();
        last = session.add(rows, d(MIN)).or(last);
        shares.extend(rows.iter().filter_map(|t| minute.add(t)));
    }
    assert_eq!(
        last.unwrap().value.iter().sum::<f64>().round(),
        prints.round()
    );
    assert!(shares.len() > 300, "{} rows", shares.len());
    assert!(shares.iter().all(|s| (0.0..=1.0).contains(&s.share)));
    assert!(shares.windows(2).all(|w| w[0].ts_utc < w[1].ts_utc));
}
