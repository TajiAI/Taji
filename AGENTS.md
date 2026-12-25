# Taji

A local trading terminal: one Rust process, the kernel (`taji`), owns all state; Taji's window and the user's agent (over MCP) are its two clients on one loopback wire.

## Read before you edit

| Working in | Read first |
|---|---|
| `engine/crates/`, `substrate/` (its own Cargo workspace) | the `//!` paragraph atop the crate's `lib.rs`; every wire route is a row of the `//!` header of `engine/crates/taji/src/wire/mod.rs` |
| `plugins/` | `docs/plugins/README.md`; a data source or brokerage, `docs/plugins/provider.md`; a vendor plugin, its own `ARCHITECTURE.md`. What a provider reads, down to each field it fills, is `docs/reference/coverage/<provider>.md` alone (generated off its `Facts`); what it could read, its `ARCHITECTURE.md` § Offered, not read |
| `substrate/taji-sdk/`, `engine/crates/taji-script/` (written indicators) | the `//!` paragraph atop `taji-script`'s `lib.rs`; `docs/indicators/sdk.md` |
| `engine/crates/taji/src/written.rs`, `packages/taji-ts/` (plugins your agent writes) | the `//!` paragraph atop `written.rs`; the head of `packages/taji-ts/index.ts` |
| `ui/`, `window/`, other `packages/`, `plugins/*/ui` | `docs/contribute/ui.md` |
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
| Run headless | Export `TAJI_STATE_DIR`, `TAJI_STORE_DIR`, `TAJI_HOME` as new `mktemp -d` dirs and `TAJI_WIRE=0`, then `TAJI_HEADLESS=1 target/debug/taji`. Port: `<state dir>/wire-port`; send `x-taji-token` from `wire-token` there (`docs/reference/wire.md`); stop: `target/debug/taji quit`. `TAJI_DEV_UNLOCK=1` opens a test state's vault unattended: one sealed with it set at once, an existing device-slot vault after one Touch ID |
| A kernel with a moving quote, keyless | `market_kernel.sh` (needs a built `taji` and `.python`): samplefeed's SPY and QQQ on a clock running from a weekday 19:30Z, one line `TAJI_STATE_DIR=… PORT=… TOKEN_FILE=… PID=…`; stop it with `kill $PID` |
| Rust tests | `make test-changed` for what your change can break (workspace features, on nextest: `cargo install --locked cargo-nextest`), stage 1 then stage 2; while you work, `make test-unit` (stage 1) or `cargo test -p <crate>`, and `make test-heavy` for the tests that boot a kernel, spawn a process or compile a script (each takes `FILTER`, a nextest filterset; `docs/contribute/test-strategy.md` § Which stage); before a push, `make test-unit test-heavy` and `cargo test --doc --workspace`, and `cargo test --workspace` in `substrate/`. Never `-- --ignored` across a workspace: the vendor legs rest a paper order wherever a key is found |
| Rust lint | `cargo fmt --all`, `cargo clippy --locked --workspace --all-targets -- -D warnings`; also in `substrate/`, `plugins/outsider` and `plugins/keyed` (own workspaces), and in `substrate/taji-sdk` as `cargo clippy --locked --target wasm32-unknown-unknown -- -D warnings` |
| TypeScript | `make test`, `make type-check`, `make lint` |
| Docs site | `make docs` builds and checks it; `make docs-dev` serves it |
| The author's docs walk | `node docs-site/walk.ts`: from the home page of the dev server it starts and stops, each plugin kind's page and captured example in at most three clicks; needs `pnpm --dir docs-site install` and headless Chromium; exit code = FAIL count |
| Docs examples | `make docs-capture EXAMPLE=<dir>` (every example when unset) writes an example's outputs and its page's fences. It builds the kernel, both bundles and each plugin program itself; it needs `.python`, `jq`, `bun` and the network, no key. Its clock stands still unless a call carries `at`. `docs/plugins/examples/sidecars/sidecars` and `docs/plugins/examples/strategy/strategy` are Cargo workspaces of their own with tests: `cargo fmt --check`, `cargo clippy --locked --all-targets -- -D warnings` and `cargo test --locked` in each |
| The wire fixture | `cargo test -p taji --lib wire::fixture::write_the_wire_fixture -- --ignored` when `the_wire_fixture_is_the_kernels` says stale. It writes `schema/wire.json`, `packages/wire/wire.ts`, `engine/crates/taji/tests/fixtures/wire/`, `docs/reference/coverage/` and the last `$defs` of `schema/taji.json` (an expected answer's file, `Strategy*`): never hand-edit them |
| A release's tools | `cargo test -p taji --lib made::write_this_releases_tools -- --ignored` in the commit that sets the version; `every_release_left_its_tools_and_none_was_edited` says when. It writes `engine/crates/taji/tests/fixtures/made/<version>/`: never edit one, only `made/next/` |
| The vendor page | `cargo test -p taji-docs --test docs write_the_vendor_page -- --ignored` when `the_generated_pages_are_current` says stale. It writes `docs/reference/vendors.md`: never hand-edit it |
| The capability page | `cargo test -p taji-docs --test docs write_the_capability_page -- --ignored` when `the_generated_pages_are_current` says stale. It writes `docs/reference/capabilities.md`: never hand-edit it |
| Plugin gates | `plugin_gate.sh`, `process_gate.sh`, `outsider_gate.sh`, `plugin_install_gate.sh`, `sidecar_gate.sh`, `catalog_gate.sh`, `strategy_gate.sh`; exit code = FAIL count. `process_gate.sh` needs `cargo build -p taji-open -p echo -p probe` first and `.python`, `plugin_install_gate.sh` `-p taji-open -p echo` (`plugin_gate.sh` builds them), `catalog_gate.sh` `-p taji-open --example headless`, `sidecar_gate.sh` `-p taji-open`, `.python`, Linux and a `TMPDIR` whose real path is 48 bytes or fewer (`/tmp` will do), and `strategy_gate.sh` builds what it runs |
| Window gates | `ui_gate.sh`, `frame_gate.sh`; `ui_walk.sh` screenshots pages |
| Python | `python_gate.sh` |
| A generative row (study, playbooks, plugins your agent writes) | `generative_gate.sh <row>` (`m1` to `m9`, `m14`); exit code = FAIL count. `m7` needs `.python` and the network: its writes lay the checkers and their packages from PyPI and npm |
| The packaged write | `stage.sh <os> <dir>`, then `written_gate.sh <dir>` (or a `Taji.app`): the package's kernel writes a Python and a TypeScript backend with no `bun`, `uv`, `python3` or checker on its `PATH`; needs `.python`, `curl` and the network; exit code = FAIL count |
| The package walk | `stage.sh <os> <dir>`, then `package_gate.sh <dir>` (or a `Taji.app`): the package's kernel offers the agent panel, compiles an indicator, draws order flow keyless, reads Yahoo and rests then cancels a sim order; needs `.python`, `curl` and the network; exit code = FAIL count |
| A provider against its vendor | where `plugins/<id>/tests/live.rs` exists, `cargo test -p taji-<provider> --test live -- --ignored --test-threads=1` with that vendor's key; `engine/crates/taji-open/scripts/vendor_live.sh` runs every vendor (no key: SKIP) |

## Rules

Every architectural rule, with its mechanism, test and decision, is a row of `docs/architecture/constraints.md`; cite a row's id (`K4`, `O1`) when a change touches one.

- **Never run against the person's own Taji.** With `TAJI_STATE_DIR` unset the state is theirs: vault, desks and linked accounts, live ones included. The `taji` MCP tools, where connected, are their Taji too: here, use the headless kernel's wire. Bare `make dev`, `make down` (it kills every `taji` process), `taji quit` on port 7780, `YES=1 make reset` or `clean` (they delete state, store and home), a link and an order happen only on their yes.
- **The kernel computes; clients draw** ([0001](docs/decisions/0001-kernel-computes.md)). A figure with trading meaning (a price, P&L, a greek, a filter's result) is a wire field the kernel serves.
- **Taji calls no model** ([0002](docs/decisions/0002-taji-embeds-no-model.md)): voice aside, no model SDK or API call.
- **A plugin depends on its SDK** ([0003](docs/decisions/0003-plugin-on-sdk-alone.md)).
- **No vendor shape reaches a client** ([0004](docs/decisions/0004-capabilities-through-the-hub.md)): a capability is served as a platform product or interface a second provider could fill.
- **No key reaches a client or a process plugin** ([0005](docs/decisions/0005-no-key-reaches-a-client.md)), nor your context: never read, print, paste or commit `.env`, the person's token files or a vendor's key. Report a test whose key you lack as skipped.
- **Every bug fix carries a regression test,** seen failing first: a row, where a table already proves the rule ([when](docs/contribute/test-strategy.md#when-is-a-new-check-a-new-test)).
- **No test depends on real time**: not the hour, the day, the market calendar or the machine's speed. Tests run on a simulated clock (`docs/contribute/test-strategy.md` § What time is it in a test?); never rerun or skip around an hour.
- **Delete what your change makes false,** code and docs, in the same commit.
- **Do only what was asked;** comment only a non-obvious why, and the commit message, each in one line.
- **An API change is declared, never a side effect** (`CONTRIBUTING.md`). Then tell your person what `git diff schema/` shows and whether `docs/reference/compatibility.md` calls it breaking.
- **Evidence before claims:** read a command's output before saying it passes.
- **Apache-2.0 throughout**; third-party files: `LICENSING.md`.
- **A pull request follows `CONTRIBUTING.md`.** File nothing your person did not ask for, and nothing carrying a key, token, account handle, balance or position.
