#!/usr/bin/env bash
# The pane gate: a written pane in Taji's window. Under a fresh `mktemp -d` outside the repo, `KERNEL` (default the
# workspace's debug `taji`) boots headless on state, store and Taji home there, with two new desks (so the window opens
# on a desk and not the welcome). Rows of `ui/walk/frame/pane.ts` in Taji's window, every write and `add_pane`
# through the wire on the kernel's `local` token (`GATE_TOKEN`; the page's cannot write): `gatepane`
# (`ui/walk/frame/written/gatepane/`: no `[process]`, a pane reading its props and calling `definePlugin`, `useProduct`,
# `useRows`, `useNode` and `read`, drawn in a table of its own `./table`) is written as `gatepane@1` and its pane,
# added to the desk, mounts with no relaunch from its `1/plugin.js` and draws that table; its frame's `fetch` of the
# kernel's origin fails on `connect-src`; `gatepane@2`, other text, replaces its frame with no relaunch from `2/plugin.js` and
# draws what version 1 kept under `plugin.gatepane.kept`, and the count (`usePaneState`) and rows' offset (a labelled
# `useScrollRegion`) version 1 was left at, its pane holding a frame throughout (two while version 2 loads unseen), never a
# sentence, and no 50 ms capture of its box one flat colour; the last capture of version 1 and the first of version 2 are
# written under `$SEAT_SHOTS` (default `$TMPDIR/seat-shots.<pid>`); `gateloop` (`ui/walk/frame/written/gateloop/`), a pane
# that never yields after its first paint, leaves the page answering `page.evaluate` inside 2 s, and `gate_tick`'s pane
# (`ui/walk/frame/written/gate_tick/`, an id holding `_`), its count up each animation frame, still counting in its own
# frames process on `gate-0tick.localhost`; within 9 s of its loop
# `gateloop`'s pane says "<plugin> stopped responding, so Taji stopped it.", as its health's `window` row does, and its
# Restart mounts it again in a new frames process; `gateask`, a button calling
# `ask`, drafts its text and chip in the composer on a real click, and nothing is sent. The window's close quits
# Taji; the kernel is then stopped by its PID. It needs the network (each write lays the checkers from npm). Builds
# `@taji/window`; the mount budget (`ui/walk/frame/budget.ts`, `written/stopwatch/`) packs the fixture as `stopwatchpk`
# (under `TAJI_PLUGINS`, on `echo`'s program, which a packed plugin needs) and writes the same source as `stopwatch`, then
# times each pane's mount and the written one's remount: the row passes at 1.25 (mount) and 1.5 (remount) of the packed mount p50 (`echo` is built
# by the caller as well). The fork rows (`ui/walk/frame/fork.ts`) run on a second kernel, on new dirs with `plugins/samplefeed`
# linked as `market_kernel.sh` links it and `TAJI_CLOCK` standing at Friday 2026-12-04 15:30Z: `write {from: "ticket"}` is
# refused `not_forkable`, `write {from: "chain"}` seats `gatechain@1`, its table draws as Taji's chain's beside it, in text
# and within 0.5% of pixels a channel more than 2/255 apart (both captures kept under `$FORK_SHOTS`, default
# `$TMPDIR/fork-shots.<pid>`, when not), a real click on a row's Bid (its `[ui] trades`) stages a draft on a paper (not
# live) account whose ticket's `actor` is `{pane: {plugin: "gatechain", …}}` and the pane says "Staged in your ticket",
# and its row reads not diverged; it needs `.python` (`TAJI_PYTHON`, whose standard library a plugin's sandbox can read).
# The order rows (`ui/walk/frame/order.ts`) boot that kernel again on its dirs, on the wall's clock and a new desk, and
# run in the window it starts (`ui/window`), keyed, the one holding the by-hand token: the walk drives it through its
# main process's inspector (`SIGUSR1`) and stops it by its PID. `gateorder` (`ui/walk/frame/written/gateorder/`,
# `[ui] trades`) is written, and a real click on its Place stages then places on its picked paper account, approvals
# off, parking an approval naming the pane (`pane` set, `agent` null, D6's `why`); Place again is 429 `approvals_full`;
# `approvals/<id>/approve` from its frame is refused 403, nothing leaving the window; the window's Approve sends it, the
# order's source `Human`. Caller must build `@taji/ui` (before `taji-open`) and `taji-open`. The temp dir is removed on exit.
# Exit code = FAIL count.
ROOT=$(cd "$(dirname "$0")/../../../.." && pwd)
. "$ROOT/engine/crates/taji/scripts/boot.sh"
TARGET=${CARGO_TARGET_DIR:-$ROOT/target}
KERNEL=${KERNEL:-$TARGET/debug/taji}

