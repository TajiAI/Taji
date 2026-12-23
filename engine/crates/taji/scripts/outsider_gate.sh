#!/usr/bin/env bash
# The outsider gate: plugins built and run as an outsider builds and runs
# them, each leg on its own kernel and fresh dirs, in order:
# - outsider: a tier 2 source built outside the repo against `schema/taji.json`
#   alone, read, asked, refused, streamed, restarted and relaunched;
# - signin: a keyed source's link, its key kept from every file, and unlink;
# - reads: a Python source's bars, quotes, depth and chains, read and streamed,
#   then answered off the store;
# - fall: unpinned reads and streams fall to the next source when one is
#   preferred over, switched off or cut off;
# - scaffold: what is true of every feature plugin, proven once on
#   `taji plugin new --feature` untouched fed by `plugins/gexfeed`: `check`
#   passes, a layer's stream row equals the bare read's, an alert on a script
#   plot fires when a product row crosses (in a regular US session), no child
#   outlives the kernel; then a backend's recorded feed through `check`;
# - gex: `taji plugin check` on every plugin holding `fixtures/`, and the one
#   kernel path `check` cannot reach: a read before a product's first sub
#   answers rows from held snapshots;
# - dev: `taji plugin dev --headless` after each of those checks of a plugin
#   with a `[process]`, and live on
#   the scaffold's tape toy.
# A check that needs a regular US session SKIPs outside one. Exit code = FAIL count.
#
# The outsider leg (`docs/plugins/source.md`, tier 2 sources): `plugins/outsider`
# copied to a fresh `mktemp -d` outside the repo and built there with
# `cargo build --offline --release` against `schema/taji.json` alone, then
# laid under `TAJI_PLUGINS` beside three manifest-only copies, `imposter` (its
# source taking `cboe-daily`'s id), `streamer` (`trades` read as `history`)
# and `thief` (its source reading `outsider.levels`). `KERNEL`
# (default the workspace's debug `taji`, `cargo build -p taji-open`) boots
# headless on state, store and Taji home in that dir. Checks: the copied
# `Cargo.toml` and `Cargo.lock` name no path dependency and no `taji`
# package; the `outsider` row is enabled with its `sandbox` (`seatbelt` on
# macOS, `bubblewrap` on Linux, `unsandboxed (dev)` under `TAJI_UNSANDBOXED=1`);
# its `products` lists `outsider.levels`, three columns, read at `history` and
# `live`; the three copies are rows refused with their sentences;
# `GET /get/index_daily`
# of `index:$TOY` pinned to `provider=outsider` answers the 21 rows of
# `rows.json` for January 2024 and exactly the file's rows for 2024-01-10 to
# 2024-01-20 (dates read as the wire reads them: from UTC midnight to
# the midnight after `to`), and 404 for `index:$NOPE`; the outsider's
# `outsider/ask` verb, its process's `get` ask, answers what `GET /get`
# answers, byte for byte (its own source's product), and `403
# not_granted` naming `[grants] reads` for `bars` and `nope`, and `ok` for
# `outsider.levels` with no grant; `GET /get/outsider.levels` of `index:$TOY`
# for January 2024 answers Arrow on its three columns then the kernel's
# `knowable_utc` Int64, `recorded` Boolean, `version` Utf8 and `stated` Boolean, three ladder rows per
# day of `rows.json`, and of `index:$BAD` the refusal naming `row 0` and
# `level`; `POST /fetch` of
# `$TOY` for December 2023 (no rows) answers on the bulk lane within 60 s,
# where a source with too few `permits` waits forever; a relaunch on the same
# state and store answers the January read again with the same rows, off the
# store; `/ws/market` `quotes` of `index:$TOY` pinned to the outsider (spoken
# as `wslive.py` speaks it): two sockets each get three frames of `$TOY` from
# `outsider` and its `subs.log` holds one line of one sub; a `kill -9` of the
# child, with nothing sent, has both get frames again within 60 s, the set
# resent unchanged; a third socket on `$BAD` gets the error naming `row 0`
# while the first two still get frames; one on `$NOPE` gets the 404's
# `not_listed`; every socket closed, the last line of `subs.log` is `[]`;
# two sockets streaming `outsider.levels` of `index:$TOY` each get three
# frames on those columns, three rows each (a `marks` product keeps every row
# the outsider pushes at an instant), and `subs.log` holds
# one line of its one sub;
# the first boot's read started an `outsider` child (a child starts on its
# first call) and none is alive after the last `ui/quit`. The temp dir is
# removed on exit.
#
# The signin leg, after the outsider leg, on fresh dirs beside the above: `plugins/keyed`, built
# the same way, against `fake_vendor.py` on a loopback port under a key the gate
# makes and never prints (the manifest's `127.0.0.1:1` rewritten to that port).
# Checks: the `keyed` row enabled; a pinned read `422 not_linked` before the
# link; a wrong key `409 rejected`; `link/vault/mint` then `link/data/link` 200
# and `/read/link` holding `data.keyed` = `{"enabled":true,"expired":false,"tier":null}`;
# the January read of `index:$TOY` answers the vendor's own rows; `/ws/market`
# `keyed.ticks` of `index:$WS` (a socket, its key in the url's query and its
# auth message) and of `index:$SSE` (a streamed answer, its key in a header and
# split across two chunks) each get three frames within 60 s, with the vendor's
# log holding the stream's open and no close at the second; `seen.log` holds
# `taji-ref-` twice; the key is found nowhere under `plugins/keyed` of the state
# dir; the plugin's `log` holds no `refused`; after `link/data/unlink` the
# vendor's log holds `socket closed` and `stream closed` within 60 s and the
# pinned read is `422 not_linked`; no `keyed` child is alive after `ui/quit`.
# The vendor is stopped on exit.
#
# The reads leg, after the signin leg, on fresh dirs: `plugins/pyfeed` (a
# keyless Python source of `crypto:TOY/USD` bars whose figures are a pure
# function of each bar's `ts_utc`) under `TAJI_PLUGINS`. Checks: the `pyfeed`
# row enabled; `GET /get/bars` of `crypto:TOY/USD` pinned to `provider=pyfeed`
# at 1m over 2024-01-10 14:00 to 15:00 UTC answers the 60 bars the gate
# computes, each row's provider `pyfeed`; the same hour at 5m is 12 bars, the
# first with the max high and min low of the first five 1m bars; January 2024
# at `D` is 31 bars; another item pinned to `pyfeed` is `404 not_listed`;
# `GET /get/quotes` of the item pinned to `pyfeed` answers the fixture's bid
# 99.95, ask 100.05 and last 100.00, `delayed` true; `GET /get/depth` of it
# pinned to `pyfeed`, `hold=5000&limit=1`, answers ten rows, five a side, level 0 the best of each
# side (bid 99.95, ask 100.05); `GET /get/chains` of `equity:TOY` pinned to
# `pyfeed`, `dte_to=90`, answers twelve rows (two expiries, three strikes, calls and puts),
# each with the fixture's bid and ask and the `mid` between them, and `expiries` lists both;
# `GET /get/earnings` of `equity:TOY` pinned to `pyfeed`, 2024-01-01 to 2024-06-01, answers
# the two reports (2024-01-25 and 2024-04-25), each with provider `pyfeed`, item `equity:TOY` and the
# kernel's `eps_surprise` (0.10 and -0.15, compared as decimals); after
# `ui/quit` and a relaunch on the same dirs the 1m read answers again with
# `reads.log` unchanged (the store answered); no `pyfeed` child is alive after
# the last `ui/quit`. Live: `/ws/market` `bars` at 1m of the item pinned to
# `pyfeed` gets three frames within 60 s, and `depth` of it three frames of ten
# rows within 60 s; after `kill -9` of the child, frames
# again within 60 s and the last line of its `subs.log` holds `"timeframe":"1m"`;
# within 120 s of the socket closing the last line is `[]` (the hub detaches
# about 45 s after, measured; the host closes the sub on its next push).
#
# The fall leg, after the reads leg, on fresh dirs: `understudy` built from
# a copy of `outsider` with every close offset by +1000 and the January rows
# appended again under `$SOLO`, staged beside `outsider` under `TAJI_PLUGINS`.
# Checks unpinned `GET /get/$DAILY` across disjoint January 2024 spans:
# (1) `index:$TOY` (01-02..01-05, no order) answers 200 with `outsider`'s
# closes; (5) `index:$SOLO` (01-22..01-31) answers 200 with `understudy`'s
# closes, and `index:$NOPE` answers 404 `not_listed` (the check text prints
# what the first-party daily source answered offline: 501 `not_served`); (2)
# `link/prefer` `["understudy","outsider"]` then `$TOY` (01-08..01-12) answers
# `understudy`'s closes, then `value: []`; (3) `outsider` switched off
# (`data.outsider` false) then `$TOY` (01-16..01-19) answers 200 with
# `understudy`'s closes and no `off`, then back on; (6) `/ws/market` `quotes`
# of `index:$TOY` unpinned gets three frames with `provider` `outsider`,
# `data.outsider` switched off gives the socket a lapse status frame,
# re-opened gets three frames with `provider` `understudy`, then back on;
# (4), last: `kill -9` of `outsider`'s child then `$TOY` of a day not yet read
# (01-22, or the next, to 01-25, where a stalled machine read the restarted
# child), its restart owed, answers `provider` `understudy` and `understudy`'s row, `kill -9` at
# each restart until `/read/plugins` shows `outsider` cut off (fifth exit,
# within 120 s), `$TOY` (01-29..01-31) answers `understudy`, and an unpinned
# `quotes` socket frames from `understudy`; no `outsider` or `understudy`
# child is alive after `ui/quit`.
#
# The scaffold leg, after the fall leg, on fresh dirs: what is true of every
# feature plugin, proven once on `$KERNEL plugin new toy --feature --dir <tmp>`
# untouched, its `Cargo.toml` checked to name no path dependency and built as
# its author builds it, on the `taji-sdk` crates.io serves, in its own
# `CARGO_TARGET_DIR` under the gate's temp dir. Checks: `$KERNEL plugin check .`
# in its directory, outside a Taji source tree (so `draw` SKIPs), exits 0. Then `toy` (manifest, `indicators/`, `SKILL.md`,
# the binary) and `plugins/gexfeed` laid under `TAJI_PLUGINS`: both rows
# enabled; `link/prefer` `gexfeed` for `index` and `option`; on a new desk's
# chart of `index:$GEX` at 1m, `toy.peaks` and `toy_ratio` bind, after a
# `GET /get/chains` of `index:$GEX` holds its chain now (a plugin's chains
# stream reads the store alone, `docs/plugins/data.md`); `/ws/market`
# streams the layer's read as the window asks it and within 120 s sends a
# `rows` frame whose row equals, column for column, the row at its `ts_utc` of
# the bare `GET /get/toy.levels` of the layer's words (no span: the newest
# instant's rows), `put_call` 0.1 (gexfeed's `long` regime); a watch `crosses`
# 1 of `toy_ratio`'s `put_call` is added, its indicator pinned `toy_ratio@0.1.0`; in a
# regular US session only (`/read/calendar/index`; SKIP outside one, as a
# script's figures on an index chart need its session's bars), the watch
# reads `put_call` below 1, the regime file flipped to `short` (`put_call` 10)
# and the chain refreshed, within 180 s its note lands on the desk once; no
# `toy` or `gexfeed` child is alive after `ui/quit`. Then `toy` scaffolded
# again gains `scripts/tape/` (product `tape`, whose `live` streams `trades`
# of its item and pushes, once each second closes, its batches' size sum and
# their gaps' lost count; the `trades` grant; an `index` source row;
# `fixtures/trades.jsonl` holding two batches at one second and a
# `{"lost": 2}` line), is built into the same target, and `$KERNEL plugin
# check` on it passes `manifest` through `prefix`; `target/check/rows.json`'s
# `toy.tape` `volume` sums to the fixture's sizes (the prints a `lost` line
# names are never sent) and its `lost` to 2.
#
# The gex leg, last: each `plugins/*/` holding `fixtures/` (today `taji-gex`)
# built into the gate's target where it has a `Cargo.toml`, then `$KERNEL
# plugin check` on it FAILs nothing but a `budget` line, this GPU's own ms, printed and not judged, a row each
# (`GATE_TIMING=1`, by hand, also times its layers' pans). Then a copy of `taji-gex` gaining
# `taji-gex.heavy` (`frame_gate.sh`'s `ui/walk/frame/outsider/ui/heavy.*`, a
# builder's eight rects over the whole view under a costly shader), checked
# from the source tree: its `budget` line holds its real ms and the verdict those give (SKIP where
# `draw` skips or the adapter lacks `timestamp-query`). Then, on fresh dirs, `taji-gex`
# (manifest, `indicators/`, `ui/`, `SKILL.md`, `levels.md`, the built binary) and `gexfeed` under
# `TAJI_PLUGINS`, the one kernel path `check` cannot reach: with `gexfeed`
# preferred and a `chains` read of `index:$GEX`, a read of `taji-gex.levels`
# over the hour before, with no sub ever opened, answers rows from the held
# snapshot within 60 s (the hub holds a chain on a queued store write), spot 100.
#
# The dev leg (`docs/plugins/README.md`, the author's loop) needs the debug `taji`
# and what the legs above build, each plugin's binary and the Python of Taji
# for `taji-replay`; it starts a kernel under each `<dir>/target/dev/`, headless,
# and ends every one it started on every path, a FAIL included (the exit trap
# sends SIGINT). Each run must write `dev.json` within 120 s with no `error`,
# and after SIGINT within 60 s dev, its kernel and every plugin child under
# `state/plugins/*/pid` are gone. On the tape toy (`index:$TOY`) each
# `toy.levels` row in `rows.json` has the `spot`, `call_peak`, `put_peak` and
# `put_call` of a row of `check`'s. Then a copy of it on `crypto:TOY/USD`:
# `check` refuses its `toy.levels` chains ask there, as the kernel does, and
# under dev `dev.json` reads the clock of its two fixtures, and the
# `toy.tape` rows of the first loop to start after its first row, read once a
# row of the next loop is there, sum `volume` to the fixture's sizes with
# `lost` 0 (the `lost` line is not replayed). The clauses run on two items
# because an index's trades are cut to its session and a chain's underlying
# cannot be crypto. Takes up to four loops of 60 s after the copy's `dev.json`.
ROOT=$(cd "$(dirname "$0")/../../../.." && pwd)
. "$ROOT/engine/crates/taji/scripts/boot.sh"
TARGET=${CARGO_TARGET_DIR:-$ROOT/target}
KERNEL=${KERNEL:-$TARGET/debug/taji}
PY=${TAJI_PYTHON:-$ROOT/.python}/python

