#!/usr/bin/env bash
# The Python gate: Python as a confined process on Taji's interpreter. Needs `make setup` (`.python`).
# (a) `cargo test -p taji-host --test python -- --ignored`: a plugin script and a source's worker, confined, and with
#     `GATE_ONLINE=1` alone its `network::` tests, which lay a written plugin's packages from PyPI; then
#     `cargo test -p taji-host --lib registry:: -- --ignored` (a confined lay ended at its first unreached host, on a
#     faked resolver), `cargo test -p taji --lib plugin_check:: -- --ignored` (plugin_check's Python leg) and
#     `cargo test -p taji --lib written::tests::heavy_routes::with_no_checkers_laid_and_no_network_a_python_write -- --ignored`
#     (a Python write's 503 with no checkers laid, on a faked resolver); then
#     each `plugins/*/scripts/python_gate.sh`, sourced: its tests `#[ignore = "runs Python: python_gate.sh"]` by
#     name, the real library over a fixture on `Worker::direct`; then the unit tests of `read_gate.py`, `ws_gate.py`,
#     `frame_scrub.py`, `agent_walk.py`, `remote_walk.py`, (Linux only: it reads /proc) `contend.py`, the plugin dev
#     recording's `replay.py` and the Python SDK's `taji.now()`.
# (b) `KERNEL` (default the workspace's debug `taji`) on throwaway state, store and Taji home, `TAJI_PLUGINS` holding
#     `plugins/pyecho`: its row enabled with this OS's `sandbox` word, `POST /verb/pyecho/say` answers its `said`,
#     the node `pyecho` reads the text, a `kill -9` of its Python is followed by a 200 from a restarted one, and no
#     child is alive after `ui/quit`.
# (c) The same kernel under `TAJI_PYTHON` naming an empty directory: it boots, and the row is refused with the `no Python` sentence.
# (d) `cargo tree -p taji-open -i pyo3` finds no package, and the kernel's binary names no `python` library (`otool -L`
#     on a Mac, else `ldd`).
# (e) `GATE_ONLINE=1` only (it dials PyPI): beside (b), a copy `pyecho_lock` whose lock pins `packaging` (its lines
#     from substrate/taji-python/requirements.lock) lays its environment, its `said` carries the version, and its
#     log holds no `refused`.
# (f) `GATE_ONLINE=1` only, beside (b): `plugins/pyvendor` (a source on `requests` and `websockets`, its lock laid
#     from PyPI) against `fake_vendor.py`, a key the gate makes and never prints: its row enabled, `link/data/link`
#     200, its January read answers the vendor's rows, `index:$WS` gets three frames within 15 s, the key is in no
#     file under its plugin dir, and its log holds no `refused`. The vendor is stopped on exit.
# A given `KERNEL` skips (a) and (d)'s tree, which hold the workspace; `GATE_CARGO_TESTS=0` (CI, whose test-linux runs
# them) skips (a)'s cargo tests.
# Builds nothing but (a)'s tests. Exit code = FAIL count.
# Under Git Bash `C:/…`, the one spelling bash, the kernel and a native Python all read.
ROOT=$(cd "$(dirname "$0")/../../../.." && { pwd -W 2>/dev/null || pwd; })
. "$ROOT/engine/crates/taji/scripts/boot.sh"
TARGET=${CARGO_TARGET_DIR:-$ROOT/target}
PACKAGE=${KERNEL:+1}
KERNEL=${KERNEL:-$TARGET/debug/taji}
GATE=$ROOT/target/gate/python
rm -rf "${GATE:?}"; mkdir -p "$GATE"
STATE=$GATE/state; STORE=$GATE/store; HOME_DIR=$GATE/home; PLUGINS=$GATE/plugins
mkdir -p "$STATE" "$STORE" "$HOME_DIR/skills" "$PLUGINS"

