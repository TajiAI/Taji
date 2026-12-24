# Sourced by the shell gates: one boot rule. The kernel takes a free port
# (`TAJI_WIRE=0`) and publishes it in `<state dir>/wire-port` before its token;
# it is ready once its wire answers under that token, and a dead kernel fails
# the boot at once. 300 s bounds only a hung kernel. A gate's debug kernels and tests run on the test clock, never the
# real one.
export "$(bash "$(dirname "${BASH_SOURCE[0]}")/../../../../.config/test_clock.sh")"

# within <seconds> <command…>: runs the command, killed at <seconds>. GNU `timeout`
# is not on macOS; an alarm set before exec outlives it.
within() {
  perl -e 'alarm shift; exec @ARGV or die "$ARGV[0]: $!\n"' "$@"
}

# until_ <seconds> <command…>: whether the command succeeds within the seconds, tried every 0.2 s.
until_() {
  local end=$((SECONDS + $1)); shift
  until "$@"; do [ "$SECONDS" -lt "$end" ] || return 1; sleep 0.2; done
}

# gate_dir <name>: a new directory of this run's alone under `target/gate`, where CI collects a failed gate's logs.
gate_dir() { mkdir -p "$ROOT/target/gate" && mktemp -d "$ROOT/target/gate/$1.XXXXXX"; }

# A packaged kernel brings these itself: a gate on a package leaves every `PATH` entry holding one out of its kernel's.
PACKAGED_TOOLS="bun uv python3 ruff ty tsc biome"

# packaged_path <dir>: sets KPATH, this `PATH` less each entry holding one of PACKAGED_TOOLS, <dir> first, where the
# sandbox's own tools found only in such an entry (`bwrap`, `slirp4netns`, `iptables`, `ip`) are linked.
packaged_path() {
  local d t held dirs
  mkdir -p "$1"
  KPATH=""
  IFS=: read -ra dirs <<< "$PATH"
  for d in "${dirs[@]}"; do
    held=""
    for t in $PACKAGED_TOOLS; do [ -e "$d/$t" ] || [ -e "$d/$t.exe" ] && held=1; done
    [ -z "$held" ] && KPATH=${KPATH:+$KPATH:}$d
  done
  # mxc's own fallbacks, where an sbin directory is off the caller's PATH.
  for t in bwrap slirp4netns iptables ip; do
    (PATH=$KPATH; command -v "$t" > /dev/null) && continue
    for d in "${dirs[@]}" /usr/local/sbin /usr/local/bin /usr/sbin /usr/bin /sbin /bin; do
      [ -x "$d/$t" ] && { ln -s "$d/$t" "$1/$t"; break; }
    done
  done
  KPATH=$1${KPATH:+:$KPATH}
}

# taji_boot <state dir> <log> <command…>: the rule above; sets PID, PORT, TOKEN.
# Returns 1 after printing the tails of <log> and <state dir>/taji.log. A gate leaves `LOCALAPPDATA` alone: Windows
# makes a sandboxed child's directory only under the real one, which the kernel passes on.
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

# window_shows <state dir> <png>: the window of the kernel on that state dir answers a capture of its page into <png>
# within 120 s; only an open window whose page runs answers one.
window_shows() {
  shown() {
    [ -s "$1/wire-token" ] && [ "$(curl -s -m 10 -o "$2" -w '%{http_code}' -H "x-taji-token: $(cat "$1/wire-token")" "localhost:$(cat "$1/wire-port")/read/ui/capture?of=window")" = 200 ]
  }
  until_ 120 shown "$1" "$2" && return 0
  echo "no window answered on $1; the last answer: $(head -c 500 "$2" 2>/dev/null)"
  for log in window taji; do echo "== $1/$log.log"; tail -20 "$1/$log.log" 2>/dev/null; done
  return 1
}
