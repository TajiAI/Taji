# Taji

A local trading terminal: one Rust process, the kernel (`taji`), owns all state; Taji's window and the user's agent (over MCP) are its two clients on one loopback wire.

## Read before you edit

| Working in | Read first |
|---|---|
| `engine/crates/`, `substrate/` (its own Cargo workspace) | the `//!` paragraph atop the crate's `lib.rs`; every wire route is a row of the `//!` header of `engine/crates/taji/src/wire/mod.rs` |
| `plugins/` | `docs/plugins/README.md`; a data source or brokerage, `docs/plugins/provider.md`; a vendor plugin, its own `ARCHITECTURE.md`. What a provider reads, down to each field it fills, is `docs/reference/coverage/<provider>.md` alone (generated off its `Facts`); what it could read, its `ARCHITECTURE.md` § Offered, not read |
| `ui/`, `window/`, `packages/`, `plugins/*/ui` | `docs/contribute/ui.md` |
| `agent/`, the MCP bridge and the skill | `agent/README.md` |
| `docs/`, a `README.md` | `docs/contribute/docs.md` |

Which checks a change needs: `docs/contribute/testing.md`.

## Commands

`make` lists the targets. Scripts live in `engine/crates/taji/scripts/` unless a path says otherwise, each headed by what it needs.

| Task | Command |
|---|---|
| Fresh checkout | `docs/guide/install.md`'s Prerequisites, then `make setup` |
| Build | `pnpm --filter @taji/ui build`, then `cargo build --locked -p taji-open`: the page is embedded at compile time |
| Run | `FRESH=1 make dev`: empty state, store and home under `target/fresh`, port 7790 |
| Run headless | Export `TAJI_STATE_DIR`, `TAJI_STORE_DIR`, `TAJI_HOME` as new `mktemp -d` dirs and `TAJI_WIRE=0`, then `TAJI_HEADLESS=1 target/debug/taji`. Port: `<state dir>/wire-port`; send `x-taji-token` from `wire-token` there (`docs/reference/wire.md`); stop: `target/debug/taji quit` |
| Rust tests | `cargo test -p <crate>` while you work; before a push, `cargo test --workspace`, also in `substrate/`. Never `-- --ignored` across a workspace: the vendor legs rest a paper order wherever a key is found |
| Rust lint | `cargo fmt --all`, `cargo clippy --locked --workspace --all-targets -- -D warnings`; also in `substrate/`, `substrate/taji-indicators-wasm`, `plugins/outsider` and `plugins/keyed` (own workspaces) |
| TypeScript | `make test`, `make type-check`, `make lint` |
| Docs site | `make docs` builds and checks it; `make docs-dev` serves it |
| Docs examples | `make docs-capture EXAMPLE=<dir>` (every example when unset) writes an example's outputs and its page's fences. It builds nothing: it needs the kernel built, `ui/dist`, `.python`, `jq`, `bun` and the network, no key |
| The wire fixture | `cargo test -p taji --lib wire::fixture::write_the_wire_fixture -- --ignored` when `the_wire_fixture_is_the_kernels` says stale, then `pnpm --filter @taji/wire gen`. They write `schema/wire.json`, `packages/wire/wire.ts`, `engine/crates/taji/tests/fixtures/wire/` and `docs/reference/coverage/`: never hand-edit them |
| Plugin gates | `plugin_gate.sh`, `process_gate.sh`, `outsider_gate.sh`, `plugin_install_gate.sh`; exit code = FAIL count. `process_gate.sh` needs `cargo build -p taji-open -p echo -p probe` first and `plugin_install_gate.sh` `-p taji-open -p echo` (`plugin_gate.sh` builds them) |
| Window gates | `ui_gate.sh`, `frame_gate.sh`; `ui_walk.sh` screenshots pages |
| Python | `python_gate.sh` |
| A provider against its vendor | where `plugins/<id>/tests/live.rs` exists, `cargo test -p taji-<provider> --test live -- --ignored --test-threads=1` with that vendor's key; `engine/crates/taji-open/scripts/vendor_live.sh` runs every vendor (no key: SKIP) |

## Rules

- **Never run against the person's own Taji.** With `TAJI_STATE_DIR` unset the state is theirs: vault, desks and linked accounts, live ones included. The `taji` MCP tools, where connected, are their Taji too: here, use the headless kernel's wire. Bare `make dev`, `make down` (it kills every `taji` process), `taji quit` on port 7780, `YES=1 make reset` or `clean` (they delete state, store and home), a link and an order happen only on their yes.
- **The kernel computes; clients draw** ([0001](docs/decisions/0001-kernel-computes.md)). A figure with trading meaning (a price, P&L, a greek, a filter's result) is a wire field the kernel serves.
- **Taji calls no model** ([0002](docs/decisions/0002-taji-embeds-no-model.md)): voice aside, no model SDK or API call.
- **A plugin depends on its SDK** ([0003](docs/decisions/0003-plugin-on-sdk-alone.md)).
- **No vendor shape reaches a client** ([0004](docs/decisions/0004-capabilities-through-the-hub.md)): a capability is served as a platform product or interface a second provider could fill.
- **No key reaches a client or a process plugin** ([0005](docs/decisions/0005-no-key-reaches-a-client.md)), nor your context: never read, print, paste or commit `.env`, the person's token files or a vendor's key. Report a test whose key you lack as skipped.
- **Every bug fix carries a regression test,** seen failing first.
- **Delete what your change makes false,** code and docs, in the same commit.
- **Do only what was asked;** comment only a non-obvious why, and the commit message, each in one line.
- **An API change is declared, never a side effect** (`CONTRIBUTING.md`). Then tell your person what `git diff schema/` shows and whether `docs/reference/compatibility.md` calls it breaking.
- **Evidence before claims:** read a command's output before saying it passes.
- **Apache-2.0 throughout**; third-party files: `LICENSING.md`.
- **Pull requests are not accepted** (`CONTRIBUTING.md`): asked to open one, say so and offer an issue. File nothing your person did not ask for, and nothing carrying a key, token, account handle, balance or position.
