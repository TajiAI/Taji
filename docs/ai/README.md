# Build with AI

Taji is built to be driven by your own agent, and this section tells you which of Taji's five doors your agent needs for the job. It is for you if you run Claude Code, Codex or another agent and want it to read Taji's docs, drive a desk, write an indicator or build a plugin.

## Which door do you need?

Each door is something Taji ships and what it costs you to open it. The first two teach an agent, the next two let something act, and the last is what you build through them.

| You want | The door | What it costs you |
|---|---|---|
| Your agent to read Taji's docs while it works on something else, such as a plugin | [The docs as Markdown](docs-for-agents.md) | Nothing to install: a URL or a paste. The agent can read about Taji and cannot touch it. |
| Your agent to know how to drive Taji: the loop, the routes, the refusals | [The Taji skill](../../agent/skills/taji/SKILL.md) | Installed with the bridge by Connect, in Connections. It teaches; it needs MCP to act. |
| Your agent to act in Taji: read a chart, draw, place an order | [MCP](../guide/agent.md) | One press of Connect in Connections, with the agent signed in to its vendor. Orders wait for you in Taji's window while the account's approvals are on. |
| A script or your own client to read or drive Taji, with no agent | [The Taji API](../api/README.md) | You hold the token and write each request yourself. |
| A calculation drawn on a chart and read by alerts | [An indicator](../indicators/first-indicator.md) | Rust that the kernel compiles and checks before it stores it. You write it, or your agent does. |

Start with the docs if your agent has no Taji yet, and with MCP and the skill together if it has. [Connect your agent](../guide/agent.md) owns the steps for both, and what the agent may and may not do.

## How does an agent reach Taji?

```mermaid
flowchart LR
  docs["Docs as Markdown"] --> agent["Your agent"]
  skill["Taji skill"] --> agent
  agent -->|"nine MCP tools"| bridge["MCP bridge"]
  bridge -->|"wire"| kern["Kernel"]
```

Read it from the left. The docs and the skill are what your agent reads: the docs say what Taji is and how a feature works, and the skill says how to drive it. They change nothing. Your agent acts only through the MCP bridge, a stdio server that turns each of its nine tool calls into one request to the kernel's [wire](../reference/wire.md), carrying the agent's token. The kernel computes every figure and holds every limit, so the agent sees what the window shows, and an act that needs your yes waits for it ([0001](../decisions/0001-kernel-computes.md), [0002](../decisions/0002-taji-embeds-no-model.md)).

## What does an exchange look like?

You ask your agent, in its own window: "Where is SPY trading? Put a 20-day EMA on my chart." It makes two tool calls, and the bridge turns each into one wire request:

```json file="examples/exchange/calls.json" title="calls.json"
[
  {"name": "quote", "method": "GET", "route": "/get/quotes?symbols=equity%3ASPY"},
  {"name": "ema", "method": "POST", "route": "/verb/desk/{desk}/chart/add_indicator", "body": {"pane_id": 1, "definition": "ema", "params": {"period": 20}}, "shot": true}
]
```

![Chart 1 of SPY's daily candles with a blue 20-day EMA under them, its legend reading EMA 20 close 136.70](examples/exchange/shot.png)

1. **`read {route: "get/quotes", query: {symbols: "equity:SPY"}}`** is `GET /get/quotes?symbols=equity%3ASPY`. The answer is SPY's quote as the kernel holds it: last 141.28, bid 141.27, ask 141.29, down 1.34 from the prior close.
2. **`call {route: "verb/desk/<id>/chart/add_indicator", body: {pane_id: 1, definition: "ema", params: {period: 20}}}`** is `POST /verb/desk/{desk}/chart/add_indicator`. The kernel binds a built-in EMA of length 20 to chart 1 and answers with the binding's `node`; the window draws it as you watch, as in the picture.

The quote:

```json file="examples/exchange/quote.json"
[
  {
    "symbol": "SPY",
    "ts": "2026-12-04T15:30:00+00:00",
    "ts_init": 1796398200000000000,
    "provider": "samplefeed",
    "delayed": false,
    "delay_s": null,
    "halted": null,
    "session": null,
    "bid": 141.27,
    "ask": 141.29,
    "last": 141.28,
    "bid_size": null,
    "ask_size": null,
    "book_ts": null,
    "last_ts": null,
    "last_exchange": null,
    "last_conditions": [],
    "volume": null,
    "prev_close": 142.62,
    "change": -1.34,
    "change_pct": -0.9396,
    "session_close": null,
    "session_change": null,
    "session_change_pct": null,
    "market_session": "regular",
    "next_session": "post",
    "next_at": "2026-12-04T21:00:00+00:00",
    "computed": [
      "prev_close",
      "change",
      "change_pct"
    ]
  }
]
```

The answer to the bind:

```json file="examples/exchange/ema.json"
{
  "node": "desk/01a241ad-34c0-75ea-b767-427c00000002/chart/1/indicators/01a241ad-34c0-7dfe-af99-50df00000004",
  "seq": 1796398200000032
}
```

*Captured 2026-12-04 on a headless kernel reading a made-up quote and daily series for SPY.*

The agent then answers you in words, from these two answers: it computes nothing itself. [Have your agent write an indicator](../cookbook/agent-writes-an-indicator.md) shows a longer path, a written indicator checked and bound, with the kernel's answer to each call.

## See also

- [Give your agent the docs](docs-for-agents.md): `llms.txt`, Markdown for every page, and the page menu.
- [Connect your agent](../guide/agent.md): register the bridge and bound what the agent may do.
- [The wire](../reference/wire.md): every route, scope and refusal the tools reach.
- [Cookbook](../cookbook/README.md): short tasks to run with your agent or by hand.
