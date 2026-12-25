#!/usr/bin/env bash
set -euo pipefail

# The one staging every packager consumes, for one OS:
#   <dir>/bin/        the kernel, `bun` and the programs it runs (`taji-mcp.js`,
#                     `taji-link.js`, `taji-register.js`,
#                     `taji-process.js` with its declarations `taji-process.d.ts`),
#                     the sidecars `taji-tailscale` (Go) and `taji-robinhood-window` (`.exe` on Windows), on mac the Touch ID helper `taji-unlock`, and
#                     `taji-rustc/`, the compiler of a written indicator: `rustc`, its
#                     driver, LLVM and `rust-lld` from the toolchain rust-toolchain.toml pins
#                     for the package's host, and the std-less wasm32 sysroot and the SDK's rlibs
#                     and `shim.rs` the kernel's build lays (taji-script's build.rs); its
#                     share/doc/rust/, that toolchain's own notices, notices.py lays
#   <dir>/resources/  `skills/taji`, and `digest`, which the kernel compares
#                     with <taji home>/digest at a headless boot to lay each
#                     top-level directory there (`taji::resources`)
#   <dir>/python/     CPython and the first-party environment for the OS, the
#                     interpreter the kernel's Python processes run, outside the
#                     digest, laid by python.sh, which puts `uv` in bin/ and
#                     writes python/THIRD-PARTY.md and python/licenses/ (its notices),
#                     and the Python checkers' environment (ruff, ty)
#   <dir>/bun/envs/<sha256 of engine/crates/taji-host/checkers/bun.lock>/node_modules/
#                     the TypeScript checkers (tsc, Biome, React's types), that lock's packages for the OS laid flat:
#                     carried with python/'s, a write declaring no package lays nothing
#   <dir>/plugins/    the bundled feature plugins, laid by bundle.sh, read in place by the kernel: outside the digest
#   <dir>/indicators/ the bundled plugins' indicator modules, as a headless boot of the staged kernel on a fresh state
#                     wrote them to its cache, read by the kernel after its own (`taji_script::set_cache`), so a new
#                     install or update runs no rustc for them; where the stage cross-builds and cannot run that kernel,
#                     the host's compiler lays them under the same names (`taji_script::lay`)
#   <dir>/NOTICE, LICENSE-APACHE  the root's; THIRD_PARTY_NOTICES, which names every file in bin/ (every TypeScript
#                     plugin reads all of bin/, so it holds only what the release ships publicly: `check` refuses any other)
#                     and plugins/ and the window's bundle, written by notices.py
#                     (needs cargo-about: `cargo install --locked --features cli cargo-about`, and curl)
#   <dir>/commit      TAJI_COMMIT, else this checkout's HEAD, `-dirty` appended when tracked files differ from it
# `mac` builds on a Mac; `linux` on Linux, or from a Mac through cargo-zigbuild
# (glibc 2.39 floor: Debian 13, Ubuntu 24.04 and later); `windows` cross-builds
# from Linux or a Mac through cargo-xwin (`cargo install cargo-xwin`, clang-cl
# 19 or later beside it, the MSVC STL's floor: `brew install llvm lld`, found off PATH, or LLVM's release tarball on
# Linux). The mac arm signs `taji`, `bun`, `taji-tailscale`, `taji-robinhood-window`, `taji-unlock`, `taji-rustc/`'s binaries and the plugins' programs ad-hoc.
# The kernel is built with TAJI_UPDATE_URL set to GitHub's latest-release API
# (`taji::update`), the page its update notice asks, unless the caller sets
# TAJI_UPDATE_URL (even empty); a source build has none.
# A composer stages its own kernel: TAJI_KERNEL_MANIFEST names its workspace's
# Cargo.toml (an absolute path) and TAJI_KERNEL_PACKAGE the package there whose
# binary, named as the package, is staged as `taji` and whose crates, at that
# workspace's Cargo.lock, the notices cover. Its unpublished crates (`publish =
# false`) are its own, so cargo-about leaves them out of that kernel's listing
# and no other. It builds into this tree's target/ unless CARGO_TARGET_DIR is
# set; `kernel` prints what a stage would build.
#   bash engine/crates/taji/scripts/stage.sh <mac|windows|linux> <dir>  (<dir> empty or absent)
#   bash engine/crates/taji/scripts/stage.sh digest <dir>                (a resources dir's digest)
#   bash engine/crates/taji/scripts/stage.sh check <dir>                 (a staged tree's notices, each missing one named, a mac tree without `bin/taji-unlock`, a carried checker missing or unnamed, and each Taji-built .exe importing the VC++ redistributable; exit 1 if any)
#   bash engine/crates/taji/scripts/stage.sh kernel                      (the kernel a stage builds: cargo's arguments, the binary, its manifest and lock, cargo-about's config)
# The digest: the sha256, lowercase hex, over every regular file under
# resources/ but `digest` itself, in `LC_ALL=C sort` order of its path relative
# to resources/, feeding each file's path (forward slashes), a NUL, then its
# bytes. `taji::resources::digest` is the same definition; its test pins both.

