#!/usr/bin/env bash
set -euo pipefail

# The installers: `window/packager.ts` packages the window over `stage.sh <os>`'s tree, at taji-open's version (the root
# package.json must agree). A caller's TAJI_COMMIT reaches stage.sh as the package's commit.
#   bash engine/crates/taji/scripts/package.sh mac [build|sign]      → target/Taji.app and target/Taji.dmg, which opens on the drag
#   bash engine/crates/taji/scripts/package.sh windows [build|sign]  → target/Taji-Setup.exe
#   bash engine/crates/taji/scripts/package.sh linux [build]         → target/Taji-linux-x64.deb
# `build` runs the toolchains (pnpm, and cargo, bun, go and uv through stage.sh) and leaves the package unsigned:
# target/Taji.app, or target/Taji-win32-x64. `sign` runs none of them: it signs that package and images it, so the
# release workflow holds its keys only where no build script or package runs. With neither, both.
# mac, on a Mac: signed with TAJI_SIGN_IDENTITY (a "Developer ID Application: <name> (<TEAMID>)") when set, and the
# app, then the image, notarized and stapled when TAJI_NOTARY_PROFILE (a notarytool keychain profile) is set too, so the
# app carries its ticket for an offline first launch off the Finder path; ad-hoc otherwise,
# which runs on this Mac and which Gatekeeper rejects elsewhere. Either way every Mach-O carries the hardened runtime
# and only the entitlements its binary runs on (`entitlements_for`).
# windows, on a Mac or Linux, never on Windows: the kernel through cargo-xwin (as stage.sh says), the package through
# packager (`resedit` writes the exe's resources, so no Wine), and an NSIS installer (`window/taji.nsi`, makensis 3:
# `brew install makensis`, `apt install nsis`) that lays it for the current user at %LOCALAPPDATA%\Programs\Taji.
# TAJI_SIGN_ALIAS=<account>/<profile> signs every PE through Azure Trusted Signing (jsign, after `az login`).
# linux, on Linux x64 or an Apple Silicon Mac (stage.sh cross-builds through cargo-zigbuild; `brew install dpkg`): packager's
# package laid under /opt/Taji by `dpkg-deb` (not electron-installer-debian: it sets chrome-sandbox setuid), with the
# window's AppArmor profile (`window/linux/`). Nothing signs it: the release attests it.
# target/stage/<os> stays beside the output.

cd "$(dirname "$0")/../../../.."
OS=${1:-}
STEP=${2:-}
[[ ($OS == mac || $OS == windows) && ($STEP == "" || $STEP == build || $STEP == sign) || $OS == linux && ($STEP == "" || $STEP == build) ]] ||
    { echo "usage: package.sh <mac|windows> [build|sign] | package.sh linux [build]" >&2; exit 2; }

# Finder, the DMG and Settings > Apps read it; the kernel is built as it.
VERSION="$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)"
[[ "$(sed -n 's/^  "version": "\(.*\)".*/\1/p' package.json)" == "$VERSION" ]] ||
    { echo "package.json's version is not Cargo.toml's $VERSION" >&2; exit 2; }
[[ -z "${TAJI_COMMIT:-}" ]] || export TAJI_COMMIT
export TAJI_VERSION="$VERSION"
# Not the commit's time: cc-rs rebuilds every C and C++ crate when this changes, DuckDB among them.
export SOURCE_DATE_EPOCH=0
# packager's download of Electron goes through the caller's HTTPS_PROXY, if any.
export ELECTRON_GET_USE_PROXY=1
APP=target/Taji.app
SETUP="$PWD/target/Taji-Setup.exe"
PACKAGE="$PWD/target/Taji-win32-x64"
DEB="$PWD/target/Taji-linux-x64.deb"
[[ $OS != linux ]] || PACKAGE="$PWD/target/Taji-linux-x64"

if [[ $OS == linux ]]; then
    command -v dpkg-deb > /dev/null || { echo "dpkg-deb is not on PATH (brew install dpkg)" >&2; exit 1; }
    rm -f "$DEB"
fi

