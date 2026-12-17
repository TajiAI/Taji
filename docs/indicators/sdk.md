# The indicator SDK

An indicator is one Rust file that starts `use taji::*;`. What Taji adds is one crate, `taji`, the SDK every indicator uses (`substrate/taji-sdk/src/lib.rs`):

| Item | What it gives an indicator |
|---|---|
| `Indicator`, `Declare`, `Bar`, `Ctx`, `Out` | The trait your struct implements, the declarations `new` makes, and the bar, context and outputs `next` reads and writes |
| `d.int`, `d.length`, `d.float`, `d.source`, `d.anchor` and the other inputs; `d.bars`, `d.events`, `d.product` | Settings a person or agent tunes, and other series or products it reads ([Inputs](inputs.md)) |
| `d.plot`, `d.ohlc`, `d.levels`, `d.fill`, `Kind`, `Color` | What it serves per bar, and its look ([Outputs](outputs.md)) |
| `ta` | Every streaming primitive of `taji-ta`, the built-ins' own Rust, compiled into your module |
| `NA`, `na`, `nz`, `fixnan`, `near`, `math`, `Float`, `text` | Missing values, comparisons within 1e-10, maths from a pinned `libm`, and numbers as text |
| `out.line`, `out.label`, `out.boxed`, `out.polyline`, `out.table`, `out.card`, `out.bars_panel`, `out.log` | Drawings, tables and panels the instance holds now, and close-only logging; the first four need `d.drawings()` in `new` |
| `taji::export!` | Names the type the kernel runs |

The kernel holds an indicator to three rules: a plot value is an IEEE 754 `f64` where `NaN` is missing, state lives in the struct `new` returns, and every value comes from the bars. This page explains the SDK and those rules, for when your agent has written [your first indicator](first-indicator.md) and you want to know what it can write next. Every field, kind and default is in [the indicator reference](../../agent/skills/taji/references/indicators.md).

## How does Taji compile and run your file?

```mermaid
flowchart LR
  src["Your indicator.rs"] -->|"rustc on your machine"| wasm["WebAssembly in wasmtime"]
  wasm -->|"once per instance"| new["new(d)"]
  new --> state["your struct"]
  bar["Each bar and tick"] --> next["next(bar, ctx, out)"]
  state <--> next
  next -->|"out.set(...)"| row["Row on the chart"]
```

Read it from the left. Your agent writes one Rust file whose struct holds the indicator's state and implements `Indicator`. The kernel saves it as `indicator.rs` in a scratch directory beside a crate root of its own, `no_std` with `unsafe_code` forbidden, and compiles it with the `rustc` Taji ships, `taji-rustc/` beside the kernel: once against the SDK's prebuilt wasm32 libraries, then linked with the kernel's shim into one WebAssembly module (`engine/crates/taji-script/src/rustc.rs`). No cargo, no C toolchain and no network take part, and no compiler you installed is read. A compile error answers 422 `compile` with rustc's own messages, the first 20, each at its line and column in `indicator.rs`, your file as written, and stores nothing. The module runs under wasmtime inside the kernel itself, so the figures it draws are the kernel's ([0001](../decisions/0001-kernel-computes.md)). `new` runs once per instance and returns the starting state; `next` runs once per bar, oldest first, and again on every tick of the forming bar, updating the struct's fields and writing each plot with `out.set`. A compiled module is kept in `<state dir>/indicators/cache/`, so a restart runs rustc only for a source it has not seen, and, while your vault is open, skips wasmtime's compile too.

## Why Rust?

Taji indicators are written for coding agents first. Rust compiled to WebAssembly gives them what a script language or a proprietary one does not:

- **The same value everywhere.** The maths comes from `libm` pinned to one version, never the operating system's, so the kernel on macOS, Linux and Windows, and a native build of the same source, give the same value for every output, na where na. Code that reads a NaN's sign or payload (`copysign`, `is_sign_negative`, `is_sign_positive`, `signum`, `to_bits`, `total_cmp` on a NaN), depends on the target (`cfg!(target_arch)`, `usize::BITS`, `core::arch`) or reads a pointer's address is outside that promise.
- **The compiler is the check.** The SDK is typed: a wrong kind, a missing field or a misspelt option is rustc's error at its line and column, the agent's next edit. In a trial before it shipped, ten agents each wrote one of ten indicators against its prototype: all ten were accepted, eight on the first write.
- **Rollback the compiler completes.** State is your struct with `#[derive(Clone)]`, so a forming bar rolls back by `clone_from`, with nothing hand-written to forget.
- **Built-ins and scripts share their code.** `ta`'s primitives are the built-in indicators' own Rust, compiled into your module with no call out of it.
- **Bounded.** wasmtime meters every call with fuel and caps each instance's memory, so a runaway or a leak faults that indicator alone.
- **Fast enough.** A 20,480-bar history runs in under 8 ms and a 50-symbol live event in under 0.4 ms at p99, against budgets of 40 ms and 1 ms, fuel on (`engine/crates/taji-script/src/perf.rs`).
- **Nothing to install.** The compiler ships with Taji; you need no Command Line Tools, MSVC or C toolchain.

