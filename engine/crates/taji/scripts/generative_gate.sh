#!/usr/bin/env bash
# The generative gate: a milestone's questions answered over the wire with no agent. Usage: generative_gate.sh <row>.
# Each check is a test of `engine/crates/taji-open/tests/headless/generative.rs`, which boots `examples/headless` (the
# kernel with the source `fake` and `plugins/hello` linked, every keyless source off) on its own temp state, store and home, over the
# planted drift `fake` serves (`examples/headless/drift.rs`): twenty symbols that jump and drift up after, with
# earnings, statistics and economic rows on the jumps, and a symbol that gaps every other session, its last still
# forming. Row `m1`: `is-this-real` on a 3% daily rise finds the drift (`more_often`) and a symbol `fake` does not
# list is a gap naming the providers tried; an event reaction on the economic releases reads `insufficient` under
# the floor, a release one period; an earnings hold's window holds each jump, bmo and amc; an analogue of grouped
# listed events reads one period per group with its path; a statistics row stamped late scores nothing before its
# stamp. Row `m2`: a gap day's like days come from `taji.sessions`, `touches` recovers the planted fill rate, the
# path's quantiles stand over the floor and the forming session is `today`, which a read places again; an earnings
# hold shows the implied move off `fake`'s chain. Row `m3`: a breakout swing keeps tonight's one planted breakout and its
# rule follows through more often; a value screen ranks the planted cheap-and-good first and replays its ranking each
# year; an earnings season's table prices each coming report off the chain and its weekly replay finds the score leads
# the drift; a premium study counts the like days that moved more than options priced; a table is cancelled over the
# wire mid-read. Row `m4`: Index day trade on `fake.levels`' planted walls counts each regime side's crossings
# and scores nothing on the row knowable late; the film's call-wall study serves its splits, closest days, today's line, distribution and path lines off the planted wall, the same on a second desk; an alert on FAKE's call wall, its clock pinned short of the
# minute FAKE's second row is knowable by, fires once then, its note naming the operand and its badge; a
# `{tool}` alert on a 1m table fires at the recompute its bound comes to hold, the table's pane closed, and
# neither at its add nor at a planted table's first compute; a watchlist's product and tool columns read each
# listed symbol's newest row, null where it has none; a built-in's badge reads `untested`, still after a
# cancelled study, and the done study's finding after one; and a Desk custom the agent read is listed on the
# approval of its next order alone.
# Row `m5`: the catalog lists every kind with readiness and schema, a desk built from a recipe reads
# back equal, a dry run names who is asked and who would serve and builds nothing, a pane nobody holds builds and reads
# `not_built`, every shipped `## Desk` plans with nothing unbuilt, the earnings-season desk computes its tools, a saved
# playbook is listed, carried and built, and five six-pane builds answer in a median 500 ms beside a running study (ignored in a plain run: a duration).
# Row `m6`: a Rust RSI written answers `<name>@1` and draws the built-in's rows bit for bit; a write that alters an
# expected answer is refused with what was expected and what it got, and one that changes the answer too is told by the
# write, the versions and the events log; a `&str` and an integer
# division where a plot takes an `f64` are refused at rustc's line and column, storing nothing; `extern crate std;` and
# `unsafe` are refused at theirs, and `include_str!` by the floor before rustc runs; an endless loop (out of fuel) and
# an allocation that never stops are refused at the write, and past the check's last bar are stored, fault where bound,
# and leave a second custom's rows; a stored AssemblyScript version faults `compile` saying to rewrite it in Rust;
# `hello_rsi` serves the built-in's rows; then the performance table (`taji-script`'s `perf::the_performance_table`, a
# release build), printed.
# Row `m7`: the agent's write of a Python backend declaring `polars` and `pandas` that scores `bars` with both answers
# `<id>@1` and seats it, its files read back beside the `requirements.lock` its write resolved, and its product serves
# rows the kernel stamped: `knowable_utc` the bar it consumed, `version: "1"` (the version's number, not the
# manifest's) and `stated: false`; `read/plugins` lists it `written` with its layer, its catalog rows `yours`; a second
# write changing only its source lays nothing new, each write's seconds printed, the first cold and the second warm. A type error, a lint error and an undeclared import are each 422 at
# their line, a package the registry lacks 422 naming `packages`, a fixture that cannot be halved 422 naming `prefix`,
# a stale `base` 409 with the head, an edit with one bad replacement 400 changing nothing, and the page's token is
# refused all four verbs. A read that throws frames its health with a fault at its line (its seconds printed). A
# written product's badge reads `untested`, then a study's verdict, as the docked table folding it does. An order
# staged after the agent read it lists `<id>@N` on its approval, the next one nothing. A written source reaching a
# stand-in vendor on loopback (`tests/headless/vendor.rs`, which records each connection's request) is seated by the write alone,
# names its host on `read/plugins` and on the next order's approval, says a host a new version adds, and is stopped by
# the `local` token's disable, which the agent's token is refused; one with an expected answer off the vendor's recorded
# body is held to it as `m6`'s indicator is, a live read still asking the vendor; its `history` fetches the stand-in through its
# proxy, and a second port it did not declare records nothing. A keyed source's key, typed through the sheet (the
# agent's post of it 403 `secret`), reaches the stand-in on its `GET`s alone, its hello holding a marker; toward an
# undeclared host, on a `POST` or on a websocket the relay sends nothing. `read/link/forms` names its host. A
# manifest with `posts`, a core product, a verb, a wildcard or an address, a first-party id, a `lock`, a URL among
# its packages, a `package.json` with `scripts` or a `file:` dependency, a `.npmrc` or a `tsconfig.json` is 409
# `manifest`, storing nothing. A pushed row is not served as of before its receipt; a study of backfilled rows leads
# with the stated label and its badge reads on the source's times; relaunched, its count since Keep is the pushed
# rows' alone. The same in TypeScript on Bun: a backend declaring `@uwdata/flechette` in its `package.json` is
# seated, its `bun.lock` read back and reused; a type error, a lint error, `node:fs`, a package its declared one
# depends on and an undeclared one are each 422 at their line, with the rest of the refusals above; a source reads
# the stand-in through its proxy by `socket()` and a keyed one sends its key on its `GET`s alone, the relay refusing
# the rest, a websocket's refusal read in its log; a keyed sub's chunked answer pushes rows before it ends. A pane
# beside a Python backend, its `d3-format` declared in `package.json`, passes both languages' checkers and the
# backend's fixture steps, its bundle kept and the product it reads served; a type error in `main.py` and one in
# `ui/plugin.tsx` are each 422 at their line. It runs
# `.python` (`make setup`) under the sandbox and needs the network: each write lays the checkers, `scorer` its
# packages and each source certifi, from PyPI, and each TypeScript write the checkers and its packages from npm.
# Row `m8`: the agent writes `minutes@1` and docks a table over its product of BOOM, which reads `live`; edits to `@2`,
# then to `@3`, whose read of BOOM throws; the pane reads `fault` with the throw's sentence, health still `live`; `seat {version: 2}`
# puts it back to `live`, no stored row or version changed; the plain page token is refused `seat` 403 `hand`; `write
# {from}` makes `copied@1` reading `from: "minutes@3"`. The by-hand page token's seat is `taji`'s
# `wire::tests::heavy_the_by_hand_page_token_seats`: the window key that buys it reaches only the window the kernel starts.
# Needs `.python` and the network, as `m7`.
# Row `m9`: a written pane: `gatepane`, `ui/plugin.tsx` drawing its own `./table` and no `[process]`, written
# answers `gatepane@1`, its row carries `ui` and `layout/add_pane` admits its kind, which it refused before; its
# entry importing `lodash` is 422 at `ui/plugin.tsx`'s line and column, storing nothing; its frame document's
# import map is the runtime's (`react`, `react/jsx-runtime`, `react-dom`, `@taji/plugin`, `/chart`, `/kit`), every URL
# the document names is 200, and its one bundled entry imports nothing bare outside the map; `pane_package`: a pane
# declaring `d3-scale` and drawing a kit `Table` in a kit `Dialog` is written, seated and served with d3 bundled in,
# and one declaring `react` is 409 `manifest`; 20 warm writes of it, each a changed
# source, print their p50, p95 and slowest, which is at most 200 ms; a fault posted on the page's token as the
# window posts one reads back in its health at `ui/table.tsx`'s line within 2 s; `pane_phone`: on the phone's door,
# under a live frame key, a written plugin's frame, mark and icon are each the 404 of an id nobody holds and an
# installed one's frame is 200, while the first door frames the written one (a lib test: a headless kernel opens no
# phone's door without a Tailscale link). It needs the network (each write lays the checkers from npm) and the page
# built (`pnpm --filter @taji/ui build`: the frame runtime is in its bundle).
# Row `m14`: every playbook `read/playbooks` lists runs on its planted case, each on a Desk of its own, to an answer
# whose cards state costs, survivorship, the fixed line, their variant and each horizon's distinct days, a listed one
# with no planted case failing by its id; a Desk read and `fake`'s headlines carry `x-taji-untrusted` and its bars
# none; `read/recorder` answers the store's bytes on disk once it holds `fake`'s bars.
# Row `m18`: a table kept `pre_open` reads its `due` and is computed again once the clock passes 09:00 New York on a
# session day, not before; a sided study's card is net of `fake`'s spread; with `recorder_tape` naming SPY and no
# window, the kernel on `plugins/samplefeed` keeps SPY's quotes a row a second, `depth` and `trades` refused, and
# `get/quotes?…&tape=1s` reads them off the store (`.python`; the tape's bytes a row printed).
# Needs cargo; builds the example and the suite.
# Exit code = FAIL count.
ROOT=$(cd "$(dirname "$0")/../../../.." && { pwd -W 2>/dev/null || pwd; })
export "$(bash "$ROOT/.config/test_clock.sh")"
GATE=$(mktemp -d)
trap 'rm -rf "$GATE"' EXIT

