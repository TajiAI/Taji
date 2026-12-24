//! The history reads over `fake`: `get/bars` paged by its cursor and folded to
//! a coarser tier on a stated basis, a second read served from the store and the
//! store's `cache/set`, `get/quotes`, `get/depth`, `get/trades`, the data budget
//! and `POST /fetch`.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use arrow::array::{Array, Decimal128Array, Int64Array, RecordBatch, StringArray};
use rust_decimal::Decimal;
use serde_json::{Value, json};

use super::boot;
use super::kernel::{HANG, Kernel};

pub const COVERS: &[(&str, fn())] = &[
    ("/get/bars", paging),
    (
        "/read/data/cache",
        a_day_read_is_held_read_again_and_reached_back,
    ),
    (
        "data/cache/set",
        a_day_read_is_held_read_again_and_reached_back,
    ),
    (
        "/get/quotes",
        the_quote_the_book_and_the_prints_are_the_fakes,
    ),
    (
        "/get/depth",
        the_quote_the_book_and_the_prints_are_the_fakes,
    ),
    (
        "/get/trades",
        the_quote_the_book_and_the_prints_are_the_fakes,
    ),
    ("link/data/budget", budget),
    ("/fetch", fetch),
];

/// Fri 2026-11-13's open, 14:30Z: the minute of the hour is 30.
const OPEN: i64 = 1_794_580_200;
const DAY: &str = "from=2026-11-13&to=2026-11-14";

/// One Arrow answer: its schema metadata and its rows.
struct Read {
    meta: HashMap<String, String>,
    rows: RecordBatch,
}

impl Read {
    fn text(&self, column: &str, row: usize) -> String {
        let column = self.rows.column_by_name(column).unwrap();
        column
            .as_any()
            .downcast_ref::<StringArray>()
            .unwrap()
            .value(row)
            .to_string()
    }

    fn int(&self, column: &str, row: usize) -> i64 {
        let column = self.rows.column_by_name(column).unwrap();
        column
            .as_any()
            .downcast_ref::<Int64Array>()
            .unwrap()
            .value(row)
    }

    fn price(&self, column: &str, row: usize) -> String {
        let column = self.rows.column_by_name(column).unwrap();
        let said = column
            .as_any()
            .downcast_ref::<Decimal128Array>()
            .unwrap()
            .value_as_string(row);
        said.parse::<Decimal>().unwrap().normalize().to_string()
    }

    /// A bar's open in UTC seconds.
    fn open(&self, row: usize) -> i64 {
        let column = self.rows.column_by_name("start_dt").unwrap();
        arrow::array::cast::as_primitive_array::<arrow::datatypes::TimestampMicrosecondType>(column)
            .value(row)
            / 1_000_000
    }

    fn len(&self) -> usize {
        self.rows.num_rows()
    }

    /// A metadata key that is a JSON object by item, `FAKE`'s entry.
    fn of_fake(&self, key: &str) -> Value {
        let said = self.meta.get(key).unwrap_or_else(|| panic!("no {key}"));
        serde_json::from_str::<Value>(said).unwrap()["equity:FAKE"].clone()
    }
}

impl Kernel {
    fn get(&self, path: &str) -> Read {
        let (code, body) = self.ask("GET", path, "").expect("the kernel answers");
        assert_eq!(code, 200, "{path}: {}", String::from_utf8_lossy(&body));
        let reader = arrow::ipc::reader::StreamReader::try_new(body.as_slice(), None).unwrap();
        let meta = reader.schema().metadata().clone().into();
        let batches: Vec<RecordBatch> = reader.flatten().collect();
        let rows = arrow::compute::concat_batches(&batches[0].schema(), &batches).unwrap();
        Read { meta, rows }
    }
}

fn bars(timeframe: &str, extra: &str) -> String {
    format!("/get/bars?symbols=equity:FAKE&timeframe={timeframe}&{DAY}&provider=fake{extra}")
}

