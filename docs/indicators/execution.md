# How an indicator executes

This page explains how the kernel runs an indicator, why a tick never changes a closed bar, and what a fault does. The kernel runs every indicator, built-in or custom, and serves the same rows to every client: the window draws them, your agent reads them, an alert fires on them. No client runs a script ([0001](../decisions/0001-kernel-computes.md)). A closed bar's value is computed from the state committed by the bar before it, so a replay of the same bars ends where live ended. A script that throws, runs long or grows past its memory faults alone, and the kernel goes on. This page explains how, and what that asks of the code your agent writes. The budgets, fault fields and write report are listed in [the reference](../../agent/skills/taji/references/indicators.md#faults-and-budgets).

## Where does your script run?

A script compiles to WebAssembly and runs in the kernel under wasmtime (`engine/crates/taji-script/src/wasm.rs`). At write, the kernel compiles the Rust source with the `rustc` Taji ships, `taji-rustc/` beside the kernel, against the SDK's prebuilt wasm32 libraries (`engine/crates/taji-script/src/rustc.rs`); no cargo, C toolchain or network takes part. A compiled module is kept in `<state dir>/indicators/cache/`, so a restart runs rustc only for a source it has not seen, and, while your vault is open, skips wasmtime's compile too.

One module serves every use of a definition, and each symbol it computes on gets its own instance: its own wasmtime store, its own linear memory, and its own copy of your struct and of the `ta` primitives compiled into it. Two instances never share state or memory, so a fault in one symbol's instance leaves every other symbol running. No clock, random or I/O exists inside: the module imports nothing, and the compiler's library holds no `std` to call. A history runs inside the module in chunks of 256 bars, one call per chunk; a live event is one call per symbol. A 20,480-bar history runs in under 8 ms and a 50-symbol event in under 0.4 ms at p99, fuel on.

## Who shares a computation?

A binding, the indicator as you added it to a chart, does not own its computation. The kernel runs an instance, keyed by everything that decides its values:

| Part of the key | Example |
|---|---|
| The definition at its version, and its params | `pulse@2` with `length: 9` |
| The series it computes on | symbol, interval, price basis, sessions, provider |
| `origin`, when set | the bar it starts from |
| The instances it reads | another indicator's plot as its `source` |
| The Desk, for a custom | a Desk's `pulse` is not another Desk's |

Every binding, read and alert operand with the same key shares one instance, so a chart and an alert on the same indicator read the same numbers. A binding's `style` and `offset` are not part of the key: a style edit resends the look and recomputes nothing ([Outputs](outputs.md)). An instance nothing reads for 60 seconds is dropped.

Each bar event on a series feeds every live instance on it once, upstreams first, so an indicator reading another's plot reads a row that already exists ([Inputs](inputs.md)).

## What runs when an instance starts?

A new instance runs `new` and then `next` over every held bar, oldest first, in one job: the history run. `ctx.live` is false throughout, and `ctx.last` is true on the last bar. Then the instance waits for events.

An instance computes from its first bar: the first held bar at or after its `origin` when the binding sets one, else the first bar the series holds. A bar before `origin` adds no row.

## What happens on a tick, and on a close?

A tick is an update to the forming bar. A close is the bar's final value.

```mermaid
sequenceDiagram
  participant K as Kernel
  participant I as Instance
  Note over I: committed: state after bar n−1
  K->>I: tick 1 of bar n
  I-->>K: row n from committed state
  K->>I: tick 2 of bar n
  Note over I: restore committed, then next
  I-->>K: row n replaced
  K->>I: close of bar n
  Note over I: restore committed, then next
  I->>I: commit: state after bar n
  I-->>K: row n final
```

Read it from the top. Each tick runs `next` from the state committed by bar n−1, never from the previous tick's result, and replaces row n. The close runs `next` from that same committed state once more, then commits: only a close commits.

So a tick never leaves a trace. Inside the module, a close copies your struct and the SDK's own state, its drawings, tables and logs, into a committed copy, and the next tick restores from it with `clone_from`: drawing changes roll back, and `log` keeps no line from a tick. The forming bar can run many times and each run starts clean, so a closed bar's value is the same whether the bar arrived as one close or as a hundred ticks before it.

## Why must state live in your struct?

`new` declares the inputs, plots, fills and data and returns the struct, and everything that carries from bar to bar lives in its fields, which a tick rolls back. Even then, a script that branches on `ctx.live` to change its computed value breaks replay: history runs with `ctx.live` false, while live closes run with `ctx.live` true. Here is Pulse's percent change from [your first indicator](first-indicator.md), returning `0` when `ctx.live` is true:

