//! The reference products over `fake` (`instrument`, `details`, `search`,
//! `screener`, `status`, `statistics`, `imbalance`), `get/series` of a
//! registered table, the calendar and seasonals reads, and the `data` node
//! (coverage, freshness, panels, hub, liveness, datasets, cache) with its
//! verbs `register`, `dump` and `cache/set`, each answer following from
//! `examples/headless/reference.rs` or the kernel's own state, and `get/calc`,
//! its sums over the fake's quote. `get/index_daily`
//! reads an index Cboe publishes, which the fake does not list.

use std::net::TcpStream;

use arrow::array::RecordBatch;
use arrow::util::display::array_value_to_string;
use serde_json::json;
use tokio_tungstenite::tungstenite::{self, Message, client::IntoClientRequest};

use super::*;

pub const COVERS: &[(&str, fn())] = &[
    ("/get/instrument", reads),
    ("/get/details", reads),
    ("/get/search", reads),
    ("/get/screener", reads),
    ("/get/status", ticks),
    ("/get/statistics", ticks),
    ("/get/imbalance", ticks),
    ("/read/calendar/equity", calendar_seasonals),
    ("/read/seasonals", calendar_seasonals),
    ("/read/data", data_reads),
    ("/read/data/coverage", data_reads),
    ("/read/data/coverage/equity", data_reads),
    ("/describe/data/coverage", data_reads),
    ("/read/data/freshness", data_reads),
    ("/read/data/panels", data_reads),
    ("/read/data/hub", data_reads),
    ("/read/data/liveness", data_reads),
    ("data/register", registered),
    ("/read/data/datasets", registered),
    ("/get/series", registered),
    ("data/dump", registered),
    ("data/cache/set", cache),
    ("/get/calc", sums),
];

/// Fri 2026-11-13's open, 14:30Z.
const OPEN: i64 = 1_794_580_200;

/// One Arrow answer: its rows, read as text.
pub(crate) struct Table(RecordBatch);

impl Table {
    pub(crate) fn len(&self) -> usize {
        self.0.num_rows()
    }

    pub(crate) fn cell(&self, column: &str, row: usize) -> String {
        let column = self.0.column_by_name(column).unwrap();
        array_value_to_string(column, row).unwrap()
    }

    /// A price or size cell, trailing zeros dropped.
    fn dec(&self, column: &str, row: usize) -> String {
        let said = self.cell(column, row).parse::<Decimal>().unwrap();
        said.normalize().to_string()
    }
}

pub(crate) fn table(kernel: &Kernel, path: &str) -> Table {
    let (code, body) = kernel.ask("GET", path, "").expect("the kernel answers");
    assert_eq!(code, 200, "{path}: {}", String::from_utf8_lossy(&body));
    let reader = arrow::ipc::reader::StreamReader::try_new(body.as_slice(), None).unwrap();
    let schema = reader.schema();
    let batches: Vec<RecordBatch> = reader.flatten().collect();
    Table(arrow::compute::concat_batches(&schema, &batches).unwrap())
}

fn read(kernel: &Kernel, path: &str) -> Value {
    let (code, said) = kernel.json("GET", path, "");
    assert_eq!(code, 200, "{path}: {said}");
    said
}

/// `instrument`, `details`, `search` and `screener` of `FAKE`, pinned to the
/// fake: its tick size and listing date, its details row, the one hit a text
/// finds (and none for another), and its rank-one row.
#[test]
fn reads() {
    let kernel = boot();

    let instrument = table(&kernel, "/get/instrument?symbols=equity:FAKE&provider=fake");
    assert_eq!(instrument.len(), 1);
    assert_eq!(instrument.cell("item", 0), "equity:FAKE");
    assert_eq!(instrument.dec("tick_size", 0), "0.01");
    assert_eq!(instrument.cell("listed_date", 0), "2020-01-02");

    let details = table(&kernel, "/get/details?symbols=equity:FAKE&provider=fake");
    assert_eq!(details.len(), 1);
    assert_eq!(details.cell("knowable_utc", 0), OPEN.to_string());

    let found = table(&kernel, "/get/search?class=equity&search=fak&provider=fake");
    assert_eq!(found.len(), 1);
    assert_eq!(found.cell("name", 0), "Fake Corp");
    assert_eq!(found.cell("item", 0), "equity:FAKE");
    assert_eq!(found.cell("mic", 0), "XNAS");
    let none = table(&kernel, "/get/search?class=equity&search=zz&provider=fake");
    assert_eq!(none.len(), 0);

    let top = table(
        &kernel,
        "/get/screener?class=equity&scan=gainers&provider=fake",
    );
    assert_eq!(top.len(), 1);
    assert_eq!(top.cell("rank", 0), "1");
    assert_eq!(top.cell("item", 0), "equity:FAKE");
    assert_eq!(top.dec("last", 0), "101.15");
    assert_eq!(top.dec("volume", 0), "390000");
}

