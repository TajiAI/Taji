use std::collections::BTreeMap;

use taji_orderflow::{Delta, Footprint, Tally, bbo, book, heat, prints, seconds};
use taji_sdk::hub::{Depth, Trade, Trades};
use taji_sdk::{Batch, Decimal, Gap, Platform};

/// The fixture's batches; a `{"lost": n}` line is the next batch's `gap`, numbered as the kernel numbers it.
fn fixture<P: Platform>(name: &str) -> Vec<Batch<P>> {
    let text = std::fs::read_to_string(format!(
        "{}/fixtures/{name}.jsonl",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap();
    let (mut seq, mut lost) = (1, 0);
    let mut batches = Vec::new();
    for line in text.lines().skip(1) {
        let v: serde_json::Value = serde_json::from_str(line).unwrap();
        if let Some(n) = v["lost"].as_u64() {
            lost += n;
            continue;
        }
        let utc = v["knowable_utc"].as_i64().unwrap();
        let rows: Vec<P::Row> = serde_json::from_value(v["rows"].clone()).unwrap();
        let gap = (lost > 0).then(|| Gap {
            from_seq: seq,
            to_seq: seq + lost - 1,
        });
        seq += lost + rows.len() as u64;
        lost = 0;
        batches.push(Batch {
            rows,
            knowable_utc: utc,
            knowable_ms: utc * 1000,
            symbol: None,
            shut: v["shut"].as_str().map(str::to_owned),
            gap,
            spot: None,
            scope: serde_json::from_value(v["scope"].clone()).ok(),
        });
    }
    batches
}

fn trade_sizes_by_second(batches: &[Batch<Trades>]) -> BTreeMap<i64, f64> {
    let mut by_second = BTreeMap::new();
    for t in batches.iter().flat_map(|b| &b.rows) {
        if let Some(size) = t.size {
            let second = t.ts_event.unwrap_or(t.ts_init) / 1_000_000_000;
            *by_second.entry(second).or_default() += f64::try_from(size).unwrap();
        }
    }
    by_second
}

#[test]
fn prints_and_delta_hold_the_fixtures_trade_sizes() {
    let batches = fixture::<Trades>("trades");
    let sizes = trade_sizes_by_second(&batches);

    let printed: f64 = batches.iter().flat_map(prints).map(|p| p.size).sum();
    assert_eq!(printed, sizes.values().sum::<f64>());

    let mut tally = Tally::<Delta>::default();
    let mut rows: Vec<_> = batches
        .iter()
        .flat_map(|b| seconds(&mut tally, b))
        .collect();
    rows.extend(tally.flush());
    assert_eq!(rows.len(), sizes.len());
    for row in &rows {
        assert_eq!(
            row.buy + row.sell + row.unknown,
            sizes[&row.ts_utc],
            "second {}",
            row.ts_utc
        );
        assert_eq!(row.delta, row.buy - row.sell);
    }
    let gaps: Vec<_> = rows.iter().map(|r| r.gap).filter(|&g| g > 0).collect();
    assert_eq!(gaps, [4], "the fixture's one lost line");
}

#[test]
fn a_book_frame_is_a_column_a_best_bid_and_ask_and_a_signed_profile() {
    let frames = fixture::<Depth>("depth");
    let frame = &frames[0];

    let column = heat(frame).unwrap();
    assert_eq!((column.span_ms, column.levels), (1000, Some(10)));
    assert_eq!(
        column.ts_ms,
        frame.knowable_ms - 1000,
        "the column starts where its second does"
    );
    assert_eq!(column.ts_utc, frame.knowable_utc - 1);
    assert_eq!(column.price.len(), column.value.len());

    let top = bbo(frame).unwrap();
    assert_eq!(top.ts_utc, frame.knowable_utc, "a value is at the close");
    assert!(top.bid.unwrap() < top.ask.unwrap());

    let profile = book(frame).unwrap();
    assert_eq!(profile.ts_utc, frame.knowable_utc);
    assert!(
        profile
            .value
            .iter()
            .zip(&profile.price)
            .all(|(&v, &p)| (v > 0.0) == (p <= top.bid.unwrap()))
    );
}

/// A trades batch of `(ts_event ms, size)` prints, knowable at `knowable_ms`.
fn tape(prints: &[(i64, Option<i64>)], knowable_ms: i64, gap: Option<Gap>) -> Batch<Trades> {
    Batch {
        rows: prints
            .iter()
            .map(|&(ms, size)| Trade {
                symbol: "ESZ26".into(),
                ts_event: Some(ms * 1_000_000),
                ts_init: ms * 1_000_000,
                price: Decimal::from(5000),
                size: size.map(Decimal::from),
                exchange: None,
                conditions: vec![],
                delayed: None,
                aggressor: None,
                off_exchange: None,
                side: None,
                side_by: None,
            })
            .collect(),
        knowable_utc: knowable_ms.div_euclid(1000),
        knowable_ms,
        symbol: None,
        shut: None,
        gap,
        spot: None,
        scope: None,
    }
}

#[test]
fn a_later_batch_closes_the_open_second_though_it_prints_nothing() {
    let mut tally = Tally::<Delta>::default();
    assert!(seconds(&mut tally, &tape(&[(10_500, Some(3))], 10_500, None)).is_empty());
    assert!(seconds(&mut tally, &tape(&[], 10_999, None)).is_empty());
    let closed = seconds(&mut tally, &tape(&[], 12_000, None));
    assert_eq!(closed.len(), 1);
    assert_eq!((closed[0].ts_utc, closed[0].unknown), (10, 3.0));
    assert!(tally.flush().is_none());
}

#[test]
fn a_gap_batch_with_no_sized_print_still_lands_its_gap() {
    let mut tally = Tally::<Delta>::default();
    seconds(&mut tally, &tape(&[(10_500, Some(3))], 10_500, None));
    let gap = Gap {
        from_seq: 2,
        to_seq: 6,
    };
    seconds(&mut tally, &tape(&[(10_900, None)], 10_900, Some(gap)));
    let mut rows = seconds(&mut tally, &tape(&[(11_100, Some(4))], 11_100, None));
    rows.extend(tally.flush());
    let gaps: Vec<_> = rows.iter().map(|r| (r.ts_utc, r.gap)).collect();
    assert_eq!(gaps, [(10, 0), (11, 5)]);
}

#[test]
fn prints_take_the_kernels_side() {
    let mut batch = tape(&[], 0, None);
    batch.rows = [Some(1), Some(-1), None]
        .into_iter()
        .map(|side| Trade {
            size: Some(Decimal::from(1)),
            side,
            ..tape(&[(0, Some(1))], 0, None).rows.remove(0)
        })
        .collect();
    let sides: Vec<_> = prints(&batch).iter().map(|p| p.side).collect();
    assert_eq!(sides, [1, -1, 0]);

    let mut tally = Tally::<Delta>::default();
    let mut closed = seconds(&mut tally, &batch);
    closed.extend(tally.flush());
    assert_eq!(
        (
            closed[0].buy,
            closed[0].sell,
            closed[0].unknown,
            closed[0].delta
        ),
        (1.0, 1.0, 1.0, 0.0)
    );
}

#[test]
fn footprint_is_trades_summed_per_bar_and_price() {
    let batches = fixture::<Trades>("trades");
    let mut want: BTreeMap<(i64, Decimal), f64> = BTreeMap::new();
    for t in batches.iter().flat_map(|b| &b.rows) {
        if let Some(size) = t.size {
            let bar = t.ts_event.unwrap_or(t.ts_init) / 1_000_000_000 / 60;
            *want.entry((bar, t.price)).or_default() += f64::try_from(size).unwrap();
        }
    }

    let mut tally = Tally::<Footprint>::default();
    let mut rows: Vec<_> = batches
        .iter()
        .flat_map(|b| seconds(&mut tally, b))
        .collect();
    rows.extend(tally.flush());

    let mut got: BTreeMap<(i64, Decimal), f64> = BTreeMap::new();
    for row in &rows {
        assert_eq!(row.span_ms, 1000);
        assert!(
            row.price.windows(2).all(|w| w[0] < w[1]),
            "ascending, distinct prices"
        );
        for (i, &price) in row.price.iter().enumerate() {
            assert_eq!(row.buy[i] + row.sell[i] + row.unknown[i], row.value[i]);
            *got.entry((row.ts_utc / 60, price)).or_default() += row.value[i];
        }
    }
    assert_eq!(got, want);

    let gaps: Vec<_> = rows.iter().filter(|r| r.gap > 0).map(|r| r.gap).collect();
    assert_eq!(gaps, [4], "the fixture's one lost line");
}