FAILED=0
N=0
check() { # <ok?> <what>
  N=$((N + 1))
  if [ "$1" = 0 ]; then printf '%2d PASS  %s\n' "$N" "$2"
  else printf '%2d FAIL  %s\n' "$N" "$2"; FAILED=$((FAILED + 1)); fi
}
verdict() { echo; echo "VERDICT: $([ "$FAILED" = 0 ] && echo PASS || echo "FAIL ($FAILED)")"; exit "$FAILED"; }

case "$1" in
  m1) TESTS="is_this_real event_reaction earnings_hold analogue look_ahead" ;;
  m2) TESTS="gap_day earnings_implied_move" ;;
  m3) TESTS="breakout_swing value_screen earnings_season premium table_cancel" ;;
  m4) TESTS="index_day_trade call_wall_study product_alert tool_alert watch_columns badge origin" ;;
  m5) TESTS="catalog_and_shipped_desks desk desk_dry_and_not_built earnings_desk playbook_write desk_budget" ;;
  m6) TESTS="a_written_and_a_plugins_rsi_draw_the_builtins_rows expected_indicator an_escape_or_a_type_error_is_refused_at_its_place a_runaway_or_a_leak_faults_alone assemblyscript_custom" ;;
  m7) TESTS="backend_write backend_refused health_throw untested_then_tested origin_on_order expected_source source_seated source_proxy source_keyed a_written_source_streams_a_keyed_http_answer manifest_refused stated_times ts_backend ts_refused ts_source pane_python" ;;
  m8) TESTS="repair" ;;
  m9) TESTS="pane_write pane_refused pane_package pane_write_budget pane_fault" ;;
  m14) TESTS="every_shipped_playbook_runs untrusted_stamp recorder_bytes" ;;
  m15) TESTS="card_nets_costs value_screen every_shipped_playbook_runs untrusted_stamp" ;;
  m17) TESTS="card_nets_costs value_screen every_shipped_playbook_runs untrusted_stamp" ;;
  m18) TESTS="kept_pre_open card_nets_costs tape_kept_with_no_pane" ;;
  *) echo "usage: generative_gate.sh m1|m2|m3|m4|m5|m6|m7|m8|m9|m14|m15|m17|m18" >&2; exit 1 ;;
