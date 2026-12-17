//! The heatmap's history off the flow store: `plugins/taji-orderflow` laid under
//! `TAJI_PLUGINS` on a kernel whose `flow.db` holds two recorded runs of
//! `crypto:BTC/USD`'s book with a gap between, read by `get/taji-orderflow.depth`
//! at `every=60`: a column for each minute of each run, none in the gap.

use std::process::Command;

use arrow::array::Int64Array;
use rust_decimal::Decimal;
use serde_json::Value;
use taji_brokerage::reference::depth;
use taji_brokerage::{DataProduct, ProviderId};
use taji_trading::hub::flow::KEY_EVERY_MS;
use taji_trading::hub::flow::codec::Body;
use taji_trading::hub::flow::db::{Flow, Origin, Run, Segment};
use taji_trading::hub::flow::fold::{Book, roll};

use super::*;

const SYMBOL: &str = "crypto:BTC/USD";
const MIN: i64 = 60_000;
/// 2026-12-04 20:00Z, two hours before [`CLOCK`].
const T0: i64 = 1_796_414_400_000;
/// The runs, `[start, end)` ms: half an hour, a quarter-hour gap, half an hour.
const RUNS: [(i64, i64); 2] = [(T0, T0 + 30 * MIN), (T0 + 45 * MIN, T0 + 75 * MIN)];

/// `plugins/taji-orderflow` built (its own workspace) and laid in `dir/taji-orderflow`.
fn orderflow(dir: &Path) {
    let code = Path::new(env!("TAJI_CHECKOUT")).join("plugins/taji-orderflow");
    let built = Command::new(env!("CARGO"))
        .args([
            "build",
            "--locked",
            "--message-format=json-render-diagnostics",
        ])
        .current_dir(&code)
        .output()
        .unwrap();
    assert!(
        built.status.success(),
        "{}",
        String::from_utf8_lossy(&built.stderr)
    );
    let program = (String::from_utf8_lossy(&built.stdout).lines())
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .find(|line| {
            line["reason"] == "compiler-artifact" && line["target"]["name"] == "taji-orderflow"
        })
        .and_then(|line| line["executable"].as_str().map(PathBuf::from))
        .expect("taji-orderflow's program among the artifacts");
    let laid = dir.join("taji-orderflow");
    std::fs::create_dir_all(&laid).unwrap();
    for name in ["taji-plugin.toml", "SKILL.md", "indicators"] {
        taji::paths::copy_tree(&code.join(name), &laid.join(name)).unwrap();
    }
    taji::paths::copy_tree(&program, &laid.join(program.file_name().unwrap())).unwrap();
}

/// The whole book at `t` ms on the `depth` schema: ten bids 99.80 to 100.25 and ten asks 100.35 to
/// 100.80, 5 cents apart, sizes moving each second.
fn book_at(t: i64) -> arrow::record_batch::RecordBatch {
    let s = t / 1000;
    let rows: Vec<depth::Row> = (9_980..=10_080)
        .step_by(5)
        .filter(|cents| *cents != 10_030)
        .map(|cents: i64| depth::Row {
            symbol: SYMBOL.into(),
            ts_event: t * 1_000_000,
            ts_init: t * 1_000_000,
            side: Some(if cents < 10_030 { "bid" } else { "ask" }.into()),
            price: Some(Decimal::new(cents, 2)),
            size: Some(Decimal::from(1 + (s + cents) % 7)),
            ..Default::default()
        })
        .collect();
    depth::to_batch(&rows).unwrap()
}

/// `RUNS` sealed into `store`'s `flow.db` as the recorder seals a run: by the minute, its
/// 100 ms rows with their 1 s and 15 s rolls, a keyframe at its start and each
/// `KEY_EVERY_MS` minute; then the hour tiers rolled.
fn seed(store: &Path) {
    std::fs::create_dir_all(store).unwrap();
    let flow = Flow::open(store).unwrap();
    let item = taji_brokerage::read::parse_item(SYMBOL).unwrap();
    let ds = flow.dataset(DataProduct::Depth, &item).unwrap();
    let run = Run {
        provider: ProviderId::register("coinbase").unwrap(),
        origin: Origin::Recorded,
        pull: None,
    };
    for (start, end) in RUNS {
        let mut book = Book::new();
        let mut m = start;
        while m < end {
            let mut segments = Vec::new();
            if m == start || m % KEY_EVERY_MS == 0 {
                book.take(&book_at(m)).unwrap();
                segments.push(Segment {
                    tier_ms: 0,
                    from_ms: m,
                    to_ms: m,
                    body: Body::Key(book.standing(m)),
                });
            }
            let mut rows = Vec::new();
            for t in (m..m + MIN).step_by(1000) {
                book.take(&book_at(t)).unwrap();
                rows.extend(book.close(t));
            }
            for (tier_ms, body) in [
                (100, rows.clone()),
                (1_000, roll(&rows, 1_000)),
                (15_000, roll(&rows, 15_000)),
            ] {
                segments.push(Segment {
                    tier_ms,
                    from_ms: m,
                    to_ms: m + MIN,
                    body: Body::Book(body),
                });
            }
            flow.seal(ds, &run, &segments).unwrap();
            m += MIN;
        }
    }
    flow.roll(T0 + 2 * 3_600_000).unwrap();
}

/// The heatmap at `every=60` over 19:30Z to 21:45Z answers a column for each minute of
/// each recorded run, stamped at its start, and none in the gap or outside the runs.
#[test]
fn a_heatmap_read_at_every_60_has_columns_on_both_sides_of_a_gap_and_none_inside() {
    let root = tempfile::tempdir().unwrap();
    let plugins = root.path().join("plugins");
    orderflow(&plugins);
    seed(&root.path().join("store"));
    let kernel = boot_with(root, |command| {
        command.env("TAJI_PLUGINS", &plugins);
        // A Windows runner has no isolation to start a process plugin in.
        #[cfg(windows)]
        command.env("TAJI_UNSANDBOXED", "1");
    });

    let (from, to) = ((T0 - 30 * MIN) / 1000, (T0 + 105 * MIN) / 1000);
    let minutes: Vec<i64> = (RUNS.iter())
        .flat_map(|&(start, end)| (start / 1000..end / 1000).step_by(60))
        .collect();
    for row in ["", "&row=1"] {
        let path =
            format!("/get/taji-orderflow.depth?symbols={SYMBOL}&from={from}&to={to}&every=60{row}");
        let (code, body) = kernel.ask("GET", &path, "").expect("the heatmap answers");
        assert_eq!(code, 200, "{path}: {}", String::from_utf8_lossy(&body));
        let reader = arrow::ipc::reader::StreamReader::try_new(body.as_slice(), None).unwrap();
        let mut columns = Vec::new();
        for batch in reader {
            let batch = batch.unwrap();
            let stamps = (batch.column_by_name("ts_utc").unwrap().as_any())
                .downcast_ref::<Int64Array>()
                .unwrap();
            columns.extend(stamps.values().iter().copied());
        }
        assert_eq!(columns, minutes, "{path}");
    }
}
