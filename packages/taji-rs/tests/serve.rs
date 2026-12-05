//! `serve` against a hand-driven kernel: this test binary, re-executed as
//! `child <mode>`, is the plugin; each test writes the kernel's lines to its
//! stdin and reads the plugin's from its stdout.

use std::io::{BufRead, BufReader, Read, Write};
use std::process::{Child, ChildStdin, Command, ExitStatus, Stdio};
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use taji_sdk::hub::{Bars, Chains, Depth};
use taji_sdk::{Decimal, Map, Plugin, Query, Refusal, Row, Words};

const TOY: &str = r#"id = "toy"
name = "Toy"
version = "0.1.0"
taji = ">=0.1, <0.2"

[process]
run = ["toy"]

[[kernel.verbs]]
route = "toy/say"
description = "Say."
schema = { type = "object" }

[[kernel.verbs]]
route = "toy/get"
description = "Read bars."
schema = { type = "object" }

[[kernel.verbs]]
route = "toy/many"
description = "Read bars nine times at once."
schema = { type = "object" }

[[kernel.verbs]]
route = "toy/stream"
description = "Stream chains."
schema = { type = "object" }

[[kernel.verbs]]
route = "toy/depth"
description = "Stream a folded depth book."
schema = { type = "object" }

[[kernel.verbs]]
route = "toy/at_every"
description = "Ask chains with both at and every."
schema = { type = "object" }

[[kernel.nodes]]
path = "said"
description = "The last text said."

[[sources]]
id = "toy"
reads = [
  { class = "index", product = "toy.levels", span = "history" },
  { class = "index", product = "toy.levels", span = "live", delay_s = 0 },
]

[[products]]
name = "levels"
description = "A level."
shape = "values"
words = [{ name = "dte", type = "int", default = 45, min = 1, max = 730 }]
columns = [{ name = "ts_utc", type = "int" }, { name = "price", type = "decimal", unit = "price" }]
"#;

#[derive(Serialize, Deserialize)]
struct Level {
    ts_utc: i64,
    price: Decimal,
}

struct LevelWords {
    dte: i64,
}

impl Words for LevelWords {
    fn parse(words: &Map<String, Value>) -> Result<Self, Refusal> {
        let bad = || Refusal::new(400, "bad_ask", "dte is an int from 1 to 730");
        let dte = match words.get("dte") {
            None => 45,
            Some(v) => v
                .as_str()
                .and_then(|s| s.parse().ok())
                .filter(|d| (1..=730).contains(d))
                .ok_or_else(bad)?,
        };
        Ok(Self { dte })
    }
}

impl Row for Level {
    const NAME: &'static str = "levels";
    type Words = LevelWords;
}

