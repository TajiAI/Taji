#!/usr/bin/env bash
# The package walk: a staged tree's (`stage.sh <os> <dir>`) or Taji.app's own kernel does what a person's first hour asks
# of it. Needs curl, the checkout's `.python` (`make setup`; `TAJI_PYTHON` names another), which drives the wire and
# decodes the rows, and the network: Yahoo and Coinbase, no key. The kernel boots headless on new `mktemp -d` state,
# store and home, on the package's own Python, its `PATH` cleared of the tools a package brings (`boot.sh`'s
# `packaged_path`, as `written_gate.sh`'s), with Yahoo and the crypto venues on as a fresh install has them. Rows:
#   agent      `read/agent/adapters` offers Claude Code and Codex, installed, which is the package's Bun beside the
#              kernel (none on its `PATH`), and `read/agent`'s bridge is the package's kernel; no model call, no login.
#   indicator  the docs' first indicator (`docs/indicators/examples/first-indicator/pulse.rs`), written on the
#              package's `taji-rustc/` and bound on the boot chart (SPY daily): its `change` is the percent from the
#              close before, to 0.01, on at least 20 of the chart's Yahoo bars.
#   orderflow  the bundled `taji-orderflow`'s `bar_delta`, bound on the boot chart moved to `crypto:LTC/USD` minutes,
#              counts volume on some bar from the trades the crypto venues serve keyless. It draws once the plugin has
#              read trades back to the chart's first bar, 5 minutes a read, so the wait is short: the pane is sized one
#              bar wide first and loads ~100 bars, not an unsized one's 400 and more, of a pair with few trades to page.
#   yahoo      `get/bars` of QQQ daily (no chart holds it), pinned to `yahoo`, answers rows read from the vendor, not the store.
#   sim        a buy of 1 SPY limit 1.00 on `taji_sim` rests in the working set, then is cancelled and leaves it (the
#              sim alone: no account at a vendor is linked here). `agent_walk.py`'s order helpers place and wait.
# Where this host's sandbox admits no process (Windows without its process security environment), `agent` runs as
# above, `taji-orderflow` is off with the sandbox gate's reason, and a Yahoo read answers 502 `vendor` carrying it
# (Yahoo's Python worker is refused, and its plugin row reads off with that reason). The other rows SKIP: Yahoo
# serves `indicator`'s, `yahoo`'s and `sim`'s quotes and bars, and `orderflow` is `taji-orderflow`'s. A CI job names
# the leg its runner must take, as `rust_gate.sh`'s: `PACKAGE_GATE_SANDBOX=required` fails the refusal leg, `refused`
# the walking one; unset, either passes. The kernel is stopped by its PID.
#   bash engine/crates/taji/scripts/package_gate.sh <staged dir or Taji.app>
# Exit code = FAIL count.
ROOT=$(cd "$(dirname "$0")/../../../.." && { pwd -W 2>/dev/null || pwd; })
source "$ROOT/engine/crates/taji/scripts/boot.sh"
[ -d "${1:-}" ] || { echo "usage: package_gate.sh <staged dir or Taji.app>" >&2; exit 1; }
case ${PACKAGE_GATE_SANDBOX:-} in
  "" | required | refused) ;;
  *) echo "PACKAGE_GATE_SANDBOX is required or refused, not $PACKAGE_GATE_SANDBOX" >&2; exit 1 ;;
esac
PACKAGE=$(cd "$1" && pwd)
case $PACKAGE in
  *.app) BIN=$PACKAGE/Contents/Resources/bin ;;
  *) BIN=$PACKAGE/bin ;;
esac
EXE=""; [ -e "$BIN/taji.exe" ] && EXE=.exe
PY=${TAJI_PYTHON:-$ROOT/.python}/python  # on Windows too: python.exe beside it lacks the env that holds pyarrow
[ -x "$PY" ] || { echo "no $PY: make setup" >&2; exit 1; }

FAILED=0
N=0
check() { # <ok?> <what>
  N=$((N + 1))
  if [ "$1" = 0 ]; then printf '%2d PASS  %s\n' "$N" "$2"
  else printf '%2d FAIL  %s\n' "$N" "$2"; FAILED=$((FAILED + 1)); fi
}
verdict() { echo; echo "VERDICT: $([ "$FAILED" = 0 ] && echo PASS || echo "FAIL ($FAILED)")"; exit "$FAILED"; }

