//! The headless suite: `examples/headless` (the kernel plus the sources
//! `fake` and `metered-chains` and `plugins/hello`) booted on a fresh state
//! dir, one boot per test, driven over the wire.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use arrow::array::{Array, Decimal128Array, TimestampMicrosecondArray};
use rust_decimal::Decimal;
use serde_json::Value;

mod accounts;
mod bundled;
mod catalog;
mod charts;
mod coverage;
mod desks;
mod flow;
mod generative;
#[path = "../header/mod.rs"]
mod header;
#[path = "../kernel/mod.rs"]
mod kernel;
mod strategies;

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
mod sessions;
// Its plugin is a `/bin/sh` script.
#[cfg(unix)]
mod sidecars;
mod stream;
mod surface;
mod vendor;
mod watches;

/// Built by `cargo build -p taji-open --example headless`, beside the
/// binary. A test build does not rebuild it, and one built before a kernel
/// source changed answers a route it predates `no_node`, so it must carry the
/// sources stamp this test was built with (`build.rs`).
fn example() -> PathBuf {
    let example = (Path::new(env!("CARGO_BIN_EXE_taji")).with_file_name("examples"))
        .join(format!("headless{}", std::env::consts::EXE_SUFFIX));
    static CHECKED: std::sync::Once = std::sync::Once::new();
    CHECKED.call_once(|| {
        let stamp = std::process::Command::new(&example).arg("sources").output();
        assert!(
            stamp.is_ok_and(|out| out.stdout.trim_ascii() == env!("TAJI_SOURCES").as_bytes()),
            "rebuild the example: {} is missing or built from other sources than this test (cargo build -p taji-open --example headless)",
            example.display()
        );
    });
    example
}

/// Ready once the sim row is bound.
fn boot() -> Kernel {
    boot_in(tempfile::tempdir().unwrap())
}

/// [`boot`] on `root`, which may hold an earlier kernel's state.
fn boot_in(root: tempfile::TempDir) -> Kernel {
    boot_with(root, |_| {})
}

/// [`boot`] with its clock at `clock` (`TAJI_CLOCK`, RFC 3339).
fn boot_at(clock: &str) -> Kernel {
    boot_with(tempfile::tempdir().unwrap(), |command| {
        command.env("TAJI_CLOCK", clock);
    })
}

/// [`boot_in`] with `set` laying the kernel's command.
fn boot_with(root: tempfile::TempDir, set: impl FnOnce(&mut std::process::Command)) -> Kernel {
    launch(root, set, |kernel| {
        kernel
            .ask("GET", "/read/link", "")
            .is_some_and(|(code, body)| {
                code == 200 && String::from_utf8_lossy(&body).contains(r#""bound":true"#)
            })
    })
}

/// Where every clock here starts unless a test sets `TAJI_CLOCK`: a Friday
/// after the close, so no bar forms and no session turns mid-test.
const CLOCK: &str = "2026-12-04T22:00:00Z";

/// `TAJI_CLOCK` flowing from [`CLOCK`] as of this process's first boot, which
/// pins this process too: the fake's calendar counts back from its today.
fn clock() -> &'static str {
    static PIN: std::sync::LazyLock<String> = std::sync::LazyLock::new(|| {
        #[allow(clippy::disallowed_methods)]
        let real = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs_f64();
        let pin = format!("{CLOCK}@{real}");
        taji_types::clock::pin_process(&pin);
        pin
    });
    &PIN
}

/// `Kernel::boot` of [`example`] on [`clock`] unless `set` sets its own.
fn launch(
    root: tempfile::TempDir,
    set: impl FnOnce(&mut std::process::Command),
    ready: impl Fn(&Kernel) -> bool,
) -> Kernel {
    let set = |command: &mut std::process::Command| {
        command.env("TAJI_CLOCK", clock());
        set(command);
    };
    Kernel::boot(&example(), root, set, ready)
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
    strategies::COVERS,
    charts::COVERS,
    desks::COVERS,
    filings::COVERS,
    generative::COVERS,
    groups::COVERS,
    history::COVERS,
    indicators::COVERS,
    options::COVERS,
    orders::COVERS,
    bracket::COVERS,
    reference::COVERS,
    rest::COVERS,
    sessions::COVERS,
    stream::COVERS,
    surface::COVERS,
    watches::COVERS,
];

/// A booted kernel is non-dumpable (`taji_host::harden`): this test, a process
/// of the same user and the kernel's parent, can open neither its memory nor
/// its environment.
#[cfg(target_os = "linux")]
#[test]
fn the_booted_kernel_is_non_dumpable() {
    let kernel = boot();
    let pid = kernel.child.id();
    for file in ["mem", "environ"] {
        let path = format!("/proc/{pid}/{file}");
        match std::fs::File::open(&path) {
            Ok(_) => panic!("{path} opened: the kernel is dumpable"),
            // EACCES or EPERM.
            Err(e) => assert_eq!(
                e.kind(),
                std::io::ErrorKind::PermissionDenied,
                "{path}: {e}"
            ),
        }
    }
}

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

    let deadline = Instant::now() + kernel::HANG;
    let fill = loop {
        let (code, fills) = kernel.json("GET", "/read/trading/taji_sim/fills", "");
        assert_eq!(code, 200, "{fills}");
        if let Some(fill) = fills.as_array().and_then(|rows| rows.first()) {
            break fill.clone();
        }
        if Instant::now() > deadline {
            let (_, orders) = kernel.json("GET", "/read/trading/taji_sim/orders", "");
            panic!("no fill: {orders}");
        }
        std::thread::sleep(Duration::from_millis(100));
    };
    assert_eq!(fill["item"], "equity:FAKE", "{fill}");
    assert_eq!(fill["qty"], "1", "{fill}");
    // The fake's last: the place names no `ref_price`, so the kernel reads it
    // off the fake's quote, and the sim fills a market buy there.
    assert_eq!(fill["price"], "101.15", "{fill}");
}
