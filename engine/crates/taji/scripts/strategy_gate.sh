#!/usr/bin/env bash
# The strategy gate (Contract 3's G1): a strategy proposed, armed, trading on `taji_sim`, halted, crashed and
# protected against tampering, over the wire of a booted kernel. Each row is a test of
# `engine/crates/taji-open/tests/headless/strategies.rs`, which boots `examples/headless` (the kernel with the source
# `fake` compiled in, so a strategy's bars may read it, and a `taji_sim` that fills a Market at any hour) on its own
# temp state, store and home, on a clock frozen an hour after a Friday's close. Each row copies
# `docs/plugins/examples/strategy` under `target/gate/strategy/`, its symbols `fake`'s FAKE and its Limit buy a
# Market one, builds it there, packs it into a registry signed under a throwaway key, installs it with the
# `local` token and mints a throwaway vault: only an installed package proposes. Rows: `propose` (both rows answer a
# key and a digest and read `proposed`); `arm_local` (the form read, another digest 409 `consent`, its own arms);
# `trade` (the store-only read the child's bars start with answers as of now; the armed child's market buy of FAKE
# fills once, and a child killed and restarted buys nothing more, its row still armed);
# `halt_keeps_child` (your halt holds the row, its child running; your resume arms it); `quit_parks` (the quit sends
# the child `park` before it ends); `swap` (a snapshot changed
# after arming is not started, the row held `program_changed`); `edit` (an armed `row.json` edited while Taji is
# closed fails its check at the next unlock, its child never started); `restore` (a disarmed row's `row.json` and
# `snapshot/` put back while Taji is closed arm nothing at the next unlock).
# Rows run below the wire where a booted kernel cannot show them, or only by waiting out the restart backoff:
# `crash_held` (an armed child's fifth exit in ten minutes, its 1, 2, 4 and 8 s backoffs on paused time, holds its row
# `crashed` with no sixth start), `crash_resume` (your resume starts it again), `crash_listed` (the row listed `held`
# `crashed`, and the resume route's answer); `halt_fires_exit` (its sim prices nothing, so
# no stop it holds fires: the trading root's own test holds a seat, prints through its stop and sees the position
# closed) and `park` (no wire call drops its trading root: the kernel's own test changes a credential, the lane is told
# `park`, refused 409 `parked`, then `seated`). `door` prints what the door's checks add to a place (budget: p99 1 ms),
# in this debug build; it fails only if the measurement does not run.
# Builds `examples/headless` itself; the rows build the example's copy (Cargo, offline once its crates are fetched).
# Linux and macOS: no armed child starts on Windows until its sandbox's probe (P3).
# Exit code = FAIL count.
ROOT=$(cd "$(dirname "$0")/../../../.." && pwd)
export "$(bash "$ROOT/.config/test_clock.sh")"
GATE=$(mktemp -d)
trap 'rm -rf "$GATE"' EXIT

FAILED=0
N=0
check() { # <ok?> <what>
  N=$((N + 1))
  if [ "$1" = 0 ]; then printf '%2d PASS  %s\n' "$N" "$2"
  else printf '%2d FAIL  %s\n' "$N" "$2"; FAILED=$((FAILED + 1)); fi
}
verdict() { echo; echo "VERDICT: $([ "$FAILED" = 0 ] && echo PASS || echo "FAIL ($FAILED)")"; exit "$FAILED"; }

ROWS="propose arm_local trade halt_keeps_child quit_parks swap edit restore"

(cd "$ROOT" && cargo build -p taji-open --example headless > "$GATE/build.log" 2>&1)
ok=$?
check $ok "cargo build -p taji-open --example headless"
[ $ok = 0 ] || { tail -30 "$GATE/build.log"; verdict; }

FILTERS=$(for row in $ROWS; do printf 'strategies::%s ' "$row"; done)
# shellcheck disable=SC2086 # one filter a row
(cd "$ROOT" && cargo test -p taji-open --test heavy_headless -- $FILTERS --exact --show-output > "$GATE/test.log" 2>&1)
for row in $ROWS; do
  grep -q "^test strategies::$row \.\.\. ok$" "$GATE/test.log"
  check $? "$row"
done
below() { # <row> <crate> <test> [flag]
  (cd "$ROOT" && cargo test -p "$2" --lib -- "$3" --exact --show-output ${4:-} > "$GATE/$1.log" 2>&1) \
    && grep -q "^test $3 \.\.\. ok$" "$GATE/$1.log"
  local ok=$?
  check $ok "$1 ($2 $3)"
  [ $ok = 0 ] || tail -30 "$GATE/$1.log"
}
below crash_held taji strategies::armed::heavy_children::five_exits_in_ten_minutes_hold_the_row
below crash_resume taji strategies::armed::heavy_children::resume_starts_an_off_child_again
below crash_listed taji strategies::halt::tests::a_resume_lifts_crashed_through_the_route
below halt_fires_exit taji-trading exits::tests::a_requested_halt_still_fires_a_held_stop
below park taji trading::tests::a_credential_change_parks_and_reseats
below door taji-trading strategy::tests::the_doors_checks_per_place --ignored
[ "$FAILED" = 0 ] || sed -n '/^failures:$/,/^test result/p' "$GATE/test.log"

echo
grep '^door checks per place:' "$GATE/door.log" || echo "door checks per place: not measured"
verdict
