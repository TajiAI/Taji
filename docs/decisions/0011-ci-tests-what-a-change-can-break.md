# 0011. A pull request tests what it can break; the merge queue, main and the nightly test the rest; a release reruns nothing they proved.

Accepted 2026-12-05.

## Context

The first setup ran the whole suite on every pull request and took 37 to 60 minutes or more. Taji takes outside pull requests, and a contributor waits on that run. A push to `main` runs everything, so it should cost what peer projects' `main` builds cost. Medians of their last 30 green `main` runs, measured 2026-12-05: Zed's `run_tests` 10.7 minutes, ruff's 11.5, opencode's `check-test` 7.7, uv's 20.0. Each of those runs on paid or third-party runners of 4 to 32 vCPU; Taji runs on GitHub's free 4-vCPU runners alone, and Deno, the one large Rust peer on standard runners, takes 77 minutes a pull request.

## Decision

- **Targets.** A pull request's suite finishes in 15 minutes or less. A push to `main` finishes about as fast as those peers'. Both are measured once the caches are warm; no measurement is claimed here.
- **Pull requests** run on Linux and test what the change can break: `.github/scripts/changes.py` picks the crates and their dependents (nextest's `rdeps()`), the TypeScript tests that import a changed file (`--changed`), and one shard when narrowed. This is Zed's pattern. A break the narrowing misses, such as one under the whole workspace's feature unification, surfaces in the merge queue, not on `main`. A newer push to a pull request cancels its run; no run on `main` is cancelled.
- **The merge queue** runs everything on the squash commit `main` would become, and merges it only on `ci-pass`, as Zed, Biome and Bun do: `main` is green by construction, never by a pull request's luck. It was added on 2026-12-09, after a pull request whose narrowed run passed turned `main` red (a test reading files, not imports, that `bun --changed` could not select).
- **`main`** builds each commit without testing it again, as the queue just did, and is the only writer of the Actions build cache. Testing it again made three runs of every merge, and the queue's waited 10 to 12 minutes for a runner.
- **macOS and Windows** are not on pull requests. `platforms.yml` runs them nightly and before a release: macOS in one test job, since GitHub's macOS runners are scarce (on 2026-12-22, 25 of 40 macOS jobs got none), Windows in three shards of one build. A dispatch takes an earlier commit's macOS tests when only the version and `CHANGELOG.md` changed since: they are a release's longest job, and its version commit gives them nothing new to find.
- **A release reruns no test that `main` and the nightly proved on that commit**, as Codex, uv and VS Code do (Zed, opencode and Deno rerun). `release.yml` requires a green `ci.yml` run and a green `platforms.yml` run on the same SHA, signs the packages that run built and gated, and adds what nothing else covers: a launch of each signed installer's kernel.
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
- No merge queue, `main` catching what a narrowed run misses: `main` went red after a green pull request, and every later merge inherits the red.

## Consequences

- A pull request can pass and fail in the queue: a break its narrowed run missed stops it there, before `main`. A macOS or Windows break still shows up only in the nightly or at release.
- Each merge waits for one full Linux run.
- A maintainer reads a red nightly as a platform break before a release finds it.
- A release is blocked until `ci.yml` and `platforms.yml` have passed on its commit, and builds nothing itself.

## Held by

`.github/scripts/changes_test.py`; `.github/scripts/macos_due_test.py`; `ci-pass` required in the `main` ruleset; `.config/nextest.toml`; the `check` job of `.github/workflows/release.yml`.
