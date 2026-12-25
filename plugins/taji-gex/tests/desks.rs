//! `taji-gex`'s desk half against a hand-driven kernel: the built program is
//! the plugin, its `HOME` a fresh directory holding `desks/<desk id>/` as the
//! kernel lays them; each test writes the kernel's lines to its stdin and
//! reads the plugin's from its stdout.

use std::collections::{BTreeMap, BTreeSet};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{Receiver, channel};
use std::time::Duration;

use jiff::Timestamp;
use jiff::civil::{Date, Weekday};
use serde_json::{Value, json};

/// Past this a wait is a hang, not a slow machine.
const WAIT: Duration = Duration::from_secs(60);
const LEVELS: &str = "desk/{desk}/taji-gex/levels";

/// A one-day read's `at`: a read runs through `at`'s second, so one at the
/// day's last second would reach the next day's first instant.
fn end(day: Date) -> i64 {
    ny(day.tomorrow().unwrap()) - 2
}

fn ny_date(ts: i64) -> Date {
    Timestamp::from_second(ts)
        .unwrap()
        .in_tz("America/New_York")
        .unwrap()
        .date()
}

/// The New York days a store-only read from `from` as of `at` reaches: it
/// runs through `at`'s second (`Hub::history`'s `open_end`).
fn reached(from: i64, at: i64) -> Vec<Date> {
    let (mut day, last) = (ny_date(from), ny_date(at + 1));
    let mut days = Vec::new();
    while day <= last {
        days.push(day);
        day = day.tomorrow().unwrap();
    }
    days
}

fn session(day: Date) -> bool {
    !matches!(day.weekday(), Weekday::Saturday | Weekday::Sunday)
}

/// `day`'s first second in New York.
fn ny(day: Date) -> i64 {
    day.at(0, 0, 0, 0)
        .in_tz("America/New_York")
        .unwrap()
        .timestamp()
        .as_second()
}

const MON: Date = Date::constant(2026, 6, 15);
const TUE: Date = Date::constant(2026, 6, 16);
const WED: Date = Date::constant(2026, 6, 17);
const THU: Date = Date::constant(2026, 6, 18);
const FRI: Date = Date::constant(2026, 6, 19);

