#!/usr/bin/env bash
# The frame gate: installed plugins' window halves, framed. Under a fresh `mktemp -d` outside the repo,
# `plugins/outsider` and `plugins/echo` are laid under `TAJI_PLUGINS`, each
# manifest followed by its `[ui]` tables from `ui/walk/frame/<id>/ui.toml` and
# its `ui/` sources beside it, with `bare`, a copy of `echo` holding no
# bundle. Before packing, `ui/walk/frame/listen.ts` opens the `contained` row's
# listeners and `echo/ui/probe.json` names them. Rows:
# `packs`: `bun run ui/pack.ts` packs outsider, echo and solo (a window half
# with no process: `TAJI_PLUGINS` refuses it, `installed` installs it) into a non-empty
# `ui/index.js`, and refuses greedy (it imports `@taji/plugin/window`),
# writing no `ui/index.js`;
# `rows`: `KERNEL` (default the workspace's debug `taji`, `cargo build -p
# taji-open`) boots headless on state, store and Taji home in that dir;
# `GET /read/plugins` has outsider and echo enabled with their `ui` keys, and
# `bare` refused with the sentence naming `ui/index.js` and its directory;
# `serves`: `GET /plugin/<id>/frame` of outsider and echo is 200 under the
# frame's policy, byte for byte, and `/plugin/echo/ui/../taji-plugin.toml`,
# `/plugin/echo/ui/plugin.tsx` and `/plugin/nobody/frame` are 404;
# `draws`, `tokens`, `tips`: on the second of two new desks (two, so the window opens
# on a desk and not the welcome) `add_pane {kind: "outsider.levels"}`, then
# `ui/walk/frame/draws.ts` in Taji's window: the pane's frame draws history
# rows of its product and then a live one, and each `--*` the frame's `:root`
# holds (the theme, `/app/frame/kit.css`) computes alike on the page, and a `data-tip` set on the first element under
# `#root` and hovered shows a visible `.tip` reading it, painted in `:root`'s `--tooltip`; its
# close quits Taji, which boots again on the same dirs;
# `csp`, `own`, `refused`: `ui/walk/frame/floor.ts` in Taji's window on that
# desk: the outsider's frame fails a fetch, a WebSocket and an image of the
# kernel's origin on its policy; echo's pane posts `echo/say` and shows its
# node; each probe button shows its refusal (`draft/place`, `outsider/ask`
# from echo and `link` scope, `quotes` grant, `echo/say` from the outsider
# scope) and echo's pane, opened again, still shows the `own` text; its close
# quits Taji, which boots again;
# `keys`: `ui/walk/frame/keys.ts` in Taji's window on that desk, with a
# recent search row of `index:$TOY` set: a click in the outsider's frame
# focuses its pane, ⌥↵ (which the pane prevents) maximizes it and restores the
# grid, and its `pickSymbol()`, its button above the levels table, answers the
# row picked in the host's search; its
# close quits Taji, which boots again;
# `trust`: `ui/walk/frame/trust.ts` in Taji's own window on that desk: at rest
# the title is `Taji` with a native bar (the bar unmeasured on Linux, where Electron's window bounds leave the frame
# out); `document.title` from the page or
# the frame does not change it and the frame cannot enter full screen;
# `#form=vault` lights `Taji is asking` once its view shows, moving focus
# between the page and the view toggles the title, clicking `.sheet-scrim`
# closes the view to `Taji`, and `#form=vault` again closes on Escape to
# `Taji`; its close quits Taji, which boots again;
# `item`: the chart given the symbol `crypto:TOY/USD` pinned to `pyfeed` for bars, `ui/walk/frame/item.ts` in Taji's
# window: a right-click on the chart shows echo's item `echo.mark` in the plot
# menu, and a click on it makes the node `echo` say the symbol (the item runs in
# echo's hidden home frame); its close quits Taji, which boots again;
# `written`: `ui/walk/frame/written/` written over the wire as `rank1` to `rank6`, each seated; on the item
# row's chart, `ui/walk/frame/written.ts` in Taji's window measures chart pan, typing in the symbol search and the
# ticket (its open and a quantity edit) on the desk as it is (A), then with six `taji.table` panes over their products
# (B), A and B taking turns three rounds each, each measure's p95 over B's rounds within the larger of 10% and 2 ms of
# its p95 over A's, and on Linux or an adapter with no `timestamp-query` (GitHub's macOS VMs) two display frames more (M8 Done 4); its close quits
# Taji, which boots again;
# `shader budget`: on the item row's chart (pyfeed's bars, the outsider's
# `outsider.levels` rows, a ladder each UTC midnight and live) with
# `outsider.heavy` bound (a custom builder's eight full-view rects under a
# loop-free shader near the 2,000-expression cap,
# `ui/walk/frame/outsider/ui/heavy.*`), `ui/walk/frame/heavy.ts` in
# Taji's window pans a pixel a frame until that layer's legend row shows `!`
# naming `budget` (60 s at most), then sees it draw its renderer colour and no
# other row's `!`: the shader is off in that window alone, nothing posted to the
# kernel (on Linux Taji's window draws on WebGL2, where no shader runs: the budget's rows SKIP); its close quits Taji,
# which boots again;
# `contained`: `ui/walk/frame/contained.ts`, plain Chromium heard and Taji's
# window (`window/dist`, `pnpm --filter @taji/window build`) heard by no
# listener, then the window quits Taji;
# `installed`: `KERNEL` boots again on fresh dirs with no `TAJI_PLUGINS`,
# `echo` (laid again, no probe) and `solo` packed into a registry under a
# throwaway key, two new desks; `ui/walk/frame/installed.ts` in Taji's window
# installs `echo` on a `sheet` token and its pane, added to the desk, mounts
# with no relaunch, disables it and its frame unmounts, installs `solo` and its `solo.hello` pane
# draws its row, then its `solo.chart` pane's `Chart` states at least three rects, shows a figure
# in its tooltip and picks on Enter, and `GET /read/ui/capture?pane=<id>` answers a PNG holding
# the tiles' colours, kept at `$OUT/chart-capture.png`; the window quits Taji.
# Builds `echo`, the outsider and `@taji/window`; caller must build `@taji/ui` (before `taji-open`) and `taji-open`. The temp dir is
# removed on exit. Exit code = FAIL count.
ROOT=$(cd "$(dirname "$0")/../../../.." && pwd)
. "$ROOT/engine/crates/taji/scripts/boot.sh"
TARGET=${CARGO_TARGET_DIR:-$ROOT/target}
KERNEL=${KERNEL:-$TARGET/debug/taji}
FIXTURES=$ROOT/ui/walk/frame
PY=$ROOT/.python/python

