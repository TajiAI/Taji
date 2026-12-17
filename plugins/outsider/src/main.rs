//! The outsider: a process data source built against `schema/taji.json`
//! alone, following its `$defs` `Hello`, `HelloAnswer`, `KernelMessage` (the
//! `read` call, `ReadAsk`; the `subscribe` call, `SubAsk`), `PluginMessage`
//! (`push`, `end`), `IndexDailyRow`, `QuoteRow`, and `Product` and `ProductRow`
//! for its own `outsider.levels`. It answers `index_daily` of every symbol
//! `rows.json` holds with its rows inside the ask's `[from, to)`, and
//! `outsider.levels` with three rows per day of `$TOY`, the day's close less
//! 0.25, the close, and the close plus 0.25 ([`LADDER`]); of `crypto:TOY/USD`,
//! the last close's three rows at each UTC midnight inside the ask's span.
//! It appends each `subscribe`'s subs to `subs.log` in its `HOME` and every
//! 200 ms pushes each quotes sub one quote, the bid rising a cent a push from
//! `rows.json`'s last close and the ask 0.02 above it, and each
//! `outsider.levels` sub the last close's three rows stamped now; `$BAD` is
//! read and pushed rows with a key their row lacks, and `$NOPE` is ended 404. Its verb `outsider/ask` sends the kernel a `get` ask of its
//! body and answers with the ask's answer as received; the loop keeps
//! answering calls while an ask waits, since the kernel may answer it
//! through this source's own `read`.

#![forbid(unsafe_code)]

use std::collections::HashMap;
use std::io::{BufRead, Write};
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde_json::{Value, json};

type Refused = (u16, &'static str, String);

/// Each open sub, `(sub, product, asked)`.
type Subs = Arc<Mutex<Vec<(u64, String, String)>>>;

/// `outsider.levels`' three rows around a close: cents off it and the size resting there.
const LADDER: [(i64, Option<f64>); 3] = [(-25, Some(100.0)), (0, None), (25, Some(250.0))];

/// A price in cents as a decimal string.
fn price(cents: i64) -> String {
    format!("{}.{:02}", cents / 100, cents % 100)
}

/// `outsider.levels`' rows at `ts_utc` around `cents`; `bad`, each with a key its row lacks.
fn ladder(ts_utc: i64, cents: i64, bad: bool) -> Vec<Value> {
    (LADDER.iter())
        .map(|&(off, size)| {
            let mut row = json!({ "ts_utc": ts_utc, "price": price(cents + off), "size": size });
            if bad {
                row["level"] = json!(off);
            }
            row
        })
        .collect()
}

/// A close, a decimal string, as cents.
fn cents(close: &Value) -> i64 {
    close
        .as_str()
        .and_then(|close| close.parse::<f64>().ok())
        .map_or(0, |close| (close * 100.0).round() as i64)
}

/// One line, whole, from either thread.
fn send(line: &Value) {
    let mut out = std::io::stdout().lock();
    writeln!(out, "{line}")
        .and_then(|()| out.flush())
        .expect("stdout");
}

fn main() {
    let text = std::fs::read_to_string("rows.json").expect("rows.json in the working directory");
    let rows: Vec<Value> = serde_json::from_str(&text).expect("rows.json is an array of rows");
    let last = rows.last().map_or(0, |row| cents(&row["close"]));
    let log = Path::new(&std::env::var("HOME").expect("HOME")).join("subs.log");
    send(&json!({ "hello": "taji-plugin/1", "id": "outsider", "version": "0.1.0" }));
    let subs = Subs::default();
    let pushed = subs.clone();
    std::thread::spawn(move || push(&pushed, last));
    let mut lines = std::io::stdin().lock().lines();
    lines.next();
    // Each ask in flight: its number, and the `outsider/ask` call it answers.
    let (mut next, mut asks) = (0u64, HashMap::new());
    for line in lines.map_while(Result::ok) {
        let Ok(Value::Object(mut msg)) = serde_json::from_str(&line) else {
            continue;
        };
        if let Some(ask) = msg.remove("ask").and_then(|n| n.as_u64()) {
            if let Some(id) = asks.remove(&ask) {
                send(&json!({ "id": id, "ok": msg }));
            }
            continue;
        }
        let Some(id) = msg.get("id").and_then(Value::as_u64) else {
            continue;
        };
        if let Some(verb) = msg.get("verb").filter(|v| v["route"] == "outsider/ask") {
            send(&json!({ "ask": next, "get": verb["args"] }));
            asks.insert(next, id);
            next += 1;
            continue;
        }
        let mut ends = Vec::new();
        let answer = match (msg.get("read"), msg.get("subscribe")) {
            (Some(ask), _) => read(&rows, ask),
            (_, Some(set)) => {
                ends = subscribe(&subs, &log, &set["subs"]);
                Ok(json!({}))
            }
            _ => Err((
                400,
                "unknown_kind",
                "the outsider answers read and subscribe calls and outsider/ask only".into(),
            )),
        };
        send(&match answer {
            Ok(ok) => json!({ "id": id, "ok": ok }),
            Err((status, error, reason)) => {
                json!({ "id": id, "refusal": { "status": status, "error": error, "reason": reason } })
            }
        });
        for sub in ends {
            let end = json!({ "sub": sub, "status": 404,
                "reason": "the outsider lists no index:$NOPE" });
            send(&json!({ "end": end }));
        }
    }
}

/// `set` as the open subs, replacing the last, and one line of `subs.log`;
/// the subs of `$NOPE`, to end.
fn subscribe(subs: &Subs, log: &Path, set: &Value) -> Vec<u64> {
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(log)
        .expect("subs.log in HOME");
    writeln!(file, "{set}").expect("subs.log");
    type Open = Vec<(u64, String, String)>;
    let (nope, open): (Open, Open) = (set.as_array().into_iter())
        .flatten()
        .filter_map(|s| {
            let word = |key: &str| Some(s[key].as_str()?.to_string());
            Some((s["sub"].as_u64()?, word("product")?, word("asked")?))
        })
        .partition(|(.., asked)| asked == "$NOPE");
    *subs.lock().expect("subs") = open;
    nope.into_iter().map(|(sub, ..)| sub).collect()
}

/// Every 200 ms, each open sub's rows.
fn push(subs: &Subs, last: i64) {
    for n in 1..=i64::MAX {
        std::thread::sleep(Duration::from_millis(200));
        let bid = last + n;
        // Built on the schema alone, the outsider has no taji clock: it reads the system's.
        #[allow(clippy::disallowed_methods)]
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_secs() as i64);
        for (sub, product, asked) in subs.lock().expect("subs").clone() {
            let bad = asked == "$BAD";
            let rows = if product == "outsider.levels" {
                ladder(now, last, bad)
            } else {
                let mut row = json!({ "bid_price": price(bid), "ask_price": price(bid + 2) });
                if bad {
                    row["bid"] = json!(price(bid));
                }
                vec![row]
            };
            send(&json!({ "push": { "sub": sub, "rows": rows } }));
        }
    }
}

