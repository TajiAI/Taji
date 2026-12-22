# Strategies

**A strategy is a source of orders that a process plugin proposes and you arm in Taji: from then on it places, reprices and cancels orders on one account, inside the caps, instruments, hours, order kinds and program you armed, through the same order path as every other order, until you halt or disarm it.** Today a strategy trades only a sim or paper account whose approvals are off, and only an installed plugin proposes one.

A plugin declares `[orders]` to say what its strategies may place. It proposes a strategy for a desk and an account, and the kernel copies what the proposal names and measures the lines of its arm form from that copy. You read the form and arm it. The kernel then gives the strategy a lane: either a program of the plugin's that Taji starts itself in the sandbox (a `child` row), or the plugin's own process (a `process` row). Every send on the lane goes through one door into the account's order path.

```mermaid
flowchart LR
  plugin["Plugin process"] -->|"propose, check"| kernel["Kernel"]
  you["You"] -->|"arm the form"| kernel
  kernel -->|"starts in the sandbox"| child["Armed child"]
  child -->|"its lane"| door["Strategy door"]
  plugin -->|"its lane, a process row"| door
  door --> path["Order path: gate, journal, venue"]
  you -->|"halt, resume, disarm"| kernel
```

Read it from the left. The plugin proposes; nothing trades until you arm. An armed `child` row's program, started by the kernel from the bytes you armed, asks on its own standard input and output; a `process` row's asks come from the plugin's process, each naming the row. Both reach the order path only through the door, which takes the row from the lane it was asked on, never from the ask. You halt, resume and disarm the row from Taji's window, your agent, or the wire.

## What does a strategy look like at work?

`strategy` is a process plugin in Rust on `taji-sdk`. On each desk it proposes two strategies on the keyless `taji_sim` account:

- **`scheduled_buy`**, a `child` row: the program `bin/scheduled-buy` in its package, which buys one SPY share at the last one-minute close once a bar closes at or after its `at` parameter, moves its limit to the newest close two bars later, and cancels it three bars after that.
- **`on_call`**, a `process` row: the plugin's own process, which buys one QQQ share at the newest closed one-minute close each time its verb `strategy/buy` is called on the desk.

Its manifest:

```toml file="examples/strategy/strategy/taji-plugin.toml" title="taji-plugin.toml"
id = "strategy"
name = "Strategy"
version = "0.1.0"
taji = ">=0.4, <0.5"

[process]
run = ["strategy"]
start = "boot"

[grants]
reads = ["bars"]

[orders]
classes = ["equity"]
kinds = ["limit"]
reprice = true
runs = ["child", "process"]

[[kernel.verbs]]
route = "desk/{desk}/strategy/propose"
name = "strategy_propose"
description = "Proposes this desk's two strategies on a sim account (`taji_sim` unless `account` names another), for you to arm in Taji's window: `scheduled_buy`, a program Taji starts that buys one SPY share at the last close once a bar closes at or after `at` (UTC seconds), reprices it after two more bars and cancels it after five; and `on_call`, this plugin's own process, which buys one QQQ share each time `strategy/buy` is called. Answers each row's `{name, key, digest}`, or the `refusals` an arm would meet now, when it proposes nothing."
schema = { type = "object", required = ["at"], additionalProperties = false, properties = { at = { type = "integer" }, account = { type = "string" } } }
scopes = ["local", "agent"]

[[kernel.verbs]]
route = "desk/{desk}/strategy/buy"
name = "strategy_buy"
description = "Has this desk's armed `on_call` strategy buy one QQQ share with a day limit at the close of the newest closed one-minute bar from `from` (UTC seconds) that the row's own bars read: `{intent, outcome}`."
schema = { type = "object", required = ["from"], additionalProperties = false, properties = { from = { type = "integer" } } }
scopes = ["local", "agent"]

[[kernel.verbs]]
route = "desk/{desk}/strategy/hold"
name = "strategy_hold"
description = "Holds one of this desk's strategies, `scheduled_buy` or `on_call`, as this plugin: its new orders are refused and its unfilled entries cancelled until `strategy/release`."
schema = { type = "object", required = ["name", "reason"], additionalProperties = false, properties = { name = { type = "string" }, reason = { type = "string" } } }
scopes = ["local", "agent"]

[[kernel.verbs]]
route = "desk/{desk}/strategy/release"
name = "strategy_release"
description = "Lifts this plugin's own hold of one of this desk's strategies, never yours or Taji's: `{released}`."
schema = { type = "object", required = ["name"], additionalProperties = false, properties = { name = { type = "string" } } }
scopes = ["local", "agent"]
```

