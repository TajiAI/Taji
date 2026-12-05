#!/usr/bin/env bash
set -euo pipefail

# The one staging every packager consumes, for one OS:
#   <dir>/bin/        the kernel, the four Bun binaries, `taji-mcp`,
#                     `taji-link`, `taji-register` and `taji-whatsapp`, and the
#                     Go sidecar `taji-tailscale` (`.exe` on Windows)
#   <dir>/resources/  `skills/taji`, and `digest`, which the kernel compares
#                     with <taji home>/digest at a headless boot to lay each
#                     top-level directory there (`taji::resources`)
#   <dir>/python/     CPython and the first-party environment for the OS, the
#                     interpreter the kernel's Python processes run, outside the
#                     digest, laid by python.sh, which puts `uv` in bin/ and
#                     writes python/THIRD-PARTY.md and python/licenses/ (its notices)
#   <dir>/plugins/    the bundled feature plugins, laid by bundle.sh, read in place by the kernel: outside the digest
#   <dir>/NOTICE, LICENSE-APACHE  the root's; THIRD_PARTY_NOTICES, which names every file in bin/
#                     and plugins/ and the window's bundle, and, beside taji-whatsapp, its GPL-3.0 text and source offer
#                     (bin/taji-whatsapp-COPYING, -SOURCE), written by notices.py
#                     (needs cargo-about: `cargo install --locked --features cli cargo-about`, and curl)
#   <dir>/commit      TAJI_COMMIT, else this checkout's HEAD, `-dirty` appended when tracked files differ from it
# `mac` builds on a Mac; `linux` on Linux, or from a Mac through cargo-zigbuild
# (glibc 2.39 floor: Debian 13, Ubuntu 24.04 and later); `windows` cross-builds
# from Linux or a Mac through cargo-xwin (`cargo install cargo-xwin`, clang-cl
# 21 or later beside it: `brew install llvm@21 lld@21`, found off PATH, or LLVM's release tarball on Linux,
# where Debian 13's clang is 19). The mac arm signs the six binaries and the plugins' programs ad-hoc.
# The kernel is built with TAJI_UPDATE_URL set to GitHub's latest-release API
# (`taji::update`), the page its update notice asks, unless the caller sets
# TAJI_UPDATE_URL (even empty); a source build has none.
#   bash engine/crates/taji/scripts/stage.sh <mac|windows|linux> <dir>  (<dir> empty or absent)
#   bash engine/crates/taji/scripts/stage.sh digest <dir>                (a resources dir's digest)
#   bash engine/crates/taji/scripts/stage.sh check <dir>                 (a staged tree's notices, each missing one named; exit 1 if any)
# The digest: the sha256, lowercase hex, over every regular file under
# resources/ but `digest` itself, in `LC_ALL=C sort` order of its path relative
# to resources/, feeding each file's path (forward slashes), a NUL, then its
# bytes. `taji::resources::digest` is the same definition; its test pins both.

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
    # `bin/taji` is not satisfied by `bin/taji-mcp`.
    for f in "$1"/bin/*; do
        f=$(basename "$f")
        [[ $f == *-COPYING || $f == *-SOURCE ]] && continue
        grep -Eq "bin/${f%.exe}([,) ]|$)" "$1/THIRD_PARTY_NOTICES" 2> /dev/null ||
            { echo "stage.sh check: bin/$f is named by no block of THIRD_PARTY_NOTICES" >&2; missing=1; }
    done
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
    grep -qF "Taji.app (the window)" "$1/THIRD_PARTY_NOTICES" 2> /dev/null ||
        { echo "stage.sh check: THIRD_PARTY_NOTICES has no block for Taji.app (the window)" >&2; missing=1; }
    if [[ -e "$1/bin/taji-whatsapp" || -e "$1/bin/taji-whatsapp.exe" ]]; then
        grep -q "GNU GENERAL PUBLIC LICENSE" "$1/bin/taji-whatsapp-COPYING" 2> /dev/null ||
            { echo "stage.sh check: bin/taji-whatsapp-COPYING is not the GPL text" >&2; missing=1; }
        [[ -s "$1/bin/taji-whatsapp-SOURCE" ]] || { echo "stage.sh check: bin/taji-whatsapp-SOURCE is missing or empty" >&2; missing=1; }
    fi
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

usage() { echo "usage: stage.sh <mac|windows|linux> <dir> | stage.sh digest|check <dir>" >&2; exit 1; }
OS=${1:-}
[[ -n "${2:-}" ]] || usage
if [[ $OS == digest || $OS == check ]]; then
    $OS "$2"
    exit
fi
# V8: the target's rusty_v8 archive SHA-256 (Cargo.toml's v8 pin says where else it is pinned).
case "$OS:$(uname -s):$(uname -m)" in
    mac:Darwin:arm64) BUN=bun-darwin-arm64 EXE="" V8=a4a5484444ad4b5f10dc7bed141236dd9dbeabf2006d14520f19b935d4db4227 ;;
    linux:Linux:x86_64 | linux:Darwin:arm64) BUN=bun-linux-x64 EXE="" V8=b6683e9afcb77fbd8cb2c3acf45d34d52029ab216b332522c95179c12f0fed3c ;;
    windows:*) BUN=bun-windows-x64 EXE=.exe V8=0b17ca072bae37dd4ff00e6014d2b413becb031c9342ee11cb8226a5881f62b2 ;;
    mac:* | linux:*) echo "stage.sh $OS builds on that OS's own host (Apple Silicon, Linux x64); this is $(uname -s) $(uname -m)" >&2; exit 1 ;;
    *) usage ;;
esac
for tool in cargo-about pnpm python3; do
    command -v "$tool" > /dev/null || { echo "$tool is not on PATH" >&2; exit 1; }
done
if [[ $OS == windows ]]; then
    command -v cargo-xwin > /dev/null || { echo "cargo-xwin is not on PATH" >&2; exit 1; }
    # duckdb-sys compiles against V8's libc++, which wants Clang 21; clang 19 fails on its
    # `#pragma clang attribute` visibility push.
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
    (( ${CLANG:-0} >= 21 )) || { echo "clang-cl on PATH is ${CLANG:-missing}; the Windows build needs 21 or later" >&2; exit 1; }
fi
if [[ $OS == linux ]]; then
    for tool in perl make; do
        command -v "$tool" > /dev/null || { echo "$tool is not on PATH" >&2; exit 1; }
    done
    if [[ $(uname -s) != Linux ]]; then
        for tool in zig cargo-zigbuild; do
            command -v "$tool" > /dev/null || { echo "$tool is not on PATH (brew install zig cargo-zigbuild)" >&2; exit 1; }
        done
    fi
fi
mkdir -p "$2"
DIR=$(cd "$2" && pwd)
[[ -z "$(ls -A "$DIR")" ]] || { echo "stage.sh: $DIR is not empty" >&2; exit 1; }

cd "$(dirname "$0")/../../../.."
VERSION=${TAJI_VERSION:-$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)}
[[ -n "$VERSION" ]] || { echo "no [workspace.package] version in Cargo.toml" >&2; exit 1; }

# A failed stage leaves nothing a packager could pick up half-made.
DONE=""
NOTICES=(NOTICE LICENSE-APACHE THIRD_PARTY_NOTICES)
META=$(mktemp -d)
trap 'rm -rf "$META"; [[ -n "$DONE" ]] || { rm -rf "$DIR/bin" "$DIR/resources" "$DIR/python" "$DIR/plugins" "$DIR/commit" "${NOTICES[@]/#/$DIR/}"; echo "stage.sh: failed, nothing staged in $DIR" >&2; }' EXIT
mkdir -p "$DIR/bin" "$DIR/resources/skills"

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
NOTICE_INPUTS="$META" bash engine/crates/taji/scripts/python.sh "$OS" "$DIR"
export TAJI_UPDATE_URL=${TAJI_UPDATE_URL-https://api.github.com/repos/TajiAI/Taji/releases/latest}
export RUSTY_V8_ARCHIVE_SHA256=$V8
# Absolute and exported, so the plugin workspaces build into it too.
TARGET_DIR=$(mkdir -p "${CARGO_TARGET_DIR:-target}" && cd "${CARGO_TARGET_DIR:-target}" && pwd)
export CARGO_TARGET_DIR=$TARGET_DIR
# Both cross-builds compile duckdb-sys against V8's libc++ (libcxx.sh says why).
if [[ $OS == windows || ($OS == linux && $(uname -s) != Linux) ]]; then
    source engine/crates/taji/scripts/libcxx.sh
fi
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
    # cargo-xwin appends CXXFLAGS to the CXXFLAGS_<target> it sets.
    CARGO=(env -u CARGO_ENCODED_RUSTFLAGS -u RUSTFLAGS CXXFLAGS="$LIBCXX"
        cargo xwin build --locked --release --target x86_64-pc-windows-msvc --config "$CFG]")
    OUTDIR=$TARGET_DIR/x86_64-pc-windows-msvc/release
elif [[ $OS == linux && $(uname -s) != Linux ]]; then
    # -I, not -isystem: zig's libc -isystem dirs come first, and libc++'s <cstdlib> must find its own <stdlib.h>.
    # An empty CXXSTDLIB has cc link no C++ library.
    CARGO=(env CXXFLAGS_x86_64_unknown_linux_gnu="-nostdinc++ $LIBCXX -I$V8_SRC/third_party/libc++abi/src/include -D_LIBCXXABI_DISABLE_VISIBILITY_ANNOTATIONS"
        CXXSTDLIB_x86_64_unknown_linux_gnu="" CARGO_ENCODED_RUSTFLAGS="$REMAP" cargo zigbuild --locked --release --target x86_64-unknown-linux-gnu.2.39)
    OUTDIR=$TARGET_DIR/x86_64-unknown-linux-gnu/release
else
    CARGO=(env CARGO_ENCODED_RUSTFLAGS="$REMAP" cargo build --locked --release)
    OUTDIR=$TARGET_DIR/release
fi
"${CARGO[@]}" -p taji-open
cp "$OUTDIR/taji$EXE" "$DIR/bin/taji$EXE"
bash engine/crates/taji/scripts/bundle.sh "$DIR/plugins" "$OUTDIR" "${CARGO[@]}"
# Bun cross-compilation downloads the target runtime from npm without checking integrity; pin and verify Windows' here.
BUN_EXE_ARGS=()
if [[ $OS == windows ]]; then
    BUN_WIN_VERSION="1.4.5"
    BUN_WIN_SHA512="sha512-FNvply651vcE/GHgNWz6mZvhmkwBuu8Hw54oNzA+CQog+HW+542rXQmZqNHRkFxazD9L3xi+iTtvO3engAgJfw=="
    HOST_BUN="$(bun --version)"
    [[ $HOST_BUN == "$BUN_WIN_VERSION" ]] ||
        { echo "stage.sh windows expects bun $BUN_WIN_VERSION (.mise.toml), found $HOST_BUN" >&2; exit 1; }
    curl -fsSL "https://registry.npmjs.org/@oven/bun-windows-x64/-/bun-windows-x64-${BUN_WIN_VERSION}.tgz" -o "$META/bun-windows-x64.tgz"
    GOT_SHA512="sha512-$(python3 -I -c 'import base64, hashlib, sys; print(base64.b64encode(hashlib.sha512(open(sys.argv[1], "rb").read()).digest()).decode())' "$META/bun-windows-x64.tgz")"
    [[ $GOT_SHA512 == "$BUN_WIN_SHA512" ]] ||
        { echo "stage.sh: @oven/bun-windows-x64@${BUN_WIN_VERSION} integrity mismatch: got $GOT_SHA512" >&2; exit 1; }
    mkdir -p "$META/bun-windows-x64"
    tar -xzf "$META/bun-windows-x64.tgz" -C "$META/bun-windows-x64" package/bin/bun.exe
    BUN_EXE_ARGS=("--compile-executable-path=$META/bun-windows-x64/package/bin/bun.exe")
fi
# Minified output passes codesign strict validation on bun 1.4.4+. TAJI_VERSION is the kernel's version, defined into each (bun.sh/docs/bundler/executables).
# `--external chromium-bidi`: taji-link's playwright-core carries a lazy require of a BiDi module the package does not
# ship, which `--compile` resolves eagerly; it drives the user's own Chrome over CDP, which never enters that path.
for pair in taji-mcp:agent/src/mcp/stdio.ts taji-link:agent/src/mcp/link.ts taji-register:agent/src/register.ts taji-whatsapp:plugins/whatsapp/sidecar/main.ts; do
    bun build --compile --minify --external chromium-bidi --target="$BUN" ${BUN_EXE_ARGS[@]+"${BUN_EXE_ARGS[@]}"} --define TAJI_VERSION="\"$VERSION\"" \
        "${pair#*:}" --outfile "$DIR/bin/${pair%%:*}$EXE" --metafile="$META/${pair%%:*}.json"
done
# The sidecar cross-builds from any host: static, and go.mod's `go` line is the floor an older go downloads.
case $OS in
    mac) GOT=darwin/arm64 ;;
    linux) GOT=linux/amd64 ;;
    windows) GOT=windows/amd64 ;;
esac
# The modules linked for this target, then the toolchain whose standard library and runtime are in the binary.
(cd plugins/tailscale/sidecar && export CGO_ENABLED=0 GOOS=${GOT%/*} GOARCH=${GOT#*/} &&
    go build -trimpath -o "$DIR/bin/taji-tailscale$EXE" . &&
    { go list -deps -f '{{with .Module}}{{if not .Main}}{{.Path}}{{"\t"}}{{.Version}}{{"\t"}}{{.Dir}}{{end}}{{end}}' . | sort -u
      printf 'go\t%s\t%s\n' "$(go env GOVERSION)" "$(go env GOROOT)"; } > "$META/taji-tailscale.go")
