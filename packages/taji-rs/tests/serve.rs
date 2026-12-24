//! `serve` against a hand-driven kernel: this test binary, re-executed as
//! `child <mode>`, is the plugin; each test writes the kernel's lines to its
//! stdin and reads the plugin's from its stdout.

use std::io::{BufRead, BufReader, Read, Write};
#[cfg(unix)]
use std::os::unix::net::UnixListener;
use std::path::Path;
use std::process::{Child, ChildStdin, Command, ExitStatus, Stdio};
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use taji_sdk::automation::{Decision, Fed};
use taji_sdk::hub::{Bars, Chains, Depth};
use taji_sdk::{
    Buy, ChildEnded, Decimal, DeskMove, Event, History, Map, Net, Plugin, Query, Refusal, Row,
    Scanned, Words,
};

const TOY: &str = r#"id = "toy"
name = "Toy"
version = "0.1.0"
taji = ">=0.4, <0.5"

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

[[kernel.verbs]]
route = "toy/child"
description = "Start a child and read its socket's first line."
schema = { type = "object" }

[[kernel.verbs]]
route = "toy/scan"
description = "Scan chains."
schema = { type = "object" }

[[kernel.verbs]]
route = "toy/held"
description = "List the chains held."
schema = { type = "object" }

[[kernel.verbs]]
route = "desk/{desk}/toy/backfill"
description = "Buy chain days."
schema = { type = "object" }
answers = "changes"

[[kernel.verbs]]
route = "toy/tell"
description = "Push a change, fields, rows, search texts and busy items."
schema = { type = "object" }

[[kernel.verbs]]
route = "toy/desks"
description = "The desks held."
schema = { type = "object" }

[[kernel.verbs]]
route = "toy/hello"
description = "Whether desk records are kept, and the feeds played."
schema = { type = "object" }

[[kernel.verbs]]
route = "toy/automate"
description = "Decide and place as the process row desk/buy."
schema = { type = "object" }

[[kernel.verbs]]
route = "toy/huge"
description = "Answer a line over the maximum."
schema = { type = "object" }

[[kernel.verbs]]
route = "toy/feeds"
description = "Feed the process rows desk/buy and desk/sell at once."
schema = { type = "object" }

[[kernel.nodes]]
path = "said"
description = "The last text said."

[[kernel.nodes]]
path = "desk/{desk}/toy/levels"
description = "A desk's levels."

[[kernel.nodes]]
path = "moved"
description = "The last desk move."

[[kernel.nodes]]
path = "ended"
description = "The last child's end."

