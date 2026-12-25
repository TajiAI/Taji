# How Taji is built, tested and released

Four events start Taji's CI, and each runs a different slice of the suite: a pull request runs what its change can break, a push to `main` runs everything, Windows clippy and TypeScript included, a nightly run tests macOS and Windows and builds the packages, and a version tag signs those packages and drafts a release. You will know which one runs your change, what it can miss, and how to rerun a job on your machine. Source of truth: the files in `.github/workflows/`, `.github/scripts/changes.py` and `.config/nextest.toml`; why the shape is this one: [0011](../decisions/0011-ci-tests-what-a-change-can-break.md).

```mermaid
flowchart LR
    pr[Pull request] --> ci[ci.yml: what the change can break]
    pr -->|any Rust| winp[platforms.yml: Windows clippy]
    push[Push to main] --> ciMain[ci.yml: everything, and the caches saved]
    push --> winq[platforms.yml: Windows clippy and TypeScript]
    cron[Nightly] --> plat[platforms.yml: macOS, Windows, the packages]
    tag[Tag v*] --> rel[release.yml]
    rel -->|requires green on the same commit| ciMain
    rel -->|signs the same commit's packages| plat
    rel --> draft[Draft release]
```

A pull request and a push to `main` run `ci.yml`, on Linux but for its `windows` job. `platforms.yml` runs on its own schedule, on dispatch, on a push to `main` (`windows` job: `clippy-windows` and `ts-windows` alone), and on a pull request that changes Rust (`clippy-windows` alone). `release.yml` builds nothing: it signs the packages `platforms.yml` built on the same commit, once every part of it and `ci.yml` passed there.

## What runs on a pull request?

Only what the changed files can break. The `changes` job reads the pull request's file list from the GitHub API (renames count under both names) and pipes it to `.github/scripts/changes.py`, which prints one switch per suite; every other job reads them.

```mermaid
flowchart LR
    changes --> linux[test-linux: shards]
    changes --> extras[test-extras]
    changes --> ts[test-ts]
    changes --> docs
    changes --> lint
    changes --> workspaces
    changes --> sidecar
    always[licences, workflows]
    linux & extras & ts & docs & lint & workspaces & sidecar & always --> pass[ci-pass]
```

`changes.py` decides by path:

- A change under one crate builds that crate and every workspace member that depends on it, by any Cargo path dependency (`-p` each). It runs their tests (`cargo nextest run -E 'rdeps(<crate>)'`), their doc tests and their clippy; those two run only when a `.rs`, `.toml` or `.lock` file changed (`code`). Each job builds some of those crates and runs a slice of their tests ([below](#how-do-tests-run)); a job with nothing to build does not start.
- A docs page, a `*.md` file, a README image (`.github/readme/`, `.github/hero.gif`, `.github/social.png`), or any file under a root the `docs` test of `taji-docs` scans for `TAJI_*` variables (`engine/`, `window/`, `agent/src/`, `substrate/`, `plugins/`) adds that test and `legacy_words`, which scans `docs/`, `window/` and `engine/crates/taji/scripts/`. Both read files alone, so a job of `taji-docs` alone skips `test-linux`'s system packages, `make deps` and page build. `.github/pull_request_template.md`, `dependabot.yml`, `allowed_signers` and `ISSUE_TEMPLATE/` select no Rust, TypeScript or docs-site job; the always-on jobs cover them. A file `the_wire_fixture_is_the_kernels` writes (`docs/reference/coverage/`, `schema/wire.json`, `packages/wire/wire.ts`, `taji`'s `tests/fixtures/wire/`) adds that test. The `docs` job (the site's build and tests) runs for any path the site reads and for any path no rule excludes from it.
- A script under `engine/crates/taji/scripts/` that an always-on job tests and no Rust code reads (`tag.sh`, `package.sh`, `notices.py` and the like: `SCRIPTS_TESTED_ELSEWHERE`) runs the docs tests alone; any other script runs `taji`'s tests and dependents, and `python.sh` runs everything. A gate's script (`boot.sh`, `python_gate.sh`, `desk_gate.sh`, `register_gate.sh`, `sidecar_gate.sh`), any other Python under `scripts/` or `plugins/`, `plugin_dev/replay.py`, `agent/src/register.ts` and the sidecars example (`docs/plugins/examples/sidecars/sidecars`) run the gates in `test-extras`: `python_gate.sh`, `desk_gate.sh`, `register_gate.sh` and, on Linux alone, `sidecar_gate.sh`. The strategy example (`docs/plugins/examples/strategy/strategy`) runs the `strategies::` tests of `heavy_headless`, which arm a copy of it. Any `.sh` also runs the TypeScript tests, one of which holds each to the pinned clock, and so does every other file one of them reads (`TS_READS`).
- A change under `plugins/tailscale/sidecar/` runs the `sidecar` job.
- A change under `ui/`, `packages/kit/`, `packages/plugin/`, `packages/wire/`, a plugin's `ui/` or `agent/` runs `taji`'s tests and its dependents' (`taji` embeds the page built from them and runs the agent bridge), with the TypeScript jobs; `window/` runs the TypeScript jobs and the `docs` test alone. A TypeScript job runs every TypeScript test: many read a source file rather than import it, and all of them take two minutes.
- A change under `packages/taji-rs`, `plugins/taji-gex`, `plugins/taji-darkpool`, `plugins/taji-orderflow`, `docs/plugins/examples/sidecars/sidecars` or `docs/plugins/examples/strategy/strategy`, each its own Cargo workspace, runs the `workspaces` job: rustfmt, clippy, tests and cargo-deny in each. `packages/taji-rs` also runs the root workspace in full, which builds it as `taji-host`'s dependency.
- A change under `substrate/` also runs `substrate/`'s own workspace and `substrate/taji-sdk`'s, the indicator SDK, which no root run reaches, and everything in the root workspace.
- A change to the Makefile, a lockfile, `Cargo.toml`, the toolchain pins, `.github/workflows/`, `.github/scripts/`, `.cargo/` or `.config/`, and any path no rule names, runs everything. A pull request that touches 3,000 files or more, where the files API stops, does too. An unknown path costs time, never a miss.

`licences` (cargo-deny's bans, licences and sources, cargo-vet, and the notices tests) and `workflows` (zizmor offline, actionlint, `changes_test.py`) have no switch: they run on every pull request. `sidecar` (the Tailscale sidecar's Go checks) runs on a pull request that changes the sidecar and on a push to `main`. Advisories (osv-scanner, cargo-deny's advisories and yanked crates over every lockfile, `govulncheck` over the sidecar, and zizmor's online audits of the actions) are `advisories.yml`'s and gate no merge: they turn red without a commit, which made `main` red three times in a day over a yanked `serde`. It runs daily, opening or updating an issue when red, and on a pull request that touches a manifest, a lockfile or a workflow, where its red shows beside `ci-pass`. `lint` runs rustfmt and clippy over the root workspace (narrowed like the tests), `substrate/`, `substrate/taji-sdk`, `plugins/outsider` and `plugins/keyed`, when `code` is set. `test-extras` runs when `gates` or `substrate` is: the gates on `gates`, `substrate/` on `substrate`. `lint` also refuses a change that takes the workspace over 7,500 Rust tests ([why](test-strategy.md#when-is-a-new-check-a-new-test)).

What a narrowed run cannot catch, and `main`'s full run then does, macOS aside (and Windows, beyond its clippy and TypeScript legs):

- A break that shows only under the whole workspace's Cargo feature unification. A job unifies features over the crates it builds, so that break shows in `lint` on `main`, whose clippy takes the whole workspace, and in `test-macos`.
- A dependency Cargo does not record. `changes.py` follows `path` dependencies between members, a source's `include_str!` and the reads its `READERS` names; any other test that runs another crate's binary or reads another crate's files, with no Cargo edge, is not followed.
- macOS, and Windows tests. A break there shows in the nightly or at release. Windows clippy runs on the pull request when it changes Rust, and Windows TypeScript on `main`, so a break that one catches shows with its commit.

`changes_test.py` holds the rules above, and the `workflows` job runs it. A newer push to a pull request cancels its earlier run.

## What runs on a push to main?

Everything. A push to `main` and a maintainer's dispatch of `ci.yml` read no changed paths: every switch is on, and `test-linux`'s five jobs cover every crate.

A push also calls `platforms.yml` with `windows-checks-only`, which runs `clippy-windows` and `ts-windows` and skips every other job there; `ci-pass` requires it. Each commit on `main` is its own concurrency group, so none is cancelled or dropped by a later one, and any that passed can be released. A red `main` is fixed or reverted before anything else merges.

`main` is also the only writer of the Actions build cache: the first slice of each of `test-linux`'s groups saves the group's and `lint` saves its own, while every other job and every pull request only reads, so a pull request cannot write an Actions cache entry `main` would read. The sccache bucket is the same: only a run on `main` holds the key that writes it (below).

## What gates a merge?

`ci-pass` is a job that waits on every other job (`changes`, `test-linux`, `test-extras`, `test-ts`, `docs`, `lint`, `workspaces`, `licences`, `sidecar`, `workflows`, `windows`) and fails if any ended other than success or skipped. A job a narrowed pull request does not need is skipped, which is why a docs-only change passes without a Rust test. A cancelled or failed job fails it. The ruleset requires `ci-pass`, so a job added to `ci.yml` must be added to its `needs`, or nothing gates on it.

The `main` ruleset is a GitHub setting, not a file in the tree: it takes squash merges only, keeps a linear history, and requires `ci-pass`, signed commits (GitHub signs the squash) and a code owner's review on the paths in `.github/CODEOWNERS`. What a narrowed run missed shows on `main`, whose run tests everything. [`CONTRIBUTING.md`](../../CONTRIBUTING.md#pull-requests) tells a contributor the same, and that `main` stays one commit per change.

## What scans the code?

`codeql.yml` runs GitHub's CodeQL. A pull request scans the workflows, Go, JavaScript and TypeScript, and Python, a few minutes each; Rust, about 40 minutes on a standard runner, is scanned on each push to `main` and weekly. A newer push to a pull request or to `main` cancels the scan before it. Its alerts are no merge gate.

## What runs on a fork's pull request?

The same jobs, with two differences. An outside contributor's workflows wait until a maintainer approves each run. And a fork's run holds no secrets, so the sccache server finds no key and caches on the runner alone; the bucket is never read or written. The run is slower than a branch of this repository's, never different in what it checks.

## What runs on the nightly?

`platforms.yml` tests macOS (`macos-latest`) and Windows (`windows-latest`), runs the plugin gates and the window's scenes on Linux, and builds and gates each OS's package, at 07:23 UTC and on dispatch. It exists so a break shows before a release finds it, and so a release has a tested package to sign.

```mermaid
flowchart LR
    gates[gates-linux]
    scenes[scenes, eiddump]
    pmac[package-macos] --> testmac[test-macos]
    due[macos-due] --> pmac
    due --> testmac
    plin[package-linux]
    pwin[package-windows] --> gwin[gates-windows]
    build[build-windows: nextest archive] --> shards[test-windows: 3 shards]
    clippy[clippy-windows]
    ts[ts-windows]
    sandbox[sandbox-windows: arm64]
```

GitHub's macOS runners are scarce, so a run asks for one at a time, the package's, then the tests', and whatever Linux can decide runs there. A dispatch takes a `part`, which the run's name carries: `macos-tests` (`macos-due` and `test-macos`), `macos-package` (`package-macos`), `rest` (every other job), or `all`, the default and what the nightly runs. A second run of a commit's part waits for the first:

- `macos-due` holds the nightly's macOS jobs until no release is running: GitHub gave the nightly of 24 December 2026 its Macs while 0.5.4's test install waited 84 minutes for one. On a dispatch it leaves `test-macos` out when its last run on this commit passed, or on an ancestor since which only the version and `CHANGELOG.md` changed (`.github/scripts/macos_due.py`).
- `test-macos` runs the root workspace's nextest suite (`unit`, then `heavy`), `substrate/`'s, clippy for the macOS-only code, the TypeScript tests that read the OS (`agent/`, `window/` and the scripts'), then what needs Seatbelt, a person's agent configs, WebGPU or the window server: `python_gate.sh`, `desk_gate.sh`, `register_gate.sh`, `taji plugin check` of `taji-gex`, whose layer is shaded, and `frame_gate.sh`. Each step runs whatever an earlier one said, so one run names every failure.
- `gates-linux` runs `plugin_gate.sh` (which runs `process_gate.sh`), `plugin_install_gate.sh`, `ui_gate.sh` and `outsider_gate.sh` against a built kernel.
- `scenes` runs a sample of the window's scenes in Chrome, then every scene in WebKit, the phone's engine; `eiddump`, in six shards, plays and settles every scene in the production build.
- `package-macos`, `package-linux` and `package-windows` (cross-built on Linux with cargo-xwin and LLVM 21's clang-cl) run `package.sh <os> build` and upload the unsigned package, kept 7 days, which `release.yml` signs. They compile through sccache's bucket, which only runs on `main` write, so no unmerged branch reaches the release through it; its key is the one secret they hold, and they restore no Actions cache. Third-party code a build on `main` runs could take that key, as it could write any Actions cache entry: a dependency is trusted once it is merged. `package-macos` and `package-linux` then run `rust_gate.sh`, `written_gate.sh` and `package_gate.sh` on that package's kernel, with none of the tools they write with on `PATH`, and with `WRITTEN_GATE_SANDBOX=required` and `PACKAGE_GATE_SANDBOX=required`, so a kernel whose sandbox gate refuses the writes or the network plugins fails. `package-linux` last runs `desk_gate.sh` as an update: the newest public release saves a desk, alerts and a vault, and the package opens them. `written_gate.sh` lays its backends' packages from PyPI and npm, so an outage of either fails it, and fails if any write laid the checkers, which the package carries.
- `gates-windows` runs the same three gates on `package-windows`' package on `windows-latest`, which lacks the process security environment, so the kernel's sandbox gate refuses each write and every network plugin: the job sets `WRITTEN_GATE_SANDBOX=refused` and `PACKAGE_GATE_SANDBOX=refused`, and the gates run their `refused` legs. Their confined legs run on no Windows runner: `written_gate.sh`'s, which holds the container's refusal of a TypeScript backend, is run by hand on a PC that has that environment.
- `build-windows` builds the root workspace into a nextest archive, and three `test-windows` jobs run a hash-assigned shard each. `clippy-windows` lints the platform's own code, then runs `substrate/`'s nextest suite and doc tests, which the archive does not hold.
- `ts-windows` runs `make test` and `make type-check`; `ts-windows` and `build-windows` then check the tree is clean.
- `test-windows` leaves out `taji-host`'s sandbox, Python and Bun suites: Windows Server lacks the process security environment they confine with; `plugin_check`'s two runs of a Bun plugin are not compiled on Windows, whose container starts none; it runs the supervise, sidecar and child suites on that shut gate. `sandbox-windows` runs the supervise and sidecar suites confined, with the sandbox suite, on `windows-11-arm`, first requiring that environment, so there they fail and never skip. Its step `bun refused` runs the Bun suite, which on Windows holds only the refusals: the process container starts no `[process.bun]` plugin and lays nothing from npm, so CI proves no Bun plugin confined there. It runs the child suite too, which on Windows holds only its refusal (503 `sandbox`): no child starts on Windows until its sandbox is probed, so CI proves no child confined there. Beside them it lays `.python` and runs the tests that lay from PyPI (the Python suite's `network::`), and, as the step `registry and pane build`, the lib's `registry::`, `npm::` and `pane::heavy_transform::`, which reach no registry: `registry::` runs Python against a faked resolver, `npm::` holds the `node_modules` junction, and `pane::heavy_transform::` bundles a pane's files, the one run of Bun under the process container. With the Python suite's `network::` go its two other environment tests, which reach no registry either: the checkers' lay ending `Unreached` on a faked resolver, and a start whose lay the network gate refuses.
`test-macos` and `build-windows` save their OS's rust-cache entry on `main` (the nightly runs there), and that OS's other test jobs only read it.

No workflow measures time: a shared runner's timings are noise. `frame_gate.sh` times pan, typing and the ticket, and `outsider_gate.sh` a plugin's layers' pans, only under `GATE_TIMING=1`, by hand on a machine with a GPU.

GitHub cancels a job no runner took within 15 minutes. `retry.yml` reruns those jobs of `platforms.yml` and `release.yml` once their run ends, up to 12 attempts: a macOS job alone in its run is asked for again at once, one in `all` when every other job is done. It never retries a run with a failed job, nor one a person cancelled.

## What happens when I tag a release?

A release's last commit changes only the version and `CHANGELOG.md` and adds `engine/crates/taji/tests/fixtures/made/<version>/` ([the tools it leaves](testing.md#freeze-a-releases-tools)), over a commit whose macOS tests passed: it then needs one macOS runner, the package's. Before the tag, a maintainer starts `platforms.yml` on `main` as three runs, so a macOS job no runner took waits for no other job:

```sh
for part in macos-tests macos-package rest; do gh workflow run platforms.yml --ref main -f part=$part; done
```

A tag `v*` on `main` runs `release.yml`; a dispatch of it signs and notarizes for real, but drafts and attests nothing.

```mermaid
flowchart LR
    check --> macs[mac-sign] --> macm[mac-smoke]
    check --> wins[windows-sign] --> winm[windows-smoke]
    check --> lina[linux-attest] --> linm[linux-smoke]
    macm & winm & linm --> draft
```

`check` runs first and refuses the whole release unless:

- the commit is an ancestor of `origin/main`;
- for a tag, its signature verifies against `.github/allowed_signers` as `main` holds it, so a tag cannot bring its own signers, and the version in the root `Cargo.toml`, in `package.json` and in a `## [<version>] - ` section of `CHANGELOG.md` equals the tag's;
- the Electron pin is its line's latest release;
- on the same SHA, a `ci.yml` run of `main`'s passed, the push's own, and so did each part of `platforms.yml`, in a run of that part or of `all`, a nightly's or a dispatch's. A refusal names the missing part and the command that runs it;
- each package is one that a passed package job built, by the digest that job publishes as a notice. A name is not enough: another job of the run could replace the file, and a rerun leaves the failed attempt's file beside the new one.

No job here builds or tests again: each sign job downloads its package from the newest passed `platforms.yml` run that built and gated it, by the file's id, and checks its digest. The package jobs run the toolchains and every dependency's build scripts, and hold no secret, environment or token; the sign jobs hold the keys and run no toolchain (`package.sh`'s `build` and `sign` steps). Packages expire after 7 days: for an older commit, `gh run rerun <id>` of the `platforms.yml` run that built them, which keeps its commit; a new dispatch builds `main`'s newest. `tag.sh` refuses a commit whose packages have expired.

- **macOS.** `mac-sign`, in the `release` environment, imports the Developer ID certificate into a temporary keychain, signs, notarizes (an App Store Connect API key) and staples, verifies with `codesign`, `stapler` and `spctl`, and deletes the keychain. The disk image is `Taji-macos-arm64.dmg`.
- **Windows.** `windows-sign`, in the `release` environment, signs every PE file and the NSIS installer through Azure Trusted Signing (jsign, after an Azure login by federated identity), then checks the Authenticode signature with osslsigncode against Microsoft's identity root, whose digest the job pins. The installer is `Taji-windows-x64-setup.exe`.
- **Linux.** Nothing signs `Taji-linux-x64.deb`: `linux-attest`, which runs no build code, fails unless its maintainer scripts and AppArmor profile, which run as root on install, are byte-equal to `window/linux/`'s, and it holds no setuid file and nothing outside the places `package.sh` writes.
- **Provenance.** On a tag push, each installer gets a build-provenance attestation. `gh attestation verify` checks it ([Install Taji](../guide/app.md)).
- **Smoke.** `mac-smoke` copies the app off the signed disk image and `windows-smoke` runs the installer silently; each boots the installed kernel headless, then quits it, and each of the three smokes opens the app and has its window answer a capture of its page, kept a day as `window-<os>.png`. `windows-smoke` then runs `written_gate.sh` on the installed package with `WRITTEN_GATE_SANDBOX=refused`: Windows Server lacks the process security environment, so the kernel's sandbox gate refuses each write, and the gate holds that refusal. `linux-smoke` installs the `.deb` with `apt` on a stock runner (the user-namespace restriction on), boots its kernel and checks that `taji-gex` runs under `bwrap`, then opens the window under Xvfb with Chromium's sandbox on, its kernel under the window's profile and a Python data worker, a network process, under Ubuntu's `unpriv_bwrap`. They hold no secret.
- **Draft.** `draft` runs only on a tag push, when the three smokes passed. It uploads the three installers to the tag's release, creating it as a draft first if none exists. It never publishes.

By hand, a maintainer: runs `engine/crates/taji/scripts/tag.sh <version> <out dir>` on a clean checkout of a commit on `main` once every part of `platforms.yml` and a `ci.yml` run with its tests have passed on that commit (the script refuses otherwise), which signs the tag locally and writes the notes and a signed source tarball but pushes nothing; pushes the tag; waits for the run; downloads and verifies the installers against their attestations; signs `SHA256SUMS` over the tarball and installers; uploads those, with the notes, to the draft; checks it holds seven assets; and publishes it. Publishing makes the release immutable, so the script's closing lines are the steps to follow, not these. [`CONTRIBUTING.md`](../../CONTRIBUTING.md#releases) holds how a bad release is replaced and how the signing key rotates.

## How do tests run?

Rust tests run under [cargo-nextest](https://nexte.st) in `.config/nextest.toml`: the `ci` profile, and the `unit`, `heavy` and `python` profiles that inherit it, so every setting below holds in each. `test-linux` runs `unit` first and `heavy` only when it passed, so a deterministic failure ends the job before the heavy tests run; [How Taji tests](test-strategy.md#which-stage-does-a-test-run-in) says which test is which.

- A test running past 30 seconds is named slow; after three such periods, 90 seconds, it is killed and fails. On Linux it is killed at 35 seconds: Windows runs a test up to 2.6 times as long and only nightly, so a test growing slow fails its pull request before it nears Windows' limit.
- Each test gets one retry, and a test that passes only on its retry fails the run as flaky. A slow or flaky test is fixed at its cause; the file holds no exception.
- A hosted runner can take seconds where a laptop takes milliseconds, so no test leans on elapsed time or on which of two tasks answers first: [How Taji tests](test-strategy.md#what-makes-a-test-deterministic) holds the rule and its fixes. A React test types through the input's own `value` setter, and `registerDom` holds every socket opening.
- TypeScript tests are killed at 90 seconds too: every package's `test` script passes `--timeout 90000`, since bunfig has no such key. Bun has no slow notice and no retry that fails as flaky.
- The profile does not stop at the first failure and prints each failure as it happens and again at the end.
- Each test runs in its own process. A test leaning on another test's setup in the same process fails, and a `harness = false` binary runs through `taji_plugin::harness::run` so nextest can list it.
- On Linux, no `test-linux` job builds every crate, which took longer than their tests: `kernel` builds `taji`, `app` builds `taji-host`, `taji-open` and `taji-script`, and `rest` every other member (`SHARDS` in `changes.py`). `kernel` and `app` take two slices, `--partition slice:N/2`. A new member lands in `rest`. On Windows the archive is built once and each shard extracts it to `D:/`, where the tests hold `target/` paths, and runs `--partition hash:N/3`.
- The tests that run Python (`taji-host`'s `python` binary and the ignored lib tests of `taji-edgar` and `taji-yahoo`) are the `python` profile, run in the Linux shards as a second pass and in `test-macos` from the workspace's build, so `python_gate.sh` skips its cargo legs in both (`GATE_CARGO_TESTS=0`).
- The tests that run `[process.bun]` plugins under bubblewrap (`taji-host`'s `heavy_bun` binary) run whole in `app`'s first slice, as the step `bun`, and not in the slices' `heavy` stage. That slice also runs `taji-host`'s tests of a release build's own behaviour (a written plugin's hosts, a sidecar's start), with debug assertions off in `taji-host` and `taji-bun`. The tests that lay from PyPI and npm (the `heavy_bun` binary's ignored tests, the `python` binary's `network::`, and `taji`'s writes through them in `written::tests::heavy_routes::` and `wire::tests::a_written_plugins_write_answers_plugin_written`) are the step `registry`, in the first slice of `app` and of `kernel`, each its own.
- A test that rewrites a tracked file fails the job: Linux jobs and `ts-windows` end with `git diff --exit-code`.

## Why do no tests use the network?

A test that dials out is a test that fails when a vendor or a runner's network does. The test steps of `test-linux`, `test-extras`, `test-ts` and `docs`, and `platforms.yml`'s `scenes` and `eiddump`, run through `offline`, a command that runs its arguments in a group whose egress `iptables` and `ip6tables` refuse, loopback aside; the runner's own connections and the caches' saves, outside the group, stay up. A test that dials out fails.

Two steps are the exception: `test-linux`'s `registry`, and `platforms.yml`'s `sandbox-windows` step `python environments`, which run outside `offline`. They run `taji-host`'s tests that lay a written plugin's packages and the checkers (the `heavy_bun` binary's ignored tests, on Linux alone, and the `python` binary's `network::`), each from PyPI or npm behind a proxy admitting that one registry, so an outage of either fails them; `registry` also runs `taji`'s tests of a written plugin's write (in `written.rs` and `wire/tests.rs`), on Linux alone. Those tests are ignored by default (`lays from a registry: needs the network`). The same reason marks the generative rows `ts_backend`, `ts_refused` and `ts_source`, which `generative_gate.sh m7` runs and no CI step does.

So that tests read offline, what they need is fetched before the group starts:

- Crates and the build itself: the `--no-run` build step compiles every test binary, and for `substrate/` and the wasm crate too, before any test runs. A workspace of its own that a test builds is fetched with `cargo fetch --locked` in its directory, or built where the test builds into that directory's own target, so its build is a no-op inside the test's timeout: `test-linux` builds `plugins/taji-gex` and `plugins/taji-orderflow` (`make build-plugin-workspaces`) and fetches the strategy example, `test-extras` fetches the doc tests' crates, `substrate/taji-sdk` (taji-script's build script builds it for wasm) and the sidecars example.
- Browsers: `make setup` installs Electron, the headless Chromium and WebKit. `ci.yml`'s jobs run `make deps`, which skips them; `test-ts`, whose tests drive headless Chromium alone, fetches it with its system libraries, and `platforms.yml`'s `scenes` WebKit's, the one job that runs it.
- Pillow, for the clip tests: `make deps` runs `uv run --with pillow`, and `test-ts` sets `UV_OFFLINE=1` so uv reads that copy and never the index.
- The Python runtime, Node packages and `rustup` targets: `make deps` too, which `make setup` runs first.

macOS and Windows run no such group; their tests read what `make setup` fetched, and the nightly is the only run there.

## How do the caches work?

Two caches serve builds, and the second is the shared one.

- **rust-cache** keeps cargo's `target/`, less the workspace's own crates, which it drops, as an Actions cache entry: one for `test-linux` and its extras, one for `lint`, one for macOS's tests and one for Windows'. Only `main` writes it (`save-if`); a pull request reads it. The package jobs have none: the four take 6 of the 10 GB a repository is given.
- **sccache** caches each rustc call that links nothing, so a narrowed pull request, whose feature set differs from `main`'s, still hits `main`'s dependencies. Under `RUSTC_WRAPPER=sccache` it also catches the C and C++ that cc-rs compiles for DuckDB and aws-lc, wrapped through cc-rs's wrapper detection, so those compile once per OS rather than every run. Each key holds its own compiler's hash: a Rust bump recompiles the Rust crates and still hits the C and C++. The server never exits between steps (`SCCACHE_IDLE_TIMEOUT=0`), since a restart under the offline group, or without the key, could not reach the cache.

A cold run, with neither cache, spends 13 to 15 minutes of each Rust job compiling DuckDB's bundled C++ (`libduckdb-sys` at `opt-level = 3`). The organisation's free plan runs at most 20 jobs at once and a full `ci.yml` run takes up to 22, so two runs at the same time queue: a job's own time holds steady while a run's grows by the wait.

sccache's store is an S3-compatible bucket on Railway, under the key prefix `main-<OS>`. The workflows' sccache-server step names the bucket only when the key secret is set, and only the sccache server holds the key, since it starts before any cargo call. The bucket has two keys. The `main-cache` environment, which GitHub gives to runs on `main` alone, holds the one that writes; the repository's own only reads, so a pull request from a branch here, or a dispatch on one, compiles what `main` has not, each time it is pushed. Runs without a key cache on their runner alone: a fork's pull request, and a Dependabot pull request (its run sees only Dependabot secrets). They do not fall back to the Actions cache: past its upload rate it refused most of a Dependabot run's writes, and its 10 GB is rust-cache's.

## What do the workflows read?

Repository secrets and variables, by name. A workflow never prints one, and a job that needs none sets none.

| Name | Kind | Read by |
|---|---|---|
| `SCCACHE_S3_KEY_ID`, `SCCACHE_S3_SECRET` | secret | `ci.yml` and `platforms.yml`: the bucket's read-only key, read by the sccache server alone |
| the same two names | secret, `main-cache` environment | the same jobs on `main`, where they take the place of the repository's: the bucket's read and write key |
| `SCCACHE_BUCKET`, `SCCACHE_ENDPOINT`, `SCCACHE_REGION` | variable | the same: where the bucket is |
| `MACOS_SIGNING_P12`, `MACOS_SIGNING_P12_PASSWORD` | secret, `release` environment | `mac-sign`: the Developer ID Application certificate (base64) and its password |
| `ASC_KEY_ID`, `ASC_ISSUER_ID`, `ASC_PRIVATE_KEY_P8` | secret, `release` environment | `mac-sign`: the App Store Connect API key, for notarization |
| `AZURE_CLIENT_ID`, `AZURE_TENANT_ID`, `AZURE_SUBSCRIPTION_ID` | secret, `release` environment | `windows-sign`: an identity federated to the `release` environment |
| `TAJI_SIGN_ALIAS` | variable | `windows-sign`: the Trusted Signing `<account>/<profile>` |

The `release` environment allows deployments from `main` and `v*` tags only, and each sign job waits there until a required reviewer, the owner, approves it in the run. The repository's releases are immutable: once published, a release's tag and assets cannot change. The workflows' own token (`github.token`) reads pull-request files in `changes`, lists runs in `check` and writes the draft in `draft`, each with the narrowest permission its job declares; `release.yml` sets none at the top.

## How do I run a CI job on my machine?

`make check` runs most of what CI runs on Linux in one command. To run what a pull request would, `make test-changed` feeds the files changed since `origin/main` (set `BASE` to change it), untracked ones included, to `changes.py` and runs nextest on the affected crates with the workspace's features, stage `unit` then stage `heavy` (`make test-unit test-heavy`, each taking `FILTER`), then the tests importing the changed TypeScript files since the merge base, or every TypeScript test when a stylesheet or config changed (`make test`, as `test-ts` runs it). It skips the docs, gates and lint jobs.

To run one Linux job, as CI does, both stages in order (`make setup` and the page build first, [Checks a change needs](testing.md#build-the-kernel)):

```sh
cargo nextest run --locked --profile unit -p taji --partition slice:1/2 --no-tests=warn
cargo nextest run --locked --profile heavy -p taji --partition slice:1/2 --no-tests=warn
```

To rerun a Windows shard from an archive, on Windows:

```sh
cargo nextest archive --locked --profile ci --workspace --archive-file nextest.tar.zst
cargo nextest run --profile unit --archive-file nextest.tar.zst --extract-to . --extract-overwrite --partition hash:1/3
cargo nextest run --profile heavy --archive-file nextest.tar.zst --extract-to . --extract-overwrite --partition hash:1/3
```

Locally, Cargo's `target/` is the only build cache. With [sccache](https://github.com/mozilla/sccache) installed, `export RUSTC_WRAPPER=sccache` caches compiled dependencies, DuckDB's and aws-lc's C and C++ included, on your disk. A second checkout or worktree hits the C and C++ only if `SCCACHE_BASEDIRS` lists both, colon-separated, when sccache's server starts; your own crates stay on Cargo's incremental builds, which sccache skips. Optional: the repository does not set it.

A test you suspect is flaky runs with `--retries 0`, so its first failure shows. Your own machine has network: to see what CI's offline group would refuse, run the test with the network off. Which gate or check a change needs: [Checks a change needs](testing.md#by-what-you-changed).

## See also

- [Checks a change needs](testing.md): which checks to run before you push, and what each CI job covers
- [0011. A pull request tests what it can break](../decisions/0011-ci-tests-what-a-change-can-break.md): the targets and why this shape
- [Contributing](../../CONTRIBUTING.md): pull requests and releases from a contributor's side
- [Install Taji](../guide/app.md): verifying a downloaded installer