/// `get/calc` is one row of its sums, over a product read under them or none;
/// a column the product lacks is refused, naming it.
#[test]
fn sums() {
    let kernel = boot();
    let ask = |calc: &str| {
        let calc = calc.replace('%', "%25").replace('&', "%26");
        format!(
            "/get/calc?calc={}",
            calc.replace('+', "%2B").replace(' ', "%20")
        )
    };
    let fake = "quotes[symbols=equity:FAKE&provider=fake]";

    let row = table(
        &kernel,
        &ask(&format!(
            "size = floor(usd(100000) * 1% / (price(450) - price(440))); \
             mid = ({fake}.bid + {fake}.ask) / 2"
        )),
    );
    assert_eq!(row.len(), 1);
    for (sum, worked) in [("size", 100.0), ("mid", 101.15)] {
        let said = row.cell(sum, 0).parse::<f64>().unwrap();
        assert!((said - worked).abs() < 1e-9, "{sum}: {said}, not {worked}");
    }

    let (code, said) = kernel.json("GET", &ask(&format!("x = {fake}.lst * 2")), "");
    assert_eq!(code, 400, "{said}");
    assert!(
        said["reason"].to_string().contains("lst is no column"),
        "{said}"
    );
}

/// The tick reads from the open: two status rows (a halt, then the resume a
/// minute on) and `to` exclusive, two statistics, one imbalance.
#[test]
fn ticks() {
    let kernel = boot();
    let from = format!("symbols=equity:FAKE&from={OPEN}&provider=fake");

    let status = table(&kernel, &format!("/get/status?{from}"));
    assert_eq!(status.len(), 2);
    assert_eq!(status.cell("action", 0), "halt");
    assert_eq!(status.cell("is_trading", 0), "false");
    assert_eq!(status.cell("reason", 1), "news released");
    assert_eq!(status.cell("is_trading", 1), "true");
    let halted = table(&kernel, &format!("/get/status?{from}&to={}", OPEN + 60));
    assert_eq!(halted.len(), 1);
    assert_eq!(halted.cell("reason", 0), "news pending");

    let stats = table(&kernel, &format!("/get/statistics?{from}"));
    assert_eq!(stats.len(), 2);
    let high = (0..2)
        .find(|&i| stats.cell("stat", i) == "high_52w")
        .expect("a 52-week high");
    assert_eq!(stats.dec("price", high), "150");

    let imbalance = table(&kernel, &format!("/get/imbalance?{from}"));
    assert_eq!(imbalance.len(), 1);
    assert_eq!(imbalance.cell("side", 0), "buy");
    assert_eq!(imbalance.dec("imbalance_qty", 0), "1200");
    assert_eq!(imbalance.dec("paired_qty", 0), "5000");
}

/// The calendar names the fake's own session (the 13th opens at `OPEN`), and
/// the seasonals of its daily bars, whose every close is 100.01, never move.
#[test]
fn calendar_seasonals() {
    let kernel = boot();

    let calendar = read(
        &kernel,
        "/read/calendar/equity?from=2026-11-09&to=2026-11-13",
    );
    assert_eq!(calendar["calendar"], "us-equities");
    let sessions = calendar["sessions"].as_array().unwrap();
    assert_eq!(sessions.len(), 5, "{calendar}");
    assert_eq!(sessions[4]["date"], "2026-11-13");
    assert_eq!(sessions[4]["open_utc"], OPEN);

    let seasonals = read(&kernel, "/read/seasonals?symbols=equity:FAKE&years=1");
    assert_eq!(seasonals["symbol"], "equity:FAKE");
    let years = seasonals["years"].as_array().unwrap();
    assert_eq!(years.len(), 1, "{seasonals}");
    assert_eq!(years[0]["current"], true);
    let points = years[0]["points"].as_array().unwrap();
    assert!(!points.is_empty());
    assert!(points.iter().all(|p| p[1] == "0.000000"), "{points:?}");
}

