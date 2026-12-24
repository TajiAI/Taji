#!/usr/bin/env bash
# tag.sh in a --no-hardlinks clone of a local bare upstream, signing with a throwaway key set as `~/...`:
# it exits 0 and prints release.yml's draft flow with all seven assets; an unreadable key, a Cargo.toml or package.json at
# another version, a CHANGELOG link for another version, an Electron pin behind its line's latest, or a commit ci.yml's tests
# or any part of platforms.yml has not passed on, or whose packages have expired, is refused before any tag exists.
#   bash engine/crates/taji/scripts/tag_test.sh
set -euo pipefail

here="$(cd "$(dirname "$0")" && pwd)"
tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT
export HOME="$tmp/home" GIT_CONFIG_GLOBAL="$tmp/gitconfig" GIT_CONFIG_NOSYSTEM=1
mkdir -p "$HOME"
fail() { echo "tag_test.sh: $*" >&2; exit 1; }

git config --global user.name test
git config --global user.email test@example.invalid
git config --global init.defaultBranch main
git config --global gpg.format ssh
# shellcheck disable=SC2088 # git expands the `~` itself
git config --global user.signingkey '~/release_key'
ssh-keygen -q -t ed25519 -N '' -f "$HOME/release_key"
# npm stands in for the registry: electron's 45-x-y line is at 45.6.2.
mkdir -p "$tmp/bin"
printf '#!/bin/sh\n[ "$*" = "view electron dist-tags.45-x-y" ] && echo 45.6.2\n' > "$tmp/bin/npm"
chmod +x "$tmp/bin/npm"
# curl stands in for the Actions API: at the commit, CI_PASSES runs of ci.yml passed on main, and one of platforms.yml for each of PARTS,
# whose package is EXPIRED or not and whose test archive always is.
cat > "$tmp/bin/curl" <<'STUB'
#!/bin/sh
case "$*" in
  *"/ci.yml/runs?branch=main&"*) echo "{\"total_count\": ${CI_PASSES-1}}" ;;
  *"/platforms.yml/runs?branch=main&"*)
    echo '{"total_count": 1, "workflow_runs": ['
    for part in ${PARTS-all}; do echo "{ \"id\": 7, \"display_title\": \"platforms ($part)\" },"; done
    echo '{ "id": 8, "display_title": "platforms (none)" }]}' ;;
  *"/runs/7/artifacts?"*)
    echo '{"artifacts": ['
    for file in ${KEPT-Taji-mac-unsigned.tar Taji-linux-x64.deb.unattested Taji-windows-unsigned.tar}; do echo "{ \"name\": \"$file\", \"expired\": false },"; done
    # An earlier attempt's, beside the rerun's.
    echo '{ "name": "Taji-windows-unsigned.tar", "expired": true }]}' ;;
esac
STUB
chmod +x "$tmp/bin/curl"
export PATH="$tmp/bin:$PATH"

seed="$tmp/seed"
mkdir -p "$seed/.github"
git -C "$seed" init -q
echo "taji-release namespaces=\"git,file\" $(cut -d' ' -f1,2 "$HOME/release_key.pub")" > "$seed/.github/allowed_signers"
printf '# Changelog\n\n## [0.1.0] - 2026-01-02\n\nFirst.\n\n[0.1.0]: https://github.com/TajiAI/Taji/releases/tag/v0.1.0\n' > "$seed/CHANGELOG.md"
printf '[workspace.package]\nversion = "0.1.0"\n' > "$seed/Cargo.toml"
printf '{\n  "version": "0.1.0",\n  "private": true\n}\n' > "$seed/package.json"
mkdir -p "$seed/window"
printf '{ "devDependencies": { "electron": "45.6.2" } }\n' > "$seed/window/package.json"
git -C "$seed" add -A
git -C "$seed" commit -q -m seed
git clone -q --bare "$seed" "$tmp/upstream.git"

git clone -q --no-hardlinks "$tmp/upstream.git" "$tmp/ok"
steps="$(cd "$tmp/ok" && bash "$here/tag.sh" 0.1.0 "$tmp/out")" || fail "exited non-zero with signingkey ~/release_key"
for want in taji-0.1.0.tar.gz taji-0.1.0.tar.gz.sig Taji-macos-arm64.dmg Taji-windows-x64-setup.exe Taji-linux-x64.deb SHA256SUMS \
  SHA256SUMS.sig 'seven assets' immutable-releases 'gh attestation verify' --signer-workflow --source-ref 'gh release verify'; do
  grep -q -F -e "$want" <<< "$steps" || fail "the printed steps do not name $want"
done
grep -q -i discord <<< "$steps" || fail "the printed steps have no Discord post"
grep -q -F 'gh release create' <<< "$steps" && fail "the printed steps create a second draft"
grep -q -F 'gpg.minTrustLevel=fully' "$tmp/out/notes.md" || fail "notes.md's tag check lacks minTrustLevel"
grep -q '^\[0\.1\.0\]: ' "$tmp/out/notes.md" && fail "notes.md carries the section's link definition"
for want in '## Install' 'releases/download/v0.1.0/Taji-macos-arm64.dmg' 'releases/download/v0.1.0/Taji-windows-x64-setup.exe' \
  'releases/download/v0.1.0/Taji-linux-x64.deb' 'gh attestation verify' SHA256SUMS.sig \
  'https://docs.taji.is/guide/app/#verify-the-download' 'shasum -a 256 --ignore-missing -c SHA256SUMS' 'gh auth login'; do
  grep -q -F -e "$want" "$tmp/out/notes.md" || fail "notes.md does not name $want"
