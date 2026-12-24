# Checks a change needs

Source of truth: the `Makefile`, the headers of `engine/crates/taji/scripts/*.sh` and `.github/workflows/`; each command's own flags stay in [`AGENTS.md`](../../AGENTS.md#commands), and `paths_resolve` in `engine/crates/taji-docs/tests/docs.rs` holds the paths here. Find your change in the table below and run its row before you push.

## Build the kernel

Every gate boots the kernel, and the page is embedded at compile time, so build the page first. `make setup` installs the rest (Node packages, the headless browsers, `.python`); `make deps` skips the browsers and Electron, which no Rust test drives.

```sh
make setup
pnpm --filter @taji/ui build
cargo build -p taji-open
```

## Format and lint

Rust, in the repo root, `substrate/`, `substrate/taji-sdk/`, `plugins/outsider` and `plugins/keyed`. The last three are their own workspaces, so no workspace run reaches them, and their clippy takes `--locked --all-targets -- -D warnings` without `--workspace`, but for `substrate/taji-sdk/`'s, `--locked --target wasm32-unknown-unknown -- -D warnings`: the indicator SDK ships as rlibs for that target.

```sh
cargo fmt --all --check
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo clippy --locked --workspace --test '*live' -- -D warnings  # the vendors' live suites, which no build of every test includes
```

A pull request that changes Rust runs Windows' clippy. To see a break first, run it yourself, from any system, after a change to a file that holds `cfg(unix)` or `cfg(windows)`, or to a test that starts or stops calling a helper gated so:

```sh
# cargo-xwin, and clang-cl on PATH: on a Mac, PATH="$(brew --prefix llvm@21)/bin:$PATH"
cargo xwin clippy --locked --workspace --all-targets --keep-going --target x86_64-pc-windows-msvc -- -D warnings
```

Two slips compile everywhere else: an import gated `#[cfg(unix)]` that every system's tests use, and a Windows helper whose last caller went. It runs no test: a change to a test only Windows runs shows in the nightly, or once merged with `gh workflow run platforms.yml --ref main -f part=rest`.

