#!/usr/bin/env bash
# The register gate: the kernel's `agent/connect`, over `agent/src/register.ts`
# and `agent/src/mcp/stdio.ts` run from source, under a throwaway HOME that holds the config dir of each
# platform `register.ts` detects (Claude Code, Cursor, Codex, Antigravity, Claude Desktop, Muse Code), with a
# keyless headless `KERNEL` (default the workspace's debug `taji`, `cargo build -p taji-open`) on state, store and
# Taji home outside that HOME. No model, no keys; builds nothing. Steps: copy the HOME, `agent/connect` every
# platform, then per platform:
#   - its config holds one `taji` entry whose command is the bridge and whose env names TAJI_WIRE;
#   - that entry spawned as written (plus the state dir, which the entry cannot carry) and spoken to over stdio
#     JSON-RPC lists exactly the nine tools;
#   - with `taji_sim`'s approvals on, `order` of a buy of 1 AAPL at a limit far under the market answers an
#     `approval` id and the account's orders hold none;
#   - `call` of `plugins/install` is refused (the bridge's own catalog check), and the same route posted on the
#     bridge's agent token is the kernel's 403 `scope`;
#   - the skill lies byte for byte where that platform loads it (Claude Code's `~/.claude/skills`, the others'
#     shared `~/.agents/skills`; Claude Desktop has none).
# Then `agent/disconnect` (every platform found): `diff -r` of the HOME against the copy taken before is empty.
# Darwin and Linux. Exit code = FAIL count.
ROOT=$(cd "$(dirname "$0")/../../../.." && pwd)
. "$ROOT/engine/crates/taji/scripts/boot.sh"
TARGET=${CARGO_TARGET_DIR:-$ROOT/target}
KERNEL=${KERNEL:-$TARGET/debug/taji}
GATE=$ROOT/target/gate/register
rm -rf "$GATE"; mkdir -p "$GATE"
HOME_DIR=$GATE/home; STATE=$GATE/state; STORE=$GATE/store; TAJI_HOME_DIR=$GATE/taji-home; BIN=$GATE/bin
mkdir -p "$HOME_DIR" "$STATE" "$STORE" "$TAJI_HOME_DIR/skills" "$BIN"

FAILED=0
N=0
check() { # <ok?> <what>
  N=$((N + 1))
  if [ "$1" = 0 ]; then printf '%2d PASS  %s\n' "$N" "$2"
  else printf '%2d FAIL  %s\n' "$N" "$2"; FAILED=$((FAILED + 1)); fi
}
say() { printf '\n== %s\n' "$*"; }
PY=python3
get() { curl -s -H "x-taji-token: $TOKEN" "localhost:$PORT/read/$1"; }
verb() { # <route> <body>: the status; the answer in $GATE/body.json
  curl -s -H "x-taji-token: $TOKEN" -H 'content-type: application/json' -o "$GATE/body.json" -w '%{http_code}' \
    -X POST "localhost:$PORT/verb/$1" --data-binary "${2:-"{}"}"
}
# <file> <python expression over d, the file's JSON>; the expressions are this script's own, never an input.
pyx() { "$PY" -I -c 'import json,sys; d=json.load(open(sys.argv[1])); print(eval(sys.argv[2]))' "$1" "$2" 2>&1; }
PID=""; TOKEN=""
stop() {
  [ -n "$TOKEN" ] && curl -s -o /dev/null -H "x-taji-token: $TOKEN" -X POST "localhost:$PORT/verb/ui/quit" -d '{}'
  [ -n "$PID" ] && wait "$PID" 2>/dev/null
  PID=""; TOKEN=""
  return 0
}
trap stop EXIT