for bin in taji taji-mcp taji-link taji-register taji-whatsapp taji-tailscale; do
    [[ -s "$DIR/bin/$bin$EXE" ]] || { echo "bin/$bin$EXE is missing or empty: its build failed" >&2; exit 1; }
done
if [[ $OS == mac ]]; then
    for bin in taji taji-mcp taji-link taji-register taji-whatsapp taji-tailscale; do
        codesign --force -s - "$DIR/bin/$bin"
        codesign --verify --strict "$DIR/bin/$bin"
    done
    for d in "$DIR"/plugins/*/; do
        program="$d$(basename "$d")"
        [[ -f $program ]] || continue
        codesign --force -s - "$program"
        codesign --verify --strict "$program"
    done
fi

# A release build sets TAJI_COMMIT to the tagged commit.
printf '%s\n' "${TAJI_COMMIT:-$(git rev-parse HEAD)$(git diff --quiet HEAD || echo -dirty)}" > "$DIR/commit"

cargo about generate --format json -c about.toml -m engine/crates/taji-open/Cargo.toml --locked --fail -o "$META/rust.json"
for d in "$DIR"/plugins/*/; do
    id=$(basename "$d")
    [[ ! -f plugins/$id/Cargo.toml ]] ||
        cargo about generate --format json -c about.toml -m "plugins/$id/Cargo.toml" --locked --fail -o "$META/plugin-$id.json"