if [[ $OS == windows ]]; then
    [[ $STEP == sign ]] || command -v cargo-xwin > /dev/null ||
        { echo "cargo-xwin is not on PATH (cargo install cargo-xwin)" >&2; exit 1; }
    if [[ $STEP != build ]]; then
        command -v makensis > /dev/null || { echo "makensis is not on PATH (brew install makensis, apt install nsis)" >&2; exit 1; }
        if [[ -n "${TAJI_SIGN_ALIAS:-}" ]]; then
            command -v jsign > /dev/null || { echo "jsign is not on PATH (brew install jsign)" >&2; exit 1; }
            az account show > /dev/null || { echo "az login first" >&2; exit 1; }
        fi
    fi
    # No stale artifact: the previous installer goes first, and any exit before the last line leaves none.
    rm -f "$SETUP"
fi

if [[ $STEP != sign ]]; then
    # The package carries dist/ alone (packager.ts's `ignore`), so a runtime dependency would be missing from it.
    node -e 'process.exit(Object.keys(require(process.argv[1]).dependencies ?? {}).length)' "$PWD/window/package.json" ||
        { echo "window/package.json has dependencies: the packaged app ships no node_modules; bundle them into dist/main.js" >&2; exit 1; }

    pnpm --filter @taji/window build
    rm -rf window/out "target/stage/$OS"
    bash engine/crates/taji/scripts/stage.sh "$OS" "target/stage/$OS"
    if [[ $OS == mac ]]; then
        # Electron's licences sit beside Taji.app in packager's out dir, which the app leaves behind; staged, they ride in Resources/.
        cp window/node_modules/electron/dist/LICENSE target/stage/mac/LICENSE-ELECTRON
        cp window/node_modules/electron/dist/LICENSES.chromium.html target/stage/mac/
        node window/packager.ts --arch arm64
        rm -rf "$APP"
        mv window/out/Taji-darwin-arm64/Taji.app "$APP"
        echo "package: $APP (unsigned)"
    elif [[ $OS == linux ]]; then
        TAJI_STAGE_OS=linux node window/packager.ts --platform linux --arch x64
        rm -rf "$PACKAGE"
        mv window/out/Taji-linux-x64 "$PACKAGE"
        for f in Taji chrome-sandbox LICENSE LICENSES.chromium.html resources/app.asar resources/bin/taji resources/python/bin/python3.15 \
            resources/digest resources/{NOTICE,LICENSE-APACHE,THIRD_PARTY_NOTICES,commit}; do
            [[ -f "$PACKAGE/$f" ]] || { echo "package: the package lacks $f" >&2; exit 1; }
        done
        echo "package: $PACKAGE"
    else
        TAJI_STAGE_OS=windows node window/packager.ts --platform win32 --arch x64
        rm -rf "$PACKAGE"
        mv window/out/Taji-win32-x64 "$PACKAGE"
        for f in Taji.exe LICENSE LICENSES.chromium.html resources/app.asar resources/bin/taji.exe resources/python/python.exe \
            resources/python/python315.zip resources/digest resources/{NOTICE,LICENSE-APACHE,THIRD_PARTY_NOTICES,commit}; do
            [[ -f "$PACKAGE/$f" ]] || { echo "package: the package lacks $f" >&2; exit 1; }
        done
        echo "package: $PACKAGE (unsigned)"
    fi
    # Every file stage.sh laid under plugins/ (each bundled plugin's program among them), indicators/ and in the environments (the
    # first-party one and the checkers') is in the package.
    files() { (cd "$1" && find . -type f | LC_ALL=C sort); }
    if [[ $OS == mac ]]; then resources="$APP/Contents/Resources"; else resources="$PACKAGE/resources"; fi
    for d in plugins indicators python/envs bun/envs; do
        [[ "$(files "target/stage/$OS/$d")" == "$(files "$resources/$d")" ]] ||
            { echo "package: $resources/$d differs from the staged $d/" >&2; exit 1; }
    done
    [[ $STEP != build || $OS == linux ]] || exit 0
fi