TypeScript: `make lint` (Biome's `useExhaustiveDependencies`, `useHookAtTopLevel` and `noImportCycles`; per-file counts in `scripts/lint-baseline.json` only fall).

`make check` runs most of what CI runs on Linux in one command (not the `docs`, `licences` and `workspaces` jobs): the page and kernel builds, fmt and clippy in the root, `substrate/`, `plugins/outsider` and `plugins/keyed`, `cargo test --locked --no-fail-fast --workspace` in the root and `substrate/`, `make test type-check lint`, and `python_gate.sh`.

## By what you changed

`make test-changed` runs the Rust and TypeScript tests that your change since `origin/main` can break, with stage 2 only after stage 1 passes. A bare `cargo test` runs on the real clock, which ends a test that reads it: first run `export "$(bash .config/test_clock.sh)"` ([why](test-strategy.md#what-time-is-it-in-a-test)). The `make` targets set it.

| You changed | Run | Needs |
|---|---|---|
| The kernel (`engine/crates/`), the order path, `substrate/` | `cargo test -p <crate>` or `make test-unit` (stage 1; `FILTER` narrows it) while you work, and before a push `make test-unit test-heavy` (stage 1, then stage 2 only when it passed: [which stage](test-strategy.md#which-stage-does-a-test-run-in)) and `cargo test --doc --workspace`, and `cargo test --workspace` in `substrate/`. A new `pub` item in `taji-trading` is listed in its `tests/dependency_audit.rs`. The kernel's test rigs (`taji::fake`) reach a dependent's tests behind the crate's `test-support` feature, which `engine/crates/taji-open/tests/fake.rs` holds to compiling outside `cfg(test)`: gate what a rig stands on `#[cfg(any(test, feature = "test-support"))]`. Never `-- --ignored` across a workspace: the vendor legs rest a paper order wherever a key is found | The Rust toolchain; the `make` targets also `cargo-nextest` (`cargo install --locked cargo-nextest`) |
| What sends, changes, cancels or settles an order, an exit or a plan (`engine/crates/taji-trading/src/`, `substrate/stadium/`, a venue's place, replace and cancel) | The kernel row; then your tests, and those of a reader told to break the change, on the last release as well ([why](test-strategy.md#what-does-a-change-to-order-code-have-to-beat)): `git worktree add --detach <dir> "$(git describe --tags --abbrev=0)"`, the same tests copied in, and `cargo nextest run -p <crate> <test>` in both | The release tags (`git fetch --tags`) |
| A workflow or a release script (`.github/`, `package.sh`, `tag.sh`) | The `workflows` job's commands: `actionlint`, `uvx zizmor@1.33.1 --offline .github/workflows`, `python3 -I .github/scripts/changes_test.py`, `python3 -I engine/crates/taji/scripts/release_test.py` and `bash engine/crates/taji/scripts/tag_test.sh` | `actionlint`, `uv` |
| A `Makefile` target, added, removed or renamed | `cargo test -p taji --test makefile`: it runs the targets under a Windows profile; `make test` holds `dev` and `test-changed` | `make` |
| An environment variable the kernel or a script reads, added or removed | `cargo test -p taji-docs --test docs`: `env_vars_documented` holds each to its section of `docs/reference/configuration.md` | none |
| A wire route or answer (`engine/crates/taji/src/wire/`) | `cargo test -p taji --lib wire::`. Every route is a row of `wire/mod.rs`'s `//!` header (`every_dispatched_route_literal_is_in_the_header`). A new trading verb with no gate is named in `routes.rs` `STAGED` or `REGROUPS`, and a request type an answer shares takes `#[serde(deny_unknown_fields)]` (`answers_are_open_and_bodies_closed`). A new route is claimed by a flow's `COVERS` in `engine/crates/taji-open/tests/headless/`: `cargo build -p taji-open --example headless`, then `cargo test -p taji-open --test heavy_headless coverage::completeness` (the suite runs that example, which `--test` never rebuilds) | A stale fixture needs [its rewrite](#rewrite-a-stale-wire-fixture) |
| The plugin contract (`schema/taji.json`, `taji-plugin`, a manifest) | `cargo test -p taji-plugin` (pins the schema's hash and version; a breaking change bumps it: [Compatibility](../reference/compatibility.md)); `plugin_gate.sh`; `outsider_gate.sh` when the schema moves | The gates' [needs](#gates); `outsider_gate.sh` builds its plugins offline against `schema/taji.json` alone |
| A plugin's helpers, what the kernel starts for it beside its process: the supervisor, sidecars, children, a start at boot and its consent (`engine/crates/taji-host/src/supervise.rs`, `sidecar.rs`, `child.rs`, `process.rs`; `engine/crates/taji-plugin/src/launch.rs`; `engine/crates/taji/src/install.rs`, `plugin.rs`) | `cargo test -p taji-host --lib supervise::`; `cargo test -p taji --lib -- plugin:: install::`, which hold the consented start at each boot that no gate can give; `cargo build -p taji-open --example headless`, then `cargo test -p taji-open --test heavy_headless sidecars::`; `cargo test -p taji-host --test heavy_supervise --test heavy_sidecar --test heavy_child --test heavy_process`, under the host's sandbox (where its gate is shut, a test holds the refusal instead); `cargo test --release -p taji-host --test heavy_sidecar`, the release build's refusals; `cargo test -p taji-plugin --features launch`; then `sidecar_gate.sh` | The gate's [needs](#gates) |
| A provider (`plugins/<id>`) | `cargo test -p <name>` (mostly `taji-<id>`) and `cargo test -p taji --lib coverage` (it counts every provider's rows), or, reusing the tests `make test-unit` built, `make test-unit FILTER='package(taji) & kind(lib) & test(/coverage/)'`; a product no provider served before is a route, claimed as the wire row says; where `plugins/<id>/tests/live.rs` exists, `cargo test -p taji-<id> --test live -- --ignored --test-threads=1`. Then [the fixture](#rewrite-a-stale-wire-fixture): coverage is read off the adapter and the README's measured sections | The live suite needs that vendor's key; with none, report it skipped |
| A written indicator's compiler, SDK or lane (`substrate/taji-sdk/`, `substrate/taji-ta/`, `engine/crates/taji-script/`) | `(cd substrate/taji-sdk && cargo test)`; `cargo test -p taji-script` (the goldens, and `--test heavy_native`, the module against a native build of each source); `make test` when an SDK export changes (`agent/src/mcp/skill.test.ts` holds every export documented); `make docs-capture` for an example whose shown message changes | The pinned toolchain's `wasm32-unknown-unknown` target (`make setup`), from which the build lays the compiler bundle |
| A plugin your agent writes: the write, its check or its runtime (`engine/crates/taji/src/written.rs`, `engine/crates/taji-host/src/registry.rs`, `npm.rs`, `lint.rs`, `packages/taji-ts/`) | `cargo test -p taji --lib written::`, `cargo test -p taji-host --test heavy_bun` and `--test python`, `cargo test -p taji-host --lib -- registry:: npm::`, `make test`, `make type-check`, `make lint`. Two reasons hold a test back from these: `lays from a registry: needs the network` (in `written.rs`, `wire/tests.rs` and both binaries), run under its filter with `-- --include-ignored`, never across the workspace; `runs Python: python_gate.sh` (`registry.rs`'s, `--test python`'s outside its `network::` module, `plugin_check.rs`'s Python leg, one in `written.rs`), which `python_gate.sh` runs. Then `generative_gate.sh m7`, and `written_gate.sh` on a staged tree when the write or staging changes | `bun`; `.python`; `python_gate.sh`'s built kernel; the network for the registry's tests, `generative_gate.sh m7` and `written_gate.sh` |
| A pane or the window (`ui/`, `window/`, other `packages/`, `plugins/*/ui`) | A pane reading a platform product is a `PANELS` and a `FIRST_PAINT` row of `engine/crates/taji/src/wire/coverage/panels.rs` (`cargo test -p taji --lib coverage`, then [the fixture](#rewrite-a-stale-wire-fixture)); `make test`, the phone scenes you touched with `pnpm --filter @taji/ui mock:app:reach $PWD/target/reach --engine webkit` (a relative path lands in `ui/`; Playwright's iPhone WebKit, WebGPU and `gl=1` WebGL2; not on Windows, whose WebKit has no Web Audio; a real iPhone is checked by hand), `make type-check`, `ui_gate.sh`; a landing that touches `.ts` or `.tsx` also `make lint`. A package's tests run as its script does, `bun test --parallel`, each file in its own global (`plugins/*/ui` in `plugins`' script): a bare `bun test` in `plugins/chart` runs every file in one, where Happy DOM registers twice and module mocks leak. New surfaces start as scenes ([UI](ui.md)) | `make setup`'s headless browsers; `ui_gate.sh` also Chrome with a GPU |
| A scene's mounts, accessibility, preferences or phone touch | `pnpm --filter @taji/ui mock:app:reach $PWD/target/reach [--scenes <glob>]`: clean mounts, axe, preferences and phone touch per scene; the exit code is the FAIL count | Chrome |
| The top bar | `pnpm --filter @taji/ui mock:app:toolbar [scene id...]`: the bar's fold at every window width | Chrome |
| Styling that moves across scenes (the cascade-layer batch) | `bash ui/mock/app/eiddiff.sh <base-rev> <dir>`: both revisions are dumped on one machine, and `<dir>/diff.tsv` must hold no unexplained row | `<base-rev>` in this repo's history: it adds a worktree under `<dir>` and removes it after |
| The check harness (`ui/mock/app/check.ts`, `checkNow` in `ui/mock/app/scenes.ts`) or a stock renderer (`packages/plugin/layer/stock/`) | `taji plugin check` on `taji-darkpool`, `taji-gex`, `taji-orderflow` and `taji-sectors`, the plugins that draw layers and panes | The built kernel's `taji` (`cargo build -p taji-open --bin taji`), and each process plugin's own program (`cargo build` in `plugins/taji-darkpool`, `taji-gex`, `taji-orderflow`) |
| The MCP bridge, registration or the skill (`agent/`) | `make test`, `make type-check`; `register_gate.sh` when `agent/src/register.ts` changes | The built kernel |
| Python (`substrate/taji-python`, a plugin's Python worker) | `python_gate.sh` | `make setup`'s `.python`; `GATE_ONLINE=1` also dials PyPI |
| Docs (`docs/`, `docs-site/`, a `README.md`, a plugin page) | `cargo test -p taji-docs`; `pnpm --dir docs-site exec node --test test/anchors.test.ts` checks every `#fragment` without a build; `make docs` for a change under `docs/` or `docs-site/`, after `make docs-capture EXAMPLE=<dir>` for an example you changed; `make docs-capture-check` (`EXAMPLE=<dir>` or every example) captures again into a temp dir and fails naming each JSON output that differs from the committed one. A change to `docs_capture.sh` also runs `bash engine/crates/taji/scripts/docs_capture_test.sh`. `docs/plugins/examples/sidecars/sidecars` and `docs/plugins/examples/strategy/strategy`, Cargo workspaces of their own, also take `cargo fmt --check`, `cargo clippy --locked --all-targets -- -D warnings` and `cargo test --locked` in each directory. `docs/reference/coverage/` is generated: change its source, then [rewrite the fixture](#rewrite-a-stale-wire-fixture) | `make docs`: the network for `pnpm install`. `make docs-capture` builds what it runs and needs `.python`, `jq`, `bun` and the network, no key |
| A dependency (`Cargo.toml`, `Cargo.lock`) | `cargo deny check` and `cargo vet --locked` in the changed workspace, at `ci.yml`'s versions. Where `cargo vet` lists unvetted crates, run `cargo vet regenerate exemptions` there and commit `supply-chain/`, which a maintainer reviews. Commit `Cargo.lock`: CI builds `--locked` | `cargo-deny` 0.22.3 and `cargo-vet` 0.10.5 (`cargo install --locked`) |
| Packaging (`engine/crates/taji/scripts/stage.sh`) | `cargo test -p taji --lib resources`; `stage.sh digest <dir>` prints the digest; `stage.sh check <dir>` exits 1 on a tree missing a licence notice, a `bin/` file's or the Python runtime's, or a mac tree missing `bin/taji-unlock` (`python3 notices_test.py` tests it and `notices.py`, `python3 stage_check_test.py` the Python notices and `stage.sh kernel`, which prints the kernel a stage builds, `taji-open` or the package a composer names); `secret_scan.sh <dir>` exits 1 on a tree holding a secret; `package_gate.sh <dir>` walks the staged kernel | A staged tree, `<dir>` |

## Gates

Gate scripts are in `engine/crates/taji/scripts/` and exit non-zero on failure, most with the count of failed checks. A gate's header says what it boots and checks. Each boots a headless kernel on throwaway state, store and Taji home; `KERNEL` names the binary and defaults to the workspace's debug `taji`.

| Gate | Checks | Needs |
|---|---|---|
| `desk_gate.sh` | the binary keeps a desk across a quit; with `SAVED_BY=<older kernel>`, across an update | the built kernel; builds nothing |
| `matrix_gate.sh` | every frozen row of `tests/fixtures/matrix.tsv` is still in `GET /read/data/coverage`, and an unlinked provider answers 422 `not_linked` | the built kernel, `jq` |
| `frame_gate.sh` | installed plugins' window halves, framed | the built kernel, `bun`, headless Chromium |
| `ui_gate.sh` | the window: the bundle, the routes a browser asks for, the embedded copy | builds the page, then `cargo build -p taji-open` itself |
| `plugin_gate.sh` | the plugin seam, proven by `plugins/hello`; runs `process_gate.sh` | builds what it boots |
| `process_gate.sh` | a process plugin: its row, its sandbox, a restart after `kill -9` | `cargo build -p taji-open -p echo -p probe` first; `.python` |
| `outsider_gate.sh` | plugins built and run as an outsider builds them | the built kernel and Chrome; a shaded layer's check SKIPs on Linux, whose Chrome has no WebGPU, and one needing a regular US session outside it |
| `plugin_install_gate.sh` | installing a plugin from a signed registry | `cargo build -p taji-open -p echo` first; headless Chromium |
| `sidecar_gate.sh` | `docs/plugins/examples/sidecars`, a process plugin that runs from boot: laid as the bundled plugin of a stand-in package beside the kernel, it waits for a consent no script can give, and a `TAJI_PLUGINS` copy of its id is refused; run as `TAJI_PLUGINS` holds it, its sidecar runs in the sandbox, its child answers, and a killed kernel's programs are killed by the next boot | `cargo build -p taji-open` first (it builds the example); `.python`; Linux; a `TMPDIR` whose real path is 48 bytes or fewer |
| `catalog_gate.sh` | `plugins/taji-gex` on a desk: a desk verb on a desk the kernel does not hold never reaches the process, a desk's levels pulled from it, its summary key beside the core's, its skill files under its own folder, a backfill refused at its plugin budget of $0 on the metered stand-in `metered-chains`, a deleted desk's records swept and a snapshot boot keeping them | `cargo build -p taji-open --example headless` first, the `KERNEL` it defaults to (it builds `taji-gex`) |
| `register_gate.sh` | agent registration on every platform it detects, the bridge's nine tools | the built kernel; builds nothing |
| `python_gate.sh` | Python as a confined process, and the unit tests of `read_gate.py`, `ws_gate.py`, `frame_scrub.py`, `agent_walk.py` and `remote_walk.py` | `make setup`'s `.python` |
| `generative_gate.sh <row>` | a milestone's questions answered over the wire with no agent, each a `generative::` test of the headless suite on its planted fake symbols (`m1`: the four playbooks and a late statistic scoring nothing; `m2`: gap day and the earnings hold's implied move; `m3`: breakout swing, value screen, earnings season, premium and a table cancel; `m4`: index day trade, product and tool alerts, a watchlist's product and tool columns, a built-in's badge and an order's origin; `m5`: the catalog, desks built from a recipe, dry and unbuilt, the shipped desks, a saved playbook and the desk budget; `m6`: written Rust indicators, their refusals and faults, then `taji-script`'s performance table; `m7`: plugins your agent writes, Python and TypeScript backends and sources, against a stand-in vendor on loopback, and a pane beside a Python backend; `m8`: a written plugin's repair; `m9`: panes your agent writes, their refusals, budget and faults; `m14`: every shipped playbook run to checked Evidence, the `x-taji-untrusted` stamp and the recorder's bytes); exit code = FAIL count | `cargo` builds the headless example and the suite; `m6` also a release build of `taji-script`; `m7` also `.python` and the network, to lay the checkers and the plugins' packages |
| `strategy_gate.sh` | a strategy on `taji_sim`: the example's copy, installed from a signed registry, proposed and armed from `local`; its child's trade, filled once across a kill; a halt and a resume, the quit's park, five crashes held until a resume (your drafts' latency printed meanwhile), a swapped program, an edited `row.json` and a disarmed row put back, each a `strategies::` test of the headless suite; `halt_fires_exit` and `park` are the trading root's and the kernel's own tests, below the wire, and `door` prints what the door's checks add to a place; exit code = FAIL count | `cargo` builds the headless example, the suite and the example's copy under `target/gate/strategy/` |
| `written_gate.sh <dir>` | a staged package's (`stage.sh <os> <dir>`) or `Taji.app`'s kernel writing a Python and a TypeScript backend with none of the write's tools on its `PATH`, then a write failing each of the four checkers, which the package carries, so none is laid in its state; under Windows' process container, which runs no Bun plugin, each TypeScript backend's refusal, and tsc and Biome on a pane's entry; where the sandbox admits no process behind a proxy, the refusal instead, unless `WRITTEN_GATE_SANDBOX` names the other leg (`required` or `refused`), as each CI job does | a staged tree; `.python`, `curl` and the network |
| `package_gate.sh <dir>` | a staged package's or `Taji.app`'s kernel, none of a package's tools on its `PATH`: Claude Code and Codex offered on its Bun, the docs' first indicator compiled on its `taji-rustc/` and checked on SPY's bars, the bundled `bar_delta` counting keyless crypto trades, a Yahoo read, a resting `taji_sim` limit cancelled; where the sandbox admits no network plugin, Yahoo's and `taji-orderflow`'s refusal instead, unless `PACKAGE_GATE_SANDBOX` names the other leg (`required` or `refused`) | a staged tree; `.python`, `curl` and the network |

## Rewrite a stale wire fixture

`the_wire_fixture_is_the_kernels` (`cargo test -p taji --lib wire::`) fails, naming the fix, when a route, answer type or coverage moves:

```sh
cargo test -p taji --lib wire::fixture::write_the_wire_fixture -- --ignored
```

It rewrites `engine/crates/taji/tests/fixtures/wire/*.json`, `schema/wire.json`, `packages/wire/wire.ts` and `docs/reference/coverage/`. Then:

1. Read `git diff schema/wire.json`: declare every change ([Contributing](../../CONTRIBUTING.md#api-changes)).
2. `make type-check` catches a client a changed type breaks.
3. Commit them with it.

## Freeze a release's tools

`every_release_left_its_tools_and_none_was_edited` (`cargo test -p taji --lib made::`) fails, naming the fix, when the version moved and left no tools for later releases to open:

```sh
cargo test -p taji --lib made::write_this_releases_tools -- --ignored
```

It copies `engine/crates/taji/tests/fixtures/made/next/` to `made/<version>/`, with its pane's bundle and `SHA256SUMS`, and refuses a folder that exists. Commit it with the version. `next/` is the one folder you edit: a new part of a view, or a new name a written pane may import, is used there in the same change, as is a new form of a sum or of an expected answer ([what the folders hold](../reference/compatibility.md#what-you-made-in-taji)).

## What CI covers

[`ci.yml`](../../.github/workflows/ci.yml) runs on Linux on every pull request into `main` (what its changed files can break) and on every push to `main` (everything); [`platforms.yml`](../../.github/workflows/platforms.yml) tests macOS and Windows and builds the packages nightly, and runs Windows clippy on every pull request that changes Rust, and that and TypeScript on every push to `main`. [How Taji is built, tested and released](ci.md) holds the triggers, the narrowing, the test rules, the caches and the release; this table says which job runs which check.

| Check | CI | You |
|---|---|---|
| `cargo fmt --check`, `cargo clippy -D warnings` | `lint` (when a `.rs`, `.toml` or `.lock` file changed), the root workspace, `substrate/` and the out-of-tree `substrate/taji-sdk`, `plugins/outsider` and `plugins/keyed`; `platforms` also runs clippy on Windows x64, with any Rust, and on macOS, for their own code | [Format and lint](#format-and-lint) |
| `cargo nextest run --workspace` and `cargo test --doc` | `test-linux`, the root workspace in five jobs, each building some of its crates and running a slice of their tests, stage `unit`, then `heavy` (a narrowed pull request: its packages alone), the Python tests in a second pass, then their doc tests and a release build's own tests of a written plugin's hosts and of a sidecar's start (when a `.rs`, `.toml` or `.lock` file changed); `test-extras`, `substrate/` and `substrate/taji-sdk`; `platforms`, the root workspace on macOS and, as a nextest archive in three shards, on Windows, `unit` then `heavy`, and `substrate/`'s nextest and doc tests | the kernel row, wire, schema and docs tests included |
| `cargo nextest run --workspace` (minus `taji-host`'s sandbox, Python and Bun suites), `make test`, `make type-check`, a clean tree on Windows x64; `taji-host`'s sandbox, supervise, sidecar and child suites, its Bun suite's refusals, its tests that lay from PyPI, and its lib's `registry::`, `npm::` and pane build on Windows arm64 | `platforms` | those rows, on Windows |
| `taji-host`'s tests that lay from PyPI and npm (the `heavy_bun` binary's ignored tests, the `python` binary's `network::`) | `test-linux`'s step `registry`, outside `offline`; `sandbox-windows`, from PyPI alone | the written-plugin row |
| `make test`, `make type-check` | `test-ts`; `platforms` on Windows, and on macOS the tests of `agent/`, `window/` and the scripts | the pane row |
| `make lint` | `test-ts` | the same |
| A clean tree after tests | `test-linux`, `test-extras` and `test-ts`; on Windows, `platforms` (`git diff --exit-code`) | `git status` after the fixture rewrite |
| `cargo deny check` in the root, `substrate/` and `substrate/taji-sdk`; `cargo vet --locked` in the root and `substrate/`; `notices_test.py` and `stage_check_test.py`, the vendored notices held to the lockfiles | `licences` | the dependency and packaging rows |
| The Tailscale sidecar (`plugins/tailscale/sidecar`): `go mod verify`, `go mod tidy -diff`, `go vet`, `go test -race`, a build for each release target | `sidecar` (when the sidecar changed); `govulncheck` runs in `advisories.yml` | those commands there |
| `make docs`: the docs site's build, tests and type-check | `docs` | the docs row |
| zizmor, offline, and actionlint over the workflows; `changes_test.py`, `release_test.py`, `tag_test.sh`, `docs_capture_test.sh` | `workflows` | the workflow row |
| osv-scanner over both `pnpm-lock.yaml` (the root's and `docs-site/`'s), both `requirements.lock`, a written plugin's checkers' (`engine/crates/taji-host/checkers/bun.lock`, `substrate/taji-python/checkers.lock`), `go.mod`; `cargo deny check advisories` in eleven Cargo workspaces; zizmor's online audits | `advisories.yml`: daily, and on a pull request touching a manifest, a lockfile or a workflow; no merge gate | none |
| `python_gate.sh` offline (no `GATE_ONLINE`), `desk_gate.sh`, `register_gate.sh` | `test-extras` when it runs every test, or a gate's script, a plugin's Python or the sidecars example changed; `platforms` on macOS | the Python, pane and agent rows |
| `sidecar_gate.sh` | `test-extras`, beside the gates above, on Linux alone | the helpers row |
| `docs/plugins/examples/sidecars/sidecars` and `docs/plugins/examples/strategy/strategy`, each its own workspace: fmt, clippy, tests, `cargo deny` | `workspaces`, beside the other four separate workspaces, when any of the six (changes.py's `WORKSPACES`: `packages/taji-rs`, `plugins/taji-gex`, `plugins/taji-darkpool`, `plugins/taji-orderflow` and these two) changed, and when everything runs | the docs row |
| `pnpm --filter @taji/ui mock:app:reach <dir> --scenes 'connections,look-*,watchlist-*,alert-*,ticket-*'` (a sample of the scenes; exit = FAIL count), then `mock:app:reach <dir> --engine webkit` (the phone's engine) | `platforms`: `scenes`, Linux | the scene row, over the scenes you touched |
| `bun run mock/app/eiddump.ts <out.tsv> --shard <k>/6` in `ui/` (every scene plays and settles; exit 1 on an `!error` row) | `platforms`: `eiddump`, Linux, six shards | `bun run mock/app/eiddump.ts <out.tsv> --scenes <glob>` over the scenes you touched |
| `plugin_gate.sh` (which runs `process_gate.sh`), `plugin_install_gate.sh`, `ui_gate.sh`, `outsider_gate.sh`; `frame_gate.sh` | `platforms`: `gates-linux`; `test-macos` | the plugin and window rows |
| `written_gate.sh` on a staged package | `platforms`: `package-macos`, `package-linux` and, its refusal, `gates-windows`; `release`: `windows-smoke` on the installed Windows package, its refusal | the written-plugin row |
| `taji`'s tests of a written plugin's write (in `written.rs` and `wire/tests.rs`) that lay from a registry | `test-linux`'s first `kernel` job, the step `registry` | the written-plugin row |
| `generative_gate.sh` | not run | the `generative_gate.sh` gate |
| `strategy_gate.sh`'s rows, less `door`, which prints a time | `test-linux`, and `platforms` on macOS, as `unit` and `heavy` tests | the strategy gate |
| Live suites, `python_gate.sh` with `GATE_ONLINE=1` | not run | the provider and Python rows |

No pixel baseline is committed: pixels depend on the machine and the Chrome build, and the `scenes` job runs a sample, not every scene. Both scene jobs are too heavy for every pull request: a release runs them, so run the scene rows yourself over the scenes you touched. A plugin's `check` holds its layers and panes to structure alone and writes their shots under `target/check/` for a person to look at.

## Walks

A walk is never a gate: it needs your keys, devices or a headed Chrome, and (`ui_walk.sh` apart, which boots a keyless kernel) drives a kernel you started. Its header holds its steps and what it needs; it prints numbered PASS/FAIL checkpoints and exits with the FAIL count.

| Walk | Drives |
|---|---|
| `agent_walk.py`, `panel_walk.py` | the MCP tools through your agent; the Agent panel's routes |
| `channels_walk.py`, `voice_walk.py`, `remote_walk.py` | the Discord channel, the voice provider, the public address |
| `ui_walk.sh` | the pages, shot |
| `engine/crates/taji-open/scripts/vendor_live.sh` | every vendor's live legs (no key: SKIP) |
| `engine/crates/taji-open/scripts/economic_walk.py`, `lookup_probe.py` | `get/economic`; each vendor's contract-lookup claims |
| `plugins/<id>/scripts/<id>_walk.py` | one provider: edgar, ibkr, massive, schwab, tradestation, tradovate. Schwab accounts are live: its `order` phase runs only on your yes |

## See also

- [How Taji tests](test-strategy.md): which layer a check belongs in, and what makes a test deterministic
- [`AGENTS.md`](../../AGENTS.md#commands): every command's flags
- [Compatibility](../reference/compatibility.md): what a breaking change bumps
- [The window's UI](ui.md): scenes and the window's rules
- [Writing Taji docs](docs.md): the tests that hold a page
