# Inputs: what an indicator reads

This page lists everything an indicator's `next` can read, and what declaring each thing gets you. An indicator reads nothing it did not declare. Its definition names every value that reaches `next`: the settings a person or agent tunes, the values the kernel computes per bar, and every other series it reads. Because each one is declared, the kernel can check it before anything runs, key the instance by it, fetch it before the first bar and share it with every other reader.

[Your first indicator](first-indicator.md) showed the shape: `let length = d.length("length", 9);` in `new`, which returns the value the binding set, then `ta::Ema::new(length)` in the struct `new` returns. This page explains what happens inside that one call, and what else an indicator can read.

## What reaches `next`?

```mermaid
flowchart LR
  params["params: the binding's settings"] --> key["the instance key"]
  params --> new["new(d)"]
  new -->|"the struct"| next["next(bar, ctx, out)"]
  bars["the chart's bars"] -->|"bar, source input"| next
  upstream["another indicator's plot"] -->|"source input"| next
  calendar["the instrument's calendar"] -->|"anchor input"| next
  data["data: bars, events, products"] -->|"aligned by the calendar"| next
```

Read it from the left. A binding's params, the values set for this one indicator on this one chart, decide the instance key and reach `new`, where each input's declaration returns its value; the struct `new` returns carries what `next` needs. Everything else reaches `next` alone, one bar at a time, through `ctx`: a source input's value, read from a bar field or another indicator's plot, an anchor input computed from the instrument's calendar, and each declared data entry, lined up with the indicator's bars by that same calendar.

## What does an anchored input look like?

Period open draws, over the price, the value its source had on the first bar of each period. By default that is the open of each month's first bar:

```rust file="examples/inputs/period_open.rs" title="period_open.rs"
use taji::*;

#[derive(Clone)]
pub struct PeriodOpen {
    period: Anchor,
    src: Source,
    start: Plot,
    level: f64,
}

impl Indicator for PeriodOpen {
    const NAME: &'static str = "Period open";
    const PANE: Pane = Pane::Price;

    fn new(d: &mut Declare) -> Self {
        let period = d.anchor("period", "month");
        let src = d.source("src", "open");
        let start = d.plot("start", Kind::Step);
        d.title(start, "Period open");
        PeriodOpen {
            period,
            src,
            start,
            level: NA,
        }
    }

    fn next(&mut self, _bar: &Bar, ctx: &Ctx, out: &mut Out) {
        if ctx.starts(self.period) {
            self.level = ctx.source(self.src);
        }
        out.set(self.start, self.level);
    }
}

taji::export!(PeriodOpen);
```

