#!/usr/bin/env bash
# A written `taji.marks` layer on a chart, shot, and its refusal over the wire: `marks_shot.sh <out.png>`. It boots a headless
# kernel on new `mktemp -d` state, store and home (never the person's) with `plugins/samplefeed`'s made-up SPY on a clock
# standing at `$PIN` (default a Friday's 15:31Z, a minute after the session's first hour closes, so the layer's newest row is fresh), writes `marks_shot/` as the plugin `gatemarks`
# (`POST /verb/plugins/gatemarks/write`, 200 and seated), binds its layer `gatemarks.zones` on the desk's 15m SPY chart, waits
# for the pane's `data-layer-shapes` to count rects and circles, shoots the pane with `ui/walk/shot.ts`, then checks the same
# files with the rect's `y2 = "top"` and requires 409 naming no column of product `gatemarks.zones`. The kernel it started is
# stopped by PID. Non-zero on any miss.
#
# It builds nothing: it needs `pnpm --filter @taji/ui build`, `cargo build --locked -p taji-open`, the checkout's `.python`
# (`make setup`), `bun`, `jq`, `curl` and the network (the write lays polars from PyPI), no key. `$TAJI_BIN` (default
# `$CARGO_TARGET_DIR/debug/taji`, else `target/debug/taji`) is the kernel it runs.
set -u
ROOT=$(cd "$(dirname "$0")/../../../.." && { pwd -W 2>/dev/null || pwd; })
TAJI_BIN=${TAJI_BIN:-${CARGO_TARGET_DIR:-$ROOT/target}/debug/taji}
TAJI_PYTHON=${TAJI_PYTHON:-$ROOT/.python}
PIN=${PIN:-2026-12-04T15:31:00Z}
FIXTURE=$ROOT/engine/crates/taji/scripts/marks_shot
source "$ROOT/engine/crates/taji/scripts/boot.sh"
[ $# -eq 1 ] || { echo "usage: marks_shot.sh <out.png>"; exit 2; }
OUT=$1
case $OUT in /*) ;; *) OUT=$PWD/$OUT ;; esac
[ -x "$TAJI_BIN" ] || { echo "no kernel at $TAJI_BIN: cargo build --locked -p taji-open" >&2; exit 1; }
[ -d "$ROOT/ui/dist" ] || { echo "no ui/dist: pnpm --filter @taji/ui build" >&2; exit 1; }
[ -e "$TAJI_PYTHON" ] || { echo "no Python at $TAJI_PYTHON: make setup" >&2; exit 1; }
for tool in bun jq curl; do command -v $tool > /dev/null || { echo "no $tool on PATH" >&2; exit 1; }; done

R=$(mktemp -d "${TMPDIR:-/tmp}/marks_shot.XXXXXX")
PID=""
trap '[ -z "$PID" ] || kill "$PID" 2> /dev/null; wait "$PID" 2> /dev/null' EXIT
mkdir -p "$R/state" "$R/store" "$R/home" "$R/user" "$R/plugins/samplefeed" "$(dirname "$OUT")"
cp "$ROOT/plugins/samplefeed/taji-plugin.toml" "$ROOT/plugins/samplefeed/samplefeed.py" "$R/plugins/samplefeed/"
cp "$ROOT/engine/crates/taji/src/plugin_dev/keyless.json" "$R/state/settings.json"
export TAJI_CLOCK=$PIN
taji_boot "$R/state" "$R/boot.log" env HOME="$R/user" USERPROFILE="$R/user" UV_CACHE_DIR="${UV_CACHE_DIR:-$HOME/.cache/uv}" \
  TAJI_STORE_DIR="$R/store" TAJI_HOME="$R/home" TAJI_PLUGINS="$R/plugins" TAJI_NO_UPDATE_CHECK=1 TAJI_NO_REPORT=1 \
  TAJI_UI_DIR="$ROOT/ui/dist" TAJI_PYTHON="$TAJI_PYTHON" "$TAJI_BIN" || exit 1

auth=(-H "x-taji-token: $TOKEN" -H "content-type: application/json")
# ask <method> <route> [body]: the answer's body, a newline, then its status.
ask() {
  if [ $# -eq 3 ]; then curl -s -m 900 -w '\n%{http_code}' "${auth[@]}" -X "$1" "localhost:$PORT$2" --data-binary "$3"
  else curl -s -m 900 -w '\n%{http_code}' "${auth[@]}" -X "$1" "localhost:$PORT$2"; fi
}
# post <route> <body>: fails the script on any status but 2xx, with the answer; prints the body.
post() {
  local out code
  out=$(ask POST "$1" "$2") || { echo "POST $1 did not answer"; exit 1; }
  code=${out##*$'\n'}
  case $code in 2*) echo "${out%$'\n'*}" ;; *) echo "POST $1 answered $code: ${out%$'\n'*}" >&2; exit 1 ;; esac
}
# files <toml text>: the write's `files`, the fixture's main.py beside the manifest given.
files() { jq -nc --arg toml "$1" --rawfile py "$FIXTURE/main.py" '[{path: "taji-plugin.toml", text: $toml}, {path: "main.py", text: $py}]'; }
TOML=$(cat "$FIXTURE/taji-plugin.toml")

DESK=$(curl -s "${auth[@]}" "localhost:$PORT/" | jq -r .active)
PANE=$(curl -s "${auth[@]}" "localhost:$PORT/read/desk/$DESK/layout" | jq -r '.chart_pane_id // empty')
[ -n "$DESK" ] && [ "$DESK" != null ] && [ -n "$PANE" ] || { echo "no desk or chart pane"; exit 1; }
for try in $(seq 1 150); do
  [ "$(curl -s "${auth[@]}" "localhost:$PORT/read/data/liveness" | jq -r .state)" = live ] && break
  sleep 0.2
done
FROM=$(( $(date -u -j -f %Y-%m-%dT%H:%M:%SZ "$PIN" +%s 2>/dev/null || date -u -d "$PIN" +%s) - 7 * 86400 ))
# A written backend's `get` of bars reads only what the store holds: read the span first, as an agent would.
ask GET "/get/bars?symbols=equity:SPY&timeframe=1h&from=$FROM" > /dev/null

written=$(post /verb/plugins/gatemarks/write "$(jq -nc --argjson files "$(files "$TOML")" '{base: null, files: $files, note: "marks_shot"}')") || exit 1
echo "$written" | jq -e '.seated != null' > /dev/null || { echo "the write seated nothing: $written"; exit 1; }
echo "wrote $(echo "$written" | jq -r .name), seated $(echo "$written" | jq -r .seated)"

post "/verb/desk/$DESK/chart/$PANE/set_symbol" '{"symbol":"equity:SPY"}' > /dev/null || exit 1
post "/verb/desk/$DESK/chart/$PANE/set_timeframe" '{"timeframe":"15m"}' > /dev/null || exit 1
post "/verb/desk/$DESK/chart/$PANE/add_indicator" '{"definition":"gatemarks.zones","params":{}}' > /dev/null || exit 1
read=$(ask GET "/get/gatemarks.zones?symbols=equity:SPY&from=$FROM")
echo "GET /get/gatemarks.zones over the week: ${read##*$'\n'}, $(( ${#read} - 4 )) bytes"

# The pane must count rects and circles; the page runs on the kernel's clock, as `shot.ts`'s does.
(cd "$ROOT/ui" && bun -e '
import { chromium } from "playwright-core";
const [base, token, pane, pin] = process.argv.slice(1);
const open = await (await fetch(`${base}/verb/ui/open`, { method: "POST", headers: { "x-taji-token": token, "content-type": "application/json" }, body: "{}" })).json();
const browser = await chromium.launch({ headless: true, args: ["--enable-gpu"] });
const sel = `[data-eid="pane"][data-pane-id="${pane}"]`;
const page = await browser.newPage({ viewport: { width: 1440, height: 900 } });
try {
  await page.clock.setFixedTime(new Date(pin));
  await page.goto(`${open.url}&view=desk`, { waitUntil: "domcontentloaded" });
  await page.waitForFunction((sel) => {
    const shapes = document.querySelector(sel)?.querySelector("canvas[data-layer-shapes]")?.getAttribute("data-layer-shapes") ?? "";
    return /:rects:[1-9]/.test(shapes) && /:circles:[1-9]/.test(shapes);
  }, sel, { timeout: 120000 });
  console.log("drawn:", await page.locator(`${sel} canvas[data-layer-shapes]`).first().getAttribute("data-layer-shapes"));
} catch {
  const shapes = await page.locator(`${sel} canvas[data-layer-shapes]`).first().getAttribute("data-layer-shapes", { timeout: 1000 }).catch(() => null);
  const legend = await page.locator(`${sel} .lg-fault, ${sel} [data-eid="pane.legend.plugin"]`).evaluateAll((els) => els.map((el) => (el.textContent ?? "") + " " + (el.getAttribute("data-tip") ?? el.getAttribute("aria-label") ?? ""))).catch(() => []);
  console.error(`the pane drew no rects and circles: shapes ${JSON.stringify(shapes)}, legend ${JSON.stringify(legend)}`);
  process.exitCode = 1;
} finally { await browser.close(); }
' "http://127.0.0.1:$PORT" "$TOKEN" "$PANE" "$PIN") || {
  curl -s "${auth[@]}" "localhost:$PORT/read/plugins/gatemarks/health" | jq -c '{state, faults: [.processes[]?.faults[]?], log: (.processes[0].log_tail // "" | .[-800:])}'
  exit 1
}

(cd "$ROOT/ui" && TAJI_WIRE=$PORT TAJI_STATE_DIR="$R/state" TAJI_BIN="$TAJI_BIN" bun walk/shot.ts "http://127.0.0.1:$PORT" "$TOKEN" "$OUT" "$PANE") || { echo "no shot"; exit 1; }
echo "shot $OUT"

# A mark naming a column the product does not serve is refused at the check, storing nothing.
BAD=$(printf '%s' "$TOML" | sed 's/y2 = "high"/y2 = "top"/')
[ "$BAD" != "$TOML" ] || { echo "the fixture's rect has no y2 = \"high\""; exit 1; }
out=$(ask POST /verb/plugins/gatemarks/check "$(jq -nc --argjson files "$(files "$BAD")" '{files: $files}')")
code=${out##*$'\n'}
reason=$(echo "${out%$'\n'*}" | jq -r '.reason // empty')
[ "$code" = 409 ] && [[ $reason == *'no column of product `gatemarks.zones`'* ]] || { echo "the check of y2 = \"top\" answered $code: ${out%$'\n'*}"; exit 1; }
echo "refused: $reason"