/// The toy plugin: `toy/say {text}` answers `{said}` and moves the node
/// `said` (and prints, which must reach stderr); `toy/get` reads bars once,
/// `toy/many` nine times at once; `levels` answers history with one row at
/// `from` priced at `dte`, and streams `$LOOP` until ended, `$ONCE` once,
/// refuses `$BAD`.
fn toy(p: &mut Plugin) {
    let said = Arc::new(Mutex::new(None::<String>));
    let set = said.clone();
    p.verb("toy/say", move |_, call| {
        let text = call.args["text"].as_str().unwrap_or_default().to_owned();
        println!("printed {text}");
        *set.lock().unwrap() = Some(text.clone());
        Ok(json!({ "said": text }))
    })
    .node("said", move || {
        said.lock().unwrap().clone().map(Value::from)
    })
    .verb("toy/get", |cx, _| {
        let q = Query::<Bars>::of("index:$SPX")
            .from(1)
            .limit(2)
            .word("timeframe", "1m");
        let b = cx.get(&q)?;
        Ok(json!({
            "n": b.rows.len(),
            "close": b.rows[0].close,
            "knowable_utc": b.knowable_utc,
            "spot": b.spot,
        }))
    })
    .verb("toy/many", |cx, _| {
        let cx: &taji_sdk::Cx = cx;
        let n = std::thread::scope(|s| {
            let calls: Vec<_> = (0..9)
                .map(|_| s.spawn(|| cx.get(&Query::<Bars>::of("index:$SPX")).is_ok()))
                .collect();
            calls
                .into_iter()
                .filter_map(|c| c.join().unwrap().then_some(()))
                .count()
        });
        Ok(json!({ "n": n }))
    })
    .verb("toy/stream", |cx, call| {
        let take = call.args.get("take").and_then(Value::as_u64);
        let mut feed = cx.stream(Chains::of("index:$SPX").every(Duration::from_secs(60)))?;
        let mut batches = Vec::new();
        for batch in &mut feed {
            let contracts: Vec<_> = batch.rows.iter().map(|r| r.contract.clone()).collect();
            batches.push(json!({
                "knowable_utc": batch.knowable_utc,
                "knowable_ms": batch.knowable_ms,
                "symbol": batch.symbol,
                "shut": batch.shut,
                "spot": batch.spot,
                "scope": batch.scope,
                "gap": batch.gap,
                "contracts": contracts,
            }));
            if take.is_some_and(|n| batches.len() as u64 >= n) {
                break;
            }
        }
        let ended = feed.ended().cloned();
        drop(feed);
        Ok(json!({ "batches": batches, "ended": ended }))
    })
    .verb("toy/depth", |cx, _| {
        let q = Depth::of("equity:AAPL")
            .every(Duration::from_millis(250))
            .ticks(5)
            .levels(10);
        let mut batches = Vec::new();
        for batch in cx.stream(q)? {
            batches.push(json!({
                "knowable_utc": batch.knowable_utc,
                "knowable_ms": batch.knowable_ms,
                "symbol": batch.symbol,
                "shut": batch.shut,
                "levels": batch.rows.iter().map(|r| json!([r.level, r.size, r.peak, r.step])).collect::<Vec<_>>(),
            }));
        }
        Ok(json!({ "batches": batches }))
    })
    .verb("toy/at_every", |cx, _| {
        let _ = cx.stream(Chains::of("index:$SPX").at(100).every(Duration::from_secs(60)))?;
        Ok(json!({}))
    });
    p.product::<Level>()
        .history(|_, ask| {
            Ok(vec![Level {
                ts_utc: ask.from,
                price: Decimal::from(ask.words.dte),
            }])
        })
        .live(|cx, sub| {
            let row = || Level {
                ts_utc: 1,
                price: Decimal::from(sub.words().dte),
            };
            match sub.item().asked.as_str() {
                "$LOOP" => {
                    while sub.push(row()).is_ok() {
                        std::thread::sleep(Duration::from_millis(20));
                    }
                    Ok(())
                }
                "$SHUT" => {
                    let _ = sub.shut("vendor down");
                    let _ = sub.push(row());
                    Ok(())
                }
                "$ONCE" => {
                    let _ = sub.push(row());
                    Ok(())
                }
                "$FEED" => {
                    let mut feed =
                        cx.stream(Chains::of(sub.item()).every(Duration::from_secs(60)))?;
                    for batch in &mut feed {
                        let price = batch.spot.unwrap_or_default();
                        if sub
                            .push(Level {
                                ts_utc: batch.knowable_utc,
                                price,
                            })
                            .is_err()
                        {
                            break;
                        }
                    }
                    Ok(())
                }
                _ => Err(Refusal::new(404, "not_listed", "toy streams no $BAD")),
            }
        });
}

/// Each case's manifest tail (after `id` and `version`), registrations, and what stderr names.
type Case = (&'static str, fn(&mut Plugin), &'static str);

const AGREE: [Case; 9] = [
    (
        "",
        |p| {
            p.verb("toy/x", |_, _| Ok(json!({})));
        },
        "verb `toy/x` is registered but no [[kernel.verbs]] row declares it",
    ),
    (
        "[[kernel.verbs]]\nroute = \"toy/x\"\n",
        |_| {},
        "[[kernel.verbs]] declares `toy/x` but no verb is registered",
    ),
    (
        "",
        |p| {
            p.node("n", || None);
        },
        "node `n` is registered but no [[kernel.nodes]] row declares it",
    ),
    (
        "[[kernel.nodes]]\npath = \"n\"\n",
        |_| {},
        "[[kernel.nodes]] declares `n` but no node is registered",
    ),
    (
        "",
        |p| {
            p.product::<Level>().history(|_, _| Ok(vec![]));
        },
        "product `levels` has `history` but no [[sources]] read of `toy.levels` at `history`",
    ),
    (
        "[[sources]]\nid = \"toy\"\nreads = [{ class = \"index\", product = \"toy.levels\", span = \"history\" }]\n",
        |_| {},
        "a [[sources]] read of `toy.levels` at `history` has no `history` registered",
    ),
    (
        "",
        |p| {
            p.product::<Level>().live(|_, _| Ok(()));
        },
        "product `levels` has `live` but no [[sources]] read of `toy.levels` at `live`",
    ),
    (
        "[[sources]]\nid = \"toy\"\nreads = [{ class = \"index\", product = \"toy.levels\", span = \"history\" }, { class = \"index\", product = \"toy.levels\", span = \"live\" }]\n",
        |p| {
            p.product::<Level>().history(|_, _| Ok(vec![]));
        },
        "a [[sources]] read of `toy.levels` at `live` has no `live` registered",
    ),
    (
        "[[products]]\nname = \"levels\"\nshape = \"values\"\n",
        |_| {},
        "[[products]] `levels` has a `shape` but is never registered",
    ),
];

