#!/usr/bin/env bash
# The packaged compiler's gate: a staged tree's (`stage.sh <os> <dir>`) or Taji.app's kernel writes a Rust indicator with
# no `rustc`, `cargo`, `cc` or `bun` on `PATH`. Needs curl and the checkout's `.python` (`make setup`), which decodes
# the rows. The kernel boots headless through `market_kernel.sh`, on new `mktemp -d` state, store and home, on the
# package's own Python and samplefeed's 1m SPY, with a `PATH` of one new directory linking the tools that script runs and
# nothing else. Checks: `taji-rustc/bin/rustc` lies beside the kernel and is rust-toolchain.toml's; none of the four is
# on that `PATH`; `indicators/write` of `taji-script/examples/rsi.rs` stores it; `add_indicator` binds it to the Desk's
# chart; `get/indicators` answers its rows, an `rsi` among them; the same source with a type error is 422 `compile` at
# its line in `indicator.rs`. Where this host's sandbox admits no process (Windows without its process security
# environment), samplefeed is off with the sandbox gate's reason and no bars come, so the `rsi` read alone is skipped. A CI
# job names the leg its runner must take, as `written_gate.sh`'s: `RUST_GATE_SANDBOX=required` fails the refusal leg,
# `refused` the reading one; unset, either passes. The kernel is stopped by its PID.
#   bash engine/crates/taji/scripts/rust_gate.sh <staged dir or Taji.app>
# Exit code = FAIL count.
ROOT=$(cd "$(dirname "$0")/../../../.." && { pwd -W 2>/dev/null || pwd; })
[ -d "${1:-}" ] || { echo "usage: rust_gate.sh <staged dir or Taji.app>" >&2; exit 1; }
case ${RUST_GATE_SANDBOX:-} in
  "" | required | refused) ;;
  *) echo "RUST_GATE_SANDBOX is required or refused, not $RUST_GATE_SANDBOX" >&2; exit 1 ;;
esac
PACKAGE=$(cd "$1" && pwd)
case $PACKAGE in
  *.app) BIN=$PACKAGE/Contents/Resources/bin PYTHON=$PACKAGE/Contents/Resources/python ;;
  *) BIN=$PACKAGE/bin PYTHON=$PACKAGE/python ;;
esac
EXE=""; [ -e "$BIN/taji.exe" ] && EXE=.exe
PY=$ROOT/.python/python  # on Windows too: python.exe beside it lacks the env that holds pyarrow
[ -x "$PY" ] || { echo "no $PY: make setup" >&2; exit 1; }

FAILED=0
N=0
check() { # <ok?> <what>
  N=$((N + 1))
  if [ "$1" = 0 ]; then printf '%2d PASS  %s\n' "$N" "$2"
  else printf '%2d FAIL  %s\n' "$N" "$2"; FAILED=$((FAILED + 1)); fi
}
verdict() { echo; echo "VERDICT: $([ "$FAILED" = 0 ] && echo PASS || echo "FAIL ($FAILED)")"; exit "$FAILED"; }

RUSTC=$BIN/taji-rustc/bin/rustc$EXE
CHANNEL=$(sed -n 's/^channel = "\(.*\)"/\1/p' "$ROOT/rust-toolchain.toml")
[ -x "$RUSTC" ]; check $? "bin/taji-rustc/bin/rustc$EXE lies beside the kernel"
VERSION=$(env -i "$RUSTC" -V 2>&1)
case $VERSION in "rustc $CHANNEL "*) true ;; *) false ;; esac
check $? "it is rust-toolchain.toml's $CHANNEL: $VERSION"

# The kernel's PATH: market_kernel.sh's and boot.sh's tools alone, so no compiler or runtime of the host is reachable.
TOOLS=$(mktemp -d "${TMPDIR:-/tmp}/rust_gate.XXXXXX")
# Each a script calling the tool where it lies: Git Bash's `ln -s` copies an MSYS program away from msys-2.0.dll.
for tool in bash cat cp curl date dirname env mkdir mktemp rm sleep tail; do
  printf '#!%s\nexec "%s" "$@"\n' "$BASH" "$(command -v "$tool")" > "$TOOLS/$tool"
  chmod +x "$TOOLS/$tool"
done
FOUND=""
for tool in rustc cargo cc bun; do
  ! (PATH=$TOOLS; command -v "$tool" > /dev/null) || FOUND="$FOUND $tool"
done
[ -z "$FOUND" ]; check $? "no rustc, cargo, cc or bun on the kernel's PATH${FOUND:+ (found:$FOUND)}"