```rust file="examples/execution/leaky_change.rs" title="leaky_change.rs"
use taji::*;

#[derive(Clone)]
pub struct LeakyChange {
    prev: f64,
    change: Plot,
}

impl Indicator for LeakyChange {
    const NAME: &'static str = "Leaky change";
    const PANE: Pane = Pane::Own;

    fn new(d: &mut Declare) -> Self {
        let change = d.plot("change", Kind::Line);
        d.title(change, "Change %");
        LeakyChange { prev: NA, change }
    }

    fn next(&mut self, bar: &Bar, ctx: &Ctx, out: &mut Out) {
        let v = if ctx.live { 0.0 } else { (bar.close / self.prev - 1.0) * 100.0 };
        self.prev = bar.close;
        out.set(self.change, v);
    }
}

taji::export!(LeakyChange);
```

1. **`NAME`, `PANE` and `d.plot`** declare the indicator and its plot in `new`.
2. **`prev: NA`** is a field of the struct `new` returns, so each instance starts clean.
3. **`next`** writes `0` when `ctx.live` is true and the percent change when it is false. On history, which runs with `ctx.live` false, this script draws the right line. On a live close, `ctx.live` is true and the bar reads `0`. The write check finds it before any chart draws it. `indicators/check` runs the same checks as a write and stores nothing:

```json file="examples/execution/leaky.json"
{
  "errors": [],
  "report": {
    "bars": 1024,
    "ms": 0.0,
    "plots": [
      {
        "name": "change",
        "na": 1,
        "first": 1705655700,
        "min": -0.4309880400818922,
        "max": 0.4196255648805769,
        "last": -0.2274607113316729
      }
    ],
    "logs": [],
    "invariants": [
      {
        "name": "determinism",
        "ok": true,
        "detail": null,
        "fix": "compute from the bar, its inputs and data alone"
      },
      {
        "name": "prefix",
        "ok": true,
        "detail": null,
        "fix": "a bar's value may depend only on the bars up to it"
      },
      {
        "name": "ticks_then_close",
        "ok": false,
        "detail": "row 2024-02-09T20:00:00Z: change 0 vs 0.1676270298585525",
        "fix": "keep what carries from bar to bar in your struct's fields, which a tick rolls back"
      },
      {
        "name": "declared",
        "ok": true,
        "detail": null,
        "fix": "read every input and write every plot you declare, or drop them"
      }
    ],
    "fault": null,
    "drawings": {
      "lines": 0,
      "labels": 0,
      "boxes": 0,
      "polylines": 0,
      "tables": 0,
      "cards": 0,
      "bar_categories": 0
    }
  }
}
```

- `determinism` and `prefix` hold: both run over history where `ctx.live` is false.
- `ticks_then_close` fails. Its `detail` names the first row that differs: its time, the plot, then the value the ticked run gave against the value closes alone gave. The check runs the last 20 bars as live ticks and closes, so the ticked run reads `change 0` where history read `0.1676270298585525`.

Pulse computes from bars alone and passes the same check:

```json file="examples/execution/pulse.json"
{
  "errors": [],
  "report": {
    "bars": 1024,
    "ms": 0.0,
    "plots": [
      {
        "name": "change",
        "na": 1,
        "first": 1705655700,
        "min": -0.4309880400818922,
        "max": 0.4196255648805769,
        "last": -0.2274607113316729
      },
      {
        "name": "avg",
        "na": 9,
        "first": 1705662900,
        "min": -0.24276065717267192,
        "max": 0.21412616231653991,
        "last": -0.03842140794957199
      }
    ],
    "logs": [],
    "invariants": [
      {
        "name": "determinism",
        "ok": true,
        "detail": null,
        "fix": "compute from the bar, its inputs and data alone"
      },
      {
        "name": "prefix",
        "ok": true,
        "detail": null,
        "fix": "a bar's value may depend only on the bars up to it"
      },
      {
        "name": "ticks_then_close",
        "ok": true,
        "detail": null,
        "fix": "keep what carries from bar to bar in your struct's fields, which a tick rolls back"
      },
      {
        "name": "declared",
        "ok": true,
        "detail": null,
        "fix": "read every input and write every plot you declare, or drop them"
      }
    ],
    "fault": null,
    "drawings": {
      "lines": 0,
      "labels": 0,
      "boxes": 0,
      "polylines": 0,
      "tables": 0,
      "cards": 0,
      "bar_categories": 0
    }
  }
}
```