R=$(mktemp -d "${TMPDIR:-/tmp}/package_gate.XXXXXX")
PID=""
stop() {
  if [ -n "$PID" ]; then
    kill "$PID" 2> /dev/null
    local until=$((SECONDS + 60))
    while kill -0 "$PID" 2> /dev/null && [ "$SECONDS" -lt "$until" ]; do sleep 0.2; done
  fi
  rm -rf "$R"
}
trap stop EXIT

packaged_path "$R/path"
mkdir -p "$R/state" "$R/store" "$R/home" "$R/user"
taji_boot "$R/state" "$R/boot.log" env -u TAJI_PYTHON PATH="$KPATH" HOME="$R/user" USERPROFILE="$R/user" \
  XDG_CONFIG_HOME="$R/user/.config" APPDATA="$R/user/AppData/Roaming" \
  TAJI_STORE_DIR="$R/store" TAJI_HOME="$R/home" TAJI_NO_UPDATE_CHECK=1 TAJI_NO_REPORT=1 \
  "$BIN/taji$EXE"
check $? "the kernel boots headless"
[ -n "$PID" ] || verdict

"$PY" - "$ROOT" "$PORT" "$R/state/wire-token" "$N" "$BIN/taji$EXE" << 'PY'
import os, sys, time
root, port, token_file, n, kernel = sys.argv[1:]
sys.path.insert(0, f"{root}/engine/crates/taji/scripts")
import wirearrow
from agent_walk import SIM, Refused, Wire, orders, pane_of, place, until

wire = Wire(port, open(token_file).read().strip())
said = {"n": int(n), "failed": 0}


def row(name, fn):
    """One row: `fn` answers (ok, what); a refused read is a FAIL naming it."""
    try:
        ok, what = fn()
    except Refused as err:
        ok, what = False, f"refused: {err}"
    said["n"] += 1
    print(f"{said['n']:2d} {'PASS' if ok else 'FAIL'}  {name}: {what}", flush=True)
    said["failed"] += 0 if ok else 1


def rows(path):
    """`get/<path>`'s rows, or the refusal's text."""
    status, raw = wire.raw("GET", f"get/{path}")
    return wirearrow.Arrow(raw).rows if status == 200 else f"{status} {raw[:200].decode(errors='replace')}"


def bound(desk, pane, definition, settled, seconds):
    """Binds `definition` on the pane and polls its rows until `settled(rows)` holds or `seconds` pass: (rows, the
    seconds it took)."""
    node = wire.post(f"verb/desk/{desk}/chart/{pane}/add_indicator", {"definition": definition, "params": {}})["node"]
    binding = node.rsplit("/", 1)[-1]
    t0 = time.monotonic()
    while True:
        got = rows(f"indicators?chart=desk/{desk}/chart/{pane}&binding={binding}")
        if (not isinstance(got, str) and settled(got)) or time.monotonic() - t0 > seconds:
            return got, time.monotonic() - t0
        time.sleep(2)


def agent():
    offers = {o["id"]: o for o in wire.get("read/agent/adapters")}
    ready = {id: (offers.get(id) or {}).get("installed") for id in ("claude", "codex")}
    bridge = wire.get("read/agent")["bridge"]
    ok = all(ready.values()) and os.path.realpath(bridge) == os.path.realpath(kernel)
    return ok, f"installed {ready}, bridge {bridge}" + ("" if ok else f"; {[(o['id'], o['why']) for o in offers.values()]}")


DESK = wire.get("")["active"]


def indicator():
    pane = pane_of(wire, DESK)
    source = open(f"{root}/docs/indicators/examples/first-indicator/pulse.rs").read()
    t0 = time.monotonic()
    written = wire.post(f"verb/desk/{DESK}/indicators/write", {"name": "pulse", "source": source}, timeout=600)
    seconds = time.monotonic() - t0
    if written["report"].get("fault"):
        return False, f"pulse wrote with a fault: {written['report']}"
    bars = rows("bars?symbols=equity:SPY&timeframe=D&limit=60")
    if isinstance(bars, str):
        return False, f"get/bars SPY D {bars}"
    want = {b["start_dt"]: (float(b["close"]) / float(a["close"]) - 1) * 100 for a, b in zip(bars, bars[1:])}

    def hits(got):
        return [r for r in got if r["start_dt"] in want and r["change"] is not None
                and abs(r["change"] - want[r["start_dt"]]) <= 0.01]

    got, _ = bound(DESK, pane, "pulse", lambda got: len(hits(got)) >= 20, 180)
    if isinstance(got, str):
        return False, f"get/indicators {got}"
    return len(hits(got)) >= 20, (f"{written['definition']} compiled in {seconds:.1f} s; {len(hits(got))} of "
                                  f"{len(got)} rows' change match the closes of {len(bars)} bars")