ROOT=$(cd "$(dirname "$0")/../../../.." && pwd)
sha256() { # stdin → its sha256, lowercase hex
    if command -v sha256sum > /dev/null; then sha256sum; else shasum -a 256; fi | cut -d' ' -f1
}
digest() { # <resources dir>
    (cd "$1" && find . -type f ! -path ./digest | sed 's#^\./##' | LC_ALL=C sort |
        while IFS= read -r f; do
            printf '%s\0' "$f"
            cat -- "$f"
        done | sha256)
}

check() { # <staged dir>
    local missing=0 f
    for f in NOTICE LICENSE-APACHE THIRD_PARTY_NOTICES; do
        [[ -s "$1/$f" ]] || { echo "stage.sh check: $f is missing or empty" >&2; missing=1; }
    done
    # A bin/ file's name stands in the notices as `bin/<name>` closed by a comma, a parenthesis or a space, so
    # `bin/taji` is not satisfied by `bin/taji-tailscale`.
    for f in "$1"/bin/*; do
        f=$(basename "$f")
        [[ $f == *-COPYING || $f == *-SOURCE ]] && continue
        grep -Eq "bin/${f%.exe}([,) ]|$)" "$1/THIRD_PARTY_NOTICES" 2> /dev/null ||
            { echo "stage.sh check: bin/$f is named by no block of THIRD_PARTY_NOTICES" >&2; missing=1; }
    done
    if [[ $(head -c 4 "$1/bin/taji" 2> /dev/null) == $'\xcf\xfa\xed\xfe' && ! -f "$1/bin/taji-unlock" ]]; then
        echo "stage.sh check: bin/taji-unlock is missing: the Mach-O kernel unlocks by Touch ID through it" >&2
        missing=1
    fi
    # A bundled plugin's program and packed window half, by the same rule.
    local d id
    for d in "$1"/plugins/*/; do
        [[ -d $d ]] || continue
        id=$(basename "$d")
        if [[ -e $d$id || -e $d$id.exe ]]; then
            grep -Eq "plugins/$id/$id([,) ]|$)" "$1/THIRD_PARTY_NOTICES" 2> /dev/null ||
                { echo "stage.sh check: plugins/$id/$id is named by no block of THIRD_PARTY_NOTICES" >&2; missing=1; }
        fi
        if [[ -e ${d}ui/index.js ]]; then
            grep -Eq "plugins/$id/ui/index\\.js([,) ]|$)" "$1/THIRD_PARTY_NOTICES" 2> /dev/null ||
                { echo "stage.sh check: plugins/$id/ui/index.js is named by no block of THIRD_PARTY_NOTICES" >&2; missing=1; }
        fi
    done
    # A clean Windows has no VC++ redistributable: a PE names each DLL it imports in plain bytes.
    for f in "$1"/bin/taji.exe "$1"/bin/taji-tailscale.exe "$1"/bin/taji-robinhood-window.exe "$1"/plugins/*/*.exe; do
        [[ -f $f ]] || continue
        ! LC_ALL=C grep -aiqE '(vcruntime|msvcp)[0-9_a-z]*\.dll' "$f" ||
            { echo "stage.sh check: ${f#"$1"/} imports the VC++ redistributable" >&2; missing=1; }
    done
    # A write's checkers, under the environments' names the kernel computes, each named by the notices as `checkers/<name>`.
    local py bun pair name found
    py=python/envs/$(sha256 < "$ROOT/substrate/taji-python/checkers.lock")
    bun=bun/envs/$(sha256 < "$ROOT/engine/crates/taji-host/checkers/bun.lock")/node_modules
    for pair in "ruff:$py/bin/ruff" "ty:$py/bin/ty" "biome:$bun/@biomejs/cli-*/biome" "tsc:$bun/@typescript/typescript-*/lib/tsc"; do
        name=${pair%%:*} found=""
        for f in "$1"/${pair#*:} "$1"/${pair#*:}.exe; do [[ -f $f ]] && found=1; done
        [[ -n $found ]] || { echo "stage.sh check: ${pair#*:} is missing: the $name checker" >&2; missing=1; }
        grep -Eq "checkers/$name([,) ]|$)" "$1/THIRD_PARTY_NOTICES" 2> /dev/null ||
            { echo "stage.sh check: checkers/$name is named by no block of THIRD_PARTY_NOTICES" >&2; missing=1; }
    done
    grep -qF "Taji.app (the window)" "$1/THIRD_PARTY_NOTICES" 2> /dev/null ||
        { echo "stage.sh check: THIRD_PARTY_NOTICES has no block for Taji.app (the window)" >&2; missing=1; }
    # The Python runtime's notices, python.sh's. Windows' interpreter is python.org's: no PBS texts, and its lxml links no libiconv.
    local py=(python/THIRD-PARTY.md python/licenses/CPython-incorporated.txt python/licenses/curl_cffi-NOTICES.txt)
    if [[ ! -e "$1/bin/taji.exe" ]]; then
        py+=(python/licenses/libiconv-SOURCE python/licenses/LICENSE.{libffi,expat,mpdecimal,zstd,openssl-3}.txt)
        grep -q "GNU LESSER GENERAL PUBLIC LICENSE" "$1/python/licenses/LGPL-2.1.txt" 2> /dev/null ||
            { echo "stage.sh check: python/licenses/LGPL-2.1.txt is not the LGPL text" >&2; missing=1; }
    fi
    for f in "${py[@]}"; do
        [[ -s "$1/$f" ]] || { echo "stage.sh check: $f is missing or empty" >&2; missing=1; }
    done
    return $missing
}

# Sets KERNEL (cargo's arguments), KERNEL_BIN (the built binary), KERNEL_CRATE (its manifest), KERNEL_LOCK and
# KERNEL_ABOUT (what its cargo-about config adds to about.toml); run at the repo root.
kernel() {
    KERNEL=(-p taji-open) KERNEL_BIN=taji KERNEL_CRATE=engine/crates/taji-open/Cargo.toml KERNEL_LOCK=Cargo.lock KERNEL_ABOUT=""
    if [[ -z "${TAJI_KERNEL_MANIFEST:-}" ]]; then
        [[ -z "${TAJI_KERNEL_PACKAGE:-}" ]] || { echo "stage.sh: TAJI_KERNEL_PACKAGE is set: TAJI_KERNEL_MANIFEST names its workspace's Cargo.toml" >&2; exit 1; }
        return
    fi
    [[ -n "${TAJI_KERNEL_PACKAGE:-}" ]] || { echo "stage.sh: TAJI_KERNEL_MANIFEST is set: TAJI_KERNEL_PACKAGE names the package to stage" >&2; exit 1; }
    [[ $TAJI_KERNEL_MANIFEST == /* && -f $TAJI_KERNEL_MANIFEST ]] ||
        { echo "stage.sh: TAJI_KERNEL_MANIFEST is not an absolute path to a Cargo.toml: $TAJI_KERNEL_MANIFEST" >&2; exit 1; }
    KERNEL=(--manifest-path "$TAJI_KERNEL_MANIFEST" -p "$TAJI_KERNEL_PACKAGE") KERNEL_BIN=$TAJI_KERNEL_PACKAGE
    KERNEL_LOCK=$(dirname "$TAJI_KERNEL_MANIFEST")/Cargo.lock
    [[ -f $KERNEL_LOCK ]] || { echo "stage.sh: TAJI_KERNEL_MANIFEST is not a workspace's Cargo.toml: no $KERNEL_LOCK" >&2; exit 1; }
    KERNEL_ABOUT='private = { ignore = true }'
    KERNEL_CRATE=$(cargo metadata --locked --manifest-path "$TAJI_KERNEL_MANIFEST" --no-deps --format-version 1 |
        python3 -I -c 'import json, sys; print(next((p["manifest_path"] for p in json.load(sys.stdin)["packages"] if p["name"] == sys.argv[1]), ""))' "$TAJI_KERNEL_PACKAGE")
    [[ -n $KERNEL_CRATE ]] || { echo "stage.sh: $TAJI_KERNEL_MANIFEST has no package $TAJI_KERNEL_PACKAGE" >&2; exit 1; }
}

usage() { echo "usage: stage.sh <mac|windows|linux> <dir> | stage.sh digest|check <dir> | stage.sh kernel" >&2; exit 1; }
OS=${1:-}
if [[ $OS == kernel ]]; then
    cd "$(dirname "$0")/../../../.."
    kernel
    printf 'build: %s\nbinary: %s\nmanifest: %s\nlock: %s\nabout: %s\n' "${KERNEL[*]}" "$KERNEL_BIN" "$KERNEL_CRATE" "$KERNEL_LOCK" "about.toml${KERNEL_ABOUT:+, $KERNEL_ABOUT}"
    exit
fi
[[ -n "${2:-}" ]] || usage
if [[ $OS == digest || $OS == check ]]; then
    $OS "$2"
    exit
fi
BUN_VERSION="1.5.0"
case "$OS:$(uname -s):$(uname -m)" in
    mac:Darwin:arm64)
        BUN_PKG=bun-darwin-aarch64 EXE=""
        BUN_SHA512="sha512-4TxAYZCfVYcbjWLSCJQHnSHy6MO+XcVeyntguKYiUZfuYsQAVb3M0urLb4e6GkUosL6r3hfbZUwvjKTiG3uNNQ==" ;;
    linux:Linux:x86_64 | linux:Darwin:arm64)
        BUN_PKG=bun-linux-x64 EXE=""
        BUN_SHA512="sha512-D42dKQKqEJGGJ7ECSHkF8BV2M/nTP6ZJPr1p1ph3LHo79R4WPicLRDewd9O7yLRnExExNmr033YebWE8INHAPg==" ;;
    windows:*)
        BUN_PKG=bun-windows-x64 EXE=.exe
        BUN_SHA512="sha512-9iCXtcNoh0fpbjttB6ee1m2nAJ2RNQSWbL4gW9DYW5NQfn61Twx/y3E3Ht5vlyD5eN3DKd5DaNJjkhy/IZ3+Fg==" ;;
    mac:* | linux:*) echo "stage.sh $OS builds on that OS's own host (Apple Silicon, Linux x64); this is $(uname -s) $(uname -m)" >&2; exit 1 ;;
    *) usage ;;
esac
for tool in cargo-about pnpm python3 bun; do
    command -v "$tool" > /dev/null || { echo "$tool is not on PATH" >&2; exit 1; }
done
HOST_BUN="$(bun --version)"
[[ $HOST_BUN == "$BUN_VERSION" ]] ||
    { echo "stage.sh expects bun $BUN_VERSION (.mise.toml), found $HOST_BUN" >&2; exit 1; }
if [[ $OS == windows ]]; then
    command -v cargo-xwin > /dev/null || { echo "cargo-xwin is not on PATH" >&2; exit 1; }
    # Homebrew's llvm and lld are keg-only, so off PATH; 21 first, the version release builds use.
    if ! command -v clang-cl > /dev/null && command -v brew > /dev/null; then
        BREW=$(brew --prefix)/opt
        for v in @21 ""; do
            [[ -x $BREW/llvm$v/bin/clang-cl && -x $BREW/lld$v/bin/lld-link ]] || continue
            PATH="$BREW/llvm$v/bin:$BREW/lld$v/bin:$PATH"
            break
        done
    fi
    CLANG=$({ clang-cl --version 2> /dev/null || true; } | sed -n 's/.*clang version \([0-9]*\).*/\1/p' | head -1)
    (( ${CLANG:-0} >= 19 )) || { echo "clang-cl on PATH is ${CLANG:-missing}; the MSVC STL needs 19 or later" >&2; exit 1; }
fi
if [[ $OS == linux ]]; then
    for tool in perl make; do
        command -v "$tool" > /dev/null || { echo "$tool is not on PATH" >&2; exit 1; }
    done
    if [[ $(uname -s) != Linux ]]; then
        for tool in zig cargo-zigbuild; do
            command -v "$tool" > /dev/null || { echo "$tool is not on PATH (brew install zig cargo-zigbuild)" >&2; exit 1; }
        done
        # An older zig's clang builds without evex512, which OpenSSL 4.1's AVX-512 code needs.
        ZIG=$(zig version)
        [[ $(printf '0.17\n%s\n' "$ZIG" | sort -V | head -1) == 0.17 ]] ||
            { echo "zig on PATH is $ZIG; OpenSSL 4.1 needs 0.17 or later (brew upgrade zig)" >&2; exit 1; }
    fi
fi
mkdir -p "$2"
DIR=$(cd "$2" && pwd)
[[ -z "$(ls -A "$DIR")" ]] || { echo "stage.sh: $DIR is not empty" >&2; exit 1; }

cd "$(dirname "$0")/../../../.."
VERSION=${TAJI_VERSION:-$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)}
[[ -n "$VERSION" ]] || { echo "no [workspace.package] version in Cargo.toml" >&2; exit 1; }
kernel

# beside <function>: runs it beside what follows, its output kept for `landed`. Niced, it takes the cores the kernel's
# build leaves idle; a process group of its own (`set -m`) lets the trap end every program under it.
BESIDE=() BESIDE_PIDS=()
beside() {
    set -m
    "$1" > "$META/$1.log" 2>&1 < /dev/null &
    set +m
    BESIDE+=("$1") BESIDE_PIDS+=($!)
    renice -n 10 -g $! > /dev/null 2>&1 || true
}
# Waits for each `beside` in turn and prints its output; the first that failed fails the stage.
landed() {
    local i failed
    for i in "${!BESIDE[@]}"; do
        failed=""
        wait "${BESIDE_PIDS[$i]}" || failed=1
        echo "stage.sh: ${BESIDE[$i]}"
        cat "$META/${BESIDE[$i]}.log"
        [[ -z $failed ]] || { echo "stage.sh: ${BESIDE[$i]} failed" >&2; exit 1; }
    done
}
# Ends each `beside` still running, and returns once its programs are gone: none writes into a stage being removed.
end_beside() {
    local pid
    for pid in $(jobs -rp); do
        kill -- "-$pid" 2> /dev/null || continue
        while kill -0 -- "-$pid" 2> /dev/null; do sleep 0.1; done
    done
}

# A failed stage leaves nothing a packager could pick up half-made.
DONE=""
NOTICES=(NOTICE LICENSE-APACHE THIRD_PARTY_NOTICES)
META=$(mktemp -d)
trap 'end_beside; rm -rf "$META"; [[ -n "$DONE" ]] || { rm -rf "$DIR/bin" "$DIR/resources" "$DIR/python" "$DIR/bun" "$DIR/plugins" "$DIR/indicators" "$DIR/commit" "${NOTICES[@]/#/$DIR/}"; echo "stage.sh: failed, nothing staged in $DIR" >&2; }' EXIT
mkdir -p "$DIR/bin" "$DIR/resources/skills" "$DIR/indicators"

# The web UI's bundle is embedded in the kernel, so the page is built first.
# A box with bun and no node runs vite through bun.
if command -v npx > /dev/null; then
    (cd ui && npx --no-install vite build)
else
    (cd ui && bun node_modules/vite/bin/vite.js build)
fi
[[ -f ui/dist/index.html ]] || { echo "ui/dist/index.html is missing: the page did not build" >&2; exit 1; }
# The window's main.js bundles npm packages, which its build's metafile names for the notices.
pnpm --filter @taji/window build

# Source paths are baked into panics and debug info; remapped, the binary names
# no builder's home. CARGO_ENCODED_RUSTFLAGS (0x1f-separated) keeps a checkout path
# holding a space in one flag; the Windows branch passes the same flags through --config.
if [[ -n ${CARGO_ENCODED_RUSTFLAGS:-} ]]; then
    REMAP="$CARGO_ENCODED_RUSTFLAGS"$'\x1f'
else
    read -ra CALLER_FLAGS <<< "${RUSTFLAGS:-}"
    REMAP=""
    for f in ${CALLER_FLAGS[@]+"${CALLER_FLAGS[@]}"}; do REMAP+="$f"$'\x1f'; done
fi
REMAP+="--remap-path-prefix=$HOME=~"$'\x1f'"--remap-path-prefix=$PWD=taji"
# The same remap for the C and C++ crates (bundled duckdb bakes `__FILE__`); cc appends these to each target's flags.
if [[ $OS == windows ]]; then
    # clang-cl ignores a GCC flag not given as /clang:. cargo-xwin adds CL_FLAGS to the target's C and C++ flags
    # alone: in CFLAGS, a host build script's compiler would read /clang: as a file.
    export CL_FLAGS="${CL_FLAGS:+$CL_FLAGS }/clang:-ffile-prefix-map=$HOME=~ /clang:-ffile-prefix-map=$PWD=taji"
else
    export CFLAGS="${CFLAGS:+$CFLAGS }-ffile-prefix-map=$HOME=~ -ffile-prefix-map=$PWD=taji"
    export CXXFLAGS="${CXXFLAGS:+$CXXFLAGS }-ffile-prefix-map=$HOME=~ -ffile-prefix-map=$PWD=taji"
fi
export TAJI_UPDATE_URL=${TAJI_UPDATE_URL-https://api.github.com/repos/TajiAI/Taji/releases/latest}
# Absolute and exported, so the plugin workspaces build into it too.
TARGET_DIR=$(mkdir -p "${CARGO_TARGET_DIR:-target}" && cd "${CARGO_TARGET_DIR:-target}" && pwd)
export CARGO_TARGET_DIR=$TARGET_DIR
# CARGO builds for this OS, the kernel and the plugins alike (so the remap reaches both); OUTDIR is its release dir.
if [[ $OS == windows ]]; then
    # cargo-xwin rebuilds the target's RUSTFLAGS as one space-split string, so a flag holding a
    # space fails there; --config's array keeps each flag whole and cargo joins it with xwin's.
    CFG="target.x86_64-pc-windows-msvc.rustflags=["
    while IFS= read -r -d $'\x1f' f; do CFG+="'$f',"; done <<< "$REMAP"$'\x1f'
    export XWIN_VERSION="${XWIN_VERSION:-17}" XWIN_SDK_VERSION="${XWIN_SDK_VERSION:-10.0.26100}" \
        XWIN_CRT_VERSION="${XWIN_CRT_VERSION:-14.44.17.14}"
    # tracelogging (mxc-sdk's ETW) links OneCore_apiset.lib; the SDK ships OneCore_apiset.Lib, and on a
    # case-sensitive disk xwin's symlinks add only onecore_apiset.lib.
    if [[ $(uname -s) == Linux ]]; then
        cargo xwin cache xwin
        ln -sf OneCore_apiset.Lib "${XDG_CACHE_HOME:-$HOME/.cache}/cargo-xwin/xwin/sdk/lib/um/x86_64/OneCore_apiset.lib"
    fi
    CARGO=(env -u CARGO_ENCODED_RUSTFLAGS -u RUSTFLAGS cargo xwin build --locked --release --target x86_64-pc-windows-msvc --config "$CFG]")
    OUTDIR=$TARGET_DIR/x86_64-pc-windows-msvc/release
elif [[ $OS == linux && $(uname -s) != Linux ]]; then
    CARGO=(env CARGO_ENCODED_RUSTFLAGS="$REMAP" cargo zigbuild --locked --release --target x86_64-unknown-linux-gnu.2.39)
    OUTDIR=$TARGET_DIR/x86_64-unknown-linux-gnu/release
else
    CARGO=(env CARGO_ENCODED_RUSTFLAGS="$REMAP" cargo build --locked --release)
    OUTDIR=$TARGET_DIR/release
fi
# What needs no kernel runs beside the kernel's build.
lay_python() {
    NOTICE_INPUTS="$META" bash engine/crates/taji/scripts/python.sh "$OS" "$DIR"
    # uv's own crates: python.sh leaves its source in $META.
    cargo about generate --format json -c about.toml -m "$META"/uv-*/crates/uv/Cargo.toml --locked --fail -o "$META/uv.json"
}
lay_bun() {
    # One pinned, integrity-checked Bun runtime per target.
    curl -fsSL --retry 5 --retry-all-errors "https://registry.npmjs.org/@oven/${BUN_PKG}/-/${BUN_PKG}-${BUN_VERSION}.tgz" -o "$META/${BUN_PKG}.tgz"
    GOT_SHA512="sha512-$(python3 -I -c 'import base64, hashlib, sys; print(base64.b64encode(hashlib.sha512(open(sys.argv[1], "rb").read()).digest()).decode())' "$META/${BUN_PKG}.tgz")"
    [[ $GOT_SHA512 == "$BUN_SHA512" ]] ||
        { echo "stage.sh: @oven/${BUN_PKG}@${BUN_VERSION} integrity mismatch: got $GOT_SHA512" >&2; exit 1; }
    mkdir -p "$META/$BUN_PKG"
    tar -xzf "$META/${BUN_PKG}.tgz" -C "$META/$BUN_PKG" "package/bin/bun$EXE"
    cp "$META/$BUN_PKG/package/bin/bun$EXE" "$DIR/bin/bun$EXE"
    chmod 0755 "$DIR/bin/bun$EXE"
    # The TypeScript checkers: the lock's packages with no `os`, and those for this OS but musl's, each checked against the
    # lock's sha512 and laid flat, as Bun's isolated layout is links, which packager's copy makes absolute.
    case $OS in
        mac) NODE=darwin/arm64 ;;
        linux) NODE=linux/x64 ;;
        windows) NODE=win32/x64 ;;
    esac
    CHECKERS=engine/crates/taji-host/checkers/bun.lock
    python3 -I - "$CHECKERS" "$DIR/bun/envs/$(sha256 < "$CHECKERS")/node_modules" "$NODE" << 'PY'
import base64, hashlib, io, json, re, subprocess, sys, tarfile
from pathlib import Path

lock, out, node = sys.argv[1:]
os_name, cpu = node.split("/")
for spec, _, meta, integrity in json.loads(re.sub(r",(\s*[}\]])", r"\1", open(lock).read()))["packages"].values():
    if "os" in meta and (meta["os"], meta.get("cpu")) != (os_name, cpu) or meta.get("libc") == "musl":
        continue
    name, version = spec.rsplit("@", 1)
    url = f"https://registry.npmjs.org/{name}/-/{name.split('/')[-1]}-{version}.tgz"
    data = subprocess.run(["curl", "-fsSL", url], capture_output=True, check=True).stdout
    if "sha512-" + base64.b64encode(hashlib.sha512(data).digest()).decode() != integrity:
        sys.exit(f"stage.sh: {url} is not the lock's {integrity}")
    with tarfile.open(fileobj=io.BytesIO(data)) as tar:
        for member in tar.getmembers():
            member.name = member.name.partition("/")[2]
            if member.name:
                tar.extract(member, Path(out, name), filter="data")
PY
}
lay_sidecar() {
    # The sidecar cross-builds from any host: static, and go.mod's `go` line is the floor an older go downloads.
    case $OS in
        mac) GOT=darwin/arm64 ;;
        linux) GOT=linux/amd64 ;;
        windows) GOT=windows/amd64 ;;
    esac
    # The modules linked for this target, then the toolchain whose standard library and runtime are in the binary.
    (cd plugins/tailscale/sidecar && export CGO_ENABLED=0 GOOS=${GOT%/*} GOARCH=${GOT#*/} &&
        go build -trimpath -ldflags='-s -w' -o "$DIR/bin/taji-tailscale$EXE" . &&
        { go list -deps -f '{{with .Module}}{{if not .Main}}{{.Path}}{{"\t"}}{{.Version}}{{"\t"}}{{.Dir}}{{end}}{{end}}' . | sort -u
          printf 'go\t%s\t%s\n' "$(go env GOVERSION)" "$(go env GOROOT)"; } > "$META/taji-tailscale.go")
}
list_crates() {
    # A composer's own crates state no licence about.toml accepts: its kernel's config is about.toml under one more
    # top-level key, and uv's and each plugin's listing keep about.toml as it is.
    { printf '%s\n' "$KERNEL_ABOUT"; cat about.toml; } > "$META/about.toml"
    cargo about generate --format json -c "$META/about.toml" -m "$KERNEL_CRATE" --locked --fail -o "$META/rust.json"
    programs=$(bash engine/crates/taji/scripts/bundle.sh programs)
    for id in $programs; do
        cargo about generate --format json -c about.toml -m "plugins/$id/Cargo.toml" --locked --fail -o "$META/plugin-$id.json"
    done
    cargo about generate --format json -c about.toml -m plugins/robinhood-agentic/window-helper/Cargo.toml --locked --fail -o "$META/window-helper.json"
    # The checkers' crates, off their release sources (PyPI's sdists trim the workspace, which --locked refuses): each laid in
    # $META/checkers/<name>-<version>/ for its own licences, its listing $META/checkers/<name>.json.
    { cat about.toml; printf '\n[%s]\naccepted = ["%s"]\n' terminfo WTFPL unicode-ident Unicode-DFS-2016 \
        ruff_unicode_names2 Unicode-DFS-2016 libcst PSF-2.0; } > "$META/checkers-about.toml"
    while read -r name version strip manifest sha url; do
        src=$META/checkers/$name-$version
        mkdir -p "$src"
        curl -fsSL --retry 5 --retry-all-errors "$url" -o "$META/checkers/$name.tar.gz"
        [[ $(sha256 < "$META/checkers/$name.tar.gz") == "$sha" ]] || { echo "stage.sh: $url's sha256 is not $sha" >&2; exit 1; }
        tar -xzf "$META/checkers/$name.tar.gz" -C "$src" --strip-components "$strip"
        cargo about generate --format json -c "$META/checkers-about.toml" -m "$src/$manifest" --locked --fail -o "$META/checkers/$name.json" < /dev/null
    done << 'SOURCES'
ruff 0.17.8 1 crates/ruff/Cargo.toml 82306349ee9bd3229e85bc2f9f506a4ddb792da614584b84e0d8b28663b3157e https://github.com/astral-sh/ruff/releases/download/0.17.8/source.tar.gz
ty 1.5.0 0 ruff/crates/ty/Cargo.toml 79eafb83b196babc660f538435de1db18919966d9a77f1e1684b49f4787842ca https://github.com/astral-sh/ty/releases/download/1.5.0/source.tar.gz
biome 2.6.12 1 crates/biome_cli/Cargo.toml cc09654435a55849d9852af815674501778fa4eb5616f464404ec70e6b537c1e https://github.com/biomejs/biome/archive/refs/tags/%40biomejs%2Fbiome%402.6.12.tar.gz
SOURCES
}
for step in lay_python lay_bun lay_sidecar list_crates; do beside $step; done
"${CARGO[@]}" "${KERNEL[@]}"
cp "$OUTDIR/$KERNEL_BIN$EXE" "$DIR/bin/taji$EXE"
"${CARGO[@]}" -p taji-robinhood-window
cp "$OUTDIR/taji-robinhood-window$EXE" "$DIR/bin/"
# The compiler bundle `taji-script`'s rustc.rs finds beside the kernel (M7i decision 4), from the pinned toolchain for the
# package's host, whichever host stages it: rustc, its driver, LLVM (linked into the driver on Windows) and rust-lld.
case $OS in
    mac) HOST=aarch64-apple-darwin RUSTC_FILES="bin/rustc lib/librustc_driver-*.dylib lib/libLLVM.dylib" ;;
    linux) HOST=x86_64-unknown-linux-gnu RUSTC_FILES="bin/rustc lib/librustc_driver-*.so lib/libLLVM.so.*" ;;
    windows) HOST=x86_64-pc-windows-msvc RUSTC_FILES="bin/rustc.exe bin/*.dll" ;;
