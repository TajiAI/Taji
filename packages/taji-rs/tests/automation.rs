//! An armed child against a hand-driven kernel: this test binary, re-executed
//! as `child <mode>` with its `HOME` a row's state directory, is the program;
//! each test writes the kernel's `taji-automation/1` lines to its stdin and
//! reads the program's from its stdout. A program writes what it saw to
//! `report.json` in its `HOME`.

use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::time::Duration;

use serde_json::{Value, json};
use taji_sdk::automation::{Decision, Error, Program};

/// A market buy of one SPY share, as the kernel's `OrderKind` JSON.
fn buy() -> Value {
    json!({ "Order": {
        "instrument": { "Equity": { "symbol": "SPY" } }, "side": "Buy", "qty": "1",
        "entry": "Market", "exits": [], "tif": "Gtc", "session": "regular",
        "notional": null, "effect": null, "constraints": null, "chase": null,
    } })
}

/// The stderr line a program writes after each `report.json`.
const REPORTED: &str = "taji-sdk-test: report.json written";

fn report(value: &Value) {
    let home = PathBuf::from(std::env::var_os("HOME").unwrap());
    std::fs::write(home.join("report.json"), value.to_string()).unwrap();
    eprintln!("{REPORTED}");
}

/// Waits for the kernel to close stdin, which exits the process.
fn idle() -> ! {
    loop {
        std::thread::park();
    }
}

fn child(mode: &str) -> ! {
    match mode {
        "trade" => {
            let (lane, hello) = Program::new().start();
            let done = lane.turn(|t| {
                let d = t.decide(&Decision::new("open", "buy").detail(json!({"n": 1})).order(buy()))?;
                let placed = t.place(&d.intents()[0])?;
                Ok::<_, Error>(json!({ "params": hello.params, "at": d.at(), "outcome": format!("{:?}", placed.outcome) }))
            });
            report(&done.unwrap_or_else(|e| json!({ "error": e.to_string() })));
        }
        "park" => {
            let program = Program::new().on_park(|park| {
                report(&json!({ "parked": park.deadline_ms }));
            });
            let (lane, _) = program.start();
            let _ = lane.turn(|t| {
                let d = t.decide(&Decision::new("open", "buy").order(buy()))?;
                t.place(&d.intents()[0])
            });
        }
        "restart" => {
            let (lane, _) = Program::new().start();
            let decision = (lane.pending().into_iter().next())
                .unwrap_or_else(|| Decision::new("open", "buy").order(buy()));
            let _ = lane.turn(|t| {
                let d = t.decide(&decision)?;
                for intent in d.unplaced() {
                    t.place(intent)?;
                }
                Ok::<_, Error>(())
            });
            report(&json!({ "pending": lane.pending().len() }));
        }
        "feed" => {
            let (lane, _) = Program::new().start();
            let mut seen = Vec::new();
            for fed in lane.feed().unwrap() {
                seen.push(fed.fact);
                report(&json!({ "facts": seen }));
            }
        }
        "refusals" => {
            let (lane, _) = Program::new().start();
            let words: Vec<String> = (0..REFUSALS.len())
                .map(|_| match lane.turn(|t| t.facts()) {
                    Ok(_) => "ok".to_owned(),
                    Err(e) => format!("{e:?}").split('(').next().unwrap().to_owned(),
                })
                .collect();
            report(&json!({ "errors": words }));
        }
        "refeed" => {
            let (lane, _) = Program::new().start();
            let mut first = lane.feed().unwrap();
            report(&json!({ "first": "open" }));
            let _second = lane.feed_after(None).unwrap();
            assert_eq!(first.next(), None);
            let ended = first.ended().expect("the kernel's end");
            let word = format!("{ended:?}").split('(').next().unwrap().to_owned();
            report(&json!({ "first": word, "said": ended.to_string() }));
        }
        "seated" => {
            let program = Program::new().on_seated(|t, seated| {
                t.policy(&json!({ "p": seated.name })).unwrap();
            });
            program.start();
            report(&json!({ "started": true }));
        }
        other => panic!("no mode {other}"),
    }
    idle()
}