fn child(mode: &str) -> ! {
    if let Some(i) = mode.strip_prefix("agree:") {
        let (tail, build, _) = AGREE[i.parse::<usize>().unwrap()];
        let manifest = format!("id = \"toy\"\nversion = \"0.1.0\"\n{tail}");
        taji_sdk::serve(&manifest, build);
    }
    taji_sdk::serve(TOY, toy)
}

struct Kernel {
    child: Child,
    stdin: Option<ChildStdin>,
    lines: Receiver<Value>,
    next_id: u64,
}

const WAIT: Duration = Duration::from_secs(10);

impl Kernel {
    fn spawn(mode: &str) -> Self {
        let mut child = Command::new(std::env::current_exe().unwrap())
            .args(["child", mode])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let stdout = child.stdout.take().unwrap();
        let (tx, lines) = channel();
        std::thread::spawn(move || {
            for text in BufReader::new(stdout).lines() {
                let text = text.unwrap();
                let line = serde_json::from_str(&text)
                    .unwrap_or_else(|e| json!({ "not_json": text, "why": e.to_string() }));
                if tx.send(line).is_err() {
                    return;
                }
            }
        });
        Self {
            stdin: child.stdin.take(),
            child,
            lines,
            next_id: 1,
        }
    }

    /// The plugin's hello, answered with the kernel's.
    fn started(mode: &str) -> Self {
        let mut k = Self::spawn(mode);
        assert_eq!(
            k.next(),
            json!({ "hello": "taji-plugin/1", "id": "toy", "version": "0.1.0" })
        );
        k.send(&json!({ "hello": "taji-plugin/1", "taji": "0.1.0", "login": null }));
        k
    }

    fn send(&mut self, msg: &Value) {
        let stdin = self.stdin.as_mut().unwrap();
        writeln!(stdin, "{msg}").unwrap();
        stdin.flush().unwrap();
    }

    /// Sends the call `{id, kind: body}` and returns its id.
    fn call(&mut self, kind: &str, body: Value) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        self.send(&json!({ "id": id, kind: body }));
        id
    }

    fn next(&self) -> Value {
        let line = self
            .lines
            .recv_timeout(WAIT)
            .expect("a line from the plugin");
        assert!(
            line.get("not_json").is_none(),
            "stdout is not protocol: {line}"
        );
        line
    }

    /// The next line, or `None` after `ms` of silence.
    fn quiet(&self, ms: u64) -> Option<Value> {
        match self.lines.recv_timeout(Duration::from_millis(ms)) {
            Ok(line) => Some(line),
            Err(RecvTimeoutError::Timeout) => None,
            Err(RecvTimeoutError::Disconnected) => panic!("the plugin closed stdout"),
        }
    }

    /// Closes stdin and returns the exit and stderr.
    fn finish(mut self) -> (ExitStatus, String) {
        drop(self.stdin.take());
        let status = self.child.wait().unwrap();
        let mut err = String::new();
        self.child
            .stderr
            .take()
            .unwrap()
            .read_to_string(&mut err)
            .unwrap();
        (status, err)
    }
}