done

git clone -q --no-hardlinks "$tmp/upstream.git" "$tmp/bad"
# shellcheck disable=SC2088
git -C "$tmp/bad" config user.signingkey '~/no_such_key'
(cd "$tmp/bad" && bash "$here/tag.sh" 0.1.0 "$tmp/out2") >/dev/null 2>&1 && fail "an unreadable signing key was accepted"
git -C "$tmp/bad" rev-parse -q --verify refs/tags/v0.1.0 >/dev/null && fail "the tag exists after the key was refused"
git clone -q --no-hardlinks "$tmp/upstream.git" "$tmp/red"
(cd "$tmp/red" && CI_PASSES=0 bash "$here/tag.sh" 0.1.0 "$tmp/out-ci") >/dev/null 2>&1 && fail "a commit ci.yml has not passed on main was accepted"
git -C "$tmp/red" rev-parse -q --verify refs/tags/v0.1.0 >/dev/null && fail "the tag exists after ci.yml's red was refused"
parts="macos-tests macos-package rest"
for missing in $parts; do
  said="$(cd "$tmp/red" && PARTS="${parts/$missing/}" bash "$here/tag.sh" 0.1.0 "$tmp/out-$missing" 2>&1)" && fail "a commit platforms.yml's $missing has not passed on was accepted"
  grep -q -F "gh workflow run platforms.yml --ref main -f part=$missing," <<< "$said" || fail "the refusal does not name $missing's command: $said"
  git -C "$tmp/red" rev-parse -q --verify refs/tags/v0.1.0 >/dev/null && fail "the tag exists after a missing $missing was refused"
done
for kept in "" "Taji-mac-unsigned.tar Taji-linux-x64.deb.unattested" "Taji-linux-x64.deb.unattested Taji-windows-unsigned.tar"; do
  said="$(cd "$tmp/red" && KEPT="$kept" bash "$here/tag.sh" 0.1.0 "$tmp/out-expired" 2>&1)" && fail "a commit whose packages have expired but '$kept' was accepted"
  grep -q -F "gh run rerun 7," <<< "$said" || fail "the refusal does not name the rerun: $said"
  git -C "$tmp/red" rev-parse -q --verify refs/tags/v0.1.0 >/dev/null && fail "the tag exists after expired packages were refused"
done
(cd "$tmp/red" && PARTS="$parts" bash "$here/tag.sh" 0.1.0 "$tmp/out-parts") >/dev/null || fail "a commit platforms.yml passed on in three parts was refused"
# main may move on while a release's runs finish; a commit off it is no release.
git clone -q --bare "$tmp/upstream.git" "$tmp/moved-upstream.git"
git clone -q --no-hardlinks "$tmp/moved-upstream.git" "$tmp/moved"
git -C "$tmp/moved" commit -q --allow-empty -m "the next change"
git -C "$tmp/moved" push -q origin HEAD:main
git -C "$tmp/moved" checkout -q HEAD~1
(cd "$tmp/moved" && bash "$here/tag.sh" 0.1.0 "$tmp/out-moved") >/dev/null || fail "a commit main has moved past was refused"
git -C "$tmp/moved" tag -d v0.1.0 >/dev/null
git -C "$tmp/moved" commit -q --allow-empty -m "off main"
(cd "$tmp/moved" && bash "$here/tag.sh" 0.1.0 "$tmp/out-off") >/dev/null 2>&1 && fail "a commit off main was accepted"
# A heading whose link definition names another version: the bump that left [0.1.1] under [0.1.2].
git clone -q --bare "$tmp/upstream.git" "$tmp/link-upstream.git"
git clone -q --no-hardlinks "$tmp/link-upstream.git" "$tmp/link"
sed 's/^\[0\.1\.0\]: \(.*\)v0\.1\.0$/[0.0.9]: \1v0.0.9/' "$tmp/link/CHANGELOG.md" > "$tmp/relinked" && mv "$tmp/relinked" "$tmp/link/CHANGELOG.md"
git -C "$tmp/link" commit -q -am "stale link"
git -C "$tmp/link" push -q origin HEAD:main
(cd "$tmp/link" && bash "$here/tag.sh" 0.1.0 "$tmp/out-link") >/dev/null 2>&1 && fail "a CHANGELOG link for another version was accepted"
git -C "$tmp/link" rev-parse -q --verify refs/tags/v0.1.0 >/dev/null && fail "the tag exists after the stale link was refused"
# The one version source is the workspace's; package.json must agree with it.
for drift in Cargo.toml package.json window/package.json; do
  git clone -q --bare "$tmp/upstream.git" "$tmp/drift-upstream.git"
  git clone -q --no-hardlinks "$tmp/drift-upstream.git" "$tmp/drift"
  sed 's/0\.1\.0/0.2.0/; s/45\.6\.2/45.6.1/' "$tmp/drift/$drift" > "$tmp/drifted" && mv "$tmp/drifted" "$tmp/drift/$drift"
  git -C "$tmp/drift" commit -q -am "drift $drift"
  git -C "$tmp/drift" push -q origin HEAD:main
  (cd "$tmp/drift" && bash "$here/tag.sh" 0.1.0 "$tmp/out-$drift") >/dev/null 2>&1 && fail "a $drift at another version was accepted"
  git -C "$tmp/drift" rev-parse -q --verify refs/tags/v0.1.0 >/dev/null && fail "the tag exists after $drift was refused"
  rm -rf "$tmp/drift" "$tmp/drift-upstream.git"
done
echo "tag_test.sh: ok"