if [[ $OS == linux ]]; then
    ROOT=$(mktemp -d)
    trap 'rm -rf "$ROOT"' EXIT
    mkdir -p "$ROOT/opt" "$ROOT/usr/bin" "$ROOT/usr/share/applications" "$ROOT/usr/share/icons/hicolor/512x512/apps" \
        "$ROOT/etc/apparmor.d" "$ROOT/DEBIAN"
    cp -R "$PACKAGE" "$ROOT/opt/Taji"
    chmod 755 "$ROOT/opt/Taji/chrome-sandbox"
    ln -s /opt/Taji/resources/bin/taji "$ROOT/usr/bin/taji"
    cp window/linux/taji.desktop "$ROOT/usr/share/applications/taji.desktop"
    cp window/Taji.png "$ROOT/usr/share/icons/hicolor/512x512/apps/taji.png"
    cp window/linux/apparmor "$ROOT/etc/apparmor.d/taji-window"
    cp window/linux/postinst window/linux/prerm "$ROOT/DEBIAN/"
    echo /etc/apparmor.d/taji-window > "$ROOT/DEBIAN/conffiles"
    # Modes fixed, dirs 0755 and files 0644 unless packager's output made them executable; dpkg-deb clamps every mtime to
    # the commit's time.
    find "$ROOT" -type d -exec chmod 755 {} +
    find "$ROOT" -type f -perm -u+x -exec chmod 755 {} + -o -type f -exec chmod 644 {} +
    chmod 755 "$ROOT/DEBIAN/postinst" "$ROOT/DEBIAN/prerm"
    SIZE=$(du -sk "$ROOT/opt" "$ROOT/usr" "$ROOT/etc" | awk '{ kib += $1 } END { print kib }')
    sed -e "s/@VERSION@/$VERSION/" -e "s/@SIZE@/$SIZE/" window/linux/control.in > "$ROOT/DEBIAN/control"
    chmod 644 "$ROOT/DEBIAN/control" "$ROOT/DEBIAN/conffiles"
    SOURCE_DATE_EPOCH="$(git log -1 --format=%ct "${TAJI_COMMIT:-HEAD}")" dpkg-deb --root-owner-group -Zxz --build "$ROOT" "$DEB"
    echo "package: target/Taji-linux-x64.deb"
    exit 0
fi