def orderflow():
    # The active Desk's: an instance computes only while a binding on it is read.
    pane = pane_of(wire, DESK)
    wire.post(f"verb/desk/{DESK}/chart/{pane}/set_width", {"width": 1, "spacing": 1})
    wire.post(f"verb/desk/{DESK}/chart/{pane}/set_symbol", {"symbol": "crypto:LTC/USD"})
    wire.post(f"verb/desk/{DESK}/chart/{pane}/set_timeframe", {"timeframe": "1m"})
    got, seconds = bound(DESK, pane, "bar_delta", lambda got: any((r.get("volume") or 0) > 0 for r in got), 1200)
    if isinstance(got, str):
        return False, f"get/indicators {got}"
    counted = [r for r in got if (r.get("volume") or 0) > 0]
    return bool(counted), f"{len(counted)} of {len(got)} LTC/USD minute bars count traded volume after {seconds:.0f} s"


def yahoo():
    status, raw = wire.raw("GET", "get/bars?symbols=equity:QQQ&timeframe=D&limit=20&provider=yahoo")
    if status != 200:
        return False, f"get/bars {status} {raw[:200].decode(errors='replace')}"
    got = wirearrow.Arrow(raw)
    closes = [float(r["close"]) for r in got.rows]
    return bool(closes) and min(closes) > 0 and got.source == "vendor", f"{len(closes)} QQQ daily bars, read from the {got.source}"


def sim():
    id = place(wire, "equity:SPY", "buy", 1, 1.00)
    working = [r["intent_id"] for r in orders(wire, query="?working=1")["rows"]]
    wire.post(f"verb/{SIM}/orders/{id}/cancel", {})
    until(lambda: [r for r in orders(wire)["rows"] if r.get("intent_id") == id and r["state"] == "Canceled"],
          "the cancel")
    left = orders(wire, query="?working=1")["rows_total"]
    return id in working and left == 0, f"{id} working {id in working}, cancelled, {left} left working"


def orderflow_off():
    """`taji-orderflow`'s row, and the sandbox gate's reason it is off for, or None."""
    plugin = next((p for p in wire.get("read/plugins") if p["id"] == "taji-orderflow"), {})
    reason = plugin.get("reason") or ""
    return plugin, (reason if not plugin.get("enabled") and "no sandbox: " in reason else None)


def yahoo_refused():
    status, raw = wire.raw("GET", "get/bars?symbols=equity:QQQ&timeframe=D&limit=20&provider=yahoo")
    body = raw.decode(errors="replace") if status != 200 else ""
    return status == 502 and '"error":"vendor"' in body and "no sandbox: " in body, f"get/bars {status} {body[:300]}"


row("agent", agent)
plugin, reason = orderflow_off()
refused = reason is not None
want = os.environ.get("PACKAGE_GATE_SANDBOX", "")
if want:
    row("sandbox", lambda: (refused == (want == "refused"),
                            f"this runner's sandbox is {want} (PACKAGE_GATE_SANDBOX): taji-orderflow {plugin}"))
if refused:
    print(f"   taji-orderflow is off: {reason}", flush=True)
    row("a Yahoo read refused by the sandbox", yahoo_refused)
    for name, why in [("indicator", "its SPY bars are Yahoo's"), ("orderflow", "taji-orderflow is off"),
                      ("yahoo", "Yahoo's reads are refused"), ("sim", "its SPY quote is Yahoo's")]:
        said["n"] += 1
        print(f"{said['n']:2d} SKIP  {name}: {why}, refused by the sandbox", flush=True)
    sys.exit(said["failed"])
for name, fn in [("indicator", indicator), ("orderflow", orderflow), ("yahoo", yahoo), ("sim", sim)]:
    row(name, fn)
sys.exit(said["failed"])
PY
FAILED=$((FAILED + $?))
verdict