![Period open over a daily SPY chart: a step line holding each month's first open](examples/inputs/shot.png)

1. **`d.anchor("period", "month")`** declares an anchor and returns its handle. In `next`, `ctx.starts(self.period)` and `ctx.period_start(self.period)` describe the bar being computed.
2. **`d.source("src", "open")`** declares a source. In `next`, `ctx.source(self.src)` is an `f64`: this bar's open, unless the binding names another field or plot.
3. **`d.plot("start", Kind::Step)`** declares one step line, which holds its level until the next value, and `d.title` names it in the legend.
4. **`PeriodOpen`** keeps the two handles and `level` in its fields. `new` reads neither input: a source or an anchor has a value only per bar.
5. **`next`** stores the source's value on the bar where a period starts, and writes the stored level with `out.set` on every bar.

The newest ten rows, from a daily SPY chart:

```json file="examples/inputs/period_open.json"
[
  {
    "start_dt": "2026-11-20T00:00:00+00:00",
    "start": 133.57
  },
  {
    "start_dt": "2026-11-23T00:00:00+00:00",
    "start": 133.57
  },
  {
    "start_dt": "2026-11-24T00:00:00+00:00",
    "start": 133.57
  },
  {
    "start_dt": "2026-11-25T00:00:00+00:00",
    "start": 133.57
  },
  {
    "start_dt": "2026-11-27T00:00:00+00:00",
    "start": 133.57
  },
  {
    "start_dt": "2026-11-30T00:00:00+00:00",
    "start": 133.57
  },
  {
    "start_dt": "2026-12-01T00:00:00+00:00",
    "start": 139.8
  },
  {
    "start_dt": "2026-12-02T00:00:00+00:00",
    "start": 139.8
  },
  {
    "start_dt": "2026-12-03T00:00:00+00:00",
    "start": 139.8
  },
  {
    "start_dt": "2026-12-04T00:00:00+00:00",
    "start": 139.8
  }
]
```

- Each row is keyed by the bar's open time, `start_dt`, with one column per plot: `start`.
- Every November row holds 133.57, the open of November's first bar. On 2026-12-01, December's first bar, `ctx.starts(self.period)` is true, and the level steps to that bar's open, 139.80.
- The legend reads `Period open month open`: the binding took both defaults. Set its `period` param to `week` and it is another instance, stepping on each week's first bar.

*Captured 2026-12-04 on a headless kernel reading a made-up daily series for SPY.*

## What does one setting become?

`d.length("length", 9)` followed by `d.min(2)` names a kind, a default and a bound. The kernel makes three things of that one declaration:

| It becomes | How |
|---|---|
| Part of the instance key | A binding's params are resolved against the inputs (every input present, defaults filled, each value typed and in bounds) into one canonical string that is part of the instance's key. Two bindings of one version with equal params on one series share an instance; a changed value is another instance, computed from the start. |
| The settings dialog | The kernel turns the inputs into a JSON Schema whose `x-order`, `x-group`, `x-inline`, `x-active` and `x-tooltip` keys the window draws as rows. Nobody writes the dialog. |
| The agent's schema | The same schema is the catalog row your agent reads, so the agent and the dialog offer the same choices within the same bounds. |

`new` receives each resolved value as its declaration's return, typed by kind: `i64` from `d.int`, `usize` from `d.length`, `f64`, `bool`, `&'static str` from `d.choice`, `String`, `Color`, and `Option<i64>` and `Option<f64>` from `d.time` and `d.price`, `None` while unset. Keep what `next` needs in a field. A `time` input is UTC seconds, as `bar.time` is, so the two compare as they are; the binding's `params` hold it as UTC milliseconds.

The setters `d.input_title`, `d.group`, `d.inline`, `d.tooltip` and `d.active`, each acting on the input declared last, only shape the dialog's rows. `d.confirm()`, on a `time` or `price` input, has the window ask the person to click the chart for it as the indicator is added. Your agent sets the same input in `add_indicator`'s `params`. Every kind and setter is listed in the reference's [Declaring](../../agent/skills/taji/references/indicators.md#declaring-in-new).

## Why is a source or an anchor a value per bar?

Most inputs are read once. A source and an anchor change with every bar, so the kernel computes them and hands `next` the value for the bar it is on. Neither has a value in `new`, where `d.source` and `d.anchor` return a handle: read it in `next` with `ctx.source(s)`, `ctx.starts(a)` and `ctx.period_start(a)`.

A **source** input is an `f64` per bar. Its setting names a bar field (`open`, `high`, `low`, `close`, `volume`, `hl2`, `hlc3`, `ohlc4` or `hlcc4`) or a plot of another indicator on the same pane, `{binding, plot}`. A plot source makes the other indicator an upstream. The script's instance is keyed by the upstream's key, never its binding id, so identical compositions share one computation. Each pass computes upstreams first, so the value the script reads for a bar already exists when its `next` runs. A pane's sources form a graph, and a cycle is refused (`source: cycle`).

An **anchor** input answers `ctx.starts(a)` and `ctx.period_start(a)` per bar. Its setting is a period: `session`, `week`, `month`, `quarter`, `year`, `decade` or `century`. The built-in VWAP's anchor also takes `earnings`, `dividends` and `splits`; a script's takes a period alone, and restarts on an event where `ctx.event_changed` is true ([another series](#how-does-a-script-read-another-series)).

- `starts` is true on the first bar, and on each bar whose trading day falls in a new period. The kernel decides that from the bar's trading day, so a week whose Monday is a holiday starts on Tuesday's bar.
- `period_start` is the calendar start of the period holding this bar's trading day, as `yyyymmdd`: the day itself for a session, the Monday of a week, the first of a month, quarter or year. It is a calendar date, so it can be a holiday.

A script never computes a boundary from timestamps: holidays, daylight-saving shifts and short sessions make a fixed duration wrong.

The `time` anchor is different: `d.anchor("anchor", "time")` followed by `d.at("start")` names a `time` input, and its one period runs from the first bar opening at or after that instant, never reset. Before that bar `starts` is false and `period_start` NaN; from it, `period_start` is that bar's `bar.time`.

## How does a script read another series?

`new` declares every other series the script reads, and keeps the handle each returns:

```rust
let htf = d.bars("htf").interval("1h").done();
let ltf = d.bars("ltf").interval("1m").done();
let divs = d.events("divs", Event::Dividends);
let amount = d.event_number(divs, "amount");
```

Because each entry is declared, it is known before the first bar. The kernel fetches it, computes it as an instance of its own that every reader of that series shares, and aligns it to the indicator's bars by the instrument's calendar. Which higher bar a bar's close completes, and which finer bars lie inside a bar, come from the calendar, never from an open plus a fixed duration, for the same holidays and short sessions.

| Entry | `next` reads |
|---|---|
| A higher interval, `d.bars("htf").interval("1h").done()` | `ctx.last(htf)`, the newest bar of that series closed by this bar's close, and `ctx.changed(htf)`, true when it is a different bar than on the bar before. `.depth(k)` adds `ctx.at(htf, i)`, the i-th closed bar before it. Its fields are na until one closes. |
| A lower interval, `d.bars("ltf").interval("1m").done()` | `ctx.intrabars(ltf)`, the finer bars inside this bar, oldest first; on a forming bar, those closed so far and the one forming. |
| Events, `d.events("divs", Event::Dividends)` | `ctx.event(amount)`, a field of the newest dividend, split or earnings report knowable by this bar's close, `ctx.event_date(divs)` and `ctx.event_changed(divs)`. |
| A product, `d.product("levels", "taji-gex.levels").word("lens", "vanna").done()` | `ctx.product_changed(p)`, `ctx.rows(p)`, and each column's `ctx.number(c)` (newest row knowable by this bar's close) and `ctx.number_at(c, i)` (rows knowable inside this bar); `d.number`, `d.boolean` and `d.list` declare the columns. |

`d.product` also reads the hub's `trades`, `quotes`, `index_daily`, `statistics`, `imbalance`, `status` and `option_flow`, one row an instant of the chart's symbol or another's. For `let flow = d.product("flow", "option_flow").done();` with columns `side = d.number(flow, "side")`, `premium = d.number(flow, "premium")` and `call = d.boolean(flow, "call")`, a bar's net premium bought (calls less puts) loops `for i in 0..ctx.rows(flow)`: if `ctx.number_at(side, i)` and `ctx.number_at(premium, i)` are both not na, add their product, signed by `ctx.boolean_at(call, i)`; a row whose `side` or `premium` is unknown reads na and adds nothing. A read serves what the hub holds: `option_flow` is served by Massive, and Databento's is metered, so a script's read never buys it. With `.word("tape", "1s")` a `trades` or `quotes` read is the recorder's tape, a row a recorded second: `quotes` keeps its columns, and `trades` serves each second's `open`, `high`, `low`, `close`, `volume`, `buy_volume`, `sell_volume` and `trades` in place of each print's.

An underlying's option statistics are `statistics` rows, one figure a row, and `stat` keeps one of them: `d.product("rank", "statistics").word("stat", "iv_rank").done()` and `d.product("pc", "statistics").word("stat", "put_call_volume").done()` read IV rank and the put/call volume ratio through each one's `price` column, `ctx.number(c)`. Each figure comes from the best-ranked linked provider stating or deriving it, and its row's `provider` names that provider. A daily row is knowable after its session's close. Where the provider does not state a figure, Taji derives it from that provider's own figures alone, and the row's `computed` names `price`: the ratio from the day's put and call volume (`put_call_oi` from open interest), and IV rank as where the day's `iv` sits between the provider's 52-week IV low and high, else between the lowest and highest of its daily `iv` over the past 252 sessions (`iv_percentile` is the share of those sessions below the day's). With under 252 sessions of `iv` there is no row. A plugin script that reads a product declares it in its `[[kernel.indicators]]` row's `needs` ([the manifest reference](../plugins/manifest.md#needs)), with the figures it reads as `fields` (`fields = ["iv_rank"]`), and the Indicators list says whether your providers serve it.

`stat` is one of `open`, `high`, `low`, `close`, `settlement`, `open_interest`, `cleared_volume`, `auction_open`, `auction_close`, `indicative`, `luld_upper`, `luld_lower`, `hv`, `iv`, `fee_rate`, `short_interest`, `short_volume`, `high_52w`, `low_52w`, `vwap`, `high_limit`, `low_limit`, `call_volume`, `put_volume`, `call_oi`, `put_oi`, `put_call_volume`, `put_call_oi`, `iv_rank`, `iv_percentile`, `iv_high_52w`, `iv_low_52w` and `implied_move` (read with `after`, a `YYYY-MM-DD` date: the at-the-money straddle on the first expiry after it over the spot, a fraction); any other word is refused at write, naming this list.

A script reads a row's numeric and boolean columns and its number lists, never a string: a number, a decimal and an instant (UTC seconds) an `f64`, a date `yyyymmdd`, an unknown cell NaN. Of the two products above:

| Product | A script reads | Not served (strings) |
|---|---|---|
| `statistics` | `price` (the figure), `quantity`, `ts_event`, `ts_init`, `ts_ref` | `stat`, `update_action`, `provider`, `computed` |
| `option_flow` | `call` (true for a call), `expiry`, `strike`, `price`, `size`, `bid`, `ask`, `side` (1 bought, -1 sold), `multiplier`, `premium`, `delayed`, `ts_event`, `ts_init`, `ts_utc` | `symbol`, `contract`, `side_by`, `exchange`, `conditions` |

The refusals at write: `chains` and `depth` are snapshots, many rows an instant, and `d.product` reads one row an instant; a product with no knowable or time column, a word the product does not declare, a value out of its range, and a product that is not one of a plugin's or the hub's `trades`, `option_flow`, `quotes`, `index_daily`, `statistics`, `imbalance` and `status`. `ctx.rows(p)` and the `_at(c, i)` reads hold the newest 4,096 rows that became knowable inside a bar when more did.

`.symbol("equity:QQQ")` on a `BarsSpec` or `ProductSpec` reads another instrument; without it, an entry reads the chart's. `.interval_input("<input>")` or `.symbol_input("<input>")` on a `BarsSpec` (and `.symbol_input` or `.word_input(key, "<input>")` on a `ProductSpec`) names an input whose value the entry takes, so an interval, symbol or word can be a setting.

## What do `bar` and `ctx` hold?

| Field | Holds |
|---|---|
| `bar.open`, `high`, `low`, `close`, `volume` | The bar's prices and volume |
| `bar.hl2()`, `hlc3()`, `ohlc4()` | The derived prices |
| `bar.time` | UTC seconds of the bar's open, an `i64` |
| `bar.date`, `bar.phase` | `date`, the trading day as `yyyymmdd`, and `phase`: 0 premarket, 1 regular, 2 postmarket, -1 where it is unknown, as on a bar that spans two phases |
| `ctx.index`, `ctx.first` | The bar's position from 0, and whether it is the first |
| `ctx.closed` | False on a tick of the forming bar |
| `ctx.live` | False while history is computed |
| `ctx.last` | True on history's last bar and on every live bar |
| `ctx.syminfo()` | The chart symbol's ticker, type, currency, tick size, point value, timezone and session word, `None` or na where Taji holds none |

How ticks and closes reach `next` is [How an indicator executes](execution.md).

## Why can no read see the future?

Every read is as of this bar's close. `ctx.last(s)` has closed by then, and an event is served only once it is knowable. A dividend or split is served from the first bar of its ex date, because it is announced ahead and trades ex at that date's open. An earnings report is served only once it is out: from 09:30 New York on its report date when it came before the open, else from the next session.

Two reads move that cut, each on purpose:

- **`.asof(Asof::Open)`** on a `BarsSpec` or `ProductSpec` moves it earlier. `ctx.last(s)` becomes the bar closed by this bar's open. It differs from the default on one chart bar per higher bar: the one whose close completes it.
- **`ctx.forming(s)`** reads the higher bar in progress as of this bar's close, the chart's bars since its open folded together. That bar has not closed, so reading it marks the binding `repaints` in its served metadata. It exists only where the chart's bars nest in the higher interval by the calendar (5m in 1h, not 7m in 1h; a regular-hours chart in `D`, not an extended-hours one); elsewhere reading it panics, naming the entry.

Finer bars exist only where they nest, too. `ctx.intrabars(s)` exists only where the finer interval tiles the bar on one calendar (1m or 5m in 1h, not 2m in 5m); elsewhere the binding faults. A finer entry serves only `ctx.intrabars`, and any other entry everything but `ctx.intrabars`: the wrong read panics, naming the entry.

## Which settings does every indicator take?

Every indicator, built-in or custom, takes `calc`, `calc_closes`, `offset`, `origin` and `style` in its binding's params. They belong to the binding, not the definition: the kernel splits them off before resolving the inputs, and the catalog's schema lists them after your inputs. `calc` and `origin` decide what is computed ([How an indicator executes](execution.md)); `offset` and `style` only how outputs are drawn ([Outputs](outputs.md)). A built-in that reads a source also takes `source` this way; a script declares its own with `d.source`.

That is why the five names are reserved: an input named `calc`, `calc_closes`, `offset`, `origin` or `style` is refused, as is a plot or fill named `colors`.

## When does Taji check an input?

Twice, so a bad value never reaches `next`:

- **At write**, against the declaration. A write refuses, naming the input, a malformed default, an `active` naming a missing or non-`bool` input, a `confirm` on another kind, a `time` or `price` with neither a default nor `confirm`, an anchor's `at` naming no `time` input, and an `inline` row split by another input.
- **At bind**, against the binding's params. An unknown input, a wrong type or a value out of bounds is refused naming it, and so is a `confirm` input left unset.

Input, data, plot and fill names share one namespace: no two may be equal.

## What can an indicator not read?

- **Anything undeclared.** No call in a script fetches a series, an event or another indicator's values; a data entry declared in `new` or a `source` input is the only way in.
- **Data on a frozen pane.** A frozen pane is never fed, so a script with a data entry there faults `data needs a live chart`.
- **What is not served.** Financial and economic series, currency conversion and non-standard bars are not inputs.

The limits a write enforces:

| Limit | Value |
|---|---|
| Inputs | 32 at most |
| Data entries (`d.bars`, `d.events`, `d.product`) | 8 at most |
| An input, data, plot or fill name | `[a-z_][a-z0-9_]{0,63}` |
| A `title`, `group` or `inline` id | 1 to 64 characters |
| A `tooltip` | 1 to 1024 characters |
| `depth` | 1 to 500 closed bars |
| Intrabars | The newest 200,000, each bar's served whole or not at all: before that window a bar reads an empty `ctx.intrabars`, never a partial one |

The faults a binding carries for its data entries (an interval that is malformed, does not nest, or trades on another calendar) are listed in the reference's [Inputs from the kernel](../../agent/skills/taji/references/indicators.md#inputs-from-the-kernel); where faults surface is [How an indicator executes](execution.md).

## See also

- [Your first indicator](first-indicator.md): write, bind and test one.
- [How an indicator executes](execution.md): ticks, closes, recomputes and faults.
- [Outputs](outputs.md): plots, colour, drawings and what the window draws.
- [Indicator reference](../../agent/skills/taji/references/indicators.md): every input kind, setter and data word.
- [`substrate/taji-sdk/src/lib.rs`](../../substrate/taji-sdk/src/lib.rs): every item in `taji`.
