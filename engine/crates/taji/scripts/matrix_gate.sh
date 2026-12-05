#!/usr/bin/env bash
# Wire matrix gate: checks that every frozen (provider, class, product, span)
# row in matrix.tsv is still in GET /read/data/coverage, every provider's
# `linked` matches line 2, and every unlinked provider answers 422 not_linked.
# Needs `jq`, which Git for Windows does not ship.
ROOT=$(cd "$(dirname "$0")/../../../.." && pwd)
. "$ROOT/engine/crates/taji/scripts/boot.sh"
TARGET=${CARGO_TARGET_DIR:-$ROOT/target}
KERNEL=${KERNEL:-$TARGET/debug/taji}
MATRIX=${MATRIX:-$ROOT/engine/crates/taji/tests/fixtures/matrix.tsv}

FAILED=0
N=0
check() {
  N=$((N + 1))
  if [ "$1" = 0 ]; then printf '%2d PASS  %s\n' "$N" "$2"
  else printf '%2d FAIL  %s\n' "$N" "$2"; FAILED=$((FAILED + 1)); fi
}
verdict() { echo; echo "VERDICT: $([ "$FAILED" = 0 ] && echo PASS || echo "FAIL ($FAILED)")"; exit "$FAILED"; }

PID=""; TOKEN=""
stop() {
  [ -n "$TOKEN" ] && curl -s -o /dev/null -H "x-taji-token: $TOKEN" -X POST "http://127.0.0.1:$PORT/verb/ui/quit" -d '{}'
  [ -n "$PID" ] && wait "$PID" 2>/dev/null
  PID=""; TOKEN=""
  return 0
}

OUT=$(mktemp -d "${TMPDIR:-/tmp}/matrix.XXXXXX")
trap 'stop; rm -rf "$OUT"' EXIT
STATE=$OUT/state; STORE=$OUT/store; HOME_DIR=$OUT/home
mkdir -p "$STATE" "$STORE" "$HOME_DIR/skills"
export TAJI_NO_UPDATE_CHECK=1 TAJI_NO_REPORT=1
export TAJI_STATE_DIR=$STATE TAJI_STORE_DIR=$STORE TAJI_HOME=$HOME_DIR
unset TAJI_PLUGINS

ROWS=$(grep -vc '^#' "$MATRIX")
[ "$ROWS" = 382 ]
check $? "matrix has 382 data rows (got $ROWS)"

taji_boot "$STATE" "$OUT/boot.log" "$KERNEL"
[ -n "$TOKEN" ]; check $? "the kernel answers on its port"
[ -n "$TOKEN" ] || verdict

COV_CODE=$(curl -s -o "$OUT/coverage.json" -w '%{http_code}' -H "x-taji-token: $TOKEN" "http://127.0.0.1:$PORT/read/data/coverage")
[ "$COV_CODE" = 200 ]
check $? "GET /read/data/coverage is 200 (got $COV_CODE)"

KEYLESS=" $(sed -n '2s/^# *keyless *//p' "$MATRIX") "
PROVIDERS=$(awk -F'\t' '!/^#/ && NF {print $1}' "$MATRIX" | sort -u)

if [ "$COV_CODE" = 200 ]; then
  LC_ALL=C grep -v '^#' "$MATRIX" | LC_ALL=C sort -u > "$OUT/want.tsv"
  jq -r '[.data[] | . as $r | ("history","live","realtime") as $s | $r.reads[$s][] | [$r.provider,$r.class,.,$s]|@tsv] + [(.economic // empty) | . as $r | ("history","live","realtime") as $s | $r.reads[$s][] | [$r.provider,"-",.,$s]|@tsv] | sort | .[]' "$OUT/coverage.json" | LC_ALL=C sort -u > "$OUT/got.tsv"
  LC_ALL=C comm -23 "$OUT/want.tsv" "$OUT/got.tsv" > "$OUT/missing.tsv"
  [ ! -s "$OUT/missing.tsv" ]
  check $? "coverage contains all $(wc -l < "$OUT/want.tsv" | tr -d ' ') matrix rows (missing $(wc -l < "$OUT/missing.tsv" | tr -d ' '))"
  if [ -s "$OUT/missing.tsv" ]; then
    sed 's/^/  missing: /' "$OUT/missing.tsv"
  fi

  LINKED_BAD=0
  for p in $PROVIDERS; do
    case "$KEYLESS" in
      *" $p "*) want=true ;;
      *) want=false ;;
    esac
    ok=$(jq -r --arg p "$p" --argjson want "$want" '[.data[], (.economic // empty) | select(.provider == $p) | .linked] | (length > 0 and all(. == $want))' "$OUT/coverage.json")
    if [ "$ok" != true ]; then
      got=$(jq -c --arg p "$p" '[.data[], (.economic // empty) | select(.provider == $p) | .linked] | unique' "$OUT/coverage.json")
      echo "  linked mismatch for $p: want $want, got $got"
      LINKED_BAD=$((LINKED_BAD + 1))
    fi
  done
  [ "$LINKED_BAD" = 0 ]
  check $? "coverage linked flags match line 2 for all $(echo "$PROVIDERS" | wc -w | tr -d ' ') providers"
else
  check 1 "coverage contains all matrix rows (skipped: HTTP $COV_CODE)"
  check 1 "coverage linked flags match line 2 (skipped: HTTP $COV_CODE)"
fi

UNLINKED_BAD=0
UNLINKED_N=0
for p in $PROVIDERS; do
  case "$KEYLESS" in
    *" $p "*) continue ;;
  esac
  UNLINKED_N=$((UNLINKED_N + 1))
  code=$(curl -s -o "$OUT/pin.json" -w '%{http_code}' -H "x-taji-token: $TOKEN" "http://127.0.0.1:$PORT/get/bars?symbols=equity:AAPL&timeframe=D&from=2025-01-08&to=2025-01-15&provider=$p")
  err=$(jq -r '.error // ""' "$OUT/pin.json" 2>/dev/null)
  prov=$(jq -r '.provider // ""' "$OUT/pin.json" 2>/dev/null)
  if [ "$code" != 422 ] || [ "$err" != not_linked ] || [ "$prov" != "$p" ]; then
    echo "  pinned read for $p: want 422 not_linked $p, got $code $err $prov ($(head -c 200 "$OUT/pin.json"))"
    UNLINKED_BAD=$((UNLINKED_BAD + 1))
  fi
done
[ "$UNLINKED_BAD" = 0 ]
check $? "all $UNLINKED_N unlinked providers answer 422 not_linked with provider=<id>"

! grep -E '127\.0\.0\.1|\$PORT' "$0" | grep '/get' | grep -qv 'provider='
check $? "no /get request in script omits provider="

verdict