export TAJI_NO_UPDATE_CHECK=1 TAJI_NO_REPORT=1 TAJI_STORE_DIR=$STORE TAJI_HOME=$HOME_DIR TAJI_PLUGINS=$PLUGINS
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
JSON=python3; [ -x "$ROOT/.python/python.exe" ] && JSON=$ROOT/.python/python.exe
jq_() { "$JSON" -c "import json,sys; d=json.load(open('$1')); print($2)" 2>/dev/null; }
# A pid file holds a Windows pid there, which MSYS `kill` cannot signal.
case $(uname -s) in
  MINGW* | MSYS*)
    alive() { [ -n "$1" ] && tasklist //FI "PID eq $1" //NH 2>/dev/null | grep -q " $1 "; }
    kill9() { taskkill //F //PID "$1" > /dev/null 2>&1; }
    ;;
  *)
    alive() { [ -n "$1" ] && kill -0 "$1" 2>/dev/null; }
    kill9() { kill -9 "$1"; }
    ;;
esac
PID=""; TOKEN=""; VPID=""
stop() {
  [ -n "$VPID" ] && kill "$VPID" 2>/dev/null
  [ -n "$TOKEN" ] && curl -s -o /dev/null -H "x-taji-token: $TOKEN" -X POST "localhost:$PORT/verb/ui/quit" -d '{}'
  [ -n "$PID" ] && wait $PID 2>/dev/null
  PID=""; TOKEN=""
  return 0
}
trap stop EXIT
quit() { # ui/quit, then the kernel's exit
  [ "$(verb ui/quit)" = 200 ]; check $? "ui/quit 200"
  TOKEN=""; wait "$PID" 2>/dev/null; PID=""
}

case "${TAJI_UNSANDBOXED:-}:$(uname -s)" in
  1:*) BACKEND="unsandboxed (dev)" ;;
  *:Darwin) BACKEND=seatbelt ;;
  *:Linux) BACKEND=bubblewrap ;;
  *) BACKEND=processcontainer ;;
esac

