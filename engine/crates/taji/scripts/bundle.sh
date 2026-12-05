#!/usr/bin/env bash
set -euo pipefail

# The feature plugins shipped with Taji, laid as the packages the kernel loads at boot from
# `TAJI_BUNDLED`, or the package's `plugins/` beside its `bin/` (`taji::plugin::bundled_dir`):
# <out dir>/<id>/ holds taji-plugin.toml, the program (a process plugin's) and the files
# `taji plugin dev` lays, a window half packed by ui/pack.ts. Each process plugin's workspace
# builds with the caller's cargo command, so `make bundled` (debug) and stage.sh (each OS's
# release and cross builds) share it; set CARGO_TARGET_DIR so its program lands in <cargo's
# output dir>. Needs bun and `pnpm install` done.
#   bash engine/crates/taji/scripts/bundle.sh <out dir> <cargo's output dir> <cargo build command…>  (<out dir> empty or absent)

[[ $# -ge 3 ]] || { echo "usage: bundle.sh <out dir> <cargo's output dir> <cargo build command…>" >&2; exit 1; }
mkdir -p "$1"
OUT=$(cd "$1" && pwd)
[[ -z "$(ls -A "$OUT")" ]] || { echo "bundle.sh: $OUT is not empty" >&2; exit 1; }
BUILT=$(mkdir -p "$2" && cd "$2" && pwd)
cd "$(dirname "$0")/../../../.."

# What ships: the one list.
PROCESS=(taji-gex taji-orderflow taji-darkpool)
WINDOW=(taji-sectors)

DONE=""
trap '[[ -n "$DONE" ]] || { rm -rf "${OUT:?}"/*; echo "bundle.sh: failed, nothing laid in $OUT" >&2; }' EXIT

for id in "${PROCESS[@]}" "${WINDOW[@]}"; do
    mkdir -p "$OUT/$id"
    cp "plugins/$id/taji-plugin.toml" "$OUT/$id/"
    # Every manifest's `skill` is ["SKILL.md"] or absent.
    for name in ui indicators SKILL.md; do
        [[ ! -e "plugins/$id/$name" ]] || cp -R "plugins/$id/$name" "$OUT/$id/"
    done
    if [[ -e "plugins/$id/ui/plugin.tsx" ]]; then
        bun run ui/pack.ts "plugins/$id" --out "$OUT/$id/ui"
        [[ -s "$OUT/$id/ui/index.js" ]] || { echo "bundle.sh: $OUT/$id/ui/index.js is missing after ui/pack.ts" >&2; exit 1; }
    fi
done
for id in "${PROCESS[@]}"; do
    "${@:3}" --manifest-path "plugins/$id/Cargo.toml"
    found=()
    for program in "$BUILT/$id.exe" "$BUILT/$id"; do
        [[ ! -s "$program" ]] || found+=("$program")
    done
    [[ ${#found[@]} -eq 1 ]] || { echo "bundle.sh: $BUILT holds ${#found[@]} non-empty of $id and $id.exe, not one" >&2; exit 1; }
    cp "${found[0]}" "$OUT/$id/"
done
DONE=1
