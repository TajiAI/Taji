//! A tick corpus (one RTH session of Alpaca SIP trades, in `$TAJI_TICKS`)
//! replayed through the store's own tick and close path, then held to a cold
//! recompute on the same closed bars; `#[ignore]`d. Run with `--ignored --nocapture
//! --test-threads=1` for the per-symbol counts.
//!
//! The corpus is a directory of `<SYMBOL>.parquet` files with columns `ts` (UTC ns,
//! i64), `price` (f64), `size` (i64), `id` (i64), `exchange` (str) and `conditions`
//! (list of str).

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use arrow::array::{Array, AsArray};
use arrow::datatypes::{Float64Type, Int64Type};
use rust_decimal::Decimal;

use super::tests::{engine, live_on, scripted, seat_as};
use super::*;

/// The SIP's informational prints no bar counts.
const NO_VOLUME: [&str; 3] = ["M", "Q", "9"];
const SAMPLE: [&str; 5] = ["SPY", "QQQ", "NVDA", "TSLA", "BRK.B"];
const CVD: &str = include_str!("../../../taji-script/examples/cvd.rs");
const ZIGZAG: &str = include_str!("../../../taji-script/examples/zigzag.rs");
const MACD_COLORS: &str = include_str!("../../../taji-script/examples/macd_colors.rs");

struct Trades {
    rows: usize,
    no_volume: usize,
    duplicates: usize,
    /// (UTC ns, price, size), the file's order.
    kept: Vec<(i64, f64, i64)>,
}

/// `path`'s trades, keyed on `(exchange, id)`, less the no-volume prints.
fn trades(path: &Path) -> Trades {
    let file = taji_trading::hub::listings::parquet(path)
        .unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    let col = |name: &str| {
        file.column_by_name(name)
            .unwrap_or_else(|| panic!("{}: no column {name}", path.display()))
    };
    for name in ["ts", "price", "size", "id", "exchange"] {
        assert_eq!(
            col(name).null_count(),
            0,
            "{}: a null {name}",
            path.display()
        );
    }
    let (ts, price, size, id) = (
        col("ts").as_primitive::<Int64Type>(),
        col("price").as_primitive::<Float64Type>(),
        col("size").as_primitive::<Int64Type>(),
        col("id").as_primitive::<Int64Type>(),
    );
    let (exchange, conditions) = (
        col("exchange").as_string::<i32>(),
        col("conditions").as_list::<i32>(),
    );
    let mut seen = HashSet::new();
    let mut out = Trades {
        rows: file.num_rows(),
        no_volume: 0,
        duplicates: 0,
        kept: Vec::with_capacity(file.num_rows()),
    };
    for (i, conds) in conditions.iter().enumerate() {
        let informational = conds.is_some_and(|c| {
            (c.as_string::<i32>().iter().flatten()).any(|c| NO_VOLUME.contains(&c))
        });
        if !seen.insert((exchange.value(i), id.value(i))) {
            out.duplicates += 1;
        } else if informational {
            out.no_volume += 1;
        } else {
            out.kept.push((ts.value(i), price.value(i), size.value(i)));
        }
    }
    assert!(
        out.kept.windows(2).all(|w| w[0].0 <= w[1].0),
        "{}: trades out of time order",
        path.display()
    );
    out
}

/// `bar` (a forming bar opening at `time`, else none) with one more trade.
fn fold(bar: Option<OHLCV>, time: i64, (price, size): (f64, i64)) -> OHLCV {
    let p = px::from_f64(price).expect("a finite price");
    let v = Decimal::from(size);
    match bar {
        Some(b) => OHLCV {
            high: b.high.max(p),
            low: b.low.min(p),
            close: p,
            volume: b.volume + v,
            ..b
        },
        None => OHLCV {
            time,
            open: p,
            high: p,
            low: p,
            close: p,
            volume: v,
            vwap: None,
            ..OHLCV::default()
        },
    }
}

/// What a store holds: a 1m pane with every built-in at its defaults, the
/// zigzag and a paint script, and a 5m pane with CVD reading the 1m pane's
/// bars as intrabars; then one pass.
struct Desk {
    store: Store,
    m1: ChartEngine,
    m5: ChartEngine,
    /// Instance name and binding, the 1m pane's first.
    ids: Vec<(String, ObjectId)>,
}

