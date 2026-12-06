# How Taji is built, tested and released

Four events start Taji's automation, and each runs a different slice of the suite: a pull request runs what its change can break, a push to `main` runs everything, a nightly run tests macOS and Windows, and a version tag builds, signs and drafts a release. You will know which one runs your change, what it can miss, and how to rerun a job on your machine. Source of truth: the three files in `.github/workflows/`, `.github/scripts/changes.py` and `.config/nextest.toml`; why the shape is this one: [0011](../decisions/0011-ci-tests-what-a-change-can-break.md).

```mermaid
flowchart LR
    pr[Pull request] --> ci[ci.yml: what the change can break]
    push[Push to main] --> ciAll[ci.yml: everything]
    cron[Nightly] --> plat[platforms.yml: macOS and Windows]
    tag[Tag v*] --> rel[release.yml]
    rel -->|requires green on the same commit| ciAll
    rel -->|unless already green| plat
    rel --> draft[Draft release]
```

A pull request and a push to `main` run `ci.yml` on Linux. `platforms.yml` runs on its own schedule and when `release.yml` calls it. `release.yml` builds nothing until a `ci.yml` run on the same commit has passed.

## What runs on a pull request?

Only what the changed files can break. The `changes` job reads the pull request's file list from the GitHub API (renames count under both names) and pipes it to `.github/scripts/changes.py`, which prints one switch per suite; every other job reads them.

```mermaid
flowchart LR
    changes --> linux[test-linux: shards]
    changes --> extras[test-extras]
    changes --> ts[test-ts]
    changes --> scenes
    changes --> docs
    changes --> lint
    changes --> workspaces
    always[licences, sidecar, workflows, advisories]
    linux & extras & ts & scenes & docs & lint & workspaces & always --> pass[ci-pass]
```

`changes.py` decides by path:

