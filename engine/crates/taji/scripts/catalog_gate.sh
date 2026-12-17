#!/usr/bin/env bash
# The catalog gate (Contract 2): `plugins/taji-gex`, built here (`cargo build --locked` in its directory) and laid
# under `TAJI_PLUGINS` with its manifest, skill files, indicators and layers, run by `KERNEL` (default the workspace's
# debug `examples/headless`: `cargo build -p taji-open --example headless` first, `fake` and the metered stand-in
# `metered-chains` beside the kernel) on new `mktemp -d` state, store, Taji home (the core skill laid in it) and HOME,
# the keyless sources' data off, its clock standing at Friday 2026-12-04 17:00 New York, after the close. No venue is
# linked and nothing reaches a vendor. Rows, in order, on one state:
# desk_check: `desk/<id>/taji-gex/watch` on a desk id the kernel does not hold is the 404 `GET /read/desk/<id>`
# answers, no folder is made for it, and the plugin's process never started (no `pid` under its home); on the boot desk
# it answers 200.
# pulled: `fake`'s chain of FAKE read through the wire, so the store holds 2026-12-04; `watch ["equity:FAKE"]` on the
# boot desk; its `taji-gex/levels`, pulled from the process, names FAKE's levels at spot 101.15, while a second desk's
# names no symbol.
# field_core_wins: the boot desk's summary holds the pushed `taji-gex` key naming FAKE beside its core `id`, `name`
# and `data_budget`, which stand, and `GET /` keeps its core `desks`.
# skill_laid: `SKILL.md` and `levels.md` lie under the home's `skills/taji/references/plugins/taji-gex/` as the plugin
# ships them, `references/plugins.md` names both, and the core `SKILL.md` is the bundle's, with no plugin section.
# buy_refused_at_zero: a device budget of $10 set (`link/data/budget`) and `metered-chains` preferred for option
# chains; `plugins/budget` is 403 `hand` to `wire-token`; `backfill {symbol: equity:FAKE, from: 2026-12-01}` answers
# 202 and its outcome in `levels` is refused 402 `budget` naming taji-gex's $0 budget at its first $1.50 quote,
# nothing bought, FAKE's held 2026-12-04 read back by `scan`; its row's `spent_usd` is 0.
# records_swept: the second desk watched (its `watch.json` written), then deleted: its folder under the plugin's
# `data/desks/` is gone, the boot desk's stays.
# snapshot_keeps_records: the kernel quit, writing the boot desk's recording (`TAJI_SNAPSHOT_OUT`), and booted again
# on the same state under `TAJI_SNAPSHOT` naming it, so it holds the boot desk: `watch` on it is 409 `no_records`,
# `backfill` answers 202 and its levels read no record, and once it quits its `watch.json` and `backfill.json` are as
# they were, byte for byte. Then again under `TAJI_SNAPSHOT` naming
# an empty directory, so it holds no desk: the boot desk's folder and `watch.json` stay, and a watch on it is 404.
# Not a row: a backfill allowed by a budget, whose bought days `scan` reads. No buy lands a past chain day: `POST
# /fetch` drops a chain's `from` and `at`, and `metered-chains` stamps its chain at now whatever span it is asked.
# Exit code = FAIL count.
ROOT=$(cd "$(dirname "$0")/../../../.." && pwd)
. "$ROOT/engine/crates/taji/scripts/boot.sh"
TARGET=${CARGO_TARGET_DIR:-$ROOT/target}
KERNEL=${KERNEL:-$TARGET/debug/examples/headless}
GEX=$ROOT/plugins/taji-gex
[ -x "$KERNEL" ] || { echo "no kernel at $KERNEL: cargo build -p taji-open --example headless"; exit 1; }
GATE=$(mktemp -d "${TMPDIR:-/tmp}/cg.XXXXXX")
STATE=$GATE/state
CLOCK=2026-12-04T22:00:00Z
# 2026-12-01 00:00 New York, a Tuesday: the backfill lacks the 1st to the 3rd.
FROM=1796101200
unset TAJI_PLUGINS TAJI_BUNDLED TAJI_UNSANDBOXED TAJI_SNAPSHOT
export TAJI_NO_UPDATE_CHECK=1 TAJI_NO_REPORT=1
export RUST_LOG=${RUST_LOG:-info,taji=info}

