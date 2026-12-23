#!/usr/bin/env bash
# One live shot of an order-flow layer on crypto:BTC-USD: `heat_shot.sh <out.png>`. It boots a headless kernel on new
# `mktemp -d` state, store and home (never the person's), puts the desk's chart on BTC-USD, binds `$LAYER` (default
# `taji-orderflow.liquidity`) with `$PARAMS` (a JSON object of its product's words, default `{}`, e.g. `{"composite":true}`)
# and `$STYLE` (JSON, default `{}`) as its `style`, sets the visible range to the last `$SPAN`
# seconds (default 300) on `$TIMEFRAME` bars (default 1m), holds a page on the desk for `$WAIT` seconds (default 240) while the book fills, shoots the chart pane with
# `ui/walk/shot.ts`, and stops the kernel it started by PID. Non-zero when the pane's `data-layer-shapes` holds no `$SHAPES`
# (default `:raster:`, a heatmap's; `:circles:` for marks, `:rects:` for columns).
#
# It builds nothing: it needs `pnpm --filter @taji/ui build`, `cargo build --locked -p taji-open`, `bun`, `jq`, `curl` and
# the network, no key. `$TAJI_BIN` (default `target/debug/taji`) is the kernel it runs.
set -u
ROOT=$(cd "$(dirname "$0")/../../../.." && { pwd -W 2>/dev/null || pwd; })
TAJI_BIN=${TAJI_BIN:-$ROOT/target/debug/taji}
TAJI_PYTHON=${TAJI_PYTHON:-$ROOT/.python}
LAYER=${LAYER:-taji-orderflow.liquidity}
STYLE=${STYLE:-'{}'}
PARAMS=${PARAMS:-'{}'}
SHAPES=${SHAPES:-:raster:}
SPAN=${SPAN:-300}
TIMEFRAME=${TIMEFRAME:-1m}
WAIT=${WAIT:-240}
source "$ROOT/engine/crates/taji/scripts/boot.sh"
unset TAJI_CLOCK # a live book, on the real clock
[ $# -eq 1 ] || { echo "usage: heat_shot.sh <out.png>"; exit 2; }
OUT=$1
case $OUT in /*) ;; *) OUT=$PWD/$OUT ;; esac
[ -x "$TAJI_BIN" ] || { echo "no kernel at $TAJI_BIN: cargo build --locked -p taji-open" >&2; exit 1; }
[ -d "$ROOT/ui/dist" ] || { echo "no ui/dist: pnpm --filter @taji/ui build" >&2; exit 1; }
echo "$STYLE" | jq -e 'type == "object"' > /dev/null || { echo "STYLE is not a JSON object" >&2; exit 2; }
echo "$PARAMS" | jq -e 'type == "object"' > /dev/null || { echo "PARAMS is not a JSON object" >&2; exit 2; }

R=$(mktemp -d "${TMPDIR:-/tmp}/heat_shot.XXXXXX")
PID=""
HOLD=""
trap '[ -z "$HOLD" ] || { kill "$HOLD" 2> /dev/null; wait "$HOLD" 2> /dev/null; }; [ -z "$PID" ] || kill "$PID" 2> /dev/null; wait "$PID" 2> /dev/null' EXIT
mkdir -p "$R/state" "$R/store" "$R/home" "$R/user" "$R/plugins/taji-orderflow" "$(dirname "$OUT")"
# The plugin is staged as a packaged build lays it: its manifest, skill, indicators and program beside the kernel.
FLOW=$ROOT/plugins/taji-orderflow
PROGRAM=$(dirname "$TAJI_BIN")/taji-orderflow
[ -x "$PROGRAM" ] || { echo "no plugin program at $PROGRAM: cargo build --locked -p taji-open" >&2; exit 1; }
cp -R "$FLOW/taji-plugin.toml" "$FLOW/SKILL.md" "$FLOW/indicators" "$FLOW/ui" "$PROGRAM" "$R/plugins/taji-orderflow/"
taji_boot "$R/state" "$R/boot.log" env HOME="$R/user" USERPROFILE="$R/user" UV_CACHE_DIR="${UV_CACHE_DIR:-$HOME/.cache/uv}" \
  TAJI_STORE_DIR="$R/store" TAJI_HOME="$R/home" TAJI_PLUGINS="$R/plugins" TAJI_NO_UPDATE_CHECK=1 TAJI_NO_REPORT=1 \
  TAJI_UI_DIR="$ROOT/ui/dist" TAJI_PYTHON="$TAJI_PYTHON" "$TAJI_BIN" || exit 1

auth=(-H "x-taji-token: $TOKEN" -H "content-type: application/json")
call() { curl -s -w '\n%{http_code}' "${auth[@]}" "$@"; }
# post <route> <body>: fails the script on any status but 2xx, with the answer.
post() {
  local out code
  out=$(call -X POST "localhost:$PORT$1" --data-binary "$2") || { echo "POST $1 did not answer"; exit 1; }
  code=${out##*$'\n'}
  case $code in 2*) ;; *) echo "POST $1 answered $code: ${out%$'\n'*}"; exit 1 ;; esac
}
DESK=$(curl -s "${auth[@]}" "localhost:$PORT/" | jq -r .active)
PANE=$(curl -s "${auth[@]}" "localhost:$PORT/read/desk/$DESK/layout" | jq -r '.chart_pane_id // empty')
[ -n "$DESK" ] && [ "$DESK" != null ] && [ -n "$PANE" ] || { echo "no desk or chart pane"; exit 1; }

post "/verb/desk/$DESK/chart/$PANE/set_symbol" '{"symbol":"crypto:BTC/USD"}'
post "/verb/desk/$DESK/chart/$PANE/add_indicator" "$(jq -nc --arg layer "$LAYER" --argjson params "$PARAMS" --argjson style "$STYLE" '{definition: $layer, params: ($params + {style: $style})}')"
post "/verb/desk/$DESK/chart/$PANE/set_timeframe" "{\"timeframe\":\"$TIMEFRAME\"}"
# The book streams only while a window reads the layer: a page holds the desk open while it fills, as the trader's would.
(cd "$ROOT/ui" && exec bun -e '
import { chromium } from "playwright-core";
const [base, token] = process.argv.slice(1);
const open = await (await fetch(`${base}/verb/ui/open`, { method: "POST", headers: { "x-taji-token": token, "content-type": "application/json" }, body: "{}" })).json();
const browser = await chromium.launch({ headless: true, args: ["--enable-gpu"] });
const page = await browser.newPage({ viewport: { width: 1440, height: 900 } });
await page.goto(`${open.url}&view=desk`, { waitUntil: "domcontentloaded" });
process.on("SIGTERM", async () => { await browser.close(); process.exit(0); });
' "http://127.0.0.1:$PORT" "$TOKEN") &
HOLD=$!
echo "waiting ${WAIT}s for the book"
sleep "$WAIT"
# The window must end at or before the last loaded bar, which the keyless minute bars leave behind the clock, and the pane must have loaded:
# ask for the clock, then for the end of the extent the refusal names, until it takes.
ranged=""
to=$(date +%s)
for try in $(seq 1 60); do
  out=$(call -X POST "localhost:$PORT/verb/desk/$DESK/chart/$PANE/set_visible_range" --data-binary "{\"from\":$((to - SPAN)),\"to\":$to}")
  case ${out##*$'\n'} in 2*) ranged=1; break ;; esac
  covers=$(echo "$out" | sed -n 's/.*loaded data covers \[[0-9]*, \([0-9]*\)\].*/\1/p')
  [ -z "$covers" ] || to=$covers
  sleep 2
done
[ -n "$ranged" ] || {
  echo "set_visible_range was refused: ${out%$'\n'*}"
  curl -s "${auth[@]}" "localhost:$PORT/read/desk/$DESK/chart/$PANE/view" | jq -c '{timeframe, bar_count, loading, error, visible_range, window}'
  exit 1
}

# The pane must have drawn its layer; the same page `shot.ts` takes is opened first and read.
(cd "$ROOT/ui" && bun -e '
import { chromium } from "playwright-core";
const [base, token, pane, shapes] = process.argv.slice(1);
const open = await (await fetch(`${base}/verb/ui/open`, { method: "POST", headers: { "x-taji-token": token, "content-type": "application/json" }, body: "{}" })).json();
const browser = await chromium.launch({ headless: true, args: ["--enable-gpu"] });
try {
  const page = await browser.newPage({ viewport: { width: 1440, height: 900 } });
  await page.goto(`${open.url}&view=desk`, { waitUntil: "domcontentloaded" });
  await page.waitForSelector(`[data-eid="pane"][data-pane-id="${pane}"] canvas[data-layer-shapes*="${shapes}"]`, { timeout: 60000 });
} catch { process.exitCode = 1; } finally { await browser.close(); }
' "http://127.0.0.1:$PORT" "$TOKEN" "$PANE" "$SHAPES") || { echo "the pane drew no $SHAPES"; exit 1; }

(cd "$ROOT/ui" && TAJI_WIRE=$PORT TAJI_STATE_DIR="$R/state" TAJI_BIN="$TAJI_BIN" bun walk/shot.ts "http://127.0.0.1:$PORT" "$TOKEN" "$OUT" "$PANE") || { echo "no shot"; exit 1; }
echo "shot $OUT"
