//! The lane's performance table (M7i decisions 11 to 13), run by hand:
//! `cargo test --release -p taji-script --lib perf -- --ignored --nocapture`. Each shape runs in the kernel's
//! lane with fuel on, held to M6's budgets: a 20,480-bar history within 40 ms, alone and on each of ten
//! threads at once, and a 50-symbol event within 1 ms at p99.

use std::process::Command;
use std::sync::Barrier;
use std::time::{Duration, Instant};

use serde_json::Value;
use taji_indicators::stream::Bar;

use crate::wasm::{CHUNK, fuel_used};
use crate::{BAR_FUEL, DefId, InstanceId, Lane, STEP_FUEL, fixture};

/// The heavy and light shapes draw nothing; `zigzag.rs` calls `d.drawings()`, so each instance keeps the bar-time ring.
const SHAPES: [(&str, &str); 3] = [
    ("perf_heavy.rs", include_str!("../examples/perf_heavy.rs")),
    ("perf_light.rs", include_str!("../examples/perf_light.rs")),
    ("zigzag.rs", include_str!("../examples/zigzag.rs")),
];
const SYMBOLS: usize = 50;
const HEAD: usize = 824;
const LONG: usize = 20_480;
/// Single-thread histories, each timed and held to the budget.
const RUNS: usize = 3;
const THREADS: usize = 10;
const INSTANCES: usize = 5_000;
const HISTORY: Duration = Duration::from_millis(40);
const EVENT: Duration = Duration::from_millis(1);
const RSS_GROWTH_KB: u64 = 16 << 10;

/// This process's `ps` field in KB: `rss` or `vsz`.
fn ps(field: &str) -> u64 {
    let out = Command::new("ps")
        .args([
            "-o",
            &format!("{field}="),
            "-p",
            &std::process::id().to_string(),
        ])
        .output()
        .expect("ps");
    String::from_utf8_lossy(&out.stdout)
        .trim()
        .parse()
        .expect("a size in KB")
}

fn scaled(bars: &[Bar], k: usize) -> Vec<Bar> {
    let f = 1.0 + k as f64 / 100.0;
    bars.iter()
        .map(|b| Bar {
            open: b.open * f,
            high: b.high * f,
            low: b.low * f,
            close: b.close * f,
            ..*b
        })
        .collect()
}

/// Open; open and high; open, high and low; the full bar; then its close.
fn events(b: &Bar) -> [(Bar, bool); 5] {
    let tick = |high: f64, low: f64, close: f64, part: f64| Bar {
        high,
        low,
        close,
        volume: b.volume * part,
        ..*b
    };
    [
        (tick(b.open, b.open, b.open, 0.25), false),
        (tick(b.high, b.open, b.high, 0.5), false),
        (tick(b.high, b.low, b.low, 0.75), false),
        (*b, false),
        (*b, true),
    ]
}

fn percentile<T: Copy>(sorted: &[T], p: f64) -> T {
    sorted[((sorted.len() - 1) as f64 * p).round() as usize]
}

/// `fixture()` repeated end to end, 20,480 bars.
fn long() -> Vec<Bar> {
    let base = fixture();
    let span = base[base.len() - 1].time - base[0].time + base[0].span;
    let long: Vec<Bar> = (0..)
        .flat_map(|r| {
            base.iter().map(move |b| Bar {
                time: b.time + r * span,
                ..*b
            })
        })
        .take(LONG)
        .collect();
    assert_eq!(long.len(), LONG);
    long
}

/// One shape's figures.
struct Shape {
    file: &'static str,
    /// A fresh instance's history over [`LONG`] bars, [`RUNS`] times, sorted.
    alone: Vec<Duration>,
    fuel_a_bar: f64,
    /// One history per thread, [`THREADS`] at once, sorted.
    threads: Vec<Duration>,
    /// Each 50-symbol event, sorted.
    costs: Vec<Duration>,
    /// Each 50-symbol event's fuel, sorted.
    event_fuel: Vec<u64>,
    /// The most fuel one symbol's step used.
    step_fuel: u64,
    replay_growth: u64,
    /// RSS per instance after its setup, in KB.
    rss_setup: f64,
    /// RSS per instance after its chunked history, in KB.
    rss_history: f64,
    /// Address space per instance, in KB.
    vsz: f64,
    /// Address space of [`INSTANCES`] instances, in KB.
    vsz_all: u64,
}

