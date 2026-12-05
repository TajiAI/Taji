#!/usr/bin/env bash
# The web UI's walk: what `ui_gate.sh` does for the routes, this does for the
# PAGE. A keyless headless kernel serves the bundle, the script plays the agent
# on the wire, and headed Chrome asserts on the DOM the page publishes —
# `data-backend`, `data-bars`, `data-hlines`, the glass, the axes — plus one
# non-blank colour count per drawn state, and measures the `echo` round trip
# (`add_annotation` to `data-hlines` change), and stalls the kernel (SIGSTOP past the page's 25 s of silence) to see
# `/ws/live` reopen with `since`. Then the real window: Taji's Electron
# main attaches to the same kernel (`ui/walk/window.ts`): WebGPU, the
# allow-list, the CSP, the clipboard, a renderer crash re-minting, a second
# `--form` opening in place without a reload, the first close's one sentence, the
# close leaving Electron and the kernel, `activate` reopening, and the end on
# Quit Taji (on Linux, with no tray, the close quits Electron and `taji quit` the kernel). Screenshots land in `target/ui-walk/`
# for a reviewer's eye and are never diffed; a failed walk leaves the kernel's log there too, `taji-state.log`.
# Non-zero when a step fails.
#
# It does NOT build the kernel: `$KERNEL` (default `$CARGO_TARGET_DIR/debug/taji`, else `target/debug/taji`) as it stands is what runs,
# so the walk never contends for cargo with whoever owns it. Build first if the
# binary is stale. Keyless and off the venue, as a person's first run: a store seeded by `ui/walk/seed.py` (synthetic
# bars ending now), the sim row, and Yahoo, which answers keyless over the seed with its own history and quotes, so bar
# counts, extents and prices are live: a step reads them off the pane, never the seed's. It needs the checkout's Python
# (`make setup` lays `.python`; `TAJI_PYTHON` names another): the sim rests a limit only on a quote stream, here
# Yahoo's, which runs on it.
set -u
WALKED=0
PID=
# Under Git Bash `C:/…`, the one spelling bash, the kernel and a native Python all read.
ROOT=$(cd "$(dirname "$0")/../../../.." && { pwd -W 2>/dev/null || pwd; })
# Windows' `python3` may be the Store's stub: the kernel's own Python, where `python.sh` laid it.
JSON=python3; [ -x "$ROOT/.python/python.exe" ] && JSON=$ROOT/.python/python.exe
PORT=${PORT:-7792}
OUT=$ROOT/target/ui-walk
KERNEL=${KERNEL:-${CARGO_TARGET_DIR:-$ROOT/target}/debug/taji}
# A template, as macOS's bare `mktemp -d` ignores TMPDIR.
STATE=$(mktemp -d "${TMPDIR:-/tmp}/walk.XXXXXX"); LOG=$(mktemp -d "${TMPDIR:-/tmp}/walk.XXXXXX")/taji.log
say() { printf '\n== %s\n' "$*"; }
# No call to the kernel waits forever.
curl() { command curl --max-time 30 "$@"; }
# The kernel gone within 30 s of its quit, else killed: a kernel that will not quit fails the walk by name.
reap() {
  [ -n "$PID" ] || return 0
  for _ in $(seq 1 100); do kill -0 $PID 2>/dev/null || break; sleep 0.3; done
  if kill -0 $PID 2>/dev/null; then echo "FAIL the kernel did not quit within 30 s of ui/quit"; kill -9 $PID; WALKED=1; fi
  wait $PID 2>/dev/null
}
cleanup() {
  local code=$?
  [ -n "${TOKEN:-}" ] && curl -s -o /dev/null -H "x-taji-token: $TOKEN" \
    -X POST "localhost:$PORT/verb/ui/quit" 2>/dev/null
  reap
  # The state dir's log, not $LOG: it holds the exit line the window reads (`stopped` in `window/src/main.ts`).
  [ "$code" -ne 0 ] && [ -f "$STATE/taji.log" ] && mkdir -p "$OUT" && cp "$STATE/taji.log" "$OUT/taji-state.log"
  rm -rf "$STATE"
}
trap cleanup EXIT
die() { echo "FAIL $*"; exit 1; }

[ -x "$KERNEL" ] || die "no kernel at $KERNEL — build it first (this script will not)"
# Named, not left to the kernel's default: a debug kernel looks in the checkout that built it, which may be another.
export TAJI_PYTHON=${TAJI_PYTHON:-$ROOT/.python}
[ -f "$TAJI_PYTHON/sdk/boot.py" ] || die "no Python at $TAJI_PYTHON — make setup lays it (the sim rests a limit only on Yahoo's quote stream, which runs on it)"

say "build the bundle"
(cd "$ROOT/ui" && npx --no-install vite build) || die "the bundle did not build"
(cd "$ROOT/window" && bun run build) || die "the window did not build"

say "seed the store"
# The walk's store is its own and empty (`taji.duckdb`): the seed's bars, then Yahoo's history joins them.
if python3 -c 'import duckdb, xxhash; assert duckdb.__version__ == "2.0.0"' 2>/dev/null; then PY=(python3); else PY=(uv run --no-project --with duckdb==2.0.0 --with xxhash --with tzdata python); fi  # tzdata: Windows has no zone files
"${PY[@]}" "$ROOT/ui/walk/seed.py" "$STATE/store" AAPL MSFT AMD TSLA SPY || die "no seeded store (seed.py needs duckdb==2.0.0 and xxhash, or uv)"

