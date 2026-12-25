# Taji indicators and plugins vs Pine Script

Taji indicators and plugins are written for coding agents first, because that is how software is written now. An indicator is Rust compiled to WebAssembly, the language of Taji's own kernel and its 110 built-in indicators, and a plugin is Rust or Python. An indicator is Pine's level, a figure per bar on a chart; a plugin goes deeper than any Pine script, adding a backend, views in Taji's window and indicators of its own. Pine Script is TradingView's own language, written in its Pine Editor and run on its servers.[^welcome][^first]

| | Taji | Pine Script |
|---|---|---|
| Language | Rust compiled to WebAssembly for indicators; Rust or Python for plugins | Pine Script v6, TradingView's own[^welcome] |
| Written by | Your coding agent, such as Claude Code, Codex or Cursor, from a prompt | You, in the Pine Editor;[^first] an agent only through TradingView's MCP server, 10 to 500 calls a day by plan[^mcp] |
| Checked before it runs | rustc on your machine, four invariants, on every write | The compiler[^mcp] |
| Reads | Bars, events, the tape, quotes and auction imbalance; through a plugin, the order book, option chains with greeks and any vendor or file | Bars, events, financials, economic series and a volume footprint; bid, ask and the aggressor on 1-tick charts[^otf][^release] |
| Speed | `ta` primitives and the built-ins are compiled Rust; your script runs as WebAssembly in wasmtime on your machine (20,480 bars in under 8 ms; a 50-symbol event in under 0.4 ms at p99) | Limited in execution time, memory and size on TradingView's servers[^welcome][^limits] |
| Where it runs | Your machine | TradingView's servers[^welcome] |

Every statement about Pine cites the page of the Pine Script v6 User Manual, TradingView's blog or its help center it comes from, fetched 2026-12-03; v6 is the version TradingView updates.[^release]

## Indicator or plugin?

**Taji extends at two levels. An indicator is the level a Pine script works at; a plugin adds what no Pine script can.**