impl Desk {
    fn new(symbol: &str, bars_1m: &[OHLCV], bars_5m: &[OHLCV]) -> Self {
        let (store, _, _) = scripted(&[
            ("cvd", 1, CVD),
            ("zigzag", 1, ZIGZAG),
            ("macd_colors", 1, MACD_COLORS),
        ]);
        let defaults: Vec<(&str, String)> = defs::DEFS
            .iter()
            .map(|def| (def.name, (def.defaults)().to_string()))
            .collect();
        let specs: Vec<(&str, &str)> = defaults.iter().map(|(n, p)| (*n, p.as_str())).collect();
        let (mut m1, built_ins) = engine(bars_1m, &specs);
        let mut ids: Vec<(String, ObjectId)> = specs
            .iter()
            .zip(built_ins)
            .map(|(&(name, _), id)| (name.to_string(), id))
            .collect();
        // Zigzag's default 5% turns too rarely in one session of 1m bars to draw.
        for (name, params) in [
            ("zigzag", json!({"deviation": 0.2})),
            ("macd_colors", json!({})),
        ] {
            ids.push((name.into(), seat_as(&mut m1, ObjectId::new(), name, params)));
        }
        let (mut m5, _) = engine(bars_5m, &[]);
        ids.push((
            "cvd".into(),
            seat_as(&mut m5, ObjectId::new(), "cvd", json!({})),
        ));
        let mut desk = Self { store, m1, m5, ids };
        desk.pass(symbol);
        desk
    }

    fn pass(&mut self, symbol: &str) {
        let panes = [
            Pane {
                id: 1,
                series: series(symbol, Timeframe::OneMinute),
                engine: &self.m1,
                live: true,
            },
            Pane {
                id: 2,
                series: series(symbol, Timeframe::FiveMinute),
                engine: &self.m5,
                live: true,
            },
        ];
        self.store.pass(&panes, &[], Instant::now());
    }
}

fn series(symbol: &str, tf: Timeframe) -> SubscriptionKey {
    // The corpus is equities' trades, each file named by its ticker.
    SubscriptionKey::new(crate::it(&format!("equity:{symbol}")), tf).session(EquitySession::Regular)
}

/// One symbol's counts.
struct Run {
    symbol: String,
    trades: Trades,
    m1: usize,
    m5: usize,
    instances: usize,
    faulted: usize,
    columns: usize,
    /// Instance, column, first differing bar (UTC seconds; `None` a row-count
    /// or fault difference).
    mismatches: Vec<(String, String, Option<i64>)>,
}

/// `path`'s trades as ticks on the forming 1m and 5m bars, each bar closed
/// once the next trade opens another (the session's last at the end); then
/// every binding against a cold store's over the same closed bars.
fn replay(path: &Path) -> Run {
    let symbol = path.file_stem().unwrap().to_str().unwrap().to_string();
    let trades = trades(path);
    let (s1, s5) = (
        series(&symbol, Timeframe::OneMinute),
        series(&symbol, Timeframe::FiveMinute),
    );
    let mut warm = Desk::new(&symbol, &[], &[]);
    let (mut m1, mut m5): (Vec<OHLCV>, Vec<OHLCV>) = (Vec::new(), Vec::new());
    let (mut forming1, mut forming5): (Option<OHLCV>, Option<OHLCV>) = (None, None);
    for &(ts, price, size) in &trades.kept {
        let minute = ts.div_euclid(60_000_000_000) * 60;
        let five = minute - minute.rem_euclid(300);
        if let Some(bar) = forming1.filter(|b| b.time != minute) {
            live_on(&mut warm.store, &mut warm.m1, &s1, bar, true);
            m1.push(bar);
            forming1 = None;
            if let Some(bar) = forming5.filter(|b| b.time != five) {
                live_on(&mut warm.store, &mut warm.m5, &s5, bar, true);
                m5.push(bar);
                forming5 = None;
            }
        }
        let bar1 = fold(forming1, minute, (price, size));
        let bar5 = fold(forming5, five, (price, size));
        live_on(&mut warm.store, &mut warm.m1, &s1, bar1, false);
        live_on(&mut warm.store, &mut warm.m5, &s5, bar5, false);
        (forming1, forming5) = (Some(bar1), Some(bar5));
    }
    for (bar, engine, series, bars) in [
        (forming1, &mut warm.m1, &s1, &mut m1),
        (forming5, &mut warm.m5, &s5, &mut m5),
    ] {
        let bar = bar.expect("a session's trades");
        live_on(&mut warm.store, engine, series, bar, true);
        bars.push(bar);
    }
    assert_eq!(warm.m1.bars(), m1.as_slice());
    assert_eq!(warm.m5.bars(), m5.as_slice());

    let cold = Desk::new(&symbol, &m1, &m5);
    let mut run = Run {
        symbol,
        trades,
        m1: m1.len(),
        m5: m5.len(),
        instances: warm.ids.len(),
        faulted: 0,
        columns: 0,
        mismatches: Vec::new(),
    };
    for ((name, w), (_, c)) in warm.ids.iter().zip(&cold.ids) {
        let (got, want) = (warm.store.read(*w).unwrap(), cold.store.read(*c).unwrap());
        let mut differs =
            |column: String, at: Option<i64>| run.mismatches.push((name.clone(), column, at));
        if got.fault != want.fault {
            differs(format!("fault {:?} vs {:?}", got.fault, want.fault), None);
            continue;
        }
        run.faulted += usize::from(want.fault.is_some());
        if got.times != want.times || got.forming || want.forming {
            let at = got
                .times
                .iter()
                .zip(want.times)
                .find(|(g, w)| g != w)
                .map(|(g, _)| *g);
            differs("times".into(), at);
            continue;
        }
        let names = want.look.outputs.iter().map(|o| o.name.clone());
        let named = names
            .chain((0..want.paints.len()).map(|k| format!("paint {k}")))
            .zip(
                got.columns
                    .iter()
                    .chain(&got.paints)
                    .zip(want.columns.iter().chain(&want.paints)),
            );
        let mut columns = 0;
        for (column, (g, w)) in named {
            columns += 1;
            // Bit for bit where both are values; NaN on both sides, whatever its payload.
            let first = g
                .iter()
                .zip(*w)
                .position(|(g, w)| g.to_bits() != w.to_bits() && !(g.is_nan() && w.is_nan()));
            if let Some(i) = first {
                differs(column, Some(want.times[i]));
            }
        }
        if got.drawings.is_some() || want.drawings.is_some() {
            columns += 1;
            if got.drawings != want.drawings {
                differs("drawings".into(), None);
            }
        }
        run.columns += columns;
    }
    // Each script compares something: a leg drawn, a sum over intrabars, a slot painted.
    let read = |name: &str| {
        let (_, id) = cold.ids.iter().find(|(n, _)| n == name).expect("seated");
        cold.store.read(*id).unwrap()
    };
    let zigzag = read("zigzag").drawings.clone();
    assert!(
        zigzag.is_some_and(|d| d.contains("\"x1\"")),
        "{}: zigzag drew no leg",
        run.symbol
    );
    let cvd = read("cvd");
    let close = cvd.look.outputs.iter().position(|o| o.name == "cvd.close");
    assert!(
        close.is_some_and(|k| cvd.columns[k].iter().any(|v| v.is_finite())),
        "{}: cvd summed no intrabars",
        run.symbol
    );
    assert!(
        read("macd_colors").paints[0].iter().any(|s| !s.is_nan()),
        "{}: macd_colors painted nothing",
        run.symbol
    );
    run
}