# id -> config file, its format, the table that holds the servers, where the skill lies ("" none).
case $(uname -s) in Darwin) APPSUP=$HOME_DIR/Library/Application\ Support ;; *) APPSUP=$HOME_DIR/.config ;; esac
IDS="claude-code cursor codex antigravity claude-desktop muse"
platform() {
  case $1 in
    claude-code) echo "$HOME_DIR/.claude.json|json|mcpServers|$HOME_DIR/.claude/skills/taji" ;;
    cursor) echo "$HOME_DIR/.cursor/mcp.json|json|mcpServers|$HOME_DIR/.agents/skills/taji" ;;
    codex) echo "$HOME_DIR/.codex/config.toml|toml|mcp_servers|$HOME_DIR/.agents/skills/taji" ;;
    antigravity) echo "$HOME_DIR/.gemini/config/mcp_config.json|json|mcpServers|$HOME_DIR/.agents/skills/taji" ;;
    claude-desktop) echo "$APPSUP/Claude/claude_desktop_config.json|json|mcpServers|-" ;;
    muse) echo "$HOME_DIR/.config/muse/settings.json|json|mcp_servers|$HOME_DIR/.agents/skills/taji" ;;
  esac
}

# The two children the kernel runs from source: a dev checkout has no taji-register or taji-mcp beside the binary.
# Bun's transpiler cache would land in the HOME (bun.com/docs/runtime/environment-variables); a compiled binary has none.
BUN=$(command -v bun)
printf '#!/bin/sh\nBUN_RUNTIME_TRANSPILER_CACHE_PATH=0 TAJI_APPS_DIR=%s exec %s run %s "$@"\n' "$GATE/no-apps" "$BUN" "$ROOT/agent/src/register.ts" > "$BIN/taji-register"
printf '#!/bin/sh\nBUN_RUNTIME_TRANSPILER_CACHE_PATH=0 exec %s run %s "$@"\n' "$BUN" "$ROOT/agent/src/mcp/stdio.ts" > "$BIN/taji-mcp"
chmod +x "$BIN/taji-register" "$BIN/taji-mcp"
cp -R "$ROOT/agent/skills/taji" "$TAJI_HOME_DIR/skills/taji"

# One platform's entry, as its config holds it.
cat > "$GATE/entry.py" <<'PY'
import json, sys, tomllib
path, fmt, key = sys.argv[1:4]
with open(path, "rb") as f:
    cfg = tomllib.load(f) if fmt == "toml" else json.load(f)
servers = cfg.get(key) or {}
named = [k for k in servers if k.lower() == "taji"]
taji = servers.get("taji") or {}
print(json.dumps({"taji": len(named), "entry": {"command": taji.get("command"), "args": taji.get("args") or [], "env": taji.get("env") or {}}}))
PY

# One stdio session on an entry: initialize, tools/list, `order`, `call plugins/install`. Argv: the entry's JSON, HOME,
# the state dir, the bridge's stderr log. Prints {tools, order, install} as JSON.
cat > "$GATE/mcp.py" <<'PY'
import json, os, select, subprocess, sys, time
entry, home, state, log = json.loads(sys.argv[1]), *sys.argv[2:5]
env = {"PATH": os.environ["PATH"], "HOME": home, "TAJI_STATE_DIR": state, **entry["env"]}
proc = subprocess.Popen([entry["command"], *entry["args"]], env=env, stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                        stderr=open(log, "ab"))
fd, buf = proc.stdout.fileno(), b""

def line(deadline):
    global buf
    while b"\n" not in buf:
        if not select.select([fd], [], [], max(0, deadline - time.time()))[0]:
            raise TimeoutError("no answer from the bridge")
        chunk = os.read(fd, 65536)
        if not chunk:
            raise EOFError("the bridge closed its stdout")
        buf += chunk
    out, buf = buf.split(b"\n", 1)
    return out

def send(message):
    proc.stdin.write(json.dumps({"jsonrpc": "2.0", **message}).encode() + b"\n")
    proc.stdin.flush()

nth = 0
def rpc(method, params):
    global nth
    nth += 1
    send({"id": nth, "method": method, "params": params})
    deadline = time.time() + 60
    while True:
        message = json.loads(line(deadline))
        if message.get("id") == nth and ("result" in message or "error" in message):
            return message