/// `ask`'s rows inside `[from, to)`, a null bound open: `index_daily` of any
/// symbol `rows.json` holds, or `outsider.levels` of `$TOY` or `$BAD`; or
/// `outsider.levels` of `crypto:TOY/USD`, the last close's three rows at each
/// UTC midnight inside the span, none where a bound is open.
fn read(rows: &[Value], ask: &Value) -> Result<Value, Refused> {
    let levels = ask["product"] == "outsider.levels";
    let asked = ask["asked"].as_str().unwrap_or_default();
    if levels && ask["class"] == "crypto" && asked == "TOY/USD" {
        const DAY: i64 = 86_400;
        let last = rows.last().map_or(0, |row| cents(&row["close"]));
        let span = ask["from"].as_i64().zip(ask["to"].as_i64());
        let rows: Vec<Value> = span
            .map(|(from, to)| {
                ((from + DAY - 1).div_euclid(DAY)..)
                    .map(|day| day * DAY)
                    .take_while(move |&ts| ts < to)
            })
            .into_iter()
            .flatten()
            .flat_map(|ts| ladder(ts, last, false))
            .collect();
        return Ok(json!({ "rows": rows }));
    }
    let listed = if levels {
        asked == "$TOY" || asked == "$BAD"
    } else {
        rows.iter().any(|row| row["symbol"].as_str() == Some(asked))
    };
    if ask["class"] != "index" || !listed {
        return Err((
            404,
            "not_listed",
            format!(
                "the outsider lists no {}:{}",
                ask["class"].as_str().unwrap_or_default(),
                asked
            ),
        ));
    }
    let from = ask["from"].as_i64().unwrap_or(i64::MIN);
    let to = ask["to"].as_i64().unwrap_or(i64::MAX);
    let wanted = if levels { "$TOY" } else { asked };
    let held = rows.iter().filter(|row| {
        row["symbol"].as_str() == Some(wanted)
            && row["ts_utc"]
                .as_i64()
                .is_some_and(|ts| (from..to).contains(&ts))
    });
    if levels {
        let bad = asked == "$BAD";
        let rows: Vec<Value> = held
            .flat_map(|row| {
                ladder(
                    row["ts_utc"].as_i64().unwrap_or_default(),
                    cents(&row["close"]),
                    bad,
                )
            })
            .collect();
        return Ok(json!({ "rows": rows }));
    }
    Ok(json!({ "rows": held.collect::<Vec<_>>() }))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A chart layer reads its product over the view, a `history` read
    /// (`docs/plugins/layer.md`), so `frame_gate.sh`'s layer on
    /// `crypto:TOY/USD` needs a crypto `history` row and rows in its window.
    #[test]
    fn a_crypto_layer_reads_levels_over_its_window() {
        let declared = include_str!("../taji-plugin.toml").lines().any(|line| {
            [
                r#"class = "crypto""#,
                r#"product = "outsider.levels""#,
                r#"span = "history""#,
            ]
            .iter()
            .all(|word| line.contains(word))
        });
        assert!(
            declared,
            "taji-plugin.toml reads no crypto outsider.levels at history"
        );
        let rows: Vec<Value> = serde_json::from_str(include_str!("../rows.json")).unwrap();
        let midnight = 1_764_720_000;
        let ask = json!({ "product": "outsider.levels", "class": "crypto", "asked": "TOY/USD",
            "from": midnight - 3_600, "to": midnight + 3_600 });
        let read = read(&rows, &ask).map_err(|(.., reason)| reason).unwrap();
        let last = cents(&rows.last().unwrap()["close"]);
        assert_eq!(read["rows"], json!(ladder(midnight, last, false)));
    }
}
