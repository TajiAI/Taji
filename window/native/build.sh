#!/usr/bin/env bash
# Compiles haptic.mm to dist/haptic.node on macOS (arm64); elsewhere there is nothing to build.
set -euo pipefail
cd "$(dirname "$0")/.."
[[ "$(uname)" == Darwin ]] || exit 0
mkdir -p dist
clang++ -std=c++17 -fobjc-arc -shared -arch arm64 -mmacosx-version-min=26.0 -undefined dynamic_lookup \
  -I node_modules/node-api-headers/include -framework AppKit native/haptic.mm -o dist/haptic.node
