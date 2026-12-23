#!/usr/bin/env bash
# The install gate (`docs/plugins/publish.md`, installing a plugin): `plugins/echo`
# with its binary `ECHO` (default the one built beside the debug kernel) and
# `plugins/outsider` (copied outside the repo under `GATE`, built offline with
# `cargo build --offline --release` into its own target under `GATE` and packed
# with its binary and `rows.json`), packed by `KERNEL registry pack` (default
# the workspace's debug `taji`) into a registry under a throwaway key in
# `GATE` (`$TMPDIR`); the kernel boots headless on fresh dirs with
# `TAJI_REGISTRY_KEY` and the setting `taji.plugins.registry`. Legs:
# scope (the `agent` and `page` tokens 403 `scope` on `plugins/install`, the
# `agent` token 403 `scope` on `GET /read/plugins/index`), bad signature (a
# byte of `index.json` changed: 502 `signature` on the read and the install),
# install (a `sheet` token bought through `ui/sheet` and `/app/token`; a wrong
# digest 409 `consent`; the sheet's consent page in a headless Chromium
# (`ui/walk/install_page.ts`): on a page nonce its Install answers `scope`, on a
# sheet nonce it is disabled until the skill is scrolled to its end and a click
# installs; the row `source: "installed"`; `echo/say` 200), source (on the
# running kernel, no relaunch: install `outsider` 0.1.0 with its sheet token ->
# `enabled: true`; `GET /get/<daily product>` pinned to `outsider` -> `rows.json`'s
# 21 rows, `source` `vendor`, and `GET /get/outsider.levels` -> 63 ladder
# rows; `/ws/market` `quotes` of `index:$TOY` pinned to `outsider` -> frames
# arrive; `plugins/disable` -> lapse on the open socket, pinned read answers as
# for no source; `plugins/enable` -> re-opened socket frames and read answers
# rows; update to 0.2.0 with one close changed in `rows.json` -> read answers
# the new close; `plugins/uninstall` -> gone from `/read/plugins`, `/read/link`,
# `/read/data/coverage` and `$STATE/plugins/outsider`), signed (`plugins/keyed`,
# whose `[sign_in]` host is a loopback literal, packed: its install 409
# `manifest` naming `TAJI_PLUGINS`, no row; `outsider_gate.sh` signs it in as a
# dev plugin), `ui/quit` and relaunch
# (the `echo` row and verb are there), life (disable: the row `enabled: false`,
# `echo/say` 404, no laid skill; enable; its process gone after `ui/quit`;
# after a relaunch the laid skill still there; uninstall: no row, directory,
# record or laid skill), update (0.2.0 with a new host, none on Windows, which refuses one, and a changed `SKILL.md`:
# the laid skill 0.1.0's until consent, `added` the new host line and the
# whole new skill text, 0.1.0's digest 409 `consent`, the offer's 200 and the
# laid skill the new text), publisher (0.2.0's directory packed into a second
# registry by another publisher, the same sha256: the first line names both,
# `added` is `lines`, the row's `publisher` the new one, the package directory
# the one already there, `echo/say` 200), ui files (0.3.0 with
# `ui/walk/frame/echo`'s `[ui]` and its half packed by `ui/pack.ts`: its
# `ui/index.js` byte-equal under its package, the row's `ui`,
# `/plugin/echo/frame` and `/plugin/echo/ui/index.js` 200 and the script the
# packed bytes; disable: both 404, the row no `ui`; enable: 200; 0.4.0 with a
# changed bundle serves the new bytes; uninstall: 404, its files gone), bundled
# (a copy of `KERNEL` at `bin/taji`, its `taji-rustc/` beside it, and `bundle.sh`'s `plugins/`, each boot on
# fresh dirs: with no plugin variable the four shipped plugins are `build` rows,
# enabled, the three process ones with `sandbox`, `taji-gex`'s layers,
# `taji-sectors`' pane and `ui/index.js`, `gex_net` in `/read/catalog`; a
# `TAJI_PLUGINS` copy of `taji-gex` does not load over the package's: the
# `build` row stands, enabled, beside a refused `dev` row whose `reason` names
# the package; `TAJI_BUNDLED=` loads none). Builds the page into `ui/dist` first (`vite build`), then
# `plugins/outsider`, offline, and the three shipped plugins' workspaces through
# `bundle.sh` (debug, into `CARGO_TARGET_DIR`). Needs `cargo build -p taji-open -p echo` first (`plugin_gate.sh` does this),
# and stops at a binary that is missing.
# Exit code = FAIL count; it stops the kernel and removes its dirs.
# Under Git Bash `C:/…`, the one spelling bash, the kernel and a native Python all read.
ROOT=$(cd "$(dirname "$0")/../../../.." && { pwd -W 2>/dev/null || pwd; })
. "$ROOT/engine/crates/taji/scripts/boot.sh"
TARGET=${CARGO_TARGET_DIR:-$ROOT/target}
KERNEL=${KERNEL:-$TARGET/debug/taji}
GATE=$(cd "$(mktemp -d "${TMPDIR:-/tmp}/install.XXXXXX")" && { pwd -W 2>/dev/null || pwd; })
STATE=$GATE/state; STORE=$GATE/store; HOME_DIR=$GATE/home; REG=$GATE/registry; UI=$ROOT/ui/dist
(cd "$ROOT/ui" && npx --no-install vite build) > "$GATE/ui-build.log" 2>&1 && [ -f "$UI/sheet/index.html" ] || { echo "FAIL the page did not build: $GATE/ui-build.log"; exit 1; }
mkdir -p "$STATE" "$STORE" "$HOME_DIR/skills/taji" "$REG" "$GATE/src/echo" "$GATE/src/outsider"
# A laid taji skill, beside which installed plugins' skill files are laid.
echo '# taji' > "$HOME_DIR/skills/taji/SKILL.md"