esac
RUST=$(sed -n 's/^channel = "\(.*\)"/\1/p' rust-toolchain.toml)-$HOST
rustup toolchain install "$RUST" --profile minimal --force-non-host
TOOLCHAIN=$(dirname "$(dirname "$(rustup which --toolchain "$RUST" "rustc$EXE")")")
# Globbed in the toolchain, so unquoted.
(cd "$TOOLCHAIN" && for f in $RUSTC_FILES "lib/rustlib/$HOST/bin/rust-lld$EXE"; do
    [[ -f $f ]] || { echo "stage.sh: the $RUST toolchain has no $f" >&2; exit 1; }
    mkdir -p "$DIR/bin/taji-rustc/$(dirname "$f")"
    cp "$f" "$DIR/bin/taji-rustc/$f"
done)
for d in lib/rustlib/wasm32-unknown-unknown taji; do
    mkdir -p "$DIR/bin/taji-rustc/$(dirname "$d")"
    cp -R "$OUTDIR/taji-rustc/$d" "$DIR/bin/taji-rustc/$d"
done
cp -R "$TOOLCHAIN/share/doc/rust" "$META/rust-doc"
bash engine/crates/taji/scripts/bundle.sh "$DIR/plugins" "$OUTDIR" "${CARGO[@]}"
# The programs bin/bun runs: self-contained minified bundles (no shebang, mode 0644); bundle.ts stubs unshipped optional
# imports and refuses external ones. TAJI_VERSION is the kernel's version, defined into each.
for pair in taji-mcp:agent/src/mcp/stdio.ts taji-link:agent/src/mcp/link.ts taji-register:agent/src/register.ts \
    taji-process:packages/taji-ts/boot.ts; do
    name=${pair%%:*}
    bun engine/crates/taji/scripts/bundle.ts "${pair#*:}" "$DIR/bin/$name.js" "TAJI_VERSION=$VERSION"
    mv "$DIR/bin/$name.js.meta.json" "$META/$name.json"