FAILED=0
N=0
check() { # <ok?> <what>
  N=$((N + 1))
  if [ "$1" = 0 ]; then printf '%2d PASS  %s\n' "$N" "$2"
  else printf '%2d FAIL  %s\n' "$N" "$2"; FAILED=$((FAILED + 1)); fi
}
say() { printf '\n== %s\n' "$*"; }
PY=python3
[ -x "$ROOT/.python/python" ] && PY=$ROOT/.python/python
# py <file> <expression over d, the file's JSON>: its value printed; nothing where it does not parse.
py() { "$PY" -c "import json,sys; d=json.load(open(sys.argv[1])); print($2)" "$1" 2>/dev/null; }
# call <GET|POST> <path> [body]: the status; the body in $GATE/body.json.
call() {
  curl -s -m 120 -H "x-taji-token: $TOKEN" -H 'content-type: application/json' -o "$GATE/body.json" -w '%{http_code}' \
    -X "$1" "localhost:$PORT$2" ${3:+--data-binary} ${3:+"$3"}
}
body() { cat "$GATE/body.json"; }
# levels <desk> <expression over d, the desk's taji-gex/levels>: its value.
levels() { call GET "/read/desk/$1/taji-gex/levels" > /dev/null; py "$GATE/body.json" "$2"; }
# until_ <seconds> <command…>: whether the command succeeds within the seconds, tried every 0.2 s.
until_() {
  local end=$((SECONDS + $1)); shift
  until "$@"; do [ "$SECONDS" -lt "$end" ] || return 1; sleep 0.2; done
}