FAILED=0
N=0
check() { # <ok?> <what>
  N=$((N + 1))
  if [ "$1" = 0 ]; then printf '%2d PASS  %s\n' "$N" "$2"
  else printf '%2d FAIL  %s\n' "$N" "$2"; FAILED=$((FAILED + 1)); fi
}
skip() { N=$((N + 1)); printf '%2d SKIP  %s\n' "$N" "$1"; } # <what, naming why>

say() { printf '\n== %s\n' "$*"; }
verdict() { echo; echo "VERDICT: $([ "$FAILED" = 0 ] && echo PASS || echo "FAIL ($FAILED)")"; exit "$FAILED"; }
alive() { [ -n "$1" ] && kill -0 "$1" 2>/dev/null; }
PID=""; TOKEN=""; VPID=""
stop() {
  [ -n "$VPID" ] && kill "$VPID" 2>/dev/null
  [ -n "$TOKEN" ] && curl -s -o /dev/null -H "x-taji-token: $TOKEN" -X POST "localhost:$PORT/verb/ui/quit" -d '{}'
  [ -n "$PID" ] && wait "$PID" 2>/dev/null
  PID=""; TOKEN=""
  return 0
}

# dev_up <dir> <CARGO_TARGET_DIR>: `taji plugin dev <dir> --headless` in the
# background (DEVPID, DEV); passes once the run's own dev.json holds no `error`,
# within 120 s. DEVSAID is what dev printed and wrote.
DEVPID=""; DEV=""; DEVSAID=""
dev_up() {
  DEV=$1/target/dev
  local out=$OUT/dev-$(basename "$1").out until=$((SECONDS + 120))
  touch "$OUT/dev.mark"
  CARGO_TARGET_DIR=$2 "$KERNEL" plugin dev "$1" --headless > "$out" 2>&1 &
  DEVPID=$!
  while alive "$DEVPID" && [ "$SECONDS" -lt "$until" ] && { [ ! -s "$DEV/dev.json" ] || [ "$OUT/dev.mark" -nt "$DEV/dev.json" ]; }; do sleep 1; done
  DEVSAID="$(tr '\n' ';' < "$out") $(cut -c1-300 "$DEV/dev.json" 2>/dev/null)"
  [ -s "$DEV/dev.json" ] && [ ! "$OUT/dev.mark" -nt "$DEV/dev.json" ] \
    && "$PY" -c 'import json, sys; sys.exit("error" in json.load(open(sys.argv[1])))' "$DEV/dev.json"
}
# dev_down: SIGINT to the dev `dev_up` started; passes when dev, its kernel
# (dev.json's pid) and every plugin child (state/plugins/*/pid) are gone within
# 60 s. What is left is killed. A no-op with no dev running; sets DEVSAID.
dev_down() {
  [ -n "$DEVPID" ] || return 0
  local kernel kids living="" p until=$((SECONDS + 60))
  kernel=$("$PY" -c 'import json, sys; print(json.load(open(sys.argv[1])).get("pid") or "")' "$DEV/dev.json" 2>/dev/null)
  kids=$(cut -d' ' -f1 "$DEV"/state/plugins/*/pid 2>/dev/null | tr '\n' ' ')
  kill -INT "$DEVPID" 2>/dev/null
  while :; do
    living=""
    for p in $DEVPID $kernel $kids; do alive "$p" && living="$living $p"; done
    { [ -z "$living" ] || [ "$SECONDS" -ge "$until" ]; } && break
    sleep 0.5
  done
  for p in $living; do kill -9 "$p" 2>/dev/null; done
  wait "$DEVPID" 2>/dev/null
  DEVSAID="dev $DEVPID, kernel ${kernel:-none}, plugin children ${kids:-none}; alive after SIGINT:${living:- none}"
  DEVPID=""
  [ -n "$kernel" ] && [ -n "$kids" ] && [ -z "$living" ]
}

OUT=$(mktemp -d "${TMPDIR:-/tmp}/outsider.XXXXXX")
trap 'dev_down; stop; rm -rf "$OUT"' EXIT
STATE=$OUT/state; STORE=$OUT/store; HOME_DIR=$OUT/home; PLUGINS=$OUT/plugins
mkdir -p "$STATE" "$STORE" "$HOME_DIR/skills" "$PLUGINS"
export TAJI_NO_UPDATE_CHECK=1 TAJI_NO_REPORT=1 TAJI_STATE_DIR=$STATE TAJI_STORE_DIR=$STORE
export TAJI_HOME=$HOME_DIR TAJI_PLUGINS=$PLUGINS
export RUST_LOG=${RUST_LOG:-info,taji=info}

case "${TAJI_UNSANDBOXED:-}:$(uname -s)" in
  1:*) BACKEND="unsandboxed (dev)" ;;
  *:Darwin) BACKEND=seatbelt ;;
  *) BACKEND=bubblewrap ;;
esac

say "build: plugins/outsider in $OUT/src, outside the repo"
case "$OUT/" in "$ROOT"/*) false ;; *) true ;; esac
check $? "the temp dir $OUT is outside $ROOT"
[ "$FAILED" = 0 ] || verdict
cp -R "$ROOT/plugins/outsider" "$OUT/src"
! grep -Eq 'path *=' "$OUT/src/Cargo.toml" "$OUT/src/Cargo.lock" \
  && ! grep -Eq '^taji|^name = "taji' "$OUT/src/Cargo.toml" "$OUT/src/Cargo.lock"
check $? "its Cargo.toml and Cargo.lock name no path dependency and no taji package"
# Fetch first (online): a cold CARGO_HOME lacks the plugin's own lock's crates; --offline then still proves the build needs no more.
{ cargo fetch --locked --manifest-path "$OUT/src/Cargo.toml" && CARGO_TARGET_DIR=$OUT/target cargo build --offline --release --manifest-path "$OUT/src/Cargo.toml"; } > "$OUT/build.log" 2>&1
check $? "cargo build --offline --release: $(tail -1 "$OUT/build.log")"

say "stage: outsider, imposter, streamer and thief under $PLUGINS"
MANIFEST=$OUT/src/taji-plugin.toml
# The product the outsider serves.
DAILY=index_daily
mkdir -p "$PLUGINS/outsider" "$PLUGINS/imposter" "$PLUGINS/streamer" "$PLUGINS/thief" \
  && cp "$MANIFEST" "$OUT/src/rows.json" "$OUT/target/release/outsider" "$PLUGINS/outsider/" \
  && sed '1s/.*/id = "imposter"/; s/^id = "outsider"$/id = "cboe-daily"/' "$MANIFEST" > "$PLUGINS/imposter/taji-plugin.toml" \
  && sed "s/^id = \"outsider\"\$/id = \"streamer\"/; s/product = \"$DAILY\", span = \"history\"/product = \"trades\", span = \"history\"/" "$MANIFEST" > "$PLUGINS/streamer/taji-plugin.toml" \
  && sed 's/^id = "outsider"$/id = "thief"/' "$MANIFEST" > "$PLUGINS/thief/taji-plugin.toml"
check $? "staged from $OUT/src"

boot() {
  taji_boot "$STATE" "$OUT/boot.log" "$KERNEL"
  [ -n "$TOKEN" ]; check $? "the kernel answers on its port"
  [ -n "$TOKEN" ] || verdict
}
quit() {
  local code
  code=$(curl -s -o /dev/null -w '%{http_code}' -H "x-taji-token: $TOKEN" -X POST "localhost:$PORT/verb/ui/quit" -d '{}')
  [ "$code" = 200 ]; check $? "ui/quit $code"
  TOKEN=""; wait "$PID" 2>/dev/null; PID=""
}
# daily <symbol> <from> <to> [<status>]: GET /get/$DAILY pinned to the
# outsider. Without <status>, it passes when the 200 Arrow's symbol, ts_utc
# and close equal rows.json's inside the dates, and its source is `$SOURCE`
# where set; with one, when that status answers.
daily() {
  DAILY=$DAILY "$PY" - "$ROOT/engine/crates/taji/scripts" "$PORT" "$STATE/wire-token" "$PLUGINS/outsider/rows.json" "$@" <<'PY'
import datetime, decimal, json, os, sys, urllib.error, urllib.parse, urllib.request
scripts, port, token_file, rows_file, symbol, since, until, *status = sys.argv[1:]
sys.path.insert(0, scripts)
import wirearrow
query = f"symbols=index:{urllib.parse.quote(symbol)}&from={since}&to={until}&provider=outsider"
req = urllib.request.Request(f"http://127.0.0.1:{port}/get/{os.environ['DAILY']}?{query}",
                             headers={"x-taji-token": open(token_file).read().strip()})
try:
    with urllib.request.urlopen(req, timeout=120) as r:
        code, body = r.status, wirearrow.body(r.headers.get("content-type"), r.read())
except urllib.error.HTTPError as e:
    code, body = e.code, e.read().decode()[:300]
if status:
    print(f"{code} {str(body)[:200]}")
    sys.exit(0 if str(code) == status[0] else 1)
if code != 200 or not isinstance(body, wirearrow.Arrow):
    print(f"{code} {str(body)[:200]}")
    sys.exit(1)
day = lambda d: int(datetime.datetime.fromisoformat(d).replace(tzinfo=datetime.timezone.utc).timestamp())
lo, hi = day(since), day(until) + 86_400
want = [(r["symbol"], r["ts_utc"], decimal.Decimal(r["close"])) for r in json.load(open(rows_file)) if lo <= r["ts_utc"] < hi]
got = [(r["symbol"], r["ts_utc"], r["close"]) for r in body.rows]
print(f"{len(got)} rows, {len(want)} in rows.json, source {body.source}")
sys.exit(0 if got == want and os.environ.get("SOURCE", body.source) == body.source else 1)
PY
}

# asked <product> <query> [<status> <error>]: POST /verb/outsider/ask. Without
# <status>, it passes when the answer is what GET /get/<product>?<query>
# answers: `ok` whose decoded body equals GET's byte for byte, or GET's own
# refusal; with them, when it is a refusal of that status and error whose
# reason names `[grants] reads`.
asked() {
  "$PY" - "$ROOT/engine/crates/taji/scripts" "$PORT" "$STATE/wire-token" "$@" <<'PY'
import base64, json, sys, urllib.error, urllib.request
scripts, port, token_file, product, query, *want = sys.argv[1:]
sys.path.insert(0, scripts)
import wirearrow
headers = {"x-taji-token": open(token_file).read().strip()}
def http(path, body=None):
    req = urllib.request.Request(f"http://127.0.0.1:{port}{path}", headers=headers,
                                 data=None if body is None else json.dumps(body).encode())
    try:
        with urllib.request.urlopen(req, timeout=120) as r:
            return r.status, r.headers.get("content-type"), r.read()
    except urllib.error.HTTPError as e:
        return e.code, e.headers.get("content-type"), e.read()
code, _, raw = http("/verb/outsider/ask", {"product": product, "query": query})
answer = json.loads(raw) if code == 200 else {}
if code != 200 or len(answer) != 1:
    print(f"outsider/ask {code} {raw[:200]!r}")
    sys.exit(1)
if want:
    r = answer.get("refusal") or {}
    print(f"{r.get('status')} {r.get('error')}: {r.get('reason')}")
    sys.exit(0 if [str(r.get("status")), r.get("error")] == want and "[grants] reads" in r.get("reason", "") else 1)
status, content_type, body = http(f"/get/{product}?{query}")
if "ok" in answer:
    ok = answer["ok"]
    got = base64.b64decode(ok["body_b64"])
    print(f"ok {ok['status']} {wirearrow.body(ok['content_type'], got)!r}; GET {status}, {len(body)} bytes")
    sys.exit(0 if (ok["status"], ok["content_type"], got) == (status, content_type, body) else 1)
r = answer["refusal"]
if status == 200:
    print(f"refusal {r['status']} {r['error']}: {r['reason'][:120]}; GET 200")
    sys.exit(1)
said = json.loads(body)
print(f"refusal {r['status']} {r['error']}: {r['reason'][:120]}; GET {status} {said.get('error')}")
sys.exit(0 if (r["status"], r["error"], r["reason"]) == (status, said.get("error"), said.get("reason")) else 1)
PY
}

# levels <symbol>: GET /get/outsider.levels of `index:<symbol>` for January
# 2024. `$TOY` passes on a 200 Arrow of `ts_utc` Int64, `price`
# decimal(38,10) and `size` Float64 nullable, in order, whose rows are
# rows.json's ladder (the close less 0.25 sized 100, the close unsized, plus
# 0.25 sized 250) as a set; `$BAD` on a refusal naming `row 0` and `level`.
levels() {
  "$PY" - "$PORT" "$STATE/wire-token" "$PLUGINS/outsider/rows.json" "$1" <<'PY'
import decimal, io, json, sys, urllib.error, urllib.parse, urllib.request
import pyarrow as pa
port, token_file, rows_file, symbol = sys.argv[1:]
query = f"symbols=index:{urllib.parse.quote(symbol)}&from=2024-01-01&to=2024-02-01"
req = urllib.request.Request(f"http://127.0.0.1:{port}/get/outsider.levels?{query}",
                             headers={"x-taji-token": open(token_file).read().strip()})
try:
    with urllib.request.urlopen(req, timeout=120) as r:
        code, raw = r.status, r.read()
except urllib.error.HTTPError as e:
    code, raw = e.code, e.read()
if symbol == "$BAD":
    said = raw.decode(errors="replace")[:300]
    print(f"{code} {said}")
    sys.exit(0 if code != 200 and "row 0" in said and "level" in said else 1)
if code != 200:
    print(f"{code} {raw[:200]!r}")
    sys.exit(1)
table = pa.ipc.open_stream(io.BytesIO(raw)).read_all()
schema = [(f.name, str(f.type), f.nullable) for f in table.schema]
want_schema = [("ts_utc", "int64", False), ("price", "decimal128(38, 10)", False), ("size", "double", True),
               ("knowable_utc", "int64", False), ("recorded", "bool", False), ("version", "string", False),
               ("stated", "bool", False)]
price = lambda cents: decimal.Decimal(cents) / 100
want = sorted((r["ts_utc"], price(round(decimal.Decimal(r["close"]) * 100) + off), size) for r in json.load(open(rows_file))
              if 1704067200 <= r["ts_utc"] < 1706832000 for off, size in ((-25, 100.0), (0, None), (25, 250.0)))
got = sorted((r["ts_utc"], r["price"], r["size"]) for r in table.to_pylist())
print(f"{len(got)} rows, {len(want)} from rows.json; schema {schema}")
sys.exit(0 if schema == want_schema and got == want else 1)
PY
}

say "boot: $KERNEL"
boot
curl -s -H "x-taji-token: $TOKEN" "localhost:$PORT/read/plugins" > "$OUT/plugins.json"
row() { "$PY" -c "import json; d=json.load(open('$OUT/plugins.json')); print(next(str(r$2) for r in d if r['id'] == '$1'))" 2>/dev/null; }
[ "$(row outsider "['enabled']") $(row outsider "['sandbox']")" = "True $BACKEND" ]
check $? "the outsider row: enabled, sandbox $BACKEND: $(row outsider "['enabled']"), $(row outsider "['sandbox']"), $(row outsider "['reason']")"
[ "$(row imposter "['enabled']")|$(row imposter "['reason']")" = "False|source cboe-daily: a process source may not take a first-party provider's id" ]
check $? "the imposter is a refused row: $(row imposter "['reason']")"
[ "$(row streamer "['enabled']")|$(row streamer "['reason']")" = "False|source streamer: reads trades history: taji-plugin/1 reads trades at live" ]
check $? "the streamer is a refused row: $(row streamer "['reason']")"
[ "$(row thief "['enabled']")|$(row thief "['reason']")" = "False|source thief: reads outsider.levels: not this plugin's product" ]
check $? "the thief is a refused row: $(row thief "['reason']")"
"$PY" -c "
import json, sys
d = json.load(open('$OUT/plugins.json'))
want = [{'product': 'outsider.levels', 'description': \"A toy ladder: three resting sizes around \$TOY's last close.\", 'shape': 'marks', 'words': [],
         'columns': [{'name': 'ts_utc', 'type': 'int', 'nullable': False}, {'name': 'price', 'type': 'decimal', 'nullable': False}, {'name': 'size', 'type': 'float', 'nullable': True}],
         'spans': ['history', 'live'], 'figures': None}]
sys.exit(0 if next(r for r in d if r['id'] == 'outsider')['products'] == want else 1)"
check $? "the outsider row's products: $(row outsider "['products']")"

say "reads: index_daily pinned to provider=outsider, outsider.levels unpinned"
said=$(daily '$TOY' 2024-01-01 2024-02-01); check $? "\$TOY, January 2024: the file's 21 rows: $said"
said=$(daily '$TOY' 2024-01-10 2024-01-20); check $? "\$TOY, 2024-01-10 to 2024-01-20: the file's rows: $said"
said=$(daily '$NOPE' 2024-01-01 2024-02-01 404); check $? "\$NOPE: 404: $said"
said=$(levels '$TOY'); check $? "outsider.levels, \$TOY, January 2024: the file's 63 ladder rows on its columns: $said"
said=$(levels '$BAD'); check $? "outsider.levels, \$BAD: refused at row 0's level: $said"

say "the process's get ask, through outsider/ask"
TOY_JAN='symbols=index:$TOY&from=2024-01-01&to=2024-02-01&provider=outsider'
said=$(asked "$DAILY" "$TOY_JAN"); check $? "$DAILY, \$TOY January 2024: GET's own bytes: $said"
said=$(asked bars 'symbols=equity:AAPL&timeframe=1d' 403 not_granted); check $? "bars, not granted: $said"
said=$(asked "$DAILY" ''); check $? "$DAILY, no query: GET's own refusal: $said"
said=$(asked nope '' 403 not_granted); check $? "nope, not granted: $said"
said=$(asked outsider.levels 'symbols=index:$TOY&from=2024-01-01&to=2024-02-01'); check $? "outsider.levels, its own product, no grant: GET's own bytes: $said"
# Unstored, so the hub asks the outsider's own source while its ask waits.
said=$(asked "$DAILY" 'symbols=index:$NOPE&from=2024-01-01&to=2024-02-01&provider=outsider'); check $? "$DAILY, \$NOPE: GET's own refusal: $said"
desk=$(curl -s -H "x-taji-token: $TOKEN" -X POST "localhost:$PORT/verb/desks/new" -d '{"name": "outsider gate"}' \
  | "$PY" -c "import json, sys; print(json.load(sys.stdin)['desk'])" 2>/dev/null)
code=$(curl -s -o "$OUT/fetch.json" -w '%{http_code}' --max-time 60 -H "x-taji-token: $TOKEN" -X POST "localhost:$PORT/fetch" \
  -d "{\"desk_id\": \"$desk\", \"product\": \"$DAILY\", \"symbols\": \"index:\$TOY\", \"from\": \"2023-12-01\", \"to\": \"2023-12-31\", \"provider\": \"outsider\"}")
[ "$code" = 200 ]; check $? "data/fetch of \$TOY, December 2023, on the bulk lane: $code $(head -c 200 "$OUT/fetch.json")"
pid() { cut -d' ' -f1 "$STATE/plugins/outsider/pid" 2>/dev/null; }
CHILDREN=$(pid)

say "streams: /ws/market quotes of index:\$TOY pinned to provider=outsider"
# Each check a `<0|1>|<what>` line.
streams() {
  "$PY" - "$ROOT/engine/crates/taji/scripts" "$PORT" "$STATE/wire-token" "$STATE/plugins/outsider" <<'PY'
import json, os, signal, sys, time
scripts, port, token_file, home = sys.argv[1:]
sys.path.insert(0, scripts)
sys.path.insert(0, f"{scripts}/../../../../packages/taji-py/src")
import taji
import wirearrow, wslive
port, token = int(port), open(token_file).read().strip()
def said(ok, what): print(f"{0 if ok else 1}|{what}", flush=True)
def subs():
    try: return [json.loads(line) for line in open(f"{home}/data/subs.log") if line.strip()]
    except FileNotFoundError: return []
def dial(item):
    sock = wslive.open(port, token, "/ws/market")
    wslive.send(sock, json.dumps({"type": "stream", "id": "q", "product": "quotes", "symbols": [item], "provider": "outsider"}))
    return sock
def heard(sock, seconds, enough):
    """Quote rows and other headers until `enough(rows, others)` holds or `seconds` run out."""
    rows, others = [], []
    for header, tail in wslive.tails(sock, seconds):
        if header.get("type") == "rows" and tail: rows += wirearrow.Arrow(tail).rows
        else: others.append(header)
        if enough(rows, others): break
    return rows, others
toy = lambda since: lambda r: r.get("provider") == "outsider" and r.get("symbol") == "$TOY" and r["ts_init"] > since
frames = lambda n, since=0: lambda rows, _: sum(map(toy(since), rows)) >= n
errors = lambda others: [h for h in others if h.get("error")]

a, b = dial("index:$TOY"), dial("index:$TOY")
(ra, _), (rb, _) = heard(a, 60, frames(3)), heard(b, 60, frames(3))
first = subs()
said(frames(3)(ra, 0) and frames(3)(rb, 0) and len(first) == 1 and len(first[0]) == 1,
     f"two sockets: {sum(map(toy(0), ra))} and {sum(map(toy(0), rb))} rows of $TOY from outsider (first {ra[:1]}); subs.log {first}")

killed = int(open(f"{home}/pid").read().split()[0])
os.kill(killed, signal.SIGKILL)
since = int(taji.now() * 1e9)
(ra, oa), (rb, _) = heard(a, 60, frames(1, since)), heard(b, 60, frames(1, since))
lines = subs()
said(frames(1, since)(ra, 0) and frames(1, since)(rb, 0) and lines[-1] == lines[0],
     f"kill -9 of child {killed}, nothing sent: both get rows again ({sum(map(toy(since), ra))}, {sum(map(toy(since), rb))}; statuses {[h.get('error') for h in oa]}); subs.log {len(lines)} lines, the last {lines[-1]}")

c = dial("index:$BAD")
_, oc = heard(c, 60, lambda _, others: any("row 0" in str(h["error"]) for h in errors(others)))
since = int(taji.now() * 1e9)
(ra, _), (rb, _) = heard(a, 60, frames(1, since)), heard(b, 60, frames(1, since))
bad = [h["error"] for h in errors(oc)]
said(any("row 0" in str(e) for e in bad) and frames(1, since)(ra, 0) and frames(1, since)(rb, 0),
     f"$BAD: {bad}; the first two still get rows")

d = dial("index:$NOPE")
_, od = heard(d, 60, lambda _, others: any(h.get("code") == "not_listed" for h in errors(others)))
nope = [(h.get("code"), h["error"]) for h in errors(od)]
said(any(code == "not_listed" for code, _ in nope), f"$NOPE: the 404's not_listed: {nope}")

for sock in (a, b, c, d): sock.close()
end = time.time() + 60
while time.time() < end and subs()[-1] != []: time.sleep(0.2)
said(subs()[-1] == [], f"every socket closed: the last line of subs.log is {subs()[-1]}")
PY
}
streams > "$OUT/streams.out" 2> "$OUT/streams.err"
while IFS='|' read -r ok what; do check "$ok" "$what"; done < "$OUT/streams.out"
[ "$(wc -l < "$OUT/streams.out")" -eq 5 ]
check $? "the stream checks all ran: $(wc -l < "$OUT/streams.out" | tr -d ' ') of 5 $(tail -1 "$OUT/streams.err")"

say "streams: /ws/market outsider.levels of index:\$TOY"
"$PY" - "$ROOT/engine/crates/taji/scripts" "$PORT" "$STATE/wire-token" "$STATE/plugins/outsider" > "$OUT/levels.out" 2> "$OUT/levels.err" <<'PY'
import io, json, sys
import pyarrow as pa
scripts, port, token_file, home = sys.argv[1:]
sys.path.insert(0, scripts)
import wslive
port, token = int(port), open(token_file).read().strip()
log = f"{home}/data/subs.log"
before = len(open(log).read().splitlines())
schema = [("ts_utc", "int64", False), ("price", "decimal128(38, 10)", False), ("size", "double", True),
          ("knowable_utc", "int64", False), ("recorded", "bool", False), ("version", "string", False),
          ("stated", "bool", False)]
def dial():
    sock = wslive.open(port, token, "/ws/market")
    wslive.send(sock, json.dumps({"type": "stream", "id": "l", "product": "outsider.levels", "symbols": ["index:$TOY"]}))
    return sock
def frames(sock):
    """Each rows frame's schema and row count until three or 60 s run out; the statuses' providers."""
    got, providers = [], set()
    for header, tail in wslive.tails(sock, 60):
        if header.get("type") == "rows" and tail:
            table = pa.ipc.open_stream(io.BytesIO(tail)).read_all()
            got.append(([(f.name, str(f.type), f.nullable) for f in table.schema], table.num_rows))
        elif header.get("type") == "status": providers.add(header.get("provider"))
        if len(got) >= 3: break
    return got, providers
a, b = dial(), dial()
(fa, sa), (fb, sb) = frames(a), frames(b)
subs = [line for line in map(json.loads, open(log).read().splitlines()[before:]) if line]
for sock in (a, b): sock.close()
ok = all(len(f) == 3 and all(s == schema and n == 3 for s, n in f) for f in (fa, fb)) \
    and len(subs) == 1 and len(subs[0]) == 1 and subs[0][0].get("product") == "outsider.levels"
print(f"{0 if ok else 1}|two sockets: {[n for _, n in fa]} and {[n for _, n in fb]} rows a frame on its columns, providers {sa | sb}; subs.log {subs}")
PY
while IFS='|' read -r ok what; do check "$ok" "$what"; done < "$OUT/levels.out"
[ "$(wc -l < "$OUT/levels.out")" -eq 1 ]
check $? "the levels stream check ran $(tail -1 "$OUT/levels.err")"
CHILDREN="$CHILDREN $(pid)"
quit

say "relaunch on the same state and store"
boot
said=$(SOURCE=store daily '$TOY' 2024-01-01 2024-02-01); check $? "\$TOY, January 2024, again: the file's 21 rows off the store: $said"
CHILDREN="$CHILDREN $(pid)"
quit
if [ -z "${CHILDREN// /}" ]; then
  check 1 "an outsider child started: no boot left a pid in $STATE/plugins/outsider/pid"
else
  living=""
  for child in $CHILDREN; do alive "$child" && living="$living $child"; done
  [ -z "$living" ] && [ ! -e "$STATE/plugins/outsider/pid" ]
  check $? "every outsider child (pids$(printf ' %s' $CHILDREN)) is gone after the last ui/quit (alive:${living:- none}), the pid file removed"
fi
grep -h "plugin \(outsider\|imposter\|streamer\|thief\)" "$STATE/taji.log" | sed 's/^/     /' | tail -5

say "signin: plugins/keyed against fake_vendor.py, a key the gate makes"
KEYED=$OUT/keyed; SIGN=$OUT/signin
mkdir -p "$KEYED" "$SIGN/state" "$SIGN/store" "$SIGN/tajihome/skills" "$SIGN/plugins/keyed" "$SIGN/vendor"
cp -R "$ROOT/plugins/keyed/." "$KEYED/"
{ cargo fetch --locked --manifest-path "$KEYED/Cargo.toml" && CARGO_TARGET_DIR=$OUT/target cargo build --offline --release --manifest-path "$KEYED/Cargo.toml"; } > "$OUT/keyed-build.log" 2>&1
check $? "cargo build --offline --release of keyed: $(tail -1 "$OUT/keyed-build.log")"
KEY=$("$PY" -c 'import secrets; print(secrets.token_hex(16))')
"$PY" "$ROOT/engine/crates/taji/scripts/fake_vendor.py" "$KEY" "$SIGN/vendor" > "$SIGN/vendor.err" 2>&1 &
VPID=$!
until_ 60 test -s "$SIGN/vendor/vendor.port"
VPORT=$(cat "$SIGN/vendor/vendor.port" 2>/dev/null)
[ -n "$VPORT" ] && alive "$VPID"; check $? "the fake vendor listens on 127.0.0.1:$VPORT"
[ -n "$VPORT" ] || verdict
sed "s/127.0.0.1:1/127.0.0.1:$VPORT/" "$KEYED/taji-plugin.toml" > "$SIGN/plugins/keyed/taji-plugin.toml" \
  && cp "$OUT/target/release/keyed" "$SIGN/plugins/keyed/"
check $? "keyed staged on the vendor's port"
export TAJI_STORE_DIR=$SIGN/store TAJI_HOME=$SIGN/tajihome TAJI_PLUGINS=$SIGN/plugins
STATE=$SIGN/state
boot
VENDOR_KEY=$KEY "$PY" - "$ROOT/engine/crates/taji/scripts" "$PORT" "$STATE" "$SIGN/vendor" "$VPORT" <<'PY' > "$OUT/signin.out" 2> "$OUT/signin.err"
import decimal, io, json, os, sys, time, urllib.error, urllib.parse, urllib.request
import pyarrow as pa
scripts, port, state, vendor, vport = sys.argv[1:]
sys.path.insert(0, scripts)
import wslive
KEY = os.environ["VENDOR_KEY"]
token = open(f"{state}/wire-token").read().strip()
home = f"{state}/plugins/keyed"
def clean(text): return str(text).replace(KEY, "<key>")
def said(ok, what): print(f"{0 if ok else 1}|{clean(what)}", flush=True)
def http(path, body=None, base=None):
    req = urllib.request.Request(f"{base or 'http://127.0.0.1:' + port}{path}", headers={"x-taji-token": token},
                                 data=None if body is None else json.dumps(body).encode())
    try:
        with urllib.request.urlopen(req, timeout=60) as r: return r.status, r.read()
    except urllib.error.HTTPError as e: return e.code, e.read()
def error(raw):
    try: return json.loads(raw).get("error")
    except ValueError: return clean(raw[:100])
read = "/get/keyed.ticks?symbols=index:%24TOY&from=2024-01-01&to=2024-02-01&provider=keyed"
vlog = lambda: open(f"{vendor}/vendor.log").read() if os.path.exists(f"{vendor}/vendor.log") else ""

plugins = json.loads(http("/read/plugins")[1])
row = next((r for r in plugins if r["id"] == "keyed"), {})
said(row.get("enabled") is True, f"the keyed row: enabled {row.get('enabled')}, sandbox {row.get('sandbox')}, {row.get('reason')}")

code, raw = http(read)
said((code, error(raw)) == (422, "not_linked"), f"before the link a pinned read is {code} {error(raw)}")

minted, _ = http("/verb/link/vault/mint", {"password": "a throwaway"})
code, raw = http("/verb/link/data/link", {"provider": "keyed", "key": "0" * 32})
said(minted == 200 and (code, error(raw)) == (409, "rejected"), f"after link/vault/mint {minted}, a wrong key is {code} {error(raw)}")

code2, raw = http("/verb/link/data/link", {"provider": "keyed", "key": KEY})
data = json.loads(http("/read/link")[1]).get("data", {}).get("keyed")
said(code2 == 200 and data == {"enabled": True, "expired": False, "tier": None}, f"link {code2}, /read/link data.keyed {data}")

code, raw = http(read)
want = json.loads(http(f"/v1/rows?apikey={KEY}", base=f"http://127.0.0.1:{vport}")[1])
if code == 200:
    table = pa.ipc.open_stream(io.BytesIO(raw)).read_all()
    got = [(r["ts_utc"], r["price"]) for r in table.to_pylist()]
    ok = got == [(r["ts_utc"], decimal.Decimal(r["price"])) for r in want]
    said(ok, f"the January read: {len(got)} rows, the vendor's {len(want)}")
else:
    said(False, f"the January read: {code} {error(raw)}")

def dial(item):
    sock = wslive.open(int(port), token, "/ws/market")
    wslive.send(sock, json.dumps({"type": "stream", "id": item, "product": "keyed.ticks", "symbols": [f"index:{item}"], "provider": "keyed"}))
    return sock
def frames(sock, opened, what):
    n, second = 0, None
    for header, tail in wslive.tails(sock, 60):
        if header.get("type") == "rows" and tail:
            n += 1
            if n == 2:
                log = vlog()
                second = opened in log and what not in log
        if n >= 3: break
    return n, second
open_ = []
for item, opened, closed in (("$WS", "socket open", "socket closed"), ("$SSE", "stream open", "stream closed")):
    sock = dial(item)
    open_.append(sock)
    n, second = frames(sock, opened, closed)
    said(n >= 3 and second, f"{item}: {n} frames; at the second the vendor's log holds `{opened}` and no `{closed}`: {second}")

seen = open(f"{home}/data/seen.log").read() if os.path.exists(f"{home}/data/seen.log") else ""
said(seen.count("taji-ref-") == 2 and KEY not in seen, f"seen.log holds taji-ref- {seen.count('taji-ref-')} times and no key")

children = []
def child():
    try: children.append(open(f"{home}/pid").read().split()[0])
    except (FileNotFoundError, IndexError): pass
child()
found = []
for root, _, names in os.walk(home):
    for name in names:
        try:
            if KEY.encode() in open(os.path.join(root, name), "rb").read(): found.append(name)
        except OSError: pass
said(not found, f"the key is found under plugins/keyed in: {found or 'no file'}")

log = open(f"{home}/log").read() if os.path.exists(f"{home}/log") else ""
said("refused" not in log, f"the plugin's log lines holding `refused`: {[l for l in log.splitlines() if 'refused' in l][:3]}")

code, raw = http("/verb/link/data/unlink", {"provider": "keyed"})
end = time.time() + 60
while time.time() < end and not all(w in vlog() for w in ("socket closed", "stream closed")): time.sleep(0.2)
closed = [w for w in ("socket closed", "stream closed") if w in vlog()]
for sock in open_: sock.close()
child()
open(f"{vendor}/../children", "w").write(" ".join(dict.fromkeys(children)))
said(code == 200 and len(closed) == 2, f"unlink {code}; the vendor's log holds {closed} within 60 s")

code, raw = http(read)
said((code, error(raw)) == (422, "not_linked"), f"after the unlink a pinned read is {code} {error(raw)}")
PY
while IFS='|' read -r ok what; do check "$ok" "$what"; done < "$OUT/signin.out"
[ "$(wc -l < "$OUT/signin.out")" -eq 12 ]
check $? "the signin checks all ran: $(wc -l < "$OUT/signin.out" | tr -d ' ') of 12 $(tail -1 "$OUT/signin.err")"
quit
KEYED_CHILDREN=$(cat "$SIGN/children" 2>/dev/null)
if [ -z "$KEYED_CHILDREN" ]; then
  check 1 "a keyed child started: no pid read from $STATE/plugins/keyed/pid"
else
  living=""
  for child in $KEYED_CHILDREN; do alive "$child" && living="$living $child"; done
  [ -z "$living" ] && [ ! -e "$STATE/plugins/keyed/pid" ]
  check $? "every keyed child (pids $KEYED_CHILDREN) is gone after ui/quit (alive:${living:- none}), the pid file removed"
fi
kill "$VPID" 2>/dev/null; wait "$VPID" 2>/dev/null; VPID=""

say "reads: plugins/pyfeed's bars pinned to provider=pyfeed"
READS=$OUT/reads
mkdir -p "$READS/state" "$READS/store" "$READS/tajihome/skills" "$READS/plugins"
cp -R "$ROOT/plugins/pyfeed" "$READS/plugins/pyfeed"; check $? "staged plugins/pyfeed"
export TAJI_STORE_DIR=$READS/store TAJI_HOME=$READS/tajihome TAJI_PLUGINS=$READS/plugins
STATE=$READS/state
# reads <first|again> <out>: each check a `<0|1>|<what>` line in <out>.
reads() {
  "$PY" - "$ROOT/engine/crates/taji/scripts" "$PORT" "$STATE" "$1" <<'PY' > "$2.out" 2> "$2.err"
import datetime, decimal, json, sys, urllib.error, urllib.request
scripts, port, state, mode = sys.argv[1:]
sys.path.insert(0, scripts)
import wirearrow
token = open(f"{state}/wire-token").read().strip()
def said(ok, what): print(f"{0 if ok else 1}|{what}", flush=True)
def http(path):
    req = urllib.request.Request(f"http://127.0.0.1:{port}{path}", headers={"x-taji-token": token})
    try:
        with urllib.request.urlopen(req, timeout=120) as r: return r.status, wirearrow.body(r.headers.get("content-type"), r.read())
    except urllib.error.HTTPError as e: return e.code, e.read().decode(errors="replace")[:300]
if mode == "first":
    row = next((r for r in json.loads(http("/read/plugins")[1]) if r["id"] == "pyfeed"), {})
    said(row.get("enabled") is True, f"the pyfeed row: enabled {row.get('enabled')}, sandbox {row.get('sandbox')}, {row.get('reason')}")
cents = lambda c: decimal.Decimal(c) / 100
def bar(t):
    base = 10_000 + (t // 60) % 997
    return (t, cents(base), cents(base + 7), cents(base - 5), cents(base + 3), decimal.Decimal((t // 60) % 50 + 1))
utc = lambda *ymdh: int(datetime.datetime(*ymdh, tzinfo=datetime.timezone.utc).timestamp())
since = utc(2024, 1, 10, 14)
want = [bar(t) for t in range(since, since + 3600, 60)]
read = lambda tf, a, b, item="crypto:TOY/USD": http(f"/get/bars?symbols={item}&timeframe={tf}&from={a}&to={b}&provider=pyfeed")
code, body = read("1m", since, since + 3600)
if code == 200 and isinstance(body, wirearrow.Arrow):
    got = [(int(r["start_dt"].timestamp()), r["open"], r["high"], r["low"], r["close"], r["volume"]) for r in body.rows]
    providers = {r["provider"] for r in body.rows}
    said(got == want and providers == {"pyfeed"}, f"1m, 2024-01-10 14:00-15:00 UTC: {len(got)} bars, {len(want)} computed, equal {got == want}, providers {providers}")
else:
    said(False, f"1m, 2024-01-10 14:00-15:00 UTC: {code} {body}")
if mode == "first":
    code, body = read("5m", since, since + 3600)
    if code == 200 and isinstance(body, wirearrow.Arrow) and body.rows:
        first = body.rows[0]
        high, low = max(b[2] for b in want[:5]), min(b[3] for b in want[:5])
        said(len(body.rows) == 12 and (first["high"], first["low"]) == (high, low),
             f"5m, the same hour: {len(body.rows)} bars, the first high {first['high']} low {first['low']}, the first five 1m bars' max high {high} min low {low}")
    else:
        said(False, f"5m, the same hour: {code} {body}")
    code, body = read("D", utc(2024, 1, 1), utc(2024, 2, 1))
    said(code == 200 and isinstance(body, wirearrow.Arrow) and len(body.rows) == 31,
         f"D, January 2024: {len(body.rows) if code == 200 and isinstance(body, wirearrow.Arrow) else f'{code} {body}'} bars")
    code, body = read("1m", since, since + 3600, "crypto:NOPE/USD")
    said(code == 404 and "not_listed" in str(body), f"crypto:NOPE/USD pinned to pyfeed: {code} {body}")
    code, body = http("/get/quotes?symbols=crypto:TOY/USD&provider=pyfeed")
    row = body.rows[0] if code == 200 and isinstance(body, wirearrow.Arrow) and body.rows else {}
    got = tuple(row.get(k) for k in ("bid", "ask", "last", "delayed"))
    said(got == (decimal.Decimal("99.95"), decimal.Decimal("100.05"), decimal.Decimal("100"), True), f"quotes now, pinned to pyfeed: {code} bid/ask/last/delayed {got}")
    code, body = http("/get/depth?symbols=crypto:TOY/USD&provider=pyfeed&hold=5000&limit=1")
    book = body.rows if code == 200 and isinstance(body, wirearrow.Arrow) else []
    side = lambda s: sorted((r for r in book if r["side"] == s), key=lambda r: r["level"])
    bids, asks = side("bid"), side("ask")
    said(len(book) == 10 and [r["level"] for r in bids + asks] == list(range(5)) * 2
         and bids[0]["price"] == max(r["price"] for r in bids) == decimal.Decimal("99.95")
         and asks[0]["price"] == min(r["price"] for r in asks) == decimal.Decimal("100.05"),
         f"depth held for one frame, pinned to pyfeed: {code} {body if not book else ''} {len(book)} rows, level 0 bid {bids[0]['price'] if bids else None} ask {asks[0]['price'] if asks else None}")
    code, body = http("/get/chains?symbols=equity:TOY&provider=pyfeed&dte_to=90")
    chain = body.rows if code == 200 and isinstance(body, wirearrow.Arrow) else []
    figures = lambda r: (r["bid"], r["ask"], r["mid"])
    want = lambda r: (lambda bid: (bid, bid + decimal.Decimal("0.2"), bid + decimal.Decimal("0.1")))(
        decimal.Decimal(int(r["contract"][-8:]) // 1000 - 170) / 10 + (r["contract"][-9] == "P"))
    expiries = [e["expiry"] for e in (body.meta.get("expiries") or {}).get("equity:TOY", [])] if chain else []
    said(len(chain) == 12 and all(figures(r) == want(r) for r in chain) and len(expiries) == 2,
         f"chains of equity:TOY pinned to pyfeed: {code} {body if not chain else ''} {len(chain)} rows, expiries {expiries}, first bid/ask/mid {figures(chain[0]) if chain else None}")
    code, body = http("/get/earnings?symbols=equity:TOY&provider=pyfeed&from=2024-01-01&to=2024-06-01")
    reports = body.rows if code == 200 and isinstance(body, wirearrow.Arrow) else []
    got = [(str(r["report_date"]), r["provider"], r["item"], r["eps_surprise"]) for r in reports]
    want = [("2024-01-25", "pyfeed", "equity:TOY", decimal.Decimal("0.10")), ("2024-04-25", "pyfeed", "equity:TOY", decimal.Decimal("-0.15"))]
    said(got == want, f"earnings of equity:TOY pinned to pyfeed, 2024-01-01 to 2024-06-01: {code} {body if not reports else ''} {got}")
PY
}
boot
reads first "$OUT/reads"
while IFS='|' read -r ok what; do check "$ok" "$what"; done < "$OUT/reads.out"
[ "$(wc -l < "$OUT/reads.out")" -eq 9 ]
check $? "the reads checks all ran: $(wc -l < "$OUT/reads.out" | tr -d ' ') of 9 $(tail -1 "$OUT/reads.err")"
# The child's HOME is <state>/plugins/pyfeed/data.
say "reads: /ws/market bars of crypto:TOY/USD pinned to provider=pyfeed"
# Each check a `<0|1>|<what>` line.
live() {
  "$PY" - "$ROOT/engine/crates/taji/scripts" "$PORT" "$STATE/wire-token" "$STATE/plugins/pyfeed" <<'PY'
import json, os, signal, sys, time
scripts, port, token_file, home = sys.argv[1:]
sys.path.insert(0, scripts)
import wslive
port, token = int(port), open(token_file).read().strip()
def said(ok, what): print(f"{0 if ok else 1}|{what}", flush=True)
def subs():
    try: return [line.strip() for line in open(f"{home}/data/subs.log") if line.strip()]
    except FileNotFoundError: return []
def frames(sock, seconds, n):
    """Live `rows` frames until `n` or `seconds` run out."""
    got = 0
    for header in wslive.frames(sock, seconds):
        got += header.get("type") == "rows" and header.get("history") is False
        if got >= n: break
    return got
sock = wslive.open(port, token, "/ws/market")
wslive.send(sock, json.dumps({"type": "stream", "id": "b", "product": "bars", "symbols": ["crypto:TOY/USD"], "timeframe": "1m", "provider": "pyfeed"}))
first = frames(sock, 60, 3)
said(first >= 3, f"three live bars frames within 60 s: {first}; subs.log {subs()}")

killed = int(open(f"{home}/pid").read().split()[0])
before = len(subs())
os.kill(killed, signal.SIGKILL)
end = time.time() + 60
while time.time() < end and len(subs()) <= before:  # the restart's subscribe; frames before it are the dead child's
    for _ in wslive.frames(sock, 0.2): pass
again = frames(sock, max(end - time.time(), 0), 1)
lines = subs()
said(again >= 1 and '"timeframe":"1m"' in lines[-1],
     f"kill -9 of child {killed}, nothing sent: {again} frame after the restart; subs.log {len(lines)} lines, the last {lines[-1] if lines else None}")

sock.close()
end = time.time() + 120
while time.time() < end and subs()[-1] != "[]": time.sleep(0.2)
said(subs()[-1] == "[]", f"socket closed: the last line of subs.log is {subs()[-1]}")
PY
}
live > "$OUT/live.out" 2> "$OUT/live.err"
while IFS='|' read -r ok what; do check "$ok" "$what"; done < "$OUT/live.out"
[ "$(wc -l < "$OUT/live.out")" -eq 3 ]
check $? "the live checks all ran: $(wc -l < "$OUT/live.out" | tr -d ' ') of 3 $(tail -1 "$OUT/live.err")"
say "reads: /ws/market depth of crypto:TOY/USD pinned to provider=pyfeed"
# Each check a `<0|1>|<what>` line.
book() {
  "$PY" - "$ROOT/engine/crates/taji/scripts" "$PORT" "$STATE/wire-token" <<'PY'
import json, sys
scripts, port, token_file = sys.argv[1:]
sys.path.insert(0, scripts)
import wirearrow, wslive
sock = wslive.open(int(port), open(token_file).read().strip(), "/ws/market")
wslive.send(sock, json.dumps({"type": "stream", "id": "d", "product": "depth", "symbols": ["crypto:TOY/USD"], "provider": "pyfeed"}))
books = []
for header, tail in wslive.tails(sock, 60):
    if header.get("type") == "rows" and tail: books.append(len(wirearrow.Arrow(tail).rows))
    if len(books) >= 3: break
sock.close()
print(f"{0 if books[:3] == [10] * 3 else 1}|three live depth frames of ten rows within 60 s: {books}", flush=True)
PY
}
book > "$OUT/book.out" 2> "$OUT/book.err"
while IFS='|' read -r ok what; do check "$ok" "$what"; done < "$OUT/book.out"
[ "$(wc -l < "$OUT/book.out")" -eq 1 ]
check $? "the depth check ran: $(wc -l < "$OUT/book.out" | tr -d ' ') of 1 $(tail -1 "$OUT/book.err")"
PYFEED_LOG=$STATE/plugins/pyfeed/data/reads.log
ASKED=$(cksum < "$PYFEED_LOG" 2>/dev/null)
PYFEED_CHILDREN=$(cut -d' ' -f1 "$STATE/plugins/pyfeed/pid" 2>/dev/null)
quit

say "reads: relaunch on the same state and store"
boot
reads again "$OUT/reads-again"
while IFS='|' read -r ok what; do check "$ok" "$what"; done < "$OUT/reads-again.out"
[ "$(wc -l < "$OUT/reads-again.out")" -eq 1 ]
check $? "the relaunch read ran: $(wc -l < "$OUT/reads-again.out" | tr -d ' ') of 1 $(tail -1 "$OUT/reads-again.err")"
[ -n "$ASKED" ] && [ "$(cksum < "$PYFEED_LOG")" = "$ASKED" ]
check $? "reads.log unchanged by the relaunch's read (the store answered): $ASKED then $(cksum < "$PYFEED_LOG" 2>/dev/null)"
quit
if [ -z "$PYFEED_CHILDREN" ]; then
  check 1 "a pyfeed child started: no pid read from $STATE/plugins/pyfeed/pid"
else
  living=""
  for child in $PYFEED_CHILDREN; do alive "$child" && living="$living $child"; done
  [ -z "$living" ] && [ ! -e "$STATE/plugins/pyfeed/pid" ]
  check $? "every pyfeed child (pids $PYFEED_CHILDREN) is gone after ui/quit (alive:${living:- none}), the pid file removed"
fi

say "fall: understudy from a copy of $OUT/src, unpinned $DAILY fall legs"
FALL=$OUT/fall
mkdir -p "$FALL/state" "$FALL/store" "$FALL/tajihome/skills" "$FALL/plugins/outsider" "$FALL/plugins/understudy"
cp -R "$OUT/src" "$OUT/src2"
"$PY" - "$OUT/src2" <<'PY'
import decimal, json, os, sys
src = sys.argv[1]
for rel in ("Cargo.toml", "Cargo.lock", "taji-plugin.toml", "src/main.rs"):
    p = os.path.join(src, rel)
    text = open(p).read().replace("outsider", "understudy")
    open(p, "w").write(text)
rows_path = os.path.join(src, "rows.json")
shifted = [{**r, "close": str(decimal.Decimal(r["close"]) + 1000)} for r in json.load(open(rows_path))]
json.dump(shifted + [{**r, "symbol": "$SOLO"} for r in shifted], open(rows_path, "w"))
PY
{ cargo fetch --locked --manifest-path "$OUT/src2/Cargo.toml" && CARGO_TARGET_DIR=$OUT/target cargo build --offline --release --manifest-path "$OUT/src2/Cargo.toml"; } > "$OUT/understudy-build.log" 2>&1
check $? "cargo build --offline --release of understudy: $(tail -1 "$OUT/understudy-build.log")"
cp "$OUT/src/taji-plugin.toml" "$OUT/src/rows.json" "$OUT/target/release/outsider" "$FALL/plugins/outsider/" \
  && cp "$OUT/src2/taji-plugin.toml" "$OUT/src2/rows.json" "$OUT/target/release/understudy" "$FALL/plugins/understudy/"
check $? "staged outsider and understudy under $FALL/plugins"
export TAJI_STORE_DIR=$FALL/store TAJI_HOME=$FALL/tajihome TAJI_PLUGINS=$FALL/plugins
STATE=$FALL/state
boot
DAILY=$DAILY "$PY" - "$ROOT/engine/crates/taji/scripts" "$PORT" "$STATE/wire-token" "$OUT/src/rows.json" "$OUT/src2/rows.json" "$STATE" <<'PY' > "$OUT/fall.out" 2> "$OUT/fall.err"
import datetime, decimal, json, os, signal, sys, time, urllib.error, urllib.parse, urllib.request
scripts, port, token_file, out_rows, under_rows, state = sys.argv[1:]
sys.path.insert(0, scripts)
import wirearrow, wslive
daily = os.environ["DAILY"]
first_party = "cboe-daily"
token = open(token_file).read().strip()
headers = {"x-taji-token": token}
def said(ok, what): print(f"{0 if ok else 1}|{what}", flush=True)
def http(path, body=None):
    req = urllib.request.Request(f"http://127.0.0.1:{port}{path}", headers=headers,
                                 data=None if body is None else json.dumps(body).encode())
    try:
        with urllib.request.urlopen(req, timeout=60) as r:
            return r.status, wirearrow.body(r.headers.get("content-type"), r.read())
    except urllib.error.HTTPError as e:
        return e.code, e.read().decode(errors="replace")[:300]
day = lambda d: int(datetime.datetime.fromisoformat(d).replace(tzinfo=datetime.timezone.utc).timestamp())
def expected(rows_file, symbol, since, until):
    lo, hi = day(since), day(until) + 86_400
    return [(r["symbol"], r["ts_utc"], decimal.Decimal(r["close"])) for r in json.load(open(rows_file))
            if r["symbol"] == symbol and lo <= r["ts_utc"] < hi]
def got_rows(body):
    return [(r["symbol"], r["ts_utc"], r["close"]) for r in body.rows]
def read(symbol, since, until, extra=""):
    return http(f"/get/{daily}?symbols=index:{urllib.parse.quote(symbol)}&from={since}&to={until}{extra}")
def provider_of(body, symbol):
    if not isinstance(body, wirearrow.Arrow): return None
    raw = body.meta.get("provider")
    return json.loads(raw).get(f"index:{symbol}") if raw else None

code, body = read("$TOY", "2024-01-02", "2024-01-05")
want = expected(out_rows, "$TOY", "2024-01-02", "2024-01-05")
got = got_rows(body) if code == 200 and isinstance(body, wirearrow.Arrow) else []
prov = provider_of(body, "$TOY")
said(code == 200 and got == want and prov == "outsider",
     f"leg (1) index:$TOY 01-02..01-05 unpinned, no order: {code}, provider {prov}, {len(got)}/{len(want)} outsider rows, first close {got[0][2] if got else None}")

code, body = read("$SOLO", "2024-01-22", "2024-01-31")
want = expected(under_rows, "$SOLO", "2024-01-22", "2024-01-31")
got = got_rows(body) if code == 200 and isinstance(body, wirearrow.Arrow) else []
prov = provider_of(body, "$SOLO")
said(code == 200 and got == want and prov == "understudy",
     f"leg (5) index:$SOLO 01-22..01-31 unpinned: {code}, provider {prov}, {len(got)}/{len(want)} understudy rows, first close {got[0][2] if got else None}")

code, body = read("$NOPE", "2024-01-10", "2024-01-20")
fp_code, fp_body = read("$NOPE", "2024-01-10", "2024-01-20", f"&provider={first_party}")
ok_nope = code == 404 and '"not_listed"' in str(body) and fp_code == 501 and '"not_served"' in str(fp_body)
said(ok_nope,
     f"leg (5) index:$NOPE unpinned: {code} {body}; first-party {first_party} offline: {fp_code} {fp_body}")

pcode, pbody = http("/verb/link/prefer", {"kind": "data", "class": "index", "value": ["understudy", "outsider"]})
code, body = read("$TOY", "2024-01-08", "2024-01-12")
want = expected(under_rows, "$TOY", "2024-01-08", "2024-01-12")
got = got_rows(body) if code == 200 and isinstance(body, wirearrow.Arrow) else []
prov = provider_of(body, "$TOY")
rcode, _ = http("/verb/link/prefer", {"kind": "data", "class": "index", "value": []})
said(pcode == 200 and rcode == 200 and code == 200 and got == want and prov == "understudy",
     f"leg (2) link/prefer [understudy,outsider] ({pcode}), index:$TOY 01-08..01-12: {code}, provider {prov}, {len(got)}/{len(want)} understudy rows, first close {got[0][2] if got else None}; reset {rcode}")

scode, _ = http("/verb/ui/settings/set", {"key": "data.outsider", "value": False})
code, body = read("$TOY", "2024-01-16", "2024-01-19")
want = expected(under_rows, "$TOY", "2024-01-16", "2024-01-19")
got = got_rows(body) if code == 200 and isinstance(body, wirearrow.Arrow) else []
prov = provider_of(body, "$TOY")
oncode, _ = http("/verb/ui/settings/set", {"key": "data.outsider", "value": True})
said(scode == 200 and oncode == 200 and code == 200 and got == want and prov == "understudy" and "off" not in str(body),
     f"leg (3) data.outsider=false ({scode}), index:$TOY 01-16..01-19: {code}, no off, provider {prov}, {len(got)}/{len(want)} understudy rows, first close {got[0][2] if got else None}; back on {oncode}")

def dial():
    sock = wslive.open(int(port), token, "/ws/market")
    wslive.send(sock, json.dumps({"type": "stream", "id": "q", "product": "quotes", "symbols": ["index:$TOY"]}))
    return sock
def heard(sock, seconds, enough):
    """Quote `(frame_count, rows)` and other headers until `enough(n, rows, others)` holds or `seconds` run out."""
    n, rows, others = 0, [], []
    for header, tail in wslive.tails(sock, seconds):
        if header.get("type") == "rows" and tail:
            n += 1
            rows += wirearrow.Arrow(tail).rows
        else:
            others.append(header)
        if enough(n, rows, others): break
    return n, rows, others
quotes_from = lambda who: lambda n, rows, _: n >= 3 and sum(r.get("provider") == who and r.get("symbol") == "$TOY" for r in rows) >= 3
is_lapse = lambda h: h.get("type") == "status" and h.get("liveness") == "disconnected"

sock = dial()
n1, r1, _ = heard(sock, 60, quotes_from("outsider"))
said(n1 >= 3 and len(r1) >= 3 and all(r.get("provider") == "outsider" and r.get("symbol") == "$TOY" for r in r1),
     f"leg (6) /ws/market quotes unpinned: {n1} frames, {len(r1)} rows, providers {sorted({r.get('provider') for r in r1})}")

scode, _ = http("/verb/ui/settings/set", {"key": "data.outsider", "value": False})
_, _, lapse_others = heard(sock, 60, lambda _, __, others: any(is_lapse(h) for h in others))
sock.close()
lapses = [h for h in lapse_others if is_lapse(h)]
said(scode == 200 and bool(lapses),
     f"leg (6) data.outsider=false ({scode}): lapse status frame {lapses[:1]}")

sock2 = dial()
n2, r2, _ = heard(sock2, 60, quotes_from("understudy"))
sock2.close()
oncode, _ = http("/verb/ui/settings/set", {"key": "data.outsider", "value": True})
said(oncode == 200 and n2 >= 3 and len(r2) >= 3 and all(r.get("provider") == "understudy" and r.get("symbol") == "$TOY" for r in r2),
     f"leg (6) re-opened quotes unpinned: {n2} frames, {len(r2)} rows, providers {sorted({r.get('provider') for r in r2})}; back on {oncode}")

pid_file = f"{state}/plugins/outsider/pid"
outsider_pids = []
def outsider_pid():
    try: return int(open(pid_file).read().split()[0])
    except (FileNotFoundError, IndexError, ValueError): return None
def kill_outsider():
    p = outsider_pid()
    if p is not None:
        if p not in outsider_pids: outsider_pids.append(p)
        try:
            os.kill(p, signal.SIGKILL)
            return p
        except ProcessLookupError:
            pass
    return None
def outsider_row():
    c, raw = http("/read/plugins")
    if c != 200: return {}
    return next((r for r in json.loads(raw) if r.get("id") == "outsider"), {})

def gone(p):
    """Waits until the host has noticed `p`'s exit: its pid file removed, or a restart's."""
    end = time.time() + 60
    while time.time() < end and outsider_pid() == p: time.sleep(0.02)

# The first four exits owe a restart, 1, 2, 4, then 8 s on: a machine stalled past one reads the restarted child, so the next try reads a day not yet stored.
kills = 0
for at in ("2024-01-22", "2024-01-23", "2024-01-24", "2024-01-25"):
    killed = kill_outsider()
    if killed is not None:
        kills += 1
        gone(killed)
    code, body = read("$TOY", at, at)
    prov = provider_of(body, "$TOY")
    if prov != "outsider": break
want = expected(under_rows, "$TOY", at, at)
got = got_rows(body) if code == 200 and isinstance(body, wirearrow.Arrow) else []
said(killed is not None and code == 200 and want and got == want and prov == "understudy",
     f"leg (4) kill -9 outsider ({killed}, kill {kills}), index:$TOY {at}: {code}, provider {prov}, {len(got)}/{len(want)} understudy rows, first close {got[0][2] if got else None}")

deadline = time.time() + 120
row = outsider_row()
while time.time() < deadline and row.get("enabled") is not False:
    p = kill_outsider()
    if p is not None:
        kills += 1
        gone(p)
    else:
        read("$NOPE", "2024-01-01", "2024-01-02", "&provider=outsider")
        time.sleep(0.2)
    row = outsider_row()
open(f"{state}/../outsider.pids", "w").write(" ".join(map(str, outsider_pids)))
said(row.get("enabled") is False and "5th exit" in str(row.get("reason") or ""),
     f"leg (4) after {kills} kills, /read/plugins outsider: enabled {row.get('enabled')}, reason {row.get('reason')!r}")

code, body = read("$TOY", "2024-01-29", "2024-01-31")
want = expected(under_rows, "$TOY", "2024-01-29", "2024-01-31")
got = got_rows(body) if code == 200 and isinstance(body, wirearrow.Arrow) else []
prov = provider_of(body, "$TOY")
said(code == 200 and got == want and prov == "understudy",
     f"leg (4) index:$TOY 01-29..01-31 unpinned after cut-off: {code}, provider {prov}, {len(got)}/{len(want)} understudy rows, first close {got[0][2] if got else None}")

sock3 = dial()
n3, r3, _ = heard(sock3, 60, quotes_from("understudy"))
sock3.close()
said(n3 >= 3 and len(r3) >= 3 and all(r.get("provider") == "understudy" and r.get("symbol") == "$TOY" for r in r3),
     f"leg (4) /ws/market quotes unpinned after cut-off: {n3} frames, {len(r3)} rows, providers {sorted({r.get('provider') for r in r3})}")
PY
while IFS='|' read -r ok what; do check "$ok" "$what"; done < "$OUT/fall.out"
[ "$(wc -l < "$OUT/fall.out")" -eq 12 ]
check $? "the fall checks all ran: $(wc -l < "$OUT/fall.out" | tr -d ' ') of 12 $(tail -1 "$OUT/fall.err")"
FALL_OUTSIDER_PIDS=$(cat "$FALL/outsider.pids" 2>/dev/null)
FALL_UNDERSTUDY_PIDS=$(cut -d' ' -f1 "$STATE/plugins/understudy/pid" 2>/dev/null)
quit
if [ -z "$FALL_OUTSIDER_PIDS" ] || [ -z "$FALL_UNDERSTUDY_PIDS" ]; then
  check 1 "both outsider and understudy children started (outsider:'$FALL_OUTSIDER_PIDS', understudy:'$FALL_UNDERSTUDY_PIDS')"
else
  living=""
  for child in $FALL_OUTSIDER_PIDS $FALL_UNDERSTUDY_PIDS; do alive "$child" && living="$living $child"; done
  [ -z "$living" ] && [ ! -e "$STATE/plugins/outsider/pid" ] && [ ! -e "$STATE/plugins/understudy/pid" ]
  check $? "every fall child (outsider $FALL_OUTSIDER_PIDS, understudy $FALL_UNDERSTUDY_PIDS) is gone after ui/quit (alive:${living:- none}), pid files removed"
fi

say "scaffold: $KERNEL plugin new toy --feature, untouched, through check and on a kernel fed by gexfeed"
SCAFFOLD=$OUT/scaffold
TOY=$SCAFFOLD/src/toy
mkdir -p "$SCAFFOLD/src" "$SCAFFOLD/state" "$SCAFFOLD/store" "$SCAFFOLD/tajihome/skills" "$SCAFFOLD/plugins/toy" "$SCAFFOLD/plugins/gexfeed"
"$KERNEL" plugin new toy --feature --dir "$SCAFFOLD/src" > "$OUT/scaffold-new.out" 2> "$OUT/scaffold-new.err"
check $? "taji plugin new toy --feature: $(cat "$OUT/scaffold-new.out" "$OUT/scaffold-new.err" | head -1)"
! grep -Eq 'path *=' "$TOY/Cargo.toml"
check $? "the scaffold's Cargo.toml names no path dependency"
CARGO_TARGET_DIR=$SCAFFOLD/target cargo build --release --manifest-path "$TOY/Cargo.toml" > "$OUT/scaffold-build.log" 2>&1
check $? "cargo build --release of toy, on the taji-sdk crates.io serves: $(tail -1 "$OUT/scaffold-build.log")"
# From the plugin's own directory, outside a Taji source tree, as its author runs it.
(cd "$TOY" && CARGO_TARGET_DIR=$SCAFFOLD/target "$KERNEL" plugin check .) > "$OUT/scaffold-check.out" 2>&1
check $? "taji plugin check toy, untouched, from its directory: $(grep -E '^(PASS|FAIL|SKIP) ' "$OUT/scaffold-check.out" | cut -d: -f1 | paste -sd, -)"
cp -R "$TOY/taji-plugin.toml" "$TOY/SKILL.md" "$TOY/indicators" "$SCAFFOLD/target/release/toy" "$SCAFFOLD/plugins/toy/" \
  && cp -R "$ROOT/plugins/gexfeed/." "$SCAFFOLD/plugins/gexfeed/"
check $? "staged toy and gexfeed under $SCAFFOLD/plugins"
export TAJI_STORE_DIR=$SCAFFOLD/store TAJI_HOME=$SCAFFOLD/tajihome TAJI_PLUGINS=$SCAFFOLD/plugins
STATE=$SCAFFOLD/state
boot
# Each check a `<0|1|skip>|<what>` line.
"$PY" - "$ROOT/engine/crates/taji/scripts" "$PORT" "$STATE" > "$OUT/scaffold.out" 2> "$OUT/scaffold.err" <<'PY'
import datetime, io, json, sys, time, urllib.error, urllib.parse, urllib.request
import pyarrow as pa
scripts, port, state = sys.argv[1:]
sys.path.insert(0, scripts)
sys.path.insert(0, f"{scripts}/../../../../packages/taji-py/src")
import taji
import wslive
token = open(f"{state}/wire-token").read().strip()
ITEM = urllib.parse.quote("index:$GEX")
COLUMNS = ("ts_utc", "spot", "call_peak", "put_peak", "put_call")
def said(ok, what): print(f"{0 if ok else 1}|{what}", flush=True)
def http(path, body=None):
    req = urllib.request.Request(f"http://127.0.0.1:{port}{path}", headers={"x-taji-token": token},
                                 data=None if body is None else json.dumps(body).encode())
    try:
        with urllib.request.urlopen(req, timeout=120) as r: return r.status, r.read()
    except urllib.error.HTTPError as e: return e.code, e.read()
def table(path):
    code, raw = http(path)
    return code, pa.ipc.open_stream(io.BytesIO(raw)).read_all() if code == 200 else raw.decode(errors="replace")[:300]
def regime(word): open(f"{state}/plugins/gexfeed/data/regime", "w").write(word)

listed = {r["id"]: r for r in json.loads(http("/read/plugins")[1])}
prefer = [http("/verb/link/prefer", {"kind": "data", "class": c, "value": ["gexfeed"]})[0] for c in ("index", "option")]
# A plugin's chains stream reads the store alone: a chain read now, as a person's or a chart's, holds the one it reads,
# before the layer binds and the recorder subscribes to its product.
held, _ = http(f"/get/chains?symbols={ITEM}")
said(all(listed.get(i, {}).get("enabled") is True for i in ("toy", "gexfeed")) and prefer == [200, 200],
     f"toy and gexfeed enabled: {[(i, listed.get(i, {}).get('enabled'), listed.get(i, {}).get('reason')) for i in ('toy', 'gexfeed')]}; link/prefer gexfeed for index and option {prefer}")

desk = json.loads(http("/verb/desks/new", {"name": "scaffold gate"})[1])["desk"]
chart = f"desk/{desk}/chart"
asked = [http(f"/verb/{chart}/{verb}", body)[0] for verb, body in (
    ("set_symbol", {"symbol": "index:$GEX"}), ("set_timeframe", {"timeframe": "1m"}),
    ("add_indicator", {"definition": "toy.peaks", "params": {}}), ("add_indicator", {"definition": "toy_ratio", "params": {}}))]
bound = {r["definition"]["id"]: r["id"] for r in json.loads(http(f"/read/{chart}/indicators")[1])}
said(asked == [200] * 4 and {"toy.peaks", "toy_ratio"} <= set(bound),
     f"set_symbol index:$GEX, set_timeframe 1m, add_indicator toy.peaks and toy_ratio {asked}; bound {sorted(bound)}")

# The window's stream of the layer's read (`askOf`), against the bare read of its words taken after the first row.
code, raw = http(f"/get/indicators?chart={chart}&binding={bound.get('toy.peaks')}")
layer = {}
if code == 200:
    meta = pa.ipc.open_stream(io.BytesIO(raw)).schema.metadata or {}
    layer = json.loads(meta.get(b"reads", b"[{}]"))[0]
words = dict(urllib.parse.parse_qsl(layer.get("query", "")))
ask = {"type": "stream", "id": "w", "product": layer.get("product"), "symbols": words.pop("symbols", "").split(","), **words}
sock = wslive.open(int(port), token, "/ws/market")
wslive.send(sock, json.dumps(ask))
streamed, refused = {}, None
def listen(seconds, enough):
    global refused
    for header, tail in wslive.tails(sock, seconds):
        if header.get("id") != ask["id"]: continue
        if header.get("type") == "error" or (header.get("type") == "status" and header.get("error")):
            refused = json.dumps(header.get("error") or header)[:300]
            return
        if header.get("type") == "rows" and tail:
            for r in pa.ipc.open_stream(io.BytesIO(tail)).read_all().to_pylist(): streamed[r["ts_utc"]] = r
        if enough(): return
try:
    listen(120, lambda: streamed)
    bare_code, bare = table(f"/get/toy.levels?{layer.get('query')}") if streamed else (None, None)
    newest = bare.to_pylist()[-1] if bare_code == 200 and bare.num_rows else None
    # A row landing between the first frame and the bare read is the bare read's newest: wait for its frame.
    if newest and newest["ts_utc"] not in streamed: listen(70, lambda: newest["ts_utc"] in streamed)
finally:
    sock.close()
pick = lambda r: {k: r[k] for k in COLUMNS} if r else None
row = streamed.get(newest["ts_utc"]) if newest else None
said(held == 200 and layer.get("product") == "toy.levels" and row is not None and pick(row) == pick(newest) and newest["put_call"] == 0.1,
     f"GET /get/chains of index:$GEX {held}, then /ws/market stream of the toy.peaks layer's read {ask}: {len(streamed)} rows streamed (refused {refused}); the bare GET /get/toy.levels?{layer.get('query')} {bare_code} newest {pick(newest)}; streamed at its ts_utc {pick(row)}")

spec = {"symbol": "index:$GEX", "interval": "1m", "when": "crosses",
        "of": {"indicator": {"name": "toy_ratio", "params": {"min_oi": 0}, "plot": "put_call"}}, "price": 1}
added, said_add = http(f"/verb/desk/{desk}/watches/add", spec)
watches = json.loads(http(f"/read/desk/{desk}/watches")[1])
watch = watches[0] if len(watches) == 1 else {}
pinned = ((watch.get("of") or {}).get("indicator") or {}).get("name")
said(added == 200 and pinned == "toy_ratio@0.1.0", f"watches/add crosses 1 of toy_ratio's put_call: {added} {said_add[:200]!r}; the row's indicator {pinned}")

today = datetime.datetime.fromtimestamp(taji.now(), datetime.timezone.utc).date()
code, raw = http(f"/read/calendar/index?from={today - datetime.timedelta(days=1)}&to={today}")
sessions = json.loads(raw)["sessions"] if code == 200 else []
if not any(s["open_utc"] <= taji.now() < s["close_utc"] for s in sessions):
    print(f"skip|the watch fires on the regime flip: needs a regular US session (a script's figures on an index chart need its session's bars); /read/calendar/index {code} {[(s['date'], s['open_utc'], s['close_utc']) for s in sessions]}", flush=True)
    sys.exit()
# A crossing needs a side first: flip only once the watch has read put_call below 1.
of_value = lambda: json.loads(http(f"/read/desk/{desk}/watches/{watch.get('id')}")[1]).get("of_value")
end = time.time() + 120
while (seeded := of_value()) is None or seeded >= 1:
    if time.time() > end: break
    time.sleep(2)
regime("short")
flipped, _ = http(f"/get/chains?symbols={ITEM}&provider=gexfeed&refresh=true")
end = time.time() + 180
while True:
    fired = [n for n in json.loads(http(f"/read/desk/{desk}/notes")[1]) if n.get("author") == f"watch:{watch.get('id')}"]
    if fired or time.time() > end: break
    time.sleep(2)
said(seeded is not None and seeded < 1 and flipped == 200 and len(fired) == 1,
     f"in session: the watch read put_call {seeded} before the flip to short; chains refresh {flipped}; within 180 s notes by watch:{watch.get('id')} {[n['text'][:80] for n in fired]}, put_call now {of_value()}")
PY
while IFS='|' read -r ok what; do
  if [ "$ok" = skip ]; then skip "$what"; else check "$ok" "$what"; fi
done < "$OUT/scaffold.out"
[ "$(wc -l < "$OUT/scaffold.out")" -eq 5 ]
check $? "the scaffold checks all ran: $(wc -l < "$OUT/scaffold.out" | tr -d ' ') of 5 $(tail -1 "$OUT/scaffold.err")"
SCAFFOLD_CHILDREN=$(cut -d' ' -f1 "$STATE/plugins/toy/pid" "$STATE/plugins/gexfeed/pid" 2>/dev/null | tr "\n" " ")
quit
if [ "$(echo $SCAFFOLD_CHILDREN | wc -w | tr -d ' ')" != 2 ]; then
  check 1 "a toy and a gexfeed child started: pids read '$SCAFFOLD_CHILDREN'"
else
  living=""
  for child in $SCAFFOLD_CHILDREN; do alive "$child" && living="$living $child"; done
  [ -z "$living" ] && [ ! -e "$STATE/plugins/toy/pid" ] && [ ! -e "$STATE/plugins/gexfeed/pid" ]
  check $? "every toy and gexfeed child (pids $SCAFFOLD_CHILDREN) is gone after ui/quit (alive:${living:- none}), the pid files removed"
fi

say "scaffold trades: toy with tape, through taji plugin check"
TAPE=$ROOT/engine/crates/taji/scripts/tape
TAPED=$SCAFFOLD/tape/toy
mkdir -p "$SCAFFOLD/tape"
"$KERNEL" plugin new toy --feature --dir "$SCAFFOLD/tape" > "$OUT/tape-new.out" 2>&1 \
  && awk '{ print } /^    serve\(/ { print "        tape(p);" }' "$TAPED/src/main.rs" | cat - "$TAPE/tape.rs" > "$OUT/tape-main.rs" \
  && mv "$OUT/tape-main.rs" "$TAPED/src/main.rs" \
  && awk '/^reads = \["chains"\]$/ { print "reads = [\"chains\", \"trades\"]"; next } { print } /class = "index", product = "toy.levels"/ { print "  { class = \"index\", product = \"toy.tape\", span = \"live\", delay_s = 0 }," }' "$TAPED/taji-plugin.toml" | cat - "$TAPE/tape.toml" > "$OUT/tape-manifest.toml" \
  && mv "$OUT/tape-manifest.toml" "$TAPED/taji-plugin.toml" \
  && cp "$TAPE/trades.jsonl" "$TAPED/fixtures/trades.jsonl"
check $? "toy scaffolded again with tape, its trades grant and source row, and fixtures/trades.jsonl"
CARGO_TARGET_DIR=$SCAFFOLD/target cargo build --release --manifest-path "$TAPED/Cargo.toml" > "$OUT/tape-build.log" 2>&1
check $? "cargo build --release of toy with tape: $(tail -1 "$OUT/tape-build.log")"
CARGO_TARGET_DIR=$SCAFFOLD/target "$KERNEL" plugin check "$TAPED" > "$OUT/tape-check.out" 2> "$OUT/tape-check.err"
for step in manifest hello rows determinism prefix; do
  grep -qx "PASS $step" "$OUT/tape-check.out"
  check $? "taji plugin check toy: $(grep -E "^(PASS|FAIL|SKIP) $step($|:)" "$OUT/tape-check.out" || echo "no $step line")"
done
SUMS=$("$PY" -c 'import json, sys
lines = [json.loads(l) for l in open(sys.argv[1]) if l.strip()][1:]
size = sum(float(t["size"]) for l in lines for t in l.get("rows", []))
lost = sum(l.get("lost", 0) for l in lines)
tape = json.load(open(sys.argv[2]))["toy.tape"]
print(size, lost, sum(float(r["volume"]) for r in tape), sum(r["lost"] for r in tape))' "$TAPE/trades.jsonl" "$TAPED/target/check/rows.json" 2>&1)
set -- $SUMS
SIZE=$1 LOST=$2 VOLUME=$3 TAPE_LOST=$4
[ $# = 4 ] && [ "$VOLUME" = "$SIZE" ] && [ "$TAPE_LOST" = "$LOST" ] && [ "$LOST" = 2 ]
check $? "rows.json's toy.tape against fixtures/trades.jsonl (fixture sizes, its lost lines, tape volume, tape lost; lost 2): $SUMS"

say "scaffold trades: taji plugin dev on toy with tape, index:$TOY"
dev_up "$TAPED" "$SCAFFOLD/target"
UP=$?
check $UP "taji plugin dev --headless on toy writes dev.json with no error within 120 s: $DEVSAID"
if [ "$UP" = 0 ]; then
  "$PY" - "$DEV" "$TAPED/target/check/rows.json" > "$OUT/index.out" 2> "$OUT/index.err" <<'PY'
import json, sys, time
dev, checked = sys.argv[1:]
KEYS = ("spot", "call_peak", "put_peak", "put_call")
key = lambda r: tuple(None if r[k] is None else float(r[k]) for k in KEYS)
want = {key(r) for r in json.load(open(checked))["toy.levels"]}
# A chain row waits for the replay's next loop instant: poll rows.json until one lands.
end = time.time() + 120
while True:
    levels = json.load(open(f"{dev}/rows.json"))["toy.levels"]
    if (isinstance(levels, list) and levels) or time.time() > end: break
    time.sleep(2)
ok = isinstance(levels, list) and levels and all(key(r) in want for r in levels)
print(f"{0 if ok else 1}|toy.levels: {len(levels) if isinstance(levels, list) else levels} rows, each's {KEYS} a row of check's {len(want)}: {sorted({key(r) for r in levels} - want) if isinstance(levels, list) else ''} not in check's", flush=True)
PY
  IFS='|' read -r ok what < "$OUT/index.out"
  check "${ok:-1}" "${what:-the toy.levels check did not run: $(tail -1 "$OUT/index.err")}"
fi
dev_down
check $? "SIGINT stops dev on toy within 60 s, no process left: $DEVSAID"

say "scaffold trades: taji plugin dev on a crypto copy of toy with tape"
CRYPTO=$SCAFFOLD/crypto/toy
mkdir -p "$SCAFFOLD/crypto" && cp -R "$TAPED" "$CRYPTO" && rm -rf "$CRYPTO/target" \
  && for f in chains trades; do
    sed '1s|index:\$TOY|crypto:TOY/USD|' "$CRYPTO/fixtures/$f.jsonl" > "$OUT/crypto-$f.jsonl" && mv "$OUT/crypto-$f.jsonl" "$CRYPTO/fixtures/$f.jsonl"
  done \
  && sed 's/class = "index"/class = "crypto"/' "$CRYPTO/taji-plugin.toml" > "$OUT/crypto-manifest.toml" \
  && mv "$OUT/crypto-manifest.toml" "$CRYPTO/taji-plugin.toml" \
  && [ "$(awk 'FNR == 1' "$CRYPTO"/fixtures/*.jsonl | sort -u)" = '{"item":"crypto:TOY/USD"}' ] \
  && ! grep -q 'class = "index"' "$CRYPTO/taji-plugin.toml"
check $? "toy with tape copied to $CRYPTO, its two fixtures on crypto:TOY/USD and its index source rows on class crypto"
CARGO_TARGET_DIR=$SCAFFOLD/target "$KERNEL" plugin check "$CRYPTO" > "$OUT/crypto-check.out" 2>&1
# Its toy.levels now asks chains of crypto:TOY/USD, which the kernel's live read refuses: check refuses it too.
grep -qx "PASS manifest" "$OUT/crypto-check.out" && grep -q '^FAIL rows: .*chains?symbols=crypto%3ATOY%2FUSD` was refused 400 bad_ask' "$OUT/crypto-check.out"
check $? "taji plugin check of the copy refuses its chains ask on crypto:TOY/USD as the kernel does: $(grep -E '^FAIL rows' "$OUT/crypto-check.out" | cut -c1-160)"
# A chain of crypto:TOY/USD is never served, so dev, which fails a source fill unserved after a loop, replays trades alone.
rm "$CRYPTO/fixtures/chains.jsonl"
check $? "the copy's chains fixture removed: no chain of crypto:TOY/USD is served"
dev_up "$CRYPTO" "$SCAFFOLD/target"
UP=$?
check $UP "taji plugin dev --headless on the copy writes dev.json with no error within 120 s: $DEVSAID"
# Each check a `<0|1>|<what>` line. A row shows the trades sub open, so the loop to start after the first one plays whole
# to it, and that loop's rows are all in once a later one's is: the product pushes its rows in order.
if [ "$UP" = 0 ]; then
  "$PY" - "$ROOT/packages/taji-py/src" "$DEV" "$CRYPTO/fixtures/trades.jsonl" > "$OUT/crypto.out" 2> "$OUT/crypto.err" <<'PY'
import decimal, json, math, sys, time
sdk, dev, trades = sys.argv[1:]
sys.path.insert(0, sdk)
import taji
def said(ok, what): print(f"{0 if ok else 1}|{what}", flush=True)
live = json.load(open(f"{dev}/dev.json"))["live"]
said(live == {"anchor": 1796050800, "period": 60, "fixtures": ["trades"]}, f"dev.json's live: {live}")
anchor, period = live["anchor"], live["period"]
rows, tape = {}, None
def until(ready, seconds):
    """rows.json, rewritten every 5 s with the last two loops' rows, folded into `rows` until `ready()` or `seconds` run out."""
    global tape
    guard = time.time() + seconds
    while True:
        tape = json.load(open(f"{dev}/rows.json"))["toy.tape"]
        if isinstance(tape, list): rows.update((r["ts_utc"], r) for r in tape)
        if ready() or time.time() > guard: return
        time.sleep(1)
until(lambda: rows, 2 * period + 60)
start = anchor + math.ceil((taji.now() - anchor) / period) * period
end = start + period
until(lambda: max(rows, default=0) >= end, 3 * period + 60)
D = lambda v: decimal.Decimal(str(v))
size = sum(D(t["size"]) for l in open(trades) for t in json.loads(l).get("rows", []))
loop = [r for at, r in rows.items() if start <= at < end]
volume, lost = sum((D(r["volume"]) for r in loop), D(0)), sum(r["lost"] for r in loop)
said(loop and volume == size and lost == 0,
     f"toy.tape rows of the loop [{start}, {end}): {len(loop)} rows, volume {volume} (fixture sizes {size}), lost {lost} (0); rows.json's toy.tape {tape if not loop else len(tape)}")
PY
else
  printf '1|dev.json was not written clean: toy.tape not read\n' > "$OUT/crypto.out"
fi
while IFS='|' read -r ok what; do check "$ok" "$what"; done < "$OUT/crypto.out"
if [ "$UP" = 0 ]; then
  [ "$(wc -l < "$OUT/crypto.out")" -eq 2 ]
  check $? "the live checks all ran: $(wc -l < "$OUT/crypto.out" | tr -d ' ') of 2 $(tail -1 "$OUT/crypto.err")"
fi
dev_down
check $? "SIGINT stops dev on the copy within 60 s, no process left: $DEVSAID"

say "gex: taji plugin check on every plugins/*/ holding fixtures/"
for dir in "$ROOT"/plugins/*/; do
  [ -d "$dir/fixtures" ] || continue
  id=$(basename "$dir")
  { [ ! -f "$dir/Cargo.toml" ] || CARGO_TARGET_DIR=$TARGET cargo build --manifest-path "$dir/Cargo.toml"; } > "$OUT/check-$id.out" 2>&1 \
    && GATE_TIMING=${GATE_TIMING:-0} CARGO_TARGET_DIR=$TARGET "$KERNEL" plugin check "$dir" >> "$OUT/check-$id.out" 2>&1
  # Its exit code is its FAIL count.
  [ $? = "$(grep -c '^FAIL budget: ' "$OUT/check-$id.out")" ]
  check $? "taji plugin check plugins/$id: $(grep -E '^(PASS|FAIL|SKIP) ' "$OUT/check-$id.out" | cut -d: -f1 | paste -sd, -) $(grep -E '^FAIL |^PASS budget: ' "$OUT/check-$id.out" | paste -sd';' -)"
  # `plugin dev` plays fixtures to a backend: a window-only plugin has none.
  grep -qx '\[process\]' "$dir/taji-plugin.toml" || continue
  dev_up "$dir" "$TARGET"
  UP=$?
  check $UP "taji plugin dev plugins/$id --headless writes dev.json with no error within 120 s: $DEVSAID"
  dev_down
  DOWN=$?
  [ "$UP" != 0 ] || check $DOWN "SIGINT stops it within 60 s, no process left: $DEVSAID"
done

say "gex: a heavy shader's budget line, through taji plugin check"
HEAVY=$OUT/heavy
mkdir -p "$HEAVY/ui" \
  && cp -R "$ROOT/plugins/taji-gex/taji-plugin.toml" "$ROOT/plugins/taji-gex/fixtures" "$ROOT/plugins/taji-gex/indicators" "$ROOT/plugins/taji-gex/ui" "$HEAVY/" \
  && cp "$ROOT/ui/walk/frame/outsider/ui/heavy.ts" "$ROOT/ui/walk/frame/outsider/ui/heavy.wgsl" "$HEAVY/ui/" \
  && printf '\n[[ui.layers]]\nid = "taji-gex.heavy"\nlabel = "Heavy"\nproduct = "taji-gex.levels"\nrenderer = "ui/heavy.js"\nshader = "ui/heavy.wgsl"\nslot = "behind"\n' >> "$HEAVY/taji-plugin.toml"
check $? "taji-gex copied to $HEAVY with frame_gate's heavy builder and shader as taji-gex.heavy"
# From Taji's source tree, where draw runs.
(cd "$ROOT" && CARGO_TARGET_DIR=$TARGET "$KERNEL" plugin check "$HEAVY") > "$OUT/check-heavy.out" 2>&1
BUDGET=$(grep -E '^(PASS|FAIL|SKIP) budget' "$OUT/check-heavy.out" | grep -E 'taji-gex.heavy|^SKIP' | head -1)
case "$BUDGET" in
  "SKIP budget: no timestamp-query" | "SKIP budget: draw skipped") skip "taji plugin check of taji-gex.heavy: $BUDGET" ;;
  *)
    # <PASS|FAIL> budget: taji-gex.heavy <ms> ms a frame at <viewport> (budget <ms> ms)
    echo "$BUDGET" | awk '{ exit !($3 == "taji-gex.heavy" && $4 ~ /^[0-9.]+$/ && ($1 == "FAIL") == ($4 > $11)) }'
    check $? "taji plugin check of taji-gex.heavy times it and judges budget by that: ${BUDGET:-no budget line} $(grep -E '^FAIL draw' "$OUT/check-heavy.out")"
    ;;
esac

say "gex: a read of taji-gex.levels before its first sub, under a fresh kernel"
GEX=$OUT/gex
mkdir -p "$GEX/state" "$GEX/store" "$GEX/tajihome/skills" "$GEX/plugins/taji-gex" "$GEX/plugins/gexfeed"
cp -R "$ROOT/plugins/taji-gex/taji-plugin.toml" "$ROOT/plugins/taji-gex/SKILL.md" "$ROOT/plugins/taji-gex/levels.md" "$ROOT/plugins/taji-gex/indicators" "$ROOT/plugins/taji-gex/ui" "$TARGET/debug/taji-gex" "$GEX/plugins/taji-gex/" \
  && cp -R "$ROOT/plugins/gexfeed/." "$GEX/plugins/gexfeed/"
check $? "staged taji-gex and gexfeed under $GEX/plugins"
export TAJI_STORE_DIR=$GEX/store TAJI_HOME=$GEX/tajihome TAJI_PLUGINS=$GEX/plugins
STATE=$GEX/state
boot
said=$("$PY" - "$ROOT/engine/crates/taji/scripts" "$PORT" "$STATE" 2>&1 <<'PY'
import json, sys, time, urllib.error, urllib.parse, urllib.request
scripts, port, state = sys.argv[1:]
sys.path.insert(0, scripts)
sys.path.insert(0, f"{scripts}/../../../../packages/taji-py/src")
import taji
import wirearrow
token = open(f"{state}/wire-token").read().strip()
ITEM = urllib.parse.quote("index:$GEX")
def http(path, body=None):
    req = urllib.request.Request(f"http://127.0.0.1:{port}{path}", headers={"x-taji-token": token},
                                 data=None if body is None else json.dumps(body).encode())
    try:
        with urllib.request.urlopen(req, timeout=120) as r: return r.status, wirearrow.body(r.headers.get("content-type"), r.read())
    except urllib.error.HTTPError as e: return e.code, e.read().decode(errors="replace")[:300]
rows = lambda body: body.rows if isinstance(body, wirearrow.Arrow) else []
prefer = [http("/verb/link/prefer", {"kind": "data", "class": c, "value": ["gexfeed"]})[0] for c in ("index", "option")]
code, chain = http(f"/get/chains?symbols={ITEM}&provider=gexfeed")
# The hub holds a now read's chain on a queued store write, after its answer.
end = time.time() + 60
while True:
    levels_code, levels = http(f"/get/taji-gex.levels?symbols={ITEM}&from={int(taji.now()) - 3600}")
    if rows(levels) or time.time() > end: break
    time.sleep(1)
spots = sorted({float(r["spot"]) for r in rows(levels)})
print(f"prefer {prefer}; chains {code} {len(rows(chain))} rows; taji-gex.levels over the hour before, within 60 s: {levels_code} {len(rows(levels))} rows, spots {spots} {'' if rows(levels) else levels}")
sys.exit(0 if prefer == [200, 200] and code == 200 and rows(levels) and spots == [100.0] else 1)
PY
)
check $? "a read of a span before taji-gex.levels' first sub answers rows from held snapshots: $said"
quit

verdict