1. **`[orders]`** says what any strategy of the plugin may place: equity limit orders, repriced, run as a child or in its own process. A proposal names a subset of these; an ask outside it is refused.
2. **`[grants] reads = ["bars"]`** lets its strategies declare `bars` as a read.
3. **`start = "boot"`** runs the process from Taji's start, so it hears each of its `process` rows' `seated` and `park` with no call.
4. **`desk/{desk}/strategy/propose`** checks and proposes both rows; **`strategy/buy`** has `on_call` buy; **`strategy/hold`** and **`strategy/release`** hold and release either row as the plugin.

The armed child's program:

```rust file="examples/strategy/strategy/src/bin/scheduled-buy.rs" title="src/bin/scheduled-buy.rs"
//! `scheduled_buy`'s armed child, which Taji starts in the sandbox from the
//! bytes you armed. It declares the row's policy when seated, finishes any
//! decision a restart left, reads what the row stands on, follows its feed,
//! then reads one-minute bars of its symbol and steps its [`Plan`] on each
//! closed one: a sight, a decision and a limit buy when due, a reprice, a
//! cancel. A park waits for the step in progress; asks refused meanwhile are
//! tried again on the next bar. A feed the kernel refuses or ends is opened
//! again after [`backoff`], one log line an attempt.

#![forbid(unsafe_code)]

use serde_json::json;
use std::sync::{Arc, Mutex, PoisonError};
use strategy::{Bar, Fact, Plan, Step, TIMEFRAME, backoff, holds, limit_buy, policy};
use taji_sdk::Decimal;
use taji_sdk::automation::{BarsAsk, BarsLine, Decision, Error, Lane, Program};

type Shared = Arc<Mutex<Plan>>;

fn main() {
    let (lane, hello) = Program::new()
        .on_park(|park| eprintln!("scheduled-buy: parked for {} ms", park.deadline_ms))
        .on_seated(|t, _| {
            if let Err(e) = t.policy(&policy()) {
                eprintln!("scheduled-buy: its policy was not declared: {e}");
            }
        })
        .start();
    let at = hello.params["at"].as_i64().unwrap_or_default();
    let symbol = hello.params["symbol"].as_str().unwrap_or("SPY").to_owned();
    let plan: Shared = Arc::new(Mutex::new(Plan::new(at)));

    for d in lane.pending() {
        if let Err(e) = lane.turn(|t| {
            let d = t.decide(&d)?;
            d.unplaced().try_for_each(|i| t.place(i).map(drop))
        }) {
            eprintln!("scheduled-buy: decision {} left unplaced: {e}", d.id());
        }
    }
    match lane.turn(|t| t.facts()) {
        Ok(facts) if holds(&facts.positions, &symbol) => lock(&plan).done(),
        Ok(facts) => {
            if let Some(working) = facts.working.first() {
                lock(&plan).working(working);
            }
        }
        Err(e) => eprintln!("scheduled-buy: its facts were not read: {e}"),
    }

    let fed = (lane.clone(), plan.clone());
    std::thread::spawn(move || follow(&fed.0, &fed.1));
    let mut failures = 0u32;
    loop {
        let from = lock(&plan).from();
        let ask = BarsAsk::of(format!("equity:{symbol}"), TIMEFRAME).from(from);
        let why = match lane.bars(&ask) {
            Ok(bars) => {
                let mut why = "ended".to_owned();
                for line in bars {
                    match line {
                        BarsLine::Bar { bar, forming, .. } => {
                            if let (false, Some(bar)) = (forming, Bar::of(&bar))
                                && bar.t >= from
                            {
                                failures = 0;
                                step(&lane, &plan, &symbol, at, bar);
                            }
                        }
                        BarsLine::State { state, why: said } => why = format!("{state:?}: {said}"),
                    }
                    if lock(&plan).is_done() {
                        break;
                    }
                }
                why
            }
            Err(e) => format!("refused: {e}"),
        };
        if lock(&plan).is_done() {
            break;
        }
        let wait = backoff(failures);
        eprintln!("scheduled-buy: bars {why}; open again in {wait:?}");
        std::thread::sleep(wait);
        failures = failures.saturating_add(1);
    }
    // Done: it idles, since an exit would be counted and restarted; Taji ends it.
    loop {
        std::thread::park();
    }
}

/// The row's own facts, each told to the plan, the feed opened again after
/// the kernel ends it.
fn follow(lane: &Lane, plan: &Shared) -> ! {
    let mut failures = 0u32;
    loop {
        let why = match lane.feed() {
            Ok(mut feed) => {
                (&mut feed).for_each(|fed| {
                    failures = 0;
                    lock(plan).fact(&Fact::of(&fed.fact));
                });
                feed.ended().map_or("ended".to_owned(), ToString::to_string)
            }
            Err(e) => format!("refused: {e}"),
        };
        let wait = backoff(failures);
        eprintln!("scheduled-buy: feed {why}; open again in {wait:?}");
        std::thread::sleep(wait);
        failures = failures.saturating_add(1);
    }
}

/// A closed bar steps the plan.
fn step(lane: &Lane, plan: &Shared, symbol: &str, at: i64, bar: Bar) {
    let next = lock(plan).bar(bar);
    let intent = lock(plan).intent().map(str::to_owned);
    let done = match (next, intent) {
        (Step::Wait, _) => return,
        (Step::Buy(price), _) => buy(lane, plan, symbol, at, price),
        (Step::Reprice(price), Some(intent)) => {
            lane.turn(|t| t.reprice(&intent, None, price)).map(drop)
        }
        (Step::Cancel, Some(intent)) => lane.turn(|t| t.cancel(&intent)).map(|_| lock(plan).done()),
        (Step::Reprice(_) | Step::Cancel, None) => Ok(()),
    };
    if let Err(e) = done {
        eprintln!("scheduled-buy: {next:?} refused: {e}");
    }
}

/// The due buy: a sight first, then one decision a schedule (`buy-<at>`),
/// placed unless the account already holds `symbol`.
fn buy(lane: &Lane, plan: &Shared, symbol: &str, at: i64, price: Decimal) -> Result<(), Error> {
    let id = format!("buy-{at}");
    let decision = (lane.pending().into_iter().find(|d| d.id() == id)).unwrap_or_else(|| {
        Decision::new(&id, "buy")
            .detail(json!({ "close": price, "at": at }))
            .order(limit_buy(symbol, price))
    });
    let placed = lane.turn(|t| {
        if holds(&t.sight()?.positions, symbol) {
            return Ok(None);
        }
        let d = t.decide(&decision)?;
        for intent in d.unplaced() {
            t.place(intent)?;
        }
        Ok(Some(d.intents()[0].id().to_owned()))
    });
    match placed {
        Ok(Some(intent)) => lock(plan).working(&intent),
        // Held already, or decided by an earlier run under other intents: this schedule is spent.
        Ok(None) | Err(Error::Decision(_)) => lock(plan).done(),
        Err(e) => return Err(e),
    }
    Ok(())
}

fn lock(plan: &Shared) -> std::sync::MutexGuard<'_, Plan> {
    plan.lock().unwrap_or_else(PoisonError::into_inner)
}
```