fn a_verb_answers_and_its_node_is_set_after() {
    let mut k = Kernel::started("toy");
    let id = k.call(
        "verb",
        json!({ "route": "toy/say", "args": { "text": "hi" } }),
    );
    assert_eq!(k.next(), json!({ "id": id, "ok": { "said": "hi" } }));
    assert_eq!(
        k.next(),
        json!({ "set": { "node": "said", "value": "hi" } })
    );
    let id = k.call(
        "verb",
        json!({ "route": "toy/say", "args": { "text": "hi" } }),
    );
    assert_eq!(k.next(), json!({ "id": id, "ok": { "said": "hi" } }));
    assert_eq!(k.quiet(300), None, "an unmoved node is not sent again");
    let (status, err) = k.finish();
    assert!(status.success());
    assert!(err.contains("printed hi"), "println! reaches stderr: {err}");
}

fn a_read_answers_rows_and_a_bad_word_is_refused() {
    let mut k = Kernel::started("toy");
    let ask = |dte: &str| {
        json!({
            "source": "toy", "product": "toy.levels", "class": "index", "asked": "$TOY",
            "from": 1704067200, "to": 1704153600, "limit": null, "words": { "dte": dte },
        })
    };
    let id = k.call("read", ask("30"));
    assert_eq!(
        k.next(),
        json!({ "id": id, "ok": { "rows": [{ "ts_utc": 1704067200, "price": "30" }] } })
    );
    let id = k.call("read", ask("999"));
    assert_eq!(
        k.next(),
        json!({ "id": id, "refusal": { "status": 400, "error": "bad_ask", "reason": "dte is an int from 1 to 730" } })
    );
    assert!(k.finish().0.success());
}

fn a_read_without_a_closed_span_is_refused() {
    let mut k = Kernel::started("toy");
    for (from, to, field) in [
        (json!(null), json!(10), "from"),
        (json!(5), json!(null), "to"),
        (json!(10), json!(10), "from"),
    ] {
        let id = k.call(
            "read",
            json!({ "source": "toy", "product": "toy.levels", "class": "index", "asked": "$TOY", "from": from, "to": to, "limit": null, "words": {} }),
        );
        let line = k.next();
        assert_eq!(line["id"], id);
        assert_eq!(line["refusal"]["status"], 400);
        assert_eq!(line["refusal"]["error"], "bad_ask");
        assert!(
            line["refusal"]["reason"].as_str().unwrap().contains(field),
            "{line}"
        );
    }
    assert!(k.finish().0.success());
}

fn a_call_of_another_kind_is_refused() {
    let mut k = Kernel::started("toy");
    let id = k.call("check", json!({}));
    let line = k.next();
    assert_eq!(line["id"], id);
    assert_eq!(line["refusal"]["status"], 400);
    assert_eq!(line["refusal"]["error"], "unknown_kind");
    assert!(k.finish().0.success());
}

fn subs_push_lapse_refuse_and_leave_by_the_set() {
    let mut k = Kernel::started("toy");
    let sub = |n: u64, asked: &str| json!({ "sub": n, "source": "toy", "product": "toy.levels", "class": "index", "asked": asked, "words": { "dte": "7" } });
    let id = k.call(
        "subscribe",
        json!({ "subs": [sub(1, "$LOOP"), sub(2, "$ONCE"), sub(3, "$BAD")] }),
    );
    assert_eq!(k.next(), json!({ "id": id, "ok": {} }));
    let row = json!([{ "ts_utc": 1, "price": "7" }]);
    let (mut looped, mut once, mut lapsed, mut refused) = (false, false, false, false);
    while !(looped && once && lapsed && refused) {
        let line = k.next();
        if line["push"]["sub"] == 1 {
            assert_eq!(line["push"]["rows"], row);
            looped = true;
        } else if line["push"]["sub"] == 2 {
            once = true;
        } else if line["end"]["sub"] == 2 {
            assert_eq!(
                line["end"],
                json!({ "sub": 2, "status": 503, "error": "lapsed", "reason": "toy.levels's live returned" })
            );
            lapsed = true;
        } else if line["end"]["sub"] == 3 {
            assert_eq!(
                line["end"],
                json!({ "sub": 3, "status": 404, "reason": "toy streams no $BAD" })
            );
            refused = true;
        } else {
            panic!("unexpected {line}");
        }
    }
    let id = k.call("subscribe", json!({ "subs": [] }));
    loop {
        let line = k.next();
        if line["id"] == id {
            assert_eq!(line["ok"], json!({}));
            break;
        }
        assert_eq!(
            line["push"]["sub"], 1,
            "only sub 1's pushes before the answer"
        );
    }
    // A push that passed its check before the set moved may still land.
    while let Some(line) = k.quiet(200) {
        assert_eq!(line["push"]["sub"], 1, "an ended sub sends no end: {line}");
    }
    assert_eq!(k.quiet(300), None, "an ended sub pushes no more");
    assert!(k.finish().0.success());
}

