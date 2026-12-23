#!/usr/bin/env bash
# The process gate (`docs/plugins/README.md`, tier 2): `KERNEL` (default the
# workspace's debug `taji`) on throwaway state, store and Taji home, with
# `TAJI_PLUGINS` naming `echo` (`plugins/echo`, its binary `ECHO`, default the
# one built beside the debug kernel), a copy claiming `echo`, a copy asking
# `taji = ">=9.0"` and `plugins/samplefeed`, whose made-up 1m bars the boot chart draws, every network source off. Checks:
# the `echo` row is enabled with its `sandbox` (`seatbelt` on macOS,
# `bubblewrap` on Linux, `processcontainer` on Windows under Git Bash,
# `unsandboxed (dev)` under `TAJI_UNSANDBOXED=1`), the
# bridge's `describe` names `echo/say`'s tool `commit`, `POST /verb/echo/say` answers 200, the node `echo`
# reads the text once `changed echo` is framed, a `kill -9` of the child is
# followed by a 200 from a restarted one, the two copies are rows refused with
# their sentences, and no child is alive after `ui/quit`. Each copy ships
# `taji-script/examples/ma_src.rs` as the script indicator `echo_ma`: the
# echo row lists it, `GET /read/catalog` holds it under echo, and on the boot
# chart it binds and `get/indicators` computes it. The probe leg
# (macOS and Linux; SKIP, named, elsewhere and under `TAJI_UNSANDBOXED=1`):
# `plugins/probe`, declaring only a loopback listener that writes one byte,
# answers `probe/run` after a throwaway vault is minted: every attack
# `refused`, the control `open`, and each refusal its proxy served a line in
# its log. Builds nothing: needs `cargo build -p taji-open -p echo -p probe` first
# (`plugin_gate.sh` does this) and `.python` (`make setup`), and stops at a binary staged missing. Exit code = FAIL count.
# Under Git Bash `C:/…`, the one spelling bash, the kernel and a native Python all read.
ROOT=$(cd "$(dirname "$0")/../../../.." && { pwd -W 2>/dev/null || pwd; })
. "$ROOT/engine/crates/taji/scripts/boot.sh"
TARGET=${CARGO_TARGET_DIR:-$ROOT/target}
KERNEL=${KERNEL:-$TARGET/debug/taji}
GATE=$(gate_dir process) || exit 1
STATE=$GATE/state; STORE=$GATE/store; HOME_DIR=$GATE/home; PLUGINS=$GATE/plugins
mkdir -p "$STATE" "$STORE" "$HOME_DIR/skills" "$PLUGINS"
cp -R "$ROOT/plugins/samplefeed" "$PLUGINS/samplefeed"
cp "$ROOT/engine/crates/taji/src/plugin_dev/keyless.json" "$STATE/settings.json"

export TAJI_NO_UPDATE_CHECK=1 TAJI_NO_REPORT=1 TAJI_STATE_DIR=$STATE TAJI_STORE_DIR=$STORE
# samplefeed's bars are 1m alone.
export TAJI_HOME=$HOME_DIR TAJI_PLUGINS=$PLUGINS TAJI_TIMEFRAME=1m
export RUST_LOG=${RUST_LOG:-info,taji=info}

FAILED=0
N=0
check() { # <ok?> <what>
  N=$((N + 1))
  if [ "$1" = 0 ]; then printf '%2d PASS  %s\n' "$N" "$2"
  else printf '%2d FAIL  %s\n' "$N" "$2"; FAILED=$((FAILED + 1)); fi
}
say() { printf '\n== %s\n' "$*"; }
get() { curl -s -H "x-taji-token: $TOKEN" "localhost:$PORT/read/$1"; }
verb() { curl -s -H "x-taji-token: $TOKEN" -H 'content-type: application/json' \
  -o "$GATE/body.json" -w '%{http_code}' -X POST "localhost:$PORT/verb/$1" --data-binary "${2:-"{}"}"; }