1. **`Program::new().on_park(…).on_seated(…).start()`** says the child's hello, `taji-automation/1`, and reads the kernel's answer: its parameters as armed and its row as seated. `on_seated` declares the row's discrepancy policy each time a trading root seats it.
2. **`lane.pending()`** re-sends any decision a restart left unplaced: the kernel answers its first stamp and places nothing twice.
3. **`t.facts()`** reads what the row stands on in its account: its positions and working orders.
4. **`lane.feed()`** follows the row's own facts, its fills and its orders' ends, from a cursor the SDK keeps in the row's state directory.
5. **`lane.bars(…)`** reads SPY's one-minute bars, the row's declared read, from the store from `at` and then live. Each closed bar steps the plan in `src/lib.rs`, whose decisions are plain functions with unit tests.
6. **`t.sight()`**, **`t.decide(…)`** and **`t.place(…)`**: when the plan is due, the child reads the venue's positions on SPY, journals a decision naming the order's intent, and places it. A place names an intent of a decided decision alone.
7. **`t.reprice(…)`** and **`t.cancel(…)`** move and withdraw the working order.

The plugin's process (`src/main.rs`) proposes with `cx.check` and `cx.propose`, trades `on_call` through `cx.automation("<desk>/on_call")`, the same `Lane`, and holds and releases rows with `cx.hold` and `cx.release`.

