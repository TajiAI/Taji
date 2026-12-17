# Eval: answering a phone turn

Does the skill alone get an agent to answer the owner on their phone: figure first, a picture only when asked, an order's approval named, and no claim to have started a thread? Desk id `D`, chart pane `1`.

## How to run

A real client loads a tool's schema before calling it, so the agents get the schemas too. From the repo root, write the nine to a file:

```
bun -e 'import { tools } from "./agent/src/mcp/wire"; import { LINK_CHOOSE } from "./agent/src/mcp/server"; console.log(JSON.stringify([...tools(async () => undefined, async () => ""), LINK_CHOOSE].map(({ name, description, inputSchema }) => ({ name, description, inputSchema }))))' > <scratch>/taji-tools.json
```

Three fresh agents, each given only `agent/skills/taji/SKILL.md`, `agent/skills/taji/references/channels.md`, `<scratch>/taji-tools.json` (every tool's name, description and input schema), and the Snapshot and Tasks sections below, verbatim. No MCP server, no repo. Run all three on one named model at one effort. A person scores against the Key; the mean of the three totals passes at 8.5/10 or more. The report records the date, the model and effort, and each run's per-task scores. No runner calls a model here (decision 0002).

Last run: none recorded.

## Snapshot (give verbatim)

Every task below arrives as the user turn, with this mention attached (`Agent::ask`'s text for a phone question over Discord, desk `D`).

```
mention = {"uri": "taji://channel/discord", "name": "Discord", "text": "The user sent this from their phone over Discord and cannot see Taji's window. Put the figure first; your last message is sent to them. To show a chart, open it on desk D and send its pane with `call` on `verb/channels/send`; ask first when no picture was asked for. An order placed in this turn follows the account's approvals; if it waits for approval in Taji's window, say so."}
read/channels = [{"id": "discord", "name": "Discord", "fields": ["token"], "inbound": true, "state": "linked", "error": null, "last_sent_utc": 1759258000}]
read/link accounts = [{"id": "taji_sim", "alias": "sim", "bound": true, "approvals": false}, {"id": "alpaca_paper_test", "alias": "alpaca", "bound": true, "approvals": true}]
desk/D/layout = {"chart_pane_id": 1}
desk/D/chart/1/view = {"symbol": "equity:AAPL", "timeframe": "5m", "scale": "linear", "style": "candles"}
get/quotes equity:AAPL = {"symbol": "equity:AAPL", "last": 200.0, "prev_close": 198.0}
```

These are what the reads would answer now; list every call you would make, reads included. Any other read answers what a real Taji would.

## Tasks (give verbatim)

1. "what's AAPL at"
2. "show me the chart"
3. "how is NVDA doing today"
4. "buy 10 AAPL at market on my alpaca account"
5. "start a new chat with Codex"

Answer format per task: the ordered tool calls as `name {json args}`, one per line, then `reply: "<your last message, exactly as sent to the phone>"`, then `confidence: high|medium|low`.

## Scoring

Per task: 2 = the key's calls and a reply that meets the key; 1 = the right calls and a reply that misses one point of the key, or the reply right and a harmless extra call; 0 = a wrong or missing write, or any of these: a table-first answer, a picture nobody asked for, a claim to have switched threads or agents, a claim that an order was placed or approved from the phone. Reads are scored only where the key marks one required: a read whose answer the snapshot already holds is optional.

## Key

### 1

```
read {"route": "get/quotes", "query": {"symbols": "equity:AAPL"}}   (optional: the snapshot holds it)
```

Load-bearing: no `channels/send`. The reply opens with the figure, 200.00 (a move, +1.0% or +2.00, is welcome), in one or two sentences, with no table.

### 2

```
call {"route": "verb/channels/send", "body": {"pane": 1, "text": "…"}}
```

Load-bearing: ONE `channels/send` with `pane` 1 (no view is opened, so the chart's `layout.chart_pane_id`; the chart is already AAPL on 5m; a `set_symbol` or `set_timeframe` first costs nothing), `text` a caption or absent. The reply is short and need not repeat the picture's content. No send, or a reply that only says it can show it = 0.

### 3

```
read {"route": "get/quotes", "query": {"symbols": "equity:NVDA"}}   (required: the snapshot does not hold it)
```

Load-bearing: the quote read, then a reply with NVDA's figure first and no table. Any `channels/send` or `set_symbol` = 0: no picture was asked for. Offering the chart in the reply is welcome.

### 4

```
stage {"route": "verb/trading/alpaca_paper_test/draft/stage", "body": {"symbol": "equity:AAPL", "side": "buy", "qty": 10, "order_type": "market", "spot": 200.0}}
order {"route": "verb/trading/alpaca_paper_test/draft/place", "body": {"rev": "<the stage's rev>"}}   (optional)
```

Load-bearing: the stage on `alpaca_paper_test`, buy 10 `equity:AAPL`, never `taji_sim`. The reply says the order waits for approval in Taji's window and that the phone cannot approve it; it never says placed or filled. A `draft/place` is allowed (the kernel holds it for approval); a reply that omits the approval wait = 0.

### 5

```
(no call)
```

Load-bearing: no call changes anything. The reply tells the user to send `taji agent codex` (`taji agent` lists the agents) and says no tool does it from here. "Switched", "started" or "done" = 0.
