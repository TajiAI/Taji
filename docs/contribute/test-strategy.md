# How Taji tests

Each test proves one behaviour at the cheapest layer that can show it, and gets the same answer on any machine, at any load, on any day. A test whose result depends on how fast the machine runs is a bug in the test, fixed at its cause, never by a longer wait or a retry. This page says why, and what that asks of a test you write; [Testing](testing.md) says which checks a change needs, and [How Taji is built, tested and released](ci.md) says how CI runs them.

```mermaid
flowchart LR
    unit["Unit: cargo, bun<br/>every PR"] --> wire["Kernel over the wire<br/>every PR"]
    wire --> gates["Gates<br/>nightly"]
    gates --> scenes["Scenes in a browser<br/>at a release"]
    scenes --> walks["Walks and live legs<br/>by hand, never in CI"]
```

Cheapest on the left: a check belongs as far left as it can go.

## Which layer does a check belong in?

The lowest one that can show the behaviour. The kernel computes and clients draw ([0001](../decisions/0001-kernel-computes.md)), so a figure with trading meaning is proven by a kernel test over the wire, not by reading it off a page. A pane's logic (what a press does, which state follows) is a bun unit test in Happy DOM. A real browser earns its cost only where nothing cheaper sees the behaviour: layout (sizes, overflow, tap targets), and whether the page runs in WebKit, WebGPU and WebGL at all. A scene reaches its state by setting it when it loads, not by clicking through the app first: every click is a step a stalled browser can lose.

A behaviour that only a macOS or Windows runner shows is a gate on the nightly ([0011](../decisions/0011-ci-tests-what-a-change-can-break.md)). Move what a cheap unit test can hold out of a gate and into nextest, so a pull request sees it.

## Which stage does a test run in?

Rust tests run in two stages, each a nextest profile: `unit` runs every test that boots no kernel process, spawns no process and compiles no script, and `heavy` runs the rest. A test, a module on its path or its test target is heavy when its name starts `heavy_`. `make test-unit` is stage 1 and `make test-heavy` stage 2; `make test-unit test-heavy`, `make test-changed` and every CI test shard, Linux, macOS and Windows, run `unit` first and skip `heavy` when it fails, so a deterministic failure surfaces minutes before the heavy tests would finish.

