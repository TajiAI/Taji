# Have your agent write an indicator

You ask your agent for an indicator in one sentence, and it writes the source, has the kernel check it, binds it under your chart and reads its values back, in three tool calls you can follow one by one.

You need your agent [connected to Taji over MCP](../guide/agent.md) and a daily `equity:SPY` chart, the chart a new desk opens with.

You type:

> Add an indicator under my SPY chart that shows how far each close is above or below its 20-day average, in percent, then read me its values from November 18 to December 2.

Once it has your desk's id, your agent makes three tool calls. `calls.json` lists the wire request each one makes, in order; `{desk}` stands for your desk's id, which the agent reads off `read/desks`, and `{bind.node | split("/") | last}` for the binding's id, the end of the bind answer's `node`:

```json file="examples/agent-writes-an-indicator/calls.json" title="calls.json"
[
  {"name": "write", "method": "POST", "route": "/verb/desk/{desk}/indicators/write", "body": {"name": "stretch", "source": {"$file": "stretch.rs"}}},
  {"name": "bind", "method": "POST", "route": "/verb/desk/{desk}/chart/1/add_indicator", "body": {"pane_id": 1, "definition": "stretch", "params": {}}},
  {"name": "rows", "method": "GET", "route": "/get/indicators?chart=desk/{desk}/chart/1&binding={bind.node | split(\"/\") | last}&from=2026-11-18T00%3A00%3A00Z&to=2026-12-02T00%3A00%3A00Z", "until": "length >= 1", "shot": true}
]
```

The source it writes:

```rust file="examples/agent-writes-an-indicator/stretch.rs" title="stretch.rs"
use taji::*;

#[derive(Clone)]
pub struct Stretch {
    avg: ta::Sma,
    stretch: Plot,
}

impl Indicator for Stretch {
    const NAME: &'static str = "Stretch";
    const PANE: Pane = Pane::Own;

    fn new(d: &mut Declare) -> Self {
        let length = d.length("length", 20);
        d.min(2);
        let stretch = d.plot("stretch", Kind::Columns);
        d.title(stretch, "Stretch %");
        Stretch {
            avg: ta::Sma::new(length),
            stretch,
        }
    }

    fn next(&mut self, bar: &Bar, _ctx: &Ctx, out: &mut Out) {
        out.set(self.stretch, (bar.close / self.avg.next(bar.close) - 1.0) * 100.0);
    }
}

taji::export!(Stretch);
```

![A daily SPY chart with a Stretch 20 pane under it: blue columns above zero where the close is over its 20-day average and below zero where it is under, highest in early December](examples/agent-writes-an-indicator/shot.png)

