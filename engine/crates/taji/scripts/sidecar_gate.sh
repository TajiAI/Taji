#!/usr/bin/env bash
# The sidecars gate (Contract 1): `docs/plugins/examples/sidecars/sidecars`, a process plugin that runs from boot
# beside its sandboxed sidecar `tally` and asks for a child, built here (`cargo build --locked` in its directory) and
# run by `KERNEL` (default the workspace's debug `taji`: `cargo build -p taji-open` first) on new `mktemp -d` state,
# store, Taji home and HOME, the keyless sources' data off. Linux: it reads `/proc`. `$TMPDIR`'s real path must be 48
# bytes or fewer (`/tmp` will do), so a child's socket path fits. Rows:
# consent_refused_without_hand: a package laid under the target directory, `gate/sidecars/bin/taji` (the kernel linked
# hard, else copied: a symlink would name the checkout's directory as the package) and `gate/sidecars/plugins/sidecars/`,
# its state on the temp dirs, boots the plugin as its own, waiting, `reason: "consent"`, its lines naming its start at
# boot; `plugins/enable` with its digest
# is 403 `hand` on `wire-token` and on a plain `sheet` token (`ui/sheet`'s nonce at `/app/token`), 403 `scope` on the
# agent's; it still waits, and no program of it ran.
# reserved: the same package with `TAJI_BUNDLED` naming an empty directory and `TAJI_PLUGINS` a copy of `sidecars`:
# the copy is a refused row naming the package's directory.
# sidecar_sandboxed and child: consent is given by hand in Taji's window alone, which no script holds, so these run the
# plugin as `TAJI_PLUGINS` holds it, on `KERNEL` where it stands (no package beside it), `plugins/samplefeed`'s made-up
# SPY beside it on a clock standing at Friday 2026-12-04 10:30 New York (needs the checkout's `.python`). It runs with no
# call; its row lists `tally` confined; `tally` runs in a pid namespace not the kernel's; health lists `sidecar:tally`;
# once the wire's own read holds SPY's last 390 one-minute bars (a plugin's `get` of bars reads the store alone),
# `sidecars/range {"symbol":"SPY"}` answers 390 bars, their range found by a child and `kept` 1, and health lists the
# child's row.
# reap: the same under `TAJI_UNSANDBOXED=1` (a debug kernel's), since on Linux a sandboxed program dies with its kernel
# and the row could not fail: the gate holds each stdin of the plugin's process and `tally` open (through `/proc`), so
# neither exits at its stdin's end, as a hung helper would not; the kernel killed (SIGKILL); both outlive it; the next
# boot on the same state kills both. (A stopped program would not do: its group, orphaned by the kernel's death, is
# sent SIGHUP.)
# Not a row: the package's plugin consented, then started at each boot with no call, then turned off to wait again. The
# by-hand token that consents is bought only with this run's window key, which the kernel writes to the standard input
# of the window it starts and nowhere else, so no script holds it; `taji`'s lib tests
# `install::tests::heavy_a_bundled_plugin_with_a_widened_grant_starts_only_after_consent` and
# `install::tests::heavy_disabling_a_consented_bundled_plugin_ends_its_helpers_and_waits_for_consent_again` hold them.
# Exit code = FAIL count.
[ "$(uname)" = Linux ] || { echo "SKIP: sidecar_gate.sh reads /proc: Linux only"; exit 0; }
ROOT=$(cd "$(dirname "$0")/../../../.." && pwd)
. "$ROOT/engine/crates/taji/scripts/boot.sh"
KERNEL=${KERNEL:-${CARGO_TARGET_DIR:-$ROOT/target}/debug/taji}
EXAMPLE=$ROOT/docs/plugins/examples/sidecars/sidecars
TAJI_PYTHON=${TAJI_PYTHON:-$ROOT/.python}
[ -x "$KERNEL" ] || { echo "no kernel at $KERNEL: cargo build -p taji-open"; exit 1; }
[ -e "$TAJI_PYTHON" ] || { echo "no Python at $TAJI_PYTHON: make setup"; exit 1; }
GATE=$(mktemp -d "${TMPDIR:-/tmp}/sg.XXXXXX")
REAL=$(cd "$GATE" && pwd -P)
# The package beside the kernel, on its filesystem, so the hard link holds.
PKG=${CARGO_TARGET_DIR:-$ROOT/target}/gate/sidecars
UI=$ROOT/ui/dist
BOOT_LINE="Runs from the moment Taji starts, whether or not anything reads it."
unset TAJI_PLUGINS TAJI_BUNDLED TAJI_UNSANDBOXED TAJI_UI_DIR
export TAJI_NO_UPDATE_CHECK=1 TAJI_NO_REPORT=1 TAJI_PYTHON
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
# call <token> <GET|POST> <path> [body]: the status; the body in $GATE/body.json.
call() {
  curl -s -m 120 -H "x-taji-token: $1" -H 'content-type: application/json' -o "$GATE/body.json" -w '%{http_code}' \
    -X "$2" "localhost:$PORT$3" ${4:+--data-binary} ${4:+"$4"}
}
error() { py "$GATE/body.json" "d['error']"; }
# row <expression over r, the sidecars row of the source $SOURCE>: its value; None with no such row.
row() {
  call "$TOKEN" GET /read/plugins > /dev/null
  "$PY" -c "import json,sys; d=json.load(open(sys.argv[1])); r=next((r for r in d if r['id']=='sidecars' and r['source']==sys.argv[2]), None); print($1 if r else None)" \
    "$GATE/body.json" "$SOURCE" 2>/dev/null
}
# health <expression over p, the names of health's processes rows>: its value.
health() {
  call "$TOKEN" GET /read/plugins/sidecars/health > /dev/null
  "$PY" -c "import json,sys; d=json.load(open(sys.argv[1])); p=[r['name'] for r in d['processes']]; print($1)" "$GATE/body.json" 2>/dev/null
}
# until_ <seconds> <command…>: whether the command succeeds within the seconds, tried every 0.2 s.
until_() {
  local end=$((SECONDS + $1)); shift
  until "$@"; do [ "$SECONDS" -lt "$end" ] || return 1; sleep 0.2; done
}
# nonce <verb>: the nonce `ui/<verb>` mints; buy <verb>: the token it buys at `/app/token`.
nonce() {
  curl -s -H "x-taji-token: $TOKEN" -X POST "localhost:$PORT/verb/ui/$1" --data-binary '{}' \
    | sed -n 's/.*[?&]n=\([0-9a-f]*\).*/\1/p'
}
buy() {
  curl -s -H "x-taji-nonce: $(nonce "$1")" -X POST "localhost:$PORT/app/token" | sed -n 's/.*"token":"\([0-9a-f]*\)".*/\1/p'
}
# The pid a pid file names, its first word.
pid_in() { [ -f "$1" ] && { read -r pid _ < "$1"; echo "$pid"; }; }
alive() { [ -n "$1" ] && kill -0 "$1" 2>/dev/null && ! grep -qs '^[^)]*) Z' "/proc/$1/stat"; }
# The pids running this gate's copy of the example's program with first argument <word> ("" for none): its process,
# `tally` or a child.
program() {
  local p argv
  for p in /proc/[0-9]*; do
    argv=$(tr '\0' '\n' 2> /dev/null < "$p/cmdline") || continue
    case $(sed -n 1p <<< "$argv") in "$GATE"/*/sidecars | "$REAL"/*/sidecars | "$PKG"/*/sidecars) ;; *) continue ;; esac
    [ "$(sed -n 2p <<< "$argv")" = "$1" ] && echo "${p#/proc/}"
  done
}

PID=""; TOKEN=""; HELD=""
stop() {
  if [ -n "$TOKEN" ]; then
    curl -s -o /dev/null -m 30 -H "x-taji-token: $TOKEN" -X POST "localhost:$PORT/verb/ui/quit" -d '{}'
  elif [ -n "$PID" ]; then
    kill "$PID" 2> /dev/null
  fi
  [ -n "$PID" ] && wait "$PID" 2>/dev/null
  PID=""; TOKEN=""
  return 0
}
finish() {
  stop
  # The reap row's held programs, should no boot have killed them: their stdins closed, each ends.
  [ -n "$HELD" ] && exec 7>&- 8>&-
  if [ "$FAILED" != 0 ]; then echo "== $STATE/taji.log"; tail -20 "$STATE/taji.log" 2>/dev/null; fi
  rm -rf "$GATE"
}
trap finish EXIT
trap 'exit 130' INT
trap 'exit 143' TERM
# boot <name> <env…>: the kernel `<name>` (`pkg` the package's, `dev` KERNEL) on new dirs under $GATE/<name>.
boot() {
  local name=$1 kernel=$KERNEL; shift
  [ "$name" = pkg ] && kernel=$PKG/bin/taji
  STATE=$GATE/$name/state
  mkdir -p "$STATE" "$GATE/$name/store" "$GATE/$name/taji" "$GATE/$name/home"
  cp "$ROOT/engine/crates/taji/src/plugin_dev/keyless.json" "$STATE/settings.json"
  again "$name" "$kernel" "$@"
}
# again <name> <kernel> <env…>: the boot rule on $GATE/<name>'s dirs as they stand.
again() {
  local dir=$GATE/$1 kernel=$2; shift 2
  taji_boot "$dir/state" "$dir/boot.log" env HOME="$dir/home" USERPROFILE="$dir/home" XDG_CONFIG_HOME="$dir/home/.config" \
    APPDATA="$dir/home/AppData/Roaming" LOCALAPPDATA="$dir/home/AppData/Local" TAJI_STORE_DIR="$dir/store" \
    TAJI_HOME="$dir/taji" TAJI_UI_DIR="$UI" "$@" "$kernel"
  [ -n "$TOKEN" ]; check $? "the kernel answers on its port"
  [ -n "$TOKEN" ] || { echo "VERDICT: FAIL ($FAILED)"; exit "$FAILED"; }
}

say "build: the example in $EXAMPLE"
(cd "$EXAMPLE" && cargo build --locked) > "$GATE/example-build.log" 2>&1
check $? "cargo build --locked: $(tail -1 "$GATE/example-build.log")"
PROGRAM=$(cd "$EXAMPLE" && cargo metadata --no-deps --format-version 1 | sed -n 's/.*"target_directory":"\([^"]*\)".*/\1/p')/debug/sidecars
[ -x "$PROGRAM" ]; check $? "the example's program at $PROGRAM"
[ "$FAILED" = 0 ] || { echo "VERDICT: FAIL ($FAILED)"; exit "$FAILED"; }
# lay <dir>: the plugin as a package or `TAJI_PLUGINS` holds it, its manifest and its program.
lay() { mkdir -p "$1" && cp "$EXAMPLE/taji-plugin.toml" "$PROGRAM" "$1/"; }
rm -rf "$PKG"; mkdir -p "$PKG/bin" "$GATE/empty"
{ ln "$KERNEL" "$PKG/bin/taji" 2> /dev/null || cp "$KERNEL" "$PKG/bin/taji"; } && lay "$PKG/plugins/sidecars"
check $? "the package laid: $PKG/bin/taji, $PKG/plugins/sidecars"
lay "$GATE/dev/sidecars" && mkdir -p "$GATE/dev/samplefeed" \
  && cp "$ROOT/plugins/samplefeed/taji-plugin.toml" "$ROOT/plugins/samplefeed/samplefeed.py" "$GATE/dev/samplefeed/"
check $? "a TAJI_PLUGINS directory laid: the example and samplefeed"
PACKAGED=$(cd "$PKG/plugins/sidecars" && pwd -P)
# A child's socket, `<state>/plugins/sidecars/data/../children/<k>/s` at the state's real path, binds under 108 bytes.
[ "${#REAL}" -le 58 ]; check $? "the temp dir's real path $REAL is 58 bytes or fewer: else set TMPDIR shorter"

say "consent_refused_without_hand: the package's plugin waits for a consent no script gives"
boot pkg
SOURCE=build
[ "$(row "(r['enabled'], r['reason'])")" = "(False, 'consent')" ]
check $? "its row waits, reason consent: $(row r)"
row "'$BOOT_LINE' in r['consent']['lines']" | grep -qx True; check $? "its consent names its start at boot"
DIGEST=$(row "r['consent']['digest']")
ENABLE="{\"id\":\"sidecars\",\"digest\":\"$DIGEST\"}"
SHEET=$(buy sheet)
[ "${#SHEET}" = 64 ]; check $? "a plain sheet token bought"
[ "$(call "$TOKEN" POST /verb/plugins/enable "$ENABLE")" = 403 ] && [ "$(error)" = hand ]
check $? "wire-token's consent: 403 hand: $(cat "$GATE/body.json")"
[ "$(call "$SHEET" POST /verb/plugins/enable "$ENABLE")" = 403 ] && [ "$(error)" = hand ]
check $? "a plain sheet token's consent: 403 hand: $(cat "$GATE/body.json")"
[ "$(call "$(cat "$STATE/agent-token")" POST /verb/plugins/enable "$ENABLE")" = 403 ] && [ "$(error)" = scope ]
check $? "the agent's consent: 403 scope: $(cat "$GATE/body.json")"
[ "$(row "r['reason']")" = consent ]; check $? "it still waits: $(row r)"
[ -z "$(program "")$(program tally)" ] && [ ! -e "$STATE/plugins/sidecars/pid" ] \
  && [ -z "$(ls "$STATE/plugins/sidecars/run" 2> /dev/null)" ]
check $? "no program of it ran: $(program "") $(program tally)"
stop

say "reserved: a TAJI_PLUGINS copy of the package's id, TAJI_BUNDLED naming an empty directory"
boot pkg TAJI_BUNDLED="$GATE/empty" TAJI_PLUGINS="$GATE/dev"
SOURCE=dev
[ "$(row "r['enabled']")" = False ]; check $? "the copy is a refused row: $(row r)"
row "r['reason']" | grep -qF "ships in this Taji's package, at $PACKAGED"
check $? "its reason names the package's directory $PACKAGED"
stop

say "sidecar_sandboxed: the plugin as TAJI_PLUGINS holds it runs with no call, tally in the sandbox"
boot dev TAJI_PLUGINS="$GATE/dev" TAJI_CLOCK=2026-12-04T15:30:00Z
SOURCE=dev
[ "$(row "(r['enabled'], r['sidecars'])")" = "(True, [{'name': 'tally', 'confined': True}])" ]
check $? "its row is enabled, tally confined: $(row r)"
until_ 60 test -n "$(program tally)"; check $? "it and tally run with no call"
TALLY=$(program tally)
# The gate's own namespace is the kernel's, which it started: a non-dumpable kernel's /proc/<pid>/ns is not this user's to read.
KERNEL_NS=$(readlink /proc/self/ns/pid)
[ -n "$TALLY" ] && [ -n "$KERNEL_NS" ] && [ "$(readlink "/proc/$TALLY/ns/pid")" != "$KERNEL_NS" ]
check $? "tally ($TALLY) runs in a pid namespace not the kernel's ($KERNEL_NS)"
until_ 60 test "$(health "'sidecar:tally' in p and 'main' in p")" = True
check $? "health lists main and sidecar:tally: $(cat "$GATE/body.json")"

say "child: sidecars/range asks for a child that finds SPY's range"
[ "$(call "$TOKEN" GET '/get/bars?symbols=equity:SPY&timeframe=1m&limit=390')" = 200 ]
check $? "the wire's own read holds SPY's last 390 1m bars"
[ "$(call "$TOKEN" POST /verb/sidecars/range '{"symbol":"SPY"}')" = 200 ] \
  && [ "$(py "$GATE/body.json" "(d['symbol'], d['bars'], d['kept'], float(d['low']) <= float(d['high']))")" = "('SPY', 390, 1, True)" ]
check $? "range: 200, 390 bars, a range and kept 1: $(cat "$GATE/body.json")"
CHILD=$(py "$GATE/body.json" "d['child']")
until_ 60 test "$(health "'child:$CHILD' in p")" = True; check $? "health lists child:$CHILD: $(cat "$GATE/body.json")"
[ -e "$STATE/plugins/sidecars/run/child-$CHILD.log" ]
check $? "the child's log at run/child-$CHILD.log"
stop

say "reap: an unconfined plugin's programs outlive a killed kernel, and the next boot kills them"
boot reap TAJI_PLUGINS="$GATE/dev" TAJI_CLOCK=2026-12-04T15:30:00Z TAJI_UNSANDBOXED=1
HOME_=$STATE/plugins/sidecars
until_ 60 alive "$(pid_in "$HOME_/run/sidecar-tally.pid")"; check $? "tally runs, its pid file at $HOME_/run/sidecar-tally.pid"
MAIN=$(pid_in "$HOME_/pid"); TALLY=$(pid_in "$HOME_/run/sidecar-tally.pid")
grep -qs sidecars "/proc/$MAIN/cmdline" && grep -qs tally "/proc/$TALLY/cmdline"
check $? "the pid files name the plugin's process ($MAIN) and tally ($TALLY)"
exec 7> "/proc/$MAIN/fd/0" 8> "/proc/$TALLY/fd/0" && HELD=1
check $? "their stdins held open"
kill -KILL "$PID"; wait "$PID" 2> /dev/null
PID=""; TOKEN=""
# Each would have ended within milliseconds of its stdin's end.
sleep 1
alive "$MAIN" && alive "$TALLY"; check $? "both outlive the killed kernel"
again reap "$KERNEL" TAJI_PLUGINS="$GATE/dev" TAJI_CLOCK=2026-12-04T15:30:00Z TAJI_UNSANDBOXED=1
until_ 60 eval '! alive "$MAIN" && ! alive "$TALLY"'; check $? "the next boot killed both"
stop

echo
[ "$FAILED" = 0 ] && echo "VERDICT: PASS ($N)" || echo "VERDICT: FAIL ($FAILED of $N)"
exit "$FAILED"
