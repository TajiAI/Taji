#!/usr/bin/env bash
# The flow store's limits (`docs/architecture/data.md`, its limits table), measured: `flow_measure.sh`. It builds the kernel
# and `plugins/taji-orderflow` in release (`nice -n 10`, under `$CARGO_TARGET_DIR`, default `target`), then boots two
# headless release kernels side by side on new `mktemp -d` state, store and home (never the person's): one taping
# `crypto:BTC/USD` (`recorder_tape`), one not. Each is fed Coinbase's whole book keyless (every other crypto source off)
# and holds one `/ws/market` `depth` reader at 10 levels, so both carry the same book over the same hour. After
# `$WARM_S` (default 120) it measures `$MEASURE_S` (default 3600) and prints one line per limit with PASS or FAIL:
#   Disk  the taped kernel's `flow.db` (and its WAL) growth over the span × 86400/`MEASURE_S`, at most 1.0 GB a day;
#   CPU   the taped kernel's CPU time over the span less the untaped one's, at most 10% of one core;
#   Zoom  a one-day and a one-hour view, 200 levels a side, ending at the last sealed minute, read as the window reads
#         them: price rows of about two pixels, ~400 rows over a day's ~$2,000 and an hour's ~$400. `get/depth?tape=`
#         (`60s` with `ticks=500`, `5s`, the window's hour width, with `ticks=100`, on BTC's 1-cent grid) at most 1 s; the heatmap's
#         `get/taji-orderflow.depth` at the window's step (`every=120&row=5`, `every=5&row=1`, with `span_ms=1000` as
#         the window names it) at most 3 s; each timed three times, every time inside the limit to pass. The raw hour
#         at one-cent rows (`tape=1s`, no `ticks`), an agent's read, is printed as REPORTED and counts no FAIL.
# The rows it does not measure (a 10-level book, retention, crash, restart) are printed as the tests that hold them.
# Exit code = FAIL count. It stops the kernels it started by PID, never `taji quit`; `$R` (printed) keeps the logs.
#
# It needs `cargo`, `curl`, `jq`, `python3` and the network, no key.
set -u
ROOT=$(cd "$(dirname "$0")/../../../.." && { pwd -W 2>/dev/null || pwd; })
SCRIPTS=$ROOT/engine/crates/taji/scripts
TARGET=${CARGO_TARGET_DIR:-$ROOT/target}
WARM_S=${WARM_S:-120}
MEASURE_S=${MEASURE_S:-3600}
SYMBOL=crypto:BTC/USD
source "$SCRIPTS/boot.sh"

(cd "$ROOT" && CARGO_TARGET_DIR=$TARGET nice -n 10 cargo build --locked --release -p taji-open) || { echo "the kernel did not build"; exit 1; }
(cd "$ROOT/plugins/taji-orderflow" && CARGO_TARGET_DIR=$TARGET nice -n 10 cargo build --locked --release) || { echo "taji-orderflow did not build"; exit 1; }
KERNEL=$TARGET/release/taji

R=$(mktemp -d "${TMPDIR:-/tmp}/flow_measure.XXXXXX")
echo "logs in $R"
PIDS=()
trap 'for p in ${PIDS[@]+"${PIDS[@]}"}; do kill "$p" 2> /dev/null; done; wait 2> /dev/null' EXIT

# boot <name> <settings JSON>: a kernel under $R/<name> with order flow laid as a packaged build lays it; sets <name>_PORT, <name>_TOKEN, <name>_PID.
boot() {
  local d=$R/$1
  mkdir -p "$d/state" "$d/store" "$d/home" "$d/user" "$d/plugins/taji-orderflow"
  (cd "$ROOT/plugins/taji-orderflow" && cp -R taji-plugin.toml SKILL.md indicators ui "$TARGET/release/taji-orderflow" "$d/plugins/taji-orderflow/")
  echo "$2" > "$d/state/settings.json"
  taji_boot "$d/state" "$d/boot.log" nice -n 10 env HOME="$d/user" USERPROFILE="$d/user" TAJI_STORE_DIR="$d/store" TAJI_HOME="$d/home" \
    TAJI_PLUGINS="$d/plugins" TAJI_NO_UPDATE_CHECK=1 TAJI_NO_REPORT=1 "$KERNEL" || exit 1
  PIDS+=("$PID")
  printf -v "$1_PORT" %s "$PORT"
  printf -v "$1_TOKEN" %s "$TOKEN"
  printf -v "$1_PID" %s "$PID"
}