FAILED=0
N=0
check() { # <ok?> <what>
  N=$((N + 1))
  if [ "$1" = 0 ]; then printf '%2d PASS  %s\n' "$N" "$2"
  else printf '%2d FAIL  %s\n' "$N" "$2"; FAILED=$((FAILED + 1)); fi
}
skip() { printf '   SKIP  %s\n' "$1"; }
# verdicts <log> <script>: each `PASS|FAIL|SKIP  <words>` line of a walk script as a row; none at all is a FAIL.
verdicts() {
  while IFS= read -r said; do
    case "$said" in
      "PASS  "*) check 0 "${said#PASS  }" ;;
      "FAIL  "*) check 1 "${said#FAIL  }" ;;
      "SKIP  "*) skip "${said#SKIP  }" ;;
      *) echo "    $said" ;;
    esac
  done < "$1"
  grep -q '^\(PASS\|FAIL\)  ' "$1" || check 1 "$2 said no verdict: $(tail -1 "$1")"
}
say() { printf '\n== %s\n' "$*"; }
verdict() { echo; echo "VERDICT: $([ "$FAILED" = 0 ] && echo PASS || echo "FAIL ($FAILED)")"; exit "$FAILED"; }
PID=""
stop() {
  [ -n "$PID" ] && kill "$PID" 2>/dev/null && wait "$PID" 2>/dev/null
  PID=""
  return 0
}

OUT=$(mktemp -d "${TMPDIR:-/tmp}/pane.XXXXXX")
trap 'stop; rm -rf "$OUT"' EXIT
STATE=$OUT/state; STORE=$OUT/store; HOME_DIR=$OUT/home; PLUGINS=$OUT/plugins
mkdir -p "$STATE" "$STORE" "$HOME_DIR/skills" "$PLUGINS"
export TAJI_NO_UPDATE_CHECK=1 TAJI_NO_REPORT=1 TAJI_STATE_DIR=$STATE TAJI_STORE_DIR=$STORE TAJI_HOME=$HOME_DIR TAJI_PLUGINS=$PLUGINS
export RUST_LOG=${RUST_LOG:-info,taji=info}

