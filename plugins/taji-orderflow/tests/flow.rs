use std::collections::BTreeMap;
use std::sync::{Condvar, Mutex};
use std::thread;
use std::time::Duration;

use taji_orderflow::{
    Delta, DepthWords, Footprint, Memo, Seam, Second, Tally, bbo, book, books, heat, heats,
    icebergs, largest, pages, prints, resting, seconds, summed,
};
use taji_sdk::hub::{Depth, Trade, Trades};
use taji_sdk::{Batch, Decimal, Gap, Item, Platform, Refusal, Words};

/// Past this a wait is a hang, not a slow machine.
const HANG: Duration = Duration::from_secs(60);

/// The fixture's batches; a `{"lost": n}` line is the next batch's `gap`, numbered as the kernel numbers it.
fn fixture<P: Platform>(name: &str) -> Vec<Batch<P>> {
    let text = std::fs::read_to_string(format!(
        "{}/plugins/taji-orderflow/fixtures/{name}.jsonl",
        env!("TAJI_CHECKOUT")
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
            cursor: None,
            provider: None,
            sampled: false,
            delay_s: None,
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
        assert_eq!(row.span_ms, 1000, "a row spans its second");
    }
    let gaps: Vec<_> = rows.iter().map(|r| r.gap).filter(|&g| g > 0).collect();
    assert_eq!(gaps, [4], "the fixture's one lost line");
}

#[test]
fn a_book_frame_is_a_column_a_best_bid_and_ask_and_a_signed_profile() {
    let frames = fixture::<Depth>("depth");
    let frame = &frames[0];

    let column = heat(frame, 1000).unwrap();
    assert_eq!((column.span_ms, column.levels), (1000, Some(20)));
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
    assert_eq!(
        (column.bid, column.ask),
        (top.bid, top.ask),
        "the column carries the book's best"
    );

    let profile = book(frame).unwrap();
    assert_eq!(profile.ts_utc, frame.knowable_utc);
    assert!(
        profile
            .value
            .iter()
            .zip(&profile.price)
            .all(|(&v, &p)| (v > 0.0) == (p <= top.bid.unwrap()))
    );
    assert!(profile.size.iter().all(|&s| s > 0.0));
    assert!(
        profile
            .size
            .iter()
            .zip(&profile.value)
            .all(|(s, v)| *s == v.abs())
    );
}

#[test]
fn a_heat_cell_is_the_larger_side_at_a_price_and_a_level_kept_from_before_its_batch_is_one() {
    let row = |side, price, size, peak| {
        serde_json::json!({
            "symbol": "ESZ26", "ts_event": 1_796_137_200_999_000_000_i64,
            "ts_init": 1_796_137_201_000_000_000_i64, "side": side,
            "level": 0, "price": price, "size": size, "peak": peak, "step": "0.25",
        })
    };
    for (case, rows, price, value) in [
        (
            "pulled on one side, live on the other",
            serde_json::json!([
                row("bid", "5000.75", "40", "90"),
                row("bid", "5000.50", "10", "10"),
                row("ask", "5000.75", "0", "250"),
            ]),
            vec![Decimal::new(500050, 2), Decimal::new(500075, 2)],
            vec![10.0, 250.0],
        ),
        (
            "kept from before its batch, no peak stated",
            serde_json::json!([{
                "symbol": "ESZ26", "ts_event": 1_796_137_200_000_000_000_i64,
                "ts_init": 1_796_137_200_000_000_000_i64, "side": "bid", "level": 0,
                "price": "5000.25", "size": "7", "step": "0.25",
                "confirmed": 1_796_137_190_000_000_000_i64,
            }]),
            vec![Decimal::new(500025, 2)],
            vec![7.0],
        ),
    ] {
        let mut frame = fixture::<Depth>("depth").remove(0);
        frame.rows = serde_json::from_value(rows).unwrap();
        let column = heat(&frame, 1000).unwrap();
        assert_eq!((column.price, column.value), (price, value), "{case}");
    }
}

#[test]
fn a_one_sided_book_serves_the_other_null() {
    let mut frame = fixture::<Depth>("depth").remove(0);
    frame.rows.retain(|r| r.side.as_deref() == Some("bid"));
    let column = heat(&frame, 1000).unwrap();
    assert!(column.bid.is_some());
    assert_eq!(column.ask, None);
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
                delay_s: None,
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
        cursor: None,
        provider: None,
        sampled: false,
        delay_s: None,
    }
}