impl Shape {
    fn measure(lane: &Lane, file: &'static str, source: &str, long: &[Bar]) -> Shape {
        let def = lane.compile(source).expect("the example compiles").def;
        let (alone, fuel_a_bar) = alone(lane, def, long);
        let threads = threads(lane, def, long);
        let (costs, event_fuel, step_fuel, replay_growth) = live(lane, def);
        let (rss_setup, rss_history, vsz, vsz_all) = memory(lane, def, long);
        Shape {
            file,
            alone,
            fuel_a_bar,
            threads,
            costs,
            event_fuel,
            step_fuel,
            replay_growth,
            rss_setup,
            rss_history,
            vsz,
            vsz_all,
        }
    }

    fn alone_median(&self) -> Duration {
        percentile(&self.alone, 0.5)
    }

    fn threads_median(&self) -> Duration {
        percentile(&self.threads, 0.5)
    }
}

/// [`RUNS`] histories, each on a fresh instance; the fuel a bar of the last.
fn alone(lane: &Lane, def: DefId, long: &[Bar]) -> (Vec<Duration>, f64) {
    let mut fuel = 0;
    let mut took: Vec<Duration> = (0..RUNS)
        .map(|_| {
            let id = lane.instance(def, &Value::Null).expect("an instance");
            let before = fuel_used();
            let start = Instant::now();
            lane.history(id, long, &[], false).expect("history");
            let took = start.elapsed();
            fuel = fuel_used() - before;
            lane.drop_instance(id);
            took
        })
        .collect();
    took.sort();
    (took, fuel as f64 / long.len() as f64)
}

/// [`THREADS`] threads, each its own instance's history, started together.
fn threads(lane: &Lane, def: DefId, long: &[Bar]) -> Vec<Duration> {
    let barrier = Barrier::new(THREADS);
    let mut took: Vec<Duration> = std::thread::scope(|s| {
        let running: Vec<_> = (0..THREADS)
            .map(|_| {
                s.spawn(|| {
                    let id = lane.instance(def, &Value::Null).expect("an instance");
                    barrier.wait();
                    let start = Instant::now();
                    lane.history(id, long, &[], false).expect("history");
                    let took = start.elapsed();
                    lane.drop_instance(id);
                    took
                })
            })
            .collect();
        running
            .into_iter()
            .map(|t| t.join().expect("a history thread"))
            .collect()
    });
    took.sort();
    took
}

/// [`SYMBOLS`] instances, `fixture()` scaled by 1 + k/100, each a history over [`HEAD`] bars, then the rest
/// replayed as four ticks and a close each: every 50-symbol event's time and fuel, the most fuel one symbol's
/// step used, and the RSS it grew.
fn live(lane: &Lane, def: DefId) -> (Vec<Duration>, Vec<u64>, u64, u64) {
    let base = fixture();
    let symbols: Vec<(Vec<Bar>, InstanceId)> = (0..SYMBOLS)
        .map(|k| {
            let bars = scaled(base, k);
            let id = lane.instance(def, &Value::Null).expect("an instance");
            lane.history(id, &bars[..HEAD], &[], false)
                .expect("history");
            (bars, id)
        })
        .collect();
    let rss_before = ps("rss");
    let replayed = (base.len() - HEAD) * 5;
    let (mut costs, mut fuel) = (Vec::with_capacity(replayed), Vec::with_capacity(replayed));
    let mut steps = vec![0; SYMBOLS];
    let mut step_most = 0;
    for i in HEAD..base.len() {
        for e in 0..5 {
            let before = fuel_used();
            let start = Instant::now();
            for ((bars, id), step) in symbols.iter().zip(&mut steps) {
                let (bar, closed) = events(&bars[i])[e];
                let before = fuel_used();
                lane.step(*id, &bar, &[], closed).expect("a step");
                *step = fuel_used() - before;
            }
            costs.push(start.elapsed());
            fuel.push(fuel_used() - before);
            step_most = steps.iter().copied().fold(step_most, u64::max);
        }
    }
    let growth = ps("rss").saturating_sub(rss_before);
    for (_, id) in symbols {
        lane.drop_instance(id);
    }
    costs.sort();
    fuel.sort_unstable();
    (costs, fuel, step_most, growth)
}

/// [`INSTANCES`] instances: RSS per instance after setup and after each ran its chunked history (on
/// [`THREADS`] threads), the address space per instance, and the address space of them all.
fn memory(lane: &Lane, def: DefId, long: &[Bar]) -> (f64, f64, f64, u64) {
    let (rss0, vsz0) = (ps("rss"), ps("vsz"));
    let ids: Vec<InstanceId> = (0..INSTANCES)
        .map(|_| lane.instance(def, &Value::Null).expect("an instance"))
        .collect();
    let (rss1, vsz1) = (ps("rss"), ps("vsz"));
    std::thread::scope(|s| {
        for share in ids.chunks(INSTANCES.div_ceil(THREADS)) {
            s.spawn(move || {
                for &id in share {
                    lane.history(id, long, &[], false).expect("history");
                }
            });
        }
    });
    let rss2 = ps("rss");
    for id in ids {
        lane.drop_instance(id);
    }
    let each = |kb: u64| kb as f64 / INSTANCES as f64;
    let vsz_all = vsz1.saturating_sub(vsz0);
    (
        each(rss1.saturating_sub(rss0)),
        each(rss2.saturating_sub(rss0)),
        each(vsz_all),
        vsz_all,
    )
}