if [[ $OS == mac ]]; then
    IDENTITY=${TAJI_SIGN_IDENTITY:--}
    ENT=$(mktemp -d)
    trap 'rm -rf "$ENT"' EXIT
    entitlements() { # <name> <key>... → $ENT/<name>, granting each key
        local name=$1 key
        shift
        # Ad-hoc: no Team ID, so the hardened runtime's library validation would refuse Electron's own framework to its binaries.
        [[ $IDENTITY != - ]] || set -- "$@" com.apple.security.cs.disable-library-validation
        {
            printf '<?xml version="1.0" encoding="UTF-8"?>\n<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" '
            printf '"http://www.apple.com/DTDs/PropertyList-1.0.dtd">\n<plist version="1.0">\n<dict>\n'
            for key in $(printf '%s\n' "$@" | sort -u); do printf '    <key>%s</key>\n    <true/>\n' "$key"; done
            printf '</dict>\n</plist>\n'
        } > "$ENT/$name"
    }
    # Each binary gets what it runs on and no more (@electron/osx-sign 2.7.2's defaults grant the app camera, location,
    # photos, Bluetooth, USB and print, and every helper more than JIT).
    JIT=com.apple.security.cs.allow-jit
    entitlements app $JIT com.apple.security.device.audio-input # voice, through the window's microphone prompt
    entitlements helper $JIT
    # wasmtime maps its code without MAP_JIT: under allow-jit alone, running a compiled indicator is a Code Signature Invalid kill.
    entitlements kernel $JIT com.apple.security.cs.allow-unsigned-executable-memory com.apple.security.automation.apple-events # the iMessage plugin's osascript
    entitlements bun $JIT com.apple.security.cs.allow-unsigned-executable-memory # Bun's own list (bun.sh/docs/bundler/executables)
    # It loads the wheels a plugin's lock laid at install, not Taji-signed, which library validation refuses.
    entitlements python com.apple.security.cs.disable-library-validation
    entitlements none
    entitlements_for() { # <path> → the entitlements it is signed with
        case $1 in
            */Resources/bin/taji) echo "$ENT/kernel" ;;
            */Resources/bin/bun) echo "$ENT/bun" ;;
            */Resources/python/bin/python3.15) echo "$ENT/python" ;;
            *" Helper"*.app | *" Helper"*.app/*) echo "$ENT/helper" ;;
            "$APP" | "$APP/Contents/MacOS/Taji") echo "$ENT/app" ;;
            *) echo "$ENT/none" ;; # taji-tailscale, uv, the rest of python/, Electron's framework, crashpad and ShipIt
        esac
    }
    TIMESTAMP=--timestamp
    [[ $IDENTITY != - ]] || TIMESTAMP=--timestamp=none
    # Inside out, in @electron/osx-sign 2.7.2's order (sign.js, signingRank): deepest first, and a bundle's
    # Contents/MacOS/ executable after the rest of its depth, since signing it seals the bundle; the app last. Only code
    # is signed: each Mach-O (thin or fat, either byte order) and each .app and .framework. osx-sign signs data files
    # too; a bundle's seal already covers them.
    python3 - "$APP" << 'PY' |
import os, re, sys
MACH_O = {b"\xfe\xed\xfa\xcf", b"\xcf\xfa\xed\xfe", b"\xca\xfe\xba\xbe", b"\xbe\xba\xfe\xca"}
code = []
for top, dirs, files in os.walk(os.path.join(sys.argv[1], "Contents")):
    for name in dirs:
        if name.endswith((".app", ".framework")) and not os.path.islink(os.path.join(top, name)):
            code.append(os.path.join(top, name))
    for name in files:
        path = os.path.join(top, name)
        if not os.path.islink(path):
            with open(path, "rb") as f:
                if f.read(4) in MACH_O:
                    code.append(path)
rank = lambda path: path.count("/") * 2 + (re.search(r"\.app/Contents/MacOS/[^/]+$", path) is None)
sys.stdout.write("".join(path + "\0" for path in sorted(code, key=rank, reverse=True) + [sys.argv[1]]))
PY
        while IFS= read -r -d '' f; do
            codesign --sign "$IDENTITY" --force "$TIMESTAMP" --options runtime --entitlements "$(entitlements_for "$f")" "$f"
        done
    codesign --verify --deep --strict "$APP"
    if ! codesign -d --entitlements - "$APP/Contents/Resources/bin/bun" 2> /dev/null | grep -qF "$JIT"; then
        echo "package: bin/bun lacks $JIT (Bun runs about 8x slower without it, silently)" >&2
        exit 1
    fi
    echo "package: $APP ($([[ $IDENTITY == - ]] && echo ad-hoc || echo signed))"

    NOTARIZE=0
    [[ $IDENTITY != - && -n "${TAJI_NOTARY_PROFILE:-}" ]] && NOTARIZE=1
    notarize() { # <file> → submitted, accepted and clean, or exit 1
        local submit id log
        submit="$(xcrun notarytool submit "$1" --keychain-profile "$TAJI_NOTARY_PROFILE" --wait 2>&1 || true)"
        echo "$submit"
        id="$(awk '/id: /{print $2; exit}' <<< "$submit")"
        if ! grep -q "status: Accepted" <<< "$submit"; then
            xcrun notarytool log "$id" --keychain-profile "$TAJI_NOTARY_PROFILE" || true
            echo "package: notarization did not accept $1" >&2
            exit 1
        fi
        # Accepted can still carry issues; one on Taji's own binaries means their entitlements or signature are wrong.
        log="$(xcrun notarytool log "$id" --keychain-profile "$TAJI_NOTARY_PROFILE")"
        echo "$log"
        if jq -r '.issues[]?.path' <<< "$log" | grep -qE "Resources/(bin|python|bun|plugins)/"; then
            echo "package: the notary log names a binary under Contents/Resources/bin/, python/, bun/ or plugins/" >&2
            exit 1
        fi
    }

    # The app's ticket is stapled before the image copies it: only the image's would otherwise exist.
    if [[ $NOTARIZE == 1 ]]; then
        ditto -c -k --keepParent "$APP" "$ENT/Taji.zip"
        notarize "$ENT/Taji.zip"
        xcrun stapler staple "$APP"
    fi

    # The image opens on the drag: the app beside a link to /Applications.
    rm -rf target/dmg target/Taji.dmg
    mkdir -p target/dmg
    ditto "$APP" target/dmg/Taji.app
    ln -s /Applications target/dmg/Applications
    diskutil image create from --format ULMO --volumeName Taji target/dmg target/Taji.dmg
    rm -rf target/dmg

    if [[ $NOTARIZE == 1 ]]; then
        codesign --sign "$IDENTITY" --timestamp target/Taji.dmg
        notarize target/Taji.dmg
        xcrun stapler staple target/Taji.dmg
        echo "package: target/Taji.dmg (signed+notarized)"
    else
        echo "package: target/Taji.dmg (not notarized: set TAJI_SIGN_IDENTITY and TAJI_NOTARY_PROFILE)"
    fi
    exit 0
fi

WORK=$(mktemp -d "$PWD/target/installer.XXXX")
DONE=""
trap 'rm -rf "$WORK"; [[ -n "$DONE" ]] || { rm -f "$SETUP"; echo "package: failed, no installer written" >&2; }' EXIT

SIGN=""
if [[ -n "${TAJI_SIGN_ALIAS:-}" ]]; then
    # Fetched after the build, the slow step, so the hour-long token outlasts the signing.
    JSIGN_TOKEN=$(az account get-access-token --resource https://codesigning.azure.net --query accessToken -o tsv)
    export JSIGN_TOKEN
    SIGN="jsign --storetype TRUSTEDSIGNING --keystore eus.codesigning.azure.net --storepass env:JSIGN_TOKEN --alias $TAJI_SIGN_ALIAS"
    # The PSF's and Microsoft's files arrive Authenticode-signed: theirs stands, so only a PE whose certificate table
    # (data directory 4, after a PE32 or PE32+ optional header) is empty gets Taji's.
    UNSIGNED=()
    while IFS= read -r -d '' pe; do UNSIGNED+=("$pe"); done < <(python3 - "$PACKAGE" << 'PY'
import os, struct, sys
for top, _, files in os.walk(sys.argv[1]):
    for name in files:
        if name.lower().endswith((".exe", ".dll", ".pyd")):
            path = os.path.join(top, name)
            head = open(path, "rb").read(4096)
            pe = struct.unpack_from("<I", head, 0x3C)[0]
            table = pe + 24 + (96 if struct.unpack_from("<H", head, pe + 24)[0] == 0x10B else 112) + 4 * 8
            if struct.unpack_from("<II", head, table)[1] == 0:
                sys.stdout.write(path + "\0")
PY
    )
    $SIGN "${UNSIGNED[@]}"
    # The installer extracts the plugins taji.nsi calls (nsExec, and System through FileFunc's GetSize) from NSIS's
    # unsigned stock DLLs, and Smart App Control checks every loaded module: signed copies, as Tauri's bundler does
    # (tauri-apps/tauri, crates/tauri-bundler/src/bundle/windows/nsis/mod.rs, copy_nsis_plugins_for_signing).
    # A plugin added to taji.nsi and not here loads unsigned.
    NSISDIR=$(makensis -HDRINFO | sed -n 's/.*NSISDIR=\([^,]*\).*/\1/p')
    mkdir "$WORK/plugins"
    cp "$NSISDIR/Plugins/x86-unicode/"{nsExec,System}.dll "$WORK/plugins/"
    $SIGN "$WORK/plugins/"{nsExec,System}.dll
fi

makensis -WX -V3 -DVERSION="$VERSION" -DPACKAGE="$PACKAGE" -DICON="$PWD/window/Taji.ico" \
    ${SIGN:+-DSIGN="$SIGN" -DPLUGINS="$WORK/plugins"} -DOUTFILE="$WORK/Taji-Setup.exe" window/taji.nsi
[[ -z "$SIGN" ]] || $SIGN "$WORK/Taji-Setup.exe"
mv "$WORK/Taji-Setup.exe" "$SETUP"
DONE=1
echo "installer: $SETUP ($(wc -c < "$SETUP" | tr -d ' ') bytes, taji $VERSION)"