# read_book <port> <token> <log>: the 10-level depth reader, reconnecting until killed; each status and error line to <log>.
read_book() {
  python3 -u - "$SCRIPTS" "$SYMBOL" "$@" <<'EOF' &
import json, sys, time
sys.path.insert(0, sys.argv[1])
import wslive
symbol, port, token, log = sys.argv[2], int(sys.argv[3]), sys.argv[4], open(sys.argv[5], "a")
frames = 0
while True:
    try:
        sock = wslive.open(port, token, "/ws/market")
        wslive.send(sock, json.dumps({"type": "stream", "id": "b", "product": "depth", "symbols": [symbol], "levels": 10}))
        for header in wslive.frames(sock, float("inf")):
            if header.get("type") == "rows":
                frames += 1
            else:
                print(json.dumps(header), file=log, flush=True)
        print(json.dumps({"closed": frames}), file=log, flush=True)
    except Exception as e:
        print(json.dumps({"error": str(e), "frames": frames}), file=log, flush=True)
    time.sleep(1)
EOF
  PIDS+=("$!")
}

# cpu <pid>: its CPU seconds, off `ps`'s [[dd-]hh:]mm:ss.ss.
cpu() {
  ps -o time= -p "$1" | awk '{ n = split($1, a, /[-:]/); split("1 60 3600 86400", m, " "); for (i = n; i >= 1; i--) s += a[i] * m[n - i + 1]; printf "%.2f\n", s }'
}

flow_bytes() { cat "$R/taped/store/flow.db" "$R/taped/store/flow.db-wal" 2> /dev/null | wc -c | tr -d ' '; }

OFF='"data.yahoo": false, "data.edgar": false, "data.cboe-daily": false, "data.ssga": false, "data.kraken": false, "data.bitstamp": false'
boot taped "{$OFF, \"recorder_tape\": [\"$SYMBOL\"]}"
boot bare "{$OFF}"
read_book "$taped_PORT" "$taped_TOKEN" "$R/taped/reader.log"
read_book "$bare_PORT" "$bare_TOKEN" "$R/bare/reader.log"

echo "warming ${WARM_S}s, then measuring ${MEASURE_S}s from $(date -u +%H:%MZ)"
sleep "$WARM_S"
for k in taped bare; do kill -0 "$(eval echo \$${k}_PID)" 2> /dev/null || { echo "the $k kernel died: $R/$k/state/taji.log"; exit 1; }; done
start=$(date +%s)
cpu_taped0=$(cpu "$taped_PID")
cpu_bare0=$(cpu "$bare_PID")
disk0=$(flow_bytes)
sleep "$MEASURE_S"
elapsed=$(($(date +%s) - start))
cpu_taped1=$(cpu "$taped_PID")
cpu_bare1=$(cpu "$bare_PID")
disk1=$(flow_bytes)
kill "$bare_PID" 2> /dev/null

FAILS=0
# verdict <1 or 0>: sets V, counting a FAIL.
verdict() { if [ "$1" = 1 ]; then V=PASS; else V=FAIL; FAILS=$((FAILS + 1)); fi; }
auth=(-H "x-taji-token: $taped_TOKEN")
ended=$(date -u +%H:%MZ)
echo
echo "== crypto:BTC/USD on Coinbase, release, ${elapsed}s measured, ending $ended"
for k in taped bare; do
  echo "$k reader: $(grep -c '"liveness": "live"' "$R/$k/reader.log") live statuses, $(grep -cE '"error": ["{]' "$R/$k/reader.log") errors, providers $(grep -o '"provider": "[a-z-]*"' "$R/$k/reader.log" | sort -u | tr '\n' ' ')"
