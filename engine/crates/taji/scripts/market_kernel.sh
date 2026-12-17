#!/usr/bin/env bash
# A keyless headless kernel with a MOVING two-sided quote, in one command: `plugins/samplefeed`'s made-up SPY and QQQ
# (a quote pushed each second, bid/ask 0.01 either side of the last closed minute's close) on a clock pinned to the
# most recent weekday's 19:30Z, an open session in New York, and running from there. Yahoo streams no quotes keyless,
# so this is the way to see ticks without a key. Prints one line, to eval or read:
#   TAJI_STATE_DIR=<dir> PORT=<n> TOKEN_FILE=<dir>/wire-token PID=<n>
# never the token. Read it with `x-taji-token: $(cat $TOKEN_FILE)` (`docs/reference/wire.md`). Stop it by PID, `kill $PID`;
# never `taji quit` without that TAJI_STATE_DIR. The state, store, home, the kernel's HOME and log sit in a new `mktemp -d`, deleted by hand.
#
# It does NOT build the kernel: `$KERNEL` (default `$CARGO_TARGET_DIR/debug/taji`, else `target/debug/taji`, from
# `cargo build -p taji-open`) as it stands is what runs. It needs the checkout's Python (`make setup` lays `.python`;
# `TAJI_PYTHON` names another). `TAJI_UI_DIR`, when set (`ui/dist`), lets a browser open the page on PORT.
# Non-zero, with the kernel's log, when it does not come up.
set -u
ROOT=$(cd "$(dirname "$0")/../../../.." && { pwd -W 2>/dev/null || pwd; })
KERNEL=${KERNEL:-${CARGO_TARGET_DIR:-$ROOT/target}/debug/taji}
TAJI_PYTHON=${TAJI_PYTHON:-$ROOT/.python}
source "$ROOT/engine/crates/taji/scripts/boot.sh"
[ -x "$KERNEL" ] || { echo "no kernel at $KERNEL: cargo build -p taji-open" >&2; exit 1; }
[ -e "$TAJI_PYTHON" ] || { echo "no Python at $TAJI_PYTHON: make setup" >&2; exit 1; }

# The latest weekday 19:30Z not after now.
pin=$(date -u +%Y-%m-%d)
[ "$(date -u +%H%M)" -ge 1930 ] || pin=$(date -u -d "$pin -1 day" +%Y-%m-%d 2>/dev/null || date -u -j -v-1d -f %Y-%m-%d "$pin" +%Y-%m-%d)
while [ "$(date -u -d "$pin" +%u 2>/dev/null || date -u -j -f %Y-%m-%d "$pin" +%u)" -gt 5 ]; do
  pin=$(date -u -d "$pin -1 day" +%Y-%m-%d 2>/dev/null || date -u -j -v-1d -f %Y-%m-%d "$pin" +%Y-%m-%d)
done

R=$(mktemp -d "${TMPDIR:-/tmp}/market_kernel.XXXXXX")
mkdir -p "$R/plugins/samplefeed" "$R/state" "$R/store" "$R/home" "$R/user"
cp "$ROOT/plugins/samplefeed/taji-plugin.toml" "$ROOT/plugins/samplefeed/samplefeed.py" "$R/plugins/samplefeed/"
cp "$ROOT/engine/crates/taji/src/plugin_dev/keyless.json" "$R/state/settings.json"
# Its own HOME: a kernel beside a packaged bridge re-registers every agent config under HOME (`wire::agents::repair`).
taji_boot "$R/state" "$R/boot.log" env HOME="$R/user" USERPROFILE="$R/user" UV_CACHE_DIR="${UV_CACHE_DIR:-$HOME/.cache/uv}" \
  TAJI_STORE_DIR="$R/store" TAJI_HOME="$R/home" TAJI_PLUGINS="$R/plugins" \
  TAJI_NO_UPDATE_CHECK=1 TAJI_NO_REPORT=1 TAJI_PYTHON="$TAJI_PYTHON" TAJI_CLOCK="${pin}T19:30:00Z@$(date +%s)" "$KERNEL" || exit 1
echo "TAJI_STATE_DIR=$R/state PORT=$PORT TOKEN_FILE=$R/state/wire-token PID=$PID"