[process.children]
max = 2
env = ["MODE"]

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
/// `toy/many` nine times at once; `toy/child` asks for a child and answers
/// the first line its socket `s` says, and the node `ended` is the last
/// child's end; `levels` answers history with one row at `from` priced at
/// `dte`, and streams `$LOOP` until ended, `$ONCE` once, refuses `$BAD`;
/// `$LOOP` and `$FEED` say `changed` `toy/ended` once their sub left the set.
fn toy(p: &mut Plugin) {
    let said = Arc::new(Mutex::new(None::<String>));
    let set = said.clone();
    let ended = Arc::new(Mutex::new(None::<ChildEnded>));
    let end = ended.clone();
    let moved = Arc::new(Mutex::new(None::<Value>));
    let mv = moved.clone();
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
    })
    .verb("toy/child", |cx, _| {
        let child = taji_sdk::Child::new(["code/bin/tool", "--fast"])
            .read("data/in")
            .write("data/out")
            .env("MODE", "fast")
            .net(Net::Parent);
        let id = cx.child(child)?;
        #[cfg(unix)]
        let said = {
            let socket = id
                .connect("s")
                .map_err(|e| Refusal::new(500, "socket", e.to_string()))?;
            let mut said = String::new();
            BufReader::new(socket).read_line(&mut said).unwrap();
            said.trim_end().to_owned()
        };
        #[cfg(not(unix))]
        let said = "";
        Ok(json!({ "child": id.name(), "dir": id.dir(), "said": said }))
    })
    .node("ended", move || {
        ended.lock().unwrap().as_ref().map(|e| {
            json!({ "child": e.child, "status": e.status, "why": e.why })
        })
    })
    .on_ended(move |_, ended| {
        *end.lock().unwrap() = Some(ended);
    })
    .pull("desk/{desk}/toy/levels", |_, read| {
        Ok(json!({ "path": read.path, "desk": read.bindings["desk"], "query": read.query }))
    })
    .verb("toy/scan", |cx, call| {
        let take = call.args.get("take").and_then(Value::as_u64);
        let ask = History::of("chains", ["equity:SPY", "equity:QQQ"], 1_791_470_000)
            .from(1_791_000_000)
            .word("dte", "45")
            .credit(2);
        let mut scan = cx.scan(&ask)?;
        if call.args.get("wait") == Some(&Value::Bool(true)) {
            let _ = cx.held("chains", ["equity:SPY"]);
        }
        let (mut frames, mut missing) = (Vec::new(), Vec::new());
        for scanned in &mut scan {
            match scanned {
                Scanned::Rows(frame) => frames.push(json!({
                    "seq": frame.seq,
                    "symbol": frame.symbol,
                    "knowable_utc": frame.knowable_utc,
                    "contracts": frame.rows.iter().map(|r| r["contract"].clone()).collect::<Vec<_>>(),
                })),
                Scanned::Missing(entries) => {
                    missing = entries
                        .iter()
                        .map(|m| json!([m.product, m.symbol, m.timeframe, m.status, m.error["error"]]))
                        .collect();
                }
            }
            if take.is_some_and(|n| frames.len() as u64 >= n) {
                break;
            }
        }
        let ended = scan.ended().cloned();
        drop(scan);
        Ok(json!({ "frames": frames, "missing": missing, "ended": ended }))
    })
    .verb("toy/held", |cx, _| {
        let held = cx.held("chains", ["equity:SPY"])?;
        Ok(json!(held.iter().map(|h| json!({
            "dataset": h.dataset,
            "provider": h.provider,
            "spans": h.spans.iter().map(|s| [s.from, s.to]).collect::<Vec<_>>(),
            "session": h.spans[0].session,
            "rows": h.rows,
        })).collect::<Vec<_>>()))
    })
    .verb("desk/{desk}/toy/backfill", |cx, call| {
        let mut buy = Buy::of(&call, "chains")
            .word("symbols", "equity:SPY")
            .word("from", 1_791_000_000);
        if call.args.get("quote") == Some(&Value::Bool(true)) {
            buy = buy.quote();
        }
        Ok(json!({ "fetched": cx.buy(&buy)? }))
    })
    .verb("toy/tell", |cx, _| {
        cx.changed("desk/D1/toy/levels");
        cx.field("desk/D1", "toy", json!({ "flip": "6000" }));
        cx.field("", "toy", Value::Null);
        cx.event(&Event::new("SPY flipped").words("gamma turned negative").node("desk/D1/toy/levels"));
        cx.notice(&Event::new("SPY flipped"));
        cx.search("D1", ["spx gamma", "flip"], Some("gamma flip"));
        cx.search("D2", Vec::<String>::new(), None);
        cx.busy(["backfill SPY"]);
        Ok(json!({}))
    })
    .verb("toy/desks", |cx, _| Ok(json!(cx.desks())))
    .verb("toy/hello", |cx, _| Ok(json!({ "records": cx.records(), "replay": cx.replay() })))
    .verb("toy/huge", |_, _| Ok(json!("x".repeat(16 << 20))))
    .verb("toy/automate", |cx, _| {
        let placed = cx.automation("desk/buy").turn(|t| {
            let d = t.decide(&Decision::new("open", "buy").order(json!({ "o": 1 })))?;
            t.place(&d.intents()[0])
        });
        let placed = placed.map_err(|e| e.refusal().clone())?;
        Ok(json!({ "placed": placed.intent_id }))
    })
    .verb("toy/feeds", |cx, _| {
        let feed = |row: &str| cx.automation(row).feed_after(None).map_err(|e| e.refusal().clone());
        let (mut buy, mut sell) = (feed("desk/buy")?, feed("desk/sell")?);
        let (bought, sold) = (buy.next(), sell.next());
        let fact = |fed: Option<Fed>| fed.map(|fed| fed.fact);
        Ok(json!({ "buy": fact(bought), "sell": fact(sold), "ended": buy.ended().is_some() }))
    })
    .on_seated(|t, seated| {
        let _ = t.policy(&json!({ "p": seated.name }));
    })
    .node("moved", move || moved.lock().unwrap().clone())
    .on_desk(move |_, desk| {
        let (word, id) = match &desk {
            DeskMove::Made(id) => ("made", id),
            DeskMove::Restored(id) => ("restored", id),
            DeskMove::Deleted(id) => ("deleted", id),
        };
        assert_eq!(desk.desk(), id);
        assert_ne!(id, "PANIC", "toy panics on the desk PANIC");
        *mv.lock().unwrap() = Some(json!({ word: id }));
    });
    p.product::<Level>()
        .history(|_, ask| {
            let n = if ask.item.asked == "$HUGE" {
                600_000
            } else {
                1
            };
            Ok((0..n)
                .map(|_| Level {
                    ts_utc: ask.from,
                    price: Decimal::from(ask.words.dte),
                })
                .collect())
        })
        .narrow("ask fewer days")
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
                    cx.changed("toy/ended");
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
                    if feed.ended().is_none() {
                        cx.changed("toy/ended");
                    }
                    Ok(())
                }
                _ => Err(Refusal::new(404, "not_listed", "toy streams no $BAD")),
            }
        });
}