| | Taji indicator | Taji plugin | Pine script |
|---|---|---|---|
| What it is | One Rust file on the `taji` SDK ([The indicator SDK](sdk.md)) | A directory: a manifest, `taji-plugin.toml`, and the code that serves what it declares ([Plugins](../plugins/README.md#what-is-a-plugin)) | One script, declared with `indicator()`, `strategy()` or `library()`[^structure] |
| Language | Rust | Rust or Python for its process; TypeScript for its panes and layers; Rust for its indicators | Pine Script v6[^welcome] |
| What it adds | Plots, fills, drawings and a table or card on a chart ([Outputs](outputs.md)) | Verbs your agent calls as tools and nodes it reads; data sources, and products of its own computed from Taji's data or a vendor's; panes in Taji's window; chart layers drawn from its products; indicators of its own ([Which kind do I need?](../plugins/README.md#which-kind-do-i-need)) | Plots, drawings and tables on a chart;[^limits] a strategy's simulated orders in the Strategy Tester[^strategies] |
| What it reads | The chart's bars, other bars, events and the hub's products, a plugin's included ([Inputs](inputs.md#how-does-a-script-read-another-series)) | Every hub product its manifest grants, the order book and option chains included; as a source, a vendor through the hosts its manifest grants, or files in its own directory | Its chart's data and the `request.*()` functions[^otf] |
| Where it runs | The kernel on your machine, in wasmtime (WebAssembly) | Its own process on your machine, in an OS sandbox that reaches only the hosts its manifest grants; its panes in a sandboxed frame of Taji's window | TradingView's servers[^welcome] |
| Who uses it | You and your agent bind it to a chart, and an alert reads its plot | Your agent calls its verbs and reads its nodes; Taji's window draws its panes and layers; your indicators read its products | You, on a TradingView chart[^first] |

Write an indicator for a figure per bar from data Taji already serves; write a plugin when the data needs a backend first, such as a book, a chain or a vendor, or when it needs a view of its own. Everything Taji does beyond its core is a plugin, the chart included.

## What each can read

Each row says whether an indicator reads the data directly or a plugin brings it, and where it comes from. "Your provider" is a linked data source or brokerage; [Data coverage](../reference/coverage/data.md) names which serves what. Yahoo needs no key.

| Data | Taji | Pine |
|---|---|---|
| Bars and volume | Indicator: `bar`, at 1 minute to a year; from Yahoo or your provider ([Inputs](inputs.md#what-do-bar-and-ctx-hold)) | The chart's bars, 1-tick to 1,000-tick charts among them[^exec][^ticks] |
| Other symbols and intervals | Indicator: `d.bars(name).symbol(...).interval(...)`, up to 8 data entries ([Inputs](inputs.md#how-does-a-script-read-another-series)) | `request.security()`, up to 40 unique requests a script (64 on Ultimate)[^otf] |
| The finer bars inside a bar | Indicator: `ctx.intrabars` on a finer `d.bars` entry, the newest 200,000 ([Inputs](inputs.md#how-does-a-script-read-another-series)) | `request.security_lower_tf()`; up to 100,000 intrabars on Basic to Premium, 200,000 on Ultimate[^otf][^limits] |
| Dividends, splits, earnings | Indicator: `d.events(name, Event::Dividends)`, `Splits`, `Earnings`, each from the first bar it is knowable | `request.dividends()`, `request.splits()`, `request.earnings()`[^otf] |
| The trade tape | Indicator: `d.product(name, "trades")`, each print with its aggressor where the source states it; Yahoo streams it live | On a 1-tick chart, a bar per tick, with `aggressor_side` since November 2026[^ticks][^release] |
| Best bid and ask | Indicator: `d.product(name, "quotes")`, bid and ask with their sizes, from a linked provider | `bid` and `ask`, on the 1-tick timeframe only[^release] |
| Auction imbalance | Indicator: `d.product(name, "imbalance")`, the imbalance a venue publishes before an open or close, from your provider | None of the `request.*()` functions[^otf] |
| The order book, level by level | Plugin: streams the hub's `depth` and serves rows an indicator reads, as [Order flow](../../plugins/taji-orderflow/README.md)'s `taji-orderflow.book`; from your provider | None of the `request.*()` functions[^otf] |
| Buy and sell volume | Plugin: Order flow's `prints` and `delta`, each print's side the feed's or the tick rule's; its `cvd` indicator sums the delta | `request.footprint()`, buy and sell volume by price row, classed from intrabar price action; one call a script, Premium or Ultimate[^otf] |
| Off-exchange prints | Plugin: [Dark pool](../../plugins/taji-darkpool/README.md)'s `taji-darkpool.prints` and `levels`, the prints reported to a FINRA facility; from your provider | None of the `request.*()` functions[^otf] |
| Option chains with greeks | Plugin: reads `chains`, each contract's IV, delta, gamma, theta, vega and rho, computed by Taji where the vendor sends none; Yahoo's delayed chain | None of the `request.*()` functions[^otf] |
| Dealer gamma exposure | Plugin: [GEX](../../plugins/taji-gex/README.md)'s levels, strikes, curve and expiries, which an indicator reads with `d.product(name, "taji-gex.levels")`; from Yahoo's delayed chain | None of the `request.*()` functions[^otf] |
| Any vendor or file | Plugin: a data source in Python or Rust serves bars or a product of its own ([Add a data source](../plugins/source.md)) | `request.seed()`, from a GitHub repository its author maintains[^otf] |

An indicator also reads another indicator's plot, built-in or custom, through a `source` input, and the kernel computes that indicator first ([Inputs](inputs.md#why-is-a-source-or-an-anchor-a-value-per-bar)). What Pine reads and an indicator does not, financial statements and economic series among them, is under [Other data](#other-data).

## Indicators you can build in Taji and not in Pine

- **Dealer gamma by strike.** A plugin estimates dealer gamma exposure by strike from SPY's option chain, with the flip and the walls, and the chart draws it ([Chart dealer gamma exposure](../cookbook/gex-profile.md)). No Pine `request.*()` function reads an option chain.[^otf]
- **An order-flow heatmap.** The book's resting size at every price behind the candles, trade bubbles from the tape and a cumulative delta pane ([Draw an order-flow heatmap](../cookbook/orderflow-heatmap.md)). No Pine `request.*()` function reads a book;[^otf] Pine's nearest reads are `request.footprint()`, one call a script on Premium or Ultimate, and the aggressor of each tick on a 1-tick chart.[^otf][^limits][^release]
- **Checked by invariants on every write.** The kernel compiles the source with rustc and checks determinism, prefix consistency, tick rollback and every plot written before storing anything ([Your first indicator](first-indicator.md)). Pine checks a script with its compiler; its debugging tools are logs and a profiler.[^mcp][^debug][^profiling]
- **An indicator your agent iterates on all day.** Your agent writes over MCP with no daily count; TradingView's MCP server counts each call against 10 to 500 a day by plan.[^mcp]
- **Any computation, any crate.** A feature plugin computes in Rust with any crate, past an indicator's budget, and serves a product; an indicator reads it with `d.product(...)` and draws it ([Build a feature plugin](../plugins/feature.md)). A Pine script is written in Pine and runs on TradingView's servers.[^welcome]

## The whole order book

**Every level of the book, every second, behind the candles.**

A plugin streams the hub's `depth`, the book a provider serves level by level, and serves its own rows from it. [Order flow](../../plugins/taji-orderflow/README.md) serves seventeen products, among them a heatmap column of each second's peak resting size at every price, the book at each second's close, the best bid and ask, the prints and the delta. Its nineteen chart layers draw them in Taji's window, and no Pine `request.*()` function reads a book.[^otf] Registering the book product, in `plugins/taji-orderflow/src/main.rs`:

```rust
p.product::<Book>().live(|cx, sub| {
    follow(
        cx,
        sub,
        Books::of(sub.item()).every(SECOND),
        taji_orderflow::book,
    )
});
```

`Books::of(sub.item()).every(SECOND)` asks the hub for the book once a second; `taji_orderflow::book` turns each frame into a row, bids positive and asks negative. The picture is the plugin playing its own recording, not the market:

![A replayed ESZ26 1-minute chart, zoomed to a few minutes: a liquidity heatmap of coloured cells behind and after the candles, trade bubbles over it, best bid and ask lines, the resting book as bars at the right edge, and a Cumulative delta pane below](../cookbook/examples/orderflow-heatmap/shot.png)

On a real book it reads what your provider streams: [Draw an order-flow heatmap](../cookbook/orderflow-heatmap.md#use-it-on-a-real-book).

## Who traded, and on which side

**Delta from each print's own side, summed per candle by a script of a few lines.**

Order flow gives each print a side, `1` where the buyer crossed the spread and `-1` where the seller did: the feed's where it states one, else the tick rule's estimate, marked `estimated`. Its `delta` product is each second's buy and sell size, and `cvd`, the indicator the plugin ships in `plugins/taji-orderflow/indicators/cvd.rs`, sums it, restarting each session; it is the Cumulative delta pane in the picture above. Pine's nearest reads are `request.footprint()`, which classes volume as buy or sell from intrabar price action, once a script and on Premium or Ultimate only,[^otf] and each tick's aggressor on a 1-tick chart.[^release]

```rust
use taji::*;

#[derive(Clone)]
pub struct Cvd {
    session: Anchor,
    flow: Product,
    delta: NumberColumn,
    cvd: Plot,
    sum: f64,
}

impl Indicator for Cvd {
    const NAME: &'static str = "Cumulative delta";
    const PANE: Pane = Pane::Own;

    fn new(d: &mut Declare) -> Self {
        let session = d.anchor("session", "session");
        let flow = d.product("flow", "taji-orderflow.delta").done();
        let delta = d.number(flow, "delta");
        let cvd = d.plot("cvd", Kind::Line);
        d.title(cvd, "CVD");
        d.unit(cvd, Unit::Count);
        Cvd {
            session,
            flow,
            delta,
            cvd,
            sum: 0.0,
        }
    }

    fn next(&mut self, _bar: &Bar, ctx: &Ctx, out: &mut Out<'_>) {
        if ctx.starts(self.session) {
            self.sum = 0.0;
        }
        for i in 0..ctx.rows(self.flow) {
            self.sum += ctx.number_at(self.delta, i);
        }
        out.set(self.cvd, self.sum);
    }
}

taji::export!(Cvd);
```

`ctx.rows(self.flow)` is the number of delta rows that became knowable inside this bar, oldest first, so `ctx.number_at(self.delta, i)` adds each second once.

## The option chain

**Gamma by strike, the flip and the walls, from the chain's own IV and open interest.**

A plugin reads the hub's `chains`: each contract's quote, open interest, IV and greeks. [GEX](../../plugins/taji-gex/README.md) prices the chain every 60 seconds and serves dealer exposure at spot, by strike, by expiry and at hypothetical spots, each estimate marked as one. No Pine `request.*()` function reads an option chain.[^otf] The plugin's loop, in `plugins/taji-gex/src/main.rs`:

```rust
for batch in cx.stream(Chains::of(sub.item()).every(Duration::from_secs(60)))? {
    if let Some(priced) = price_batch(&batch, &opts)
        && sub.push(row(&priced)).is_err()
    {
        break;
    }
}
```

And the read in its `gex_net` indicator, `plugins/taji-gex/indicators/gex_net.rs`:

```rust
let gex = d
    .product("gex", "taji-gex.levels")
    .word_input("lens", "lens")
    .word_input("expiries", "expiries")
    .word_input("units", "units")
    .done();
```

![A replayed 1-minute S&P 500 chart with the GEX levels drawn at the right: a gold flip line, the magnet, the put wall and max pain, and at the right edge two docks, net exposure by hypothetical spot and by strike](../cookbook/examples/gex-profile/shot.png)

On a Taji with no key it reads Yahoo's delayed chain; the recipe plays the plugin's made-up chains: [Chart dealer gamma exposure](../cookbook/gex-profile.md).

## Any vendor or file

**A data source of your own in one short Python file.**

A source plugin answers the hub's reads from a vendor or a file, and a chart pinned to it draws its bars like any other. Pine's counterpart is `request.seed()`, data from a GitHub repository its author maintains.[^otf] This one serves daily bars from a CSV in the plugin's own directory, from [Chart your own CSV of daily bars](../cookbook/python-csv-source.md):

```python
@p.read("bars")
def bars(ask):
    path = os.path.join(os.environ["HOME"], ask["asked"] + ".csv")
    if not os.path.exists(path):
        raise taji.Refused(404, "not_listed", f"no {ask['asked']}.csv")
    lo, hi = ask["from"], ask["to"]
    rows = []
    with open(path, newline="") as f:
        for r in csv.DictReader(f):
            ts = calendar.timegm(datetime.date.fromisoformat(r["date"]).timetuple())
            if (lo is None or ts >= lo) and (hi is None or ts < hi):
                rows.append({"ts_utc": ts, **{k: r[k] for k in ("open", "high", "low", "close", "volume")}})
    return rows
```

![A daily SPY chart pinned to CSV source, drawing the CSV's bars and nothing before them](../cookbook/examples/python-csv-source/shot.png)

## Written for your agent

**Taji is built to be written by your agent; Pine is built to be written by you, in its editor.**

1. TradingView's MCP server checks Pine against the real compiler, runs indicators and backtests, and saves scripts to your account, each call counting against 10 to 500 a day by plan; protected and invite-only scripts stay closed to it.[^mcp]
2. Taji's author is your agent, with no daily count: it writes one Rust file on the `taji` SDK, sends it with `indicators/write` over MCP and binds it with `add_indicator`. The kernel compiles the source with the `rustc` Taji ships and runs four invariants. A compile error answers 422 `compile` with rustc's own messages, each at its line and column; a failed invariant names the first differing row; nothing is stored ([Your first indicator](first-indicator.md)).
3. Every distinct write is the next immutable version, `name@1`, `name@2`, a file in your desk's directory with an optional note that you read, list, and revert over the wire or in the window. A binding on the bare name follows the seated version (the newest unless a seat moved it back; the next write runs); one on `name@N` and every alert stay on theirs ([Execution](execution.md#what-happens-to-an-older-version)). Pine versions libraries, which importers pin, and keeps a version history for published scripts.[^libraries][^publishing]

## Execution

**Both run bar by bar and roll a tick back. Pine runs on TradingView's servers; Taji runs on your machine.**

1. Pine is cloud-based: a script runs on TradingView's servers, which limit the data it requests, its execution time, its memory and its size.[^welcome] A Taji indicator runs in the kernel on your machine, compiled to WebAssembly and run in wasmtime with fuel and capped memory ([Execution](execution.md#where-does-your-script-run)).
2. A Pine script runs from the first bar to the last, once per historical bar, then again on every tick of the open bar.[^exec] A Taji indicator splits that in two: `new` declares the inputs and plots and returns the struct holding the state, then `next` runs once per bar, oldest first, and once per tick of the forming bar ([The indicator SDK](sdk.md#how-does-taji-compile-and-run-your-file)).
3. Before each recalculation on an open bar, Pine resets the script's data to its state when the bar opened, and only the last tick's values are committed.[^exec] Taji does the same: a tick runs `next` from a copy of the struct the previous bar committed, and only a close commits; a tick's drawings and log lines roll back with it ([Execution](execution.md#what-happens-on-a-tick-and-on-a-close)).
4. Pine's `varip` declares a variable that does not revert to the committed state, so it can count ticks, and it can repaint.[^exec] Taji has no counterpart: every tick starts from the last close, and a write fails a script whose closed value depends on how many ticks came before it.

The same moving-average cross in each. The Pine is TradingView's own strategy example, verbatim;[^strategies] its two `strategy.entry` orders have no counterpart in an indicator, so the Taji version draws the cross as markers instead:

```rust tab={"label":"Taji"} file="examples/pine/simple_ma_cross.rs"
// Taji
use taji::*;

#[derive(Clone)]
pub struct SimpleMaCross {
    fast: ta::Sma,
    slow: ta::Sma,
    up: ta::CrossOver,
    down: ta::CrossUnder,
    fast_line: Plot,
    slow_line: Plot,
    up_marker: Plot,
    down_marker: Plot,
}

impl Indicator for SimpleMaCross {
    const NAME: &'static str = "Simple MA cross";
    const PANE: Pane = Pane::Price;

    fn new(d: &mut Declare) -> Self {
        let length = d.length("length", 14);
        d.min(2).input_title("Base length");
        let fast_line = d.plot("fast", Kind::Line);
        d.title(fast_line, "Fast MA");
        d.color(fast_line, Color::hex(0x00bcd4));
        let slow_line = d.plot("slow", Kind::Line);
        d.title(slow_line, "Slow MA");
        d.color(slow_line, Color::ORANGE);
        let up_marker = d.plot("up", Kind::Marker(Shape::TriangleUp, At::Below));
        let down_marker = d.plot("down", Kind::Marker(Shape::TriangleDown, At::Above));
        SimpleMaCross {
            fast: ta::Sma::new(length),
            slow: ta::Sma::new(length * 2),
            up: ta::CrossOver::new(),
            down: ta::CrossUnder::new(),
            fast_line,
            slow_line,
            up_marker,
            down_marker,
        }
    }

    fn next(&mut self, bar: &Bar, _ctx: &Ctx, out: &mut Out) {
        let f = self.fast.next(bar.close);
        let s = self.slow.next(bar.close);
        out.set(self.fast_line, f);
        out.set(self.slow_line, s);
        let up = self.up.next(f, s);
        let down = self.down.next(f, s);
        out.set(self.up_marker, if up { bar.low } else { NA });
        out.set(self.down_marker, if down { bar.high } else { NA });
    }
}

taji::export!(SimpleMaCross);
```

```pine tab={"label":"Pine"}
//@version=6
strategy("Simple strategy demo", overlay = true)
//@variable Defines the lengths of the fast and slow moving averages.
int lengthInput = input.int(14, "Base length", minval = 2)

// Calculate a fast MA using the `lengthInput` value and a slow MA using twice that value.
float fastMA = ta.sma(close, lengthInput)
float slowMA = ta.sma(close, lengthInput * 2)

// If the fast MA crosses over the slow MA, place an order to close any short position and enter a long position.
if ta.crossover(fastMA, slowMA)
    strategy.entry("Buy", direction = strategy.long)

// If the fast MA crosses under the slow MA, place an order to close any long position and enter a short position.
if ta.crossunder(fastMA, slowMA)
    strategy.entry("Sell", direction = strategy.short)

// Plot both moving averages for reference.
plot(fastMA, "Fast MA", color.aqua)
plot(slowMA, "Slow MA", color.orange)
```

Pine computes `ta.sma(close, lengthInput)` where it is written. Taji builds each `ta` primitive once in `new` and feeds it in `next`, on every bar and never under an `if`, because a bar a primitive skips is a bar missing from its window. `color.aqua` and `color.orange` are `Color::hex(0x00bcd4)` and `Color::ORANGE`, `#ff9800`, in Taji.

The `varip` construct, from Pine's execution-model page:[^exec]

```pine
//@version=6
indicator("Executions on realtime bars demo")
//@variable Tracks the number of script executions, where 1 represents the first execution.
varip int executions = 0
// Add 1 to the `executions` value.
executions += 1
```

There is no Taji version of it. The nearest Taji counter counts bars, not executions, because each tick adds one to the count the last close committed:

```rust file="examples/pine/bars_counted.rs"
// Taji
use taji::*;

#[derive(Clone)]
pub struct BarsCounted {
    count: u32,
    plot: Plot,
}

impl Indicator for BarsCounted {
    const NAME: &'static str = "Bars counted";
    const PANE: Pane = Pane::Own;

    fn new(d: &mut Declare) -> Self {
        let plot = d.plot("count", Kind::Line);
        d.title(plot, "Bars");
        BarsCounted { count: 0, plot }
    }

    fn next(&mut self, _bar: &Bar, _ctx: &Ctx, out: &mut Out) {
        self.count += 1;
        out.set(self.plot, self.count);
    }
}

taji::export!(BarsCounted);
```

## State and history

**Pine has a history operator. Taji keeps history in state.**

1. In Pine, `x[k]` reads a series `k` bars back: up to 5,000 bars for most series and 10,000 for open, high, low, close and time. Pine sizes each buffer from the first 244 bars, `max_bars_back` sets it by hand, and reading past it on a realtime bar is runtime error RE10143.[^limits][^exec]
2. Pine's `var` initialises a variable once and keeps its value across bars.[^exec] In Taji every value that outlives a bar is a field of the struct `new` returns; the kernel keeps a committed copy of it on every close and restores it before every tick.
3. A Taji number is an `f64` (IEEE 754 double), not a series, so there is no `x[1]`: keep `self.prev = x` at the end of `next`, `ta::Hist::new(k)`, which answers the value `k` bars back, or a `VecDeque<f64>` field for a window of your own. One mechanism covers ticks too, since the rollback restores the whole struct ([The indicator SDK](sdk.md#how-does-an-indicator-remember-the-last-bar)).
4. Pine's `ta` namespace holds many built-ins, `ta.sma`, `ta.crossover`, `ta.rsi` and `ta.highest` among them.[^strategies][^alerts][^profiling] Taji's `ta` holds every streaming primitive the built-in indicators compute with, from `Sma`, `Rsi`, `CrossOver` and `Extreme` to `Stdev`, `Atr`, `Linreg` and `Correlation`, compiled into your module ([The indicator SDK](sdk.md#what-does-ta-give-you)). A function it lacks is written in state from its formula.

A highest high, kept by hand in a queue (`ta::Extreme::highest(n)` is the primitive for it):

```rust file="examples/pine/highest_high.rs"
// Taji
use alloc::collections::VecDeque;
use taji::*;

#[derive(Clone)]
pub struct HighestHigh {
    n: usize,
    highs: VecDeque<f64>,
    highest: Plot,
}

impl Indicator for HighestHigh {
    const NAME: &'static str = "Highest high";
    const PANE: Pane = Pane::Price;

    fn new(d: &mut Declare) -> Self {
        let n = d.length("length", 20);
        let highest = d.plot("highest", Kind::Step);
        d.title(highest, "Highest high");
        HighestHigh {
            n,
            highs: VecDeque::new(),
            highest,
        }
    }

    fn next(&mut self, bar: &Bar, _ctx: &Ctx, out: &mut Out) {
        self.highs.push_back(bar.high);
        if self.highs.len() > self.n {
            self.highs.pop_front();
        }
        if self.highs.len() < self.n {
            out.set(self.highest, NA);
            return;
        }
        let best = self.highs.iter().fold(NA, |m, &h| m.max(h));
        out.set(self.highest, best);
    }
}

taji::export!(HighestHigh);
```

State lives in WebAssembly linear memory (4 MiB per symbol's instance), with no clock, random or I/O: the compiler's library holds no `std` to call. An integer divided by zero or overflowing is a fault at its line, not a wrapped value.

## Missing values

**In Taji the missing value is `NaN`, and a plot draws nothing for it.**

1. A plot `next` does not write with `out.set`, or writes `NA`, draws nothing on that bar, and is served as null.
2. A `ta` primitive answers `NaN` until it has enough bars, and `NaN` carries through arithmetic, so a warm-up needs no code of yours.
3. `na(x)`, `nz(x, y)` and `fixnan(x, prev)` test, fill and carry a missing value, with `prev` kept in state. The [porting guide](../../agent/skills/taji/references/pine.md#mapping) maps Pine's `na`, `nz` and `fixnan` to them.
4. `near::eq`, `ne`, `gt`, `ge`, `lt` and `le` treat two numbers within 1e-10 as equal, and every comparison with `NaN` is false except `ne`. Rust's own `==` and `<` stay exact: choose the comparison you mean ([The indicator SDK](sdk.md#what-is-a-missing-value)).

A level that holds the close of the last cross up until the next one:

```rust file="examples/pine/last_cross.rs"
// Taji
use taji::*;

#[derive(Clone)]
pub struct LastCrossLevel {
    avg: ta::Sma,
    up: ta::CrossOver,
    level: f64,
    avg_line: Plot,
    level_line: Plot,
}

impl Indicator for LastCrossLevel {
    const NAME: &'static str = "Last cross level";
    const PANE: Pane = Pane::Price;

    fn new(d: &mut Declare) -> Self {
        let length = d.length("length", 20);
        d.min(2);
        let avg_line = d.plot("avg", Kind::Line);
        d.title(avg_line, "Average");
        let level_line = d.plot("level", Kind::Step);
        d.title(level_line, "Close at the last cross up");
        d.color(level_line, Color::GREEN);
        LastCrossLevel {
            avg: ta::Sma::new(length),
            up: ta::CrossOver::new(),
            level: NA,
            avg_line,
            level_line,
        }
    }

    fn next(&mut self, bar: &Bar, _ctx: &Ctx, out: &mut Out) {
        let a = self.avg.next(bar.close);
        let cross = if self.up.next(bar.close, a) { bar.close } else { NA };
        self.level = fixnan(cross, self.level);
        out.set(self.avg_line, a);
        out.set(self.level_line, self.level);
    }
}

taji::export!(LastCrossLevel);
```

## Inputs

**The same input kinds and dialog keys; Taji's declaration is also your agent's schema.**

1. Pine's inputs are `input.int`, `float`, `bool`, `color`, `string`, `text_area`, `timeframe`, `symbol`, `session`, `source`, `time`, `price` and `enum`, with `group`, `inline`, `tooltip`, `confirm`, `active` and `options`.[^inputs] Taji's are `d.int` (and `d.length`, a whole number of bars), `float`, `bool`, `choice`, `text`, `color_input`, `session`, `interval`, `symbol`, `time`, `price`, `source` and `anchor`, with the same dialog keys as setters (`d.group`, `d.inline`, `d.tooltip`, `d.confirm`, `d.active`).
2. A Taji definition holds at most 32 inputs, and `confirm`, which asks you to click the chart as the indicator is added, works on `time` and `price` only.
3. The kernel turns the inputs into one JSON Schema. The window draws it as the settings dialog, and your agent reads it as the indicator's catalog row, so both offer the same choices within the same bounds. Each value is checked at write (the defaults) and at bind (the binding's values), naming the input that breaks a rule.
4. A `source` input is a bar field or another indicator's plot, and an `anchor` input says per bar whether a session, week, month or longer period starts, from the instrument's calendar. Both are per-bar values, read through `ctx` in `next`, never in `new`.
5. The resolved inputs are part of the instance's key: two bindings with equal inputs on one series share one computation ([Inputs](inputs.md#what-does-one-setting-become)).

```rust file="examples/pine/source_average.rs"
// Taji
use taji::*;

#[derive(Clone)]
pub struct SourceAvg {
    src: Source,
    avg: ta::Ma,
    plot: Plot,
}

impl Indicator for SourceAvg {
    const NAME: &'static str = "Average of a source";
    const PANE: Pane = Pane::Price;

    fn new(d: &mut Declare) -> Self {
        let src = d.source("src", "close");
        d.input_title("Source");
        let kind = d.choice("kind", "ema", &["sma", "ema", "rma"]);
        d.input_title("Average").group("Average").inline("avg");
        let length = d.length("length", 20);
        d.max(500).input_title("Length").group("Average").inline("avg");
        let plot = d.plot("avg", Kind::Line);
        d.title(plot, "Average");
        SourceAvg {
            src,
            avg: ta::Ma::new(kind, length),
            plot,
        }
    }

    fn next(&mut self, bar: &Bar, ctx: &Ctx, out: &mut Out) {
        out.set(self.plot, self.avg.next(ctx.source(self.src), bar.volume));
    }
}

taji::export!(SourceAvg);
```

Each input returns its value in `new`, and `ta::Ma::new(kind, length)` builds the average the `kind` input names; the source is read per bar with `ctx.source`.

## Outputs

**Taji's drawing limits match Pine's; a definition serves 32 plot columns to Pine's 64.**

1. A Pine script has up to 64 plots, and one call can make up to 7 of them.[^limits] A Taji definition serves up to 32 columns, a candle or bar counting four, and 16 fills.
2. Pine draws up to 500 lines, boxes and labels and 100 polylines, 50 of each by default, deleting the oldest past the cap; a polyline holds up to 10,000 points.[^limits][^lines] Taji's caps are the same numbers, set with `const CAPS` (`max_lines`, `max_labels`, `max_boxes`, `max_polylines`): a kind holds up to its cap plus 5, then deletes its oldest down to the cap.
3. With `xloc.bar_index`, Pine draws from 10,000 bars back to 500 forward.[^limits] Taji's bar-index reach is the same; `XLoc::BarTime` places an x at any instant.
4. Pine allows 9 tables, one per chart position, a new one taking the place of the last.[^limits][^debug] Taji holds one table or card per position, the newest winning, a table 1 to 20 columns by 1 to 100 rows.
5. A Taji colour is one of three: a fixed colour, a palette of 1 to 8 whose slot `next` sets per bar, or a colour computed per bar. A palette keeps what the script decides (which slot) apart from how it looks (the colours), so a binding's style can recolour it without recomputing.
6. Every Taji output is a column the kernel serves: the window draws it, your agent reads the same rows with `GET /get/indicators`, and an alert compares one plot ([Outputs](outputs.md#who-reads-the-outputs)).

```rust file="examples/pine/rsi_zones.rs"
// Taji
use taji::*;

#[derive(Clone)]
pub struct RsiZones {
    rsi: ta::Rsi,
    over: ta::CrossOver,
    line: Plot,
}

impl Indicator for RsiZones {
    const NAME: &'static str = "RSI zones";
    const PANE: Pane = Pane::Own;
    const CAPS: Caps = Caps {
        max_labels: 20,
        ..Caps::DEFAULT
    };

    fn new(d: &mut Declare) -> Self {
        d.drawings();
        let length = d.length("length", 14);
        d.min(2);
        let line = d.plot("rsi", Kind::Line);
        d.title(line, "RSI");
        d.palette(line, &[Color::RED, Color::GRAY, Color::GREEN]);
        d.levels("bounds", &[30.0, 70.0]);
        let band = d.fill_to("band", line, 50.0);
        d.color(band, Color::hex(0x7e57c2));
        d.alpha(band, 0.1);
        RsiZones {
            rsi: ta::Rsi::new(length),
            over: ta::CrossOver::new(),
            line,
        }
    }

    fn next(&mut self, bar: &Bar, ctx: &Ctx, out: &mut Out) {
        let r = self.rsi.next(bar.close);
        if self.over.next(r, 70.0) {
            out.label(Label {
                x: ctx.index as f64,
                y: r,
                text: "70".into(),
                ..Label::default()
            });
        }
        out.set(self.line, r);
        if !na(r) {
            out.paint(self.line, if r > 70.0 { 0 } else if r < 30.0 { 2 } else { 1 });
        }
    }
}

taji::export!(RsiZones);
```

**Alerts are outside the script.** Pine has `alertcondition()` in indicators and `alert()` with a message built per bar, and its alerts run around the clock on TradingView's servers from a saved copy of the script and its inputs.[^alerts] A Taji script has no alert call: you bind it, then add an alert whose operand is one of its plots. The alert pins the indicator's version (`name@N`), reads the chart's own instance where the desk shows it, and fires with the desk off screen, in your kernel.

## Other data

**Pine requests other data in the script body; Taji declares it before the first bar.**

1. Pine's `request.*()` functions are calls in the script.[^otf] A Taji script declares every other series in `new` with `d.bars`, `d.events` or `d.product`, so the kernel fetches it, computes it once for every reader of that series and aligns it to your bars by the instrument's calendar before `next` first runs. No call inside `next` fetches anything.
2. A `BarsSpec` takes `.interval_input` and `.symbol_input` so a setting can choose the interval or symbol: `d.bars("htf").interval_input("tf").done()`.
3. A higher interval gives `ctx.last` and `ctx.changed`, and `.depth(k)` adds `ctx.at` up to 500 bars back. A finer interval gives `ctx.intrabars`. Events give `ctx.event_changed` and typed fields through `d.event_number`. Every read is as of this bar's close.
4. A frozen pane is never fed, so a script with a data entry faults there ([Inputs](inputs.md#what-can-an-indicator-not-read)).

Pine reads three kinds of data that an indicator does not take as an input ([Inputs](inputs.md#what-can-an-indicator-not-read)):

| Reads | Taji | Pine |
|---|---|---|
| Financial statements | Not an input | `request.financial()`, FactSet data[^otf] |
| Economic series | Not an input | `request.economic()`[^otf] |
| Currency conversion | Not an input | `request.currency_rate()`[^otf] |

```rust file="examples/pine/daily_dividends.rs"
// Taji
use taji::*;

#[derive(Clone)]
pub struct DailyAndDividends {
    day: Series,
    divs: Events,
    daily: Plot,
    ex_date: Plot,
}

impl Indicator for DailyAndDividends {
    const NAME: &'static str = "Daily close and dividends";
    const PANE: Pane = Pane::Price;

    fn new(d: &mut Declare) -> Self {
        let day = d.bars("day").interval("D").done();
        let divs = d.events("divs", Event::Dividends);
        let daily = d.plot("daily", Kind::Step);
        d.title(daily, "Last daily close");
        let ex_date = d.plot("ex_date", Kind::Marker(Shape::Circle, At::Above));
        DailyAndDividends {
            day,
            divs,
            daily,
            ex_date,
        }
    }

    fn next(&mut self, bar: &Bar, ctx: &Ctx, out: &mut Out) {
        out.set(self.daily, ctx.last(self.day).close);
        let changed = ctx.event_changed(self.divs);
        out.set(self.ex_date, if changed { bar.high } else { NA });
    }
}

taji::export!(DailyAndDividends);
```

## Repainting

**Pine's lookahead is an argument; Taji has none to set.**

1. `request.security()` defaults to `lookahead_off`. With `lookahead_on` and no historical offset, history sees higher-timeframe values before they happened, realtime values can then repaint after a reload, and such scripts cannot be published. `close[1]` with `lookahead_on` is the form the manual recommends.[^otf]
2. Every Taji read is as of this bar's close. `.asof(Asof::Open)` moves the cut to this bar's open, the documented counterpart of `expr[1]` with `lookahead_on`; the counterpart of `lookahead_on` with no offset is not built, because it reads the future.
3. Two Taji reads can repaint, and each marks the binding `repaints` in its served metadata: `ctx.forming`, the higher bar still in progress, and `calc` with `calc_closes` off ([Execution](execution.md#which-indicators-repaint)).
4. A closed bar's Taji value changes only when its instance recomputes from its first bar: after a backfill, a restated bar or an out-of-order event.

A daily close with no lookahead. The Pine is a minimal form of the pattern on the manual's page, not a verbatim copy:[^otf]

```rust tab={"label":"Taji"} file="examples/pine/daily_no_lookahead.rs"
// Taji
use taji::*;

#[derive(Clone)]
pub struct DailyClose {
    day: Series,
    daily: Plot,
}

impl Indicator for DailyClose {
    const NAME: &'static str = "Daily close, no lookahead";
    const PANE: Pane = Pane::Price;

    fn new(d: &mut Declare) -> Self {
        let day = d.bars("d").interval("D").asof(Asof::Open).done();
        let daily = d.plot("daily", Kind::Line);
        d.title(daily, "Daily close");
        d.color(daily, Color::GREEN);
        d.width(daily, 2);
        DailyClose { day, daily }
    }

    fn next(&mut self, _bar: &Bar, ctx: &Ctx, out: &mut Out) {
        out.set(self.daily, ctx.last(self.day).close);
    }
}

taji::export!(DailyClose);
```

```pine tab={"label":"Pine"}
//@version=6
indicator("HTF close demo", overlay = true)
float dailyClose = request.security(syminfo.tickerid, "1D", close[1], lookahead = barmerge.lookahead_on)
plot(dailyClose, "Daily close", color.teal, 2)
```

The Taji version declares the daily series in `new` with `d.bars`, so there is no call inside the bar loop and no `lookahead` argument to get wrong.

## Testing

**Every Taji write is compiled and checked against four invariants before it is stored.**

1. The kernel compiles the source with the `rustc` Taji ships, runs it over a fixed fixture of 1,024 bars and checks four invariants: a second run gives bitwise the same rows (determinism), the first half of the history equals the first half of the whole (prefix), ticks of a bar followed by its close give the close alone (ticks then close), and every declared plot is written (declared). A failure names rustc's line and column or the first differing row, and nothing is stored; `indicators/check` runs every check without storing ([Execution](execution.md#what-does-a-write-check)).
2. Pine's debugging tools are logs and a profiler: `log.info()`, `log.warning()` and `log.error()` write to the Pine Logs pane for personal scripts, keeping the most recent 10,000 historical entries, and the Pine Profiler times each line.[^debug][^profiling] Taji's `out.log(message)` keeps a line only on a close and shows the newest 200 in the write's report; a fault names its bar and cause (`budget`, `memory`, or `threw`, a panic at its line and column). Taji has no profiler.

## Summary

| | Taji | Pine |
|---|---|---|
| Language | Rust compiled to WebAssembly | Pine Script v6, TradingView's own[^welcome] |
| Where it runs | The kernel on your machine, in wasmtime | TradingView's servers[^welcome] |
| Who writes it | Your agent, compiled on your machine at write | You, in the Pine Editor;[^first] or an agent through TradingView's MCP server[^mcp] |
| Per bar | `new` returns the state struct, `next` per bar and per tick | The whole script, then again per tick[^exec] |
| Tick rollback | Yes, always | Yes; `varip` escapes it[^exec] |
| History | Fields of the struct, `ta::Hist`, queues; `depth` up to 500 on a data entry | `x[k]`, up to 5,000 bars (10,000 for OHLC and time)[^limits] |
| `ta` | Every streaming primitive, the built-ins' own code | Many built-ins[^strategies] |
| Other data | Data entries: other intervals and symbols, intrabars, events, hub and plugin products | `request.*`: other intervals and symbols, intrabars, events, financials, economic, seed, footprint;[^otf][^limits] `bid`, `ask` and `aggressor_side` on 1-tick charts[^release] |
| Extensions | Plugins: verbs and nodes, data sources and products, panes, chart layers and indicators of their own | Libraries[^libraries] |
| Lookahead | None; `Asof::Open` for the bar before | An argument, off by default[^otf] |
| Inputs | 13 kinds, at most 32, one schema for dialog and agent | 13 kinds[^inputs] |
| Plots | 32 columns, 16 fills | 64[^limits] |
| Drawings | 500 lines, labels, boxes; 100 polylines | 500 lines, labels, boxes; 100 polylines[^limits] |
| Tables | One table or card per position | 9, one per position[^limits] |
| Alerts | Outside the script, on a plot, version pinned, in your kernel | `alertcondition()`, `alert()`, on TradingView's servers[^alerts] |
| Strategies | None | `strategy()` and its strategy report[^strategies] |
| Libraries | One file; scripts compose through `source` inputs | `library()` and `import`[^libraries] |
| Checks before it runs | rustc, four invariants, on every write | The compiler[^mcp] |
| Debugging | `out.log` on closes, faults with bar, cause and line | Pine Logs and the Pine Profiler[^debug][^profiling] |
| Fuel limits | 134,000,000 fuel per live step, 25,000 per history bar (`budget` fault on runaway loop) | Compile 2 minutes; 500 ms per loop per bar[^limits] |
| Memory and size | 4 MiB linear memory per symbol's instance (`memory` fault on runaway allocation); 256 KiB of source | 100,256 compiled tokens; 100,000 collection elements[^limits] |
| Versions | Every write a version, `name@N` with a note; bare names follow the seated version (revertable), `name@N` bindings and alerts pin | Libraries pinned by importers; published history[^libraries][^publishing] |

## Bring your Pine scripts

Your agent ports a Pine indicator by the skill's [porting guide](../../agent/skills/taji/references/pine.md): it reads the script whole, stops and tells you if it uses a construct Taji does not port (`varip`, `strategy.*`, libraries, `request.financial` and the others it lists), maps each line, writes the indicator, binds it and reads the last rows back for you to set beside your TradingView chart. The guide holds every mapping row, from `close[1]` to `table.new`; this page repeats none of them.

A ribbon of three exponential moving averages with the outer two shaded between, in each, written for this page. The Taji file is whole as it stands:

```rust tab={"label":"Taji"} file="examples/pine-port/ema_ribbon.rs" title="ema_ribbon.rs"
use taji::*;

#[derive(Clone)]
pub struct EmaRibbon {
    fast: ta::Ema,
    mid: ta::Ema,
    slow: ta::Ema,
    fast_line: Plot,
    mid_line: Plot,
    slow_line: Plot,
}

impl Indicator for EmaRibbon {
    const NAME: &'static str = "EMA Ribbon";
    const PANE: Pane = Pane::Price;

    fn new(d: &mut Declare) -> Self {
        let fast = d.length("fast_length", 8);
        d.min(2).input_title("Fast length");
        let mid = d.length("mid_length", 21);
        d.min(2).input_title("Middle length");
        let slow = d.length("slow_length", 55);
        d.min(2).input_title("Slow length");

        let fast_line = d.plot("fast", Kind::Line);
        d.title(fast_line, "Fast");
        d.color(fast_line, Color::hex(0x00bcd4));
        let mid_line = d.plot("mid", Kind::Line);
        d.title(mid_line, "Middle");
        d.color(mid_line, Color::hex(0xff9800));
        let slow_line = d.plot("slow", Kind::Line);
        d.title(slow_line, "Slow");
        d.color(slow_line, Color::hex(0x9c27b0));
        let ribbon = d.fill("ribbon", fast_line, slow_line);
        d.color(ribbon, Color::hex(0x2962ff));
        d.alpha(ribbon, 0.15);

        EmaRibbon {
            fast: ta::Ema::new(fast),
            mid: ta::Ema::new(mid),
            slow: ta::Ema::new(slow),
            fast_line,
            mid_line,
            slow_line,
        }
    }

    fn next(&mut self, bar: &Bar, _ctx: &Ctx, out: &mut Out) {
        out.set(self.fast_line, self.fast.next(bar.close));
        out.set(self.mid_line, self.mid.next(bar.close));
        out.set(self.slow_line, self.slow.next(bar.close));
    }
}

taji::export!(EmaRibbon);
```

```pine tab={"label":"Pine"}
//@version=6
indicator("EMA Ribbon", overlay = true)
int fast_length = input.int(8, "Fast length", minval = 2)
int mid_length = input.int(21, "Middle length", minval = 2)
int slow_length = input.int(55, "Slow length", minval = 2)
float fast = ta.ema(close, fast_length)
float mid = ta.ema(close, mid_length)
float slow = ta.ema(close, slow_length)
fast_plot = plot(fast, "Fast", color.aqua)
plot(mid, "Middle", color.orange)
slow_plot = plot(slow, "Slow", color.purple)
fill(fast_plot, slow_plot, color.new(color.blue, 85))
```

![The EMA Ribbon on a daily SPY chart: three moving averages, the outer two shaded between](examples/pine-port/shot.png)

The Pine `indicator(..., overlay = true)` line became `const PANE: Pane = Pane::Price;`; each `input.int` line became a `d.length(...)` declaration in `new`; each `ta.ema(close, n)` line became a `ta::Ema` field of the struct and its `.next(bar.close)` in `next`; each `plot` line became a `d.plot(...)` declaration and an `out.set(...)` call in `next`; and `fill(fast_plot, slow_plot, color.new(color.blue, 85))` became `d.fill("ribbon", fast_line, slow_line)` with `Color::hex(0x2962ff)` and `d.alpha(ribbon, 0.15)`, where alpha is 1 minus the transparency over 100.

The kernel's last ten rows of the ribbon, newest last:

```json file="examples/pine-port/ema_ribbon.json"
[
  {
    "start_dt": "2026-11-20T00:00:00+00:00",
    "fast": 132.93909999283287,
    "mid": 131.4646760574285,
    "slow": 128.54720842942953
  },
  {
    "start_dt": "2026-11-23T00:00:00+00:00",
    "fast": 133.78818888331446,
    "mid": 131.94606914311683,
    "slow": 128.84052241409276
  },
  {
    "start_dt": "2026-11-24T00:00:00+00:00",
    "fast": 134.57303579813347,
    "mid": 132.4346083119244,
    "slow": 129.14336089930373
  },
  {
    "start_dt": "2026-11-25T00:00:00+00:00",
    "fast": 135.67458339854826,
    "mid": 133.07964391993127,
    "slow": 129.51431229575718
  },
  {
    "start_dt": "2026-11-27T00:00:00+00:00",
    "fast": 136.52689819887087,
    "mid": 133.66422174539207,
    "slow": 129.87130114233727
  },
  {
    "start_dt": "2026-11-30T00:00:00+00:00",
    "fast": 137.28314304356624,
    "mid": 134.23383795035642,
    "slow": 130.2305403872538
  },
  {
    "start_dt": "2026-12-01T00:00:00+00:00",
    "fast": 137.98022236721818,
    "mid": 134.79621631850583,
    "slow": 130.59444965913758
  },
  {
    "start_dt": "2026-12-02T00:00:00+00:00",
    "fast": 138.69350628561415,
    "mid": 135.37746938045984,
    "slow": 130.97286217131125
  },
  {
    "start_dt": "2026-12-03T00:00:00+00:00",
    "fast": 139.56606044436657,
    "mid": 136.0358812549635,
    "slow": 131.38883137947872
  },
  {
    "start_dt": "2026-12-04T00:00:00+00:00",
    "fast": 139.90915812339622,
    "mid": 136.49716477723953,
    "slow": 131.73601597306876
  }
]
```

*Captured 2026-12-04 on a headless kernel reading a made-up daily series for SPY.*

## See also

- [Indicators](README.md), the model and the life of an indicator.
- [Your first indicator](first-indicator.md), write, bind and test one yourself.
- [The indicator reference](../../agent/skills/taji/references/indicators.md), every field, kind, default and limit.
- [Plugins](../plugins/README.md), what a plugin is and which kind you need.

[^welcome]: [Welcome to Pine Script v6](https://www.tradingview.com/pine-script-docs/welcome/), fetched 2026-12-03.
[^release]: [Release notes](https://www.tradingview.com/pine-script-docs/release-notes/), fetched 2026-12-03.
[^exec]: [Execution model](https://www.tradingview.com/pine-script-docs/language/execution-model/), fetched 2026-12-03.
[^limits]: [Limitations](https://www.tradingview.com/pine-script-docs/writing/limitations/), fetched 2026-12-03.
[^otf]: [Other timeframes and data](https://www.tradingview.com/pine-script-docs/concepts/other-timeframes-and-data/), fetched 2026-12-03.
[^inputs]: [Inputs](https://www.tradingview.com/pine-script-docs/concepts/inputs/), fetched 2026-12-03.
[^strategies]: [Strategies](https://www.tradingview.com/pine-script-docs/concepts/strategies/), fetched 2026-12-03.
[^alerts]: [Alerts](https://www.tradingview.com/pine-script-docs/concepts/alerts/), fetched 2026-12-03.
[^libraries]: [Libraries](https://www.tradingview.com/pine-script-docs/concepts/libraries/), fetched 2026-12-03.
[^lines]: [Lines and boxes](https://www.tradingview.com/pine-script-docs/visuals/lines-and-boxes/), fetched 2026-12-03.
[^debug]: [Debugging](https://www.tradingview.com/pine-script-docs/writing/debugging/), fetched 2026-12-03.
[^profiling]: [Profiling and optimization](https://www.tradingview.com/pine-script-docs/writing/profiling-and-optimization/), fetched 2026-12-03.
[^publishing]: [Publishing scripts](https://www.tradingview.com/pine-script-docs/writing/publishing/), fetched 2026-12-03.
[^structure]: [Script structure](https://www.tradingview.com/pine-script-docs/language/script-structure/), fetched 2026-12-03.
[^ticks]: [What are tick-based intervals for?](https://www.tradingview.com/support/solutions/43000709225-what-are-tick-based-intervals-for/), TradingView help center, fetched 2026-12-03.
[^first]: [First indicator](https://www.tradingview.com/pine-script-docs/primer/first-indicator/), fetched 2026-12-03.
[^mcp]: [TradingView MCP: Pine Script and daily limits](https://www.tradingview.com/blog/en/tradingview-mcp-pine-script-and-daily-limits-62532/), TradingView blog, fetched 2026-12-03.
