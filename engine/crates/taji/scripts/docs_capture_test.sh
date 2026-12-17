#!/usr/bin/env bash
# docs_capture.sh refuses a TAJI_PYTHON whose `sdk` resolves outside this checkout before it builds anything, and lets
# this checkout's through to its build. pnpm and cargo are stubs that record their call; needs jq.
#   bash engine/crates/taji/scripts/docs_capture_test.sh
set -euo pipefail

here="$(cd "$(dirname "$0")" && pwd)"
root="$(cd "$here/../../../.." && pwd)"
tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT
fail() { echo "docs_capture_test.sh: $*" >&2; exit 1; }

mkdir -p "$tmp/bin" "$tmp/other/src"
# shellcheck disable=SC2016 # the stub expands it
printf '#!/bin/sh\n[ "$1" = metadata ] && { echo "{\\"target_directory\\": \\"%s\\"}"; exit 0; }\necho cargo >> "%s"; exit 1\n' "$tmp/target" "$tmp/ran" > "$tmp/bin/cargo"
printf '#!/bin/sh\necho pnpm >> "%s"; exit 1\n' "$tmp/ran" > "$tmp/bin/pnpm"
chmod +x "$tmp/bin/cargo" "$tmp/bin/pnpm"

# python <dir> <sdk target>: a TAJI_PYTHON whose interpreter answers nothing and whose `sdk` links to the target.
python() {
  mkdir -p "$1"
  printf '#!/bin/sh\nexit 0\n' > "$1/python"
  chmod +x "$1/python"
  ln -s "$2" "$1/sdk"
}

python "$tmp/foreign" "$tmp/other/src"
rm -f "$tmp/ran"
status=0
out=$(PATH="$tmp/bin:$PATH" TAJI_PYTHON="$tmp/foreign" bash "$here/docs_capture.sh" docs/cookbook/examples/orderflow-heatmap 2>&1) || status=$?
[ "$status" -eq 1 ] || fail "a foreign sdk exited $status, not 1: $out"
grep -qF "$tmp/foreign/sdk" <<< "$out" || fail "a foreign sdk was not named: $out"
[ ! -e "$tmp/ran" ] || fail "a foreign sdk reached the build: $(tr '\n' ' ' < "$tmp/ran")"

python "$tmp/own" "$root/packages/taji-py/src"
rm -f "$tmp/ran"
out=$(PATH="$tmp/bin:$PATH" TAJI_PYTHON="$tmp/own" bash "$here/docs_capture.sh" docs/cookbook/examples/orderflow-heatmap 2>&1) || true
grep -qx pnpm "$tmp/ran" || fail "this checkout's sdk did not reach the build: $out"

echo "docs_capture_test.sh: ok"
