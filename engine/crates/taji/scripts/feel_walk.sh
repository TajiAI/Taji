#!/usr/bin/env bash
# The feel walk: how fast Taji's real window answers a person under a busy market, one line per act and per stream.
# Under a fresh `mktemp -d`, `KERNEL` (default the workspace's release `taji`) boots headless on `ui/walk/feel/load`
# (60 made-up equities, `FEEL_RATE` quotes a second each, default 4), then `ui/walk/feel/feel.ts` seats a busy desk and a
# plain one and drives Taji's window. It builds nothing: `@taji/ui`, `taji-open` (`--release`) and `@taji/window` are the
# caller's; needs `.python` (`TAJI_PYTHON`). `OUT` (default the temp dir) keeps `feel.json` and the shots.
# Exit code = acts past their budget.
set -u
ROOT=$(cd "$(dirname "$0")/../../../.." && pwd)
KERNEL=${KERNEL:-${CARGO_TARGET_DIR:-$ROOT/target}/release/taji}
export TAJI_PYTHON=${TAJI_PYTHON:-$ROOT/.python}
source "$ROOT/engine/crates/taji/scripts/boot.sh"
[ -x "$KERNEL" ] || { echo "no kernel at $KERNEL: cargo build --release -p taji-open" >&2; exit 1; }
[ -e "$TAJI_PYTHON" ] || { echo "no Python at $TAJI_PYTHON: make setup" >&2; exit 1; }

R=$(mktemp -d "${TMPDIR:-/tmp}/feel_walk.XXXXXX")
OUT=${OUT:-$R/out}
mkdir -p "$R/plugins/loadfeed" "$R/state" "$R/store" "$R/home" "$R/user" "$OUT"
cp "$ROOT/ui/walk/feel/load/taji-plugin.toml" "$R/plugins/loadfeed/"
sed "s/^RATE = .*/RATE = ${FEEL_RATE:-4}/" "$ROOT/ui/walk/feel/load/loadfeed.py" > "$R/plugins/loadfeed/loadfeed.py"
cp "$ROOT/engine/crates/taji/src/plugin_dev/keyless.json" "$R/state/settings.json"
taji_boot "$R/state" "$R/boot.log" env HOME="$R/user" USERPROFILE="$R/user" UV_CACHE_DIR="${UV_CACHE_DIR:-$HOME/.cache/uv}" \
  TAJI_STORE_DIR="$R/store" TAJI_HOME="$R/home" TAJI_PLUGINS="$R/plugins" TAJI_SYMBOL=equity:L00 \
  TAJI_NO_UPDATE_CHECK=1 TAJI_NO_REPORT=1 TAJI_UI_DIR="${TAJI_UI_DIR:-$ROOT/ui/dist}" "$KERNEL" || exit 1
(cd "$ROOT/ui" && HOME="$R/user" TAJI_WIRE=$PORT TAJI_STATE_DIR="$R/state" TAJI_STORE_DIR="$R/store" TAJI_BIN="$KERNEL" GATE_TOKEN="$TOKEN" FEEL_PID=$PID \
  bun walk/feel/feel.ts "http://127.0.0.1:$PORT" "$OUT")
FAILED=$?
kill "$PID" 2>/dev/null
wait "$PID" 2>/dev/null
grep -iE "warn|error|slow" "$R/state/taji.log" "$R/boot.log" | cut -c1-240 | sort | uniq -c | sort -rn | head -12 > "$OUT/kernel-said.txt"
[ -n "${KEEP:-}" ] && echo "kept $R" || rm -rf "$R/store" "$R/state" "$R/user" "$R/home" "$R/plugins"
echo "out: $OUT"
exit $FAILED