PID=""; TOKEN=""
stop() {
  [ -n "$TOKEN" ] && curl -s -o /dev/null -m 30 -H "x-taji-token: $TOKEN" -X POST "localhost:$PORT/verb/ui/quit" -d '{}'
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
trap 'exit 130' INT
trap 'exit 143' TERM
# boot <env…>: the boot rule on $GATE's dirs as they stand.
boot() {
  taji_boot "$STATE" "$GATE/boot.log" env HOME="$GATE/home" USERPROFILE="$GATE/home" XDG_CONFIG_HOME="$GATE/home/.config" \
    APPDATA="$GATE/home/AppData/Roaming" LOCALAPPDATA="$GATE/home/AppData/Local" TAJI_STORE_DIR="$GATE/store" \
    TAJI_HOME="$GATE/taji" TAJI_PLUGINS="$GATE/plugins" TAJI_CLOCK="$CLOCK" "$@" "$KERNEL"
  [ -n "$TOKEN" ]; check $? "the kernel answers on its port"
  [ -n "$TOKEN" ] || { echo "VERDICT: FAIL ($FAILED)"; exit "$FAILED"; }
}

say "build: taji-gex in $GEX"
(cd "$GEX" && cargo build --locked) > "$GATE/gex-build.log" 2>&1
check $? "cargo build --locked: $(tail -1 "$GATE/gex-build.log")"
PROGRAM=$(cd "$GEX" && cargo metadata --no-deps --format-version 1 | sed -n 's/.*"target_directory":"\([^"]*\)".*/\1/p')/debug/taji-gex
[ -x "$PROGRAM" ]; check $? "its program at $PROGRAM"
mkdir -p "$STATE" "$GATE/store" "$GATE/home" "$GATE/taji/skills" "$GATE/plugins/taji-gex" "$GATE/snapshot" \
  && cp "$ROOT/engine/crates/taji/src/plugin_dev/keyless.json" "$STATE/settings.json" \
  && cp -R "$ROOT/agent/skills/taji" "$GATE/taji/skills/taji" \
  && cp -R "$GEX/taji-plugin.toml" "$GEX/SKILL.md" "$GEX/levels.md" "$GEX/indicators" "$GEX/ui" "$PROGRAM" \
    "$GATE/plugins/taji-gex/"
check $? "taji-gex laid under $GATE/plugins, the core skill under $GATE/taji/skills"
[ "$FAILED" = 0 ] || { echo "VERDICT: FAIL ($FAILED)"; exit "$FAILED"; }
RECORDS=$STATE/plugins/taji-gex/data/desks

boot TAJI_SNAPSHOT_OUT="$GATE/recording"
call GET /read/desks > /dev/null
DESK=$(py "$GATE/body.json" "d[0]['id']")
[ -n "$DESK" ]; check $? "the boot desk: $DESK"

say "desk_check: a desk verb on a desk the kernel does not hold never reaches the process"
UNKNOWN=01a24312-4300-75ea-b767-427c0000ffff
[ "$(call GET "/read/desk/$UNKNOWN")" = 404 ] && UNHELD=$(body)
[ "$(call POST "/verb/desk/$UNKNOWN/taji-gex/watch" '{"symbols":["equity:FAKE"]}')" = 404 ] && [ "$(body)" = "$UNHELD" ]
check $? "watch on $UNKNOWN: 404 as GET /read/desk answers it: $(body)"
[ ! -e "$RECORDS/$UNKNOWN" ] && [ ! -e "$STATE/plugins/taji-gex/pid" ]
check $? "no folder for it, and the process never started: $(ls "$STATE/plugins/taji-gex" 2> /dev/null | tr '\n' ' ')"
[ "$(call POST "/verb/desk/$DESK/taji-gex/watch" '{"symbols":[]}')" = 200 ]; check $? "watch on $DESK reaches it: $(body)"

say "pulled: a desk's levels are pulled from the process, per desk"
CHAIN=$(curl -s -m 120 -o /dev/null -w '%{http_code}' -H "x-taji-token: $TOKEN" \
  "localhost:$PORT/get/chains?symbols=equity:FAKE&provider=fake")
held() { call GET '/held?product=chains' > /dev/null; [ "$(py "$GATE/body.json" "[(r['provider'], r['symbol']) for r in d]")" = "$1" ]; }
[ "$CHAIN" = 200 ] && until_ 30 held "[('fake', 'equity:FAKE')]"
check $? "fake's chain of FAKE read through the wire ($CHAIN) and held: $(body)"
[ "$(call POST /verb/desks/new '{"name":"second"}')" = 200 ] && call GET /read/desks > /dev/null
OTHER=$(py "$GATE/body.json" "next(r['id'] for r in d if r['id'] != '$DESK')")
[ -n "$OTHER" ] && [ -d "$RECORDS/$OTHER" ]; check $? "a second desk $OTHER, its folder made"
[ "$(call POST "/verb/desk/$DESK/taji-gex/watch" '{"symbols":["equity:FAKE"]}')" = 200 ] \
  && [ "$(py "$RECORDS/$DESK/watch.json" "d['symbols']")" = "['equity:FAKE']" ]
check $? "watch [equity:FAKE] on $DESK, kept in its folder: $(body)"
[ "$(levels "$DESK" "[(s['symbol'], s['levels'] and s['levels']['spot']) for s in d['symbols']]")" = "[('equity:FAKE', '101.15')]" ]
check $? "$DESK's levels name FAKE at spot 101.15: $(body)"
[ "$(levels "$OTHER" "d['symbols']")" = "[]" ]; check $? "$OTHER's levels name no symbol: $(body)"

say "field_core_wins: the pushed taji-gex key sits beside the desk's core keys"
[ "$(call GET "/read/desk/$DESK")" = 200 ] \
  && [ "$(py "$GATE/body.json" "(d['taji-gex'], d['id'], 'name' in d, d['data_budget'])")" = "({'watching': ['equity:FAKE']}, '$DESK', True, '0')" ]
check $? "its summary: taji-gex watching FAKE, its id, name and data_budget the core's: $(body)"
[ "$(call GET /)" = 200 ] && [ "$(py "$GATE/body.json" "type(d['desks']).__name__")" = list ]
check $? "GET / keeps its core desks"

say "skill_laid: taji-gex's skill files under its own folder"
LAID=$GATE/taji/skills/taji
cmp -s "$GEX/SKILL.md" "$LAID/references/plugins/taji-gex/SKILL.md" && cmp -s "$GEX/levels.md" "$LAID/references/plugins/taji-gex/levels.md"
check $? "SKILL.md and levels.md under references/plugins/taji-gex/: $(ls "$LAID/references/plugins/taji-gex" 2> /dev/null | tr '\n' ' ')"
grep -qF 'plugins/taji-gex/SKILL.md' "$LAID/references/plugins.md" && grep -qF 'plugins/taji-gex/levels.md' "$LAID/references/plugins.md"
check $? "references/plugins.md names both"
cmp -s "$ROOT/agent/skills/taji/SKILL.md" "$LAID/SKILL.md" && ! grep -q '<!-- plugin:' "$LAID/SKILL.md"
check $? "the core SKILL.md is the bundle's, with no plugin section"

say "buy_refused_at_zero: a backfill on the metered stand-in, under a budget of \$0"
[ "$(call POST /verb/link/data/budget '{"data_budget":"10"}')" = 200 ]; check $? "a device budget of \$10: $(body)"
[ "$(call POST /verb/link/prefer '{"kind":"data","class":"option","value":["metered-chains"]}')" = 200 ]
check $? "metered-chains preferred for option chains: $(body)"
[ "$(call POST /verb/plugins/budget '{"id":"taji-gex","data_budget":"5"}')" = 403 ] && [ "$(py "$GATE/body.json" "d['error']")" = hand ]
check $? "plugins/budget on wire-token: 403 hand: $(body)"
BODY="{\"symbol\":\"equity:FAKE\",\"from\":$FROM}"
[ "$(call POST "/verb/desk/$DESK/taji-gex/backfill" "$BODY")" = 202 ]
check $? "backfill from 2026-12-01: 202: $(body)"
ended() { [ "$(levels "$DESK" "d['backfill'] is not None and d['backfill']['refused'] is not None")" = True ]; }
until_ 60 ended
[ "$(py "$GATE/body.json" "(d['backfill']['refused']['status'], d['backfill']['refused']['error'], d['backfill']['refused']['reason'])")" \
  = "(402, 'budget', \"the data budget of taji-gex refuses \$1.5, \$0 spent of \$0; raise it in Taji's window: Plugins\")" ]
check $? "its outcome: 402 budget naming taji-gex's \$0: $(py "$GATE/body.json" "d['backfill']")"
[ "$(py "$GATE/body.json" "(d['backfill']['bought'], d['backfill']['held'], [x['date'] for x in d['backfill']['days']])")" \
  = "([], ['2026-12-04'], ['2026-12-04'])" ]
check $? "nothing bought; the held 2026-12-04 read back by scan"
call GET /read/plugins > /dev/null
[ "$(py "$GATE/body.json" "next((r['data_budget'], r['spent_usd']) for r in d if r['id'] == 'taji-gex')")" = "('0', '0')" ]
check $? "taji-gex's row: budget 0, spent 0"

say "records_swept: a deleted desk's folder goes, the others' stay"
[ "$(call POST "/verb/desk/$OTHER/taji-gex/watch" '{"symbols":["equity:SPY"]}')" = 200 ] && [ -f "$RECORDS/$OTHER/watch.json" ]
check $? "watch on $OTHER kept in its folder"
[ "$(call POST "/verb/desk/$OTHER/delete" '{}')" = 200 ]; check $? "$OTHER deleted: $(body)"
[ ! -e "$RECORDS/$OTHER" ] && [ -f "$RECORDS/$DESK/watch.json" ]
check $? "its folder is gone, $DESK's stays: $(ls "$RECORDS" | tr '\n' ' ')"
stop

say "snapshot_keeps_records: a snapshot boot keeps no record, and removes none"
cp "$RECORDS/$DESK/watch.json" "$RECORDS/$DESK/backfill.json" "$GATE/"
[ -d "$GATE/recording" ]; check $? "the boot desk's recording written at quit: $(ls "$GATE/recording" 2> /dev/null | tr '\n' ' ')"
boot TAJI_SNAPSHOT="$GATE/recording"
call GET /read/desks > /dev/null
[ "$(py "$GATE/body.json" "[r['id'] for r in d]")" = "['$DESK']" ]; check $? "the snapshot boot holds $DESK: $(body)"
[ "$(call POST "/verb/desk/$DESK/taji-gex/watch" '{"symbols":[]}')" = 409 ] && [ "$(py "$GATE/body.json" "d['error']")" = no_records ]
check $? "watch on $DESK: 409 no_records: $(body)"
BODY="{\"symbol\":\"equity:FAKE\",\"from\":$FROM}"
[ "$(call POST "/verb/desk/$DESK/taji-gex/backfill" "$BODY")" = 202 ]
check $? "backfill on $DESK: 202: $(body)"
[ "$(levels "$DESK" "(d['symbols'], d['backfill'])")" = "([], None)" ]; check $? "$DESK's levels read no record: $(body)"
stop
cmp -s "$GATE/watch.json" "$RECORDS/$DESK/watch.json" && cmp -s "$GATE/backfill.json" "$RECORDS/$DESK/backfill.json"
check $? "$DESK's watch.json and backfill.json are as they were, byte for byte"
boot TAJI_SNAPSHOT="$GATE/snapshot"
call GET /read/desks > /dev/null
[ "$(py "$GATE/body.json" "len(d)")" = 0 ]; check $? "the snapshot boot holds no desk: $(body)"
[ "$(call POST "/verb/desk/$DESK/taji-gex/watch" '{"symbols":[]}')" = 404 ]; check $? "watch on $DESK: 404: $(body)"
[ "$(py "$RECORDS/$DESK/watch.json" "d['symbols']")" = "['equity:FAKE']" ]
check $? "$DESK's folder and watch.json stay: $(ls "$RECORDS" | tr '\n' ' ')"
stop

echo
[ "$FAILED" = 0 ] && echo "VERDICT: PASS ($N)" || echo "VERDICT: FAIL ($FAILED of $N)"
exit "$FAILED"