def tool(name, args):
    answer = rpc("tools/call", {"name": name, "arguments": args})
    if "error" in answer:
        return {"error": True, "text": json.dumps(answer["error"])}
    result = answer["result"]
    # One line a part: the answer's own text, then the bridge's `seq: N`.
    return {"error": bool(result.get("isError")), "text": "\n".join(c.get("text", "") for c in result["content"])}

try:
    rpc("initialize", {"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "register_gate", "version": "1"}})
    send({"method": "notifications/initialized"})
    tools = [t["name"] for t in rpc("tools/list", {})["result"]["tools"]]
    # The agent places only a staged draft, by its rev: a raw place route is refused.
    staged = tool("stage", {"route": "verb/trading/taji_sim/draft/stage", "body": {
        "symbol": "equity:AAPL", "price": "1.00", "spot": "1.00", "side": "buy", "qty": "1", "order_type": "limit"}})
    rev = None if staged["error"] else json.loads(staged["text"].splitlines()[0]).get("rev")
    order = tool("order", {"route": "verb/trading/taji_sim/draft/place", "body": {"rev": rev}}) if rev else staged
    install = tool("call", {"route": "verb/plugins/install", "body": {}})
    print(json.dumps({"tools": tools, "staged": staged, "order": order, "install": install}))
finally:
    proc.kill()
PY

# The throwaway HOME: each platform's config dir, none of them holding a config yet.
mkdir -p "$HOME_DIR/.claude" "$HOME_DIR/.cursor" "$HOME_DIR/.codex" "$HOME_DIR/.gemini/config" "$HOME_DIR/.config/muse" "$APPSUP/Claude"
cp -R "$HOME_DIR" "$GATE/home.before"

say "boot: $KERNEL under HOME=$HOME_DIR"
export TAJI_NO_UPDATE_CHECK=1 TAJI_NO_REPORT=1 TAJI_STORE_DIR=$STORE TAJI_HOME=$TAJI_HOME_DIR
export TAJI_REGISTER=$BIN/taji-register TAJI_BRIDGE=$BIN/taji-mcp
# XDG_CONFIG_HOME too: on Linux Muse and Claude Desktop read it before HOME, and a CI runner sets it to its own.
taji_boot "$STATE" "$GATE/boot.log" env HOME="$HOME_DIR" XDG_CONFIG_HOME="$HOME_DIR/.config" "$KERNEL"
[ -n "$TOKEN" ]; check $? "the kernel answers on its port"
[ -n "$TOKEN" ] || { echo "VERDICT: FAIL ($FAILED)"; exit "$FAILED"; }

say "agent/connect: every platform"
LIST=$("$PY" -c 'import json,sys; print(json.dumps(sys.argv[1].split()))' "$IDS")
[ "$(verb agent/connect "{\"platforms\":$LIST}")" = 200 ]
check $? "agent/connect answers 200 ($(head -c 300 "$GATE/body.json"))"

say "approvals on for taji_sim"
[ "$(verb link/accounts/taji_sim/approvals '{"on":true}')" = 200 ]
check $? "link/accounts/taji_sim/approvals {on: true} answers 200"
get link/accounts > "$GATE/accounts.json"
[ "$(pyx "$GATE/accounts.json" "[r['approvals'] for r in d if r['id'] == 'taji_sim']")" = "[True]" ]
check $? "link.accounts reads taji_sim approvals true"

for ID in $IDS; do
  IFS="|" read -r CONFIG FMT KEY SKILL <<< "$(platform "$ID")"
  say "$ID: $CONFIG"
  "$PY" -I "$GATE/entry.py" "$CONFIG" "$FMT" "$KEY" > "$GATE/$ID.entry.json" 2>&1
  [ "$(pyx "$GATE/$ID.entry.json" "d['taji']")" = 1 ]
  check $? "$ID: the config holds one taji entry"
  [ "$(pyx "$GATE/$ID.entry.json" "d['entry']['command']")" = "$BIN/taji-mcp" ] && [ "$(pyx "$GATE/$ID.entry.json" "'TAJI_WIRE' in d['entry']['env']")" = True ]
  check $? "$ID: the entry's command is the bridge and its env names TAJI_WIRE"

  ENTRY=$("$PY" -I -c 'import json,sys; print(json.dumps(json.load(open(sys.argv[1]))["entry"]))' "$GATE/$ID.entry.json" 2>/dev/null)
  "$PY" -I "$GATE/mcp.py" "$ENTRY" "$HOME_DIR" "$STATE" "$GATE/$ID.bridge.log" > "$GATE/$ID.mcp.json" 2> "$GATE/$ID.mcp.err"
  [ "$(pyx "$GATE/$ID.mcp.json" "sorted(d['tools']) == sorted(['describe','read','call','commit','stage','order','wait','ui_open','link_choose'])")" = True ]
  check $? "$ID: the entry spawned as written lists exactly the nine tools"
  [ "$(pyx "$GATE/$ID.mcp.json" "bool(json.loads(d['order']['text'].splitlines()[0]).get('approval')) and not d['order']['error']")" = True ]
  check $? "$ID: order answers an approval id"
  [ "$(pyx "$GATE/$ID.mcp.json" "d['install']['error'] and 'not the agent' in d['install']['text']")" = True ]
  check $? "$ID: call of plugins/install is refused naming the agent"
  get trading/taji_sim/orders > "$GATE/orders.json"
  [ "$(pyx "$GATE/orders.json" "d['rows_total']")" = 0 ]
  check $? "$ID: the account's orders hold none"
  # The kernel holds 5 pending per account: each is declined before the next platform orders.
  get approvals > "$GATE/approvals.json"
  PARKED=$(pyx "$GATE/approvals.json" "' '.join(a['id'] for a in d if a['state'] == 'pending' and a['account'] == 'taji_sim')")
  [ "$(echo "$PARKED" | wc -w | tr -d ' ')" = 1 ]
  check $? "$ID: its order is the one approval pending on taji_sim"
  for A in $PARKED; do verb "approvals/$A/decline" > /dev/null; done
  if [ "$SKILL" = - ]; then
    echo "     no skill for $ID: skills knows no such platform"
  else
    cmp -s "$ROOT/agent/skills/taji/SKILL.md" "$SKILL/SKILL.md"
    check $? "$ID: the skill lies at ${SKILL#"$HOME_DIR"/}"
  fi
done

say "the kernel's own refusal of the agent token"
AGENT=$(cat "$STATE/agent-token")
CODE=$(curl -s -H "x-taji-token: $AGENT" -H 'content-type: application/json' -o "$GATE/body.json" -w '%{http_code}' \
  -X POST "localhost:$PORT/verb/plugins/install" --data-binary '{}')
[ "$CODE" = 403 ] && [ "$(pyx "$GATE/body.json" "d['error']")" = scope ]
check $? "POST plugins/install on the agent token answers 403 scope ($CODE $(head -c 200 "$GATE/body.json"))"

say "declined, the orders hold none"
get trading/taji_sim/orders > "$GATE/orders.json"
[ "$(pyx "$GATE/orders.json" "d['rows_total']")" = 0 ]
check $? "the account's orders hold none"

say "agent/disconnect: every platform"
[ "$(verb agent/disconnect)" = 200 ]
check $? "agent/disconnect answers 200 ($(head -c 300 "$GATE/body.json"))"
diff -r "$GATE/home.before" "$HOME_DIR" > "$GATE/home.diff" 2>&1
check $? "diff -r of the HOME before registering and now is empty ($(wc -l < "$GATE/home.diff" | tr -d ' ') lines in $GATE/home.diff)"
[ -s "$GATE/home.diff" ] && head -20 "$GATE/home.diff"

stop
echo
echo "VERDICT: $([ "$FAILED" = 0 ] && echo PASS || echo "FAIL ($FAILED)")"
exit "$FAILED"