/// A bars socket for `FAKE` 1m, open once its history has come.
fn feed(kernel: &Kernel) -> tungstenite::WebSocket<TcpStream> {
    let ask = format!("ws://127.0.0.1:{}/ws/market", kernel.port)
        .into_client_request()
        .unwrap();
    let tcp = TcpStream::connect(("127.0.0.1", kernel.port)).unwrap();
    tcp.set_read_timeout(Some(Duration::from_millis(200)))
        .unwrap();
    let (mut socket, _) = tungstenite::client(ask, tcp).unwrap();
    let stream = json!({
        "type": "stream", "id": "feed", "product": "bars", "symbols": ["equity:FAKE"],
        "timeframe": "1m", "session": "regular",
    });
    for ask in [json!({"type": "auth", "token": kernel.token}), stream] {
        socket.send(Message::text(ask.to_string())).unwrap();
    }
    let deadline = Instant::now() + kernel::HANG;
    loop {
        assert!(Instant::now() < deadline, "no history");
        match socket.read() {
            Ok(Message::Binary(bytes)) => {
                let n = u32::from_le_bytes(bytes[..4].try_into().unwrap()) as usize;
                let header: Value = serde_json::from_slice(&bytes[4..4 + n]).unwrap();
                if header["type"] == "rows" && header["history"] == true {
                    return socket;
                }
            }
            Ok(_) => {}
            Err(tungstenite::Error::Io(e))
                if matches!(
                    e.kind(),
                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                ) => {}
            Err(e) => panic!("the socket broke: {e}"),
        }
    }
}

/// The `data` node with only the fake linked: the store the harness gave, the
/// fake's coverage row and its bars source, the one-line description, no
/// freshness line (it states none), its panels off its reads and its manifest,
/// and the hub and liveness empty until a bars socket opens, then one live
/// upstream of the fake's.
#[test]
fn data_reads() {
    let kernel = boot();

    let node = read(&kernel, "/read/data");
    assert_eq!(node["vendor"], Value::Null);
    let store = Path::new(node["cache"].as_str().unwrap());
    assert_eq!(
        store.canonicalize().unwrap(),
        kernel.root.path().join("store").canonicalize().unwrap()
    );

    let coverage = read(&kernel, "/read/data/coverage");
    let fake = coverage["data"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["provider"] == "fake" && row["class"] == "equity")
        .unwrap_or_else(|| panic!("no fake equity row: {coverage}"));
    assert_eq!(fake["linked"], true);
    assert_eq!(fake["intervals"], json!(["1m", "5m", "D"]));
    assert_eq!(fake["fills"], json!({"trades": ["size", "delayed"]}));
    let option = coverage["data"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["provider"] == "fake" && row["class"] == "option")
        .unwrap_or_else(|| panic!("no fake option row: {coverage}"));
    assert_eq!(
        option["fills"],
        json!({"chains": ["bid", "ask", "last", "volume", "open_interest"]})
    );

    let class = read(&kernel, "/read/data/coverage/equity");
    let daily = class["rows"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["product"] == "bars" && row["granularity"] == "D")
        .unwrap();
    assert_eq!(daily["sources"][0]["source"], "fake", "{daily}");
    assert_eq!(daily["sources"][0]["adjustment"], "split-dividend-spinoff");
    let line = read(&kernel, "/describe/data/coverage");
    assert!(
        line["line"]
            .as_str()
            .unwrap()
            .starts_with("equity · bars/D not measured ×1"),
        "{line}"
    );

    assert_eq!(
        read(&kernel, "/read/data/freshness"),
        json!({"rows": [], "delays": {}})
    );

    let panels = read(&kernel, "/read/data/panels");
    let about = (panels["providers"].as_array().unwrap().iter())
        .find(|row| row["provider"] == "fake")
        .unwrap_or_else(|| panic!("no fake provider: {panels}"));
    assert!(about["about"].as_str().unwrap().contains("made-up market"));
    let serves: Vec<(&str, &str)> = (panels["serves"].as_array().unwrap().iter())
        .filter(|row| row["provider"] == "fake")
        .map(|row| {
            (
                row["panel"].as_str().unwrap(),
                row["product"].as_str().unwrap(),
            )
        })
        .collect();
    assert!(serves.contains(&("chart", "bars")), "{serves:?}");
    assert!(serves.contains(&("symbol-search", "search")), "{serves:?}");

    assert_eq!(read(&kernel, "/read/data/hub"), json!([]));
    assert_eq!(read(&kernel, "/read/data/liveness")["state"], "none");
    let _socket = feed(&kernel);
    let hub = read(&kernel, "/read/data/hub");
    assert_eq!(hub[0]["provider"], "fake", "{hub}");
    assert_eq!(hub[0]["symbol"], "equity:FAKE");
    assert_eq!(hub[0]["timeframe"], "1m");
    assert_eq!(hub[0]["consumers"], 1);
    let live = read(&kernel, "/read/data/liveness");
    assert_eq!(live["state"], "live", "{live}");
    assert_eq!(live["upstreams"][0]["provider"], "fake");
}

