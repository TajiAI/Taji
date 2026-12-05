//! The kernel half of the performance run, by hand: `cargo test --release -p taji --lib
//! indicators::perf -- --ignored --nocapture`. `taji-script`'s `perf` holds
//! the lane's table; this one times `Store::event` with every binding a
//! symbol's store holds, and sizes one tick's push.

use std::time::Duration;

use rust_decimal::Decimal;

use super::tests::{engine, key, live, live_on, ohlcv, pass, pass_on, scripted, seat_as};
use super::*;

const ZIGZAG: &str = include_str!("../../../taji-script/examples/zigzag.ts");
const MACD_COLORS: &str = include_str!("../../../taji-script/examples/macd_colors.ts");
const HEAD: usize = 2_000;
const REPLAYED: usize = 200;

/// Open; to the high; to the low; the full bar; then its close.
fn events(o: &OHLCV) -> [(OHLCV, bool); 5] {
    let tick = |high, low, close, part: i64| OHLCV {
        high,
        low,
        close,
        volume: o.volume * Decimal::from(part) / Decimal::from(4),
        ..*o
    };
    [
        (tick(o.open, o.open, o.open, 1), false),
        (tick(o.high, o.open, o.high, 2), false),
        (tick(o.high, o.low, o.low, 3), false),
        (*o, false),
        (*o, true),
    ]
}

/// The bytes `id`'s push carries after the store's next change: its rows
/// from the first changed one as the stream's Arrow frame, and its drawings.
fn pushed(store: &mut Store, id: ObjectId) -> (usize, usize, usize) {
    let from = store
        .drain_changed()
        .into_iter()
        .find(|(changed, _)| *changed == id)
        .expect("the tick changed it")
        .1;
    let slice = store.read(id).unwrap().slice(id, from);
    let frame = slice.ipc(0..slice.times.len()).len();
    let drawings = slice.drawings.as_deref().map_or(0, str::len);
    (slice.times.len(), frame, drawings)
}

/// `n` trading days of regular-hours 5m bars from 2025-10-01.
fn five_minute_days(n: usize) -> Vec<OHLCV> {
    let us = taji_brokerage::calendar::SessionCalendar::UsEquities;
    let times: Vec<i64> =
        std::iter::successors(Some(jiff::civil::date(2025, 10, 1)), |d| d.tomorrow().ok())
            .filter_map(|date| us.session(date))
            .take(n)
            .flat_map(|s| {
                let (open, close) = (s.open.as_second(), s.close.as_second());
                (0..)
                    .map(move |k| open + k * 300)
                    .take_while(move |&t| t < close)
            })
            .collect();
    ohlcv(times.len())
        .into_iter()
        .zip(times)
        .map(|(o, time)| OHLCV { time, ..o })
        .collect()
}