The capture builds the plugin, packs it with its program at `bin/scheduled-buy` into a registry the kernel trusts, installs it, and mints the vault. Where an answer below says `<sha256>`, Taji's own carries the hash itself, which is your build's and not this page's. `POST /verb/desk/<desk>/strategy/propose` with `{"at": <the capture's instant plus 120 s>}` answered:

```json file="examples/strategy/proposed.json"
{
  "rows": [
    {
      "digest": "<sha256>",
      "key": "seat:01a241ad-34c0-75ea-b767-427c00000002/strategy/scheduled_buy",
      "name": "scheduled_buy"
    },
    {
      "digest": "<sha256>",
      "key": "seat:01a241ad-34c0-75ea-b767-427c00000002/strategy/on_call",
      "name": "on_call"
    }
  ]
}
```

`GET /read/strategies/<desk>/strategy/scheduled_buy/arm` read the form the kernel measured:

```json file="examples/strategy/form.json"
{
  "lines": [
    {
      "n": 1,
      "text": "sim (taji_sim), sim; on desk 01a241ad-34c0-75ea-b767-427c00000002"
    },
    {
      "n": 2,
      "text": "Runs <sha256> in the sandbox, started by Taji"
    },
    {
      "n": 2,
      "text": "strategy 0.1.0 (<sha256>)"
    },
    {
      "n": 3,
      "text": "At most $200 an order, 1 shares or contracts an order, 0 futures an order, 6 orders a minute"
    },
    {
      "n": 3,
      "text": "Only SPY: at most 1 held"
    },
    {
      "n": 4,
      "text": "Only in regular trading hours"
    },
    {
      "n": 4,
      "text": "Until you disarm it"
    },
    {
      "n": 4,
      "text": "While Taji is not running, an entry resting at the venue can fill; only exits the venue holds protect it until Taji starts again"
    },
    {
      "n": 5,
      "text": "Places equity as limit"
    },
    {
      "n": 5,
      "text": "May reprice"
    },
    {
      "n": 6,
      "text": "Reads bars"
    },
    {
      "n": 6,
      "text": "Sets aside $200 of taji_sim"
    },
    {
      "n": 7,
      "text": "Sees taji_sim's positions, working orders and fills on SPY, yours included"
    },
    {
      "n": 8,
      "text": "at = 1796398320"
    },
    {
      "n": 8,
      "text": "symbol = \"SPY\""
    },
    {
      "n": 9,
      "text": "Shipped in strategy's package"
    }
  ],
  "says": "Buys one SPY share at the last one-minute close once a bar closes at or after 1796398320, unless the account already holds it; moves the limit to the last close after 2 more bars and cancels it after 5.",
  "digest": "<sha256>",
  "by_hand": false,
  "refusals": []
}
```

Posting its `digest` to `POST /verb/strategies/<desk>/strategy/scheduled_buy/arm` armed it:

```json file="examples/strategy/armed.json"
{
  "key": "seat:01a241ad-34c0-75ea-b767-427c00000002/strategy/scheduled_buy",
  "state": "armed",
  "digest": "<sha256>"
}
```

`on_call` was armed the same way, and `GET /read/strategies` listed both:

```json file="examples/strategy/rows.json"
{
  "rows": [
    {
      "account": "taji_sim",
      "armed_at": "2026-12-04T15:30:00Z",
      "by_hand": false,
      "capital_usd": "200",
      "caps": {
        "max_contracts": "1",
        "max_future_contracts": "0",
        "max_intents_per_minute": 6,
        "max_ref_price_age_ms": 60000,
        "notional_cap": "200",
        "position_limits": {
          "QQQ": "1"
        }
      },
      "conditions": [],
      "desk": "01a241ad-34c0-75ea-b767-427c00000002",
      "expires": null,
      "holds": {
        "agent": null,
        "kernel": null,
        "person": null,
        "source": null
      },
      "key": "seat:01a241ad-34c0-75ea-b767-427c00000002/strategy/on_call",
      "name": "on_call",
      "orders": {
        "classes": [
          "equity"
        ],
        "kinds": [
          "limit"
        ],
        "reprice": false
      },
      "plugin": "strategy",
      "plugin_live": false,
      "program_digest": null,
      "runner": "process",
      "side": "sim",
      "state": "armed"
    },
    {
      "account": "taji_sim",
      "armed_at": "2026-12-04T15:30:00Z",
      "by_hand": false,
      "capital_usd": "200",
      "caps": {
        "max_contracts": "1",
        "max_future_contracts": "0",
        "max_intents_per_minute": 6,
        "max_ref_price_age_ms": 60000,
        "notional_cap": "200",
        "position_limits": {
          "SPY": "1"
        }
      },
      "conditions": [],
      "desk": "01a241ad-34c0-75ea-b767-427c00000002",
      "expires": null,
      "holds": {
        "agent": null,
        "kernel": null,
        "person": null,
        "source": null
      },
      "key": "seat:01a241ad-34c0-75ea-b767-427c00000002/strategy/scheduled_buy",
      "name": "scheduled_buy",
      "orders": {
        "classes": [
          "equity"
        ],
        "kinds": [
          "limit"
        ],
        "reprice": true
      },
      "plugin": "strategy",
      "plugin_live": false,
      "program_digest": "<sha256>",
      "runner": "child",
      "side": "sim",
      "state": "armed"
    }
  ]
}
```

Nothing was placed. A row acts only on a linked provider's prices: a plugin's own source never feeds a read an order acts on, and this capture's kernel is keyless, its bars samplefeed's, a plugin's. So the armed child asked for SPY's bars, was refused, and waited, opening them again after 1 s, then twice as long each time up to 30 s; `strategy/buy` would be refused the same way. On a Taji with a linked provider that streams bars, the child buys once a bar closes at or after `at`.

Then `POST …/scheduled_buy/halt` with `{"reason": "lunch"}` held it:

```json file="examples/strategy/halted.json"
{
  "key": "seat:01a241ad-34c0-75ea-b767-427c00000002/strategy/scheduled_buy",
  "state": "held",
  "holder": "person",
  "reason": "lunch",
  "positions": [],
  "working": [],
  "cancelled": [],
  "left": []
}
```

`POST …/scheduled_buy/resume` lifted your hold:

```json file="examples/strategy/resumed.json"
{
  "key": "seat:01a241ad-34c0-75ea-b767-427c00000002/strategy/scheduled_buy",
  "state": "armed",
  "released": [
    "person"
  ],
  "lifted": [],
  "conditions": [],
  "source": null
}
```

`POST …/scheduled_buy/disarm` disarmed it:

```json file="examples/strategy/disarmed.json"
{
  "key": "seat:01a241ad-34c0-75ea-b767-427c00000002/strategy/scheduled_buy",
  "state": "disarmed",
  "holder": "person",
  "reason": "disarmed",
  "positions": [],
  "working": [],
  "cancelled": [],
  "left": []
}
```

And the list held `on_call` alone:

```json file="examples/strategy/left.json"
{
  "rows": [
    {
      "account": "taji_sim",
      "armed_at": "2026-12-04T15:30:00Z",
      "by_hand": false,
      "capital_usd": "200",
      "caps": {
        "max_contracts": "1",
        "max_future_contracts": "0",
        "max_intents_per_minute": 6,
        "max_ref_price_age_ms": 60000,
        "notional_cap": "200",
        "position_limits": {
          "QQQ": "1"
        }
      },
      "conditions": [],
      "desk": "01a241ad-34c0-75ea-b767-427c00000002",
      "expires": null,
      "holds": {
        "agent": null,
        "kernel": null,
        "person": null,
        "source": null
      },
      "key": "seat:01a241ad-34c0-75ea-b767-427c00000002/strategy/on_call",
      "name": "on_call",
      "orders": {
        "classes": [
          "equity"
        ],
        "kinds": [
          "limit"
        ],
        "reprice": false
      },
      "plugin": "strategy",
      "plugin_live": false,
      "program_digest": null,
      "runner": "process",
      "side": "sim",
      "state": "armed"
    }
  ]
}
```

*Captured 2026-12-04 on a keyless headless kernel, the plugin installed from a local signed registry, its rows on `taji_sim`.*

## How does a plugin propose one?

It declares `[orders]` ([the manifest](manifest.md#orders)): the instrument `classes`, the order `kinds`, whether its strategies may `reprice`, and which `runs` it offers, `child` or `process`. Installing it shows the consent line `Proposes strategies that place <classes> orders (<kinds>) on an account you choose; none trades until you arm it in Taji's window.` A plugin your agent writes may not declare it, and a compiled-in one has no lane to trade on.