fn an_ask_is_answered_while_a_read_runs_beside_it() {
    let mut k = Kernel::started("toy");
    let id = k.call("verb", json!({ "route": "toy/get", "args": {} }));
    let ask = k.next();
    assert_eq!(
        ask,
        json!({ "ask": 0, "get": {
            "product": "bars",
            "query": "symbols=index%3A%24SPX&from=1&limit=2&timeframe=1m",
            "rows": true,
        } })
    );
    let read = k.call(
        "read",
        json!({ "source": "toy", "product": "toy.levels", "class": "index", "asked": "$TOY", "from": 5, "to": 10, "limit": null, "words": {} }),
    );
    assert_eq!(
        k.next(),
        json!({ "id": read, "ok": { "rows": [{ "ts_utc": 5, "price": "45" }] } })
    );
    k.send(&json!({ "ask": 0, "ok": {
        "rows": [{
            "symbol": "$SPX", "provider": "cboe", "start_dt": 60000000, "knowable": 120000000,
            "open": "1", "high": "2", "low": "0.5", "close": "1.5", "volume": "0",
            "vwap": null, "trade_count": null, "up_volume": null, "down_volume": null,
        }],
        "knowable_utc": 1764500000,
        "spot": "6012.40",
    } }));
    assert_eq!(
        k.next(),
        json!({ "id": id, "ok": { "n": 1, "close": "1.5", "knowable_utc": 1764500000, "spot": "6012.40" } })
    );
    let id = k.call("verb", json!({ "route": "toy/get", "args": {} }));
    assert_eq!(k.next()["ask"], 1);
    let refusal =
        json!({ "status": 403, "error": "not_granted", "reason": "toy has no grant to read bars" });
    k.send(&json!({ "ask": 1, "refusal": refusal }));
    assert_eq!(k.next(), json!({ "id": id, "refusal": refusal }));
    assert!(k.finish().0.success());
}

fn at_most_eight_asks_wait() {
    let mut k = Kernel::started("toy");
    let id = k.call("verb", json!({ "route": "toy/many", "args": {} }));
    let answer = |n: &Value| json!({ "ask": n, "ok": { "rows": [], "knowable_utc": 1 } });
    let mut asked = Vec::new();
    for _ in 0..8 {
        asked.push(k.next()["ask"].clone());
    }
    assert_eq!(k.quiet(300), None, "a ninth ask waits for a place");
    k.send(&answer(&asked[0]));
    let ninth = k.next()["ask"].clone();
    for n in asked[1..].iter().chain([&ninth]) {
        k.send(&answer(n));
    }
    assert_eq!(k.next(), json!({ "id": id, "ok": { "n": 9 } }));
    assert!(k.finish().0.success());
}

fn a_line_over_the_maximum_is_an_exit() {
    let mut k = Kernel::started("toy");
    let stdin = k.stdin.as_mut().unwrap();
    stdin.write_all(&vec![b'x'; (16 << 20) + 1]).unwrap();
    stdin.flush().unwrap();
    let (status, err) = k.finish();
    assert_eq!(status.code(), Some(1));
    assert!(
        err.contains("taji-sdk: the kernel sent a line over 16 MiB"),
        "{err}"
    );
}

fn registrations_the_manifest_does_not_agree_with_exit_before_hello() {
    for (i, (_, _, why)) in AGREE.iter().enumerate() {
        let (status, err) = Kernel::spawn(&format!("agree:{i}")).finish();
        assert_eq!(status.code(), Some(1), "case {i}: {err}");
        assert!(
            err.starts_with(&format!("taji-sdk: {why}")),
            "case {i}: {err}"
        );
    }
}

fn chain_row(contract: &str) -> Value {
    json!({
        "underlying": "$SPX",
        "snapshot_dt": 1_764_500_000_000_000_i64,
        "contract": contract,
        "root": "SPX",
        "expiry": "2026-12-18",
        "strike": "6000",
        "right": "call",
        "listed": true,
        "computed": [],
    })
}