done
recorder=$(curl -s "${auth[@]}" "localhost:$taped_PORT/read/recorder")
echo "recorder: $(echo "$recorder" | jq -c '{flow_bytes, depth: [.rows[] | select(.product == "depth")]}')"

day=$(awk -v b=$((disk1 - disk0)) -v s="$elapsed" 'BEGIN { printf "%.3f", b * 86400 / s / 1e9 }')
verdict "$(awk -v d="$day" 'BEGIN { print (d > 0 && d <= 1.0) }')"
echo "Disk       $V  $(((disk1 - disk0) / 1000)) kB in ${elapsed}s, ${day} GB a symbol-day (limit 1.0 GB)"
added=$(awk -v t=$(awk -v a="$cpu_taped0" -v b="$cpu_taped1" 'BEGIN { print b - a }') -v u=$(awk -v a="$cpu_bare0" -v b="$cpu_bare1" 'BEGIN { print b - a }') -v s="$elapsed" \
  'BEGIN { printf "%.1f %.1f %.1f", 100 * t / s, 100 * u / s, 100 * (t - u) / s }')
read -r taped_pct bare_pct added_pct <<< "$added"
verdict "$(awk -v a="$added_pct" 'BEGIN { print (a <= 10) }')"
echo "CPU        $V  taped ${taped_pct}%, untaped ${bare_pct}% of a core: ${added_pct}% added (limit 10%)"

to=$(( ($(date +%s) / 60 - 1) * 60 ))
# zoom <label> <limit s, or - for none> <path>: three timed reads; each must answer 200 within the limit. A refusal's body is printed.
zoom() {
  local label=$1 limit=$2 path=$3 times="" ok=1 out code t bytes refused=""
  for _ in 1 2 3; do
    out=$(curl -s -o "$R/zoom.body" -w '%{http_code} %{time_total} %{size_download}' "${auth[@]}" "localhost:$taped_PORT$path")
    read -r code t bytes <<< "$out"
    times="$times $(printf %.2f "${t:-0}")s"
    [ "$code" = 200 ] && awk -v t="$t" -v l="$limit" 'BEGIN { exit !(t <= l) }' || ok=0
    [ "$code" = 200 ] || { times="$times(HTTP ${code:-none})"; refused=$(head -c 300 "$R/zoom.body"); }
  done
  if [ "$limit" = - ]; then V=REPORTED limit="no limit"; else verdict "$ok"; limit="limit $limit s"; fi
  echo "$label $V ${times# } ($limit; $((${bytes:-0} / 1000)) kB)"
  [ -z "$refused" ] || echo "  last refusal: $refused"
}
q="symbols=$SYMBOL&to=$to"
zoom "Zoom day   get/depth            " 1 "/get/depth?$q&from=$((to - 86400))&tape=60s&levels=200&ticks=500"
zoom "Zoom hour  get/depth            " 1 "/get/depth?$q&from=$((to - 3600))&tape=5s&levels=200&ticks=100"
zoom "Zoom day   taji-orderflow.depth " 3 "/get/taji-orderflow.depth?$q&from=$((to - 86400))&every=120&span_ms=1000&row=5"
zoom "Zoom hour  taji-orderflow.depth " 3 "/get/taji-orderflow.depth?$q&from=$((to - 3600))&every=5&span_ms=1000&row=1"
zoom "Raw hour   get/depth, 1-cent rows" - "/get/depth?$q&from=$((to - 3600))&tape=1s&levels=200"
echo "Not measured here: a 10-level book (no keyless one); Retention (prune_cuts_on_a_utc_day_keeps_bought_rows_then_fits_the_cap), Crash (heavy_a_killed_writer_loses_only_its_open_minute), Restart (a_store_of_an_older_schema_keeps_every_flow_segment)"
echo "FAIL count: $FAILS"
exit "$FAILS"