Its process then asks on its own `taji-plugin/1` lane:

- **`check`** with a proposal answers `{refusals}`: each reason an arm would be refused now, `account`, `live_closed`, `runner`, `orders`, `reads` or `bounds`, empty when it is armable. It makes nothing and names an account's existence and side, never a balance, position or order.
- **`propose`** with the same body copies its program and parameters into the kernel's own directory, `<state dir>/strategies/<desk>/<id>/<name>/proposal/`, measures the arm form from that copy, and answers `{key, state: "proposed", digest}`. With any refusal but `live_closed` it is `409 proposal`, naming them, and copies nothing. A new proposal under the same name replaces one not yet armed; an armed row keeps trading its own bytes until you arm the new one.

A proposal names its `desk` and `name` (the key `seat:<desk>/<id>/<name>`, built by the kernel from the plugin's id, so no plugin proposes under another's), the `account` handle, the `runner`, a `child` row's `program` (`code/<path>` in its package or `data/<path>` in its data), its `params` (64 KiB of JSON at most), its `caps` (`notional_cap`, `max_contracts`, `max_future_contracts`, `max_intents_per_minute`, `max_ref_price_age_ms` and `position_limits` by underlying, which is what it may trade), `hours`, `expires`, `capital_usd`, its `reads`, its `orders` (a subset of `[orders]`) and `says` (4 KiB at most), its own words for you. A name off `^[a-z][a-z0-9_]{0,31}$` is `400 bad_ask` before anything is read; a desk Taji does not hold is `404 desk`. In Rust, `Cx::check` and `Cx::propose` send them; in Python `p.check_proposal` and `p.propose`, in TypeScript `p.checkProposal` and `p.propose`.