if [ -z "$PACKAGE" ]; then
  if [ "${GATE_CARGO_TESTS:-1}" != 0 ]; then
    say "(a) taji-host's Python tests"
    OFFLINE=(--skip network::); [ "${GATE_ONLINE:-}" = 1 ] && OFFLINE=()
    (cd "$ROOT" && cargo test -p taji-host --test python -- --ignored "${OFFLINE[@]}" > "$GATE/host.log" 2>&1)
    ok=$?
    check $ok "cargo test -p taji-host --test python -- --ignored ${OFFLINE[*]}: $(grep '^test result' "$GATE/host.log")"
    [ $ok = 0 ] || sed -n '/^failures:$/,/^test result/p' "$GATE/host.log"
    for lib in "taji-host registry::" "taji plugin_check::" \
      "taji written::tests::heavy_routes::with_no_checkers_laid_and_no_network_a_python_write"; do
      read -r crate filter <<< "$lib"
      log=$GATE/$crate-lib-${filter%%::*}.log
      (cd "$ROOT" && cargo test -p "$crate" --lib "$filter" -- --ignored > "$log" 2>&1)
      ok=$?
      check $ok "cargo test -p $crate --lib $filter -- --ignored: $(grep '^test result' "$log")"
      [ $ok = 0 ] || sed -n '/^failures:$/,/^test result/p' "$log"
    done
    for leg in "$ROOT"/plugins/*/scripts/python_gate.sh; do . "$leg"; done
  fi
  for t in scripts/read_gate_test scripts/ws_gate_test scripts/frame_scrub_test scripts/agent_walk_test scripts/remote_walk_test \
    scripts/contend_test src/plugin_dev/replay_test ../../../packages/taji-py/now_test ../../../packages/taji-py/sdk_test; do
    [ "$t" = scripts/contend_test ] && [ "$(uname -s)" != Linux ] && continue
    log=$GATE/$(basename "$t").log
    "$JSON" "$ROOT/engine/crates/taji/$t.py" > "$log" 2>&1
    ok=$?
    check $ok "$(basename "$t").py: $(tail -1 "$log")"
    [ "$ok" = 0 ] || cat "$log"
  done
fi

say "(b) pyecho under $PLUGINS"
cp -R "$ROOT/plugins/pyecho" "$PLUGINS/pyecho"; check $? "staged plugins/pyecho"
if [ "${GATE_ONLINE:-}" = 1 ]; then
  LOCKED=$PLUGINS/pyecho_lock
  mkdir -p "$LOCKED" \
    && sed 's/pyecho/pyecho_lock/g; s/^python = {}/python = { lock = "requirements.lock" }/' \
      "$ROOT/plugins/pyecho/taji-plugin.toml" > "$LOCKED/taji-plugin.toml" \
    && sed 's#"pyecho/say"#"pyecho_lock/say"#; s#"pyecho", {#"pyecho_lock", {#' "$ROOT/plugins/pyecho/pyecho.py" > "$LOCKED/pyecho_lock.py" \
    && awk '/^packaging==/ {on = 1; print; next} on && /^[ \t]/ {print; next} {on = 0}' \
      "$ROOT/substrate/taji-python/requirements.lock" > "$LOCKED/requirements.lock" \
    && grep -q -- '--hash=sha256:' "$LOCKED/requirements.lock"
  check $? "(e) staged pyecho_lock, its lock pinning $(head -1 "$LOCKED/requirements.lock" | tr -d ' \\')"
fi

if [ "${GATE_ONLINE:-}" = 1 ]; then
  PY=$ROOT/.python/python
  VENDOR_KEY=$("$PY" -c 'import secrets; print(secrets.token_hex(16))')
  mkdir -p "$GATE/vendor" "$PLUGINS/pyvendor"
  "$PY" "$ROOT/engine/crates/taji/scripts/fake_vendor.py" "$VENDOR_KEY" "$GATE/vendor" > "$GATE/vendor.err" 2>&1 &
  VPID=$!
  for _ in $(seq 100); do [ -s "$GATE/vendor/vendor.port" ] && break; sleep 0.1; done
  VPORT=$(cat "$GATE/vendor/vendor.port" 2>/dev/null)
  [ -n "$VPORT" ] && kill -0 "$VPID" 2>/dev/null \
    && sed "s/127.0.0.1:1/127.0.0.1:$VPORT/" "$ROOT/plugins/pyvendor/taji-plugin.toml" > "$PLUGINS/pyvendor/taji-plugin.toml" \
    && cp "$ROOT/plugins/pyvendor/pyvendor.py" "$ROOT/plugins/pyvendor/requirements.lock" "$PLUGINS/pyvendor/"
  check $? "(f) staged pyvendor on the fake vendor's port ${VPORT:-none}"
fi

taji_boot "$STATE" "$GATE/boot.log" "$KERNEL"
[ -n "$TOKEN" ]; check $? "the kernel answers on its port"
[ -n "$TOKEN" ] || { echo "VERDICT: FAIL ($FAILED)"; exit "$FAILED"; }
get plugins > "$GATE/plugins.json"
row() { jq_ "$GATE/plugins.json" "next(str(r$2) for r in d if r['id'] == '$1')"; }
[ "$(row pyecho "['enabled']") $(row pyecho "['sandbox']")" = "True $BACKEND" ]
check $? "the pyecho row: enabled, sandbox $BACKEND: $(row pyecho "['enabled']"), $(row pyecho "['sandbox']"), $(row pyecho "['reason']")"

[ "$(verb pyecho/say '{"text":"hello from python"}')" = 200 ] && [ "$(jq_ "$GATE/body.json" "d['said']")" = "hello from python" ]
check $? "POST /verb/pyecho/say 200: $(cat "$GATE/body.json")"
for _ in $(seq 1 25); do [ "$(get pyecho | "$JSON" -c 'import json,sys; print(json.load(sys.stdin)["text"])' 2>/dev/null)" = "hello from python" ] && break; sleep 0.2; done
[ "$(get pyecho | "$JSON" -c 'import json,sys; print(json.load(sys.stdin)["text"])' 2>/dev/null)" = "hello from python" ]
check $? "GET /read/pyecho: $(get pyecho)"

CHILD=$(cut -d' ' -f1 "$STATE/plugins/pyecho/pid" 2>/dev/null)
alive "$CHILD" && kill9 "$CHILD"; check $? "kill -9 its Python, pid ${CHILD:-none}"
sleep 2
[ "$(verb pyecho/say '{"text":"again"}')" = 200 ]; check $? "POST /verb/pyecho/say 200 after the kill: $(cat "$GATE/body.json")"
CHILD=$(cut -d' ' -f1 "$STATE/plugins/pyecho/pid" 2>/dev/null)

if [ "${GATE_ONLINE:-}" = 1 ]; then
  WANT=$(head -1 "$LOCKED/requirements.lock" | sed 's/^packaging==\([^ ]*\).*/\1/')
  [ "$(verb pyecho_lock/say '{"text":"locked"}')" = 200 ] && [ "$(jq_ "$GATE/body.json" "d['packaging']")" = "$WANT" ]
  check $? "(e) POST /verb/pyecho_lock/say 200 carrying packaging $WANT: $(cat "$GATE/body.json")"
  ls -d "$STATE"/python/envs/* > /dev/null 2>&1; check $? "(e) its environment laid: $(ls "$STATE/python/envs" 2>/dev/null | tr '\n' ' ')"
  ! grep -q 'refused ' "$STATE/plugins/pyecho_lock/log"; check $? "(e) its log holds no refused"

  VENDOR_KEY=$VENDOR_KEY "$PY" - "$ROOT/engine/crates/taji/scripts" "$PORT" "$STATE" "$VPORT" <<'PYTHON' > "$GATE/pyvendor.out" 2> "$GATE/pyvendor.err"
import decimal, io, json, os, sys, urllib.error, urllib.request
import pyarrow as pa
scripts, port, state, vport = sys.argv[1:]
sys.path.insert(0, scripts)
import wslive
KEY = os.environ["VENDOR_KEY"]
token = open(f"{state}/wire-token").read().strip()
home = f"{state}/plugins/pyvendor"
def clean(text): return str(text).replace(KEY, "<key>")
def said(ok, what): print(f"{0 if ok else 1}|{clean(what)}", flush=True)
def http(path, body=None):
    req = urllib.request.Request(f"http://127.0.0.1:{port}{path}", headers={"x-taji-token": token},
                                 data=None if body is None else json.dumps(body).encode())
    try:
        with urllib.request.urlopen(req, timeout=120) as r: return r.status, r.read()
    except urllib.error.HTTPError as e: return e.code, e.read()

row = next((r for r in json.loads(http("/read/plugins")[1]) if r["id"] == "pyvendor"), {})
said(row.get("enabled") is True, f"the pyvendor row: enabled {row.get('enabled')}, sandbox {row.get('sandbox')}, {row.get('reason')}")

minted, _ = http("/verb/link/vault/mint", {"password": "a throwaway"})
code, raw = http("/verb/link/data/link", {"provider": "pyvendor", "key": KEY})
said(minted == 200 and code == 200, f"link/vault/mint {minted}, link/data/link {code} {clean(raw[:100])}")

code, raw = http("/get/pyvendor.ticks?symbols=index:%24TOY&from=2024-01-01&to=2024-02-01&provider=pyvendor")
if code == 200:
    got = [(r["ts_utc"], r["price"]) for r in pa.ipc.open_stream(io.BytesIO(raw)).read_all().to_pylist()]
    with urllib.request.urlopen(f"http://127.0.0.1:{vport}/v1/rows?apikey={KEY}") as r: want = json.load(r)
    said(got == [(r["ts_utc"], decimal.Decimal(r["price"])) for r in want], f"the January read: {len(got)} rows, the vendor's {len(want)}")
else:
    said(False, f"the January read: {code} {clean(raw[:200])}")

sock = wslive.open(int(port), token, "/ws/market")
wslive.send(sock, json.dumps({"type": "stream", "id": "$WS", "product": "pyvendor.ticks", "symbols": ["index:$WS"], "provider": "pyvendor"}))
n = 0
for header, tail in wslive.tails(sock, 15):
    n += bool(header.get("type") == "rows" and tail)
    if n >= 3: break
sock.close()
said(n >= 3, f"index:$WS: {n} frames within 15 s")

found = []
for root, _, names in os.walk(home):
    for name in names:
        try:
            if KEY.encode() in open(os.path.join(root, name), "rb").read(): found.append(name)
        except OSError: pass
said(not found, f"the key is found under plugins/pyvendor in: {found or 'no file'}")

log = open(f"{home}/log").read() if os.path.exists(f"{home}/log") else ""
said("refused" not in log, f"the plugin's log lines holding `refused`: {[l for l in log.splitlines() if 'refused' in l][:3]}")
PYTHON
  while IFS='|' read -r ok what; do check "$ok" "(f) $what"; done < "$GATE/pyvendor.out"
  [ "$(wc -l < "$GATE/pyvendor.out")" -eq 6 ]; check $? "(f) all 6 checks ran: $(wc -l < "$GATE/pyvendor.out" | tr -d ' ') $(tail -1 "$GATE/pyvendor.err")"
fi

quit
[ -n "$CHILD" ] && ! alive "$CHILD" && [ ! -e "$STATE/plugins/pyecho/pid" ]; check $? "child ${CHILD:-none} gone, its pid file removed"

say "(c) no Python: TAJI_PYTHON names an empty directory"
rm -rf "${PLUGINS:?}/pyecho_lock" "${PLUGINS:?}/pyvendor"
EMPTY=$GATE/empty; mkdir -p "$GATE/state-empty" "$EMPTY"
taji_boot "$GATE/state-empty" "$GATE/boot-empty.log" env TAJI_PYTHON="$EMPTY" "$KERNEL"
[ -n "$TOKEN" ]; check $? "the kernel boots with no Python"
if [ -n "$TOKEN" ]; then
  get plugins > "$GATE/plugins.json"
  WHY="no Python: $EMPTY holds no interpreter (make setup lays one; TAJI_PYTHON names it)"
  [ "$(row pyecho "['enabled']")|$(row pyecho "['reason']")" = "False|$WHY" ]
  check $? "the pyecho row is refused: $(row pyecho "['reason']")"
  quit
fi

say "(d) no Python linked"
if [ -z "$PACKAGE" ]; then
  (cd "$ROOT" && cargo tree -p taji-open -i pyo3 > "$GATE/tree.log" 2>&1)
  [ $? != 0 ] && grep -q 'did not match any packages' "$GATE/tree.log"
  check $? "cargo tree -p taji-open -i pyo3 finds no package: $(grep -m1 -o 'package ID .*' "$GATE/tree.log")"
fi
if [ "$(uname -s)" = Darwin ]; then otool -L "$KERNEL" | tail -n +2; else ldd "$KERNEL"; fi > "$GATE/libs.log" 2>&1
[ -s "$GATE/libs.log" ] && ! grep -qi python "$GATE/libs.log"
check $? "the kernel's binary names no python library among its $(wc -l < "$GATE/libs.log" | tr -d ' ')"

echo
echo "VERDICT: $([ "$FAILED" = 0 ] && echo PASS || echo "FAIL ($FAILED)")"
exit $FAILED