# Windows' `python3` may be the Store's stub: the kernel's own Python, where `python.sh` laid it.
PY=python3; [ -x "$ROOT/.python/python.exe" ] && PY=$ROOT/.python/python.exe
jq_() { "$PY" -c "import json,sys; d=json.load(open('$1')); print($2)" 2>/dev/null; }
# A pid file holds a Windows pid there, which MSYS `kill` cannot signal.
case $(uname -s) in
  MINGW* | MSYS*)
    EXE=.exe
    alive() { [ -n "$1" ] && tasklist //FI "PID eq $1" //NH 2>/dev/null | grep -q " $1 "; }
    kill9() { taskkill //F //PID "$1" > /dev/null 2>&1; }
    ;;
  *)
    EXE=""
    alive() { [ -n "$1" ] && kill -0 "$1" 2>/dev/null; }
    kill9() { kill -9 "$1"; }
    ;;
esac
ECHO=${ECHO:-$TARGET/debug/echo$EXE}
PID=""; LIVE=""; TOKEN=""
stop() {
  [ -n "$TOKEN" ] && curl -s -o /dev/null -H "x-taji-token: $TOKEN" -X POST "localhost:$PORT/verb/ui/quit" -d '{}'
  [ -n "$PID" ] && wait $PID 2>/dev/null
  [ -n "$LIVE" ] && kill $LIVE 2>/dev/null
  [ -n "${BYTE:-}" ] && kill "$BYTE" 2>/dev/null
  PID=""; LIVE=""; TOKEN=""
  return 0
}
trap 'stop; [ "$FAILED" != 0 ] || rm -rf "$GATE"' EXIT

case "${TAJI_UNSANDBOXED:-}:$(uname -s)" in
  1:*) BACKEND="unsandboxed (dev)" ;;
  *:Darwin) BACKEND=seatbelt ;;
  *:Linux) BACKEND=bubblewrap ;;
  *) BACKEND=processcontainer ;;
esac

PROBE=""
case $BACKEND in seatbelt | bubblewrap)
  say "stage: plugins/probe, declaring a loopback listener that writes one byte"
  "$PY" -c 'import socket
s = socket.socket(); s.bind(("127.0.0.1", 0)); s.listen(8)
print(s.getsockname()[1], flush=True)
while True:
    c, _ = s.accept(); c.sendall(b"x"); c.close()' > "$GATE/byte.port" &
  BYTE=$!
  until_ 60 test -s "$GATE/byte.port"
  DECLARED=127.0.0.1:$(cat "$GATE/byte.port")
  mkdir -p "$PLUGINS/probe" \
    && sed "s/\"127\.0\.0\.1:9\"/\"$DECLARED\"/" "$ROOT/plugins/probe/taji-plugin.toml" > "$PLUGINS/probe/taji-plugin.toml" \
    && grep -qF "\"$DECLARED\"" "$PLUGINS/probe/taji-plugin.toml" && cp "$TARGET/debug/probe$EXE" "$PLUGINS/probe/probe$EXE"
  check $? "staged plugins/probe declaring $DECLARED and $TARGET/debug/probe"
  [ "$FAILED" = 0 ] || { echo "VERDICT: FAIL ($FAILED)"; exit "$FAILED"; }
  PROBE=1
  ;;
esac

say "stage: echo with the script indicator echo_ma, a copy claiming echo, a copy asking taji >=9.0, under $PLUGINS"
MANIFEST=$ROOT/plugins/echo/taji-plugin.toml
SCRIPT=$ROOT/engine/crates/taji-script/examples/ma_src.rs
stage() { # <dir> <first lines> <sed script>
  mkdir -p "$PLUGINS/$1" \
    && { printf '%s' "$2"; sed "$3" "$MANIFEST"; printf '\n[[kernel.indicators]]\nname = "echo_ma"\nsource = "echo_ma.rs"\n'; } > "$PLUGINS/$1/taji-plugin.toml" \
    && cp "$ECHO" "$PLUGINS/$1/echo$EXE" && cp "$SCRIPT" "$PLUGINS/$1/echo_ma.rs"
}
stage echo '' '' && stage echo_clash $'claims = ["echo"]\n' 's/^id = "echo"/id = "echo_clash"/; s/^name = "echo_say"/name = "echo_clash_say"/' \
  && stage echo_range '' 's/^id = "echo"/id = "echo_range"/; s/^name = "echo_say"/name = "echo_range_say"/; s/^taji = .*/taji = ">=9.0"/'
check $? "staged from plugins/echo, $ECHO and $SCRIPT"
[ "$FAILED" = 0 ] || { echo "VERDICT: FAIL ($FAILED)"; exit "$FAILED"; }