/// Each refusal the kernel may answer an ask with, and the error it is.
const REFUSALS: [(u16, &str, &str); 15] = [
    (403, "lane", "Lane"),
    (403, "orders", "Orders"),
    (409, "side", "Side"),
    (409, "held", "Held"),
    (409, "parked", "Parked"),
    (400, "bad_ask", "BadAsk"),
    (409, "undecided", "Undecided"),
    (409, "undeclared", "Undeclared"),
    (409, "protective", "Protective"),
    (409, "decision", "Decision"),
    (403, "not_granted", "NotGranted"),
    (409, "cursor", "Cursor"),
    (409, "proposal", "Proposal"),
    (409, "replaced", "Replaced"),
    (409, "refused", "Other"),
];

const WAIT: Duration = Duration::from_secs(10);

/// The row's `Seated`, its feed `through` `n`.
fn seated(through: u64) -> Value {
    json!({
        "key": "seat:desk/acme/buy", "desk": "desk", "name": "buy", "account": "sim-1",
        "side": "sim", "bound": true, "why": null,
        "orders": { "classes": ["equity"], "kinds": ["market"], "reprice": false },
        "reads": ["bars"],
        "caps": {
            "notional_cap": "1000", "max_contracts": "1", "max_future_contracts": "0",
            "max_intents_per_minute": 6, "max_ref_price_age_ms": 5000,
            "position_limits": { "SPY": "10" },
        },
        "through": { "n": through, "at": null }, "open": [],
    })
}

struct Kernel {
    child: Child,
    stdin: Option<ChildStdin>,
    lines: Receiver<Value>,
    /// One per `report.json` the program wrote.
    reported: Receiver<()>,
    home: PathBuf,
}