FAILED=0
N=0
check() { # <ok?> <what>
  N=$((N + 1))
  if [ "$1" = 0 ]; then printf '%2d PASS  %s\n' "$N" "$2"
  else printf '%2d FAIL  %s\n' "$N" "$2"; FAILED=$((FAILED + 1)); fi
}
skip() { printf '   SKIP  %s\n' "$1"; }
# verdicts <log> <script>: each `PASS|FAIL|SKIP  <words>` line of a walk script as a row; none at all is a FAIL.
verdicts() {
  while IFS= read -r said; do
    case "$said" in
      "PASS  "*) check 0 "${said#PASS  }" ;;
      "FAIL  "*) check 1 "${said#FAIL  }" ;;
      "SKIP  "*) skip "${said#SKIP  }" ;;
      *) echo "    $said" ;;
    esac
  done < "$1"
  grep -q '^\(PASS\|FAIL\)  ' "$1" || check 1 "$2 said no verdict: $(tail -1 "$1")"
}
say() { printf '\n== %s\n' "$*"; }
verdict() { echo; echo "VERDICT: $([ "$FAILED" = 0 ] && echo PASS || echo "FAIL ($FAILED)")"; exit "$FAILED"; }
PID=""; TOKEN=""; LISTEN=""
quit() {
  [ -n "$TOKEN" ] && curl -s -o /dev/null -H "x-taji-token: $TOKEN" -X POST "localhost:$PORT/verb/ui/quit" -d '{}'
  [ -n "$PID" ] && wait "$PID" 2>/dev/null
  PID=""; TOKEN=""
  return 0
}
stop() {
  [ -n "$LISTEN" ] && kill "$LISTEN" 2>/dev/null && wait "$LISTEN" 2>/dev/null
  LISTEN=""
  quit
}

OUT=$(mktemp -d "${TMPDIR:-/tmp}/frame.XXXXXX")
trap 'stop; rm -rf "$OUT"' EXIT
STATE=$OUT/state; STORE=$OUT/store; HOME_DIR=$OUT/home; PLUGINS=$OUT/plugins
mkdir -p "$STATE" "$STORE" "$HOME_DIR/skills" "$PLUGINS"
export TAJI_NO_UPDATE_CHECK=1 TAJI_NO_REPORT=1 TAJI_STATE_DIR=$STATE TAJI_STORE_DIR=$STORE
export TAJI_HOME=$HOME_DIR TAJI_PLUGINS=$PLUGINS
export RUST_LOG=${RUST_LOG:-info,taji=info}