/// Every symbol's session replayed as ticks equals a cold
/// recompute at the close, every served column bit for bit, na mask
/// included. `TAJI_TICKS_ALL=1` replays every file in `$TAJI_TICKS`, else
/// [`SAMPLE`].
#[test]
#[ignore = "reads $TAJI_TICKS"]
fn ticks_equal_a_recompute() {
    let dir = PathBuf::from(
        std::env::var("TAJI_TICKS").expect("TAJI_TICKS: the tick corpus's directory"),
    );
    let mut paths: Vec<PathBuf> = if std::env::var("TAJI_TICKS_ALL").as_deref() == Ok("1") {
        std::fs::read_dir(&dir)
            .unwrap_or_else(|e| panic!("{}: {e}", dir.display()))
            .map(|e| e.unwrap().path())
            .filter(|p| p.extension().is_some_and(|x| x == "parquet"))
            .collect()
    } else {
        SAMPLE
            .iter()
            .map(|s| dir.join(format!("{s}.parquet")))
            .collect()
    };
    println!(
        "symbol | trades | no-volume | duplicates | ticks fed | 1m bars | 5m bars | instances | faulted | columns compared | mismatches | seconds"
    );
    // A symbol per worker, largest first: one at a time, the 50 take four
    // hours on a debug build.
    paths.sort_by_key(|p| std::cmp::Reverse(std::fs::metadata(p).map_or(0, |m| m.len())));
    let (next, failed) = (AtomicUsize::new(0), Mutex::new(Vec::new()));
    let workers = 4;
    std::thread::scope(|s| {
        for _ in 0..workers.min(paths.len()) {
            s.spawn(|| {
                while let Some(path) = paths.get(next.fetch_add(1, Ordering::Relaxed)) {
                    let started = Instant::now();
                    let run = replay(path);
                    let t = &run.trades;
                    let mut lines = vec![format!(
                        "{} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {}",
                        run.symbol,
                        t.rows,
                        t.no_volume,
                        t.duplicates,
                        t.kept.len(),
                        run.m1,
                        run.m5,
                        run.instances,
                        run.faulted,
                        run.columns,
                        run.mismatches.len(),
                        started.elapsed().as_secs()
                    )];
                    for (instance, column, at) in &run.mismatches {
                        let at = at.map_or("-".into(), |t| t.to_string());
                        lines.push(format!(
                            "  {} {instance} {column} first at {at}",
                            run.symbol
                        ));
                        failed
                            .lock()
                            .unwrap()
                            .push(format!("{} {instance} {column}", run.symbol));
                    }
                    println!("{}", lines.join("\n"));
                }
            });
        }
    });
    let failed = failed.into_inner().unwrap();
    assert!(failed.is_empty(), "{failed:?}");
}