*Captured 2026-12-04 on a keyless headless kernel. A check runs on the kernel's own fixture bars, so your report matches but for `ms`.*

A write refuses the leaky script with 422 `check` and stores nothing.

## When does a closed bar's value change?

Only when its instance recomputes. A close that repeats the last with equal values changes nothing. Any other event, such as a bar out of order, a backfill or a restated bar, recomputes the instance from its first bar. The recompute starts empty, drawings included, and rebuilds.

Recompute is the one repair, never a patch at the changed bar. A value can depend on any earlier bar: Pivot Points for a year read the year before, so a backfill changes the first full year inside the old range.

`origin` decides whether scrolling back moves its values. With `origin` set, scrolling back loads earlier bars and the recompute that follows skips them, so values from `origin` on never depend on what the screen shows. Without one, the earlier bars become the new first bar and the recompute starts there, so a value that warms up from its first bar, such as an exponential average, can shift.

Instance rows live in memory only. A restart recomputes them from the held bars.

## What does `calc` change?

Any indicator takes `calc`, an interval at or above the chart's. The instance computes on that series, and its rows are copied onto the chart's bars by the instrument's calendar:

| `calc_closes` | A chart bar shows |
|---|---|
| `true`, the default | a calc bar's value only on the chart bar whose close closes it, and on the first chart bar |
| `false` | the newest calc bar its close has closed; the live bar, the forming calc row |

## Which indicators repaint?

A binding repaints when what its live bar showed can differ from what its history shows. Two things mark a binding `repaints` in its served metadata:

- reading `ctx.forming(s)`, a higher bar still in progress ([Inputs](inputs.md));
- `calc` with `calc_closes` false, whose live bar follows the forming calc row while its history holds closed calc bars only.

## What does a write check?

Every write runs three gates before storing a version:

1. **The floor.** Before rustc runs, the kernel refuses the names that read a file or a variable at compile time, `include_str`, `include_bytes`, `include`, `env`, `option_env`, `path` and `debugger_visualizer`, wherever they stand, each at its line and column (`engine/crates/taji-script/src/floor.rs`).
2. **Compile.** rustc compiles the source against `core`, `alloc` and the SDK, with `unsafe` forbidden and overflow checks on. A compile error returns 422 `compile` with rustc's first 20 errors, each at its line and column in `indicator.rs`, and stores nothing. The module it builds imports nothing; one that imports a function is refused naming it.
3. **A run over history.** The module runs over a fixed fixture of 15-minute bars at the definition's default inputs, and four invariants must hold (`engine/crates/taji-script/src/check.rs`):

| Invariant | It compares | It catches |
|---|---|---|
| `determinism` | a second fresh instance's rows with the first's, bitwise | non-deterministic output |
| `prefix` | a history over the first half with the first half of the full run | a value that depends on future bars or `ctx.last` |
| `ticks_then_close` | the last 20 bars arriving as three ticks each and then their close, with closes alone | a value that depends on ticks or `ctx.live` |
| `declared` | every declared plot against what the run wrote | a plot never written |

Each compares the final drawings too, and a failure names the first differing row. A refused name, a compile error, a fault or a failed invariant stores nothing. Other inputs and other bars are checked before they are bound only where an expected answer names them.

Those checks say a script is well behaved, not that it computes what you meant. An expected answer says that: a write's `expected` lists cases, each a few bars, the inputs, and the values a plot must have at them, each as text (`"1.50"`), so its last digit is kept, or a whole number, with who gave them (`by`) and what was said ([the form](../../agent/skills/taji/references/indicators.md#what-a-write-checks)). Each is one more invariant, `expected`, run as a chart runs the script. A case covers its own bars, so an indicator that reads another plot or a data product takes none.

A write that names no `expected` keeps the newest version's cases, so an indicator that answered right goes on answering right: a version that does not is 422 `check`, naming the bar and both figures. A list replaces the cases and `[]` drops them. A version that changed or dropped one is stored, and Taji tells you: a notice that stays until you close it, and a line under that version's note in the version menu. It tells you the same where your agent seats an older version whose cases differ from the newest's. Where the newest version's cases do not load, as when a later Taji wrote them, a write is 500 `io` naming their file and stores nothing, so none is lost unsaid.

`indicators/check` runs the same checks and stores nothing; its `name` holds the source to that indicator's cases.

`POST /verb/desk/<id>/indicators/compare` lists the bars on which two sets of values differ: two indicators, two versions of one (`pulse@1` and `pulse@2`), or an indicator and values you give from elsewhere. It reads one symbol's closed bars, counts every bar that differs, lists the newest 50 and stores nothing. An indicator that reads more than its own bars (another plot, a data product, daily bars) is refused `not_comparable`.

