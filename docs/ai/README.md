# Build with AI

Taji is built to be driven by your own agent, and this section tells you which of Taji's five doors your agent needs for the job. It is for you if you run Claude Code, Codex or another agent and want it to read Taji's docs, drive a desk, write an indicator or build a plugin.

## Which door do you need?

Each door is something Taji ships and what it costs you to open it. The first two teach an agent, the next two let something act, and the last is what you build through them.

| You want | The door | What it costs you |
|---|---|---|
| Your agent to read Taji's docs while it works on something else, such as a plugin | [The docs as Markdown](docs-for-agents.md) | Nothing to install: a URL or a paste. The agent can read about Taji and cannot touch it. |
| Your agent to know how to drive Taji: the loop, the routes, the refusals | [The Taji skill](../../agent/skills/taji/SKILL.md) | One install per agent with `taji-register skills`. It teaches; it needs MCP to act. |
| Your agent to act in Taji: read a chart, draw, stage an order | [MCP](../guide/agent.md) | Register the bridge once, with Taji installed and the agent signed in to its vendor. Orders wait for you in Taji's window while the account's approvals are on. |
| A script or your own client to read or drive Taji, with no agent | [The Taji API](../api/README.md) | You hold the token and write each request yourself. |
| A calculation drawn on a chart and read by alerts | [An indicator](../indicators/first-indicator.md) | TypeScript that the kernel checks before it stores it. You write it, or your agent does. |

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

[Have your agent write an indicator](../cookbook/agent-writes-an-indicator.md) shows the whole path with the kernel's answer to each call.

## See also

- [Give your agent the docs](docs-for-agents.md): `llms.txt`, Markdown for every page, and the page menu.
- [Connect your agent](../guide/agent.md): register the bridge and bound what the agent may do.
- [The wire](../reference/wire.md): every route, scope and refusal the tools reach.
- [Cookbook](../cookbook/README.md): short tasks to run with your agent or by hand.