say "boot headless on $PORT"
# A held port would answer for a kernel that is not ours: PORT=<free port> picks another.
[ "$(curl -s -o /dev/null -w '%{http_code}' "localhost:$PORT/")" = 000 ] || die "port $PORT is held by another process (PORT=<free port> to move)"
rm -rf "$OUT"; mkdir -p "$OUT"
# An empty Taji home: nothing installed in ~/.taji reaches the walk.
mkdir -p "$STATE/home"
TAJI_HOME="$STATE/home" \
  TAJI_SYMBOL=equity:AAPL TAJI_HEADLESS=1 TAJI_NO_UPDATE_CHECK=1 TAJI_NO_REPORT=1 TAJI_WIRE=$PORT TAJI_STATE_DIR=$STATE TAJI_STORE_DIR=$STATE/store \
  TAJI_UI_DIR="$ROOT/ui/dist" "$KERNEL" > "$LOG" 2>&1 &
PID=$!
# Ready is the wire answering with its token written. A loaded host boots slowly (65 s seen), so the wait is
# BOOT_S (default 240) rather than a guess at the boot, and ends at once if the kernel dies.
for _ in $(seq 1 $((${BOOT_S:-240} * 5))); do
  [ -f "$STATE/wire-token" ] && [ "$(curl -s -o /dev/null -w '%{http_code}' "localhost:$PORT/")" != 000 ] && break
  kill -0 $PID 2>/dev/null || { echo "the kernel said:"; tail -20 "$LOG"; die "the kernel exited before its wire came up"; }
  sleep 0.2
done
TOKEN=$(cat "$STATE/wire-token" 2>/dev/null)
[ -n "$TOKEN" ] || { echo "the kernel said:"; tail -20 "$LOG"; die "no wire token within ${BOOT_S:-240} s"; }
auth=(-H "x-taji-token: $TOKEN" -H "content-type: application/json")

say "the boot desk, one indicator bound"
# Pane ids are minted kernel-wide: the boot desk's chart is pane 1, which the walk addresses; a new desk's would be 2.
DESK=$(curl -s "${auth[@]}" "localhost:$PORT/read/desks" | "$JSON" -c '
import json, sys
print(next(d["id"] for d in json.load(sys.stdin) if d["active"]))')
[ -n "$DESK" ] || die "no desk"
BIND=$(curl -s "${auth[@]}" "localhost:$PORT/read/catalog" | "$JSON" -c '
import json, sys
rows = json.load(sys.stdin)
sma = next((r for r in rows if r["name"] == "sma"), rows[0])
print(json.dumps({"pane_id": 1, "definition": sma["definition"], "params": sma["defaults"]}))')
echo "$BIND" | head -c 200; echo
BOUND=$(curl -s "${auth[@]}" -X POST "localhost:$PORT/verb/desk/$DESK/chart/1/add_indicator" --data-binary "$BIND")
echo "$BOUND"
case "$BOUND" in *'"node"'*) ;; *) die "the indicator did not bind: $BOUND" ;; esac

if [ -z "${WALK_FROM:-}" ] && [ -z "${WALK_ONLY:-}" ]; then
  say "the echo step, in headed Chrome"
  (cd "$ROOT/ui" && WALK_ONLY=echo bun walk/walk.ts "http://127.0.0.1:$PORT" "$TOKEN" "$DESK" "$OUT") || WALKED=1
fi

say "the walk, in headed Chrome"
# The `stall` slice SIGSTOPs this kernel past the page's 25 s of silence and SIGCONTs it, so the walk owns its pid.
(cd "$ROOT/ui" && WALK_KERNEL_PID=$PID bun walk/walk.ts "http://127.0.0.1:$PORT" "$TOKEN" "$DESK" "$OUT") || WALKED=1

say "the real window, on two desks"
# The page walk's last slice deletes every desk. One desk alone is a first run (`shell/first.ts`), where a locked vault's
# form is the welcome, not w8's sheet: the window walks a kernel that has been used.
for name in "the window" "the window's second"; do
  curl -s "${auth[@]}" -X POST "localhost:$PORT/verb/desks/new" --data-binary "{\"name\":\"$name\"}" > /dev/null ||
    die "no desk for the window"
done
(cd "$ROOT/ui" && TAJI_WIRE=$PORT TAJI_STATE_DIR=$STATE TAJI_STORE_DIR=$STATE/store TAJI_BIN=$KERNEL \
  bun walk/window.ts "http://127.0.0.1:$PORT" "$TOKEN" "$OUT") || WALKED=1

say "quit"
curl -s "${auth[@]}" -X POST "localhost:$PORT/verb/ui/quit" --data-binary '{}'; echo
TOKEN=""
reap

# WALK_FROM walks part of it: never "passed", never 0.
[ -n "${WALK_FROM:-}" ] && WALKED=1
printf '\n== %s\n== the shots are in %s\n' \
  "$([ -n "${WALK_FROM:-}" ] && echo "the web UI walk was PARTIAL (WALK_FROM=$WALK_FROM)" || { [ $WALKED -eq 0 ] && echo 'the web UI walk passed' || echo 'the web UI walk FAILED'; })" "$OUT"
exit $WALKED