fn stream_delivers_batches_gap_and_end_refusal() {
    let mut k = Kernel::started("toy");
    let id = k.call("verb", json!({ "route": "toy/stream", "args": {} }));
    assert_eq!(
        k.next(),
        json!({ "ask": 0, "stream": { "product": "chains", "query": "symbols=index%3A%24SPX&every=60" } })
    );
    k.send(&json!({ "ask": 0, "ok": { "feed": 4 } }));
    // Unknown feed frame is ignored.
    k.send(&json!({ "feed": 99, "seq": 1, "knowable_utc": 1, "rows": [chain_row("C0")] }));
    k.send(&json!({ "feed": 4, "seq": 1, "knowable_utc": 1764500060, "rows": [chain_row("C1")], "spot": "6013.10", "scope": { "levels": 10, "venues": ["XNAS"] } }));
    k.send(&json!({ "feed": 4, "gap": { "from_seq": 2, "to_seq": 4 } }));
    k.send(&json!({ "feed": 4, "seq": 5, "knowable_utc": 1764500120, "rows": [chain_row("C2")] }));
    let end = json!({ "status": 403, "error": "plan", "reason": "feed plan lapsed" });
    k.send(&json!({ "feed": 4, "end": end }));
    assert_eq!(
        k.next(),
        json!({
            "id": id,
            "ok": {
                "batches": [
                    { "knowable_utc": 1764500060, "knowable_ms": 1764500060000_i64, "symbol": null, "shut": null, "spot": "6013.10", "scope": { "levels": 10, "venues": ["XNAS"] }, "gap": null, "contracts": ["C1"] },
                    { "knowable_utc": 1764500120, "knowable_ms": 1764500120000_i64, "symbol": null, "shut": null, "spot": null, "scope": null, "gap": { "from_seq": 2, "to_seq": 4 }, "contracts": ["C2"] },
                ],
                "ended": end,
            }
        })
    );
    assert_eq!(k.quiet(200), None, "kernel-ended feed sends no unsubscribe");
    assert!(k.finish().0.success());
}

fn a_depth_stream_decodes_ms_frames_and_continues_through_a_shut() {
    let mut k = Kernel::started("toy");
    let id = k.call("verb", json!({ "route": "toy/depth", "args": {} }));
    assert_eq!(
        k.next(),
        json!({ "ask": 0, "stream": { "product": "depth", "query": "symbols=equity%3AAAPL&every=0.25&ticks=5&levels=10" } })
    );
    k.send(&json!({ "ask": 0, "ok": { "feed": 4 } }));
    let level = |n: i64, size: &str, peak: &str| json!({ "symbol": "AAPL", "ts_event": 1, "ts_init": 2, "side": "bid", "level": n, "price": "99.95", "size": size, "count": 3, "peak": peak, "step": "0.05" });
    k.send(&json!({ "feed": 4, "seq": 1, "knowable_utc": 1764500060, "knowable_ms": 1764500060250_i64, "symbol": "AAPL", "rows": [level(0, "10", "12"), level(1, "0", "7")] }));
    k.send(&json!({ "feed": 4, "knowable_utc": 1764500061, "knowable_ms": 1764500061000_i64, "shut": { "symbol": "AAPL", "reason": "lapsed" } }));
    k.send(&json!({ "feed": 4, "seq": 2, "knowable_utc": 1764500062, "knowable_ms": 1764500062000_i64, "symbol": "AAPL", "rows": [] }));
    k.send(&json!({ "feed": 4, "end": { "status": 503, "error": "lapsed", "reason": "gone" } }));
    assert_eq!(
        k.next(),
        json!({
            "id": id,
            "ok": {
                "batches": [
                    { "knowable_utc": 1764500060, "knowable_ms": 1764500060250_i64, "symbol": "AAPL", "shut": null, "levels": [[0, "10", "12", "0.05"], [1, "0", "7", "0.05"]] },
                    { "knowable_utc": 1764500061, "knowable_ms": 1764500061000_i64, "symbol": "AAPL", "shut": "lapsed", "levels": [] },
                    { "knowable_utc": 1764500062, "knowable_ms": 1764500062000_i64, "symbol": "AAPL", "shut": null, "levels": [] },
                ],
            }
        })
    );
    assert!(k.finish().0.success());
}

