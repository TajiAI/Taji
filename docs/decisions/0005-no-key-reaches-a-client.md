# 0005. No key reaches a client or a process plugin.

Accepted 2026-11-16.

## Context

Taji trusts you and every process you run. It does not trust a process plugin, an installed pane's window half, the page or the agent ([the trust model](../architecture/security.md)). A brokerage key can place orders, so a key in any of those hands is an order path outside approvals.

## Decision

- You type a key only in the sheet (`window/src/sheet.ts`), a separate web contents in Taji's window that runs no plugin code, or in `taji-link` in a terminal. The vault seals it.
- The page is refused every verb that puts a secret in.
- No MCP tool takes a key, but for one exception: a secret the agent made in a guided flow (a key it generated, a token it reset) goes to `flow/secret`, held in memory until your press in the sheet posts the link. The agent's own post of `link/venue/{link,oauth,redirect,start}` or `link/data/link` with a member a link form marks `secret` is refused 403 `secret`, nothing parked.
- A process plugin is handed a marker (`taji-ref-<32 hex>`) for each field, never the value; the kernel's relay swaps the marker for its value only toward the plugin's declared sign-in hosts, and every value back to its marker.

## Alternatives

- Hand a process plugin its key: an untrusted process could send it anywhere.
- Let the page take keys: the page runs plugins' window code and frames installed panes.
- Let the agent pass a key through a tool: the agent is not trusted. A secret it made is already in its hands, so carrying it to the sheet adds no reach.

## Consequences

- A process plugin refreshes its sign-in by posting its markers; a refused refresh unlinks it.
- A marker toward an undeclared host sends nothing.
- Linking an account is your act, in the sheet or a terminal.

## Held by

`the_hello_never_carries_access_token` in `engine/crates/taji-host/tests/process.rs`; `the_page_is_refused_what_the_sheet_holds` in `engine/crates/taji/src/wire/routes.rs`; `the_agents_link_carrying_a_secret_is_refused_and_nothing_parks` and `the_agent_carries_a_key_by_flow_secret_with_no_approval` in `engine/crates/taji/src/wire/tests.rs`; `ui/src/boundaries.test.ts`; "the catalog lists no tool that takes a secret" in `agent/src/mcp/stdio.test.ts`.
