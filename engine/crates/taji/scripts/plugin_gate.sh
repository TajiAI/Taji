#!/usr/bin/env bash
# The plugin gate (`docs/architecture/plugins.md`): the seam, proven by
# `plugins/hello` composed by the `hello` example
# (`engine/crates/taji-open/examples/hello.rs`, its page
# `ui/walk/hello.tsx`). Builds the example and its page bundle, then on
# a throwaway state dir and Taji home: a headless boot lists the plugin on
# `GET /read/plugins` and the root, the bridge's `describe` names
# `hello/wave`'s tool `commit`, `POST /verb/hello/wave` answers 200 and frames
# `changed hello` and a body `[]` 400 `bad_args`, `?view=hello` renders in a
# headless Chromium and waves, the skill fragment and `references/plugins.md`
# are laid beside a laid skill, and hello's script indicator `hello_rsi` is
# the catalog (no built-ins composed) and binds on the boot chart; a relaunch
# under `HELLO_OFF=1` answers the verb 403 `plugin_disabled` with the reason
# while the node still reads, keeps the binding faulted with the reason and
# refuses an add; a relaunch without computes it and leaves the layout file's
# bytes as they were before the disable. Then
# tier 2: `process_gate.sh` on `taji-open`, `plugins/echo` and `plugins/probe`, all built
# here. Then `cargo test -p taji --lib plugin` and `make test`. Exit code = FAIL count.
ROOT=$(cd "$(dirname "$0")/../../../.." && pwd)
. "$ROOT/engine/crates/taji/scripts/boot.sh"
TARGET=${CARGO_TARGET_DIR:-$ROOT/target}
GATE=$ROOT/target/gate/plugin
rm -rf "$GATE"; mkdir -p "$GATE"
STATE=$GATE/state; STORE=$GATE/store; HOME_DIR=$GATE/home
mkdir -p "$STATE" "$STORE" "$HOME_DIR/skills"
cp -R "$ROOT/agent/skills/taji" "$HOME_DIR/skills/taji"
UI=$ROOT/target/ui-hello

export TAJI_NO_UPDATE_CHECK=1 TAJI_NO_REPORT=1 TAJI_STATE_DIR=$STATE TAJI_STORE_DIR=$STORE
export TAJI_HOME=$HOME_DIR TAJI_UI_DIR=$UI
export RUST_LOG=${RUST_LOG:-info,taji=info}
export DISPLAY=${DISPLAY:-:0}

FAILED=0
N=0
check() { # <ok?> <what>
  N=$((N + 1))
  if [ "$1" = 0 ]; then printf '%2d PASS  %s\n' "$N" "$2"
  else printf '%2d FAIL  %s\n' "$N" "$2"; FAILED=$((FAILED + 1)); fi
}
say() { printf '\n== %s\n' "$*"; }
get() { curl -s -H "x-taji-token: $TOKEN" "localhost:$PORT/read/$1"; }
code() { curl -s -o "$GATE/body.json" -w '%{http_code}' -H "x-taji-token: $TOKEN" "localhost:$PORT/$1"; }
verb() { curl -s -H "x-taji-token: $TOKEN" -H 'content-type: application/json' \
  -o "$GATE/body.json" -w '%{http_code}' -X POST "localhost:$PORT/verb/$1" --data-binary "${2:-"{}"}"; }