Computation past an indicator's budget, or that needs a crate, a file or the network, goes in a [feature plugin](../plugins/feature.md), which serves a product your indicator reads with `d.product(...)` and draws: [dealer gamma](../cookbook/gex-profile.md) and the [order-flow heatmap](../cookbook/orderflow-heatmap.md) are built that way.

To keep indicators deterministic and isolated, the compiler and runtime enforce strict limits:

- **`core`, `alloc` and `taji` alone.** The compiler's library holds no `std`, so a script has no clock, random, file or network, and `extern crate std;` is E0463. No other crate is reachable: use the `Float` methods or `math::` for maths.
- **No `unsafe`.** It is a compile error at its line.
- **A panic is a fault.** An index out of bounds, `unwrap` on `None`, and an integer divided by zero or overflowing (overflow checks are on) fault the indicator at your line and column.
- **Budgets and caps:** wasmtime bounds every call with fuel (134,000,000 for one live step or `new`, 25,000 a bar for a history) and each instance's memory at 4 MiB. A runaway loop is a `budget` fault and a runaway allocation a `memory` fault, for that indicator alone; sibling indicators keep their rows.

## What does a file hold?

The struct is the state, and the trait says how to build and step it:

| Part | What it is |
|---|---|
| `use taji::*;` | The SDK's prelude: the trait, the declarations, the handles, `ta`, `NA` and `Vec`, `String`, `format!` |
| `#[derive(Clone)] struct ...` | The indicator's whole state: previous values, counters, `ta` primitives, plot and drawing handles. Every field is `Clone` |
| `const NAME`, `const PANE`, `const CAPS` | The legend title, 1 to 64 characters; the placement, `Pane::Own`, a pane of its own, or `Pane::Price`, over the bars; how many drawings of each kind it keeps (`Caps::DEFAULT` when left out) |
| `fn new(d: &mut Declare) -> Self` | Declares inputs, data, plots and fills ([Inputs](inputs.md), [Outputs](outputs.md)), each input returning the value the binding set; builds the primitives and returns the starting state |
| `fn next(&mut self, bar: &Bar, ctx: &Ctx, out: &mut Out)` | Runs once per bar; writes each plot with `out.set` |
| `taji::export!(YourType);` | Names the type the kernel runs, once, after the `impl` |

An option is a struct literal that takes the rest from its default (`Line { x1, y1, x2, y2, ..Line::default() }`); an input's setters act on the input declared last and chain (`d.min(2).input_title("Length")`).

## How does an indicator remember the last bar?

An `f64` is not a series. There is no series type and no `x[1]` history operator: history is a field of your struct. This indicator keeps the last few closes in a queue and plots the percent change over `length` bars:

```rust file="examples/language/lookback.rs" title="lookback.rs"
use alloc::collections::VecDeque;
use taji::*;

#[derive(Clone)]
pub struct Lookback {
    closes: VecDeque<f64>,
    n: usize,
    change: Plot,
}

impl Indicator for Lookback {
    const NAME: &'static str = "Lookback";
    const PANE: Pane = Pane::Own;

    fn new(d: &mut Declare) -> Self {
        let n = d.length("length", 5);
        let change = d.plot("change", Kind::Line);
        d.title(change, "Change %");
        Lookback {
            closes: VecDeque::new(),
            n,
            change,
        }
    }

    fn next(&mut self, bar: &Bar, _ctx: &Ctx, out: &mut Out) {
        self.closes.push_back(bar.close);
        if self.closes.len() > self.n + 1 {
            self.closes.pop_front();
        }
        let then = if self.closes.len() > self.n { self.closes[0] } else { NA };
        out.set(self.change, (bar.close / then - 1.0) * 100.0);
    }
}

taji::export!(Lookback);
```

![Lookback in its own pane under a daily SPY chart: the percent change over five bars, swinging around zero](examples/language/shot.png)