/// Each case's manifest tail (after `id` and `version`), registrations, and what stderr names.
type Case = (&'static str, fn(&mut Plugin), &'static str);

const AGREE: [Case; 13] = [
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
    (
        "",
        |p| {
            p.pull("desk/{desk}/n", |_, _| Ok(Value::Null));
        },
        "pull `desk/{desk}/n` is registered but no [[kernel.nodes]] row declares it",
    ),
    (
        "[[kernel.nodes]]\npath = \"desk/{desk}/n\"\n",
        |_| {},
        "[[kernel.nodes]] declares `desk/{desk}/n`, a path holding `{`, but no pull is registered for it",
    ),
    (
        "[[kernel.nodes]]\npath = \"desk/{desk}/n\"\n",
        |p| {
            p.node("desk/{desk}/n", || None);
        },
        "node `desk/{desk}/n` holds `{`, so each read is pulled",
    ),
    (
        "[[kernel.nodes]]\npath = \"n\"\n",
        |p| {
            p.pull("n", |_, _| Ok(Value::Null));
        },
        "pull `n` holds no `{`",
    ),
];

fn child(mode: &str) -> ! {
    if let Some(i) = mode.strip_prefix("agree:") {
        let (tail, build, _) = AGREE[i.parse::<usize>().unwrap()];
        let manifest = format!("id = \"toy\"\nversion = \"0.1.0\"\n{tail}");
        taji_sdk::serve(&manifest, build);
    }
    if mode == "bare" {
        taji_sdk::serve("id = \"toy\"\nversion = \"0.1.0\"\n", |_| {});
    }
    taji_sdk::serve(TOY, toy)
}

struct Kernel {
    child: Child,
    stdin: Option<ChildStdin>,
    lines: Receiver<Value>,
    next_id: u64,
}

const HANG: Duration = Duration::from_secs(60);

impl Kernel {
    fn spawn(mode: &str) -> Self {
        Self::spawn_in(mode, &std::env::temp_dir())
    }

    /// The plugin, its `HOME` `home`.
    fn spawn_in(mode: &str, home: &Path) -> Self {
        let mut child = Command::new(std::env::current_exe().unwrap())
            .args(["child", mode])
            .env("HOME", home)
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
        Self::started_in(mode, &std::env::temp_dir())
    }

    /// [`Self::started`], its `HOME` `home`.
    fn started_in(mode: &str, home: &Path) -> Self {
        Self::greeted(
            mode,
            home,
            &json!({ "hello": "taji-plugin/1", "taji": "0.1.0", "login": null }),
        )
    }

    /// The plugin's hello, answered with `hello`.
    fn greeted(mode: &str, home: &Path, hello: &Value) -> Self {
        let mut k = Self::spawn_in(mode, home);
        assert_eq!(
            k.next(),
            json!({ "hello": "taji-plugin/1", "id": "toy", "version": "0.1.0" })
        );
        k.send(hello);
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
            .recv_timeout(HANG)
            .expect("a line from the plugin");
        assert!(
            line.get("not_json").is_none(),
            "stdout is not protocol: {line}"
        );
        line
    }

