# 0011. A pull request tests what it can break; main and the nightly test the rest; a release reruns nothing they proved.

Accepted 2026-12-05.

## Context

The first setup ran the whole suite on every pull request and took 37 to 60 minutes or more. Taji takes outside pull requests, and a contributor waits on that run. A push to `main` runs everything, so it should cost what peer projects' `main` builds cost. Medians of their last 30 green `main` runs, measured 2026-12-05: Zed's `run_tests` 10.7 minutes, ruff's 11.5, opencode's `check-test` 7.7, uv's 20.0. Each of those runs on paid or third-party runners of 4 to 32 vCPU; Taji runs on GitHub's free 4-vCPU runners alone, and Deno, the one large Rust peer on standard runners, takes 77 minutes a pull request.

## Decision

- **Targets.** A pull request's suite finishes in 15 minutes or less. A push to `main` finishes about as fast as those peers'. Both are measured once the caches are warm; no measurement is claimed here.
- **Pull requests** run on Linux and test what the change can break: `.github/scripts/changes.py` picks the crates and their dependents (nextest's `rdeps()`), the TypeScript tests that import a changed file (`--changed`), and one shard when narrowed. This is Zed's pattern. A break that shows only under the whole workspace's feature unification surfaces on `main`, not on the pull request. A newer push to a pull request cancels its run; no run on `main` is cancelled.
- **`main`** runs everything in four shards, and is the only writer of the Actions build cache.
- **macOS and Windows** are not on pull requests. `platforms.yml` runs them nightly and at release, each built once per OS and tested in three shards.
- **A release reruns no test that `main` and the nightly proved on that commit**, as Codex, uv and VS Code do (Zed, opencode and Deno rerun). `release.yml` requires a green `ci.yml` run on the same SHA, skips `platforms` when that workflow already passed on it, and adds what nothing else covers: a launch of each signed installer's kernel on macOS and Windows.
- **Test rules.** A test that runs past 90 seconds is killed. Each test gets one retry, and one that passes only on its retry fails the run as flaky: a flaky test is fixed at its cause. No test touches the network: an egress block enforces it on Linux, in `test-linux`, `test-extras`, `test-ts`, `scenes` and `docs`; macOS and Windows have no such block.
- **Caches.** sccache on an S3 bucket at Railway is shared by `main`, dispatches and pull requests from this repository, as Zed does, so the C and C++ dependencies (DuckDB through `bundled`, aws-lc) compile once per OS and rustc version, not on every run. A fork's pull request has no secrets and uses the Actions cache in its own scope.
- **Contributors.** Outside pull requests are accepted. A first-time contributor's run waits for a maintainer's approval.

## Alternatives

- The full suite on every pull request: too slow; the old setup took 37 to 60 minutes or more.
- macOS and Windows on every pull request: Zed runs them there on paid runners; on free runners they would take a pull request far past 15 minutes. opencode keeps them off pull requests.
- Rerunning every test at release: redundant with `main` plus the nightly.
- Paid, bigger runners: declined.
- A merge queue: later, once outside pull-request volume needs it.

## Consequences

- A pull request can pass and break `main`: a feature-unification break, or a macOS or Windows break, shows up after the merge or in the nightly.
- A maintainer reads a red nightly as a platform break before a release finds it.
- A release is blocked by a red `ci.yml` run on its commit, and does not wait for a platforms run that already passed.

## Held by

`.github/scripts/changes_test.py`; `ci-pass` required in the `main` ruleset; `.config/nextest.toml`; the `check` job of `.github/workflows/release.yml`.
