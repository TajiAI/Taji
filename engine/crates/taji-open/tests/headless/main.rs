//! The headless suite: `examples/headless` (the kernel plus the source
//! `fake`) booted on a fresh state dir, one boot per test, driven over the wire.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use arrow::array::{Array, Decimal128Array, TimestampMicrosecondArray};
use rust_decimal::Decimal;
use serde_json::Value;

mod accounts;
mod charts;
mod coverage;
mod desks;
#[path = "../header/mod.rs"]
mod header;
#[path = "../kernel/mod.rs"]
mod kernel;

use kernel::Kernel;

mod bracket;
mod filings;
mod groups;
mod history;
mod indicators;
mod mcp;
mod options;
mod orders;
mod reference;
mod rest;
mod stream;
mod surface;
mod watches;

/// Built by `cargo build -p taji-open --example headless`, beside the binary.
fn example() -> PathBuf {
    Path::new(env!("CARGO_BIN_EXE_taji"))
        .with_file_name("examples")
        .join(format!("headless{}", std::env::consts::EXE_SUFFIX))
}

/// Ready once the sim row is bound.
fn boot() -> Kernel {
    boot_in(tempfile::tempdir().unwrap())
}

/// [`boot`] on `root`, which may hold an earlier kernel's state.
fn boot_in(root: tempfile::TempDir) -> Kernel {
    Kernel::boot(
        &example(),
        root,
        |_| {},
        |kernel| {
            kernel
                .ask("GET", "/read/link", "")
                .is_some_and(|(code, body)| {
                    code == 200 && String::from_utf8_lossy(&body).contains(r#""bound":true"#)
                })
        },
    )
}

impl Kernel {
    fn json(&self, method: &str, path: &str, body: &str) -> (u16, Value) {
        let (code, body) = self.ask(method, path, body).expect("the kernel answers");
        let said = serde_json::from_slice(&body)
            .unwrap_or_else(|_| Value::String(String::from_utf8_lossy(&body).into_owned()));
        (code, said)
    }

    /// `get/bars` of `fake`'s symbol: each row's open in UTC seconds and its close.
    fn bars(&self, timeframe: &str, from: &str, to: &str) -> Vec<(i64, String)> {
        let path = format!(
            "/get/bars?symbols=equity:FAKE&timeframe={timeframe}&from={from}&to={to}&provider=fake"
        );
        let (code, body) = self.ask("GET", &path, "").expect("get/bars answers");
        assert_eq!(code, 200, "{path}: {}", String::from_utf8_lossy(&body));
        let reader = arrow::ipc::reader::StreamReader::try_new(body.as_slice(), None).unwrap();
        let mut rows = Vec::new();
        for batch in reader.flatten() {
            let column = |name| batch.column_by_name(name).unwrap().as_any();
            let opens = column("start_dt")
                .downcast_ref::<TimestampMicrosecondArray>()
                .unwrap();
            let closes = column("close").downcast_ref::<Decimal128Array>().unwrap();
            for i in 0..batch.num_rows() {
                let close: Decimal = closes.value_as_string(i).parse().unwrap();
                rows.push((opens.value(i) / 1_000_000, close.normalize().to_string()));
            }
        }
        rows
    }
}

type Cover = (&'static str, fn());

/// Every flow module's `COVERS`, which `coverage::completeness` sums.
const FLOWS: &[&[Cover]] = &[
    accounts::COVERS,
    charts::COVERS,
    desks::COVERS,
    filings::COVERS,
    groups::COVERS,
    history::COVERS,
    indicators::COVERS,
    options::COVERS,
    orders::COVERS,
    bracket::COVERS,
    reference::COVERS,
    rest::COVERS,
    stream::COVERS,
    surface::COVERS,
    watches::COVERS,
];

/// Boot, read `fake`'s 1m and daily bars, buy one share at market on
/// `taji_sim` and read the fill back.
#[test]
fn skeleton() {
    let kernel = boot();

    // Fri 2026-11-13, 09:30-16:00 ET (14:30Z): each minute's close is 100
    // plus its minute of the hour plus one, in cents.
    let minutes = kernel.bars("1m", "2026-11-13", "2026-11-14");
    assert_eq!(minutes.len(), 390, "{minutes:?}");
    assert_eq!(minutes[0], (1_794_580_200, "100.31".to_string()));
    let days = kernel.bars("D", "2026-11-09", "2026-11-14");
    let opens: Vec<i64> = days.iter().map(|(t, _)| *t).collect();
    assert_eq!(
        opens,
        (0..5)
            .map(|d| 1_794_182_400 + d * 86_400)
            .collect::<Vec<_>>()
    );
    assert!(days.iter().all(|(_, close)| close == "100.01"), "{days:?}");

    let place = r#"{"kind":{"Order":{"instrument":{"Equity":{"symbol":"FAKE"}},"side":"Buy","qty":"1","entry":"Market","tif":"Day"}},"account":"taji_sim"}"#;
    let (code, placed) = kernel.json("POST", "/verb/trading/orders/equity/place", place);
    assert_eq!(code, 202, "{placed}");

    let deadline = Instant::now() + Duration::from_secs(30);
    let fill = loop {
        let (code, fills) = kernel.json("GET", "/read/trading/taji_sim/fills", "");
        assert_eq!(code, 200, "{fills}");
        if let Some(fill) = fills.as_array().and_then(|rows| rows.first()) {
            break fill.clone();
        }
        if Instant::now() > deadline {
            let (_, orders) = kernel.json("GET", "/read/trading/taji_sim/orders", "");
            panic!("no fill in 30 s: {orders}");
        }
        std::thread::sleep(Duration::from_millis(100));
    };
    assert_eq!(fill["item"], "equity:FAKE", "{fill}");
    assert_eq!(fill["qty"], "1", "{fill}");
    // The fake's last: the place names no `ref_price`, so the kernel reads it
    // off the fake's quote, and the sim fills a market buy there.
    assert_eq!(fill["price"], "101.15", "{fill}");
}