jq_() { python3 -c "import json,sys; d=json.load(open('$1')); print($2)" 2>/dev/null; }
# rows <file> [<binding>]: a get/indicators read of the binding (default $BINDING) into $GATE/<file>; its status.
rows() { curl -s -o "$GATE/$1" -w '%{http_code}' -H "x-taji-token: $TOKEN" "localhost:$PORT/get/indicators?chart=desk/$DESK/chart/1&binding=${2:-$BINDING}"; }
# chart/indicators' hello_rsi binding id, polled while the first pass runs.
bound() {
  for _ in $(seq 1 25); do
    get "desk/$DESK/chart/1/indicators" > "$GATE/$1"
    B=$(jq_ "$GATE/$1" "[r['id'] for r in d if r['definition']['id'] == 'hello_rsi'][0]")
    [ -n "$B" ] && [ "$(rows "$1.arrow" "$B")" = 200 ] && echo "$B" && return
    sleep 0.2
  done
}
# computes <file>: get/indicators serves the binding with no fault, and its
# node describes points, polled while the boot chart's bars arrive.
computes() {
  for _ in $(seq 1 50); do
    [ "$(rows "$1")" = 200 ] && ! grep -aq fault "$GATE/$1" && [ "$(code "describe/$NODE")" = 200 ] &&
      python3 -c "import json,re,sys; n=re.search(r'(\d+) pts', json.load(open('$GATE/body.json'))['line']); sys.exit(not (n and int(n[1])))" &&
      return 0
    sleep 0.2
  done
  return 1
}
ADD='{"pane_id": 1, "definition": "hello_rsi", "params": {}}'
PID=""; LIVE=""; TOKEN=""; DESK=""; BINDING=""; NODE=""
stop() {
  [ -n "$TOKEN" ] && curl -s -o /dev/null -H "x-taji-token: $TOKEN" -X POST "localhost:$PORT/verb/ui/quit" -d '{}'
  [ -n "$PID" ] && wait $PID 2>/dev/null
  [ -n "$LIVE" ] && { kill $LIVE 2>/dev/null; wait $LIVE 2>/dev/null; exec 5<&-; }
  PID=""; LIVE=""; TOKEN=""
  return 0
}
trap stop EXIT
# heard <pattern>: /ws/live's lines read off fd 5 into frames.log until one matches (grep -E); each read's 60 s only a hang guard.
heard() {
  local line
  while IFS= read -r -t 60 line <&5; do
    printf '%s\n' "$line" >> "$GATE/frames.log"
    printf '%s\n' "$line" | grep -qE "$1" && return 0
  done
  return 1
}
boot() { # <log name>: the bridge below reads the port each boot took
  taji_boot "$STATE" "$GATE/$1.log" "$TARGET/debug/examples/hello" && export TAJI_WIRE=$PORT
}

say "build: the hello example and its page bundle"
(cd "$ROOT" && cargo build -p taji-open --example hello > "$GATE/build.log" 2>&1); check $? "cargo build -p taji-open --example hello"
(cd "$ROOT/ui" && TAJI_UI_PLUGINS=ui/walk/hello.tsx TAJI_UI_OUT=../target/ui-hello pnpm exec vite build > "$GATE/vite.log" 2>&1); check $? "the hello page bundle built into target/ui-hello (TAJI_UI_PLUGINS)"

say "boot 1: hello enabled, $STATE"
boot boot1
[ -n "$TOKEN" ]; check $? "the kernel answers on its port"
[ -n "$TOKEN" ] || { echo "VERDICT: FAIL ($FAILED)"; exit 1; }
mkfifo "$GATE/live"
python3 "$(dirname "$0")/wslive.py" "$PORT" "$TOKEN" > "$GATE/live" 2> "$GATE/live.err" &
LIVE=$!
exec 5< "$GATE/live"
heard '"type":"hello"'; check $? "/ws/live says hello: $(cat "$GATE/live.err")"

get plugins > "$GATE/plugins.json"
[ "$(jq_ "$GATE/plugins.json" "[r['id']+' '+str(r['enabled'])+' '+r['verbs'][0]['name']+' '+r['verbs'][0]['route'] for r in d if r['id'] == 'hello'][0]")" = "hello True hello_wave hello/wave" ]
check $? "GET /read/plugins lists hello, enabled, verb hello_wave at hello/wave: $(tr -d '\n' < "$GATE/plugins.json" | cut -c1-120)"
LINE=$(jq_ "$GATE/plugins.json" "'%d plugins, %d enabled, %d verbs' % (len(d), sum(p['enabled'] for p in d), sum(len(p['verbs']) for p in d))")
[ "$(code describe/plugins)" = 200 ] && grep -qF "\"$LINE\"" "$GATE/body.json"; check $? "GET /describe/plugins: $(cat "$GATE/body.json")"
curl -s -H "x-taji-token: $TOKEN" "localhost:$PORT/" > "$GATE/root.json"
[ "$(jq_ "$GATE/root.json" "str([r['id'] for r in d['plugins'] if r['id'] == 'hello'][0])+' '+str(d['hello_waves'])")" = "hello 0" ]; check $? "GET / carries the plugins rows and the field hello_waves: 0"
[ "$(code read/hello)" = 200 ] && [ "$(jq_ "$GATE/body.json" "d['waves']")" = 0 ]; check $? "GET /read/hello: $(cat "$GATE/body.json")"
[ "$(code describe/hello)" = 200 ] && grep -q "how many waves" "$GATE/body.json"; check $? "GET /describe/hello: $(cat "$GATE/body.json")"