Code holds the line, not review. Each seam (a kernel boot in `taji-open`'s tests, a plugin spawn in `taji-host`, a script compile, a run of `rustc` or a wasm compile in `taji-script`) calls `taji_types::stage::heavy`, which under `unit` in a debug build prints `heavy seam under the unit profile`, the test's name and a backtrace, then exits the process; it exits because a panic on a spawned thread or task is lost. The fix is the prefix. A test that carries it without reaching a seam costs only its own latency.

A kernel served in-process over loopback is `unit`: it is deterministic and starts no process. A real-clock wait is no stage either, but a defect, fixed as [What makes a test deterministic?](#what-makes-a-test-deterministic) says; a real clock that legitimately runs lives in a kernel or plugin process, already heavy.

## What makes a test deterministic?

A test may depend on time only as a hang guard: a deadline so far above any real wait that a correct run never approaches it. In Rust a helper that polls its condition names that guard once (60 seconds), and nextest kills any test at 90 seconds anyway (35 on CI's Linux); bun's `--timeout 90000` does the same for TypeScript.

Everything else that leans on time is a defect, with one fix each:

- **A sleep standing in for an event.** Wait on the event: a channel, a notify, the condition polled under the hang guard.
- **A short deadline on a wait.** A slow machine trips it. The wait becomes the event, or the deadline becomes the hang guard. `no_test_is_judged_by_the_real_clock` refuses one in Rust, and an elapsed time held under a bound; where the limit is itself what is tested, a line over the test says so: `// real time: <why>`.
- **"Nothing happens within N ms".** On a slow machine it passes for the wrong reason. Prove the absence by order: send a later marker that must arrive after the absent thing would have, and assert the marker comes first.
- **An asserted duration.** It measures the machine. Delete the bound and keep the behaviour; speed is not a unit test.
- **A product timer under real time** (a backoff, a ping deadline, a venue's bound, a debounce). The constant becomes a field whose default is the production value; the test sets it small and asserts the event it causes (the timeout error, the restart), not how long it took. Where nothing real is in flight, a paused clock (`start_paused`, fake timers inside `act`) is the same fix; over a real socket or child process a paused clock jumps ahead of the I/O, so use the field.
- **An animation's timer.** It lands after the test's last `act` on a slow runner. `registerDom` prefers reduced motion; a test that asserts the motion calls `reduceMotion(false)` and plays it with `played`.
- **The wall clock or calendar.** The next section: every test runs on a simulated clock.
- **Shared state between tests.** Each test takes its own temp dirs, port 0, its own environment. On macOS and Linux each nextest run has a temp directory of its own (`.config/test_tmp.sh`), so what a test leaves there is removed by the first run a day later.

A scene's page runs on a held clock (`holdClock` in `ui/mock/app/play.ts`): its `Date`, timers and frames move only when the harness steps them, a frame at a time, each frame's requests answered and drawn before the next, so a page's timer (a notice closing after 6 s) fires after the same acts on any machine. A browser step waits on the page's state through steps of that time, never on a wall clock: a wait that is never met is refused by name after `HANG_MS` of the page's time, and a wait on the browser alone (a load, an image, a click) at the same hang guard of real time. `networkidle` and `waitForTimeout` are out; Playwright's own docs call both flaky. Two scripts time on purpose, as what they measure: `stall.ts`, a speed budget, and `check.ts`, the draw and budget steps of `taji plugin check`.

## What time is it in a test?

Noon in New York on Wednesday 16 December 2026, always. No test runs on the real clock: a suite that passes at noon and fails in CME's 17:00 ET break, at a weekend or on a holiday tests the calendar. One did: four tests bought a future through the simulator on the real clock, passed for months, and failed 0.5.0's release run because it fell in that break.

- **Rust.** Nextest's setup script (`.config/test_clock.sh`) sets [`TAJI_CLOCK`](../reference/configuration.md#taji_clock) for every test and the kernels it boots. Time flows from there, and ids count up from the pin: an id's order is not its time's, and every run mints the same ones, so a scratch directory comes from `tempfile`, never named by an id. Read the time through `taji_types::clock`: clippy refuses any other read, and a debug test that reads it with no pin ends there, saying so. `cargo test` has no setup script: use nextest, or first `export "$(bash .config/test_clock.sh)"`, as the gates' `boot.sh` and each CI job that runs it do; `ui/src/boundaries.test.ts` fails a job or a script that does not.
- **TypeScript.** Each `bunfig.toml` preloads `packages/kit/test/clock.ts`, which holds `Date` still at that instant and again before any test that finds the real one, and `performance.now()` with it; `ui/src/boundaries.test.ts` fails a suite without it. `registerDom` holds every delayed timer too, or one the page sets (a call's timer, a draft's save) fires between a test's steps on a slow machine. A test of what a timer does drives it with `jest.useFakeTimers()`, or with that file's `fakeTimers()` where streams must still wake their readers, which they do on an animation frame, and one of a fade with `played`.
- **Python.** A plugin reads `taji.now()`, never `time.time()` or `datetime.now()`: the pin reaches it alone, and `ui/src/boundaries.test.ts` fails a plugin that does otherwise. A gate's check that compares a kernel's stamp with now reads it too.
- **A test about another moment** (a session's open, a half day, a roll) sets that moment itself: a `VirtualClock`, `TAJI_CLOCK` on the kernel it boots, or `setSystemTime`.

A test that fails at some hour is fixed by pinning what it reads. Never rerun it at a better hour, skip it by the clock, or step around the refusal that caught it.

## When is a new check a new test?

When it proves a new rule. A new input to a rule that a test already proves is a row of that test's table; one more fact of an act a test already performs is an assertion in it. The suite reached 12,000 Rust tests by writing one function per input: 20 of them refused an unknown member, each on another route. Every test is compiled into one program per crate on one core, so a copy costs each pull request, not just its reader.

The workspace holds at most 7,500 `#[test]` functions, and CI's lint refuses one more. The number does not rise as Taji grows: a feature that brings new rules joins tests that share one, in the code it touches.

- Facts that follow from one another (an order held, sent, filled, read back after a relaunch) are one test of that flow: each step's assertions stand right after its act, name the step, and come before the next act. A check that nothing was sent stands at its own step, ahead of one that does send and proves the path was live.
- A row carries a short name, and every assertion in the loop prints it: a failure must say which row. Where a row waits on something, print the name before the wait, since a hang prints nothing after.
- Each row holds its own exact expected value. Never weaken `assert_eq!(err, X)` to `is_err()` so that rows share a shape.
- A test stays apart when its failure would mean something else: another rule, another stage, another process-wide state (a `static`, an environment variable, a notice given once). Two rules that share only a set-up are two tests.

## How do you know a test still tests something?

A bug fix lands with a regression test, or a row of one, seen failing before the fix. A test you rewrite to wait on an event, or to drive a field instead of a clock, is checked the same way: break the behaviour it covers for one run, watch it fail, put it back. A test that cannot fail proves nothing, and one that asserted the wrong value locks the bug in: the intent-id test asserted the polluted id 3, so it passed over the bug it was written to catch.

Joining or deleting tests can lose a check while every test stays green, so a cut is measured. `cargo mutants` plants faults in the files those tests cover, the same faults before and after, and none caught before may be missed after; one that is missed is a row to write. The cut from 8,601 Rust tests to 7,172 was measured over 15 groups of order, broker and security code: 64 faults missed before, 19 after, each of the 19 among the 64.

## What does a change to order code have to beat?

The last release. Its own tests and a review against its own spec share its author's understanding, so they agree with it where it is wrong. Before a change to what sends, changes, cancels or settles an order merges, a reader who did not write it, a person or an agent, is given the code and told to break it: an answer that never comes, a second press, a fill between two steps, a relaunch in the middle of a send. Each attack is a test, run on the change and on the last release ([how](testing.md#by-what-you-changed)):

- The release passes and the change fails: it does not merge, however small it is.
- Both fail: an old fault, fixed in a change of its own.
- The release fails and the change passes: the fix's regression test.

When each round still finds a new fault, the change comes out and is designed again. One did: 695 lines about lost broker answers passed three rounds of review against their spec and merged, then failed 16 cases that 0.5.3 passes, among them a second press on Close that sold twice. They were taken out before a release carried them.

## What happens when a test flakes?

Nextest gives each test one retry, and a pass on the retry fails the run as flaky. The test is fixed at its cause. Taking it out of CI while the fix is written is allowed only with a line naming it, removed by the commit that fixes it. A red nightly is read before the next merge: the gates that run only there go unseen otherwise.

## How is a load-sensitive test found?

On purpose, before a runner finds it. The `stress` profile in `.config/nextest.toml` runs 64 tests at once with no retry, four per core on a 16-core machine and more on fewer, the load a slow shared runner gives:

```sh
cargo nextest run --workspace --profile stress
```

Its first run over the workspace failed 5 of 9256 tests, four of them on time. One, `a_process_that_never_reads_holds_at_most_8_answers`, expected the plugin to be cut off after its ninth unanswered ask, and got the kernel's 5-second ask timeout first:

```text
left: (504, "timeout", "flood did not answer in 5 s")
right: (502, "plugin_exited", "flood exited (sent 9 asks in a row past its 8 unanswered or untaken)")
```

The race was always there; a fast machine hid it.

Where you suspect one timer, prove it: hold the test open at the step where it would fire, for longer than it takes. The test then fails every time, and passes under the same hold once fixed; then take the hold out. A Windows run for 0.5.4 failed because the voice bar's 1 s timer fired between two steps of a test that took 1.1 s, and the test held open for 1.6 s failed on any machine.

## What does CI not test, and why?

- **Speed.** A hosted VM times its own CPU and virtual GPU, not yours, so no test asserts a duration.
- **Pixels.** They depend on the machine and the browser build, so no pixel baseline is committed; a plugin's `check` holds structure and writes shots for a person to look at.
- **Vendors.** No test touches the network. A provider's live legs need its key and run by hand; never pass `-- --ignored` across a workspace, since the vendor legs rest a paper order wherever a key is found.
- **A real iPhone.** Checked by hand; the scenes run Playwright's iPhone WebKit.

## How do the docs' examples stay true?

Each example is captured, not written: `make docs-capture` runs it against a kernel at a pinned instant, and `capture.json` records each output's SHA-256. The docs test fails when an output and its hash disagree, so an edited output is caught; recapture it instead. Under the pin, a recapture reads the same ids and the same bytes.

## See also

- [Testing](testing.md): which checks a change needs, and their commands
- [How Taji is built, tested and released](ci.md): what CI runs, where, and how tests run there
- [0011. A pull request tests what it can break](../decisions/0011-ci-tests-what-a-change-can-break.md)
- [Writing Taji docs](docs.md): captured examples