Each tool call is one request to the [wire](../reference/wire.md#the-mcp-tools). The bridge adds the leading `/`, URL-encodes a `query` and sends every request with the agent token.

1. **`call {route: "verb/desk/<id>/indicators/write", body: {name: "stretch", source: "<the source above>"}}`** is `POST /verb/desk/{desk}/indicators/write`. `call` sends a route whose effect is `write`. The kernel compiles the source, runs it over its own fixture bars, checks it and stores it as the desk's next version; the answer is the check report.
2. **`call {route: "verb/desk/<id>/chart/1/add_indicator", body: {pane_id: 1, definition: "stretch", params: {}}}`** is `POST /verb/desk/{desk}/chart/1/add_indicator`. It binds the indicator to chart 1; `params: {}` takes the defaults, so the legend reads `Stretch 20`. The answer's `node` ends in the binding's id.
3. **`read {route: "get/indicators", query: {chart: "desk/<id>/chart/1", binding: "<the binding's id>", from: "2026-11-18T00:00:00Z", to: "2026-12-02T00:00:00Z"}}`** is `GET /get/indicators` with that query. `from` and `to` bound the rows to the span you asked for, both ends included.

The source is the smallest that does what you asked. **`NAME` and `PANE`** name it and draw it in a pane under the chart. **`d.length("length", 20)`** makes the 20 a setting, `length`. **`new`** builds a 20-bar simple moving average once, a field of `Stretch`, and **`next`** sets `stretch` to each close's distance from it in percent.

The answer to the write, the check report:

```json file="examples/agent-writes-an-indicator/write.json"
{
  "definition": "stretch@1",
  "expected_changed": [],
  "report": {
    "bars": 1024,
    "ms": 0.0,
    "plots": [
      {
        "name": "stretch",
        "na": 19,
        "first": 1705671900,
        "min": -1.961082318849383,
        "max": 1.607397375615638,
        "last": 0.2144485349478531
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

- `definition` is `stretch@1`, the first stored version. A binding that names `stretch` follows the seated version (the newest unless reverted, or the next write).
- `fault` is `null` and each invariant holds, so the kernel stored it. A source that fails is refused with this report and nothing is stored; your agent fixes the source and writes again.
- The report covers the kernel's fixture of 1,024 synthetic bars, not your chart: `na` is 19 because the average needs 20 bars before its first value.

The answer to the bind:

```json file="examples/agent-writes-an-indicator/bind.json"
{
  "node": "desk/01a241ad-34c0-75ea-b767-427c00000002/chart/1/indicators/01a241ad-34c0-7dfe-af99-50df00000004",
  "seq": 1796398200000033
}
```

The wire answers the read in Arrow IPC; the bridge hands your agent these rows, with each plot's look beside them:

```json file="examples/agent-writes-an-indicator/rows.json"
[
  {
    "start_dt": "2026-11-18T00:00:00+00:00",
    "stretch": 0.7017196321495778
  },
  {
    "start_dt": "2026-11-19T00:00:00+00:00",
    "stretch": 2.1241364642793137
  },
  {
    "start_dt": "2026-11-20T00:00:00+00:00",
    "stretch": 2.4932425781930334
  },
  {
    "start_dt": "2026-11-23T00:00:00+00:00",
    "stretch": 3.2653631390374915
  },
  {
    "start_dt": "2026-11-24T00:00:00+00:00",
    "stretch": 3.4371068945517003
  },
  {
    "start_dt": "2026-11-25T00:00:00+00:00",
    "stretch": 4.820322506732988
  },
  {
    "start_dt": "2026-11-27T00:00:00+00:00",
    "stretch": 4.537109887227908
  },
  {
    "start_dt": "2026-11-30T00:00:00+00:00",
    "stretch": 4.608046887848927
  },
  {
    "start_dt": "2026-12-01T00:00:00+00:00",
    "stretch": 4.684797518935979
  },
  {
    "start_dt": "2026-12-02T00:00:00+00:00",
    "stretch": 5.011453901764207
  }
]
```

*Captured 2026-12-04 on a headless kernel reading a made-up daily series for SPY.*

- Each row is one daily bar, keyed by its open time, `start_dt`, with one column per plot.
- `stretch` is the close's distance from its 20-day average, in percent. It is positive on every row, rising from 0.70% on 2026-11-18 to 5.01% on 2026-12-02, the last bar you asked for, as the close climbs away from its average.
- The 2026-11-26 holiday has no bar, so it has no row.

## Change it

Bind it with a 50-day average, without writing the source again:

```diff
-  {"name": "bind", "method": "POST", "route": "/verb/desk/{desk}/chart/1/add_indicator", "body": {"pane_id": 1, "definition": "stretch", "params": {}}},
+  {"name": "bind", "method": "POST", "route": "/verb/desk/{desk}/chart/1/add_indicator", "body": {"pane_id": 1, "definition": "stretch", "params": {"length": 50}}},
```

Ask for an exponential average instead; the agent's next write is `stretch@2`, and the binding follows it:

```diff
-    avg: ta::Sma,
+    avg: ta::Ema,
@@
-            avg: ta::Sma::new(length),
+            avg: ta::Ema::new(length),
```

Pin the binding to the first version, so a later write does not change what the chart draws:

```diff
-  {"name": "bind", "method": "POST", "route": "/verb/desk/{desk}/chart/1/add_indicator", "body": {"pane_id": 1, "definition": "stretch", "params": {}}},
+  {"name": "bind", "method": "POST", "route": "/verb/desk/{desk}/chart/1/add_indicator", "body": {"pane_id": 1, "definition": "stretch@1", "params": {}}},
```

## Next

- [Connect your agent](../guide/agent.md): register the bridge and see what your agent may do without you.
- [Your first indicator](../indicators/first-indicator.md): the same write, bind and read, sent yourself, with a refused source.
- [Indicator reference](../../agent/skills/taji/references/indicators.md): what your agent reads to write one, every field, limit and refusal.
