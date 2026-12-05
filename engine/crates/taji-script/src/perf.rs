//! The one performance table,
//! run by hand: `cargo test --release -p taji-script --lib perf -- --ignored --nocapture`.

use std::process::Command;
use std::time::{Duration, Instant};

use serde_json::Value;
use taji_indicators::defs::{self, Def};
use taji_indicators::stream::{Bar, Step};

use crate::{Lane, fixture};

const SYMBOLS: usize = 50;
const HEAD: usize = 824;
const NATIVE: [&str; 6] = ["ema", "rsi", "macd", "vwap", "ichimoku", "parabolic_sar"];
const SCRIPTS: [(&str, &str); 3] = [
    ("rsi.ts", include_str!("../examples/rsi.ts")),
    (
        "rsi_ma_cross.ts",
        include_str!("../examples/rsi_ma_cross.ts"),
    ),
    ("heavy.ts", include_str!("../examples/heavy.ts")),
];
const TICK_P99: Duration = Duration::from_millis(1);
const HISTORY_20K: Duration = Duration::from_millis(40);
const RSS_GROWTH_KB: u64 = 16 << 10;

fn rss_kb() -> u64 {
    let out = Command::new("ps")
        .args(["-o", "rss=", "-p", &std::process::id().to_string()])
        .output()
        .expect("ps");
    String::from_utf8_lossy(&out.stdout)
        .trim()
        .parse()
        .expect("an RSS in KB")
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

struct Symbol {
    bars: Vec<Bar>,
    native: Vec<(&'static Def, Box<dyn Step>)>,
    scripts: Vec<crate::InstanceId>,
}

fn percentile(sorted: &[Duration], p: f64) -> Duration {
    sorted[((sorted.len() - 1) as f64 * p).round() as usize]
}

#[test]
#[ignore = "release only, by hand"]
fn the_performance_table() {
    let lane = Lane::start();
    let base = fixture();
    let defs: Vec<_> = SCRIPTS
        .iter()
        .map(|(file, src)| lane.compile(file, src).expect("the example compiles").def)
        .collect();

    let mut symbols: Vec<Symbol> = (0..SYMBOLS)
        .map(|k| {
            let bars = scaled(base, k);
            let native = NATIVE
                .iter()
                .map(|name| {
                    let def = defs::by_name(name).expect("a built-in");
                    let params = (def.defaults)();
                    let mut step = (def.make)(&params).expect("defaults stream");
                    for b in &bars[..HEAD] {
                        step.next(b, def.source.of(b));
                        step.commit();
                    }
                    (def, step)
                })
                .collect();
            let scripts = defs
                .iter()
                .map(|&def| {
                    let id = lane.instance(def, &Value::Null).expect("an instance");
                    lane.history(id, &bars[..HEAD], &[], false)
                        .expect("history");
                    id
                })
                .collect();
            Symbol {
                bars,
                native,
                scripts,
            }
        })
        .collect();

    let rss_before = rss_kb();
    let mut costs = Vec::with_capacity((base.len() - HEAD) * 5 * SYMBOLS);
    for i in HEAD..base.len() {
        for e in 0..5 {
            for s in &mut symbols {
                let (bar, closed) = events(&s.bars[i])[e];
                let start = Instant::now();
                for (def, step) in &mut s.native {
                    step.restore();
                    step.next(&bar, def.source.of(&bar));
                    if closed {
                        step.commit();
                    }
                }
                for &id in &s.scripts {
                    lane.step(id, &bar, &[], closed).expect("a step");
                }
                costs.push(start.elapsed());
            }
        }
    }
    let rss_after = rss_kb();
    costs.sort();
    let (p50, p99) = (percentile(&costs, 0.50), percentile(&costs, 0.99));

    let span = base[base.len() - 1].time - base[0].time + base[0].span;
    let long: Vec<Bar> = (0..20)
        .flat_map(|r| {
            base.iter().map(move |b| Bar {
                time: b.time + r * span,
                ..*b
            })
        })
        .collect();
    let histories: Vec<Duration> = defs
        .iter()
        .map(|&def| {
            let id = lane.instance(def, &Value::Null).expect("an instance");
            let start = Instant::now();
            lane.history(id, &long, &[], false).expect("history");
            let took = start.elapsed();
            lane.drop_instance(id);
            took
        })
        .collect();

    let growth = rss_after.saturating_sub(rss_before);
    let us = |d: Duration| format!("{:.1} µs", d.as_secs_f64() * 1e6);
    let ms = |d: Duration| format!("{:.1} ms", d.as_secs_f64() * 1e3);
    let mb = |kb: u64| format!("{:.1} MB", kb as f64 / 1024.0);
    println!(
        "\n{SYMBOLS} symbols × ({}; {}) on one lane, `fixture()` scaled by 1 + k/100: history over \
         {HEAD} bars, then the last {} replayed as four ticks and a close each. The Store's per-event \
         work is `taji`'s `indicators::perf`.\n",
        NATIVE.join(", ").replace("vwap", "vwap with bands"),
        SCRIPTS.map(|(f, _)| f).join(", "),
        base.len() - HEAD
    );
    println!("| Measure | Value | Budget |\n|---|---|---|");
    println!(
        "| Per event per symbol (9 instances), p50 of {} | {} | |",
        costs.len(),
        us(p50)
    );
    println!("| Per event per symbol, p99 | {} | ≤ 1 ms |", us(p99));
    for ((file, _), took) in SCRIPTS.iter().zip(&histories) {
        println!(
            "| `{file}` history, {} bars | {} | ≤ 40 ms |",
            long.len(),
            ms(*took)
        );
    }
    println!(
        "| RSS before / after the replay | {} / {} | |",
        mb(rss_before),
        mb(rss_after)
    );
    println!("| RSS growth | {} | ≤ 16 MB |\n", mb(growth));

    assert!(p99 <= TICK_P99, "per-event p99 {}", us(p99));
    for ((file, _), took) in SCRIPTS.iter().zip(&histories) {
        assert!(*took <= HISTORY_20K, "{file} 20k history {}", ms(*took));
    }
    assert!(growth <= RSS_GROWTH_KB, "RSS grew {}", mb(growth));
}
