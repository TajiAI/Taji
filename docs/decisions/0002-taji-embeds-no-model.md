# 0002. Taji embeds no model; your own agent drives it.

Accepted 2026-11-19.

## Context

You already run an agent platform (Claude Code, Codex, Antigravity, Cursor, Grok or Muse) on your own sign-in, with the model you picked. Taji reaches that agent two ways: your platform spawns Taji's MCP bridge (`agent/src/mcp/stdio.ts`), and the window's conversation runs the same platform's agent over ACP (`engine/crates/taji/src/agent.rs`).

## Decision

Taji ships no model and, voice aside, calls no model API. The conversation is an ACP client of your platform's own adapter, a row of `ADAPTERS` in `engine/crates/taji/src/agent.rs`, run on your platform's own sign-in: Taji holds no model credential of its own and pays for no inference. The model is your platform's choice and yours: the conversation serves each session's model option as the agent names it.

Voice is the one exception. A voice provider you link with your own API key hears you and speaks for the conversation. It decides nothing: its only tools hand your words to your agent, read the conversation back, stop its turn, show a desk, switch its spoken progress on or off and end the call. It reads no market data, holds none of the nine MCP tools, and places and approves nothing. The key is yours, sealed in your vault; Taji pays for no inference.

## Alternatives

- Ship a model, or call one with a key Taji holds: Taji would choose the model for you, hold a credential your platform already holds, and its conversation's agent would not be the one that reaches Taji over MCP.
- Build on one vendor's agent SDK: the conversation would run that vendor's agent alone.
- A text model between the voice and your agent: a second model Taji picks, reasoning about your request before your agent sees it.

## Consequences

- The conversation needs a platform installed and signed in: Claude Code's and Codex's adapters hold their own CLI, the others' vendor CLI is on `PATH`.
- Adding an agent is one row of `ADAPTERS`: its ACP adapter, its sign-in command and its modes.
- What an agent can do in Taji is the nine MCP tools and the `taji` skill (`agent/skills/taji/`), the same for every agent.
- The adapter runs in its own process group on a cleared environment: of the kernel's variables, only those `ENV` in `agent.rs` names reach it, beside the `PATH` Taji resolves for it; the `bun install` that installs Claude Code's or Codex's also gets a cache and config dir of its own.

## Held by

`ADAPTERS` in `engine/crates/taji/src/agent.rs`, the conversation's only agents, each an ACP adapter of your platform's CLI. `Tool` in `engine/crates/taji-plugin/src/voice.rs`, the voice model's whole tool set (`the_voice_model_has_only_the_dispatch_tools`). Review: a model SDK in `Cargo.lock` or `pnpm-lock.yaml`, or a call to a model API outside a `Voice` arm, is sent back.