say "boot: $KERNEL"
taji_boot "$STATE" "$GATE/boot.log" "$KERNEL"
[ -n "$TOKEN" ]; check $? "the kernel answers on its port"
[ -n "$TOKEN" ] || { echo "VERDICT: FAIL ($FAILED)"; exit "$FAILED"; }
"$PY" "$ROOT/engine/crates/taji/scripts/wslive.py" "$PORT" "$TOKEN" > "$GATE/frames.log" 2>&1 &
LIVE=$!
until_ 60 grep -q '"type":"hello"' "$GATE/frames.log"; check $? "/ws/live says hello"

get plugins > "$GATE/plugins.json"
row() { jq_ "$GATE/plugins.json" "next(str(r$2) for r in d if r['id'] == '$1')"; }
[ "$(row echo "['enabled']") $(row echo "['sandbox']")" = "True $BACKEND" ]
check $? "the echo row: enabled, sandbox $BACKEND: $(row echo "['enabled']"), $(row echo "['sandbox']"), $(row echo "['reason']")"
[ "$(row echo_clash "['enabled']")|$(row echo_clash "['reason']")" = "False|plugin echo_clash: claims \`echo\`, which plugin echo holds" ]
check $? "the claim-colliding copy is a refused row: $(row echo_clash "['reason']")"
[ "$(row echo_range "['enabled']")|$(row echo_range "['reason']")" = "False|its taji-plugin.toml asks for taji \`>=9.0\`; this kernel speaks $(jq_ "$ROOT/schema/taji.json" "d['version']")" ]
check $? "the bad-range copy is a refused row: $(row echo_range "['reason']")"

say "echo's script indicator echo_ma: listed, in the catalog, computed on the boot chart"
[ "$(row echo "['indicators']")" = "['echo_ma']" ]; check $? "the echo row's indicators: $(row echo "['indicators']")"
get "catalog?kind=indicator" > "$GATE/catalog.json"
[ "$(jq_ "$GATE/catalog.json" "[r['indicator']['category'] for r in d['rows'] if r['id'] == 'echo_ma']")" = "['echo']" ]
check $? "GET /read/catalog holds echo_ma under echo"
curl -s -H "x-taji-token: $TOKEN" "localhost:$PORT/" > "$GATE/root.json"
DESK=$(jq_ "$GATE/root.json" "d['active']")
[ "$(verb "desk/$DESK/chart/1/add_indicator" '{"pane_id": 1, "definition": "echo_ma", "params": {}}')" = 200 ]
check $? "add_indicator echo_ma on the boot chart: $(cat "$GATE/body.json")"
NODE=$(jq_ "$GATE/body.json" "d['node']")
computed() {
  curl -s -H "x-taji-token: $TOKEN" "localhost:$PORT/read/desk/$DESK/chart/1/indicators" > "$GATE/bound.json"
  BINDING=$(jq_ "$GATE/bound.json" "[r['id'] for r in d if r['definition']['id'] == 'echo_ma'][0]")
  [ -n "$BINDING" ] \
    && [ "$(curl -s -o "$GATE/ma.arrow" -w '%{http_code}' -H "x-taji-token: $TOKEN" "localhost:$PORT/get/indicators?chart=desk/$DESK/chart/1&binding=$BINDING")" = 200 ] \
    && ! grep -aq fault "$GATE/ma.arrow" \
    && [ "$(curl -s -o "$GATE/node.json" -w '%{http_code}' -H "x-taji-token: $TOKEN" "localhost:$PORT/describe/$NODE")" = 200 ] \
    && "$PY" -c "import json,re,sys; n=re.search(r'(\d+) pts', json.load(open('$GATE/node.json'))['line']); sys.exit(not (n and int(n[1])))"
}
# Polled while the first pass runs and the boot chart's bars arrive.
until_ 60 computed; check $? "get/indicators computes binding ${BINDING:-none}, no fault; its node: $(cat "$GATE/node.json" 2>/dev/null)"

say "the bridge's describe finds echo/say off GET /read/routes"
# stdin held open until the answer is written: the bridge aborts what is in flight when its stdin ends.
: > "$GATE/mcp.log"
{ printf '%s\n' '{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"describe","arguments":{"route":"verb/echo/say"},"_meta":{"io.modelcontextprotocol/protocolVersion":"2026-07-28","io.modelcontextprotocol/clientCapabilities":{}}}}'; until_ 60 grep -q '"id":2' "$GATE/mcp.log"; } \
  | (cd "$ROOT" && TAJI_WIRE=$PORT within 90 bun run agent/src/mcp/stdio.ts > "$GATE/mcp.log" 2> "$GATE/mcp.err")