/// 1m bars at `limit=100` come as pages 100, 100, 100 and 90, each
/// continuing at the cursor the last named, none naming one at the end.
#[test]
fn paging() {
    let kernel = boot();
    let mut read = kernel.get(&bars("1m", "&limit=100"));
    let mut opens = Vec::new();
    let mut pages = 0;
    loop {
        pages += 1;
        opens.extend((0..read.len()).map(|i| read.open(i)));
        let Some(cursor) = read.meta.get("cursor").cloned() else {
            break;
        };
        assert!(pages < 10, "{opens:?}");
        read = kernel.get(&format!("/get/bars?cursor={cursor}"));
        if pages == 1 {
            // Minute 100 of the session opens at 16:10Z: minute of the hour 10.
            assert_eq!(read.open(0), OPEN + 6_000);
            assert_eq!(read.price("close", 0), "100.11");
        }
    }
    assert_eq!(pages, 4);
    assert_eq!(opens.len(), 390);
    assert!(opens.windows(2).all(|w| w[1] == w[0] + 60), "{opens:?}");
}

/// 5m folds from the 1m tier (its first bar closes with minute 14:34's
/// 100.35); the basis asked is the basis served, else split-spinoff; a week of
/// D is its five days, each closing 100.01.
#[test]
fn tiers() {
    let kernel = boot();
    let five = kernel.get(&bars("5m", ""));
    assert_eq!(five.len(), 78);
    assert_eq!(five.open(0), OPEN);
    assert_eq!(five.price("close", 0), "100.35");
    assert_eq!(five.meta["timeframe"], "5m");
    assert_eq!(five.meta["adjustment"], "split-spinoff");

    let raw = kernel.get(&bars("1m", "&adjustment=raw"));
    assert_eq!(raw.meta["adjustment"], "raw");
    assert_eq!(raw.price("close", 0), "100.31");

    let days = kernel.get(
        "/get/bars?symbols=equity:FAKE&timeframe=D&from=2026-11-09&to=2026-11-14&provider=fake",
    );
    let opens: Vec<i64> = (0..days.len()).map(|i| days.open(i)).collect();
    assert_eq!(
        opens,
        (0..5)
            .map(|d| 1_794_182_400 + d * 86_400)
            .collect::<Vec<_>>()
    );
    for day in 0..5 {
        assert_eq!(days.price("close", day), "100.01", "day {day}");
    }
}

/// A first read of a day's 1m bars comes off the vendor and is kept; once
/// `data/cache` counts the 390 minutes held, the second names the store.
/// `cache/set` then reaches back: the dry run counts the three weekdays back to
/// the 10th (390 one-minute rows each, 39 bytes a row, one minute at the fake's
/// 60 requests a minute), writing nothing; the real one moves the row's
/// `target_from`.
#[test]
fn a_day_read_is_held_read_again_and_reached_back() {
    let kernel = boot();
    let path = bars("1m", "");
    let first = kernel.get(&path);
    assert_eq!(first.of_fake("source"), "vendor");
    assert_eq!(first.len(), 390);
    assert_eq!(first.open(0), OPEN);
    assert_eq!(first.price("close", 0), "100.31");

    let deadline = Instant::now() + HANG;
    let row = loop {
        let (code, held) = kernel.json("GET", "/read/data/cache", "");
        assert_eq!(code, 200, "{held}");
        if let Some(row) = held["rows"].get(0).filter(|row| row["rows"] == 390) {
            break row.clone();
        }
        assert!(Instant::now() < deadline, "nothing held: {held}");
        std::thread::sleep(Duration::from_millis(100));
    };
    let id = "equity/bars/1m";
    assert_eq!(row["id"], id, "{row}");
    assert_eq!(row["target_from"], "2026-11-13");

    let second = kernel.get(&path);
    assert_eq!(second.of_fake("source"), "store");
    assert_eq!(second.len(), 390);

    let set = |body: Value| kernel.post("/verb/data/cache/set", &body);
    let target = || kernel.read("/read/data/cache")["rows"][0]["target_from"].clone();
    let (code, dry) = set(json!({"id": id, "target_from": "2026-11-10", "dry_run": true}));
    assert_eq!(code, 200, "{dry}");
    assert_eq!(
        (&dry["sessions"], &dry["bytes"], &dry["minutes"]),
        (&json!(3), &json!(3 * 390 * 39), &json!(1)),
        "{dry}"
    );
    assert_eq!(target(), "2026-11-13", "a dry run moved the target");

    let (code, moved) = set(json!({"id": id, "target_from": "2026-11-10"}));
    assert_eq!(code, 200, "{moved}");
    assert_eq!(target(), "2026-11-10");
}