Only an installed plugin proposes: a plugin shipped with Taji, one in `TAJI_PLUGINS` or one your agent wrote has no installed record for the form to name, so its `propose` is `403 orders`.

## What does the arm form say?

`GET /read/strategies/<desk>/<id>/<name>/arm` reads the form the kernel measured from its copy, the plugin as it runs now and the account's row. Its `lines` are the kernel's words alone, numbered:

1. The account, its side and whether its approvals are on; the desk.
2. `Runs <program sha256> in the sandbox, started by Taji` or `Runs in <plugin>'s own process`; the plugin's version and digest.
3. Its caps, and one line per underlying it may hold.
4. Its hours and expiry, and, for a kind that rests at the venue, that an entry resting there can fill while Taji is not running.
5. What it places, and whether it reprices.
6. What it reads, and the capital it sets aside.
7. What it sees of the account; for a `process` row, the hosts its plugin can send that to.
8. Every parameter, in full.
9. Where its program came from: `Shipped in <plugin>'s package` for a `code/` program, `Built by <plugin>; Taji cannot vouch for how` for a `data/` one.
10. Where the account's journal holds positions, working orders or held exits under the key and no row does, what arming takes over.

Then `says`, the plugin's words, and `digest`, the sha256 over both. `POST /verb/strategies/<desk>/<id>/<name>/arm` with `{digest}` arms it: the kernel measures the form again, refuses any other digest `409 consent` with the form as it stands, moves the copy to the row's `snapshot/`, and signs the row under the vault's key, naming it in the vault's index. Arming needs a sealed, open vault (`409 unsealed`, `409 locked`) and takes the `local`, `sheet` or `agent` token, or your phone's inside its by-hand window. A by-hand row (a live account, or approvals on) is armed by hand alone: your agent's arm of one, or of a row it disarmed while you held it, waits for your approval, which measures it all again. A row whose program or parameters changed, or whose plugin was updated, trades nothing until you arm it again; putting back Taji's files outside the vault arms nothing.