A write compiles and checks off the kernel's turn, so the kernel answers everything else meanwhile; one rustc runs at a time, so two writes compile one after the other. rustc is killed past 60 seconds or 1 GiB resident, and every run in the check has its fuel budget, so the wait is bounded. The indicator pass then runs before the answer, so the next `GET /get/indicators` reads the new version.

## How long may a script run?

Wasmtime meters each call in fuel and caps each instance's linear memory:

| Resource | Limit |
|---|---|
| One live step, or `new` | `134,000,000` fuel |
| A history run | `134,000,000` fuel plus `25,000` fuel per history bar (`25,000` per bar in a fixture check) |
| Linear memory | `4 MiB` per symbol's instance |

A runaway loop burns through its fuel and traps with a `budget` fault; the message names the fuel it ran out of (`ran past its budget (134,000,000 fuel on one bar)` for a step or `new`, or `ran past its budget (25,000 fuel a bar over <N> bars). Heavier per-bar work is a Python plugin with a layer` for history). Fuel counts instructions, not time, so the fault comes at the same instruction on every machine and under any load. Set `origin` or a coarser `calc` to compute over fewer bars.

A runaway allocation crosses the `4 MiB` cap and traps with a `memory` fault (`memory past 4 MiB`); a forming bar's allocations count on top of what the last close holds. Static data past the cap fails at the compile, with one error.

## What happens when a script faults?

| Kind | Cause |
|---|---|
| `threw` | the script panicked (an index out of bounds, `unwrap` on `None`, an integer divided by zero or overflowing) or trapped in wasm |
| `budget` | a step or history ran out of fuel |
| `memory` | linear memory reached `4 MiB`, or more instances run than the kernel allows (`too many indicator instances (<N>)`) |
| `compile` | a stored version the kernel cannot compile for an instance; a version stored in AssemblyScript before Taji's indicators were Rust is held and answers `<name>@<N> is AssemblyScript, which Taji no longer runs: rewrite it in Rust (docs/indicators/sdk.md)` |

A fault carries the bar it hit, where there is one, and for a panic the line and column in your file. On a write, the fault is the report and nothing is stored. On a bound instance, a fault stops that indicator alone: its rows clear, the legend shows a red `!` with the message, and `GET /get/indicators` carries it as `meta.fault`, while sibling indicators keep their rows. A faulted instance stays inert until its key changes or a recompute runs; the next history starts fresh from `new`, for that symbol alone.

## What happens to an older version?

Every distinct write is the next immutable version (`name@1`, `name@2`), stored under `indicators/<name>/` in the Desk's directory with an optional one-line note (`<N>.note`) and its expected answers (`<N>.expected.json`), and never rewritten. A write identical to the newest, answers included, stores nothing and seats the newest.

A binding on the bare `name`—including one picked from the catalog, whose `id` is the bare `name`—follows the seated version (the newest unless a seat moved it back) and recomputes on the next pass when the seated version changes or a new write lands. A binding on `name@N` and any alert already set stay pinned to their version. An `@N` that no version has, or that is not written as the number is (`@01`), is refused with the versions there are.

On its Desk, the name is your custom's. A built-in or an installed plugin's script that comes to have the same name does not replace it there, and a plugin's script is still read at its plugin's version (`name@2.0.0`).

- **List versions:** `GET /read/desk/<id>/indicators/<name>/versions` returns `head`, `seated`, and each version with its `note` and `at_utc`.
- **Read one version:** `GET /read/desk/<id>/catalog/indicator/<name>@<N>` returns that version's row and `source`.
- **Revert (seat):** `POST /verb/desk/<id>/indicators/<name>/seat` with `{"version": N}` moves the `seated` pointer without touching any version file; the next `indicators/write` seats the newest version again. In the window, a custom's catalog row and its legend chevron open the same version list, a version that did not compile dimmed; a faulted custom's legend card offers Revert to the newest version below the seated one that compiled.

## See also

- [The indicator SDK](sdk.md): what a script can say, state and missing values.
- [Inputs](inputs.md): inputs, anchors and reading other series.
- [Outputs](outputs.md): plots, colours, fills and drawings.
- [Indicator reference](../../agent/skills/taji/references/indicators.md): the report, budgets, limits and tests in full.
- [0001: The kernel computes](../decisions/0001-kernel-computes.md): why no client runs a script.