/// A batch pushed: its prints, its clock, and the seconds it closes, each with its size.
type Push<'a> = (&'a [(i64, Option<i64>)], i64, &'a [(i64, f64)]);

#[test]
fn a_second_closes_once_when_the_clock_is_a_grace_past_it_and_takes_late_prints_until_then() {
    let walks: [(&str, &[Push<'_>]); 3] = [
        (
            "closed by a batch that prints nothing",
            &[
                (&[(10_500, Some(3))], 10_500, &[]),
                (&[], 10_999, &[]),
                (&[], 12_000, &[(10, 3.0)]),
            ],
        ),
        (
            "a print 100 ms late",
            &[
                (&[(10_500, Some(3))], 10_500, &[]),
                (&[], 11_050, &[]),
                (&[(10_950, Some(4))], 11_100, &[]),
                (&[], 12_000, &[(10, 7.0)]),
            ],
        ),
        (
            "a print past the grace",
            &[
                (&[(10_500, Some(3))], 10_500, &[]),
                (&[], 11_250, &[(10, 3.0)]),
                (&[(10_950, Some(4))], 11_400, &[]),
            ],
        ),
    ];
    for (case, pushes) in walks {
        let mut tally = Tally::<Delta>::default();
        for &(prints, at, closed) in pushes {
            let rows = seconds(&mut tally, &tape(prints, at, None));
            let rows: Vec<_> = rows.iter().map(|r| (r.ts_utc, r.unknown)).collect();
            assert_eq!(rows, closed, "{case}, at {at}");
        }
        assert!(tally.flush().is_none(), "{case}: nothing held");
    }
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

#[test]
fn the_band_word_bands_the_book_query() {
    let item = Item {
        class: "crypto".into(),
        asked: "BTC/USD".into(),
    };
    // Query states its words only through Debug.
    let levels = |words: serde_json::Value| {
        let words = DepthWords::parse(words.as_object().unwrap()).unwrap();
        format!(
            "{:?}",
            books(&item, Some(words.band), Duration::from_secs(1))
        )
    };
    assert!(levels(serde_json::json!({})).contains(r#"("levels", "200")"#));
    assert!(levels(serde_json::json!({ "band": 25 })).contains(r#"("levels", "25")"#));
    assert!(!format!("{:?}", books(&item, None, Duration::from_secs(1))).contains("levels"));
}

#[test]
fn icebergs_are_a_mark_at_each_refilled_price() {
    let row = |side, price, refilled| {
        serde_json::json!({
            "symbol": "ESZ26", "ts_event": 1_796_137_200_999_000_000_i64,
            "ts_init": 1_796_137_201_000_000_000_i64, "side": side,
            "level": 0, "price": price, "size": "5", "step": "0.25", "refilled": refilled,
        })
    };
    let mut frame = fixture::<Depth>("depth").remove(0);
    frame.rows = serde_json::from_value(serde_json::json!([
        row("bid", "5000.75", serde_json::json!("30")),
        row("bid", "5000.50", serde_json::json!(null)),
        row("ask", "5001.00", serde_json::json!("12")),
        row("ask", "5001.25", serde_json::json!("0")),
    ]))
    .unwrap();

    let marks = icebergs(&frame);
    assert_eq!(
        marks.iter().map(|m| (m.price, m.size)).collect::<Vec<_>>(),
        [
            (Decimal::new(500075, 2), 30.0),
            (Decimal::new(500100, 2), 12.0)
        ]
    );
    assert_eq!(marks[0].ts_ms, frame.knowable_ms - 1000);

    frame.rows.clear();
    assert!(icebergs(&frame).is_empty());
}

/// A frame of `(side, price, largest, oldest ns)` levels, knowable at the fixture's first close.
fn orders(levels: &[(&str, &str, Option<&str>, Option<i64>)]) -> Batch<Depth> {
    let mut frame = fixture::<Depth>("depth").remove(0);
    frame.rows = serde_json::from_value(serde_json::Value::Array(
        levels
            .iter()
            .map(|(side, price, largest, oldest)| {
                serde_json::json!({
                    "symbol": "ESZ26", "ts_event": 1_796_137_200_999_000_000_i64,
                    "ts_init": 1_796_137_201_000_000_000_i64, "side": side,
                    "level": 0, "price": price, "size": "50", "step": "0.25",
                    "largest": largest, "oldest": oldest,
                })
            })
            .collect(),
    ))
    .unwrap();
    frame
}

#[test]
fn largest_is_a_cell_at_each_price_stating_its_largest_order() {
    let frame = orders(&[
        ("bid", "5000.50", Some("20"), None),
        ("bid", "5000.75", None, None),
        ("ask", "5001.00", Some("35"), None),
    ]);
    let column = largest(&frame).unwrap();
    assert_eq!(
        column.price,
        [Decimal::new(500050, 2), Decimal::new(500100, 2)]
    );
    assert_eq!(column.value, [20.0, 35.0]);
    assert_eq!(column.ts_ms, frame.knowable_ms - 1000);

    let column = largest(&orders(&[("bid", "5000.50", None, None)])).unwrap();
    assert!(column.price.is_empty() && column.value.is_empty());
}

#[test]
fn resting_is_the_seconds_since_each_prices_oldest_order_at_the_close() {
    let frame = orders(&[]);
    let close_ns = frame.knowable_ms * 1_000_000;
    let frame = orders(&[
        ("bid", "5000.50", None, Some(close_ns - 2_500_000_000)),
        ("bid", "5000.75", None, None),
        ("ask", "5001.00", None, Some(close_ns - 60_000_000_000)),
    ]);
    let column = resting(&frame).unwrap();
    assert_eq!(
        column.price,
        [Decimal::new(500050, 2), Decimal::new(500100, 2)]
    );
    assert_eq!(column.value, [2.5, 60.0]);
    assert_eq!(column.ts_ms, frame.knowable_ms - 1000);

    let column = resting(&orders(&[("ask", "5001.00", None, None)])).unwrap();
    assert!(column.price.is_empty() && column.value.is_empty());
}

#[test]
fn a_100_ms_batch_stamps_the_100_ms_grid() {
    let mut frame = fixture::<Depth>("depth").remove(0);
    frame.knowable_ms = 1_796_137_201_300;
    let column = heat(&frame, 100).unwrap();
    assert_eq!((column.span_ms, column.ts_ms), (100, 1_796_137_201_200));
    assert_eq!(column.ts_utc, 1_796_137_201);
    let query = format!(
        "{:?}",
        books(
            &Item {
                class: "crypto".into(),
                asked: "BTC/USD".into()
            },
            Some(200),
            Duration::from_millis(100)
        )
    );
    assert!(query.contains(r#"("every", "0.1")"#), "{query}");
}

#[test]
fn a_batchs_feed_reaches_the_row() {
    let mut frame = fixture::<Depth>("depth").remove(0);
    assert_eq!(heat(&frame, 1000).unwrap().feed, None);
    for r in &mut frame.rows {
        r.feed = Some("stale".into());
    }
    assert_eq!(heat(&frame, 1000).unwrap().feed.as_deref(), Some("stale"));
    assert_eq!(
        largest(&frame).and_then(|r| r.feed).as_deref(),
        Some("stale")
    );
}

/// The rows a live handler pushes off `batches`: its feed's first second dropped, each closed second, then what is held.
fn live<S: Second>(batches: &[Batch<Trades>]) -> Vec<S> {
    let (mut seam, mut tally) = (Seam::default(), Tally::<S>::default());
    let mut rows: Vec<S> = batches
        .iter()
        .flat_map(|b| {
            let mut b = b.clone();
            seam.trim(&mut b);
            seconds(&mut tally, &b)
        })
        .collect();
    rows.extend(tally.flush());
    rows
}

#[test]
fn a_pieces_history_rows_equal_the_live_rows_of_the_same_prints() {
    let batches = fixture::<Trades>("trades");
    let first = prints(&batches[0])[0].ts_utc;
    let after = |rows: Vec<Delta>| -> Vec<Delta> {
        rows.into_iter().filter(|r| r.ts_utc > first).collect()
    };
    let live_delta = live::<Delta>(&batches);
    assert!(live_delta.len() > 10);
    assert_eq!(after(summed(&batches)), live_delta);
    let history: Vec<Footprint> = summed::<Footprint>(&batches)
        .into_iter()
        .filter(|r| r.ts_utc > first)
        .collect();
    assert_eq!(history, live::<Footprint>(&batches));
}

#[test]
fn a_feeds_first_second_is_dropped() {
    let mut seam = Seam::default();
    let mut first = tape(&[(10_200, Some(1)), (10_900, Some(2))], 10_900, None);
    seam.trim(&mut first);
    assert!(first.rows.is_empty(), "the feed's first second is partial");
    let mut next = tape(&[(10_950, Some(3)), (11_000, Some(4))], 11_000, None);
    seam.trim(&mut next);
    assert_eq!(
        prints(&next).iter().map(|p| p.ts_ms).collect::<Vec<_>>(),
        [11_000]
    );
    let mut later = tape(&[(10_999, Some(5)), (12_000, Some(6))], 12_000, None);
    seam.trim(&mut later);
    assert_eq!(
        prints(&later).iter().map(|p| p.ts_ms).collect::<Vec<_>>(),
        [12_000],
        "a late print of the first second drops too, else live pushes a partial row in it"
    );
}

#[test]
fn tape_and_sampled_come_from_the_batch() {
    let mut batch = tape(&[(10_500, Some(3)), (11_500, Some(4))], 11_500, None);
    batch.provider = Some("robinhood-agentic".into());
    batch.sampled = true;
    let mut tally = Tally::<Delta>::default();
    let mut rows = seconds(&mut tally, &batch);
    rows.extend(tally.flush());
    let history: Vec<Footprint> = summed(std::slice::from_ref(&batch));
    assert_eq!(rows.len(), 2);
    for (tape, sampled) in rows
        .iter()
        .map(|r| (&r.tape, r.sampled))
        .chain(history.iter().map(|r| (&r.tape, r.sampled)))
    {
        assert_eq!(
            (tape.as_deref(), sampled),
            (Some("robinhood-agentic"), Some(true))
        );
    }

    let unnamed = summed::<Delta>(&[tape(&[(10_500, Some(3))], 10_500, None)]);
    assert_eq!(
        (unnamed[0].tape.as_deref(), unnamed[0].sampled),
        (None, None),
        "null where the kernel names no tape"
    );
}

#[test]
fn a_page_with_a_cursor_is_followed() {
    let asked = Mutex::new(vec![]);
    let got = pages(|cursor| {
        asked.lock().unwrap().push(cursor.map(str::to_owned));
        let mut page = tape(&[(10_500, Some(1))], 10_500, None);
        if cursor.is_none() {
            page.cursor = Some("c1".into());
            page.provider = Some("coinbase".into());
        }
        Ok(page)
    })
    .unwrap();
    assert_eq!(*asked.lock().unwrap(), [None, Some("c1".to_owned())]);
    assert_eq!(got.len(), 2);
    assert_eq!(
        got[1].provider.as_deref(),
        Some("coinbase"),
        "a cursor's page is its first page's provider's"
    );
}

/// Two pieces of one item fetch at once: a window's piece never waits on another walk's.
#[test]
fn two_pieces_of_one_item_fetch_at_once() {
    let memo = Memo::default();
    let (started, heard) = (Mutex::new(0), Condvar::new());
    let fetch = || -> Result<Vec<Batch<Trades>>, Refusal> {
        *started.lock().unwrap() += 1;
        heard.notify_all();
        let both = heard.wait_timeout_while(started.lock().unwrap(), HANG, |n| *n < 2);
        assert!(
            !both.unwrap().1.timed_out(),
            "one piece waited on the other"
        );
        Ok(Vec::new())
    };
    let (memo, fetch) = (&memo, &fetch);
    thread::scope(|s| {
        let asks = [(0, 300), (300, 600)].map(|(from, to)| {
            s.spawn(move || memo.trades("crypto:BTC/USD", from, to, fetch).unwrap())
        });
        for ask in asks {
            ask.join().unwrap();
        }
    });
}

#[test]
fn three_products_asking_one_piece_cause_one_fetch() {
    let memo = Memo::default();
    let fetched = Mutex::new(0);
    let (asking, asked) = (Mutex::new(0), Condvar::new());
    let fetch = || -> Result<Vec<Batch<Trades>>, Refusal> {
        *fetched.lock().unwrap() += 1;
        let all = asked.wait_timeout_while(asking.lock().unwrap(), HANG, |n| *n < 3);
        assert!(!all.unwrap().1.timed_out(), "the three never asked at once");
        Ok(vec![tape(
            &[(300_500, Some(1)), (599_000, Some(2))],
            600_000,
            None,
        )])
    };
    // Many pieces: an ask the machine stalls right before the memo finds its piece held, and proves nothing.
    for n in 1..=100 {
        *asking.lock().unwrap() = 0;
        let item = format!("crypto:BTC{n}/USD");
        let answers: Vec<_> = thread::scope(|s| {
            let asks: Vec<_> = (0..3)
                .map(|_| {
                    s.spawn(|| {
                        *asking.lock().unwrap() += 1;
                        asked.notify_all();
                        memo.trades(&item, 300, 600, fetch).unwrap()
                    })
                })
                .collect();
            asks.into_iter().map(|a| a.join().unwrap()).collect()
        });
        assert_eq!(*fetched.lock().unwrap(), n, "one fetch an item");
        assert!(answers.iter().all(|a| prints(&a[0]).len() == 2));
    }

    let inside = memo.trades("crypto:BTC100/USD", 300, 400, fetch).unwrap();
    assert_eq!(
        (*fetched.lock().unwrap(), prints(&inside[0]).len()),
        (100, 1),
        "a span inside a held piece is clipped from it"
    );
    memo.trades("crypto:ETH/USD", 300, 600, fetch).unwrap();
    assert_eq!(
        *fetched.lock().unwrap(),
        101,
        "another item's piece is its own"
    );
}

/// A book tape's frame closing at `close_ms`: `(side, price, size, peak)` levels at a 0.25 step.
fn taped(close_ms: i64, levels: &[(&str, &str, &str, &str)]) -> Batch<Depth> {
    let mut frame = fixture::<Depth>("depth").remove(0);
    (frame.knowable_ms, frame.knowable_utc) = (close_ms, close_ms / 1000);
    frame.rows = serde_json::from_value(serde_json::Value::Array(
        levels
            .iter()
            .enumerate()
            .map(|(i, (side, price, size, peak))| {
                serde_json::json!({
                    "symbol": "ESZ26", "ts_event": close_ms * 1_000_000,
                    "ts_init": close_ms * 1_000_000, "side": side, "level": i,
                    "price": price, "size": size, "peak": peak, "step": "0.25",
                })
            })
            .collect(),
    ))
    .unwrap();
    frame
}

/// Two frames' rows in one answer, as a tape `get` hands them, knowable at the read.
fn joined(frames: &[&Batch<Depth>]) -> Batch<Depth> {
    let mut batch = frames[0].clone();
    batch.rows = frames.iter().flat_map(|f| f.rows.clone()).collect();
    (batch.knowable_ms, batch.knowable_utc) = (1_796_137_300_000, 1_796_137_300);
    batch
}

#[test]
fn heats_of_a_two_frame_batch_equal_heat_of_each() {
    let first = taped(
        1_796_137_201_000,
        &[
            ("bid", "5000.50", "10", "40"),
            ("ask", "5000.75", "0", "25"),
        ],
    );
    let second = taped(
        1_796_137_202_000,
        &[("bid", "5000.25", "8", "8"), ("ask", "5001.00", "3", "9")],
    );
    let rows = heats(&joined(&[&first, &second]), 1000);
    assert_eq!(
        rows,
        [heat(&first, 1000).unwrap(), heat(&second, 1000).unwrap()]
    );
    assert_eq!(rows[1].ts_ms, 1_796_137_201_000, "stamped at its start");
}

#[test]
fn the_manifest_checks() {
    let words = |span_ms: i64| {
        DepthWords::parse(
            serde_json::json!({ "span_ms": span_ms })
                .as_object()
                .unwrap(),
        )
    };
    assert_eq!(words(3_600_000).map(|w| w.span_ms), Ok(3_600_000));
    assert!(words(3_600_001).is_err());
    let manifest = std::fs::read_to_string(format!(
        "{}/plugins/taji-orderflow/taji-plugin.toml",
        env!("TAJI_CHECKOUT")
    ))
    .unwrap();
    let depth = manifest
        .split("[[products]]")
        .find(|p| p.contains("name = \"depth\""))
        .unwrap();
    assert!(depth.contains("store = false"), "{depth}");
    // Its history is the kernel's book tape, which no provider's history serves: readiness asks the live book alone.
    assert!(
        depth.contains(r#"{ product = "depth", span = "history", optional = true }"#),
        "{depth}"
    );
    // The SDK holds the registered spans to the manifest's reads, exiting 1 where they disagree; else, given the
    // kernel's hello, it serves until stdin closes and exits 0.
    let mut plugin = std::process::Command::new(env!("CARGO_BIN_EXE_taji-orderflow"))
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    std::io::Write::write_all(
        &mut plugin.stdin.take().unwrap(),
        b"{\"hello\": \"taji-plugin/1\"}\n",
    )
    .unwrap();
    let out = plugin.wait_with_output().unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
}