done
# What a written TypeScript plugin's type check reads for `@taji/process`.
cp packages/taji-ts/process.d.ts "$DIR/bin/taji-process.d.ts"
# The Makefile's `unlock` recipe.
if [[ $OS == mac ]]; then
    xcrun swiftc -O -target arm64-apple-macos26.0 engine/crates/taji/unlock/taji-unlock.swift -o "$DIR/bin/taji-unlock"
fi
landed
for f in "taji$EXE" "bun$EXE" "taji-tailscale$EXE" "taji-robinhood-window$EXE" taji-mcp.js taji-link.js taji-register.js \
    taji-process.js taji-process.d.ts; do
    [[ -s "$DIR/bin/$f" ]] || { echo "bin/$f is missing or empty: its build failed" >&2; exit 1; }
done
if [[ $OS == mac ]]; then
    # Bun's own entitlements and hardened runtime kept: under seatbelt, JIT memory without allow-jit is refused and a
    # `[process.bun]` plugin dies before its hello.
    codesign --force -s - --preserve-metadata=entitlements,flags "$DIR/bin/bun"
    for bin in taji taji-tailscale taji-robinhood-window taji-unlock; do
        codesign --force -s - "$DIR/bin/$bin"
    done
    for bin in taji bun taji-tailscale taji-robinhood-window taji-unlock; do
        codesign --verify --strict "$DIR/bin/$bin"
    done
    [[ $(codesign -d --entitlements - "$DIR/bin/bun" 2> /dev/null) == *com.apple.security.cs.allow-jit* ]] ||
        { echo "stage.sh: bin/bun lacks com.apple.security.cs.allow-jit" >&2; exit 1; }
    for f in "$DIR"/bin/taji-rustc/bin/rustc "$DIR"/bin/taji-rustc/lib/*.dylib "$DIR/bin/taji-rustc/lib/rustlib/$HOST/bin/rust-lld"; do
        codesign --force -s - "$f"
        codesign --verify --strict "$f"
    done
    for d in "$DIR"/plugins/*/; do
        program="$d$(basename "$d")"
        [[ -f $program ]] || continue
        codesign --force -s - "$program"
        codesign --verify --strict "$program"
    done
