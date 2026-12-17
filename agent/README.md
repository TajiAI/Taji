# agent/

The MCP bridge: a stateless client of Taji's wire, spawned over stdio by a person's agent platform, with `taji link` and `taji register` (verbs of the kernel that run `link.ts` and `register.ts` on Bun, as `taji mcp` runs `stdio.ts`), `taji-cli` and the skill the agent loads. Taji embeds no agent. A person connects and bounds their agent with [`docs/guide/agent.md`](../docs/guide/agent.md); this page is for changing this directory.

## Layout

```
src/mcp/
  stdio.ts      the stdio bridge an MCP client spawns as `taji mcp`
  server.ts     the MCP protocol, the picker and the `link_choose` tool
  tools.ts      the tools as `list` and `call` over the wire (shared with cli.ts)
  catalog.ts    the six catalog tools over `GET /read/routes`
  wire.ts       the wire client, the tokens, the `ui_open` tool
  budget.ts     fits a read's answer to the agent's context
  arrow.ts      Arrow IPC answers as `{meta, rows}`
  boot.ts       boots Taji detached when nothing answers `TAJI_WIRE`
  skill.ts      lays the skill again when the home's digest differs
  link.ts       `taji link <form>`: the terminal door for a credential
  robinhood.ts  the Robinhood web sign-in `taji link` uses
  cli.ts        `taji-cli`: the catalog tools from a shell
src/register.ts `taji register`: registers the bridge and copies the skill
skills/taji/    the skill a consumer agent loads
evals/          the skill's evals
tests/          acts.test.ts
```

A file's header comment holds what it does, including `taji-cli`'s and `taji link`'s usage and `taji-cli`'s exit codes.

## Rules

- The nine tools are the same whatever plugins run. A route added to the kernel's catalog reaches every agent through `describe` and the tool its effect names; add no tool for it.
- No tool takes a secret but one the agent made in a guided flow, which `flow/secret` carries to the sheet. A key goes in through the link sheet or `taji link`.
- The bridge computes nothing: a figure with trading meaning is a wire field ([`AGENTS.md`](../AGENTS.md)).
- `skills/taji/` never depends on `docs/`, because it ships in packages. How an agent drives Taji is written there and nowhere else.

## Develop

From `agent/`:

```sh
bun test
bun run type-check
```

`src/mcp/skill.test.ts` holds `SKILL.md` to 20,000 bytes.