export TAJI_NO_UPDATE_CHECK=1 TAJI_NO_REPORT=1 TAJI_STATE_DIR=$STATE TAJI_STORE_DIR=$STORE
export TAJI_HOME=$HOME_DIR TAJI_UI_DIR=$UI
unset TAJI_PLUGINS TAJI_BUNDLED
export RUST_LOG=${RUST_LOG:-info,taji=info}

FAILED=0
N=0
check() { # <ok?> <what>
  N=$((N + 1))
  if [ "$1" = 0 ]; then printf '%2d PASS  %s\n' "$N" "$2"
  else printf '%2d FAIL  %s\n' "$N" "$2"; FAILED=$((FAILED + 1)); fi
}
say() { printf '\n== %s\n' "$*"; }
# `python.sh`'s launcher, whose environment holds pyarrow; the bare `python.exe` beside it holds none.
PY=python3
[ -x "$ROOT/.python/python" ] && PY=$ROOT/.python/python
jq_() { "$PY" -c "import json,sys; d=json.load(open('$1')); print($2)" 2>/dev/null; }
# call <token> <GET|POST> <path> [body]: the status; the body in $GATE/body.json.
call() {
  curl -s -H "x-taji-token: $1" -H 'content-type: application/json' -o "$GATE/body.json" -w '%{http_code}' \
    -X "$2" "localhost:$PORT$3" ${4:+--data-binary} ${4:+"$4"}
}
error() { jq_ "$GATE/body.json" "d['error']"; }
# nonce <verb>: the nonce `ui/<verb>` mints.
nonce() {
  curl -s -H "x-taji-token: $TOKEN" -X POST "localhost:$PORT/verb/ui/$1" --data-binary '{}' \
    | sed -n 's/.*[?&]n=\([0-9a-f]*\).*/\1/p'
}
# buy <verb>: the token the nonce `ui/<verb>` mints buys at `/app/token`.
buy() {
  curl -s -H "x-taji-nonce: $(nonce "$1")" -X POST "localhost:$PORT/app/token" | sed -n 's/.*"token":"\([0-9a-f]*\)".*/\1/p'
}
# A pid file holds a Windows pid there, which MSYS `kill` cannot signal.
case $(uname -s) in
  MINGW* | MSYS*)
    EXE=.exe
    alive() { [ -n "$1" ] && tasklist //FI "PID eq $1" //NH 2>/dev/null | grep -q " $1 "; }
    # Windows refuses an installed plugin's `net.hosts` (`taji-host`'s sandbox suite holds the sentence): 0.2.0 adds none there.
    NEW_HOST=""; NEW_GRANTS=""
    ;;
  *)
    EXE=""
    NEW_HOST=api.echo.example
    # Built here, not in a `${NEW_HOST:+...}` inside double quotes: bash 3.2, macOS's, drops the quotes nested there.
    NEW_GRANTS=$'\n[grants.net]\nhosts = ["'$NEW_HOST$'"]\n'
    alive() { [ -n "$1" ] && kill -0 "$1" 2>/dev/null; }
    ;;
