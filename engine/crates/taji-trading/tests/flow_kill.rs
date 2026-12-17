//! A writer killed with SIGKILL loses its open minute and nothing sealed: the child seals
//! `SEALED` minutes of `flow.db` through `Flow::seal`, holds one more unsealed, and is killed.

use std::io::{BufRead, BufReader};
use std::path::Path;
use std::process::{Command, Stdio};

use taji_brokerage::read::parse_item;
use taji_brokerage::{DataProduct, ProviderId};
use taji_trading::hub::flow::codec::{Body, Delta};
use taji_trading::hub::flow::db::{Flow, Origin, Run, Segment};

const MIN: i64 = 60_000;
/// 2025-12-06 00:00 UTC.
const T0: i64 = 1_764_979_200_000;
const SEALED: i64 = 5;
const CHILD: &str = "TAJI_FLOW_KILL_ROOT";
const READY: &str = "ready";

fn delta(ts_ms: i64, size: i128) -> Delta {
    Delta {
        ts_ms,
        bid: true,
        price: 100,
        size,
        peak: size,
        count: None,
    }
}

/// The minute at `from`: a 100 ms and a 1 s segment.
fn minute(from: i64) -> Vec<Segment> {
    let rows: Vec<Delta> = (0..60)
        .map(|i| delta(from + i * 1_000, 1 + i128::from(i)))
        .collect();
    [100, 1_000]
        .map(|tier_ms| Segment {
            tier_ms,
            from_ms: from,
            to_ms: from + MIN,
            body: Body::Book(rows.clone()),
        })
        .into()
}

fn run() -> Run {
    Run {
        provider: ProviderId::register("coinbase").unwrap(),
        origin: Origin::Recorded,
        pull: None,
    }
}

fn dataset(flow: &Flow) -> i64 {
    flow.dataset(DataProduct::Depth, &parse_item("crypto:BTC/USD").unwrap())
        .unwrap()
}

/// Seals `SEALED` minutes, builds the next and never seals it, says `ready`, and waits to be killed.
fn child(root: &Path) -> ! {
    let flow = Flow::open(root).unwrap();
    let ds = dataset(&flow);
    for i in 0..SEALED {
        flow.seal(ds, &run(), &minute(T0 + i * MIN)).unwrap();
    }
    let open = minute(T0 + SEALED * MIN);
    println!("{READY}");
    let _held = std::hint::black_box(open);
    loop {
        std::thread::park();
    }
}

#[test]
fn heavy_a_killed_writer_loses_only_its_open_minute() {
    if let Ok(root) = std::env::var(CHILD) {
        child(Path::new(&root));
    }
    let dir = tempfile::tempdir().unwrap();
    let mut kid = Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "heavy_a_killed_writer_loses_only_its_open_minute",
            "--nocapture",
        ])
        .env(CHILD, dir.path())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let out = kid.stdout.take().unwrap();
    let said = BufReader::new(out)
        .lines()
        .map_while(Result::ok)
        .any(|l| l == READY);
    // `Child::kill` is SIGKILL on unix.
    kid.kill().unwrap();
    let status = kid.wait().unwrap();
    assert!(said, "the child never said {READY}: {status}");
    #[cfg(unix)]
    assert_eq!(
        std::os::unix::process::ExitStatusExt::signal(&status),
        Some(9)
    );

    let flow = Flow::open(dir.path()).unwrap();
    let ds = dataset(&flow);
    let end = T0 + (SEALED + 1) * MIN;
    let spans = flow.covered(ds, T0, end).unwrap();
    assert_eq!(spans.len(), 1, "{spans:?}");
    assert_eq!((spans[0].from_ms, spans[0].to_ms), (T0, T0 + SEALED * MIN));
    for tier in [100, 1_000] {
        let read = flow.segments(ds, tier, T0, end, None).unwrap();
        assert_eq!(read.len(), SEALED as usize, "tier {tier}");
        for (i, (span, body)) in read.iter().enumerate() {
            let from = T0 + i as i64 * MIN;
            assert_eq!((span.from_ms, span.to_ms), (from, from + MIN));
            assert_eq!(
                *body,
                minute(from)[0].body,
                "tier {tier} minute {i} is whole"
            );
        }
    }
    assert!(
        flow.segments(ds, 100, T0 + SEALED * MIN, end, None)
            .unwrap()
            .is_empty()
    );
}