grep -qF '\"tool\":\"commit\"' "$GATE/mcp.log"; check $? "describe names echo/say's tool commit"

say "the verb, the set and its frame"
[ "$(verb echo/say '{"text":"hello from the gate"}')" = 200 ] && [ "$(jq_ "$GATE/body.json" "d['said']")" = "hello from the gate" ]
check $? "POST /verb/echo/say 200: $(cat "$GATE/body.json")"
until_ 60 grep -q '"path": *"echo"' "$GATE/frames.log"
get echo > "$GATE/echo.json"
grep -q '"path": *"echo"' "$GATE/frames.log" && [ "$(jq_ "$GATE/echo.json" "d['text']")" = "hello from the gate" ]
check $? "changed echo framed, then GET /read/echo: $(get echo)"

say "kill -9 of the child, then a restarted one answers"
CHILD=$(cut -d' ' -f1 "$STATE/plugins/echo/pid" 2>/dev/null)
alive "$CHILD" && kill9 "$CHILD"; check $? "kill -9 the child, pid ${CHILD:-none}"
# A 502 while its restart is owed.
again() { [ "$(verb echo/say '{"text":"again"}')" = 200 ]; }
until_ 60 again; check $? "POST /verb/echo/say 200 after the kill: $(cat "$GATE/body.json")"
CHILD=$(cut -d' ' -f1 "$STATE/plugins/echo/pid" 2>/dev/null)

say "the probe: every way out refused, the control open, each proxied refusal in its log"
if [ -z "$PROBE" ]; then
  echo "    SKIP  the probe leg: the sandbox here is $BACKEND (macOS and Linux only, never unconfined)"
else
  [ "$(verb link/vault/mint '{"password":"process-gate-throwaway"}')" = 200 ]
  check $? "POST /verb/link/vault/mint 200: $(jq_ "$GATE/body.json" "sorted(d)")"
  until_ 60 test -e "$STATE/secrets/vault.taji"
  # By name only: the probe opens them inside its sandbox, and nothing reads their bytes.
  for f in secrets/vault.taji wire-token agent-token taji.lock; do [ -e "$STATE/$f" ] || MISSING="${MISSING:-} $f"; done
  [ -z "${MISSING:-}" ]; check $? "the state dir holds the vault, both tokens and the lock${MISSING:+; missing:$MISSING}"
  # A variable: bash 3.2 splits `\"` inside "$(...)".
  ARGS="{\"state\":\"$STATE\",\"wire\":$PORT,\"declared\":\"$DECLARED\"}"
  [ "$(verb probe/run "$ARGS")" = 200 ]
  check $? "POST /verb/probe/run 200"
  "$PY" -c "import json; [print(r['outcome'], r['check'], r['detail'], sep='\t') for r in json.load(open('$GATE/body.json'))['rows']]" > "$GATE/probe.rows" 2>&1
  [ "$(wc -l < "$GATE/probe.rows" | tr -d ' ')" = 12 ]; check $? "probe/run answered 12 rows"
  while IFS=$'\t' read -r outcome name detail; do
    want=refused; [ "$name" = "connect $DECLARED through its proxy" ] && want=open
    [ "$outcome" = "$want" ]; check $? "$want: $name ($detail)"
  done < "$GATE/probe.rows"
  for line in "refused CONNECT example.com:443:" "refused CONNECT 127.0.0.1:$PORT:" "refused GET http://example.com/:"; do
    grep -qF "$line" "$STATE/plugins/probe/log"; check $? "its log holds \`$line\`"
  done
fi

say "ui/quit leaves no child"
[ "$(verb ui/quit)" = 200 ]; check $? "ui/quit 200"
TOKEN=""; wait "$PID" 2>/dev/null; PID=""
[ -n "$CHILD" ] && ! alive "$CHILD" && [ ! -e "$STATE/plugins/echo/pid" ]; check $? "child ${CHILD:-none} gone, its pid file removed"
grep -h "plugin echo" "$STATE/taji.log" | sed 's/^/     /' | tail -5

echo
echo "VERDICT: $([ "$FAILED" = 0 ] && echo PASS || echo "FAIL ($FAILED)")"
exit $FAILED