esac
ECHO=${ECHO:-$TARGET/debug/echo$EXE}
PID=""; TOKEN=""
stop() {
  [ -n "$TOKEN" ] && curl -s -o /dev/null -H "x-taji-token: $TOKEN" -X POST "localhost:$PORT/verb/ui/quit" -d '{}'
  [ -n "$PID" ] && wait $PID 2>/dev/null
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
boot() {
  taji_boot "$STATE" "$GATE/boot.log" "$KERNEL"
  [ -n "$TOKEN" ]; check $? "the kernel answers on its port"
  [ -n "$TOKEN" ] || { echo "VERDICT: FAIL ($FAILED)"; exit "$FAILED"; }
}

say "build: plugins/outsider in $GATE/outsider-src, outside the repo"
case "$GATE/" in "$ROOT"/*) false ;; *) true ;; esac
check $? "the temp dir $GATE is outside $ROOT"
cp -R "$ROOT/plugins/outsider" "$GATE/outsider-src"
# Fetch first (online): a cold CARGO_HOME lacks the plugin's own lock's crates; --offline then still proves the build needs no more.
{ cargo fetch --locked --manifest-path "$GATE/outsider-src/Cargo.toml" && CARGO_TARGET_DIR=$GATE/outsider-target cargo build --offline --release --manifest-path "$GATE/outsider-src/Cargo.toml"; } > "$GATE/outsider-build.log" 2>&1
check $? "outsider cargo build --offline --release: $(tail -1 "$GATE/outsider-build.log")"

say "pack: echo and outsider into $REG under a throwaway key"
PUBLIC=$("$KERNEL" registry keygen "$GATE/registry.key")
[ "${#PUBLIC}" = 64 ]; check $? "registry keygen printed a 64-hex public key"
# echo_dir <dir> <version> <skill body> [<toml appended>]: plugins/echo with its binary, a SKILL.md and `skill`.
echo_dir() {
  mkdir -p "$1" && cp "$ECHO" "$1/echo$EXE" \
    && printf -- '---\nname: echo\ndescription: How to use echo.\n---\n\n%s\n' "$3" > "$1/SKILL.md" \
    && "$PY" -c "import sys; t=open(sys.argv[1]).read().replace('version = \"0.1.0\"', 'version = \"%s\"\nskill = [\"SKILL.md\"]' % sys.argv[2]); open(sys.argv[3], 'w').write(t + sys.argv[4])" \
      "$ROOT/plugins/echo/taji-plugin.toml" "$2" "$1/taji-plugin.toml" "${4:-}"
}
# Longer than the consent page's box, so Install waits for it to be scrolled to its end.
SAYS="Echo says back.$(for n in $(seq 1 40); do printf '\n- Ask echo_say for word %s and it answers word %s.' "$n" "$n"; done)"
echo_dir "$GATE/src/echo" 0.1.0 "$SAYS" \
  && cp "$GATE/outsider-src/taji-plugin.toml" "$GATE/outsider-src/rows.json" "$GATE/outsider-target/release/outsider$EXE" "$GATE/src/outsider/" \
  && "$KERNEL" registry pack --registry "$REG" --key "$GATE/registry.key" --publisher "Gate" \
    "$GATE/src/echo" "$GATE/src/outsider" > "$GATE/pack.log" 2> "$GATE/pack.err"
check $? "registry pack: $(tr '\n' ';' < "$GATE/pack.log")"
[ "$FAILED" = 0 ] || { echo "VERDICT: FAIL ($FAILED)"; exit "$FAILED"; }
export TAJI_REGISTRY_KEY=$PUBLIC
printf '{"taji.plugins.registry":"file://%s"}' "$REG" > "$STATE/settings.json"

say "boot: $KERNEL"
boot
AGENT=$(cat "$STATE/agent-token")
PAGE=$(buy open)
SHEET=$(buy sheet)
[ "${#PAGE}" = 64 ] && [ "${#SHEET}" = 64 ]; check $? "a page and a sheet token bought"

say "scope"
for who in AGENT PAGE; do
  [ "$(call "${!who}" POST /verb/plugins/install '{"id":"echo","version":"0.1.0","consent":"x"}')" = 403 ] && [ "$(error)" = scope ]
  check $? "$who on plugins/install: 403 scope: $(cat "$GATE/body.json")"
done
[ "$(call "$AGENT" GET /read/plugins/index)" = 403 ] && [ "$(error)" = scope ]
check $? "AGENT on GET /read/plugins/index: 403 scope: $(cat "$GATE/body.json")"

say "bad signature"
cp "$REG/index.json" "$GATE/index.json.good"
"$PY" -c "import sys; p=sys.argv[1]; b=bytearray(open(p,'rb').read()); i=b.index(b'Gate'); b[i]=ord('H'); open(p,'wb').write(b)" "$REG/index.json"
[ "$(call "$SHEET" GET /read/plugins/index)" = 502 ] && [ "$(error)" = signature ]
check $? "the read: 502 signature: $(cat "$GATE/body.json")"
[ "$(call "$SHEET" POST /verb/plugins/install '{"id":"echo","version":"0.1.0","consent":"x"}')" = 502 ] && [ "$(error)" = signature ]
check $? "the install: 502 signature: $(cat "$GATE/body.json")"
cp "$GATE/index.json.good" "$REG/index.json"

offer() { jq_ "$GATE/index.json" "next(o$2 for o in d if o['id'] == '$1')"; }
# offer_at <id> <version> <expr of o>: from the index read last.
offer_at() { jq_ "$GATE/index.json" "next(($3) for o in d if o['id'] == '$1' and o['version'] == '$2')"; }
index() { [ "$(call "$SHEET" GET /read/plugins/index)" = 200 ] && cp "$GATE/body.json" "$GATE/index.json"; }

say "install: echo"
index; check $? "GET /read/plugins/index 200"
[ "$(offer outsider ".get('refused')")" = None ]
check $? "the outsider offer has no refused: $(offer outsider ".get('refused')")"
[ "$(call "$SHEET" POST /verb/plugins/install '{"id":"echo","version":"0.1.0","consent":"0000"}')" = 409 ] && [ "$(error)" = consent ]
check $? "a wrong digest: 409 consent"
FIRST=$(offer echo "['digest']")
(cd "$ROOT/ui" && bun run walk/install_page.ts "http://localhost:$PORT" "$(nonce open)" "$(nonce sheet)" echo > "$GATE/page.log" 2>&1); page=$?
sed 's/^/     /' "$GATE/page.log"
check $page "the sheet's consent page: a page nonce refused, Install armed once the skill is read, a click installs"
installed() {
  call "$TOKEN" GET /read/plugins > /dev/null
  [ "$(jq_ "$GATE/body.json" "next((r['source'], r['enabled']) for r in d if r['id'] == 'echo')")" = "('installed', True)" ]
}
installed; check $? "the echo row: source installed, enabled"
said() {
  local args="{\"text\":\"$1\"}"
  [ "$(call "$TOKEN" POST /verb/echo/say "$args")" = 200 ] && [ "$(jq_ "$GATE/body.json" "d['said']")" = "$1" ]
}
said "installed"; check $? "POST /verb/echo/say 200: $(cat "$GATE/body.json")"

say "source: outsider"
outsider_row() { call "$TOKEN" GET /read/plugins > /dev/null; jq_ "$GATE/body.json" "next(((r$1) for r in d if r['id'] == 'outsider'), None)"; }
# source_read <product> <rows_file> [<extra_query>]: GET /get/<product> of
# index:$TOY for January 2024 against <rows_file>; writes one status line to $GATE/source-read.out.
source_read() {
  "$PY" - "$ROOT/engine/crates/taji/scripts" "$PORT" "$TOKEN" "$1" "$2" "${3:-}" > "$GATE/source-read.out" <<'PY'
import datetime, decimal, io, json, sys, urllib.error, urllib.request
import pyarrow as pa
scripts, port, token, product, rows_file, extra = sys.argv[1:]
sys.path.insert(0, scripts)
import wirearrow
query = f"symbols=index:%24TOY&from=2024-01-01&to=2024-02-01{extra}"
req = urllib.request.Request(f"http://127.0.0.1:{port}/get/{product}?{query}",
                             headers={"x-taji-token": token})
try:
    with urllib.request.urlopen(req, timeout=120) as r:
        code, ct, raw = r.status, r.headers.get("content-type"), r.read()
except urllib.error.HTTPError as e:
    code, ct, raw = e.code, e.headers.get("content-type"), e.read()
if code != 200:
    print(f"HTTP {code}: {raw.decode(errors='replace')[:200]}")
    sys.exit(1)
day = lambda d: int(datetime.datetime.fromisoformat(d).replace(tzinfo=datetime.timezone.utc).timestamp())
lo, hi = day("2024-01-01"), day("2024-02-01") + 86_400
rows = [r for r in json.load(open(rows_file)) if lo <= r["ts_utc"] < hi]
if product != "outsider.levels":
    body = wirearrow.body(ct, raw)
    if not isinstance(body, wirearrow.Arrow):
        print(f"200 unexpected body: {str(body)[:200]}")
        sys.exit(1)
    want = [(r["symbol"], r["ts_utc"], decimal.Decimal(r["close"])) for r in rows]
    got = [(r["symbol"], r["ts_utc"], r["close"]) for r in body.rows]
    print(f"{len(got)} rows ({len(want)} in rows.json), source {body.source}")
    sys.exit(0 if got == want and body.source == "vendor" else 1)
table = pa.ipc.open_stream(io.BytesIO(raw)).read_all()
schema = [(f.name, str(f.type), f.nullable) for f in table.schema]
want_schema = [("ts_utc", "int64", False), ("price", "decimal128(38, 10)", False), ("size", "double", True),
               ("knowable_utc", "int64", False), ("recorded", "bool", False), ("version", "string", False),
               ("stated", "bool", False)]
price = lambda cents: decimal.Decimal(cents) / 100
want = sorted((r["ts_utc"], price(round(decimal.Decimal(r["close"]) * 100) + off), size)
              for r in rows for off, size in ((-25, 100.0), (0, None), (25, 250.0)))
got = sorted((r["ts_utc"], r["price"], r["size"]) for r in table.to_pylist())
print(f"{len(got)} rows ({len(want)} expected), schema {schema}")
sys.exit(0 if schema == want_schema and got == want else 1)
PY
}
DAILY=$("$PY" -c "import sys, tomllib; m=tomllib.load(open(sys.argv[1],'rb')); print(next(r['product'] for s in m['sources'] for r in s['reads'] if r['product'] != 'outsider.levels' and r['span'] == 'history'))" "$GATE/src/outsider/taji-plugin.toml")
# Variable avoids bash 3.2 backslash splitting inside $(...).
ARGS="{\"id\":\"outsider\",\"version\":\"0.1.0\",\"consent\":\"$(offer outsider "['digest']")\"}"
[ "$(call "$SHEET" POST /verb/plugins/install "$ARGS")" = 200 ] \
  && [ "$(outsider_row "['enabled'], r['version']")" = "(True, '0.1.0')" ]
check $? "install outsider 0.1.0 with consent: 200, enabled True: $(cat "$GATE/body.json")"
source_read "$DAILY" "$GATE/src/outsider/rows.json" "&provider=outsider"
check $? "GET /get/$DAILY pinned to outsider: $(cat "$GATE/source-read.out")"
source_read outsider.levels "$GATE/src/outsider/rows.json"
check $? "GET /get/outsider.levels: $(cat "$GATE/source-read.out")"

"$PY" - "$ROOT/engine/crates/taji/scripts" "$PORT" "$TOKEN" "$SHEET" "$DAILY" > "$GATE/source-stream.out" 2> "$GATE/source-stream.err" <<'PY'
import json, sys, time, urllib.error, urllib.request
scripts, port_s, token, sheet, daily_product = sys.argv[1:]
port = int(port_s)
sys.path.insert(0, scripts)
sys.path.insert(0, f"{scripts}/../../../../packages/taji-py/src")
import taji
import wirearrow, wslive

def said(ok, what):
    print(f"{0 if ok else 1}|{what}", flush=True)

def http_req(method, path, auth, payload=None):
    data = None if payload is None else json.dumps(payload).encode()
    hdrs = {"x-taji-token": auth}
    if data is not None:
        hdrs["content-type"] = "application/json"
    req = urllib.request.Request(f"http://127.0.0.1:{port}{path}", data=data, headers=hdrs, method=method)
    try:
        with urllib.request.urlopen(req, timeout=60) as r:
            return r.status, r.headers.get("content-type"), r.read()
    except urllib.error.HTTPError as e:
        return e.code, e.headers.get("content-type"), e.read()

def dial_quotes():
    sock = wslive.open(port, token, "/ws/market")
    wslive.send(sock, json.dumps({
        "type": "stream", "id": "q", "product": "quotes",
        "symbols": ["index:$TOY"], "provider": "outsider",
    }))
    return sock

def read_quotes(sock, seconds, count, since=0):
    rows, others = [], []
    is_toy = lambda r: r.get("provider") == "outsider" and r.get("symbol") == "$TOY" and r["ts_init"] > since
    for header, tail in wslive.tails(sock, seconds):
        if header.get("type") == "rows" and tail:
            rows.extend(r for r in wirearrow.Arrow(tail).rows if is_toy(r))
        else:
            others.append(header)
        if len(rows) >= count:
            break
    return rows, others

def plugin_state():
    code, _, raw = http_req("GET", "/read/plugins", token)
    if code != 200:
        return None
    return next(((r["enabled"], r.get("reason")) for r in json.loads(raw) if r["id"] == "outsider"), None)

def error_word(raw):
    text = raw.decode(errors="replace")
    try:
        d = json.loads(text)
        return d.get("error") or d.get("code") or text[:120], text[:200]
    except Exception:
        return text[:120], text[:200]

sock = dial_quotes()
rows1, others1 = read_quotes(sock, 60, 3)
said(len(rows1) >= 3, f"/ws/market quotes of index:$TOY pinned to outsider: {len(rows1)} rows (first {rows1[:1]}, others {others1})")

dis_code, _, dis_raw = http_req("POST", "/verb/plugins/disable", sheet, {"id": "outsider"})
dis_state = plugin_state()
lapse_headers = []
for header, _ in wslive.tails(sock, 60):
    if header.get("type") != "rows":
        lapse_headers.append(header)
        if header.get("liveness") == "disconnected" or header.get("error"):
            break
sock.close()
said(dis_code == 200 and dis_state == (False, "disabled")
     and any(h.get("liveness") == "disconnected" or h.get("error") for h in lapse_headers),
     f"disable outsider: POST {dis_code}, row {dis_state}, open socket lapse {lapse_headers}")

daily_code, _, daily_raw = http_req("GET", f"/get/{daily_product}?symbols=index:%24TOY&from=2024-01-01&to=2024-02-01&provider=outsider", token)
lv_code, _, lv_raw = http_req("GET", "/get/outsider.levels?symbols=index:%24TOY&from=2024-01-01&to=2024-02-01&provider=outsider", token)
daily_err, daily_txt = error_word(daily_raw)
lv_err, lv_txt = error_word(lv_raw)
said(daily_code != 200 and lv_code != 200,
     f"disabled pinned read: {daily_product} {daily_code} error={daily_err!r} ({daily_txt}); outsider.levels {lv_code} error={lv_err!r} ({lv_txt})")

en_since = int(taji.now() * 1e9)
en_code, _, en_raw = http_req("POST", "/verb/plugins/enable", sheet, {"id": "outsider"})
en_state = plugin_state()
sock2 = dial_quotes()
rows2, others2 = read_quotes(sock2, 60, 3, since=en_since)
sock2.close()
said(en_code == 200 and en_state == (True, None) and len(rows2) >= 3,
     f"enable outsider: POST {en_code}, row {en_state}, re-opened socket {len(rows2)} rows (others {others2})")
PY
while IFS='|' read -r ok what; do check "$ok" "$what"; done < "$GATE/source-stream.out"
[ "$(wc -l < "$GATE/source-stream.out")" -eq 4 ]
check $? "the source stream cycle ran all 4 steps: $(wc -l < "$GATE/source-stream.out" | tr -d ' ') of 4 $(tail -1 "$GATE/source-stream.err")"
source_read outsider.levels "$GATE/src/outsider/rows.json" "&provider=outsider"
check $? "after enable, pinned GET /get/outsider.levels: $(cat "$GATE/source-read.out")"

mkdir -p "$GATE/src/outsider2"
cp "$GATE/src/outsider/outsider$EXE" "$GATE/src/outsider2/"
OUTSIDER_DELTA=$("$PY" - "$GATE/src/outsider" "$GATE/src/outsider2" <<'PY'
import decimal, json, sys
src, dst = sys.argv[1:]
open(f"{dst}/taji-plugin.toml", "w").write(
    open(f"{src}/taji-plugin.toml").read().replace('version = "0.1.0"', 'version = "0.2.0"', 1)
)
rows = json.load(open(f"{src}/rows.json"))
old_close = rows[0]["close"]
rows[0]["close"] = str(decimal.Decimal(old_close) + 10)
json.dump(rows, open(f"{dst}/rows.json", "w"))
print(f"{old_close} -> {rows[0]['close']}")
PY
)
"$KERNEL" registry pack --registry "$REG" --key "$GATE/registry.key" --publisher "Gate" "$GATE/src/outsider2" >> "$GATE/pack.log" 2>> "$GATE/pack.err"
check $? "outsider 0.2.0 packed (row 0 close $OUTSIDER_DELTA): $(tail -1 "$GATE/pack.log")"
index && ARGS="{\"id\":\"outsider\",\"version\":\"0.2.0\",\"consent\":\"$(offer_at outsider 0.2.0 "o['digest']")\"}" \
  && [ "$(call "$SHEET" POST /verb/plugins/install "$ARGS")" = 200 ] \
  && [ "$(outsider_row "['version'], r['enabled']")" = "('0.2.0', True)" ]
check $? "update outsider to 0.2.0 with consent: 200, row 0.2.0: $(cat "$GATE/body.json")"
source_read outsider.levels "$GATE/src/outsider2/rows.json"
check $? "updated outsider.levels serves new close ($OUTSIDER_DELTA): $(cat "$GATE/source-read.out")"

[ "$(call "$SHEET" POST /verb/plugins/uninstall '{"id":"outsider"}')" = 200 ] && [ "$(jq_ "$GATE/body.json" "d")" = "{'id': 'outsider'}" ]
check $? "uninstall outsider: 200 {id}: $(cat "$GATE/body.json")"
"$PY" - "$PORT" "$TOKEN" "$STATE" > "$GATE/source-clean.out" <<'PY'
import json, os, sys, urllib.error, urllib.request
port, token, state = sys.argv[1:]
def get(path):
    req = urllib.request.Request(f"http://127.0.0.1:{port}{path}", headers={"x-taji-token": token})
    with urllib.request.urlopen(req, timeout=60) as r:
        return r.status, r.read().decode(errors="replace")
pc, p_raw = get("/read/plugins")
lc, l_raw = get("/read/link")
cc, c_raw = get("/read/data/coverage")
plugins_json = open(f"{state}/plugins.json").read() if os.path.exists(f"{state}/plugins.json") else ""
ok = (
    pc == 200 and not any(r["id"] == "outsider" for r in json.loads(p_raw))
    and lc == 200 and "outsider" not in l_raw
    and cc == 200 and "outsider" not in c_raw
    and not os.path.exists(f"{state}/plugins/outsider")
    and '"outsider"' not in plugins_json
)
print(f"plugins={pc} link={lc}('outsider' in l_raw={'outsider' in l_raw}) coverage={cc}('outsider' in c_raw={'outsider' in c_raw}) state_exists={os.path.exists(f'{state}/plugins/outsider')}")
sys.exit(0 if ok else 1)
PY
check $? "uninstalled outsider: no plugin row, link/coverage name no outsider, state dir gone: $(cat "$GATE/source-clean.out")"

say "signed: plugins/keyed, its [sign_in] host a loopback literal"
REFUSED='manifest: hosts under [sign_in] in taji-plugin.toml: "127.0.0.1:1" is a loopback or private address, which only a plugin under TAJI_PLUGINS reaches'
"$KERNEL" registry pack --registry "$REG" --key "$GATE/registry.key" --publisher "Gate" "$ROOT/plugins/keyed" >> "$GATE/pack.log" 2>> "$GATE/pack.err" \
  && index && CODE=$(call "$SHEET" POST /verb/plugins/install "{\"id\":\"keyed\",\"version\":\"0.1.0\",\"consent\":\"$(offer_at keyed 0.1.0 "o['digest']")\"}")
SAID=$(jq_ "$GATE/body.json" "d['error'] + ': ' + d['reason']")
keyed_row() { call "$TOKEN" GET /read/plugins > /dev/null; jq_ "$GATE/body.json" "next((r['publisher'] for r in d if r['id'] == 'keyed'), None)"; }
[ "$CODE" = 409 ] && [ "$SAID" = "$REFUSED" ] && [ "$(keyed_row)" = None ]
check $? "signed: install keyed: $CODE $SAID, row $(keyed_row)"

say "ui/quit and a relaunch"
[ "$(call "$TOKEN" POST /verb/ui/quit '{}')" = 200 ]; check $? "ui/quit 200"
TOKEN=""; wait "$PID" 2>/dev/null; PID=""
boot
installed; check $? "the echo row after the relaunch: source installed, enabled"
said "relaunched"; check $? "POST /verb/echo/say 200 after the relaunch: $(cat "$GATE/body.json")"
SHEET=$(buy sheet)

LAID=$HOME_DIR/skills/taji/references/plugins/echo/SKILL.md
# laid <text>: echo's laid SKILL.md holds <text>, and the core SKILL.md is as the gate wrote it; with no argument, echo's is not laid.
laid() {
  [ "$(cat "$HOME_DIR/skills/taji/SKILL.md")" = '# taji' ] || return 1
  if [ -z "${1:-}" ]; then [ ! -e "$LAID" ]; else grep -qF -- "$1" "$LAID"; fi
}
row() { call "$TOKEN" GET /read/plugins > /dev/null; jq_ "$GATE/body.json" "next(((r$1) for r in d if r['id'] == 'echo'), None)"; }
life() { [ "$(call "$SHEET" POST "/verb/plugins/$1" '{"id":"echo"}')" = 200 ]; }

say "life: disable, enable, relaunch, uninstall"
laid "Echo says back."; check $? "echo's SKILL.md is laid under its folder"
life disable && [ "$(row "['enabled'], r['reason']")" = "(False, 'disabled')" ]
check $? "disable: 200, the row enabled false, reason disabled: $(cat "$GATE/body.json")"
[ "$(call "$TOKEN" POST /verb/echo/say '{"text":"off"}')" = 404 ]; check $? "echo/say 404 while disabled"
laid; check $? "no laid skill while disabled"
life enable && [ "$(row "['enabled']")" = True ]; check $? "enable: 200, the row enabled"
said "enabled"; check $? "echo/say 200 once enabled: $(cat "$GATE/body.json")"
laid "Echo says back."; check $? "the skill laid again"
CHILD=$(cut -d' ' -f1 "$STATE/plugins/echo/pid" 2>/dev/null)
[ "$(call "$TOKEN" POST /verb/ui/quit '{}')" = 200 ]; check $? "ui/quit 200"
TOKEN=""; wait "$PID" 2>/dev/null; PID=""
[ -n "$CHILD" ] && ! alive "$CHILD"; check $? "no child alive after ui/quit (pid ${CHILD:-none})"
boot
SHEET=$(buy sheet)
laid "Echo says back."; check $? "after a relaunch the laid skill is still there"
life uninstall && [ "$(jq_ "$GATE/body.json" "d")" = "{'id': 'echo'}" ]; check $? "uninstall: 200 {id}: $(cat "$GATE/body.json")"
[ "$(row "['id']")" = None ] && [ ! -e "$STATE/plugins/echo" ] && ! grep -qs '"echo"' "$STATE/plugins.json" && laid
check $? "no row, directory, record or laid skill"

say "update: 0.1.0, then 0.2.0 with a new host and a changed SKILL.md"
index && ARGS="{\"id\":\"echo\",\"version\":\"0.1.0\",\"consent\":\"$(offer_at echo 0.1.0 "o['digest']")\"}" \
  && [ "$(call "$SHEET" POST /verb/plugins/install "$ARGS")" = 200 ]
check $? "0.1.0 installed again: $(cat "$GATE/body.json")"
echo_dir "$GATE/src/echo2" 0.2.0 "Echo says back twice." "$NEW_GRANTS" \
  && "$KERNEL" registry pack --registry "$REG" --key "$GATE/registry.key" --publisher "Gate" "$GATE/src/echo2" >> "$GATE/pack.log" 2>> "$GATE/pack.err"
check $? "0.2.0 packed: $(tail -1 "$GATE/pack.log")"
laid "Echo says back." && ! laid "twice"; check $? "before consent the laid skill is 0.1.0's"
index && [ "$(offer_at echo 0.2.0 "o['lines'][0]")" = "Updates Echo from 0.1.0 to 0.2.0." ] \
  && { [ -z "$NEW_HOST" ] || [ "$(offer_at echo 0.2.0 "'Connects to $NEW_HOST.' in o['added']")" = True ]; } \
  && [ "$(offer_at echo 0.2.0 "any(l.startswith('Instructs your agent') and l.endswith(open('$GATE/src/echo2/SKILL.md').read()) for l in o['added'])")" = True ]
check $? "the update's added: the new host and the whole new skill text: $(offer_at echo 0.2.0 "o['added']")"
ARGS="{\"id\":\"echo\",\"version\":\"0.2.0\",\"consent\":\"$FIRST\"}"
[ "$(call "$SHEET" POST /verb/plugins/install "$ARGS")" = 409 ] && [ "$(error)" = consent ]; check $? "the old digest: 409 consent"
ARGS="{\"id\":\"echo\",\"version\":\"0.2.0\",\"consent\":\"$(offer_at echo 0.2.0 "o['digest']")\"}"
[ "$(call "$SHEET" POST /verb/plugins/install "$ARGS")" = 200 ] && [ "$(row "['version']")" = 0.2.0 ]
check $? "the update's digest: 200, the row 0.2.0: $(cat "$GATE/body.json")"
laid "Echo says back twice."; check $? "the laid skill is the new text"

say "publisher: 0.2.0 packed into a second registry by Other"
REG2=$GATE/registry2; mkdir -p "$REG2"
PACKAGE=$(ls -d "$STATE"/plugins/echo/package-*)
ARGS="{\"key\":\"taji.plugins.registry\",\"value\":\"file://$REG2\"}"
"$KERNEL" registry pack --registry "$REG2" --key "$GATE/registry.key" --publisher "Other" "$GATE/src/echo2" >> "$GATE/pack.log" 2>> "$GATE/pack.err" \
  && [ "$(call "$TOKEN" POST /verb/ui/settings/set "$ARGS")" = 200 ]
check $? "packed by Other, the setting on the second registry"
index && [ "$(offer_at echo 0.2.0 "o['lines'][0]")" = "echo is installed from Gate; this one is published by Other. Its link is not carried over." ] \
  && [ "$(offer_at echo 0.2.0 "o['added'] == o['lines']")" = True ]
check $? "the first line names both publishers, added is lines: $(offer_at echo 0.2.0 "o['lines'][0]")"
ARGS="{\"id\":\"echo\",\"version\":\"0.2.0\",\"consent\":\"$(offer_at echo 0.2.0 "o['digest']")\"}"
[ "$(call "$SHEET" POST /verb/plugins/install "$ARGS")" = 200 ] && [ "$(row "['publisher']")" = Other ]
check $? "installed from Other: the row's publisher: $(cat "$GATE/body.json")"
[ "$(ls -d "$STATE"/plugins/echo/package-*)" = "$PACKAGE" ]; check $? "the package directory is the one already there"
said "other"; check $? "echo/say 200 after: $(cat "$GATE/body.json")"

say "ui files: 0.3.0 with ui/walk/frame/echo's window half, then 0.4.0 with another bundle"
# released <version> <dir>: <dir>'s manifest at <version>, packed into the second registry.
released() {
  "$PY" -c "import re, sys; p=sys.argv[1]; t=open(p).read(); open(p,'w').write(re.sub(r'^version = \".*\"$', 'version = \"%s\"' % sys.argv[2], t, count=1, flags=re.M))" "$2/taji-plugin.toml" "$1" \
    && "$KERNEL" registry pack --registry "$REG2" --key "$GATE/registry.key" --publisher "Other" "$2" >> "$GATE/pack.log" 2>> "$GATE/pack.err"
}
update() {
  index && ARGS="{\"id\":\"echo\",\"version\":\"$1\",\"consent\":\"$(offer_at echo "$1" "o['digest']")\"}" \
    && [ "$(call "$SHEET" POST /verb/plugins/install "$ARGS")" = 200 ]
}
# served <code> [<index.js>]: the frame and the script answer <code>; at 200 the script is byte-equal to <index.js>.
served() {
  local frame script
  frame=$(curl -s -o /dev/null -w '%{http_code}' "localhost:$PORT/plugin/echo/frame")
  script=$(curl -s -o "$GATE/served.js" -w '%{http_code}' "localhost:$PORT/plugin/echo/ui/index.js")
  echo "frame $frame, ui/index.js $script"
  [ "$frame" = "$1" ] && [ "$script" = "$1" ] && { [ "$1" != 200 ] || cmp -s "$2" "$GATE/served.js"; }
}
FRAME=$ROOT/ui/walk/frame/echo
cp -R "$GATE/src/echo2" "$GATE/src/echo3" && mkdir -p "$GATE/src/echo3/ui" && cp "$FRAME/ui/"* "$GATE/src/echo3/ui/" \
  && cat "$FRAME/ui.toml" >> "$GATE/src/echo3/taji-plugin.toml" \
  && (cd "$ROOT" && bun run ui/pack.ts "$GATE/src/echo3") > "$GATE/pack-ui.log" 2>&1 \
  && released 0.3.0 "$GATE/src/echo3"
check $? "0.3.0 packed with echo's [ui] and its bundle: $(tail -1 "$GATE/pack-ui.log")"
update 0.3.0; check $? "0.3.0 installed: $(cat "$GATE/body.json")"
cmp -s "$GATE/src/echo3/ui/index.js" "$(ls -d "$STATE"/plugins/echo/package-*)/ui/index.js" && [ "$(row "['version']")" = 0.3.0 ]
check $? "its ui/index.js byte-equal under its package, the row listed"
[ "$(row "['ui']['frame']")" = /plugin/echo/frame ]; check $? "the row carries ui: $(row ".get('ui')")"
said=$(served 200 "$GATE/src/echo3/ui/index.js"); check $? "served: $said, the script byte-equal to the packed one"
life disable && said=$(served 404) && [ "$(row ".get('ui')")" = None ]
check $? "disable: $said, the row has no ui"
life enable && said=$(served 200 "$GATE/src/echo3/ui/index.js"); check $? "enable: $said"
cp -R "$GATE/src/echo3" "$GATE/src/echo4" && echo '// 0.4.0' >> "$GATE/src/echo4/ui/index.js" \
  && released 0.4.0 "$GATE/src/echo4"
check $? "0.4.0 packed with a changed ui/index.js"
update 0.4.0 && said=$(served 200 "$GATE/src/echo4/ui/index.js") && ! cmp -s "$GATE/src/echo3/ui/index.js" "$GATE/served.js"
check $? "the update serves the new bytes: $said"
life uninstall && said=$(served 404) && [ ! -e "$STATE/plugins/echo" ]; check $? "uninstalled: $said, its ui files gone"

say "bundled: the four feature plugins, laid by bundle.sh beside a copy of the kernel and its compiler"
stop
# fresh <name>: the next boot's state, store and home, new dirs under $GATE/<name>.
fresh() {
  STATE=$GATE/$1/state; STORE=$GATE/$1/store; HOME_DIR=$GATE/$1/home
  mkdir -p "$STATE" "$STORE" "$HOME_DIR"
  export TAJI_STATE_DIR=$STATE TAJI_STORE_DIR=$STORE TAJI_HOME=$HOME_DIR
}
SHIPPED="('taji-darkpool', 'taji-gex', 'taji-orderflow', 'taji-sectors')"
# shipped <expr of r>: sorted over the four's rows of GET /read/plugins.
shipped() { call "$TOKEN" GET /read/plugins > /dev/null; jq_ "$GATE/body.json" "sorted(($1) for r in d if r['id'] in $SHIPPED)"; }
# The written indicators of taji-gex and taji-orderflow compile on the `taji-rustc/` beside the kernel.
mkdir -p "$GATE/pkg/bin" && cp "$KERNEL" "$GATE/pkg/bin/taji$EXE" \
  && cp -R "$(dirname "$KERNEL")/taji-rustc" "$GATE/pkg/bin/taji-rustc" \
  && CARGO_TARGET_DIR=$TARGET bash "$ROOT/engine/crates/taji/scripts/bundle.sh" "$GATE/pkg/plugins" "$TARGET/debug" cargo build --locked > "$GATE/bundle.log" 2>&1
check $? "bundle.sh laid $GATE/pkg/plugins: $(tail -1 "$GATE/bundle.log")"
KERNEL=$GATE/pkg/bin/taji$EXE

fresh beside
boot
SAID=$(shipped "r['id'], r['source'], r['enabled'], bool(r.get('sandbox'))")
[ "$SAID" = "[('taji-darkpool', 'build', True, True), ('taji-gex', 'build', True, True), ('taji-orderflow', 'build', True, True), ('taji-sectors', 'build', True, False)]" ]
check $? "no plugin variable set: the four build and enabled, the three process ones sandboxed: $SAID"
[ "$(jq_ "$GATE/body.json" "next(len(r['layers']) > 0 for r in d if r['id'] == 'taji-gex')")" = True ] \
  && [ "$(jq_ "$GATE/body.json" "next(r['ui']['panes'][0]['kind'] for r in d if r['id'] == 'taji-sectors')")" = taji-sectors.map ]
check $? "taji-gex lists its layers, taji-sectors its pane taji-sectors.map"
[ "$(curl -s -o /dev/null -w '%{http_code}' "localhost:$PORT/plugin/taji-sectors/ui/index.js")" = 200 ]
check $? "GET /plugin/taji-sectors/ui/index.js 200"
[ "$(call "$TOKEN" GET /read/catalog)" = 200 ] && grep -q '"gex_net"' "$GATE/body.json"
check $? "GET /read/catalog holds gex_net"
stop

fresh override
mkdir -p "$GATE/dev-plugins" && cp -R "$GATE/pkg/plugins/taji-gex" "$GATE/dev-plugins/"
export TAJI_PLUGINS=$GATE/dev-plugins
boot
unset TAJI_PLUGINS
SAID=$(shipped "r['id'], r['source'], r['enabled']")
WHY=$(jq_ "$GATE/body.json" "next((r.get('reason') for r in d if r['id'] == 'taji-gex' and r['source'] == 'dev'), '')")
[ "$SAID" = "[('taji-darkpool', 'build', True), ('taji-gex', 'build', True), ('taji-gex', 'dev', False), ('taji-orderflow', 'build', True), ('taji-sectors', 'build', True)]" ] \
  && case "$WHY" in *"taji-gex ships in this Taji's package"*"a TAJI_PLUGINS copy of it does not load"*) true ;; *) false ;; esac
check $? "TAJI_PLUGINS holding taji-gex: the copy a refused dev row naming the package, the four still build and enabled: $SAID; $WHY"
stop

fresh none
export TAJI_BUNDLED=
boot
unset TAJI_BUNDLED
SAID=$(shipped "r['id']")
[ "$SAID" = "[]" ]; check $? "TAJI_BUNDLED empty: none of the four: $SAID"
stop

echo
echo "VERDICT: $([ "$FAILED" = 0 ] && echo PASS || echo "FAIL ($FAILED)")"
exit $FAILED