fn a_sub_shut_sends_the_protocols_message() {
    let mut k = Kernel::started("toy");
    let sub_id = k.call(
        "subscribe",
        json!({ "subs": [{ "sub": 10, "source": "toy", "product": "toy.levels", "class": "index", "asked": "$SHUT", "words": {} }] }),
    );
    assert_eq!(k.next(), json!({ "id": sub_id, "ok": {} }));
    assert_eq!(
        k.next(),
        json!({ "shut": { "sub": 10, "reason": "vendor down" } })
    );
    assert_eq!(
        k.next(),
        json!({ "push": { "sub": 10, "rows": [{ "ts_utc": 1, "price": "45" }] } })
    );
    assert!(k.finish().0.success());
}

fn dropping_a_feed_sends_unsubscribe() {
    let mut k = Kernel::started("toy");
    let id = k.call(
        "verb",
        json!({ "route": "toy/stream", "args": { "take": 1 } }),
    );
    assert_eq!(k.next()["ask"], 0);
    k.send(&json!({ "ask": 0, "ok": { "feed": 7 } }));
    k.send(&json!({ "feed": 7, "seq": 1, "knowable_utc": 1764500060, "rows": [chain_row("C1")], "spot": "6010" }));
    let mut unsub = None;
    let mut answer = None;
    while unsub.is_none() || answer.is_none() {
        let line = k.next();
        if line.get("unsubscribe").is_some() {
            assert_eq!(line["unsubscribe"], json!({ "feed": 7 }));
            unsub = line["ask"].as_u64();
        } else if line["id"] == id {
            answer = Some(line);
        } else {
            panic!("unexpected {line}");
        }
    }
    let answer = answer.unwrap();
    assert_eq!(answer["ok"]["ended"], Value::Null);
    assert_eq!(answer["ok"]["batches"].as_array().unwrap().len(), 1);
    // Answer the unsubscribe; the loop reads and discards it.
    k.send(&json!({ "ask": unsub.unwrap(), "ok": {} }));
    let ping = k.call(
        "verb",
        json!({ "route": "toy/say", "args": { "text": "ok" } }),
    );
    assert_eq!(k.next(), json!({ "id": ping, "ok": { "said": "ok" } }));
    assert!(k.finish().0.success());
}

fn sub_ending_stops_a_live_feed_and_unsubscribes() {
    let mut k = Kernel::started("toy");
    let sub_id = k.call(
        "subscribe",
        json!({ "subs": [{ "sub": 10, "source": "toy", "product": "toy.levels", "class": "index", "asked": "$FEED", "words": {} }] }),
    );
    assert_eq!(k.next(), json!({ "id": sub_id, "ok": {} }));
    let ask = k.next();
    assert_eq!(
        ask,
        json!({ "ask": 0, "stream": { "product": "chains", "query": "symbols=index%3A%24FEED&every=60" } })
    );
    k.send(&json!({ "ask": 0, "ok": { "feed": 11 } }));
    k.send(&json!({ "feed": 11, "seq": 1, "knowable_utc": 1764500060, "rows": [chain_row("C1")], "spot": "6015.5" }));
    assert_eq!(
        k.next(),
        json!({ "push": { "sub": 10, "rows": [{ "ts_utc": 1764500060, "price": "6015.5" }] } })
    );
    // End the sub while the feed is blocked waiting for the next frame.
    let drop_sub = k.call("subscribe", json!({ "subs": [] }));
    let mut unsub = None;
    let mut acked = false;
    while unsub.is_none() || !acked {
        let line = k.next();
        if line["id"] == drop_sub {
            assert_eq!(line["ok"], json!({}));
            acked = true;
        } else if line.get("unsubscribe").is_some() {
            assert_eq!(line["unsubscribe"], json!({ "feed": 11 }));
            unsub = line["ask"].as_u64();
        } else {
            panic!("unexpected {line}");
        }
    }
    k.send(&json!({ "ask": unsub.unwrap(), "ok": {} }));
    assert_eq!(
        k.quiet(200),
        None,
        "ended sub sends no end and no more pushes"
    );
    assert!(k.finish().0.success());
}