fi

# The bundled plugins' indicators, compiled by the staged kernel itself so their names are the ones it looks up.
if [[ $OS == mac || ($OS == linux && $(uname -s) == Linux) ]]; then
    source engine/crates/taji/scripts/boot.sh
    BOOT=$(mktemp -d)
    mkdir -p "$BOOT/state" "$BOOT/store" "$BOOT/home" "$BOOT/user"
    taji_boot "$BOOT/state" "$BOOT/boot.log" env HOME="$BOOT/user" USERPROFILE="$BOOT/user" TAJI_STORE_DIR="$BOOT/store" \
        TAJI_HOME="$BOOT/home" TAJI_NO_UPDATE_CHECK=1 TAJI_NO_REPORT=1 "$DIR/bin/taji" ||
        { echo "stage.sh: the staged kernel did not boot" >&2; exit 1; }
    kill "$PID"
    wait "$PID" || true
    cp "$BOOT"/state/indicators/cache/*.wasm "$DIR/indicators/" ||
        { echo "stage.sh: the staged kernel compiled no bundled indicator" >&2; exit 1; }
    rm -rf "$BOOT"
else
    # The cross build's taji-rustc/ runs the host's compiler over the `taji/` the package carries: the target's kernel,
    # its rustc the same release, computes the names it lays.
    cargo run --locked --release -q -p taji-script --bin taji-lay-indicators -- \
        "$OUTDIR/taji-rustc" "$DIR/indicators" "$DIR"/plugins/*/indicators/*.rs
fi

# A release build sets TAJI_COMMIT to the tagged commit.
printf '%s\n' "${TAJI_COMMIT:-$(git rev-parse HEAD)$(git diff --quiet HEAD || echo -dirty)}" > "$DIR/commit"

# The shipped bin/bun runtime (equal to the host's by the version check) and its licence text at that tag.
printf '%s\n%s\n' "$(bun --revision)" "$(bun -e 'console.log(process.versions.webkit)')" > "$META/bun.version"
curl -fsSL --retry 5 --retry-all-errors "https://raw.githubusercontent.com/oven-sh/bun/bun-v$(bun --version)/LICENSE.md" -o "$META/bun-LICENSE.md"
cp target/window-main.json "$META/window.json"
pnpm licenses list --prod --json --filter '@taji/ui...' --filter '@taji/plugins...' > "$META/page.json"
cp NOTICE LICENSE-APACHE "$DIR/"
python3 -I engine/crates/taji/scripts/notices.py "$DIR" "$VERSION" "$META" "$KERNEL_LOCK"

cp -R agent/skills/taji "$DIR/resources/skills/taji"
digest "$DIR/resources" > "$DIR/resources/digest"

check "$DIR"
bash engine/crates/taji/scripts/secret_scan.sh "$DIR"

echo "manifest:"
# `wc -c`, not GNU find's -printf, so a Mac prints it too.
(cd "$DIR" && find "${NOTICES[@]}" commit bin resources python bun plugins indicators -type f | LC_ALL=C sort | while IFS= read -r f; do
    printf '%10s  %s\n' "$(wc -c < "$f" | tr -d ' ')" "$f"
done)
DONE=1
echo "staged: $DIR ($OS, taji $VERSION, digest $(cat "$DIR/resources/digest"))"