- A change under one crate builds that crate and every workspace member that depends on it, by any Cargo path dependency (`-p` each). It runs their tests (`cargo nextest run -E 'rdeps(<crate>)'`), their doc tests and their clippy. That runs in one shard, or in all four when it holds `taji`'s tests, most of the suite's time.
- A docs page, a `*.md` file, or any file under a root `taji`'s `docs` test scans for `TAJI_*` variables (`engine/`, `window/`, `agent/src/`, `substrate/`, `plugins/`) adds that test. A file `the_wire_fixture_is_the_kernels` writes (`docs/reference/coverage/`, `schema/wire.json`, `packages/wire/wire.ts`, `taji`'s `tests/fixtures/wire/`) adds that test. The `docs` job (the site's build and tests) runs for any path the site reads and for any path no rule excludes from it.
- A script under `engine/crates/taji/scripts/` or a plugin's Python runs the gates in `test-extras`: `python_gate.sh`, `desk_gate.sh` and `register_gate.sh`.
- A change under `ui/`, `packages/kit/`, `packages/plugin/`, `packages/wire/`, a plugin's `ui/` or `agent/` runs `taji`'s tests and its dependents' (`taji` embeds the page built from them and runs the agent bridge), with the TypeScript jobs; `window/` runs the TypeScript jobs and the `docs` test alone. The TypeScript tests are the files importing a changed `.ts` or `.tsx` (`bun test --changed`), then the phone scenes in WebKit; any other TypeScript-side file (a manifest, a stylesheet, a fixture) runs every test.
- A change under `packages/taji-rs`, `plugins/taji-gex`, `plugins/taji-darkpool` or `plugins/taji-orderflow`, each its own Cargo workspace, runs the `workspaces` job: rustfmt, clippy, tests and cargo-deny in each. `packages/taji-rs` also runs the root workspace in full, which builds it as `taji-host`'s dependency.
- A change under `substrate/` also runs `substrate/`'s own workspace and the `taji-indicators-wasm` crate, which no root run reaches, and everything in the root workspace.
- A change to the Makefile, a lockfile, `Cargo.toml`, the toolchain pins, `.github/workflows/`, `.github/scripts/`, `.cargo/` or `.config/`, and any path no rule names, runs everything. A pull request that touches 3,000 files or more, where the files API stops, does too. An unknown path costs time, never a miss.

`licences` (cargo-deny and cargo-vet, and the notices tests), `sidecar` (the Tailscale sidecar's Go checks), `workflows` (zizmor, actionlint, `changes_test.py`) and `advisories` (osv-scanner and cargo-deny's advisories over every lockfile) have no switch: they run on every pull request and push. `lint` runs rustfmt and clippy over the root workspace (narrowed like the tests), `substrate/`, `substrate/taji-indicators-wasm`, `plugins/outsider` and `plugins/keyed`; `scenes` runs a sample of the window's scenes in Chrome.

What a narrowed run cannot catch:

- A break that shows only under the whole workspace's Cargo feature unification. A narrowed run unifies features over its packages alone, so that break shows on `main`'s full run, not on the pull request.
- A dependency Cargo does not record. `changes.py` follows `path` dependencies between members and the reads its `READERS` names; any other test that runs another crate's binary or reads another crate's files, with no Cargo edge, is not followed.
- macOS and Windows. A break there shows in the nightly or at release, not on the pull request.
- A file an import graph does not reach. `bun --changed` follows imports alone.

`changes_test.py` holds the rules above, and the `workflows` job runs it. A newer push to a pull request cancels its earlier run.

## What runs on a push to main?

Everything. A push to `main`, and a maintainer's dispatch of `ci.yml`, skip `changes.py`: every switch is on, `test-linux` runs four shards, and its `--workspace` run covers every crate. Each commit on `main` is its own concurrency group, so every commit gets a run of its own: none is cancelled or dropped by a later one.

`main` is also the only writer of the Actions build cache: `test-linux`'s first shard saves it and `lint` saves its own, while every other job and every pull request only reads, so a pull request cannot write an Actions cache entry `main` would read. The sccache bucket is different: a pull request from a branch of this repository writes it too (below), so anyone with write access can put an entry there.

## What gates a merge?

`ci-pass` is a job that waits on every other job (`changes`, `test-linux`, `test-extras`, `test-ts`, `scenes`, `docs`, `lint`, `workspaces`, `licences`, `sidecar`, `workflows`, `advisories`) and fails if any ended other than success or skipped. A job a narrowed pull request does not need is skipped, which is why a docs-only change passes without a Rust test. A cancelled or failed job fails it. The ruleset requires `ci-pass`, so a job added to `ci.yml` must be added to its `needs`, or nothing gates on it.

The `main` ruleset is a GitHub setting, not a file in the tree: it takes squash merges only, keeps a linear history, and requires `ci-pass`. [`CONTRIBUTING.md`](../../CONTRIBUTING.md#pull-requests) tells a contributor the same, and that `main` stays one commit per change.

## What runs on a fork's pull request?

The same jobs, with two differences. A first-time contributor's workflows wait until a maintainer approves the run. And a fork's run holds no secrets, so the sccache server finds no key and uses the Actions cache instead, in that pull request's own scope; the bucket is never read or written. The run is slower than a branch of this repository's, never different in what it checks.

## What runs on the nightly?

`platforms.yml` tests macOS (`macos-26`) and Windows (`windows-2025`) at 07:23 UTC, on dispatch, and when `release.yml` calls it. It exists so a platform break shows before a release finds it.

```mermaid
flowchart LR
    build[build-OS: nextest archive] --> shards[test-OS: 3 shards]
    clippy[clippy-OS]
    gates[gates-macos]
    ts[ts-OS]
    sandbox[sandbox-windows: arm64]
```

Per OS, one job builds the root workspace into a nextest archive and uploads it; three jobs download it and run a hash-assigned shard each. Clippy, the TypeScript suite and, on macOS, the gates run beside them, not after:

- `clippy-macos` and `clippy-windows` lint the platform's own code, then run `substrate/`'s nextest suite and doc tests, which the root archive does not hold.
- `gates-macos` runs `python_gate.sh`, `desk_gate.sh`, `register_gate.sh`, `plugin_gate.sh` (which runs `process_gate.sh`), `outsider_gate.sh`, `plugin_install_gate.sh`, `frame_gate.sh` and `ui_gate.sh` against a built kernel.
- `ts-macos` and `ts-windows` run `make test` and `make type-check`; `ts-windows` and `build-windows` then check the tree is clean.
- `test-windows` leaves out `taji-host`'s sandbox and Python suites: Windows Server lacks the process security environment they confine with. `sandbox-windows` runs the sandbox suite on `windows-11-arm`, first requiring that environment, so there the suite fails and never skips.

The build jobs save their rust-cache entry on `main` (the nightly runs there); the other jobs only read it.

## What happens when I tag a release?

A tag `v*` on `main` runs `release.yml`; a dispatch of it signs and notarizes for real, but drafts and attests nothing.

```mermaid
flowchart LR
    check --> platforms
    check --> macb[mac-build] --> macs[mac-sign] --> macm[mac-smoke]
    check --> winb[windows-build] --> wins[windows-sign] --> winm[windows-smoke]
    platforms & macm & winm --> draft
```

`check` runs first and refuses the whole release unless:

- the commit is an ancestor of `origin/main`;
- for a tag, its signature verifies against `.github/allowed_signers` as `main` holds it, so a tag cannot bring its own signers, and the version in the root `Cargo.toml`, in `package.json` and in a `## [<version>] - ` section of `CHANGELOG.md` equals the tag's;
- a `ci.yml` run on the same SHA passed.

`platforms` is the call to `platforms.yml`; it is skipped when a run there already passed on the same SHA (the nightly's, usually), so a tag on the nightly's commit reruns none of its tests; a tag on a later commit runs them again. Beside it, the two platforms build and sign in separate jobs. A build job runs the toolchains and every dependency's build scripts, and holds no secret, environment or token; it hands an unsigned package to a sign job, which holds the keys and runs no toolchain (`package.sh`'s `build` and `sign` steps). No toolchain cache is restored or saved, so a poisoned cache cannot reach the build.

- **macOS.** `mac-build` checks that `window/package.json` pins its Electron line's latest release, builds `Taji.app` and tars it. `mac-sign`, in the `release` environment, imports the Developer ID certificate into a temporary keychain, signs, notarizes (an App Store Connect API key) and staples, verifies with `codesign`, `stapler` and `spctl`, and deletes the keychain. The disk image is `Taji-macos-arm64.dmg`.
- **Windows.** `windows-build` cross-builds on Linux with cargo-xwin and LLVM 21's clang-cl. `windows-sign`, in the `release` environment, signs every PE file and the NSIS installer through Azure Trusted Signing (jsign, after an Azure login by federated identity), then checks the Authenticode signature with osslsigncode against Microsoft's identity root, whose digest the job pins. The installer is `Taji-windows-x64-setup.exe`.
- **Provenance.** On a tag push, each signed installer gets a build-provenance attestation. `gh attestation verify` checks it ([Install Taji](../guide/app.md)).
- **Smoke.** `mac-smoke` mounts the signed disk image and `windows-smoke` runs the installer silently; each boots the installed kernel headless, then quits it. They hold no secret.
- **Draft.** `draft` runs only on a tag push, when both smokes passed and `platforms` passed or was skipped for a pass already on record. It uploads the two installers to the tag's release, creating it as a draft first if none exists. It never publishes.

By hand, a maintainer: runs `engine/crates/taji/scripts/tag.sh <version> <out dir>` on a clean checkout of `origin/main`, which signs the tag locally and writes the notes and a signed source tarball but pushes nothing; pushes the tag; waits for the run; downloads and verifies the installers against their attestations; signs `SHA256SUMS` over the tarball and installers; uploads those, with the notes, to the draft; checks it holds six assets; and publishes it. Publishing makes the release immutable, so the script's closing lines are the steps to follow, not these. [`CONTRIBUTING.md`](../../CONTRIBUTING.md#releases) holds how a bad release is replaced and how the signing key rotates.

## How do tests run?

Rust tests run under [cargo-nextest](https://nexte.st) with the `ci` profile in `.config/nextest.toml`:

- A test running past 30 seconds is named slow; after three such periods, 90 seconds, it is killed and fails.
- Each test gets one retry, and a test that passes only on its retry fails the run as flaky. A slow or flaky test is fixed at its cause; the file holds no exception.
- A hosted runner can take seconds where a laptop takes milliseconds, so no test leans on elapsed time or on which of two tasks answers first. A Rust test that reads a stamp or a deadline runs on a paused tokio clock (`start_paused`). A React test advances fake timers inside `act` and types through the input's own `value` setter. `registerDom` holds every socket opening.
- TypeScript tests are killed at 90 seconds too: every package's `test` script passes `--timeout 90000`, since bunfig has no such key. Bun has no slow notice and no retry that fails as flaky.
- The profile does not stop at the first failure and prints each failure as it happens and again at the end.
- Each test runs in its own process. A test leaning on another test's setup in the same process fails, and a `harness = false` binary runs through `taji_plugin::harness::run` so nextest can list it.
- On Linux, `test-linux` slices the tests four ways, `--partition slice:N/4` (one slice when narrowed). On macOS and Windows the archive is built once and each shard extracts it into the checkout (`--extract-to`, `D:/` on Windows, where the tests hold `target/` paths) and runs `--partition hash:N/3`.
- The tests that run Python (`taji-host`'s `python` binary and the ignored lib tests of `taji-edgar` and `taji-yahoo`) run in the Linux shards as a second pass, so `python_gate.sh` skips its cargo legs there (`GATE_CARGO_TESTS=0`).
- A test that rewrites a tracked file fails the job: Linux jobs and `ts-windows` end with `git diff --exit-code`.

## Why do no tests use the network?

A test that dials out is a test that fails when a vendor or a runner's network does. The test steps of `test-linux`, `test-extras`, `test-ts`, `scenes` and `docs` run through `offline`, a command that runs its arguments in a group whose egress `iptables` and `ip6tables` refuse, loopback aside; the runner's own connections and the caches' saves, outside the group, stay up. A test that dials out fails.

So that tests read offline, what they need is fetched before the group starts:

- Crates and the build itself: the `--no-run` build step compiles every test binary, and for `substrate/` and the wasm crate too, before any test runs.
- Browsers: `make setup` installs the headless Chromium and WebKit, and the workflow installs their system libraries.
- Pillow, for the clip tests: `make setup` runs `uv run --with pillow`, and `test-ts` sets `UV_OFFLINE=1` so uv reads that copy and never the index.
- The Python runtime, Node packages and `rustup` targets: `make setup` too.

macOS and Windows run no such group; their tests read what `make setup` fetched, and the nightly is the only run there.

## How do the caches work?

Two caches serve builds, and the second is the shared one.

- **rust-cache** keeps cargo's `target/`, less the workspace's own crates, which it drops, as an Actions cache entry: one for `test-linux` and its extras, one for `lint`, one per OS in `platforms.yml`. Only `main` writes it (`save-if`); a pull request reads it.
- **sccache** caches each rustc call that links nothing, so a narrowed pull request, whose feature set differs from `main`'s, still hits `main`'s dependencies. Under `RUSTC_WRAPPER=sccache` it also catches the C and C++ that cc-rs compiles for DuckDB and aws-lc, wrapped through cc-rs's wrapper detection, so those compile once per OS and rustc version rather than every run. The server never exits between steps (`SCCACHE_IDLE_TIMEOUT=0`), since a restart under the offline group, or without the key, could not reach the cache.

A cold run, with neither cache, spends 13 to 15 minutes of each Rust job compiling DuckDB's bundled C++ (`libduckdb-sys` at `opt-level = 3`); the first runs after a toolchain bump, which changes the key prefix, pay it again. The organisation's free plan runs at most 20 jobs at once and a full `ci.yml` run takes 14, so a push to `main` and a pull request at the same time queue.

sccache's store is an S3-compatible bucket on Railway, under the key prefix `<OS>-<rustc version>`. The workflows' sccache-server step names the bucket only when the key secret is set, and only the sccache server holds the key, since it starts before any cargo call. Runs with the key read and write the bucket: pushes to `main`, a dispatch, pull requests from a branch of this repository, and `platforms.yml`'s nightly and dispatches. Runs without it use the Actions cache, in their own ref's scope, which `main` never reads: a fork's pull request, and `platforms.yml` called from `release.yml` (the call passes no secrets).

## What do the workflows read?

Repository secrets and variables, by name. A workflow never prints one, and a job that needs none sets none.

| Name | Kind | Read by |
|---|---|---|
| `SCCACHE_S3_KEY_ID`, `SCCACHE_S3_SECRET` | secret | `ci.yml` and `platforms.yml`: the bucket's key, read by the sccache server alone |
| `SCCACHE_BUCKET`, `SCCACHE_ENDPOINT`, `SCCACHE_REGION` | variable | the same: where the bucket is |
| `MACOS_SIGNING_P12`, `MACOS_SIGNING_P12_PASSWORD` | secret, `release` environment | `mac-sign`: the Developer ID Application certificate (base64) and its password |
| `ASC_KEY_ID`, `ASC_ISSUER_ID`, `ASC_PRIVATE_KEY_P8` | secret, `release` environment | `mac-sign`: the App Store Connect API key, for notarization |
| `AZURE_CLIENT_ID`, `AZURE_TENANT_ID`, `AZURE_SUBSCRIPTION_ID` | secret, `release` environment | `windows-sign`: an identity federated to the `release` environment |
| `TAJI_SIGN_ALIAS` | variable | `windows-sign`: the Trusted Signing `<account>/<profile>` |

The `release` environment allows deployments from `main` and `v*` tags only, and each sign job waits there until a required reviewer, the owner, approves it in the run. The repository's releases are immutable: once published, a release's tag and assets cannot change. The workflows' own token (`github.token`) reads pull-request files in `changes`, lists runs in `check` and writes the draft in `draft`, each with the narrowest permission its job declares; `release.yml` sets none at the top.

## How do I run a CI job on my machine?

`make check` runs most of what CI runs on Linux in one command. To run what a pull request would, `make test-changed` feeds `git diff` since `origin/main` (set `BASE` to change it) to `changes.py` and runs nextest on the affected crates with the workspace's features, then the tests importing the changed TypeScript files since the merge base, or every TypeScript test when a stylesheet or config changed (`make test`, as `test-ts` runs it). It skips the docs, gates and lint jobs.

To run one Linux shard, as CI does (`make setup` and the page build first, [Checks a change needs](testing.md#build-the-kernel)):

```sh
cargo nextest run --locked --profile ci --workspace --partition slice:1/4
```

To rerun a macOS or Windows shard from an archive, on that OS:

```sh
cargo nextest archive --locked --profile ci --workspace --archive-file nextest.tar.zst
cargo nextest run --profile ci --archive-file nextest.tar.zst --extract-to . --extract-overwrite --partition hash:1/3
```

Locally, Cargo's `target/` is the only build cache. With [sccache](https://github.com/mozilla/sccache) installed, `export RUSTC_WRAPPER=sccache` caches compiled dependencies, DuckDB's and aws-lc's C and C++ included, on your disk across every checkout and worktree; your own crates stay on Cargo's incremental builds, which sccache skips. Optional: the repository does not set it.

A test you suspect is flaky runs with `--retries 0`, so its first failure shows. Your own machine has network: to see what CI's offline group would refuse, run the test with the network off. Which gate or check a change needs: [Checks a change needs](testing.md#by-what-you-changed).

## See also

- [Checks a change needs](testing.md): which checks to run before you push, and what each CI job covers
- [0011. A pull request tests what it can break](../decisions/0011-ci-tests-what-a-change-can-break.md): the targets and why this shape
- [Contributing](../../CONTRIBUTING.md): pull requests and releases from a contributor's side
- [Install Taji](../guide/app.md): verifying a downloaded installer
