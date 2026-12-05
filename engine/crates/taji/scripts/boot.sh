# Sourced by the shell gates: one boot rule. The kernel takes a free port
# (`TAJI_WIRE=0`) and publishes it in `<state dir>/wire-port` before its token;
# it is ready once its wire answers under that token, and a dead kernel fails
# the boot at once. 300 s bounds only a hung kernel.

# within <seconds> <command…>: runs the command, killed at <seconds>. GNU `timeout`
# is not on macOS; an alarm set before exec outlives it.
within() {
  perl -e 'alarm shift; exec @ARGV or die "$ARGV[0]: $!\n"' "$@"
}

# taji_boot <state dir> <log> <command…>: the rule above; sets PID, PORT, TOKEN.
# Returns 1 after printing the tails of <log> and <state dir>/taji.log.
taji_boot() {
  local state=$1 log=$2
  shift 2
  rm -f "$state/wire-token" "$state/wire-port"
  TAJI_HEADLESS=1 TAJI_WIRE=0 TAJI_STATE_DIR=$state "$@" > "$log" 2>&1 &
  PID=$!
  PORT=""
  TOKEN=""
  local until=$((SECONDS + 300))
  while kill -0 "$PID" 2>/dev/null && [ "$SECONDS" -lt "$until" ]; do
    if [ -s "$state/wire-token" ]; then
      PORT=$(cat "$state/wire-port")
      TOKEN=$(cat "$state/wire-token")
      curl -sf -o /dev/null -m 300 -H "x-taji-token: $TOKEN" "localhost:$PORT/" && return 0
    fi
    sleep 0.2
  done
  if kill -0 "$PID" 2>/dev/null; then
    echo "the kernel did not answer in 300 s; stopped"
    kill "$PID"
  else
    echo "the kernel exited before its wire answered"
  fi
  wait "$PID" 2>/dev/null
  PID=""
  PORT=""
  TOKEN=""
  echo "== $log"; tail -20 "$log"
  echo "== $state/taji.log"; tail -20 "$state/taji.log" 2>/dev/null
  return 1
}
