# Indicators

**A Taji indicator is one Rust file your agent writes and the kernel compiles and computes once, on your machine, so the window, your agent and an alert read the same values.** This page says what that gives you, shows one indicator file part by part, and then says what holds an indicator to its word.

- **Optimized for coding agents, not for hand-coding.** Taji has no proprietary language. An indicator is Rust compiled to WebAssembly, the language the 110 built-ins are written in: the compiler checks every type and call and answers with the line and column, and the same source gives the same value wherever it runs ([why Rust](sdk.md#why-rust)).
- **Computed once, served to every client.** One instance per definition, inputs and series computes the rows; the window draws them, your agent reads them and an alert tests them, so no two can disagree ([0001](../decisions/0001-kernel-computes.md)).
- **Your machine, no daily limits.** The kernel compiles the source with the `rustc` Taji ships, to WebAssembly, and runs it under wasmtime inside its own process; you install no compiler. Your agent writes, checks and rewrites over MCP with no daily count.
- **The whole market.** An indicator reads other intervals and symbols, dividends, splits and earnings, the hub's trades, quotes, statistics and imbalance products, and any plugin's product ([Inputs](inputs.md)). Beside it stand 110 built-in indicators in Rust, compiled into the kernel.

## How does an indicator get from your agent to a chart?

```mermaid
flowchart LR
  write["your agent writes source"] --> check{"compiles to wasm, holds four invariants?"}
  check -->|"no"| refused["422: line and column, nothing stored"]
  check -->|"yes"| version["immutable version name@N"]
  version --> bind["binding on a chart pane, or an alert"]
  bind --> instance["one instance per definition, inputs and series"]
  instance --> clients["the same rows to window, agent, alert"]
```

Read it from the left, in three steps:

1. **Write.** Your agent sends the source to `indicators/write` on your desk. A refused write answers 422 with the line and column, which is your agent's next edit; a passing one is stored as an immutable `name@N`.
2. **Bind.** A version bound to a chart pane, or named in an alert, gets an instance. Every binding and alert with the same definition and inputs on the same series shares it.
3. **Serve.** The instance runs over the held bars, then follows the market. Its rows, keyed by bar open time, are what the window draws, your agent reads and an alert tests.

## What does an indicator file look like?

Pulse, from [Your first indicator](first-indicator.md), plots each bar's percent change from the bar before and a 9-bar exponential average of that change:

```rust file="examples/first-indicator/pulse.rs" title="pulse.rs"
use taji::*;

#[derive(Clone)]
pub struct Pulse {
    prev: f64,
    avg: ta::Ema,
    change_plot: Plot,
    avg_plot: Plot,
}

impl Indicator for Pulse {
    const NAME: &'static str = "Pulse";
    const PANE: Pane = Pane::Own;

    fn new(d: &mut Declare) -> Self {
        let length = d.length("length", 9);
        d.min(2);
        let change_plot = d.plot("change", Kind::Line);
        d.title(change_plot, "Change %");
        let avg_plot = d.plot("avg", Kind::Line);
        d.title(avg_plot, "Average");
        Pulse {
            prev: NA,
            avg: ta::Ema::new(length),
            change_plot,
            avg_plot,
        }
    }

    fn next(&mut self, bar: &Bar, _ctx: &Ctx, out: &mut Out) {
        let c = (bar.close / self.prev - 1.0) * 100.0;
        self.prev = bar.close;
        out.set(self.change_plot, c);
        out.set(self.avg_plot, self.avg.next(c));
    }
}

taji::export!(Pulse);
```

![Pulse in its own pane under a daily SPY chart, its legend reading Pulse 9 -1.06 0.28](examples/first-indicator/shot.png)

*Captured 2026-12-04 on a headless kernel reading a made-up daily series for SPY.*

1. **`use taji::*;`** brings in the SDK: `Indicator`, `Declare`, `Bar`, the plot handles, `NA` and the `ta` primitives. `core` and `alloc` are the only other crates an indicator reaches.
2. **`#[derive(Clone)] pub struct Pulse`** is the indicator's whole state: the previous close, kept by hand, an `Ema` primitive and the two plot handles. The kernel rolls a forming bar back by cloning it, so every field is `Clone`.
3. **`NAME` and `PANE`** name Pulse and draw it in a pane under the chart; `Pane::Price` would draw it over the candles.
4. **`new`** runs once per instance. `d.length` declares `length`, a whole number of bars, 9 by default, and `d.min(2)` bounds it; it returns the value the binding set. One declaration becomes both the window's settings dialog and your agent's schema. `d.plot` names two columns, `change` and `avg`, and every row the kernel serves has one value for each. `new` returns the starting state.
5. **`next`** runs once per bar, oldest first, and writes one number per plot with `out.set`. On the first bar `self.prev` is `NA`, so `change` is na and nothing is drawn there.
6. **`taji::export!(Pulse);`** names the type the kernel runs.

[Your first indicator](first-indicator.md) follows this file through the write's report, the binding and the rows it serves.

## Which indicators are built in, and which does your agent write?

Two kinds exist, and they behave the same once bound to a chart.

| Kind | Where it lives | Versions |
|---|---|---|
| Built-in | 110 definitions compiled into the kernel in Rust (`substrate/taji-indicators/src/defs.rs`): moving averages, momentum, volatility, trend, volume and session indicators | One. Any `@N` binds it |
| Custom | A Rust file your agent writes into a desk; it belongs to that desk | Each passing write is a new, immutable `name@N` |

Computation past an indicator's budget, or that needs a crate or the network, goes in a [feature plugin](../plugins/feature.md), which serves a product an indicator reads and draws. A plugin can register indicators of its own ([Your first plugin](../plugins/first-plugin.md#3-add-the-indicator)).

## What holds an indicator to its word?

- **Checked on every write.** The kernel compiles the source to WebAssembly, runs it over a fixed fixture and refuses it, with the line and column and nothing stored, unless `determinism`, `prefix`, `ticks_then_close` and `declared` hold ([What does a write check?](execution.md#what-does-a-write-check)).
- **Versioned.** Each passing write is an immutable `name@N` with an optional note: a bare name follows the seated version (the newest unless reverted, or the next write), and an alert pins the version it was made with ([What happens to an older version?](execution.md#what-happens-to-an-older-version)).
- **Shared.** Every binding and alert with the same definition, inputs and series reads one instance, so the legend and an alert read the same value and a colour change recomputes nothing ([Who shares a computation?](execution.md#who-shares-a-computation)).
- **Refused.** `std`, any crate but `taji`, `unsafe` and the macros that read a file at compile time are refused at the write with the line and column, so a script has no clock, random or I/O to call ([what the write refuses](sdk.md#what-does-the-kernel-refuse-at-the-write), [why no clock](sdk.md#why-cant-a-script-read-the-clock)).
- **Faults alone.** An indicator that traps, runs past its fuel budget or exceeds its memory clears only its own rows and shows a red `!` in the legend, and wasmtime bounds each instance without containing a hostile one ([What happens when a script faults?](execution.md#what-happens-when-a-script-faults), [Security](../architecture/security.md)).

## See also

- **New here?** [Your first indicator](first-indicator.md): write, check, bind, read and fault one.
- **Coming from Pine?** [Taji indicators and plugins vs Pine Script](pine.md): the two side by side.
- **Writing with an agent?** [Have your agent write an indicator](../cookbook/agent-writes-an-indicator.md): one sentence to you, three tool calls to the kernel.
- **Need more than an indicator's budget?** [Build a feature plugin](../plugins/feature.md): a Rust product that an indicator reads and draws.
- [The indicator SDK](sdk.md): why Rust, the file's shape, na, state, what is refused.
- [How an indicator executes](execution.md): the runtime, instances, ticks and closes, origin, budgets, faults, versions.
- [Inputs](inputs.md): tunable inputs, per-bar sources and anchors, declared data reads.
- [Outputs](outputs.md): plots, colour, fills, drawings and tables, the served shape, the look.
- [The indicator reference](../../agent/skills/taji/references/indicators.md): every field, kind, default and limit. It ships with the skill and never depends on these pages.