impl Kernel {
    /// A state directory of its own for test `name`, empty.
    fn home(name: &str) -> PathBuf {
        let home = std::env::temp_dir().join(format!("taji-sdk-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        std::fs::create_dir_all(&home).unwrap();
        home
    }

    /// The program in `mode`, its hello answered with `params` and `seated`.
    fn started(mode: &str, home: &Path, seated: &Value) -> Self {
        let mut child = Command::new(std::env::current_exe().unwrap())
            .args(["child", mode])
            .env("HOME", home)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let stderr = child.stderr.take().unwrap();
        let (wrote, reported) = channel();
        std::thread::spawn(move || {
            for text in BufReader::new(stderr).lines() {
                let Ok(text) = text else { return };
                if text == REPORTED {
                    let _ = wrote.send(());
                } else {
                    eprintln!("{text}");
                }
            }
        });
        let stdout = child.stdout.take().unwrap();
        let (tx, lines) = channel();
        std::thread::spawn(move || {
            for text in BufReader::new(stdout).lines() {
                let Ok(text) = text else { return };
                let line = serde_json::from_str(&text)
                    .unwrap_or_else(|e| json!({ "not_json": text, "why": e.to_string() }));
                if tx.send(line).is_err() {
                    return;
                }
            }
        });
        let mut k = Self {
            stdin: child.stdin.take(),
            child,
            lines,
            reported,
            home: home.to_owned(),
        };
        assert_eq!(k.next(), json!({ "hello": "taji-automation/1" }));
        k.send(&json!({
            "hello": "taji-automation/1", "taji": "0.4.0",
            "params": { "mode": mode }, "seated": seated,
        }));
        k
    }

    fn send(&mut self, msg: &Value) {
        let stdin = self.stdin.as_mut().unwrap();
        writeln!(stdin, "{msg}").unwrap();
        stdin.flush().unwrap();
    }

    fn next(&self) -> Value {
        let line = self.quiet(WAIT.as_millis() as u64);
        assert!(line.is_some(), "the program said nothing in {WAIT:?}");
        line.unwrap()
    }

    /// The next line, or `None` after `ms` of silence.
    fn quiet(&self, ms: u64) -> Option<Value> {
        match self.lines.recv_timeout(Duration::from_millis(ms)) {
            Ok(line) => {
                assert!(
                    line.get("not_json").is_none(),
                    "stdout is not protocol: {line}"
                );
                Some(line)
            }
            Err(RecvTimeoutError::Timeout | RecvTimeoutError::Disconnected) => None,
        }
    }

    /// The next line, an ask of `kind`: its number and body.
    fn asked(&self, kind: &str) -> (u64, Value) {
        let line = self.next();
        assert!(line.get(kind).is_some(), "a `{kind}` ask, not {line}");
        (line["ask"].as_u64().unwrap(), line[kind].clone())
    }

    fn answer(&mut self, n: u64, ok: Value) {
        self.send(&json!({ "ask": n, "ok": ok }));
    }

    /// `report.json` as it stands, if written.
    fn written(&self) -> Option<Value> {
        let report = std::fs::read(self.home.join("report.json")).ok()?;
        serde_json::from_slice(&report).ok()
    }

    /// Blocks until the program writes `report.json` again.
    fn rewritten(&self, report: Option<&Value>) {
        let wrote = self.reported.recv_timeout(WAIT);
        assert!(wrote.is_ok(), "no report in {WAIT:?}: {report:?}");
    }

    /// `report.json`, once the program has written it.
    fn report(&self) -> Value {
        loop {
            if let Some(report) = self.written() {
                return report;
            }
            self.rewritten(None);
        }
    }

    /// Until `report.json`'s `key` is `wanted`, read again at each write.
    fn report_as(&self, key: &str, wanted: &Value) {
        loop {
            let report = self.report();
            if &report[key] == wanted {
                return;
            }
            self.rewritten(Some(&report));
        }
    }

    /// Closes stdin: the program exits 0.
    fn finish(mut self) {
        drop(self.stdin.take());
        assert!(self.child.wait().unwrap().success());
    }
}

fn placed(intent: &Value) -> Value {
    json!({ "intent_id": intent, "outcome": { "Accepted": { "intent_id": intent } }, "held": false })
}

fn an_armed_child_round_trips_decide_and_place() {
    let home = Kernel::home("trade");
    let mut k = Kernel::started("trade", &home, &seated(0));
    let (n, decide) = k.asked("decide");
    let intent = decide["intents"][0].clone();
    assert_eq!(
        decide,
        json!({ "id": "open", "intents": [intent], "decision": "buy", "detail": { "n": 1 } })
    );
    k.answer(n, json!({ "at": "2026-12-15T15:00:00Z" }));
    let (n, place) = k.asked("place");
    assert_eq!(
        place,
        json!({ "decision": "open", "intent": intent, "order": buy() })
    );
    k.answer(n, placed(&intent));
    let report = k.report();
    assert_eq!(
        report,
        json!({
            "params": { "mode": "trade" }, "at": "2026-12-15T15:00:00Z",
            "outcome": format!("Accepted {{ intent_id: {intent} }}"),
        })
    );
    k.finish();
}

fn park_answers_at_the_end_of_a_turn() {
    let home = Kernel::home("park");
    let mut k = Kernel::started("park", &home, &seated(0));
    let (n, decide) = k.asked("decide");
    k.send(&json!({ "id": 7, "park": { "deadline_ms": 30000 } }));
    assert_eq!(k.quiet(300), None, "a park waits for the turn's decide");
    k.answer(n, json!({ "at": "2026-12-15T15:00:00Z" }));
    let (n, _) = k.asked("place");
    assert!(
        !home.join("report.json").exists(),
        "on_park runs after the turn"
    );
    k.answer(n, placed(&decide["intents"][0]));
    assert_eq!(k.next(), json!({ "id": 7, "ok": null }));
    assert_eq!(k.report(), json!({ "parked": 30000 }));
    k.finish();
}

fn a_restart_resends_the_same_decision_and_intent_ids() {
    let home = Kernel::home("restart");
    let mut k = Kernel::started("restart", &home, &seated(0));
    let (n, decided) = k.asked("decide");
    k.answer(n, json!({ "at": "2026-12-15T15:00:00Z" }));
    let (_, place) = k.asked("place");
    // The program ends with its place unanswered.
    k.finish();

    let mut k = Kernel::started("restart", &home, &seated(0));
    let (n, again) = k.asked("decide");
    assert_eq!(again, decided, "the same decision id and intents");
    k.answer(n, json!({ "at": "2026-12-15T15:00:00Z" }));
    let (n, placed_again) = k.asked("place");
    assert_eq!(placed_again, place, "the same intent id and order");
    k.answer(n, placed(&place["intent"]));
    k.report_as("pending", &json!(0));
    k.finish();
}

fn the_feed_cursor_survives_a_restart_and_does_not_replay() {
    let home = Kernel::home("feed");
    let mut k = Kernel::started("feed", &home, &seated(0));
    let (n, feed) = k.asked("feed");
    assert_eq!(feed, json!({ "after": null }));
    k.answer(n, json!({ "feed": n }));
    let at = |m: u64| json!({ "n": m, "at": format!("2026-12-15T15:00:0{m}Z") });
    for m in [1, 2] {
        k.send(&json!({ "feed": n, "at": at(m), "fact": { "Filled": { "n": m } } }));
    }
    k.report_as(
        "facts",
        &json!([{ "Filled": { "n": 1 } }, { "Filled": { "n": 2 } }]),
    );
    k.finish();

    // The hello's `through` is the last seat's, before both facts.
    let mut k = Kernel::started("feed", &home, &seated(0));
    let (n, feed) = k.asked("feed");
    assert_eq!(
        feed,
        json!({ "after": at(2) }),
        "after the last fact yielded"
    );
    k.answer(n, json!({ "feed": n }));
    k.send(&json!({ "feed": n, "at": at(3), "fact": { "Filled": { "n": 3 } } }));
    k.report_as("facts", &json!([{ "Filled": { "n": 3 } }]));
    k.finish();
}

fn each_refusal_is_its_typed_error() {
    let home = Kernel::home("refusals");
    let mut k = Kernel::started("refusals", &home, &seated(0));
    for (status, error, _) in REFUSALS {
        let (n, _) = k.asked("facts");
        k.send(&json!({ "ask": n, "refusal": { "status": status, "error": error, "reason": "as said" } }));
    }
    let words: Vec<&str> = REFUSALS.iter().map(|(_, _, word)| *word).collect();
    assert_eq!(k.report(), json!({ "errors": words }));
    k.finish();
}

fn the_hellos_seated_runs_on_seated_before_start_returns() {
    let home = Kernel::home("seated");
    let mut k = Kernel::started("seated", &home, &seated(0));
    let (n, policy) = k.asked("policy");
    assert_eq!(policy, json!({ "policy": { "p": "buy" } }));
    assert_eq!(k.quiet(300), None);
    assert!(
        !home.join("report.json").exists(),
        "start waits for on_seated"
    );
    k.answer(n, Value::Null);
    assert_eq!(k.report(), json!({ "started": true }));
    k.finish();
}

fn a_second_feed_ends_the_first() {
    let home = Kernel::home("refeed");
    let mut k = Kernel::started("refeed", &home, &seated(0));
    let (n, _) = k.asked("feed");
    k.answer(n, json!({ "feed": n }));
    k.report_as("first", &json!("open"));
    // As the kernel's host does: the first's end, then the second's answer.
    let (m, _) = k.asked("feed");
    let why = format!("this row's `feed` {m} replaces it");
    k.send(&json!({ "feed": n, "end": { "status": 409, "error": "replaced", "reason": why } }));
    k.answer(m, json!({ "feed": m }));
    k.report_as("first", &json!("Replaced"));
    assert_eq!(k.report()["said"], format!("409 replaced: {why}"));
    k.finish();
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.get(1).is_some_and(|a| a == "child") {
        child(args.get(2).map_or("", String::as_str));
    }
    let tests: &[(&str, fn())] = &[
        (
            "an_armed_child_round_trips_decide_and_place",
            an_armed_child_round_trips_decide_and_place,
        ),
        (
            "park_answers_at_the_end_of_a_turn",
            park_answers_at_the_end_of_a_turn,
        ),
        (
            "a_restart_resends_the_same_decision_and_intent_ids",
            a_restart_resends_the_same_decision_and_intent_ids,
        ),
        (
            "the_feed_cursor_survives_a_restart_and_does_not_replay",
            the_feed_cursor_survives_a_restart_and_does_not_replay,
        ),
        (
            "each_refusal_is_its_typed_error",
            each_refusal_is_its_typed_error,
        ),
        (
            "the_hellos_seated_runs_on_seated_before_start_returns",
            the_hellos_seated_runs_on_seated_before_start_returns,
        ),
        ("a_second_feed_ends_the_first", a_second_feed_ends_the_first),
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
