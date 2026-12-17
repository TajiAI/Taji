#!/usr/bin/env bash
# Builds the window into dist/: the native addon, the main process and the two preloads. A packager exports
# TAJI_VERSION, the kernel's version, and it is defined into the main process as `stage.sh` defines it into the
# bridges: the window's wire client refuses a kernel whose version is not its own (`agent/src/mcp/wire.ts`).
set -euo pipefail
cd "$(dirname "$0")"
bash native/build.sh
VERSION=()
[[ -z "${TAJI_VERSION:-}" ]] || VERSION=(--define TAJI_VERSION="\"$TAJI_VERSION\"")
bun build src/main.ts --target=node --format=esm --external electron --outdir dist --asset-naming '[name].[ext]' --metafile=../target/window-main.json ${VERSION[@]+"${VERSION[@]}"}
bun build src/preload.ts --target=node --format=cjs --external electron --outfile dist/preload.cjs
bun build src/sheet-preload.ts --target=node --format=cjs --external electron --outfile dist/sheet-preload.cjs