#[test]
#[ignore = "release only, by hand"]
fn the_store_table() {
    let all = ohlcv(HEAD + REPLAYED + 1);
    let (mut store, _, _) = scripted(&[("zigzag", 1, ZIGZAG), ("macd_colors", 1, MACD_COLORS)]);
    let defaults: Vec<(&str, String)> = defs::DEFS
        .iter()
        .map(|def| (def.name, (def.defaults)().to_string()))
        .collect();
    let specs: Vec<(&str, &str)> = defaults.iter().map(|(n, p)| (*n, p.as_str())).collect();
    let (mut m1, _) = engine(&all[..HEAD], &specs);
    let zigzag = seat_as(&mut m1, ObjectId::new(), "zigzag", json!({"deviation": 1}));
    seat_as(&mut m1, ObjectId::new(), "macd_colors", json!({}));
    pass(&mut store, &[(1, &m1)], Instant::now());
    let instances = specs.len() + 2;

    let mut costs = Vec::with_capacity(REPLAYED * 5);
    for o in &all[HEAD..HEAD + REPLAYED] {
        for (bar, closed) in events(o) {
            if closed {
                m1.append_bar(bar);
            } else {
                m1.update_bar(bar);
            }
            let event = Event::Bars(vec![(bar, closed)]);
            let start = Instant::now();
            store.event(&key(), &event, m1.bars(), !m1.last_bar_is_closed());
            costs.push(start.elapsed());
        }
    }
    costs.sort();
    let at = |p: f64| costs[((costs.len() - 1) as f64 * p).round() as usize];
    let us = |d: Duration| format!("{:.1} µs", d.as_secs_f64() * 1e6);

    store.drain_changed();
    let next = all[HEAD + REPLAYED];
    live(&mut store, &mut m1, events(&next)[3].0, false);
    let zz = pushed(&mut store, zigzag);
    let lines = store
        .read(zigzag)
        .unwrap()
        .drawings
        .as_deref()
        .map_or(0, |d| d.matches("\"x1\"").count());

    let five = five_minute_days(30);
    let series = SubscriptionKey::new(crate::it("equity:SPY"), Timeframe::FiveMinute)
        .session(EquitySession::Regular);
    let mut pivots = Store::new(IndicatorHost::of(defs::DEFS));
    let (mut m5, ids) = engine(
        &five[..five.len() - 1],
        &[(
            "pivot_point_levels",
            r#"{"anchor": "daily", "daily_based": false}"#,
        )],
    );
    pass_on(&mut pivots, &series, &[(1, &m5)], Instant::now());
    pivots.drain_changed();
    live_on(&mut pivots, &mut m5, &series, five[five.len() - 1], false);
    let pp = pushed(&mut pivots, ids[0]);

    println!(
        "\nOne symbol's store: {instances} bindings (every built-in at its defaults, `zigzag.ts` at \
         deviation 1, `macd_colors.ts`) on {HEAD} seeded 1m bars, then {REPLAYED} bars replayed as \
         four ticks and a close each through `Store::event`.\n"
    );
    println!("| Measure | Value | Budget |\n|---|---|---|");
    println!(
        "| `Store::event` per event, p50 of {} | {} | |",
        costs.len(),
        us(at(0.5))
    );
    println!(
        "| `Store::event` per event, p99 | {} | ≤ 1 ms |",
        us(at(0.99))
    );
    println!(
        "| `zigzag.ts` push after a tick ({lines} lines): rows, frame bytes, drawings bytes | {} / {} / {} | ≤ 64 KB |",
        zz.0, zz.1, zz.2
    );
    println!(
        "| Pivot Points daily, 30 days of 5m ({} bars), push after a tick: rows, frame bytes, drawings bytes | {} / {} / {} | ≤ 64 KB |\n",
        five.len(),
        pp.0,
        pp.1,
        pp.2
    );
}

/// `indicators/write` of a 200-line custom (`zigzag.ts` and generated
/// helpers), each of 20 a new source, so each compiles, checks and stores.
#[test]
#[ignore = "release only, by hand"]
fn the_write_route() {
    const ZIGZAG: &str = include_str!("../../../taji-script/examples/zigzag.ts");
    let helpers = 200 - ZIGZAG.lines().count() - 1;
    let body: String = (0..helpers)
        .map(|k| format!("export function h{k}(x: number): number {{ return x * {k} + 1; }}\n"))
        .collect();
    let (customs, desk) = (
        taji_indicators_host::customs::Customs::default(),
        DeskId::new(),
    );
    let dir = tempfile::tempdir().expect("a temp desk dir");
    let mut took: Vec<Duration> = (0..20)
        .map(|i| {
            let source = format!("{ZIGZAG}{body}// write {i}\n");
            assert_eq!(source.lines().count(), 200);
            let start = Instant::now();
            let (_, stored) =
                crate::customs::write(&customs, desk, dir.path(), "bf", &source, None)
                    .unwrap_or_else(|r| panic!("{}", String::from_utf8_lossy(&r.body)));
            assert!(stored);
            start.elapsed()
        })
        .collect();
    took.sort();
    println!(
        "\n| `indicators/write`, 200 lines, p50 of 20 | {:.1} ms | 50 ms |\n",
        took[10].as_secs_f64() * 1e3
    );
}
