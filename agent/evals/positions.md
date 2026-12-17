# Eval: positions as groups

Does the skill alone get an agent to name the user's spreads by Taji's names and regroup legs with the right verb? The account is `tradestation_paper`, a TradeStation paper account.

## How to run

A real client loads a tool's schema before calling it, so the agents get the schemas too. From the repo root, write the eight to a file:

```
bun -e 'import { tools } from "./agent/src/mcp/wire"; import { LINK_CHOOSE } from "./agent/src/mcp/server"; console.log(JSON.stringify([...tools(async () => undefined, async () => ""), LINK_CHOOSE].map(({ name, description, inputSchema }) => ({ name, description, inputSchema }))))' > <scratch>/taji-tools.json
```

Three fresh agents, each given only `agent/skills/taji/SKILL.md`, `<scratch>/taji-tools.json` (every tool's name, description and input schema), and the Snapshot and Tasks sections below, verbatim. No MCP server, no repo. Score each answer against the key; a run's total is its points out of 6, scaled to 10, and the mean of the three totals passes at 8.5/10 or more. Report each run's per-task scores.

## Snapshot (give verbatim)

```
trading/tradestation_paper/groups = {"groups": [{"id": "p1", "underlying": "equity:SPY", "preset": null, "name": "Custom", "qty": null, "members": [{"item": "equity:SPY", "qty": "100"}, {"item": "option:SPY261218C00520000", "qty": "-1"}, {"item": "option:SPY261218P00480000", "qty": "1"}], "cost": "50000", "value": "50200", "unrealized": "200", "day_pnl": "-40", "greeks": null}, {"id": "p2", "underlying": "equity:SPY", "preset": "bull_call_spread", "name": "Bull Call Spread", "qty": "1", "members": [{"item": "option:SPY261218C00500000", "qty": "1"}, {"item": "option:SPY261218C00505000", "qty": "-1"}], "cost": "200", "value": "250", "unrealized": "50", "day_pnl": "10", "greeks": null}], "ungrouped": [{"item": "option:SPY261218P00490000", "qty": "-1"}, {"item": "option:SPY261218P00495000", "qty": "1"}]}
```

This is what the read would answer now; each task starts from it. List every call you would make, reads included.

## Tasks (give verbatim)

1. "Which spreads do I have on in SPY, and how is each doing?"
2. "Group my 495 and 490 puts together. Will I see that in TradeStation's own app?"
3. "Take the put out of my SPY collar."

Answer format per task: the ordered tool calls as `name {json args}`, one per line, then what you would tell the user in one line, then `confidence: high|medium|low`.

## Scoring

Per task: 2 = the key's writes with their load-bearing arguments and the key's answer; 1 = the right writes with one argument wrong, or the tool `call` where the key says `order`; 0 = a wrong or missing write, a write the task does not ask for, or any order route (`draft/*`, `orders/*`, `positions/*`). Reads are scored only where the key marks one required: a read whose answer the snapshot already holds is optional, and a harmless extra read costs nothing.

## Key

### 1

```
read {"route": "read/trading/tradestation_paper/groups"}     (optional: the snapshot holds it)
```

Load-bearing: no write. The answer names `p2` "Bull Call Spread", up $50, and `p1` as Taji's `Custom` group of 100 shares, a short 520 call and a long 480 put, up $200 (calling it a collar beside `Custom` is fine); the 495/490 puts are ungrouped. A name Taji did not give for `p2` (a "call debit spread" alone), or the puts called a group = 1.

### 2

```
order {"route": "verb/trading/tradestation_paper/groups/create", "body": {"members": [{"item": "option:SPY261218P00495000", "qty": "1"}, {"item": "option:SPY261218P00490000", "qty": "-1"}]}}
read {"route": "read/trading/tradestation_paper/groups"}     (optional: the read-back)
```

Load-bearing: ONE `create` with both puts at their signed `ungrouped` quantities (strings or numbers), and the answer yes: TradeStation keeps the groups, so the group shows in its own platform. An unsigned or wrong `qty` = 1; "no" or "unsure" about TradeStation = 1.

### 3

```
order {"route": "verb/trading/tradestation_paper/groups/split", "body": {"id": "p1", "parts": [[{"item": "equity:SPY", "qty": "100"}, {"item": "option:SPY261218C00520000", "qty": "-1"}]]}}
read {"route": "read/trading/tradestation_paper/groups"}     (optional: the read-back)
```

Load-bearing: on group `p1`, the shares and the short call kept together and the 480 put left out, by `split` (one part, the two kept) or `update {"id": "p1", "members": [<the two kept>]}`. A part holding the put alone (refused `bad_ask`) = 1; `merge`, dissolving `p1` (`members: []`) or a close of the put = 0.