say "build: @taji/window"
case "$OUT/" in "$ROOT"/*) false ;; *) true ;; esac
check $? "the temp dir $OUT is outside $ROOT"
[ "$FAILED" = 0 ] || verdict
(cd "$ROOT/window" && bun run build) > "$OUT/build-window.log" 2>&1
check $? "build @taji/window: $(tail -1 "$OUT/build-window.log")"

say "pack: stopwatchpk"
FIXTURE=$ROOT/ui/walk/frame/written/stopwatch
mkdir -p "$PLUGINS/stopwatchpk/ui" \
  && { sed 's/stopwatch/stopwatchpk/g' "$FIXTURE/taji-plugin.toml"; printf '\n[process]\nrun = ["echo"]\n'; } > "$PLUGINS/stopwatchpk/taji-plugin.toml" \
  && sed 's/const ID: string = "stopwatch"/const ID: string = "stopwatchpk"/' "$FIXTURE/ui/plugin.tsx" > "$PLUGINS/stopwatchpk/ui/plugin.tsx" \
  && cp "$TARGET/debug/echo" "$PLUGINS/stopwatchpk/" \
  && (cd "$ROOT" && bun run ui/pack.ts "$PLUGINS/stopwatchpk") > "$OUT/pack.log" 2>&1 \
  && [ -s "$PLUGINS/stopwatchpk/ui/index.js" ]
check $? "stopwatchpk packs: $(wc -c < "$PLUGINS/stopwatchpk/ui/index.js" 2>/dev/null | tr -d ' ') bytes of ui/index.js $(tail -1 "$OUT/pack.log")"
[ "$FAILED" = 0 ] || verdict

say "boot"
taji_boot "$STATE" "$OUT/boot.log" "$KERNEL"
[ -n "$TOKEN" ]; check $? "the kernel answers on its port"
[ -n "$TOKEN" ] || verdict
post() { curl -s -o "$OUT/$1.json" -w '%{http_code}' -H "x-taji-token: $TOKEN" -H 'content-type: application/json' -X POST "localhost:$PORT/verb/$2" --data-binary "$3"; }
post desk-one desks/new '{"name": "One"}' > /dev/null
code=$(post desk desks/new '{"name": "Pane"}')
# field <file> <js expression of j>: the JSON file's member, empty when it has none.
field() { bun -e "const j = JSON.parse(require('fs').readFileSync(process.argv[1], 'utf8')); console.log($2 ?? '')" "$1" 2>/dev/null; }
DESK=$(field "$OUT/desk.json" 'j.desk')
curl -s -H "x-taji-token: $TOKEN" "localhost:$PORT/read/desk/$DESK/layout" > "$OUT/layout.json"
CHART=$(field "$OUT/layout.json" 'j.panes[0]?.paneId')
[ "$code" = 200 ] && [ -n "$DESK" ] && [ -n "$CHART" ]; check $? "two new desks, the second $DESK with its chart pane $CHART: $code"

say "mount, policy, seat, loop"
SEAT_SHOTS=${SEAT_SHOTS:-${TMPDIR:-/tmp}/seat-shots.$$}
(cd "$ROOT/ui" && TAJI_WIRE=$PORT TAJI_BIN=$KERNEL GATE_TOKEN=$TOKEN SEAT_SHOTS=$SEAT_SHOTS bun walk/frame/pane.ts "http://127.0.0.1:$PORT" "$DESK" "${CHART:-1}") > "$OUT/pane.log" 2>&1
verdicts "$OUT/pane.log" pane.ts

# The window's close quit the kernel; it boots again on the same dirs (its desks, its twin) for the budget.
wait "$PID" 2>/dev/null
PID=""
say "mount budget"
taji_boot "$STATE" "$OUT/boot-budget.log" "$KERNEL"
[ -n "$TOKEN" ]; check $? "the kernel answers again on its port"
[ -n "$TOKEN" ] || verdict
# The window opens on the active desk: a new one, away from `gateloop`'s pane, which never yields.
post desk-budget desks/new '{"name": "Budget"}' > /dev/null
BUDGET=$(field "$OUT/desk-budget.json" 'j.desk')
[ -n "$BUDGET" ]; check $? "a new desk $BUDGET for the budget"
(cd "$ROOT/ui" && TAJI_WIRE=$PORT TAJI_BIN=$KERNEL GATE_TOKEN=$TOKEN bun walk/frame/budget.ts "http://127.0.0.1:$PORT" "$BUDGET") > "$OUT/budget.log" 2>&1
verdicts "$OUT/budget.log" budget.ts
stop

say "fork"
TAJI_PYTHON=${TAJI_PYTHON:-$ROOT/.python}
FORK=$OUT/fork
mkdir -p "$FORK/plugins/samplefeed" "$FORK/state" "$FORK/store" "$FORK/home/skills"
cp "$ROOT/plugins/samplefeed/taji-plugin.toml" "$ROOT/plugins/samplefeed/samplefeed.py" "$FORK/plugins/samplefeed/"
cp "$ROOT/engine/crates/taji/src/plugin_dev/keyless.json" "$FORK/state/settings.json"
taji_boot "$FORK/state" "$OUT/boot-fork.log" env TAJI_STORE_DIR="$FORK/store" TAJI_HOME="$FORK/home" TAJI_PLUGINS="$FORK/plugins" \
  TAJI_PYTHON="$TAJI_PYTHON" TAJI_CLOCK=2026-12-04T15:30:00Z "$KERNEL"
[ -n "$TOKEN" ]; check $? "a second kernel, samplefeed linked, its clock standing, answers on its port"
[ -n "$TOKEN" ] || verdict
post desk-fork-one desks/new '{"name": "One"}' > /dev/null
code=$(post desk-fork desks/new '{"name": "Fork"}')
FORK_DESK=$(field "$OUT/desk-fork.json" 'j.desk')
[ "$code" = 200 ] && [ -n "$FORK_DESK" ]; check $? "a new desk $FORK_DESK: $code"
FORK_SHOTS=${FORK_SHOTS:-${TMPDIR:-/tmp}/fork-shots.$$}
(cd "$ROOT/ui" && TAJI_STATE_DIR=$FORK/state TAJI_STORE_DIR=$FORK/store TAJI_HOME=$FORK/home TAJI_PLUGINS=$FORK/plugins TAJI_WIRE=$PORT \
  TAJI_BIN=$KERNEL GATE_TOKEN=$TOKEN FORK_SHOTS=$FORK_SHOTS bun walk/frame/fork.ts "http://127.0.0.1:$PORT" "$FORK_DESK") > "$OUT/fork.log" 2>&1
verdicts "$OUT/fork.log" fork.ts

# The window's close quit the kernel; it boots again on the fork's dirs for the order rows, which run in the window that
# kernel starts, keyed (`order.ts` stops it by its PID). Its clock is the wall's: the window judges an approval's
# `expires_at` by its own, so one parked under a clock standing days back would never show its card.
wait "$PID" 2>/dev/null
PID=""
say "order"
taji_boot "$FORK/state" "$OUT/boot-order.log" env TAJI_STORE_DIR="$FORK/store" TAJI_HOME="$FORK/home" TAJI_PLUGINS="$FORK/plugins" \
  TAJI_PYTHON="$TAJI_PYTHON" "$KERNEL"
[ -n "$TOKEN" ]; check $? "the fork's kernel answers again on its port, on the wall's clock"
[ -n "$TOKEN" ] || verdict
code=$(post desk-order desks/new '{"name": "Order"}')
ORDER_DESK=$(field "$OUT/desk-order.json" 'j.desk')
[ "$code" = 200 ] && [ -n "$ORDER_DESK" ]; check $? "a new desk $ORDER_DESK for the order rows: $code"
(cd "$ROOT/ui" && GATE_TOKEN=$TOKEN KERNEL_PID=$PID bun walk/frame/order.ts "http://127.0.0.1:$PORT" "$ORDER_DESK") > "$OUT/order.log" 2>&1
verdicts "$OUT/order.log" order.ts

stop
verdict