say "the bridge's describe finds hello/wave off GET /read/routes"
# stdin held open until the answer is read: the bridge aborts what is in flight when its stdin ends.
mkfifo "$GATE/mcp.in" "$GATE/mcp.out"
(cd "$ROOT" && within 60 bun run agent/src/mcp/stdio.ts < "$GATE/mcp.in" > "$GATE/mcp.out" 2> "$GATE/mcp.err") &
exec 6> "$GATE/mcp.in" 7< "$GATE/mcp.out"
printf '%s\n' '{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"describe","arguments":{"route":"verb/hello/wave"},"_meta":{"io.modelcontextprotocol/protocolVersion":"2026-07-28","io.modelcontextprotocol/clientCapabilities":{}}}}' >&6
while IFS= read -r -t 60 line <&7; do
  printf '%s\n' "$line" >> "$GATE/mcp.log"
  case $line in *'"id":2'*) break ;; esac
done
exec 6>&-
cat <&7 >> "$GATE/mcp.log"
exec 7<&-
grep -qF '\"tool\":\"commit\"' "$GATE/mcp.log"; check $? "describe names hello/wave's tool commit: $(cut -c1-200 "$GATE/mcp.log")"

say "the verb, its event and its frame"
[ "$(verb hello/wave)" = 200 ]; check $? "POST /verb/hello/wave 200: $(cat "$GATE/body.json")"
[ "$(verb hello/wave '[]')" = 400 ] && [ "$(jq_ "$GATE/body.json" "d['error']")" = bad_args ]; check $? "POST /verb/hello/wave [] 400 bad_args: $(cat "$GATE/body.json")"
for _ in $(seq 1 20); do [ "$(get hello | jq_ /dev/stdin "d['waves']" 2>/dev/null)" = 1 ] && break; sleep 0.2; done
get hello > "$GATE/hello.json"; [ "$(jq_ "$GATE/hello.json" "d['waves']")" = 1 ]; check $? "GET /read/hello counts the wave: $(cat "$GATE/hello.json")"
heard '"path": *"hello"'; check $? "/ws/live framed changed hello"
kill $LIVE; wait $LIVE 2>/dev/null; exec 5<&-; LIVE=""
curl -s -H "x-taji-token: $TOKEN" "localhost:$PORT/" > "$GATE/root2.json"
[ "$(jq_ "$GATE/root2.json" "d['hello_waves']")" = 1 ]; check $? "the root's hello_waves moved to 1"

say "the page: ?view=hello in a headless Chromium"
[ "$(verb ui/open)" = 200 ]; check $? "ui/open: $(cat "$GATE/body.json")"
URL=$(jq_ "$GATE/body.json" "d['url']")
(cd "$ROOT/ui" && bun run walk/plugin_page.ts "$URL" > "$GATE/page.log" 2>&1); page=$?
sed 's/^/     /' "$GATE/page.log"
check $page "the hello page renders, reads the node and waves"

say "the skill: fragments laid beside a laid skill"
grep -q '<!-- plugin:hello -->' "$HOME_DIR/skills/taji/SKILL.md" && grep -q '## Hello' "$HOME_DIR/skills/taji/SKILL.md"; check $? "SKILL.md carries the hello section"
grep -q 'POST /verb/hello/wave' "$HOME_DIR/skills/taji/references/plugins.md"; check $? "references/plugins.md names POST /verb/hello/wave"

