#!/usr/bin/env bash
# The web UI's gate: the bundle builds, and a keyless headless kernel serves it
# the way a browser asks for it — the page tokenless, the traversals 404, the
# nonce bought once, `/ws/live` and `/ws/market` refusing a foreign Origin, and the same page off the binary's own embedded copy with no
# `TAJI_UI_DIR`; then the chart's speed budgets (`ui/mock/app/perf.ts`, which
# needs Chrome with a GPU engine). Every check runs; exit 1 if any failed (0 if none). Keyless and off the
# venue: static parquet and the sim row, on a throwaway state dir, store and Taji home.
#
# The bundle is embedded at compile time, so this builds the page and THEN
# `cargo build -p taji-open`: a stale binary carries a stale page.
set -u
ROOT=$(cd "$(dirname "$0")/../../../.." && pwd)
TARGET=${CARGO_TARGET_DIR:-$ROOT/target}
. "$ROOT/engine/crates/taji/scripts/boot.sh"
STATE=$(mktemp -d); LOG=$(mktemp -d)/taji.log
FAILED=0
say() { printf '\n== %s\n' "$*"; }
check() { # what expected actual
  if [ "$2" = "$3" ]; then printf 'PASS %s (%s)\n' "$1" "$3"
  else printf 'FAIL %s: expected %s, got %s\n' "$1" "$2" "$3"; FAILED=1; fi
}
cleanup() {
  [ -n "${TOKEN:-}" ] && curl -s -o /dev/null -H "x-taji-token: $TOKEN" \
    -X POST "localhost:$PORT/verb/ui/quit" 2>/dev/null
  wait ${PID:-} 2>/dev/null
  rm -rf "$STATE"
}
trap cleanup EXIT

# A keyless headless kernel (`taji_boot`), its port in PORT and its wire token
# in TOKEN. `TAJI_UI_DIR` is whatever the caller exported — unset for the
# embedded leg.
boot() {
  taji_boot "$STATE" "$LOG" env TAJI_SYMBOL=equity:AAPL TAJI_NO_UPDATE_CHECK=1 TAJI_NO_REPORT=1 \
    TAJI_STORE_DIR="$STATE/store" TAJI_HOME="$STATE/home" "$TARGET/debug/taji" || { echo "FAIL the kernel's wire never answered"; exit 1; }
}

quit() {
  curl -s -H "x-taji-token: $TOKEN" -X POST "localhost:$PORT/verb/ui/quit" --data-binary '{}'; echo
  TOKEN=""
  wait $PID 2>/dev/null
}

say "build the bundle"
(cd "$ROOT/ui" && npx --no-install vite build) || { echo "FAIL the bundle did not build"; exit 1; }
[ -f "$ROOT/ui/dist/index.html" ] || { echo "FAIL ui/dist/index.html is not there"; exit 1; }

say "build the binary the page is embedded in"
(cd "$ROOT" && cargo build -p taji-open) || { echo "FAIL taji did not build"; exit 1; }

say "boot headless, the page off $ROOT/ui/dist"
export TAJI_UI_DIR="$ROOT/ui/dist"
boot

code() { curl -s -o /dev/null -w '%{http_code}' "$@"; }
auth=(-H "x-taji-token: $TOKEN")

say "the page, tokenless"
check "GET /app/ status" 200 "$(code "localhost:$PORT/app/")"
check "GET /app/ type" "text/html;charset=utf-8" \
  "$(curl -s -o /dev/null -D - "localhost:$PORT/app/" | tr -d ' \r' | grep -i '^content-type:' | cut -d: -f2- | tr 'A-Z' 'a-z')"

say "nothing above the root"
check "GET /app/../Cargo.toml" 404 "$(curl -s -o /dev/null -w '%{http_code}' --path-as-is "localhost:$PORT/app/../Cargo.toml")"
check "GET /app/%2e%2e/x" 404 "$(curl -s -o /dev/null -w '%{http_code}' --path-as-is "localhost:$PORT/app/%2e%2e/x")"

say "ui/open answers a URL"
OPEN=$(curl -s "${auth[@]}" -X POST "localhost:$PORT/verb/ui/open" --data-binary '{}')
echo "$OPEN"
NONCE=$(printf '%s' "$OPEN" | sed -n 's/.*[?&]n=\([0-9a-f]*\).*/\1/p')
check "the URL carries a 32-byte nonce" 64 "${#NONCE}"
check "ui/open with gl" 1 "$(curl -s "${auth[@]}" -X POST "localhost:$PORT/verb/ui/open" \
  --data-binary '{"gl":true}' | grep -c 'gl=1')"
# The gl mint replaced the first nonce, so buy the token with the live one.
NONCE=$(curl -s "${auth[@]}" -X POST "localhost:$PORT/verb/ui/open" --data-binary '{}' \
  | sed -n 's/.*[?&]n=\([0-9a-f]*\).*/\1/p')

say "the nonce buys the page's token once"
BOUGHT=$(curl -s -w ' %{http_code}' -H "x-taji-nonce: $NONCE" -X POST "localhost:$PORT/app/token")
check "POST /app/token" 200 "${BOUGHT##* }"
PAGE=$(printf '%s' "${BOUGHT% *}" | sed -n 's/.*"token":"\([0-9a-f]*\)".*/\1/p')
check "the token is the page's, not the wire token" 64 "$([ "$PAGE" != "$TOKEN" ] && printf '%s' "$PAGE" | wc -c | tr -d ' ')"
check "the page's token reads" 200 "$(code -H "x-taji-token: $PAGE" "localhost:$PORT/")"
check "the page's token is refused ui/sheet" 403 "$(code -H "x-taji-token: $PAGE" -X POST "localhost:$PORT/verb/ui/sheet")"
check "the same nonce again" 401 "$(code -H "x-taji-nonce: $NONCE" -X POST "localhost:$PORT/app/token")"

upgrade() { # path origin
  curl -s -i -m 2 -H "Connection: Upgrade" -H "Upgrade: websocket" -H "Sec-WebSocket-Version: 13" \
    -H "Sec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==" -H "Origin: $2" "localhost:$PORT$1" \
    | head -1 | cut -d' ' -f2
}
for path in /ws/live /ws/market; do
  say "$path refuses a foreign Origin before any 101"
  check "a foreign Origin" 403 "$(upgrade "$path" http://evil.example)"
  check "the page's Origin" 101 "$(upgrade "$path" "http://127.0.0.1:$PORT")"
done

say "quit"
quit

say "the embedded bundle, no TAJI_UI_DIR"
unset TAJI_UI_DIR
boot
check "GET /app/ status" 200 "$(code "localhost:$PORT/app/")"
check "the embedded index is the built one" 0 \
  "$(curl -s "localhost:$PORT/app/" | cmp -s - "$ROOT/ui/dist/index.html"; echo $?)"
check "GET /app/../Cargo.toml" 404 \
  "$(curl -s -o /dev/null -w '%{http_code}' --path-as-is "localhost:$PORT/app/../Cargo.toml")"
check "ui/open off the embed" 200 \
  "$(code -H "x-taji-token: $TOKEN" -X POST "localhost:$PORT/verb/ui/open" --data-binary '{}')"
quit

say "the chart's speed budgets"
(cd "$ROOT/ui" && bun run mock/app/perf.ts "$(dirname "$LOG")/perf.json")
check "perf.ts FAIL count" 0 "$?"

printf '\n== %s\n' "$([ $FAILED -eq 0 ] && echo 'the web UI gate passed' || echo 'the web UI gate FAILED')"
exit $FAILED
