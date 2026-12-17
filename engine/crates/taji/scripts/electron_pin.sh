#!/usr/bin/env bash
set -euo pipefail

# Refuses unless window/package.json pins its Electron line's latest: a release carries that line's latest Chromium
# security drop, and moving to the next line is a deliberate bump. Needs node and npm; run from the repo root.
pin="$(node -p 'require("./window/package.json").devDependencies.electron')"
latest="$(npm view electron "dist-tags.${pin%%.*}-x-y")"
[[ $pin == "$latest" ]] || { echo "window/package.json pins electron $pin; its line's latest is $latest" >&2; exit 1; }