fn a_feed_the_kernel_ends_ends_its_sub_with_that_refusal() {
    let mut k = Kernel::started("toy");
    let sub_id = k.call(
        "subscribe",
        json!({ "subs": [{ "sub": 10, "source": "toy", "product": "toy.levels", "class": "index", "asked": "$FEED", "words": {} }] }),
    );
    assert_eq!(k.next(), json!({ "id": sub_id, "ok": {} }));
    assert_eq!(k.next()["ask"], 0);
    k.send(&json!({ "ask": 0, "ok": { "feed": 11 } }));
    let end = json!({ "status": 403, "error": "plan", "reason": "feed plan lapsed" });
    k.send(&json!({ "feed": 11, "end": end }));
    assert_eq!(
        k.next(),
        json!({ "end": { "sub": 10, "status": 403, "error": "plan", "reason": "feed plan lapsed" } })
    );
    assert!(k.finish().0.success());
}

fn at_with_every_is_refused_before_sending_and_stream_refusal_is_returned() {
    let mut k = Kernel::started("toy");
    let id = k.call("verb", json!({ "route": "toy/at_every", "args": {} }));
    let line = k.next();
    assert_eq!(line["id"], id);
    assert_eq!(line["refusal"]["status"], 400);
    assert_eq!(line["refusal"]["error"], "bad_ask");

    let id = k.call("verb", json!({ "route": "toy/stream", "args": {} }));
    assert_eq!(k.next()["ask"], 0);
    let refusal = json!({ "status": 403, "error": "not_granted", "reason": "toy has no grant to read chains" });
    k.send(&json!({ "ask": 0, "refusal": refusal }));
    assert_eq!(k.next(), json!({ "id": id, "refusal": refusal }));
    assert!(k.finish().0.success());
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.get(1).is_some_and(|a| a == "child") {
        child(args.get(2).map_or("", String::as_str));
    }
    let tests: [(&str, fn()); 16] = [
        (
            "a_verb_answers_and_its_node_is_set_after",
            a_verb_answers_and_its_node_is_set_after,
        ),
        (
            "a_read_answers_rows_and_a_bad_word_is_refused",
            a_read_answers_rows_and_a_bad_word_is_refused,
        ),
        (
            "a_read_without_a_closed_span_is_refused",
            a_read_without_a_closed_span_is_refused,
        ),
        (
            "a_call_of_another_kind_is_refused",
            a_call_of_another_kind_is_refused,
        ),
        (
            "subs_push_lapse_refuse_and_leave_by_the_set",
            subs_push_lapse_refuse_and_leave_by_the_set,
        ),
        (
            "an_ask_is_answered_while_a_read_runs_beside_it",
            an_ask_is_answered_while_a_read_runs_beside_it,
        ),
        ("at_most_eight_asks_wait", at_most_eight_asks_wait),
        (
            "a_line_over_the_maximum_is_an_exit",
            a_line_over_the_maximum_is_an_exit,
        ),
        (
            "registrations_the_manifest_does_not_agree_with_exit_before_hello",
            registrations_the_manifest_does_not_agree_with_exit_before_hello,
        ),
        (
            "stream_delivers_batches_gap_and_end_refusal",
            stream_delivers_batches_gap_and_end_refusal,
        ),
        (
            "a_depth_stream_decodes_ms_frames_and_continues_through_a_shut",
            a_depth_stream_decodes_ms_frames_and_continues_through_a_shut,
        ),
        (
            "a_sub_shut_sends_the_protocols_message",
            a_sub_shut_sends_the_protocols_message,
        ),
        (
            "dropping_a_feed_sends_unsubscribe",
            dropping_a_feed_sends_unsubscribe,
        ),
        (
            "sub_ending_stops_a_live_feed_and_unsubscribes",
            sub_ending_stops_a_live_feed_and_unsubscribes,
        ),
        (
            "a_feed_the_kernel_ends_ends_its_sub_with_that_refusal",
            a_feed_the_kernel_ends_ends_its_sub_with_that_refusal,
        ),
        (
            "at_with_every_is_refused_before_sending_and_stream_refusal_is_returned",
            at_with_every_is_refused_before_sending_and_stream_refusal_is_returned,
        ),
    ];
    let failed = tests
        .iter()
        .filter(|(name, test)| {
            let ok = std::panic::catch_unwind(test).is_ok();
            println!("test {name} ... {}", if ok { "ok" } else { "FAILED" });
            !ok
        })
        .count();
    println!("{} passed; {failed} failed", tests.len() - failed);
    std::process::exit(i32::from(failed > 0));
}