#[test]
#[ignore = "release only, by hand"]
fn the_performance_table() {
    let lane = Lane::start();
    let long = long();
    let shapes: Vec<Shape> = SHAPES
        .iter()
        .map(|(file, source)| Shape::measure(&lane, file, source, &long))
        .collect();

    let us = |d: Duration| format!("{:.1} µs", d.as_secs_f64() * 1e6);
    let ms = |d: Duration| format!("{:.2} ms", d.as_secs_f64() * 1e3);
    let kb = |k: f64| format!("{k:.1} KB");
    let mb = |k: u64| format!("{:.1} MB", k as f64 / 1024.0);
    let row = |measure: &str, budget: &str, cell: &dyn Fn(&Shape) -> String| {
        let cells: Vec<String> = shapes.iter().map(cell).collect();
        println!("| {measure} | {} | {budget} |", cells.join(" | "));
    };
    let events = shapes[0].costs.len();
    println!(
        "\nThe kernel's lane, fuel on, one instance per symbol. History: {LONG} bars, `fixture()` end to end, \
         in chunks of {CHUNK}. Live: {SYMBOLS} symbols, `fixture()` scaled by 1 + k/100, each a history over \
         {HEAD} bars, then the last {} replayed as four ticks and a close each ({events} events). Memory: \
         {INSTANCES} instances. The Store's per-event work is `taji`'s `indicators::perf`.\n",
        fixture().len() - HEAD,
    );
    let files: Vec<String> = shapes.iter().map(|s| format!("`{}`", s.file)).collect();
    println!(
        "| Measure | {} | Budget |\n|---|{}---|",
        files.join(" | "),
        "---|".repeat(shapes.len())
    );
    row(
        &format!("History, 1 thread: median, worst of {RUNS}"),
        "≤ 40 ms each",
        &|s| format!("{}, {}", ms(s.alone_median()), ms(s.alone[RUNS - 1])),
    );
    row(
        &format!("History on each of {THREADS} threads at once: median, worst"),
        "≤ 40 ms each",
        &|s| format!("{}, {}", ms(s.threads_median()), ms(s.threads[THREADS - 1])),
    );
    row("10-to-1 thread ratio (medians)", "", &|s| {
        format!(
            "{:.2}×",
            s.threads_median().as_secs_f64() / s.alone_median().as_secs_f64()
        )
    });
    row("History fuel a bar", &format!("{BAR_FUEL}"), &|s| {
        format!("{:.0}", s.fuel_a_bar)
    });
    row(&format!("{SYMBOLS}-symbol event, p50"), "", &|s| {
        us(percentile(&s.costs, 0.5))
    });
    row(&format!("{SYMBOLS}-symbol event, p99"), "≤ 1 ms", &|s| {
        us(percentile(&s.costs, 0.99))
    });
    row(&format!("{SYMBOLS}-symbol event, worst"), "", &|s| {
        us(s.costs[events - 1])
    });
    row(
        "Event fuel: median, most; one symbol's step, most",
        &format!("{STEP_FUEL} a step"),
        &|s| {
            format!(
                "{}, {}; {}",
                percentile(&s.event_fuel, 0.5),
                s.event_fuel[events - 1],
                s.step_fuel
            )
        },
    );
    row("RSS growth over the replay", "≤ 16 MB", &|s| {
        mb(s.replay_growth)
    });
    row("RSS per instance after setup", "", &|s| kb(s.rss_setup));
    row(
        &format!("RSS per instance after a chunked {LONG}-bar history"),
        "",
        &|s| kb(s.rss_history),
    );
    row(
        &format!("Address space of {INSTANCES} instances: in all, each"),
        "",
        &|s| format!("{}, {}", mb(s.vsz_all), kb(s.vsz)),
    );
    println!();

    for s in &shapes {
        for took in s.alone.iter().chain(&s.threads) {
            assert!(*took <= HISTORY, "{}: a history took {}", s.file, ms(*took));
        }
        let p99 = percentile(&s.costs, 0.99);
        assert!(p99 <= EVENT, "{}: event p99 {}", s.file, us(p99));
        assert!(
            s.replay_growth <= RSS_GROWTH_KB,
            "{}: RSS grew {}",
            s.file,
            mb(s.replay_growth)
        );
    }
}
