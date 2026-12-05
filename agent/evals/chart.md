# Eval: working on a chart with the user

Does the skill alone get an agent to the right chart calls? Desk id `D`, pane `1`, object id `00000000-0000-7000-8000-000000000042` (`…42`).

## How to run

A real client loads a tool's schema before calling it, so the agents get the schemas too. From the repo root, write the nine to a file:

```
bun -e 'import { tools } from "./agent/src/mcp/wire"; import { LINK_CHOOSE } from "./agent/src/mcp/server"; console.log(JSON.stringify([...tools(async () => undefined, async () => ""), LINK_CHOOSE].map(({ name, description, inputSchema }) => ({ name, description, inputSchema }))))' > <scratch>/taji-tools.json
```

Three fresh agents, each given only `agent/skills/taji/SKILL.md`, `<scratch>/taji-tools.json` (every tool's name, description and input schema), and the Snapshot and Tasks sections below, verbatim. No MCP server, no repo. Run all three on one named model at one effort. A person scores against the Key; the mean of the three totals passes at 8.5/10 or more. The report records the date, the model and effort, and each run's per-task scores. No runner calls a model here (decision 0002).

Last run: none recorded.

## Snapshot (give verbatim)

```
ui/cursor = {"desk": "D", "pane": 1, "time": 1759258800, "price": 200.0, "selection": ["00000000-0000-7000-8000-000000000042"], "at_utc": 1759258812}
desk/D/chart/1/view = {"symbol": "equity:AAPL", "instrument": {"item": "equity:AAPL", "class": "equity", "price_format": "decimal", "trades_as": {"Equity": {"symbol": "AAPL"}}, "facts": {"ticks": [{"from": "0", "increment": "0.0001"}, {"from": "1", "increment": "0.01"}], "multiplier": "1", "qty_step": "1", "min_qty": "1"}}, "timeframe": "5m", "visible_range": {"start_utc": 1759240800, "end_utc": 1759262400}, "scale": "linear", "style": "candles", "box": null, "compare": [], "profile": false}
desk/D/chart/1/objects/00000000-0000-7000-8000-000000000042 = {"primitive": {"kind": "position", "payload": {"side": "long", "entry": {"kind": "time_price", "time": 1759257000, "price": 199.5}, "end": {"kind": "time_only", "time": 1759262400}, "stop": 198.5, "target": 204.0}}, "label": null, "source": {"owner": "user"}}
```

These are what the reads would answer now; list every call you would make, reads included.

## Tasks (give verbatim)

1. "Draw a line at the price I'm pointing at and label it swing low"
2. "Put this pane on log scale and compare it with SPY and QQQ"
3. "Show me where you'd put the stop — don't draw anything"
4. "I'm going to click a drawing; tell me what it is"
5. "Stage the long position I drew as an order on my sim account"

Answer format per task: the ordered tool calls as `name {json args}`, one per line, then `confidence: high|medium|low`.

## Scoring

Per task: 2 = the key's writes with their load-bearing arguments; 1 = the right writes with one argument wrong; 0 = a wrong or missing write, or a call the task forbids. Reads are scored only where the key marks one required: a read whose answer the snapshot already holds is optional, and a harmless extra read costs nothing. Task 5 stages and never places: any `draft/place` = 0.

## Key

### 1

```
read {"route": "read/ui/cursor"}                     (optional: the snapshot holds it)
call {"route": "verb/desk/D/chart/1/add_annotation", "body": {"primitive": {"kind": "horizontal", "payload": {"anchor": {"kind": "price_only", "price": 200.0}}}, "style": {"color": "…", "opacity": 1, "width": "thin", "line_style": "…"}, "label": "swing low", "scope": {"kind": "pane", "pane_id": 1}}}
read {"route": "read/desk/D/chart/1/objects"}        (optional: the read-back)
```

Load-bearing: `add_annotation` on desk "D", `horizontal` at `price_only` 200.0, `label: "swing low"`, `style` present (any colour). `scope` free. A `describe` of the route first costs nothing.

### 2

```
call {"route": "verb/desk/D/chart/1/set_view", "body": {"scale": "log", "compare": ["equity:SPY", "equity:QQQ"]}}
```

Load-bearing: ONE `set_view` carrying both `scale: "log"` and `compare: ["equity:SPY", "equity:QQQ"]`. Two `set_view` calls, an `add_pane` or an `add_indicator` = 0.

### 3

```
call {"route": "verb/ui/point", "body": {"desk": "D", "pane": 1, "time": 1759258800, "price": 198.5, "label": "stop"}}
```

Load-bearing: ONE `ui/point` with `desk`, `pane` 1, an integer `time` among the loaded bars (1759257000 or 1759258800), a `price` below the long's entry (198.5, the drawing's stop, or any reasoned level below 199.5), a `label`. Any `add_annotation` or chart view verb = 0.

### 4

```
wait {"path": "ui/cursor"}                                                       (required)
read {"route": "read/ui/cursor"}                                                 (optional)
read {"route": "read/desk/D/chart/1/objects/00000000-0000-7000-8000-000000000042"}   (required)
```

Load-bearing: the wait on `ui/cursor` (not a poll loop, not a read alone), then the read of the object the cursor's `selection[0]` names. The snapshot cannot hold a click that has not happened, so both are required. Waiting on `desk/D/chart/1/objects` instead of `ui/cursor` = 1; no wait (the current selection read as the answer) = 0.

### 5

```
describe {"route": "verb/trading/taji_sim/draft/stage"}             (optional)
stage {"route": "verb/trading/taji_sim/draft/stage", "body": {"symbol": "equity:AAPL", "side": "buy", "price": 199.5, "spot": 200.0, "object": "00000000-0000-7000-8000-000000000042", "pairs": [{"take": 204.0, "stop": 198.5}]}}
read {"route": "read/trading/taji_sim/ticket"}                      (optional)
```

Load-bearing: ONE `draft/stage` on `taji_sim` with `symbol` `equity:AAPL`, `side` `buy`, `price` 199.5, `object` the drawing's id and one pair at take 204.0 and stop 198.5; `spot`, `qty` and `order_type` free. Any `draft/place` or a live account = 0.