A row whose account is live, or has approvals on, is armed by hand, and that is closed today: its arm answers `409 live_closed` (or `403 hand` without the by-hand sheet token), whatever the form says, until its lane cannot be opened by another program on your machine. A sim or paper account with approvals off arms from `local` or the sheet. Turning approvals on holds every row of that account `approvals_on` until it is armed again by hand.

## Which lane trades it?

- **A `child` row** is traded by its program, which the kernel starts itself once a trading root is seated: in the sandbox, with no network, reading the snapshot it hashes again at every start and writing only the row's state directory, `<state dir>/strategies/<desk>/<id>/<name>/state/`, which is its `HOME`. It says `{"hello": "taji-automation/1"}` on its standard output and is answered with its parameters as armed and its row as seated. An exit starts it again after 1, 2, 4, then 8 s; the fifth in ten minutes holds the row `crashed` until you resume it. Its log is the `strategy:<desk>/<name>` row of `GET /read/plugins/<id>/health`. In Rust, `taji_sdk::automation::Program` runs it.
- **A `process` row** is traded by the plugin's own process, each ask naming `automation: "<desk>/<name>"`; it trades only a sim or paper account whose approvals are off. In Rust, `Cx::automation` gives its lane, and `Plugin::on_park` and `Plugin::on_seated` hear its calls; in Python `p.automation`, `@p.on_park` and `@p.on_seated`, in TypeScript `p.automation`, `p.onPark` and `p.onSeated`.

The row is always the lane's: an armed child acts as its own row, and a plugin lane only as one of its own `process` rows (`403 lane` otherwise).

## What can a lane ask?

Each ask is a line `{ask: n, <kind>: body}`, answered `{ask: n, ok}` or a refusal. `schema/taji.json` types them: what a lane sends is `StrategyMessage`, what the kernel sends it `StrategyKernelMessage`, and an armed child's first line and its answer `StrategyHello` and `StrategyHelloAnswer`.

| Ask | Body | Answer |
|---|---|---|
| `decide` | `{id, intents, decision, detail}` | `{at}`, the kernel's stamp. It journals the decision and the intent ids it names before any is placed; the same id again answers the first stamp; the same id with other intents is `409 decision` |
| `place` | `{decision, intent, order}`, the order as the kernel's `OrderKind` | the actor's answer. `409 undecided` for an intent no decision of the row names, `409 undeclared` for a class or kind outside the row's orders, `409 side`, then the gate's own refusals; a re-sent intent places nothing twice |
| `cancel` | `{intent}` | the cancel's outcome; `409 protective` for a protected entry whose entry filled: it closes by placing a close |
| `reprice` | `{intent, at?, price}` | the replace's outcome; `409 undeclared` for a row that never reprices |
| `policy` | `{policy}`, a discrepancy table | `null`: the row's policy is journaled |
| `facts` | `{}` | the row's positions, working orders, other owners' claims and unowned positions on its underlyings, and the mark after them |
| `feed` | `{after}`, a mark or `null` | lines of the row's own facts after it: fills, orders' ends, adjusted positions and its halt state; `409 cursor` ends it where the journal no longer holds that mark |
| `sight` | `{}` | the venue's positions on the row's underlyings, from a listing begun within the last 10 s, so a loop of asks costs the venue one listing each 10 s |
| `bars` | `{symbol, timeframe, from?}` | lines of the store's bars from `from`, then the live stream's, each with `forming` and `lag_ms`; `refused` or `lapsed` lines where a part is missing or the stream stops; where the store stops short of now, its bars, then one `refused` line whose `why` is `missing`, then the stream's: a bar that closed between is in neither; `403 not_granted` for a row that does not read bars. It never buys, and never reads a process plugin's source: its live bars come from a linked provider alone |