/// A registered series: `register` answers its dataset id, the datasets list
/// holds it, `get/series` reads its two rows back, and `dump` empties the list
/// and leaves the table unregistered.
#[test]
fn registered() {
    let kernel = boot();
    let desk = read(&kernel, "/read/desks")[0]["id"]
        .as_str()
        .unwrap()
        .to_string();
    let file = kernel.root.path().join("pair.csv");
    std::fs::write(&file, "time,x\n1000,1.5\n2000,2.5\n").unwrap();
    let (code, said) = kernel.json(
        "POST",
        "/verb/data/register",
        &json!({
            "desk_id": desk, "name": "pair", "kind": "series", "path": file,
            "source": "a test", "available": {"local_time": "00:00", "zone": "UTC"},
        })
        .to_string(),
    );
    assert_eq!(code, 200, "{said}");
    assert_eq!(said["dataset_id"], "series:pair@1");
    assert_eq!(said["rows"], 2);

    let datasets = read(&kernel, "/read/data/datasets");
    let rows = datasets["datasets"].as_array().unwrap();
    assert_eq!(rows.len(), 1, "{datasets}");
    assert_eq!(rows[0]["dataset_id"], "series:pair@1");
    assert_eq!(rows[0]["origin"], "custom");
    assert_eq!(rows[0]["columns"], json!(["x"]));

    let series = table(&kernel, "/get/series?symbols=series:pair");
    assert_eq!(series.len(), 2);
    assert_eq!(series.cell("column", 0), "x");
    assert_eq!(series.dec("value", 0), "1.5");
    assert_eq!(series.dec("value", 1), "2.5");

    let (code, said) = kernel.json("POST", "/verb/data/dump", r#"{"dataset":"series:pair@1"}"#);
    assert_eq!(code, 200, "{said}");
    assert_eq!(said["dumped"], true);
    assert_eq!(
        read(&kernel, "/read/data/datasets"),
        json!({"datasets": []})
    );
    let (code, said) = kernel.json("GET", "/get/series?symbols=series:pair", "");
    assert_eq!(code, 400, "{said}");
}

/// A day of 1m bars held, then `cache/set`: the dry run counts the three
/// weekdays back to the 10th (390 one-minute rows each, 39 bytes a row, one
/// minute at the fake's 60 requests a minute), writing nothing; the real one
/// moves the row's `target_from`.
#[test]
fn cache() {
    let kernel = boot();
    let day = "symbols=equity:FAKE&timeframe=1m&from=2026-11-13&to=2026-11-14&provider=fake";
    table(&kernel, &format!("/get/bars?{day}"));

    let deadline = Instant::now() + kernel::HANG;
    let row = loop {
        let held = read(&kernel, "/read/data/cache");
        if let Some(row) = held["rows"].get(0).filter(|row| row["rows"] == 390) {
            break row.clone();
        }
        assert!(Instant::now() < deadline, "nothing held: {held}");
        std::thread::sleep(Duration::from_millis(100));
    };
    assert_eq!(row["id"], "equity/bars/1m", "{row}");
    assert_eq!(row["target_from"], "2026-11-13");

    let post = |body: Value| kernel.json("POST", "/verb/data/cache/set", &body.to_string());
    let id = "equity/bars/1m";
    let (code, dry) = post(json!({"id": id, "target_from": "2026-11-10", "dry_run": true}));
    assert_eq!(code, 200, "{dry}");
    assert_eq!(
        (&dry["sessions"], &dry["bytes"], &dry["minutes"]),
        (&json!(3), &json!(3 * 390 * 39), &json!(1)),
        "{dry}"
    );
    let held = read(&kernel, "/read/data/cache");
    assert_eq!(held["rows"][0]["target_from"], "2026-11-13");

    let (code, set) = post(json!({"id": id, "target_from": "2026-11-10"}));
    assert_eq!(code, 200, "{set}");
    let held = read(&kernel, "/read/data/cache");
    assert_eq!(held["rows"][0]["target_from"], "2026-11-10");
}