done
# uv's own crates: python.sh left its source in $META.
cargo about generate --format json -c about.toml -m "$META"/uv-*/crates/uv/Cargo.toml --locked --fail -o "$META/uv.json"
# The runtime in each Bun binary: the host's bun, which `--compile` copies, and its licence text at that tag.
printf '%s\n%s\n' "$(bun --revision)" "$(bun -e 'console.log(process.versions.webkit)')" > "$META/bun.version"
curl -fsSL "https://raw.githubusercontent.com/oven-sh/bun/bun-v$(bun --version)/LICENSE.md" -o "$META/bun-LICENSE.md"
cp target/window-main.json "$META/window.json"
pnpm licenses list --prod --json --filter '@taji/ui...' --filter '@taji/plugins...' > "$META/page.json"
cp NOTICE LICENSE-APACHE "$DIR/"
python3 -I engine/crates/taji/scripts/notices.py "$DIR" "$VERSION" "$META"

cp -R agent/skills/taji "$DIR/resources/skills/taji"
digest "$DIR/resources" > "$DIR/resources/digest"

check "$DIR"
bash engine/crates/taji/scripts/secret_scan.sh "$DIR"

echo "manifest:"
# `wc -c`, not GNU find's -printf, so a Mac prints it too.
(cd "$DIR" && find "${NOTICES[@]}" commit bin resources python plugins -type f | LC_ALL=C sort | while IFS= read -r f; do
    printf '%10s  %s\n' "$(wc -c < "$f" | tr -d ' ')" "$f"
done)
DONE=1
echo "staged: $DIR ($OS, taji $VERSION, digest $(cat "$DIR/resources/digest"))"