    /// The next line is the answer to a verb called now, so nothing else was on its way.
    fn no_more(&mut self, why: &str) {
        let id = self.call("verb", json!({ "route": "toy/desks", "args": {} }));
        assert_eq!(self.next(), json!({ "id": id, "ok": [] }), "{why}");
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
    // Desk calls run one at a time, each sending the moved nodes after its answer.
    k.call("desk", json!({ "made": "D1" }));
    let second = k.call("desk", json!({ "made": "D2" }));
    loop {
        let line = k.next();
        if line["id"] == second {
            break;
        }
        assert_ne!(
            line["set"]["node"], "said",
            "an unmoved node is not sent again"
        );
    }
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
    loop {
        let line = k.next();
        if line["changed"]["path"] == "toy/ended" {
            break;
        }
        assert_eq!(line["push"]["sub"], 1, "an ended sub sends no end: {line}");
    }
    k.no_more("an ended sub sends no end and pushes no more");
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
    k.no_more("a ninth ask waits for a place");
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

fn an_answer_over_the_maximum_is_refused_and_the_plugin_lives_on() {
    let mut k = Kernel::started("toy");
    let id = k.call("verb", json!({ "route": "toy/huge", "args": {} }));
    assert_eq!(
        k.next(),
        json!({ "id": id, "refusal": { "status": 413, "error": "too_large", "reason": "the answer is over 16 MiB as one line: narrow the ask or page it with `limit`" } })
    );
    let id = k.call(
        "read",
        json!({ "source": "toy", "product": "toy.levels", "class": "index", "asked": "$HUGE", "from": 1704067200, "to": 1704153600, "limit": null, "words": {} }),
    );
    assert_eq!(
        k.next(),
        json!({ "id": id, "refusal": { "status": 413, "error": "too_large", "reason": "the answer is over 16 MiB as one line: ask fewer days" } })
    );
    let id = k.call(
        "verb",
        json!({ "route": "toy/say", "args": { "text": "still" } }),
    );
    assert_eq!(k.next(), json!({ "id": id, "ok": { "said": "still" } }));
    assert!(k.finish().0.success());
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
    k.no_more("kernel-ended feed sends no unsubscribe");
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
    let (mut acked, mut ended) = (false, false);
    while unsub.is_none() || !acked || !ended {
        let line = k.next();
        if line["id"] == drop_sub {
            assert_eq!(line["ok"], json!({}));
            acked = true;
        } else if line.get("unsubscribe").is_some() {
            assert_eq!(line["unsubscribe"], json!({ "feed": 11 }));
            unsub = line["ask"].as_u64();
        } else if line["changed"]["path"] == "toy/ended" {
            ended = true;
        } else {
            panic!("unexpected {line}");
        }
    }
    k.send(&json!({ "ask": unsub.unwrap(), "ok": {} }));
    k.no_more("ended sub sends no end and no more pushes");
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

/// The kernel's side of a child: the ask, its answer, the socket where the
/// answer's `sockets` leads, which the plugin reaches by its path under `HOME`, the
/// `ended` call answered and handed to `on_ended`, and a refused ask.
#[cfg(unix)]
fn a_child_ask_round_trips_through_handle() {
    let root = std::env::temp_dir().join(format!("taji-sdk-child-{}", std::process::id()));
    let home = root.join("data");
    let dir = root.join("tmp/children/1");
    std::fs::create_dir_all(&home).unwrap();
    std::fs::create_dir_all(&dir).unwrap();
    let listener = UnixListener::bind(dir.join("s")).unwrap();
    std::thread::spawn(move || {
        let (mut socket, _) = listener.accept().unwrap();
        socket.write_all(b"half done\n").unwrap();
    });
    let mut k = Kernel::started_in("toy", &home);
    let id = k.call("verb", json!({ "route": "toy/child", "args": {} }));
    assert_eq!(
        k.next(),
        json!({ "ask": 0, "child": {
            "argv": ["code/bin/tool", "--fast"],
            "read": ["data/in"],
            "write": ["data/out"],
            "env": { "MODE": "fast" },
            "net": "parent",
        } })
    );
    k.send(&json!({ "ask": 0, "ok": { "child": "1", "dir": "../children/1", "sockets": "../tmp/children/1" } }));
    assert_eq!(
        k.next(),
        json!({ "id": id, "ok": { "child": "1", "dir": "../children/1", "said": "half done" } })
    );
    let end = json!({ "child": "1", "status": null, "why": "ceiling: memory past 4 GiB" });
    let told = k.call("ended", end.clone());
    assert_eq!(k.next(), json!({ "id": told, "ok": null }));
    assert_eq!(
        k.next(),
        json!({ "set": { "node": "ended", "value": end } })
    );
    let told = k.call("ended", json!({ "child": 1 }));
    let line = k.next();
    assert_eq!(line["id"], told);
    assert_eq!(line["refusal"]["status"], 400);
    assert_eq!(line["refusal"]["error"], "bad_ask");
    let id = k.call("verb", json!({ "route": "toy/child", "args": {} }));
    assert_eq!(k.next()["ask"], 1);
    let refusal = json!({ "status": 429, "error": "children", "reason": "toy runs its [process.children] `max` of 2 children: ask again once one has ended" });
    k.send(&json!({ "ask": 1, "refusal": refusal }));
    assert_eq!(k.next(), json!({ "id": id, "refusal": refusal }));
    assert!(k.finish().0.success());
    std::fs::remove_dir_all(&root).unwrap();
}

/// With no `on_ended` registered, a child's end is answered `null` and
/// dropped, not refused.
fn an_end_with_no_on_ended_is_answered_and_dropped() {
    let mut k = Kernel::started("bare");
    let told = k.call("ended", json!({ "child": "1", "status": 0, "why": null }));
    assert_eq!(k.next(), json!({ "id": told, "ok": null }));
    assert!(k.finish().0.success());
}

/// A `node` call of a path holding `{` is answered by its pull, handed the
/// path, its bindings and the read's query; a path no pull answers is refused.
fn a_pull_answers_its_bindings() {
    let mut k = Kernel::started("toy");
    let id = k.call(
        "node",
        json!({ "path": "desk/{desk}/toy/levels", "bindings": { "desk": "D1" }, "query": { "dte": "7" } }),
    );
    assert_eq!(
        k.next(),
        json!({ "id": id, "ok": { "path": "desk/{desk}/toy/levels", "desk": "D1", "query": { "dte": "7" } } })
    );
    let id = k.call(
        "node",
        json!({ "path": "desk/{desk}/toy/other", "bindings": { "desk": "D1" }, "query": {} }),
    );
    let line = k.next();
    assert_eq!(line["id"], id);
    assert_eq!(line["refusal"]["status"], 404);
    assert_eq!(line["refusal"]["error"], "no_node");
    assert!(k.finish().0.success());
}

/// The kernel's side of a scan: the ask, its answer, frames under the
/// credit with a `more` for each half of it taken, then the end and its
/// `missing`; a refused ask; a scan dropped early sends `stop`.
fn a_scan_round_trips_through_handle() {
    let mut k = Kernel::started("toy");
    let id = k.call("verb", json!({ "route": "toy/scan", "args": {} }));
    assert_eq!(
        k.next(),
        json!({ "ask": 0, "scan": {
            "product": "chains",
            "symbols": ["equity:SPY", "equity:QQQ"],
            "at": 1_791_470_000,
            "from": 1_791_000_000,
            "words": { "dte": "45" },
            "credit": 2,
        } })
    );
    k.send(&json!({ "ask": 0, "ok": { "scan": 0 } }));
    let frame = |seq: u64, contracts: &[&str]| {
        json!({ "scan": 0, "seq": seq, "symbol": "equity:SPY", "knowable_utc": 1_791_470_000,
            "rows": contracts.iter().map(|c| chain_row(c)).collect::<Vec<_>>() })
    };
    k.send(&frame(1, &["C1", "C2"]));
    assert_eq!(k.next(), json!({ "more": { "scan": 0, "credit": 1 } }));
    k.send(&frame(2, &["C3"]));
    assert_eq!(k.next(), json!({ "more": { "scan": 0, "credit": 1 } }));
    k.send(&frame(3, &["C4"]));
    assert_eq!(k.next(), json!({ "more": { "scan": 0, "credit": 1 } }));
    let missing = json!({ "product": "chains", "symbol": "equity:QQQ", "timeframe": null, "status": 409,
        "error": { "error": "fetch_first", "reason": "the store holds no QQQ chains" } });
    k.send(&json!({ "scan": 0, "end": null, "missing": [missing] }));
    let seen = |seq: u64, contracts: &[&str]| json!({ "seq": seq, "symbol": "equity:SPY", "knowable_utc": 1_791_470_000, "contracts": contracts });
    assert_eq!(
        k.next(),
        json!({ "id": id, "ok": {
            "frames": [seen(1, &["C1", "C2"]), seen(2, &["C3"]), seen(3, &["C4"])],
            "missing": [["chains", "equity:QQQ", null, 409, "fetch_first"]],
            "ended": null,
        } })
    );

    let id = k.call("verb", json!({ "route": "toy/scan", "args": {} }));
    assert_eq!(k.next()["ask"], 1);
    let moving = json!({ "status": 409, "error": "moving", "reason": "chains moved through each of 3 reads: scan again" });
    k.send(&json!({ "ask": 1, "ok": { "scan": 1 } }));
    k.send(&json!({ "scan": 1, "end": moving, "missing": [] }));
    assert_eq!(
        k.next(),
        json!({ "id": id, "ok": { "frames": [], "missing": [], "ended": moving } })
    );

    let id = k.call("verb", json!({ "route": "toy/scan", "args": {} }));
    assert_eq!(k.next()["ask"], 2);
    let ahead = json!({ "status": 400, "error": "lookahead", "reason": "from 9 is past at 8" });
    k.send(&json!({ "ask": 2, "refusal": ahead }));
    assert_eq!(k.next(), json!({ "id": id, "refusal": ahead }));

    let id = k.call(
        "verb",
        json!({ "route": "toy/scan", "args": { "take": 1 } }),
    );
    assert_eq!(k.next()["ask"], 3);
    k.send(&json!({ "ask": 3, "ok": { "scan": 3 } }));
    k.send(&json!({ "scan": 3, "seq": 1, "symbol": "equity:SPY", "knowable_utc": 1, "rows": [chain_row("C1")] }));
    assert_eq!(k.next(), json!({ "stop": { "scan": 3 } }));
    assert_eq!(k.next()["id"], id);
    k.send(&json!({ "scan": 3, "end": null, "missing": [] }));
    let ping = k.call(
        "verb",
        json!({ "route": "toy/say", "args": { "text": "ok" } }),
    );
    assert_eq!(k.next(), json!({ "id": ping, "ok": { "said": "ok" } }));
    assert!(k.finish().0.success());
}

/// A scan whose frames and end all wait unread sends no `more`: its end
/// closed it, so the kernel would drop the credit.
fn a_scan_whose_end_waits_behind_its_frames_sends_no_more() {
    let mut k = Kernel::started("toy");
    let id = k.call(
        "verb",
        json!({ "route": "toy/scan", "args": { "wait": true } }),
    );
    assert_eq!(k.next()["ask"], 0);
    k.send(&json!({ "ask": 0, "ok": { "scan": 0 } }));
    assert_eq!(
        k.next()["ask"],
        1,
        "it reads no frame until this is answered"
    );
    for (seq, contract) in [(1, "C1"), (2, "C2")] {
        k.send(
            &json!({ "scan": 0, "seq": seq, "symbol": "equity:SPY", "knowable_utc": 1,
            "rows": [chain_row(contract)] }),
        );
    }
    k.send(&json!({ "scan": 0, "end": null, "missing": [] }));
    k.send(&json!({ "ask": 1, "ok": [] }));
    let answer = k.next();
    assert_eq!(answer["id"], id, "{answer}");
    assert_eq!(answer["ok"]["frames"].as_array().map(Vec::len), Some(2));
    assert!(k.finish().0.success());
}

/// A `buy` names the verb call it runs inside, its query's words and
/// whether it is a quote, and answers the kernel's `fetched` or refusal.
fn a_buy_names_its_call() {
    let mut k = Kernel::started("toy");
    let id = k.call(
        "verb",
        json!({ "route": "desk/{desk}/toy/backfill", "bindings": { "desk": "D1" }, "args": { "quote": true } }),
    );
    assert_eq!(
        k.next(),
        json!({ "ask": 0, "buy": {
            "call": id,
            "product": "chains",
            "query": { "symbols": "equity:SPY", "from": 1_791_000_000 },
            "dry_run": true,
        } })
    );
    let quote =
        json!({ "provider": "fake", "cost_usd": "0.25", "budget_usd": "10", "spent_usd": "0" });
    k.send(&json!({ "ask": 0, "ok": { "fetched": quote } }));
    assert_eq!(k.next(), json!({ "id": id, "ok": { "fetched": quote } }));

    let id = k.call(
        "verb",
        json!({ "route": "desk/{desk}/toy/backfill", "bindings": { "desk": "D1" }, "args": {} }),
    );
    let ask = k.next();
    assert_eq!(ask["buy"]["call"], id);
    assert_eq!(ask["buy"]["dry_run"], false);
    let settled =
        json!({ "status": 409, "error": "call_settled", "reason": "toy's call is not open" });
    k.send(&json!({ "ask": ask["ask"], "refusal": settled }));
    assert_eq!(k.next(), json!({ "id": id, "refusal": settled }));
    assert!(k.finish().0.success());
}

/// A `held` ask names its product and symbols and reads each series held.
fn held_reads_each_series_the_store_holds() {
    let mut k = Kernel::started("toy");
    let id = k.call("verb", json!({ "route": "toy/held", "args": {} }));
    assert_eq!(
        k.next(),
        json!({ "ask": 0, "held": { "product": "chains", "symbols": ["equity:SPY"] } })
    );
    k.send(&json!({ "ask": 0, "ok": { "rows": [{
        "dataset": "chains:alpaca:equity:SPY", "product": "chains", "provider": "alpaca",
        "symbol": "equity:SPY", "timeframe": null, "adjustment": "raw",
        "spans": [{ "from": 1_791_432_000, "to": 1_791_518_400, "session": null }], "rows": 2,
    }] } }));
    assert_eq!(
        k.next(),
        json!({ "id": id, "ok": [{
            "dataset": "chains:alpaca:equity:SPY", "provider": "alpaca",
            "spans": [[1_791_432_000, 1_791_518_400]], "session": null, "rows": 2,
        }] })
    );
    assert!(k.finish().0.success());
}

/// The hello's desks are the plugin's list; each `desk` call moves it, is
/// handed to `on_desk` and answered `null`; one off its shape is refused.
fn a_desk_move_reaches_on_desk_and_the_desk_list() {
    let hello = json!({ "hello": "taji-plugin/1", "taji": "0.1.0", "desks": ["D1"] });
    let mut k = Kernel::greeted("toy", &std::env::temp_dir(), &hello);
    let desks = |k: &mut Kernel| {
        let id = k.call("verb", json!({ "route": "toy/desks", "args": {} }));
        let line = k.next();
        assert_eq!(line["id"], id);
        line["ok"].clone()
    };
    assert_eq!(desks(&mut k), json!(["D1"]));
    let id = k.call("desk", json!({ "made": "D2" }));
    assert_eq!(k.next(), json!({ "id": id, "ok": null }));
    assert_eq!(
        k.next(),
        json!({ "set": { "node": "moved", "value": { "made": "D2" } } })
    );
    assert_eq!(desks(&mut k), json!(["D1", "D2"]));
    let id = k.call("desk", json!({ "deleted": "D1" }));
    assert_eq!(k.next(), json!({ "id": id, "ok": null }));
    assert_eq!(
        k.next(),
        json!({ "set": { "node": "moved", "value": { "deleted": "D1" } } })
    );
    let id = k.call("desk", json!({ "restored": "D1" }));
    assert_eq!(k.next(), json!({ "id": id, "ok": null }));
    assert_eq!(
        k.next(),
        json!({ "set": { "node": "moved", "value": { "restored": "D1" } } })
    );
    assert_eq!(desks(&mut k), json!(["D1", "D2"]));
    let id = k.call("desk", json!({ "moved": "D1" }));
    let line = k.next();
    assert_eq!(line["id"], id);
    assert_eq!(line["refusal"]["status"], 400);
    assert_eq!(line["refusal"]["error"], "bad_ask");
    assert!(k.finish().0.success());
}

/// A `process` row's asks name it as `automation`; its `seated` runs
/// `on_seated` in a turn of that row, and its `park`, with no `on_park`, is
/// answered at its turn's end.
fn a_process_rows_asks_and_calls_name_its_automation() {
    let home = std::env::temp_dir().join(format!("taji-sdk-row-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&home);
    std::fs::create_dir_all(&home).unwrap();
    let mut k = Kernel::started_in("toy", &home);
    let id = k.call("verb", json!({ "route": "toy/automate", "args": {} }));
    let decide = k.next();
    let intent = decide["decide"]["intents"][0].clone();
    assert_eq!(
        decide["decide"],
        json!({ "automation": "desk/buy", "id": "open", "intents": [intent], "decision": "buy", "detail": null })
    );
    k.send(&json!({ "ask": decide["ask"], "ok": { "at": "2026-12-15T15:00:00Z" } }));
    let place = k.next();
    assert_eq!(
        place["place"],
        json!({ "automation": "desk/buy", "decision": "open", "intent": intent, "order": { "o": 1 } })
    );
    let outcome = json!({ "Accepted": { "intent_id": intent } });
    k.send(&json!({ "ask": place["ask"], "ok": { "intent_id": intent, "outcome": outcome, "held": false } }));
    assert_eq!(k.next(), json!({ "id": id, "ok": { "placed": intent } }));

    let seated = json!({
        "key": "seat:desk/toy/buy", "desk": "desk", "name": "buy", "account": "sim-1",
        "side": "sim", "bound": true, "why": null,
        "orders": { "classes": ["equity"], "kinds": ["market"], "reprice": false },
        "reads": [], "caps": {
            "notional_cap": "1000", "max_contracts": "1", "max_future_contracts": "0",
            "max_intents_per_minute": 6, "max_ref_price_age_ms": 5000, "position_limits": {},
        },
        "through": { "n": 0, "at": null }, "open": [], "automation": "desk/buy",
    });
    let id = k.call("seated", seated);
    let policy = k.next();
    assert_eq!(
        policy["policy"],
        json!({ "automation": "desk/buy", "policy": { "p": "buy" } })
    );
    k.send(&json!({ "ask": policy["ask"], "ok": null }));
    assert_eq!(k.next(), json!({ "id": id, "ok": null }));
    let id = k.call(
        "park",
        json!({ "deadline_ms": 30000, "automation": "desk/buy" }),
    );
    assert_eq!(k.next(), json!({ "id": id, "ok": null }));
    assert!(k.finish().0.success());
}

/// Two `process` rows of one plugin feed at once, each its own facts: a
/// row's feed ends only by the kernel's frame.
fn two_rows_feed_at_once_each_its_own_facts() {
    let home = std::env::temp_dir().join(format!("taji-sdk-rows-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&home);
    std::fs::create_dir_all(&home).unwrap();
    let mut k = Kernel::started_in("toy", &home);
    let id = k.call("verb", json!({ "route": "toy/feeds", "args": {} }));
    let mut fed = Vec::new();
    for row in ["desk/buy", "desk/sell"] {
        let ask = k.next();
        assert_eq!(ask["feed"], json!({ "after": null, "automation": row }));
        let n = ask["ask"].as_u64().unwrap();
        k.send(&json!({ "ask": n, "ok": { "feed": n } }));
        fed.push(n);
    }
    let at = json!({ "n": 1, "at": "2026-12-15T15:00:01Z" });
    for (n, side) in fed.iter().zip(["Bought", "Sold"]) {
        k.send(&json!({ "feed": n, "at": at, "fact": { side: 1 } }));
    }
    for n in fed.iter().rev() {
        assert_eq!(
            k.next()["unsubscribe"],
            json!({ "feed": n }),
            "dropped, each unsubscribes"
        );
    }
    assert_eq!(
        k.next(),
        json!({ "id": id, "ok": { "buy": { "Bought": 1 }, "sell": { "Sold": 1 }, "ended": false } })
    );
    assert!(k.finish().0.success());
}

/// `Cx::records` and `Cx::replay` are the hello's, `false` where it names none.
fn records_and_replay_are_the_hellos() {
    for said in [
        json!({ "records": true }),
        json!({ "records": false, "replay": true }),
        json!({}),
    ] {
        let mut hello = json!({ "hello": "taji-plugin/1", "taji": "0.1.0" });
        (hello.as_object_mut().unwrap()).extend(said.as_object().unwrap().clone());
        let mut k = Kernel::greeted("toy", &std::env::temp_dir(), &hello);
        let id = k.call("verb", json!({ "route": "toy/hello", "args": {} }));
        let read = json!({ "records": said["records"] == true, "replay": said["replay"] == true });
        assert_eq!(k.next(), json!({ "id": id, "ok": read }), "{hello}");
        assert!(k.finish().0.success());
    }
}

/// An `on_desk` that panics leaves its move answered and kept, logged on
/// stderr, and the next move still reaches `on_desk` and the desk list.
fn a_panicking_on_desk_leaves_later_moves_heard() {
    let hello = json!({ "hello": "taji-plugin/1", "taji": "0.1.0", "desks": [] });
    let mut k = Kernel::greeted("toy", &std::env::temp_dir(), &hello);
    let id = k.call("desk", json!({ "made": "PANIC" }));
    assert_eq!(k.next(), json!({ "id": id, "ok": null }));
    let id = k.call("desk", json!({ "made": "D9" }));
    assert_eq!(k.next(), json!({ "id": id, "ok": null }));
    assert_eq!(
        k.next(),
        json!({ "set": { "node": "moved", "value": { "made": "D9" } } })
    );
    let id = k.call("verb", json!({ "route": "toy/desks", "args": {} }));
    assert_eq!(k.next(), json!({ "id": id, "ok": ["D9", "PANIC"] }));
    let (status, err) = k.finish();
    assert!(status.success());
    assert!(
        err.contains("taji-sdk: on_desk panicked on the desk move Made(\"PANIC\")"),
        "stderr: {err}"
    );
}

/// `changed`, `field`, `event`, a notice, `search` and `busy` each go out
/// as the protocol's unasked line, in the order said.
fn pushed_lines_keep_the_protocols_shape() {
    let mut k = Kernel::started("toy");
    let id = k.call("verb", json!({ "route": "toy/tell", "args": {} }));
    for line in [
        json!({ "changed": { "path": "desk/D1/toy/levels" } }),
        json!({ "field": { "node": "desk/D1", "key": "toy", "value": { "flip": "6000" } } }),
        json!({ "field": { "node": "", "key": "toy", "value": null } }),
        json!({ "event": { "title": "SPY flipped", "words": "gamma turned negative", "node": "desk/D1/toy/levels", "notice": false } }),
        json!({ "event": { "title": "SPY flipped", "words": null, "node": null, "notice": true } }),
        json!({ "search": { "desk": "D1", "texts": ["spx gamma", "flip"], "found": "gamma flip" } }),
        json!({ "search": { "desk": "D2", "texts": [], "found": null } }),
        json!({ "busy": { "items": ["backfill SPY"] } }),
        json!({ "id": id, "ok": {} }),
    ] {
        assert_eq!(k.next(), line);
    }
    assert!(k.finish().0.success());
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.get(1).is_some_and(|a| a == "child") {
        child(args.get(2).map_or("", String::as_str));
    }
    let tests: &[(&str, fn())] = &[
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
            "an_answer_over_the_maximum_is_refused_and_the_plugin_lives_on",
            an_answer_over_the_maximum_is_refused_and_the_plugin_lives_on,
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
        #[cfg(unix)]
        (
            "a_child_ask_round_trips_through_handle",
            a_child_ask_round_trips_through_handle,
        ),
        (
            "an_end_with_no_on_ended_is_answered_and_dropped",
            an_end_with_no_on_ended_is_answered_and_dropped,
        ),
        ("a_pull_answers_its_bindings", a_pull_answers_its_bindings),
        (
            "a_scan_round_trips_through_handle",
            a_scan_round_trips_through_handle,
        ),
        (
            "a_scan_whose_end_waits_behind_its_frames_sends_no_more",
            a_scan_whose_end_waits_behind_its_frames_sends_no_more,
        ),
        ("a_buy_names_its_call", a_buy_names_its_call),
        (
            "held_reads_each_series_the_store_holds",
            held_reads_each_series_the_store_holds,
        ),
        (
            "a_desk_move_reaches_on_desk_and_the_desk_list",
            a_desk_move_reaches_on_desk_and_the_desk_list,
        ),
        (
            "records_and_replay_are_the_hellos",
            records_and_replay_are_the_hellos,
        ),
        (
            "a_panicking_on_desk_leaves_later_moves_heard",
            a_panicking_on_desk_leaves_later_moves_heard,
        ),
        (
            "pushed_lines_keep_the_protocols_shape",
            pushed_lines_keep_the_protocols_shape,
        ),
        (
            "a_process_rows_asks_and_calls_name_its_automation",
            a_process_rows_asks_and_calls_name_its_automation,
        ),
        (
            "two_rows_feed_at_once_each_its_own_facts",
            two_rows_feed_at_once_each_its_own_facts,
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
