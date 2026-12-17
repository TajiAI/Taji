#!/usr/bin/env bash
# The desk gate: the binary keeps a desk across a quit. `KERNEL` (default the workspace's debug
# `taji`, `cargo build -p taji-open`) boots headless on fresh state, store and
# Taji home under `target/gate/desk`; the vault is minted (so the relaunch finds
# it locked); on the active desk over the wire a layout (`layouts/add` over `two_col`; `set_layout`
# never closes the default desk's panes), a watchlist (`watchlist/create`, `watchlist/add` twice) and a chart view
# (`set_symbol`, `set_timeframe`, `set_view` on the second pane) are set. Then
# `GET /read/desks` and the desk's nodes (its summary, layout, layouts,
# watchlist, and each chart pane's view) are saved, `ui/quit` stops the kernel,
# and it boots again on the same dirs, `link/vault/unlock` opens the vault, the
# same reads are saved again and each is `cmp`ed with the first (the data a
# source serves after the read, which is not the desk, left out of both: a
# view's `bar_count`, `price_range`, `loading` and `error`, a watchlist row's figures). Builds nothing.
# Exit code = FAIL count; it stops the kernel and removes its dirs.
# Under Git Bash `C:/…`, the one spelling bash, the kernel and a native Python all read.
ROOT=$(cd "$(dirname "$0")/../../../.." && { pwd -W 2>/dev/null || pwd; })
. "$ROOT/engine/crates/taji/scripts/boot.sh"
TARGET=${CARGO_TARGET_DIR:-$ROOT/target}
KERNEL=${KERNEL:-$TARGET/debug/taji}
GATE=$ROOT/target/gate/desk
rm -rf "${GATE:?}"; mkdir -p "$GATE/before" "$GATE/after"
STATE=$GATE/state; STORE=$GATE/store; HOME_DIR=$GATE/home
mkdir -p "$STATE" "$STORE" "$HOME_DIR/skills"

export TAJI_NO_UPDATE_CHECK=1 TAJI_NO_REPORT=1 TAJI_STORE_DIR=$STORE TAJI_HOME=$HOME_DIR
export RUST_LOG=${RUST_LOG:-info,taji=info}

FAILED=0
N=0
check() { # <ok?> <what>
  N=$((N + 1))
  if [ "$1" = 0 ]; then printf '%2d PASS  %s\n' "$N" "$2"
  else printf '%2d FAIL  %s\n' "$N" "$2"; FAILED=$((FAILED + 1)); fi
}
say() { printf '\n== %s\n' "$*"; }
verdict() { echo; echo "VERDICT: $([ "$FAILED" = 0 ] && echo PASS || echo "FAIL ($FAILED)")"; exit "$FAILED"; }
# Windows' `python3` may be the Store's stub: the kernel's own Python, where `python.sh` laid it.
PY=python3; [ -x "$ROOT/.python/python.exe" ] && PY=$ROOT/.python/python.exe
jq_() { "$PY" -c "import json,sys; d=json.load(open('$1')); print($2)" 2>/dev/null; }
# call <GET|POST> <path> [body]: the status; the body in $GATE/body.json.
call() {
  curl -s -H "x-taji-token: $TOKEN" -H 'content-type: application/json' -o "$GATE/body.json" -w '%{http_code}' \
    -X "$1" "localhost:$PORT$2" ${3:+--data-binary} ${3:+"$3"}
}
PID=""; TOKEN=""
stop() {
  [ -n "$TOKEN" ] && curl -s -o /dev/null -H "x-taji-token: $TOKEN" -X POST "localhost:$PORT/verb/ui/quit" -d '{}'
  [ -n "$PID" ] && wait "$PID" 2>/dev/null
  PID=""; TOKEN=""
  return 0
}
finish() {
  stop
  if [ "$FAILED" != 0 ]; then echo "== $STATE/taji.log"; tail -20 "$STATE/taji.log" 2>/dev/null; fi
  rm -rf "$GATE"
}
trap finish EXIT
boot() {
  taji_boot "$STATE" "$GATE/boot.log" "$KERNEL"
  [ -n "$TOKEN" ]; check $? "the kernel answers on its port"
  [ -n "$TOKEN" ] || verdict
}
# save <dir>: the reads that make up the desk, one file each. A source answers after the read, on the network:
# a view's `bar_count`, `price_range`, `loading` and `error` (the load's outcome, offline a failure that may or may
# not have landed) and a watchlist row's figures are its data and not the desk, so the saved copy drops them (a row
# keeps its `symbol`).
save() {
  call GET /read/desks > /dev/null; cp "$GATE/body.json" "$1/desks.json"
  for node in "" /layout /layouts /watchlist $(for p in $PANES; do echo "/chart/$p/view"; done); do
    [ "$(call GET "/read/desk/$DESK$node")" = 200 ] || check 1 "GET /read/desk/<desk>$node is not 200"
    "$PY" - "$GATE/body.json" > "$1/$(echo "node$node" | tr / _).json" <<'PY'
import json, sys
d = json.load(open(sys.argv[1]))
if isinstance(d, dict):
    d.pop("bar_count", None)
    d.pop("price_range", None)
    d.pop("loading", None)
    d.pop("error", None)
    if "rows" in d:
        d["rows"] = [r["symbol"] for r in d["rows"]]
sys.stdout.write(json.dumps(d, sort_keys=True))
PY
  done
}