/// The quote now is the fake's: bid 101.10, ask 101.20, last 101.15. The book
/// is two levels a side (best bid 101.10 x 300); the prints are three a second
/// apart from the open, the last 101.17 x 30, and `to` is exclusive.
#[test]
fn the_quote_the_book_and_the_prints_are_the_fakes() {
    let kernel = boot();
    let quote = kernel.get("/get/quotes?symbols=equity:FAKE&provider=fake");
    assert_eq!(quote.len(), 1);
    assert_eq!(quote.text("symbol", 0), "FAKE");
    assert_eq!(quote.price("bid", 0), "101.1");
    assert_eq!(quote.price("ask", 0), "101.2");
    assert_eq!(quote.price("last", 0), "101.15");

    let book = kernel.get(&format!(
        "/get/depth?symbols=equity:FAKE&provider=fake&from={OPEN}&to={}",
        OPEN + 60
    ));
    assert_eq!(book.len(), 4);
    let best = (0..4)
        .find(|&i| book.text("side", i) == "bid" && book.int("level", i) == 0)
        .expect("a best bid");
    assert_eq!(book.price("price", best), "101.1");
    assert_eq!(book.price("size", best), "300");

    let all = format!(
        "/get/trades?symbols=equity:FAKE&provider=fake&from={OPEN}&to={}",
        OPEN + 60
    );
    let prints = kernel.get(&all);
    assert_eq!(prints.len(), 3);
    assert_eq!(prints.price("price", 2), "101.17");
    assert_eq!(prints.price("size", 2), "30");
    let first_two = kernel.get(&format!(
        "/get/trades?symbols=equity:FAKE&provider=fake&from={OPEN}&to={}",
        OPEN + 3
    ));
    assert_eq!(first_two.len(), 2);
}

/// The budget starts unset, and a set one reads back off `read/link`.
#[test]
fn budget() {
    let kernel = boot();
    let (_, link) = kernel.json("GET", "/read/link", "");
    assert_eq!(link["data_budget"], Value::Null, "{link}");
    let (code, set) = kernel.json(
        "POST",
        "/verb/link/data/budget",
        r#"{"data_budget":"12.5"}"#,
    );
    assert_eq!(code, 200, "{set}");
    let (_, link) = kernel.json("GET", "/read/link", "");
    assert_eq!(link["data_budget"], "12.5", "{link}");
}

/// `POST /fetch` prices a pull: `dry_run` over `fake`'s bars answers the
/// provider and a zero cost (the fake is free) and writes no dataset; a desk
/// that does not exist and a bad ask are refused before any provider is asked.
#[test]
fn fetch() {
    let kernel = boot();
    let (_, desks) = kernel.json("GET", "/read/desks", "");
    let desk = desks[0]["id"].as_str().unwrap().to_string();
    let ask = |body: Value| kernel.json("POST", "/fetch", &body.to_string());

    let (code, said) = ask(json!({
        "desk_id": desk, "symbols": "equity:FAKE", "timeframe": "D",
        "from": "2026-11-09", "to": "2026-11-14", "provider": "fake", "dry_run": true,
    }));
    assert_eq!(code, 200, "{said}");
    assert_eq!(
        (&said["provider"], &said["cost_usd"]),
        (&json!("fake"), &json!("0"))
    );

    let (code, said) = ask(json!({
        "desk_id": "nowhere", "symbols": "equity:FAKE", "timeframe": "D",
        "from": "2026-11-09", "provider": "fake", "dry_run": true,
    }));
    assert_eq!((code, &said["error"]), (404, &json!("desk")), "{said}");
    let (code, said) =
        ask(json!({ "desk_id": desk, "symbols": "FAKE", "timeframe": "D", "from": "2026-11-09" }));
    assert_eq!((code, &said["error"]), (400, &json!("bad_ask")), "{said}");
}