/// A `HOME` of its own holding a record folder for each of `desks`.
fn home(name: &str, desks: &[&str]) -> PathBuf {
    let home = std::env::temp_dir().join(format!("taji-gex-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&home);
    for desk in desks {
        std::fs::create_dir_all(home.join("desks").join(desk)).unwrap();
    }
    home
}

/// One contract of a held snapshot at `second`, at spot 500: a call where `calls`, else a put.
fn chain_row(second: i64, calls: bool) -> Value {
    json!({
        "underlying": "SPY", "snapshot_dt": second * 1_000_000, "contract": "SPY",
        "root": "SPY", "expiry": "2026-07-17", "strike": "500",
        "right": if calls { "call" } else { "put" }, "listed": true, "spot": "500",
        "open_interest": "1000", "iv": "0.2", "computed": [],
    })
}

/// Close of `day` (16:00 New York).
fn close(day: Date) -> i64 {
    ny(day) + 16 * 3600
}

fn held_row(symbol: &str, days: &[Date]) -> Value {
    json!({
        "dataset": format!("chains:fake:{symbol}"), "product": "chains", "provider": "fake",
        "symbol": symbol, "timeframe": null, "adjustment": "raw",
        "spans": days.iter().map(|d| json!({ "from": ny(*d), "to": ny(d.tomorrow().unwrap()), "session": null })).collect::<Vec<_>>(),
        "rows": days.len(),
    })
}

/// A held day's chain rows, by symbol and day.
type Rows = dyn Fn(&str, Date) -> Vec<Value>;

/// A store-only kernel's answers to the plugin's asks, as `Hub::history` and
/// `/fetch` read: `held` lists each symbol's held days; a scan answers a
/// symbol's rows (`rows`, by symbol and day) only where every session day it
/// reaches is held and readable, else names it missing. A chain's quote and
/// buy are `/fetch`'s, which drops the chain's `from` and `at` and buys it as
/// of now: a quote costs $0.25, and a buy holds `now`'s day, the newest day
/// held, whatever day it named. With `sells_days`, a kernel none is yet,
/// whose `/fetch` buys the span asked: a quote costs $0.25 a session day the
/// span reaches unheld, and a buy holds those days. Each ask is kept.
struct Store {
    held: BTreeMap<String, BTreeSet<Date>>,
    unreadable: BTreeSet<String>,
    rows: Box<Rows>,
    asks: Vec<Value>,
    now: Date,
    sells_days: bool,
}

impl Store {
    fn new(held: &[(&str, &[Date])], rows: impl Fn(&str, Date) -> Vec<Value> + 'static) -> Self {
        let held: BTreeMap<String, BTreeSet<Date>> = (held.iter())
            .map(|(s, d)| ((*s).to_owned(), d.iter().copied().collect()))
            .collect();
        let now = (held.values().flatten().max().copied()).unwrap_or(FRI);
        Self {
            held,
            unreadable: BTreeSet::new(),
            rows: Box::new(rows),
            asks: Vec::new(),
            now,
            sells_days: false,
        }
    }

    fn answer(&mut self, line: &Value) -> Vec<Value> {
        self.asks.push(line.clone());
        let n = &line["ask"];
        if let Some(held) = line.get("held") {
            let rows: Vec<Value> = (held["symbols"].as_array().unwrap().iter())
                .filter_map(|s| {
                    let s = s.as_str().unwrap();
                    let days: Vec<Date> = self.held.get(s)?.iter().copied().collect();
                    Some(held_row(s, &days))
                })
                .collect();
            return vec![json!({ "ask": n, "ok": { "rows": rows } })];
        }
        if let Some(buy) = line.get("buy") {
            let q = &buy["query"];
            let symbol = q["symbols"].as_str().unwrap();
            let days = if self.sells_days {
                reached(q["from"].as_i64().unwrap(), q["at"].as_i64().unwrap())
            } else {
                vec![self.now]
            };
            let held = self.held.entry(symbol.to_owned()).or_default();
            let lacking: Vec<Date> = (days.into_iter())
                .filter(|d| session(*d) && !held.contains(d))
                .collect();
            let fetched = if buy["dry_run"] == true {
                let cents = if self.sells_days {
                    25 * lacking.len()
                } else {
                    25
                };
                json!({ "provider": "fake", "cost_usd": format!("{}.{:02}", cents / 100, cents % 100) })
            } else {
                held.extend(&lacking);
                json!({ "provider": "fake", "rows": lacking.len() })
            };
            return vec![json!({ "ask": n, "ok": { "fetched": fetched } })];
        }
        let scan = &line["scan"];
        let s = n.as_u64().unwrap();
        let (from, at) = (scan["from"].as_i64().unwrap(), scan["at"].as_i64().unwrap());
        let mut out = vec![json!({ "ask": n, "ok": { "scan": s } })];
        let mut missing = Vec::new();
        let mut seq = 0;
        for symbol in scan["symbols"].as_array().unwrap() {
            let symbol = symbol.as_str().unwrap();
            let held = self.held.get(symbol).cloned().unwrap_or_default();
            let days = reached(from, at);
            if self.unreadable.contains(symbol) {
                missing.push(
                    json!({ "product": "chains", "symbol": symbol, "timeframe": null, "status": 500,
                    "error": { "error": "unreadable", "reason": "a held row is off its shape" } }),
                );
                continue;
            }
            if days.iter().any(|d| session(*d) && !held.contains(d)) {
                missing.push(
                    json!({ "product": "chains", "symbol": symbol, "timeframe": null, "status": 409,
                    "error": { "error": "fetch_first", "reason": "fetch the span first" } }),
                );
                continue;
            }
            for day in days.into_iter().filter(|d| held.contains(d)) {
                let rows: Vec<Value> = ((self.rows)(symbol, day).into_iter())
                    .filter(|r| {
                        (from..=at).contains(&(r["snapshot_dt"].as_i64().unwrap() / 1_000_000))
                    })
                    .collect();
                if !rows.is_empty() {
                    seq += 1;
                    out.push(json!({ "scan": s, "seq": seq, "symbol": symbol, "knowable_utc": at, "rows": rows }));
                }
            }
        }
        out.push(json!({ "scan": s, "end": null, "missing": missing }));
        out
    }

    /// Each scan ask's `(symbols, from, at)`.
    fn scans(&self) -> Vec<(Vec<String>, i64, i64)> {
        (self.asks.iter())
            .filter_map(|a| a.get("scan"))
            .map(|s| {
                let symbols = (s["symbols"].as_array().unwrap().iter())
                    .map(|v| v.as_str().unwrap().to_owned())
                    .collect();
                (
                    symbols,
                    s["from"].as_i64().unwrap(),
                    s["at"].as_i64().unwrap(),
                )
            })
            .collect()
    }
}

struct Kernel {
    child: Child,
    stdin: Option<ChildStdin>,
    lines: Receiver<Value>,
    next_id: u64,
}

impl Kernel {
    /// The plugin's hello, answered with the kernel's naming `desks` on a
    /// boot that keeps their records.
    fn started(home: &Path, desks: &[&str]) -> Self {
        Self::greeted(home, desks, &json!({ "records": true }))
    }

    /// [`Self::started`] with what else the hello says: `records` false on a
    /// snapshot or stateless boot, `replay` where the feeds are played.
    fn greeted(home: &Path, desks: &[&str], said: &Value) -> Self {
        let mut child = Command::new(env!("CARGO_BIN_EXE_taji-gex"))
            .env_clear()
            .env("HOME", home)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .unwrap();
        let stdout = child.stdout.take().unwrap();
        let (tx, lines) = channel();
        std::thread::spawn(move || {
            for text in BufReader::new(stdout).lines() {
                let line = serde_json::from_str(&text.unwrap()).unwrap();
                if tx.send(line).is_err() {
                    return;
                }
            }
        });
        let mut k = Self {
            stdin: child.stdin.take(),
            child,
            lines,
            next_id: 1,
        };
        assert_eq!(k.next()["hello"], "taji-plugin/1");
        let mut hello = json!({ "hello": "taji-plugin/1", "taji": "0.3.0", "desks": desks });
        let said = said.as_object().unwrap().clone();
        hello.as_object_mut().unwrap().extend(said);
        k.send(&hello);
        k
    }

    fn send(&mut self, msg: &Value) {
        let stdin = self.stdin.as_mut().unwrap();
        writeln!(stdin, "{msg}").unwrap();
        stdin.flush().unwrap();
    }

    fn call(&mut self, kind: &str, body: Value) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        self.send(&json!({ "id": id, kind: body }));
        id
    }

    fn verb(&mut self, route: &str, desk: &str, args: Value) -> u64 {
        self.call(
            "verb",
            json!({ "route": route, "bindings": { "desk": desk }, "args": args }),
        )
    }

    fn next(&self) -> Value {
        self.lines
            .recv_timeout(WAIT)
            .expect("a line from the plugin")
    }

    /// Answers each ask `answer` gives an answer, keeping every line, until the call `id` is answered.
    fn until_answered(
        &mut self,
        id: u64,
        mut answer: impl FnMut(&Value) -> Vec<Value>,
    ) -> Vec<Value> {
        let mut seen = Vec::new();
        loop {
            let line = self.next();
            if line.get("ask").is_some() {
                for reply in answer(&line) {
                    self.send(&reply);
                }
            }
            let done = line["id"] == id;
            seen.push(line);
            if done {
                return seen;
            }
        }
    }

    /// Its stdin closed and the plugin gone: every line it wrote that no one read.
    fn finish(mut self) -> Vec<Value> {
        drop(self.stdin.take());
        assert!(self.child.wait().unwrap().success());
        self.lines.iter().collect()
    }
}

fn manifest() -> toml::Table {
    include_str!("../taji-plugin.toml").parse().unwrap()
}

/// A watch list is kept in its desk's folder, and a read of a desk's levels
/// prices the newest held snapshot of each symbol that desk watches, read by
/// `scan` as of now; a desk watching nothing reads none, asking nothing.
#[test]
fn levels_read_the_watch_list_of_their_desk() {
    let home = home("levels", &["D1", "D2"]);
    let mut k = Kernel::started(&home, &["D1", "D2"]);

    let id = k.verb(
        "desk/{desk}/taji-gex/watch",
        "D1",
        json!({ "symbols": ["equity:SPY", "equity:SPY"] }),
    );
    assert_eq!(
        k.next(),
        json!({ "changed": { "path": "desk/D1/taji-gex/levels" } })
    );
    assert_eq!(
        k.next(),
        json!({ "field": { "node": "desk/D1", "key": "taji-gex", "value": { "watching": ["equity:SPY"] } } })
    );
    assert_eq!(
        k.next(),
        json!({ "search": { "desk": "D1", "texts": ["gex", "gamma", "equity:SPY", "SPY"], "found": "GEX of SPY" } })
    );
    assert_eq!(k.next(), json!({ "record": { "chains": ["equity:SPY"] } }));
    assert_eq!(
        k.next(),
        json!({ "id": id, "ok": { "symbols": ["equity:SPY"] } })
    );
    let kept: Value =
        serde_json::from_slice(&std::fs::read(home.join("desks/D1/watch.json")).unwrap()).unwrap();
    assert_eq!(kept, json!({ "symbols": ["equity:SPY"] }));
    assert!(!home.join("desks/D2/watch.json").exists());

    let id = k.call(
        "node",
        json!({ "path": LEVELS, "bindings": { "desk": "D1" }, "query": {} }),
    );
    let seen = k.until_answered(id, |ask| {
        let n = &ask["ask"];
        if ask.get("held").is_some() {
            assert_eq!(
                ask["held"],
                json!({ "product": "chains", "symbols": ["equity:SPY"] })
            );
            return vec![json!({ "ask": n, "ok": { "rows": [held_row("equity:SPY", &[MON, TUE])] } })];
        }
        assert_eq!(
            ask["scan"],
            json!({ "product": "chains", "symbols": ["equity:SPY"], "at": end(TUE), "from": ny(MON), "words": { "strikes": "all" }, "credit": 16 })
        );
        vec![
            json!({ "ask": n, "ok": { "scan": 0 } }),
            json!({ "scan": 0, "seq": 1, "symbol": "equity:SPY", "knowable_utc": 1, "rows": [chain_row(close(MON), true)] }),
            json!({ "scan": 0, "seq": 2, "symbol": "equity:SPY", "knowable_utc": 1, "rows": [chain_row(close(TUE), false)] }),
            json!({ "scan": 0, "end": null, "missing": [] }),
        ]
    });
    let answer = seen.last().unwrap();
    let symbols = answer["ok"]["symbols"].as_array().unwrap();
    assert_eq!(symbols.len(), 1, "{answer}");
    assert_eq!(symbols[0]["symbol"], "equity:SPY");
    assert_eq!(symbols[0]["levels"]["ts_utc"], close(TUE), "{answer}");
    assert!(
        symbols[0]["levels"]["net"].as_f64().unwrap() < 0.0,
        "{answer}"
    );
    assert_eq!(answer["ok"]["backfill"], Value::Null);

    let flip = seen.iter().find(|l| l.get("event").is_some()).unwrap();
    assert_eq!(flip["event"]["title"], "SPY: dealer gamma turned negative");
    assert_eq!(flip["event"]["node"], "desk/D1/taji-gex/levels");
    assert_eq!(flip["event"]["notice"], true);

    let id = k.call(
        "node",
        json!({ "path": LEVELS, "bindings": { "desk": "D2" }, "query": {} }),
    );
    assert_eq!(
        k.next(),
        json!({ "id": id, "ok": { "symbols": [], "backfill": null } })
    );
    k.finish();
    let _ = std::fs::remove_dir_all(&home);
}

/// The recorder holds the chain of every symbol any desk watches: each watch
/// names the union to it when the union moves, and the first call of a run
/// names the lists kept before it.
#[test]
fn the_watched_symbols_of_every_desk_are_named_to_the_recorder() {
    let home = home("record", &["D1", "D2"]);
    std::fs::write(
        home.join("desks/D2/watch.json"),
        json!({ "symbols": ["index:$SPX"] }).to_string(),
    )
    .unwrap();
    let mut k = Kernel::started(&home, &["D1", "D2"]);
    let watch = |k: &mut Kernel, desk: &str, symbols: Value| {
        let id = k.verb(
            "desk/{desk}/taji-gex/watch",
            desk,
            json!({ "symbols": symbols }),
        );
        k.until_answered(id, |_| vec![])
            .into_iter()
            .filter_map(|l| l.get("record").cloned())
            .collect::<Vec<_>>()
    };
    assert_eq!(
        watch(&mut k, "D1", json!(["equity:SPY"])),
        [
            json!({ "chains": ["index:$SPX"] }),
            json!({ "chains": ["equity:SPY", "index:$SPX"] })
        ]
    );
    assert_eq!(
        watch(&mut k, "D2", json!(["equity:SPY"])),
        [json!({ "chains": ["equity:SPY"] })]
    );
    assert_eq!(watch(&mut k, "D1", json!([])), Vec::<Value>::new());
    assert_eq!(watch(&mut k, "D2", json!([])), [json!({ "chains": [] })]);
    k.finish();
    let _ = std::fs::remove_dir_all(&home);
}

/// Past 64 watched symbols, the first 64 are named to the recorder, not none.
#[test]
fn the_recorder_is_named_the_first_64_watched_symbols() {
    let desks: Vec<String> = (1..=9).map(|d| format!("D{d}")).collect();
    let desks: Vec<&str> = desks.iter().map(String::as_str).collect();
    let home = home("record-64", &desks);
    let mut all = Vec::new();
    for (d, desk) in desks.iter().enumerate() {
        let symbols: Vec<String> = (0..8).map(|i| format!("equity:S{d}{i}")).collect();
        std::fs::write(
            home.join(format!("desks/{desk}/watch.json")),
            json!({ "symbols": symbols }).to_string(),
        )
        .unwrap();
        all.extend(symbols);
    }
    all.sort();
    let mut k = Kernel::started(&home, &desks);
    let id = k.verb(
        "desk/{desk}/taji-gex/watch",
        "D1",
        json!({ "symbols": ["equity:S00"] }),
    );
    let said: Vec<Value> = k
        .until_answered(id, |_| vec![])
        .into_iter()
        .filter_map(|l| l.get("record").cloned())
        .collect();
    assert_eq!(said[0], json!({ "chains": all[..64] }));
    k.finish();
    let _ = std::fs::remove_dir_all(&home);
}

/// A watched symbol of no held chain day says what is missing.
#[test]
fn a_watched_symbol_of_no_held_day_says_so() {
    let home = home("no-day", &["D1"]);
    let mut k = Kernel::started(&home, &["D1"]);
    let id = k.verb(
        "desk/{desk}/taji-gex/watch",
        "D1",
        json!({ "symbols": ["equity:SPY"] }),
    );
    k.until_answered(id, |_| vec![]);
    let id = k.call(
        "node",
        json!({ "path": LEVELS, "bindings": { "desk": "D1" }, "query": {} }),
    );
    let seen = k.until_answered(id, |ask| {
        assert!(
            ask.get("scan").is_none(),
            "nothing held, nothing scanned: {ask}"
        );
        vec![json!({ "ask": ask["ask"], "ok": { "rows": [] } })]
    });
    let row = &seen.last().unwrap()["ok"]["symbols"][0];
    assert_eq!(row["levels"], Value::Null);
    assert_eq!(row["missing"]["status"], 409, "{row}");
    assert_eq!(row["missing"]["error"], "not_held", "{row}");
    k.finish();
    let _ = std::fs::remove_dir_all(&home);
}

/// A flip already told is not told again.
#[test]
fn a_flip_is_told_once() {
    let home = home("flip", &["D1"]);
    std::fs::write(
        home.join("desks/D1/watch.json"),
        r#"{"symbols":["equity:SPY"]}"#,
    )
    .unwrap();
    let mut k = Kernel::started(&home, &["D1"]);
    let mut events = 0;
    for _ in 0..2 {
        let id = k.call(
            "node",
            json!({ "path": LEVELS, "bindings": { "desk": "D1" }, "query": {} }),
        );
        let seen = k.until_answered(id, |ask| {
            let n = &ask["ask"];
            if ask.get("held").is_some() {
                return vec![json!({ "ask": n, "ok": { "rows": [held_row("equity:SPY", &[MON, TUE])] } })];
            }
            let s = n.as_u64().unwrap();
            vec![
                json!({ "ask": n, "ok": { "scan": s } }),
                json!({ "scan": s, "seq": 1, "symbol": "equity:SPY", "knowable_utc": 1, "rows": [chain_row(close(MON), false)] }),
                json!({ "scan": s, "seq": 2, "symbol": "equity:SPY", "knowable_utc": 1, "rows": [chain_row(close(TUE), true)] }),
                json!({ "scan": s, "end": null, "missing": [] }),
            ]
        });
        events += seen.iter().filter(|l| l.get("event").is_some()).count();
    }
    assert_eq!(events, 1);
    k.finish();
    let _ = std::fs::remove_dir_all(&home);
}

/// A day whose newest read was one expiry's: the row prices every expiry held that day, so its
/// sign is the whole chain's and no flip is told. At 500 on 16 June's close, 20% and 4%,
/// phi(d1) / (S sigma sqrt(T)) x OI x 100 x S^2 x 0.01 of 5000 calls 31 days out, less 1000 puts
/// 10 days out, is 11,028,007.97; the puts alone are -6,018,123.21.
#[test]
fn a_read_of_one_expiry_flips_no_sign() {
    let home = home("one-expiry", &["D1"]);
    std::fs::write(
        home.join("desks/D1/watch.json"),
        r#"{"symbols":["equity:SPY"]}"#,
    )
    .unwrap();
    let mut k = Kernel::started(&home, &["D1"]);
    let mut store = Store::new(&[("equity:SPY", &[MON, TUE])], |_, day| {
        let calls = |at: i64| {
            let mut row = chain_row(at, true);
            row["open_interest"] = json!("5000");
            row
        };
        let puts = |at: i64| {
            let mut row = chain_row(at, false);
            row["expiry"] = json!("2026-06-26");
            row
        };
        if day == MON {
            vec![calls(close(MON))]
        } else {
            let eleven = close(TUE) - 5 * 3600;
            vec![calls(eleven), puts(eleven), puts(close(TUE))]
        }
    });
    let id = k.call(
        "node",
        json!({ "path": LEVELS, "bindings": { "desk": "D1" }, "query": {} }),
    );
    let seen = k.until_answered(id, |ask| store.answer(ask));
    let levels = &seen.last().unwrap()["ok"]["symbols"][0]["levels"];
    assert_eq!(levels["ts_utc"], close(TUE), "{levels}");
    let net = levels["net"].as_f64().unwrap();
    assert!((net / 11_028_007.968_100_548 - 1.0).abs() < 1e-9, "{net}");
    assert!(seen.iter().all(|l| l.get("event").is_none()), "{seen:?}");
    k.finish();
    let _ = std::fs::remove_dir_all(&home);
}

/// `backfill` is an `answers = "changes"` verb, so the kernel answers it 202
/// and holds it open while the process works: it quotes each weekday from
/// `from` up to the newest day held that the store does not hold, then buys
/// them, inside that call, and stops at a buy after which the store holds no
/// chain of its day, as every buy of a past day is on `/fetch`, which buys a
/// chain as of now: no day is reported bought. It reads the held days back by
/// `scan`, keeps the outcome in the desk's folder and names the levels node
/// changed; its busy item shows until then, and the call is answered last.
#[test]
fn backfill_answers_202_and_shows_busy_until_it_ends() {
    let verbs = manifest()["kernel"]["verbs"].as_array().unwrap().clone();
    let backfill = verbs
        .iter()
        .find(|v| v["route"].as_str() == Some("desk/{desk}/taji-gex/backfill"))
        .unwrap();
    assert_eq!(backfill["answers"].as_str(), Some("changes"));
    let nodes = manifest()["kernel"]["nodes"].as_array().unwrap().clone();
    assert_eq!(
        nodes[0]["path"].as_str(),
        Some(LEVELS),
        "a 202 names the first node"
    );

    let home = home("backfill", &["D1"]);
    let mut k = Kernel::started(&home, &["D1"]);
    let id = k.verb(
        "desk/{desk}/taji-gex/backfill",
        "D1",
        json!({ "symbol": "equity:SPY", "from": ny(MON) }),
    );
    let mut store = Store::new(&[("equity:SPY", &[MON, THU])], |_, day| {
        let at = if day == WED {
            close(WED) - 3600
        } else {
            close(day)
        };
        vec![chain_row(at, true)]
    });
    let seen = k.until_answered(id, |ask| store.answer(ask));
    let buys: Vec<Value> = (store.asks.iter())
        .filter_map(|a| a.get("buy").cloned())
        .collect();
    let spy = || vec!["equity:SPY".to_owned()];
    assert_eq!(
        store.scans(),
        [(spy(), ny(MON), end(MON)), (spy(), ny(THU), end(THU))]
    );

    assert!(buys.iter().all(|b| b["call"] == id), "{buys:?}");
    let day = |d: Date, dry_run: bool| {
        json!({ "call": id, "product": "chains", "dry_run": dry_run,
            "query": { "symbols": "equity:SPY", "from": ny(d), "at": end(d) } })
    };
    assert_eq!(buys, [day(TUE, true), day(WED, true), day(TUE, false)]);

    let (answer, before) = seen.split_last().unwrap();
    let busy: Vec<&Value> = before.iter().filter_map(|l| l.get("busy")).collect();
    let (last, working) = busy.split_last().unwrap();
    assert_eq!(*last, &json!({ "items": [] }));
    assert!(!working.is_empty());
    for b in working {
        let items = b["items"].as_array().unwrap();
        assert_eq!(items.len(), 1, "{b}");
        assert!(
            items[0].as_str().unwrap().starts_with("backfill SPY"),
            "{b}"
        );
    }
    assert!(
        before[0].get("busy").is_some(),
        "busy before any ask: {}",
        before[0]
    );
    assert_eq!(
        before[before.len() - 2],
        json!({ "changed": { "path": "desk/D1/taji-gex/levels" } })
    );

    let refused = &answer["refusal"];
    assert_eq!(answer["id"], id, "{answer}");
    assert_eq!(
        refused,
        &json!({ "status": 502, "error": "not_landed", "reason":
            "a buy of equity:SPY's chain of 2026-06-16 was answered, but Taji holds no chain of that day after it" })
    );
    let outcome: Value =
        serde_json::from_slice(&std::fs::read(home.join("desks/D1/backfill.json")).unwrap())
            .unwrap();
    assert_eq!(outcome["bought"], json!([]));
    assert_eq!(outcome["held"], json!(["2026-06-15", "2026-06-18"]));
    assert_eq!(outcome["at"], end(THU));
    assert_eq!(outcome["quote_usd"], "0.50");
    assert_eq!(&outcome["refused"], refused);
    let days: Vec<(&str, i64)> = (outcome["days"].as_array().unwrap().iter())
        .map(|d| (d["date"].as_str().unwrap(), d["ts_utc"].as_i64().unwrap()))
        .collect();
    assert_eq!(
        days,
        [("2026-06-15", close(MON)), ("2026-06-18", close(THU))]
    );
    k.finish();
    let _ = std::fs::remove_dir_all(&home);
}

/// A buy the kernel refuses ends the backfill: nothing more is bought, the
/// outcome names the refusal, the busy item goes, and the call answers it.
#[test]
fn a_refused_buy_ends_the_backfill_naming_it() {
    let home = home("refused", &["D1"]);
    let mut k = Kernel::started(&home, &["D1"]);
    let id = k.verb(
        "desk/{desk}/taji-gex/backfill",
        "D1",
        json!({ "symbol": "equity:SPY", "from": ny(MON) }),
    );
    let budget = json!({ "status": 402, "error": "budget",
        "reason": "the data budget of taji-gex refuses $0.25, $0 spent of $0; raise it in Taji's window: Plugins" });
    let mut buys = 0;
    let mut store = Store::new(&[("equity:SPY", &[THU])], |_, day| {
        vec![chain_row(close(day), true)]
    });
    let seen = k.until_answered(id, |ask| {
        if ask.get("buy").is_some() {
            buys += 1;
            return vec![json!({ "ask": ask["ask"], "refusal": budget })];
        }
        store.answer(ask)
    });
    assert_eq!(buys, 1);
    let (answer, before) = seen.split_last().unwrap();
    assert_eq!(answer, &json!({ "id": id, "refusal": budget }));
    let busy: Vec<&Value> = before.iter().filter_map(|l| l.get("busy")).collect();
    assert_eq!(busy.last(), Some(&&json!({ "items": [] })));
    let kept: Value =
        serde_json::from_slice(&std::fs::read(home.join("desks/D1/backfill.json")).unwrap())
            .unwrap();
    assert_eq!(kept["refused"], budget);
    assert_eq!(kept["bought"], json!([]));
    k.finish();
    let _ = std::fs::remove_dir_all(&home);
}

/// With no chain of the symbol held there is no day to backfill up to: the
/// plugin reads no clock. The refusal is kept as the outcome, and nothing is bought.
#[test]
fn a_backfill_with_nothing_held_is_refused() {
    let home = home("unheld", &["D1"]);
    let mut k = Kernel::started(&home, &["D1"]);
    let id = k.verb(
        "desk/{desk}/taji-gex/backfill",
        "D1",
        json!({ "symbol": "equity:SPY", "from": ny(MON) }),
    );
    let seen = k.until_answered(id, |ask| {
        assert!(ask.get("held").is_some(), "only held is asked: {ask}");
        vec![json!({ "ask": ask["ask"], "ok": { "rows": [] } })]
    });
    let answer = seen.last().unwrap();
    assert_eq!(answer["refusal"]["status"], 409, "{answer}");
    assert_eq!(answer["refusal"]["error"], "fetch_first", "{answer}");
    let kept: Value =
        serde_json::from_slice(&std::fs::read(home.join("desks/D1/backfill.json")).unwrap())
            .unwrap();
    assert_eq!(kept["refused"], answer["refusal"]);
    assert_eq!(kept["bought"], json!([]));
    k.finish();
    let _ = std::fs::remove_dir_all(&home);
}

/// A desk whose records Taji does not keep, for want of its folder or on a
/// boot that keeps none, has no watch list and buys nothing: both verbs are
/// refused before any ask. Where an earlier boot made it a folder, as under a
/// snapshot, the folder's records are left as they were.
#[test]
fn a_desk_whose_records_are_not_kept_is_refused_and_an_earlier_boots_folder_left_alone() {
    let list = r#"{"symbols":["equity:SPY"]}"#;
    let boots: [(&str, &[&str], bool, Value); 2] = [
        ("folderless", &[], true, json!(["equity:SPY"])),
        ("snapshot", &["D1"], false, json!([])),
    ];
    for (boot, folders, records, symbols) in boots {
        let home = home(boot, folders);
        let watch = home.join("desks/D1/watch.json");
        if !folders.is_empty() {
            std::fs::write(&watch, list).unwrap();
        }
        let mut k = Kernel::greeted(&home, &["D1"], &json!({ "records": records }));
        let watching = ("desk/{desk}/taji-gex/watch", json!({ "symbols": symbols }));
        for (route, args) in [
            watching.clone(),
            (
                "desk/{desk}/taji-gex/backfill",
                json!({ "symbol": "equity:SPY", "from": ny(MON) }),
            ),
            // Its answer is the next line only if the backfill's refusal was the last it said.
            watching,
        ] {
            let id = k.verb(route, "D1", args);
            let answer = k.next();
            assert_eq!(answer["id"], id, "{boot}: {answer}");
            assert_eq!(answer["refusal"]["status"], 409, "{boot}: {answer}");
            assert_eq!(answer["refusal"]["error"], "no_records", "{boot}: {answer}");
        }
        assert_eq!(k.finish(), Vec::<Value>::new(), "{boot}");
        if !folders.is_empty() {
            assert_eq!(std::fs::read_to_string(&watch).unwrap(), list, "{boot}");
        }
        assert!(!home.join("desks/D1/backfill.json").exists(), "{boot}");
        let _ = std::fs::remove_dir_all(&home);
    }
}

/// Every scan ask a read of `store`'s desk levels made reached only days each
/// of its symbols holds.
fn scans_reach_only_held_days(store: &Store) {
    for (symbols, from, at) in store.scans() {
        for symbol in &symbols {
            let held = &store.held[symbol];
            let unheld: Vec<Date> = (reached(from, at).into_iter())
                .filter(|d| session(*d) && !held.contains(d))
                .collect();
            assert!(
                unheld.is_empty(),
                "{symbol}'s scan from {from} at {at} reaches {unheld:?}"
            );
        }
    }
}

/// The kernel's store-only read of a span holding a day it lacks answers none
/// of that symbol's rows, so a desk's levels scan only the days each symbol
/// holds: SPY's two newest days with the day between them unheld, and SPX's
/// newest day older than SPY's.
#[test]
fn levels_scan_only_the_days_the_store_holds() {
    let home = home("held-only", &["D1"]);
    std::fs::write(
        home.join("desks/D1/watch.json"),
        r#"{"symbols":["equity:SPY","index:$SPX"]}"#,
    )
    .unwrap();
    let mut k = Kernel::started(&home, &["D1"]);
    let mut store = Store::new(
        &[("equity:SPY", &[MON, WED]), ("index:$SPX", &[MON, TUE])],
        |symbol, day| vec![chain_row(close(day), symbol == "index:$SPX" || day == MON)],
    );
    let id = k.call(
        "node",
        json!({ "path": LEVELS, "bindings": { "desk": "D1" }, "query": {} }),
    );
    let seen = k.until_answered(id, |ask| store.answer(ask));
    scans_reach_only_held_days(&store);
    let answer = &seen.last().unwrap()["ok"]["symbols"];
    assert_eq!(answer[0]["symbol"], "equity:SPY", "{answer}");
    assert_eq!(answer[0]["levels"]["ts_utc"], close(WED), "{answer}");
    assert_eq!(answer[0]["missing"], Value::Null, "{answer}");
    assert_eq!(answer[1]["symbol"], "index:$SPX", "{answer}");
    assert_eq!(answer[1]["levels"]["ts_utc"], close(TUE), "{answer}");
    let flips: Vec<&Value> = seen.iter().filter_map(|l| l.get("event")).collect();
    assert_eq!(flips.len(), 1, "{flips:?}");
    assert_eq!(flips[0]["title"], "SPY: dealer gamma turned negative");
    k.finish();
    let _ = std::fs::remove_dir_all(&home);
}

/// A held day the store answers no rows for names why beside its symbol.
#[test]
fn a_held_symbol_the_scan_names_missing_says_why() {
    let home = home("unreadable", &["D1"]);
    std::fs::write(
        home.join("desks/D1/watch.json"),
        r#"{"symbols":["equity:SPY"]}"#,
    )
    .unwrap();
    let mut k = Kernel::started(&home, &["D1"]);
    let mut store = Store::new(&[("equity:SPY", &[MON])], |_, day| {
        vec![chain_row(close(day), true)]
    });
    store.unreadable.insert("equity:SPY".to_owned());
    let id = k.call(
        "node",
        json!({ "path": LEVELS, "bindings": { "desk": "D1" }, "query": {} }),
    );
    let seen = k.until_answered(id, |ask| store.answer(ask));
    let entry = &seen.last().unwrap()["ok"]["symbols"][0];
    assert_eq!(entry["levels"], Value::Null, "{entry}");
    assert_eq!(
        entry["missing"],
        json!({ "status": 500, "error": "unreadable", "reason": "a held row is off its shape" })
    );
    k.finish();
    let _ = std::fs::remove_dir_all(&home);
}

/// On a kernel whose `/fetch` buys the chain day it is asked, which none
/// does yet, a day is bought once the store holds it, and a backfill whose
/// buys leave days unheld reads back the days the store holds after them,
/// not a span over the days it lacks.
#[test]
fn a_backfill_reads_back_the_days_held_after_its_buys() {
    let home = home("read-back", &["D1"]);
    let mut k = Kernel::started(&home, &["D1"]);
    let id = k.verb(
        "desk/{desk}/taji-gex/backfill",
        "D1",
        json!({ "symbol": "equity:SPY", "from": ny(MON) }),
    );
    let budget = json!({ "status": 402, "error": "budget", "reason": "the data budget of taji-gex is spent" });
    let mut store = Store::new(&[("equity:SPY", &[MON, FRI])], |_, day| {
        vec![chain_row(close(day), true)]
    });
    store.sells_days = true;
    let seen = k.until_answered(id, |ask| {
        let buy = ask.get("buy");
        if buy.is_some_and(|b| b["dry_run"] == false && b["query"]["from"] == ny(WED)) {
            return vec![json!({ "ask": ask["ask"], "refusal": budget })];
        }
        store.answer(ask)
    });
    scans_reach_only_held_days(&store);
    let outcome = &seen.last().unwrap()["refusal"];
    assert_eq!(outcome, &budget);
    let kept: Value =
        serde_json::from_slice(&std::fs::read(home.join("desks/D1/backfill.json")).unwrap())
            .unwrap();
    assert_eq!(kept["bought"], json!(["2026-06-16"]));
    let days: Vec<&str> = (kept["days"].as_array().unwrap().iter())
        .map(|d| d["date"].as_str().unwrap())
        .collect();
    assert_eq!(days, ["2026-06-15", "2026-06-16", "2026-06-19"], "{kept}");
    assert_eq!(kept["missing"], json!([]), "{kept}");
    k.finish();
    let _ = std::fs::remove_dir_all(&home);
}

/// A backfill buys at most `BACKFILL_DAYS` days a call, so it fits inside
/// the call's 30 minutes: a longer one is refused before any quote, naming
/// the `from` that buys the newest of them.
#[test]
fn a_backfill_past_its_days_is_refused_before_any_quote() {
    let home = home("too-long", &["D1"]);
    let mut k = Kernel::started(&home, &["D1"]);
    let from = ny(Date::constant(1970, 1, 2));
    let id = k.verb(
        "desk/{desk}/taji-gex/backfill",
        "D1",
        json!({ "symbol": "equity:SPY", "from": from }),
    );
    let mut store = Store::new(&[("equity:SPY", &[FRI])], |_, day| {
        vec![chain_row(close(day), true)]
    });
    let seen = k.until_answered(id, |ask| store.answer(ask));
    assert!(
        store.asks.iter().all(|a| a.get("held").is_some()),
        "{:?}",
        store.asks
    );
    let refusal = &seen.last().unwrap()["refusal"];
    assert_eq!(refusal["status"], 400, "{refusal}");
    assert_eq!(refusal["error"], "bad_args", "{refusal}");
    assert!(
        refusal["reason"].as_str().unwrap().contains("2026-05-22"),
        "{refusal}"
    );
    k.finish();
    let _ = std::fs::remove_dir_all(&home);
}

/// What a live sub of SPY's levels tells of a chain with no quote and then a priced one, where
/// `store` answers what Taji holds, and the queries its chain was read by. A `large` chain is over one
/// answer's 16 MiB; a `replay` plays the feed from a recording.
fn told_live(name: &str, mut store: Store, large: bool, replay: bool) -> (Vec<Value>, Vec<String>) {
    let home = home(name, &[]);
    let mut k = Kernel::greeted(&home, &[], &json!({ "records": true, "replay": replay }));
    k.call(
        "subscribe",
        json!({ "subs": [{ "sub": 3, "source": "taji-gex", "product": "taji-gex.levels",
            "class": "equity", "asked": "SPY" }] }),
    );
    let (mut told, mut chains) = (Vec::new(), Vec::new());
    while told.iter().all(|line: &Value| line.get("push").is_none()) {
        let line = k.next();
        if line.get("stream").is_some() {
            k.send(&json!({ "ask": line["ask"], "ok": { "feed": 1 } }));
            for (seq, row) in [(1, unquoted(FRI)), (2, chain_row(close(FRI), true))] {
                k.send(
                    &json!({ "feed": 1, "seq": seq, "knowable_utc": close(FRI), "rows": [row] }),
                );
            }
        } else if let Some(get) = line.get("get") {
            let query = get["query"].as_str().unwrap();
            let chain = get["product"] == "chains";
            if chain {
                chains.push(query.to_owned());
            }
            let ask = &line["ask"];
            k.send(&if chain && large && !query.contains("dte_") {
                json!({ "ask": ask, "refusal": { "status": 413, "error": "too_large", "reason": "over 16 MiB" } })
            } else {
                json!({ "ask": ask, "ok": { "rows": [], "knowable_utc": close(FRI) } })
            });
        } else if line.get("ask").is_some() {
            store.answer(&line).iter().for_each(|reply| k.send(reply));
        } else if line.get("shut").is_some() || line.get("push").is_some() {
            told.push(line);
        }
    }
    k.finish();
    (told, chains)
}

/// The day's one read of the chain, at every strike.
const WHOLE: &str = "symbols=equity%3ASPY&strikes=all";

/// SPY's one contract at `day`'s close with no quote to price.
fn unquoted(day: Date) -> Value {
    let mut row = chain_row(close(day), true);
    row["iv"] = Value::Null;
    row
}

/// A live chain with no quote says so where Taji holds no day that draws, a day held while
/// unquoted among them; levels of an earlier day stand unsaid. Once quoted it is read whole, one too
/// large for an answer in two windows of expiries, and one played from a recording as of its batch.
#[test]
fn a_live_chain_says_why_while_nothing_is_drawn_and_is_then_read_whole() {
    let shut = json!({ "shut": { "sub": 3, "reason": "Most of this symbol's options have no quotes right now, so GEX has no levels to draw. They draw once its options are quoted." } });
    let window = |days: &str| format!("{WHOLE}&dte_from={days}");
    let windows = [
        WHOLE.to_owned(),
        window("0&dte_to=14"),
        window("15&dte_to=60"),
    ];
    let played = [format!("{WHOLE}&at={}", close(FRI))];
    let empty = || Store::new(&[], |_, _| Vec::new());
    let bare = Store::new(&[("equity:SPY", &[THU])], |_, day| vec![unquoted(day)]);
    let drawn = Store::new(&[("equity:SPY", &[WED, THU])], |_, day| match day {
        THU => vec![unquoted(day)],
        _ => vec![chain_row(close(day), true)],
    });
    for (name, store, large, said, reads) in [
        ("none-held", empty(), false, true, &windows[..1]),
        ("unquoted-held", bare, false, true, &windows[..1]),
        ("priced-held", drawn, false, false, &windows[..1]),
        ("large", empty(), true, true, &windows[..]),
        ("played", empty(), false, true, &played[..]),
    ] {
        println!("{name}");
        let (told, read) = told_live(name, store, large, name == "played");
        let (drawn, before) = told.split_last().unwrap();
        assert!(drawn.get("push").is_some(), "{name}: {told:?}");
        let said: &[Value] = if said {
            std::slice::from_ref(&shut)
        } else {
            &[]
        };
        assert_eq!((before, &read[..]), (said, reads), "{name}");
    }
}