1. **`use alloc::collections::VecDeque;`** imports a queue. `alloc` holds the collections; the prelude brings `Vec` and `String` alone.
2. **`closes`** and **`n`** are the state `new` returns: `d.length` gives the bound length, 5 by default. Each chart instance gets its own.
3. **`push_back`** and **`pop_front`** keep the newest `n + 1` closes in place.
4. **`let then = ... else { NA }`** is the close `n` bars back, or `NA` while the queue is too short. That is the warm-up, and it is your code's: a value you compute is ready when your code says so.
5. **`out.set(self.change, (bar.close / then - 1.0) * 100.0)`** needs no check for the warm-up. Arithmetic on `NaN` gives `NaN`, and a plot that gets `NaN` draws nothing on that bar.

The first seven rows of the history show it. With `length` 5, the first five bars, 18 to 22 September 2017, have no close five bars back, so their `change` is missing, `null` in this JSON. The sixth bar, 25 September, is the first with a value:

```json file="examples/language/lookback.json"
[
  {
    "start_dt": "2017-09-18T00:00:00+00:00",
    "change": null
  },
  {
    "start_dt": "2017-09-19T00:00:00+00:00",
    "change": null
  },
  {
    "start_dt": "2017-09-20T00:00:00+00:00",
    "change": null
  },
  {
    "start_dt": "2017-09-21T00:00:00+00:00",
    "change": null
  },
  {
    "start_dt": "2017-09-22T00:00:00+00:00",
    "change": null
  },
  {
    "start_dt": "2017-09-25T00:00:00+00:00",
    "change": -2.00391569733962
  },
  {
    "start_dt": "2017-09-26T00:00:00+00:00",
    "change": -3.251287922152246
  }
]
```

*Captured 2026-12-04 on a headless kernel reading a made-up daily series for SPY.*

A tick runs `next` on the forming bar, so it pushes a close too. That push does not pile up: on a close the kernel keeps a committed copy of the struct, and before every tick it restores the struct from that copy with `clone_from` ([Execution](execution.md)).

## What is a missing value?

Every value a plot serves is an IEEE 754 `f64` double. The missing value is `NaN`, `NA` in the SDK. A plot not set on a bar is `NaN` there, so it draws nothing on a bar where `next` writes `NA` or skips `out.set`.

A `ta` primitive answers `NA` until it has enough bars, so its warm-up needs no code of yours. `bar.time` is the UTC seconds of the bar's open, an `i64`; the prices, volume and `bar.date` are `f64`.

The SDK carries the helpers a missing value needs:

| Helper | What it does |
|---|---|
| `na(x)` | Whether `x` is missing |
| `nz(x, y)` | `x`, or `y` when `x` is missing |
| `fixnan(x, prev)` | `x`, or `prev` when `x` is missing; keep `prev` in a field |
| `near::eq`, `ne`, `gt`, `ge`, `lt`, `le` | Compare two numbers, a difference within 1e-10 counting as equal |

Every comparison with `NaN` is false except `ne`, so `x == NA` is always false: test `na(x)`. Rust's own `==` and `<` stay exact, and so do `ta::CrossOver` and `ta::CrossUnder`: choose the comparison you mean. `a.max(b)` and `a.min(b)` ignore a `NaN` side.

## What can state hold?

Anything your struct's fields hold in the module's memory: numbers, `bool`, `Option`, `Vec`, `VecDeque`, `String`, structs of your own, `ta` primitives and handles, up to the 4 MiB cap of each symbol's instance. Every field is `Clone`, which `#[derive(Clone)]` checks.

A `static`, an atomic, `Cell`, `RefCell` or `Rc` compiles, but it carries state past a rollback or into a fresh run, and the write's `ticks_then_close` or `determinism` refuses it.

A `ta` primitive is built in `new` and kept in a field. Feed it on every bar, never under an `if`: a bar it skips is a bar missing from its window.

## What does `ta` give you?

Every streaming primitive of `taji-ta` (`substrate/taji-ta/`), the code the built-in indicators compute with, compiled into your module: the averages `Sma`, `Ema`, `Rma`, `Wma`, `Hma`, `Swma`, `Vwma`, `Alma`, `Ewma` and `Ma`, which picks one by name; `Rsi`; `Hist`, Pine's `x[n]`; `Change`, `Mom` and `Roc`; `CrossOver` and `CrossUnder`; `Extreme` and `ExtremeBars`, the highest and lowest; `Variance`, `Stdev` and `Mad`; `Tr` and `Atr`; `Sum`, `Cum`, `Cog` and `Linreg`; `Percentrank`, `Correlation` and `PercentileNearestRank`; and `Session`. Each is a struct you build with `::new` and step with `next`, and each answers `NA` while it warms up. [The reference](../../agent/skills/taji/references/indicators.md#ta-primitives) gives each one's arguments and how it treats a missing input.