LINE=$(PATH=$TOOLS KERNEL=$BIN/taji$EXE TAJI_PYTHON=$PYTHON TAJI_TIMEFRAME=1m \
  "$BASH" "$ROOT/engine/crates/taji/scripts/market_kernel.sh")
check $? "the kernel boots headless"
for kv in $LINE; do case $kv in TAJI_STATE_DIR=* | PORT=* | PID=*) eval "${kv%%=*}=\${kv#*=}" ;; esac; done
[ -n "${PID:-}" ] || { rm -rf "$TOOLS"; verdict; }
stop() {
  kill "$PID" 2> /dev/null
  local until=$((SECONDS + 60))
  while kill -0 "$PID" 2> /dev/null && [ "$SECONDS" -lt "$until" ]; do sleep 0.2; done
  rm -rf "$(dirname "$TAJI_STATE_DIR")" "$TOOLS"
}
trap stop EXIT

OUT=$("$PY" - "$ROOT" "$PORT" "$TAJI_STATE_DIR/wire-token" <<'PY'
import json, os, sys, time, urllib.error, urllib.request
root, port, token_file = sys.argv[1:]
sys.path.insert(0, f"{root}/engine/crates/taji/scripts")
import wirearrow
token = open(token_file).read().strip()

def ask(method, path, body=None):
    data = None if body is None else json.dumps(body).encode()
    req = urllib.request.Request(f"http://127.0.0.1:{port}{path}", data=data, method=method,
                                 headers={"x-taji-token": token, "content-type": "application/json"})
    try:
        with urllib.request.urlopen(req, timeout=120) as r:
            return r.status, r.headers.get("content-type"), r.read()
    except urllib.error.HTTPError as e:
        return e.code, e.headers.get("content-type"), e.read()

def check(ok, what):
    if not ok:
        print(what)
        sys.exit(1)

desks = json.loads(ask("GET", "/read/desks")[2])
desk = next(d["id"] for d in desks if d["active"])
source = open(f"{root}/engine/crates/taji-script/examples/rsi.rs").read()
code, _, said = ask("POST", f"/verb/desk/{desk}/indicators/write", {"name": "gate_rsi", "source": source})
check(code == 200, f"indicators/write gate_rsi: {code} {said[:400].decode(errors='replace')}")
code, _, said = ask("POST", f"/verb/desk/{desk}/chart/add_indicator", {"definition": "gate_rsi", "params": {}})
check(code == 200, f"add_indicator gate_rsi: {code} {said[:200].decode(errors='replace')}")
binding = json.loads(said)["node"].rsplit("/", 1)[-1]
def feed():
    return next((p for p in json.loads(ask("GET", "/read/plugins")[2]) if p["id"] == "samplefeed"), {})

# A hang guard alone: the rows come once the chart's bars are read, or samplefeed is refused and none come.
deadline = time.monotonic() + 60
while True:
    code, ct, raw = ask("GET", f"/get/indicators?chart=desk/{desk}/chart&binding={binding}")
    body = wirearrow.body(ct, raw) if code == 200 else None
    values = [r["rsi"] for r in body.rows if r["rsi"] is not None] if isinstance(body, wirearrow.Arrow) else []
    plugin = feed()
    refused = not plugin.get("enabled") and "no sandbox: " in (plugin.get("reason") or "")
    if values or refused or time.monotonic() > deadline:
        break
    time.sleep(0.5)
want = os.environ.get("RUST_GATE_SANDBOX", "")
if want:
    check(refused == (want == "refused"), f"this runner's sandbox is {want} (RUST_GATE_SANDBOX): samplefeed {plugin}")
if not refused:
    check(values, f"get/indicators {code}: no rsi value in 60 s")

wrong = "out.set(self.rsi, rsi);"
line = next(i for i, text in enumerate(source.splitlines(), 1) if wrong in text)
typo = source.replace(wrong, 'out.set(self.rsi, "rsi");')
code, _, said = ask("POST", f"/verb/desk/{desk}/indicators/write", {"name": "gate_typo", "source": typo})
said = json.loads(said)
first = (said.get("errors") or [{}])[0]
check((code, said.get("error"), first.get("line")) == (422, "compile", line) and f"indicator.rs:{line}:" in first.get("message", ""),
      f"indicators/write gate_typo: {code}, not 422 compile at indicator.rs:{line}: {json.dumps(said)[:400]}")
read = f"samplefeed refused, no rsi read: {plugin['reason']}" if refused else f"{len(values)} rsi values, the last {values[-1]:.2f}"
print(f"{read}; the type error refused at indicator.rs:{line}:{first['column']}")
PY
)
check $? "rsi written, bound and read (where the sandbox admits samplefeed), a type error refused at its line: $OUT"
verdict
