#!/usr/bin/env bash
# The fidelity check: what a change makes to the DOM of any scene, beyond what it declares.
# Builds a detached worktree of <base-rev> under <dir>, runs the base's and this tree's own `eiddump.ts` over every
# scene (`--scenes <glob>` to iterate), writes <dir>/diff.tsv (`-` base-only and `+` head-only rows of the dump, then
# its six columns, ordered by scene and path) and removes the worktree. A base without `eiddump.ts` runs this tree's.
# Both sides run here, in one run: px depend on the machine and the Chrome build.
#
#   bash ui/mock/app/eiddiff.sh <base-rev> <dir> [--scenes <glob>]
set -euo pipefail
[ $# -ge 2 ] || { echo "usage: eiddiff.sh <base-rev> <dir> [--scenes <glob>]" >&2; exit 2; }
REV=$1; DIR=$(mkdir -p "$2" && cd "$2" && pwd); shift 2
HEAD_ROOT=$(cd "$(dirname "$0")/../../.." && pwd)
BASE=$DIR/base
cleanup() { git -C "$HEAD_ROOT" worktree remove --force "$BASE" 2>/dev/null || true; }
trap cleanup EXIT

rm -rf "$BASE"; git -C "$HEAD_ROOT" worktree add --detach "$BASE" "$REV" > /dev/null
for f in play.ts eiddump.ts eidrows.ts; do
  [ -e "$BASE/ui/mock/app/$f" ] || cp "$HEAD_ROOT/ui/mock/app/$f" "$BASE/ui/mock/app/$f"
done
(cd "$BASE" && pnpm install --frozen-lockfile --offline > "$DIR/base-install.log" 2>&1)

dump() {
  local root=$1 out=$2; shift 2
  (cd "$root/ui" && bun run mock/app/eiddump.ts "$out" "$@")
}
dump "$BASE" "$DIR/base.tsv" "$@"
dump "$HEAD_ROOT" "$DIR/head.tsv" "$@"

export LC_ALL=C
rows() { tail -n +2 "$1" | sort -u; }
{
  comm -23 <(rows "$DIR/base.tsv") <(rows "$DIR/head.tsv") | sed 's/^/-\t/'
  comm -13 <(rows "$DIR/base.tsv") <(rows "$DIR/head.tsv") | sed 's/^/+\t/'
} | sort -s -t $'\t' -k2,3 > "$DIR/diff.tsv"
echo "$(wc -l < "$DIR/diff.tsv" | tr -d ' ') differing rows: $DIR/diff.tsv"