say "boot: $KERNEL"
boot
call GET / > /dev/null
DESK=$(jq_ "$GATE/body.json" "d['active']")
[ -n "$DESK" ] && [ "$DESK" != None ]; check $? "the first boot has an active desk"
[ "$(call POST /verb/link/vault/mint '{"password":"desk-gate-throwaway"}')" = 200 ]
check $? "link/vault/mint 200: $(cat "$GATE/body.json")"

say "set a layout, a watchlist and a chart view"
[ "$(call POST "/verb/desk/$DESK/layouts/add" '{"name":"Gate","preset":"two_col"}')" = 200 ]
check $? "layouts/add two_col 200: $(cat "$GATE/body.json")"
call GET "/read/desk/$DESK/layout" > /dev/null
PANES=$(jq_ "$GATE/body.json" "' '.join(str(p['paneId']) for p in d['panes'])")
[ "$(echo "$PANES" | wc -w | tr -d ' ')" = 2 ]; check $? "the layout has two panes: $PANES"
LAST=${PANES##* }
[ "$(call POST "/verb/desk/$DESK/watchlist/create" '{"name":"Gate list"}')" = 200 ]; check $? "watchlist/create 200"
for s in equity:AAPL equity:MSFT; do
  [ "$(call POST "/verb/desk/$DESK/watchlist/add" "{\"symbol\":\"$s\"}")" = 200 ]; check $? "watchlist/add $s 200"
done
[ "$(call POST "/verb/desk/$DESK/chart/$LAST/set_symbol" '{"symbol":"equity:AAPL"}')" = 200 ]; check $? "set_symbol equity:AAPL on pane $LAST 200"
[ "$(call POST "/verb/desk/$DESK/chart/$LAST/set_timeframe" '{"timeframe":"1h"}')" = 200 ]; check $? "set_timeframe 1h 200"
[ "$(call POST "/verb/desk/$DESK/chart/$LAST/set_view" '{"scale":"log","style":"line"}')" = 200 ]; check $? "set_view log, line 200"
call GET "/read/desk/$DESK/chart/$LAST/view" > /dev/null
WANT="equity:AAPL 1h log line"
[ "$(jq_ "$GATE/body.json" "d['symbol'], d['timeframe'], d['scale'], d['style']" | tr -d "(),'")" = "$WANT" ]
check $? "the view reads $WANT"

say "save the desk, quit, boot again, unlock"
save "$GATE/before"
stop
boot
[ "$(call GET /read/link/vault)" = 200 ] && [ "$(jq_ "$GATE/body.json" "d['state']")" = locked ]
check $? "the relaunch finds the vault locked: $(cat "$GATE/body.json")"
[ "$(call POST /verb/link/vault/unlock '{"password":"desk-gate-throwaway"}')" = 200 ]
check $? "link/vault/unlock 200: $(cat "$GATE/body.json")"
call GET / > /dev/null
[ "$(jq_ "$GATE/body.json" "d['active']")" = "$DESK" ]; check $? "the active desk is the one set"

say "read again, cmp"
save "$GATE/after"
for f in "$GATE"/before/*.json; do
  name=$(basename "$f")
  [ -s "$f" ] && cmp -s "$f" "$GATE/after/$name"
  check $? "$name is non-empty and byte-equal after the relaunch ($(wc -c < "$f" | tr -d ' ') bytes)"
  cmp -s "$f" "$GATE/after/$name" \
    || diff <("$PY" -m json.tool "$f") <("$PY" -m json.tool "$GATE/after/$name") | head -10
done
verdict