A row holds one `feed` and one `bars` at a time: a second ends the first. A held row may read; its `place`, `cancel` and `reprice` are `409 held`, naming each holder. Only a plugin lane asks `propose`, `check`, and `hold` and `release` of one of its own rows in force, which hold it as its source and lift only its own hold. The kernel calls each lane:

- **`park`** `{deadline_ms: 30000}` before a trading root drops, at a credential change, an unlock or a quit: every ask is then `409 parked` until `seated`. The SDK answers it once the turn in progress ends. A lane that has not answered in 30 s is closed and its program keeps running.
- **`seated`**, the row as the new root holds it, after each seat: its account and side, what it may place and read, its caps, and `open`, each decision journaled and not all placed, to finish under its id or decide anew.

## How do you stop one?

- **`POST …/halt`** `{reason?}` holds the row as you (or as your agent, on its token): its new orders are refused, its unfilled entries are cancelled, and the exits Taji holds over its filled ones still fire. It answers what it cancelled and what it left. Anyone may halt.
- **`POST …/resume`** lifts your and your agent's holds and the conditions a resume may lift (`crashed`, `plugin_off` once the plugin runs again). It is yours alone: `local` or the sheet. It never lifts the plugin's own hold.
- **`POST …/disarm`** holds the row, takes it out of the vault's index, removes its form and snapshot, and ends its program. Its positions and the exits over them stay.

The kernel holds a row too: when its plugin is disabled (`plugin_off`), when its account's approvals turn on, past its `expires`, and when it cannot verify the row against the vault. Uninstalling the plugin or deleting the desk disarms its rows. Each hold appears once in `GET /read/events` as `strategy_held`. `link.accounts[]` lists each account's strategies, and its `allocated_usd` sums the capital of those armed.

## What is closed or not bound today?

- **Live and approvals-on accounts.** No such row arms: `409 live_closed`. A `place` on a row whose account is now live is `409 side`.
- **Only installed plugins propose.** A shipped, `TAJI_PLUGINS` or written plugin's `propose` is `403 orders`.
- **The lane is a pipe.** Another program running as you can write into an armed child's or a plugin's lane and trade as the strategy inside its caps, which on a sim or paper account with approvals off is no more than `wire-token` already allows. This is why a by-hand row stays closed.
- **Prices from a plugin.** A row acts only on a linked provider's prices: its `bars` reads no process plugin's source, live or stored, so on a keyless Taji it is refused and the row places nothing. The example's program opens its bars again after each refusal, waiting 1 s, then twice as long each time to 30 s, from the bar after the newest it stepped.
- **A program the plugin built.** Taji records no build of a `data/` program: line 9 says it cannot vouch for it.
- **Its state directory** is not part of what you armed: the program may keep anything there.
- **While Taji is not running**, an entry resting at the venue can fill, and only exits the venue holds protect it; an expiry that passes meanwhile cancels nothing until Taji starts.
- **An earlier copy of the vault** put back brings back that copy's rows and holds.

## See also

- [The manifest](manifest.md#orders): `[orders]`, key by key.
- [Publish a plugin](publish.md): pack a plugin into a registry you sign and install it, which a strategy's plugin needs.
- [Sidecars and children](sidecars.md): `start = "boot"`, and the health rows an armed child adds.
- [Trading](../guide/trading.md): approvals, and the order path every strategy's send takes.