say "build: echo, the outsider and @taji/window"
case "$OUT/" in "$ROOT"/*) false ;; *) true ;; esac
check $? "the temp dir $OUT is outside $ROOT"
[ "$FAILED" = 0 ] || verdict
(cd "$ROOT" && cargo build -p echo) > "$OUT/build-echo.log" 2>&1
check $? "cargo build -p echo: $(tail -1 "$OUT/build-echo.log")"
CARGO_TARGET_DIR=$TARGET cargo build --offline --manifest-path "$ROOT/plugins/outsider/Cargo.toml" > "$OUT/build-outsider.log" 2>&1
check $? "cargo build plugins/outsider: $(tail -1 "$OUT/build-outsider.log")"
(cd "$ROOT/window" && bun run build) > "$OUT/build-window.log" 2>&1
check $? "build @taji/window: $(tail -1 "$OUT/build-window.log")"

say "packs"
# lay <id> <dir>: plugins/<id>'s manifest and its [ui] tables, its binary and its window half's sources, in <dir>.
lay() {
  mkdir -p "$2/ui" \
    && cat "$ROOT/plugins/$1/taji-plugin.toml" "$FIXTURES/$1/ui.toml" > "$2/taji-plugin.toml" \
    && cp "$TARGET/debug/$1" "$2/" \
    && cp "$FIXTURES/$1/ui/"* "$2/ui/"
}
bun "$FIXTURES/listen.ts" > "$OUT/listen.json" 2> "$OUT/listen.log" &
LISTEN=$!
for _ in $(seq 1 50); do [ -s "$OUT/listen.json" ] && break; sleep 0.1; done
mkdir -p "$PLUGINS/echo/ui" && "$PY" - "$OUT/listen.json" "$PLUGINS/echo/ui/probe.json" <<'PY'
import json, secrets, sys
ready = json.load(open(sys.argv[1]))
names = [f"{secrets.token_hex(6)}.taji-probe.invalid" for _ in range(2)]
json.dump({"udp": ready["udp"], "tcp": ready["tcp"], "names": names}, open(sys.argv[2], "w"))
PY
check $? "the contained row's listeners are open and echo's probe.json names them"
pack() { (cd "$ROOT" && bun run ui/pack.ts "$1") > "$OUT/pack-$(basename "$1").log" 2>&1; }
for id in outsider echo; do
  lay "$id" "$PLUGINS/$id" && pack "$PLUGINS/$id" && [ -s "$PLUGINS/$id/ui/index.js" ]
  check $? "$id packs: $(wc -c < "$PLUGINS/$id/ui/index.js" 2>/dev/null | tr -d ' ') bytes of ui/index.js $(tail -1 "$OUT/pack-$id.log")"
done
cp "$ROOT/plugins/outsider/rows.json" "$PLUGINS/outsider/"
cp -R "$FIXTURES/solo" "$OUT/solo" && pack "$OUT/solo" && [ -s "$OUT/solo/ui/index.js" ]
check $? "solo packs: $(wc -c < "$OUT/solo/ui/index.js" 2>/dev/null | tr -d ' ') bytes of ui/index.js $(tail -1 "$OUT/pack-solo.log")"
cp -R "$FIXTURES/greedy" "$OUT/greedy"
! pack "$OUT/greedy" && [ ! -e "$OUT/greedy/ui/index.js" ] && grep -q '@taji/plugin/window' "$OUT/pack-greedy.log"
check $? "greedy does not pack: its import of @taji/plugin/window is refused, no ui/index.js"
mkdir -p "$PLUGINS/bare" \
  && sed 's/"echo/"bare/g; s/^run = \["bare"\]$/run = ["echo"]/' "$PLUGINS/echo/taji-plugin.toml" > "$PLUGINS/bare/taji-plugin.toml" \
  && cp "$TARGET/debug/echo" "$PLUGINS/bare/"
check $? "bare: a copy of echo with no bundle"
cp -R "$ROOT/plugins/pyfeed" "$PLUGINS/pyfeed"; check $? "pyfeed: the chart's bars for the item row"

say "rows"
taji_boot "$STATE" "$OUT/boot.log" "$KERNEL"
[ -n "$TOKEN" ]; check $? "the kernel answers on its port"
[ -n "$TOKEN" ] || verdict
curl -s -H "x-taji-token: $TOKEN" "localhost:$PORT/read/plugins" > "$OUT/plugins.json"
# row <id> <want>: the row's enabled, reason and ui as one JSON line, held to <want>.
row() {
  "$PY" - "$OUT/plugins.json" "$1" "$2" <<'PY'
import json, sys
rows, id, want = sys.argv[1:]
got = next(({k: r.get(k) for k in ("enabled", "reason", "ui")} for r in json.load(open(rows)) if r["id"] == id), None)
print(json.dumps(got))
sys.exit(got != json.loads(want))
PY
}
said=$(row outsider '{"enabled": true, "reason": null, "ui": {"frame": "/plugin/outsider/frame", "name": "Outsider",
  "panes": [{"kind": "outsider.levels", "label": "Levels", "icon": null, "props": null, "readiness": []}], "items": [], "reads": ["outsider.levels"], "trades": false}}')
check $? "outsider: enabled, with its ui: $said"
said=$(row echo '{"enabled": true, "reason": null, "ui": {"frame": "/plugin/echo/frame", "name": "Echo",
  "panes": [{"kind": "echo.say", "label": "Echo", "icon": null, "props": null, "readiness": []}],
  "items": [{"slot": "chart.menu@1", "id": "echo.mark", "label": "Echo: say symbol", "order": 10}], "reads": [], "trades": false}}')
check $? "echo: enabled, with its ui: $said"
BARE=$(cd "$PLUGINS/bare" && pwd -P)
said=$(row bare "{\"enabled\": false, \"reason\": \"its [ui] is declared and ui/index.js is missing: bun run ui/pack.ts $BARE\", \"ui\": null}")
check $? "bare: refused, no ui: $said"

say "serves"
O=http://127.0.0.1:$PORT
for id in outsider echo; do
  code=$(curl -s -D "$OUT/head-$id" -o /dev/null -w '%{http_code}' "localhost:$PORT/plugin/$id/frame")
  want="Content-Security-Policy: sandbox allow-scripts; default-src 'none'; script-src $O/plugin/$id/ui/index.js; style-src $O/app/frame/kit.css $O/plugin/$id/ui/index.css 'unsafe-inline'; img-src $O/plugin/$id/ui/ $O/plugin/$id/mark $O/app/logo/ data: blob:; font-src data:; connect-src 'none'; form-action 'none'; base-uri 'none'; frame-ancestors $O"
  [ "$code" = 200 ] && tr -d '\r' < "$OUT/head-$id" | grep -qxF "$want"
  check $? "/plugin/$id/frame: $code under the frame's policy"
done
for path in /plugin/echo/ui/../taji-plugin.toml /plugin/echo/ui/plugin.tsx /plugin/nobody/frame; do
  code=$(curl -s --path-as-is -o /dev/null -w '%{http_code}' "localhost:$PORT$path")
  [ "$code" = 404 ]; check $? "$path: $code"
done

say "draws, tokens, tips"
post() { curl -s -o "$OUT/$1.json" -w '%{http_code}' -H "x-taji-token: $TOKEN" -H 'content-type: application/json' -X POST "localhost:$PORT/verb/$2" --data-binary "$3"; }
post desk-one desks/new '{"name": "One"}' > /dev/null
post desk desks/new '{"name": "Frame"}' > /dev/null
DESK=$("$PY" -c 'import json, sys; print(json.load(open(sys.argv[1]))["desk"])' "$OUT/desk.json" 2>/dev/null)
curl -s -H "x-taji-token: $TOKEN" "localhost:$PORT/read/desk/$DESK/layout" > "$OUT/layout.json"
CHART=$("$PY" -c 'import json, sys; print(json.load(open(sys.argv[1]))["panes"][0]["paneId"])' "$OUT/layout.json" 2>/dev/null)
code=$(post add desk/$DESK/layout/add_pane "{\"anchor_pane_id\": ${CHART:-1}, \"position\": \"right\", \"kind\": \"outsider.levels\"}")
[ "$code" = 200 ]; check $? "a new desk's add_pane {kind: \"outsider.levels\"}: $code"
(cd "$ROOT/ui" && TAJI_WIRE=$PORT TAJI_BIN=$KERNEL bun walk/frame/draws.ts "http://127.0.0.1:$PORT") > "$OUT/draws.log" 2>&1
verdicts "$OUT/draws.log" draws.ts
quit
taji_boot "$STATE" "$OUT/boot-again.log" "$KERNEL"
[ -n "$TOKEN" ]; check $? "the kernel answers again after the window quit it"
[ -n "$TOKEN" ] || verdict

say "csp, own, refused"
(cd "$ROOT/ui" && TAJI_WIRE=$PORT TAJI_BIN=$KERNEL bun walk/frame/floor.ts "http://127.0.0.1:$PORT" "said by the frame gate") > "$OUT/floor.log" 2>&1
verdicts "$OUT/floor.log" floor.ts
quit
taji_boot "$STATE" "$OUT/boot-floor.log" "$KERNEL"
[ -n "$TOKEN" ]; check $? "the kernel answers again after the window quit it"
[ -n "$TOKEN" ] || verdict

say "keys"
RECENT='{"key": "taji.search.recent", "value": [{"symbol": "$TOY", "item": "index:$TOY", "name": "Toy", "cls": "index", "provider": "outsider"}]}'
code=$(post recent ui/settings/set "$RECENT")
[ "$code" = 200 ]; check $? "a recent search row of index:\$TOY set: $code"
(cd "$ROOT/ui" && TAJI_WIRE=$PORT TAJI_BIN=$KERNEL bun walk/frame/keys.ts "http://127.0.0.1:$PORT" 'index:$TOY') > "$OUT/keys.log" 2>&1
verdicts "$OUT/keys.log" keys.ts
quit
taji_boot "$STATE" "$OUT/boot-keys.log" "$KERNEL"
[ -n "$TOKEN" ]; check $? "the kernel answers again after the window quit it"
[ -n "$TOKEN" ] || verdict

say "trust"
(cd "$ROOT/ui" && TAJI_WIRE=$PORT TAJI_BIN=$KERNEL bun walk/frame/trust.ts "http://127.0.0.1:$PORT") > "$OUT/trust.log" 2>&1
verdicts "$OUT/trust.log" trust.ts
quit
taji_boot "$STATE" "$OUT/boot-trust.log" "$KERNEL"
[ -n "$TOKEN" ]; check $? "the kernel answers again after the window quit it"
[ -n "$TOKEN" ] || verdict

say "item"
code=$(post symbol "desk/$DESK/chart/${CHART:-1}/set_symbol" '{"symbol": "crypto:TOY/USD"}')
[ "$code" = 200 ]; check $? "the chart's symbol set to crypto:TOY/USD: $code"
code=$(post pin "desk/$DESK/chart/set_provider" "{\"pane_id\": ${CHART:-1}, \"provider\": \"pyfeed\"}")
[ "$code" = 200 ]; check $? "the chart pinned to pyfeed: $code"
(cd "$ROOT/ui" && TAJI_WIRE=$PORT TAJI_BIN=$KERNEL GATE_TOKEN=$TOKEN bun walk/frame/item.ts "http://127.0.0.1:$PORT" 'TOY/USD') > "$OUT/item.log" 2>&1
verdicts "$OUT/item.log" item.ts
quit
taji_boot "$STATE" "$OUT/boot-item.log" "$KERNEL"
[ -n "$TOKEN" ]; check $? "the kernel answers again after the window quit it"
[ -n "$TOKEN" ] || verdict

say "written"
for n in 1 2 3 4 5 6; do
  "$PY" - "$FIXTURES/written" "rank$n" > "$OUT/write-$n.json" <<'PY'
import json, pathlib, sys
at, id = pathlib.Path(sys.argv[1]), sys.argv[2]
files = [{"path": f, "text": (at / f).read_text().replace("rank", id)} for f in ("main.py", "taji-plugin.toml")]
print(json.dumps({"base": None, "files": files, "note": "the frame gate's written row"}))
PY
  code=$(post "wrote-$n" "plugins/rank$n/write" "$(cat "$OUT/write-$n.json")")
  [ "$code" = 200 ] && grep -q '"seated":1' "$OUT/wrote-$n.json"
  check $? "rank$n written and seated: $code $(head -c 120 "$OUT/wrote-$n.json")"
done
(cd "$ROOT/ui" && TAJI_WIRE=$PORT TAJI_BIN=$KERNEL GATE_TOKEN=$TOKEN bun walk/frame/written.ts "http://127.0.0.1:$PORT" "$DESK") > "$OUT/written.log" 2>&1
verdicts "$OUT/written.log" written.ts
quit
taji_boot "$STATE" "$OUT/boot-written.log" "$KERNEL"
[ -n "$TOKEN" ]; check $? "the kernel answers again after the window quit it"
[ -n "$TOKEN" ] || verdict

say "shader budget"
code=$(post heavy "desk/$DESK/chart/${CHART:-1}/add_indicator" "{\"pane_id\": ${CHART:-1}, \"definition\": \"outsider.heavy\", \"params\": {}}")
[ "$code" = 200 ]; check $? "outsider.heavy bound on the chart: $code $(head -c 200 "$OUT/heavy.json")"
(cd "$ROOT/ui" && TAJI_WIRE=$PORT TAJI_BIN=$KERNEL bun walk/frame/heavy.ts "http://127.0.0.1:$PORT") > "$OUT/heavy.log" 2>&1
verdicts "$OUT/heavy.log" heavy.ts
quit
taji_boot "$STATE" "$OUT/boot-heavy.log" "$KERNEL"
[ -n "$TOKEN" ]; check $? "the kernel answers again after the window quit it"
[ -n "$TOKEN" ] || verdict

say "contained"
(cd "$ROOT/ui" && TAJI_WIRE=$PORT TAJI_BIN=$KERNEL bun walk/frame/contained.ts "http://127.0.0.1:$PORT" \
  "$PLUGINS/echo/ui/probe.json" "$OUT/listen.json" "$OUT") > "$OUT/contained.log" 2>&1
verdicts "$OUT/contained.log" contained.ts

say "installed"
quit
# Fresh dirs and no TAJI_PLUGINS: echo and solo come only from the gate's registry.
unset TAJI_PLUGINS
INSTALLED=$OUT/installed; STATE=$INSTALLED/state; REG=$INSTALLED/registry
mkdir -p "$STATE" "$INSTALLED/store" "$INSTALLED/tajihome/skills" "$REG"
export TAJI_STATE_DIR=$STATE TAJI_STORE_DIR=$INSTALLED/store TAJI_HOME=$INSTALLED/tajihome
TAJI_REGISTRY_KEY=$("$KERNEL" registry keygen "$INSTALLED/registry.key") && export TAJI_REGISTRY_KEY \
  && lay echo "$INSTALLED/echo" && pack "$INSTALLED/echo" \
  && "$KERNEL" registry pack --registry "$REG" --key "$INSTALLED/registry.key" --publisher Gate "$INSTALLED/echo" "$OUT/solo" > "$OUT/registry.log" 2>&1
check $? "echo and solo packed into the gate's registry: $(tr '\n' ';' < "$OUT/registry.log")"
printf '{"taji.plugins.registry":"file://%s"}' "$REG" > "$STATE/settings.json"
taji_boot "$STATE" "$OUT/boot-installed.log" "$KERNEL"
[ -n "$TOKEN" ]; check $? "the kernel answers with no TAJI_PLUGINS"
[ -n "$TOKEN" ] || verdict
# The sheet token as plugin_install_gate.sh buys it.
NONCE=$(curl -s -H "x-taji-token: $TOKEN" -X POST "localhost:$PORT/verb/ui/sheet" --data-binary '{}' | sed -n 's/.*[?&]n=\([0-9a-f]*\).*/\1/p')
SHEET=$(curl -s -H "x-taji-nonce: $NONCE" -X POST "localhost:$PORT/app/token" | sed -n 's/.*"token":"\([0-9a-f]*\)".*/\1/p')
[ "${#SHEET}" = 64 ]; check $? "a sheet token bought"
post desk-one desks/new '{"name": "One"}' > /dev/null
post desk desks/new '{"name": "Installed"}' > /dev/null
DESK=$("$PY" -c 'import json, sys; print(json.load(open(sys.argv[1]))["desk"])' "$OUT/desk.json" 2>/dev/null)
curl -s -H "x-taji-token: $TOKEN" "localhost:$PORT/read/desk/$DESK/layout" > "$OUT/layout.json"
CHART=$("$PY" -c 'import json, sys; print(json.load(open(sys.argv[1]))["panes"][0]["paneId"])' "$OUT/layout.json" 2>/dev/null)
(cd "$ROOT/ui" && TAJI_WIRE=$PORT TAJI_BIN=$KERNEL GATE_TOKEN=$TOKEN GATE_SHEET=$SHEET bun walk/frame/installed.ts "http://127.0.0.1:$PORT" "$DESK" "${CHART:-1}" "$OUT") > "$OUT/installed.log" 2>&1
verdicts "$OUT/installed.log" installed.ts

stop
verdict