esac

(cd "$ROOT" && cargo build -p taji-open --example headless > "$GATE/build.log" 2>&1)
ok=$?
check $ok "cargo build -p taji-open --example headless"
[ $ok = 0 ] || { tail -30 "$GATE/build.log"; verdict; }

FILTERS=$(for t in $TESTS; do printf 'generative::%s ' "$t"; done)
# shellcheck disable=SC2086 # one filter per word
(cd "$ROOT" && cargo test -p taji-open --test heavy_headless -- $FILTERS --exact --include-ignored --show-output > "$GATE/test.log" 2>&1)
for t in $TESTS; do
  grep -q "^test generative::$t \.\.\. ok$" "$GATE/test.log"
  check $? "generative::$t"
done
[ "$FAILED" = 0 ] || sed -n '/^failures:$/,/^test result/p' "$GATE/test.log"

if [ "$1" = m7 ]; then
  grep '^health_throw:' "$GATE/test.log"
  check $? "health_throw printed its seconds"
  for runtime in python bun; do
    grep "^backend_write $runtime:" "$GATE/test.log"
    check $? "a backend's write on $runtime printed its cold and warm seconds"
  done
fi

if [ "$1" = m8 ]; then
  (cd "$ROOT" && cargo test -p taji --lib wire::tests::heavy_the_by_hand_page_token_seats > "$GATE/hand.log" 2>&1)
  grep -q '^test wire::tests::heavy_the_by_hand_page_token_seats \.\.\. ok$' "$GATE/hand.log"
  ok=$?
  check $ok "wire::tests::heavy_the_by_hand_page_token_seats"
  [ $ok = 0 ] || tail -30 "$GATE/hand.log"
fi

if [ "$1" = m9 ]; then
  grep '^pane_write_budget:' "$GATE/test.log"
  check $? "pane_write_budget printed its p50, p95 and slowest"
  grep '^pane_fault:' "$GATE/test.log"
  check $? "pane_fault printed its seconds"
  PHONE=wire::tests::remote::the_phones_door_frames_no_written_plugin
  (cd "$ROOT" && cargo test -p taji --lib -- "$PHONE" --exact > "$GATE/phone.log" 2>&1)
  grep -q "^test $PHONE \.\.\. ok$" "$GATE/phone.log"
  ok=$?
  check $ok "pane_phone: the phone's door frames no written plugin"
  [ $ok = 0 ] || tail -30 "$GATE/phone.log"
fi

if [ "$1" = m6 ]; then
  (cd "$ROOT" && cargo test --release -p taji-script --lib perf::the_performance_table -- --ignored --nocapture > "$GATE/perf.log" 2>&1)
  ok=$?
  grep '^|' "$GATE/perf.log"
  check $ok "perf::the_performance_table"
  [ $ok = 0 ] || tail -30 "$GATE/perf.log"
fi
verdict