An indicator never calls a built-in indicator; it reads one's plot through a `source` input ([Inputs](inputs.md)).

## How do text, colours and `log` work?

Text appears in labels, table cells and `log` lines. `text::to_string(x, fmt, mintick)` prints a number by a pattern (`text::Fmt::Pattern("0.00")`) or as `Mintick`, `Percent`, `Volume`, `Grouped` or `Shortest`. `text::format(template, &[text::Arg::from(x), ...])` fills numbered placeholders with numbers, patterns, dates or times, always in UTC, and Rust's `format!` works too. Their exact forms are in [the reference](../../agent/skills/taji/references/indicators.md#drawings-tables-and-cards).

A colour is a `Color`: `Color::rgb(r, g, b)`, `Color::rgba(r, g, b, a)`, `Color::hex(0x26a69a)` or a constant such as `Color::GREEN`. `c.with_transp(50.0)` sets a transparency from 0 to 100, `Color::gradient` interpolates between two colours by where a value sits in a range, and `c.r()`, `g()`, `b()` and `t()` read one back. How a colour reaches a plot is [Outputs](outputs.md).

`out.log("...")` keeps a line only on a close, never on a tick, and the newest 200 are kept; they appear in the write's report beside each plot's statistics.

## Why can't a script read the clock?

An indicator's values come from its bars, its inputs and its declared data, and from nothing else. An indicator that read the clock or a random number would compute differently in a replay than it did live. So there is none to read: the compiler's library holds no `std`, and `std::time` is rustc's E0433 at its line. rustc itself runs with an empty environment, and the macros that read a file or a variable at compile time are refused before it runs.

State outside the struct breaks the same promise when it leaks across ticks or instances, and `check` catches it (`engine/crates/taji-script/src/check.rs`). The write runs the indicator again from a fresh instance, again over the first half of the bars, and again with ticks before each close; any state the rollback does not restore fails one of those runs. A `const` is fine.

## What does the kernel refuse at the write?

| Your agent writes | The kernel answers | Write instead |
|---|---|---|
| `std::...`, `extern crate std;` or another crate (`libm`, `serde`) | 422 `compile`: rustc's E0432, E0433 or E0463 at its line | `core::`, `alloc::` and `taji`; the `Float` methods or `math::` for maths |
| `unsafe`, or `#![allow(unsafe_code)]` | 422 `compile` at its line: ``usage of an `unsafe` block``, or E0453 | Safe code |
| `include_str`, `include_bytes`, `include`, `env`, `option_env`, `path` or `debugger_visualizer`, as a macro, an attribute or any identifier (a variable called `path`) | 422 `compile` at its line, before rustc runs: `` `path` can read a file at compile time, so Taji refuses the name anywhere (rename a variable that has it): an indicator reads only what Taji feeds it `` | Values from bars, inputs and data; rename the variable |
| A character outside ASCII anywhere but a comment or a string or character literal (a variable called `σ`, a `→` in an attribute) | 422 `compile` at its line and column, before rustc runs | ASCII names; any character inside a comment or a literal |
| A `---` frontmatter block opening the source | 422 `compile` at its line, before rustc runs: `` `---` first in the source opens a frontmatter block … `` | Delete the block |
| A struct without `#[derive(Clone)]` | 422 `compile`: E0277 at its `impl` | `#[derive(Clone)]` on the struct |
| No `taji::export!` | 422 `compile`: ``add `taji::export!(YourType);` after your `impl Indicator` `` | `taji::export!(YourType);` after the `impl` |
| A panic on the fixture: an index out of bounds, `unwrap` on `None`, an integer divided by zero or overflowing | 422 `check`: a `threw` fault at its bar, line and column (`attempt to divide by zero (line 31:57)`) | Guard the case; `wrapping_add` and its siblings where wrapping is meant |

## What does a script not get?

- **Asynchronous code, threads and I/O.** No `async`, timers, files or network.
- **Other crates.** One indicator cannot use another or a crate from crates.io; it reads another's plot through a `source` input, and work that needs a crate goes in a [feature plugin](../plugins/feature.md).
- **Clock, random or `println!`.** Use `bar.time` for bar timestamps and `out.log` for close-only diagnostics.
- **Warnings.** rustc's warnings are not returned; the write answers errors alone.

## See also

- [Execution](execution.md): how the kernel runs a definition, ticks, budgets and faults.
- [Inputs](inputs.md) and [Outputs](outputs.md): what an indicator reads and what it draws.
- [Writing an indicator](../../agent/skills/taji/references/indicators.md): every field, kind, default and limit.
- [Taji indicators and plugins vs Pine Script](pine.md): the two languages side by side.