say "the script indicator hello_rsi, the only one composed"
[ "$(jq_ "$GATE/plugins.json" "','.join([r for r in d if r['id'] == 'hello'][0]['indicators'])")" = hello_rsi ]; check $? "GET /read/plugins: hello's indicators are hello_rsi"
get catalog > "$GATE/catalog.json"
[ "$(jq_ "$GATE/catalog.json" "','.join(r['definition'] + ' ' + r['category'] for r in d if r['category'] == 'hello' or r['definition'].startswith('hello'))")" = "hello_rsi hello" ]; check $? "GET /read/catalog holds hello_rsi under hello, and nothing else of hello's: $(cut -c1-120 "$GATE/catalog.json")"
DESK=$(jq_ "$GATE/root.json" "d['active']")
[ "$(verb "desk/$DESK/chart/1/add_indicator" "$ADD")" = 200 ]; check $? "add_indicator hello_rsi on the boot chart: $(cat "$GATE/body.json")"
NODE=$(jq_ "$GATE/body.json" "d['node']")
BINDING=$(bound bound1.json)
[ -n "$BINDING" ]; check $? "chart/indicators lists it: $(cut -c1-160 "$GATE/bound1.json")"
computes computed1.arrow; check $? "get/indicators serves it, no fault; its node: $(cat "$GATE/body.json")"
[ "$(verb ui/quit)" = 200 ]; check $? "ui/quit 200"
stop
LAYOUT=$(ls "$STATE"/desks/*/layout.json | head -1)
cp "$LAYOUT" "$GATE/layout1.json"

say "boot 2: HELLO_OFF=1"
HELLO_OFF=1 boot boot2
[ -n "$TOKEN" ]; check $? "the kernel answers again on its port"
get plugins > "$GATE/plugins2.json"
[ "$(jq_ "$GATE/plugins2.json" "[str(r['enabled'])+' '+r['reason'] for r in d if r['id'] == 'hello'][0]")" = "False HELLO_OFF=1 is set" ]; check $? "GET /read/plugins: enabled false, reason HELLO_OFF=1 is set"
[ "$(verb hello/wave)" = 403 ] && [ "$(jq_ "$GATE/body.json" "d['error']+' '+d['reason']")" = "plugin_disabled HELLO_OFF=1 is set" ]; check $? "POST /verb/hello/wave 403: $(cat "$GATE/body.json")"
[ "$(code read/hello)" = 200 ]; check $? "GET /read/hello still reads while disabled: $(cat "$GATE/body.json")"
[ "$(bound bound2.json)" = "$BINDING" ]; check $? "chart/indicators still lists the binding"
[ "$(rows held.arrow)" = 200 ] && grep -aqF '"message":"hello is disabled: HELLO_OFF=1 is set"' "$GATE/held.arrow"; check $? "get/indicators carries its fault: hello is disabled: HELLO_OFF=1 is set"
[ "$(verb "desk/$DESK/chart/1/add_indicator" "$ADD")" = 400 ] && grep -qF "hello is disabled: HELLO_OFF=1 is set" "$GATE/body.json"; check $? "an add is refused: $(cat "$GATE/body.json")"
[ "$(verb ui/quit)" = 200 ]; check $? "ui/quit 200"
stop
cmp -s "$GATE/layout1.json" "$LAYOUT"; check $? "the layout file is byte-identical after the disabled boot"

say "boot 3: hello enabled again"
boot boot3
[ -n "$TOKEN" ]; check $? "the kernel answers again on its port"
[ "$(bound bound3.json)" = "$BINDING" ] && computes computed3.arrow; check $? "the binding computes again, no fault; its node: $(cat "$GATE/body.json")"
[ "$(verb ui/quit)" = 200 ]; check $? "ui/quit 200"
stop
cmp -s "$GATE/layout1.json" "$LAYOUT"; check $? "the layout file's bytes equal those before the disable"

say "tier 2: process_gate.sh"
(cd "$ROOT" && cargo build -p taji-open -p echo -p probe > "$GATE/build-process.log" 2>&1); check $? "cargo build -p taji-open -p echo -p probe"
KERNEL=$TARGET/debug/taji bash "$(dirname "$0")/process_gate.sh" > "$GATE/process.log" 2>&1
check $? "process_gate.sh ($GATE/process.log): $(grep VERDICT "$GATE/process.log")"

say "the suites"
(cd "$ROOT" && cargo test -p taji --lib plugin > "$GATE/test-plugin.log" 2>&1); check $? "cargo test -p taji --lib plugin: $(grep -E '^test result' "$GATE/test-plugin.log" | head -1)"
(cd "$ROOT" && make test > "$GATE/make-test.log" 2>&1); check $? "make test: $(grep -E '^(agent|ui|window) test: +([0-9]+ (pass|fail)|\(fail\))' "$GATE/make-test.log" | tr '\n' ' ')"

echo
echo "VERDICT: $([ "$FAILED" = 0 ] && echo PASS || echo "FAIL ($FAILED)")"
exit $FAILED
