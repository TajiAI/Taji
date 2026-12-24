# 0011. A pull request tests what it can break; main and the nightly test the rest; a release reruns nothing they proved.

Accepted 2026-12-05.

## Context

The first setup ran the whole suite on every pull request and took 37 to 60 minutes or more. Taji takes outside pull requests, and a contributor waits on that run. A push to `main` runs everything, so it should cost what peer projects' `main` builds cost. Medians of their last 30 green `main` runs, measured 2026-12-05: Zed's `run_tests` 10.7 minutes, ruff's 11.5, opencode's `check-test` 7.7, uv's 20.0. Each of those runs on paid or third-party runners of 4 to 32 vCPU; Taji runs on GitHub's free 4-vCPU runners alone, and Deno, the one large Rust peer on standard runners, takes 77 minutes a pull request.

## Decision

- **Targets.** A pull request's suite finishes in 15 minutes or less. A push to `main` finishes about as fast as those peers'. Both are measured once the caches are warm; no measurement is claimed here.
- **Pull requests** test on Linux what the change can break, and run Windows clippy when they change Rust: `.github/scripts/changes.py` picks the crates and their dependents (nextest's `rdeps()`), and every TypeScript test when one could break. This is Zed's pattern. A break the narrowing misses, such as one under the whole workspace's feature unification, surfaces on `main`. A newer push to a pull request cancels its run; no run on `main` is cancelled.
- **`main`** runs everything on each commit, with Windows clippy and TypeScript, and is the only writer of the Actions build cache. No later push cancels it, so any commit that passed can be released.
- **macOS and Windows tests** are not on pull requests. `platforms.yml` runs them nightly and before a release: macOS in one test job, since GitHub's macOS runners are scarce (on 2026-12-22, 25 of 40 macOS jobs got none), Windows in three shards of one build. A dispatch takes an earlier commit's macOS tests when only the version and `CHANGELOG.md` changed since: they are a release's longest job, and its version commit gives them nothing new to find. A release dispatches `platforms.yml` as three runs, one for each macOS job and one for the rest: GitHub reruns a job only once its run has ended, and on 2026-12-23 a macOS job that got no runner waited 44 to 58 minutes for the others.
- **A release reruns no test that `main` and the nightly proved on that commit**, as Codex, uv and VS Code do (Zed, opencode and Deno rerun). `release.yml` requires a green `ci.yml` run and every part of `platforms.yml` green on the same SHA, signs the packages those runs built and gated, and adds what nothing else covers: a launch of each signed installer's kernel.
- **No timing.** No workflow passes or fails on a speed: a shared runner's timings are noise. They are measured by hand.
- **Retries.** `retry.yml` reruns a job GitHub gave no runner, never a failed test.
- **Test rules.** A test that runs past 90 seconds is killed. Each test gets one retry, and one that passes only on its retry fails the run as flaky: a flaky test is fixed at its cause. No test touches the network: an egress block enforces it on Linux, in `test-linux`, `test-extras`, `test-ts`, `scenes` and `docs`; macOS and Windows have no such block.
- **Caches.** sccache on an S3 bucket at Railway is shared by `main`, dispatches and pull requests from this repository, as Zed does, so the C and C++ dependencies (DuckDB through `bundled`, aws-lc) compile once per OS and rustc version, not on every run. A run without the key, a fork's or Dependabot's pull request, compiles uncached on its runner.
- **Contributors.** Outside pull requests are accepted. An outside contributor's every run waits for a maintainer's approval.

## Alternatives

- The full suite on every pull request: too slow; the old setup took 37 to 60 minutes or more.
- macOS and Windows on every pull request: Zed runs them there on paid runners; on free runners they would take a pull request far past 15 minutes. opencode keeps them off pull requests.
- Rerunning every test at release: redundant with `main` plus the nightly.
- Paid, bigger runners: declined.
- A merge queue, running everything before the merge, as Zed, Biome and Bun do. It ran from 2026-12-09 to 2026-12-23: with two maintainers every one of the last 28 merges bypassed it, so a commit landed untested and each release needed a dispatch to test it.

## Consequences

- A pull request can pass and turn `main` red: a break its narrowed run missed shows there, and is fixed or reverted before anything else merges. A break only a macOS or Windows test catches still shows up only in the nightly or at release.
- A merge waits for its own narrowed run alone.
- A maintainer reads a red nightly as a platform break before a release finds it.
- A release is blocked until `ci.yml` and every part of `platforms.yml` have passed on its commit, and builds nothing itself.

## Held by

`.github/scripts/changes_test.py`; `.github/scripts/macos_due_test.py`; `ci-pass` required in the `main` ruleset; `.config/nextest.toml`; the `check` job of `.github/workflows/release.yml`, itself held by `engine/crates/taji/scripts/release_test.py`.
