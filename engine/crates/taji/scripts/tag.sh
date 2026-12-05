#!/usr/bin/env bash
set -euo pipefail

# Cuts release v<version> locally: a signed tag on origin/main, its CHANGELOG section as notes, a signed source tarball.
# Pushes nothing and calls no gh; run in a clone of the public repo with git signing by the key in .github/allowed_signers.
#   bash engine/crates/taji/scripts/tag.sh <version> <out dir>
#
# It ends by printing the owner's steps, release.yml's flow: send the tag, and CI builds, signs, attests and drafts the
# release with the .dmg and .exe; the owner verifies them, adds the tarball and signed SHA256SUMS, publishes (an immutable
# release), then posts it in Discord #releases.
# Anyone's checks:
#   git -c gpg.minTrustLevel=fully -c gpg.ssh.allowedSignersFile=.github/allowed_signers tag -v v<version>      # in a clone of github.com/TajiAI/Taji
#   gh release verify-asset v<version> taji-<version>.tar.gz -R TajiAI/Taji
#   ssh-keygen -Y verify -f .github/allowed_signers -I taji-release -n file -s taji-<version>.tar.gz.sig < taji-<version>.tar.gz

version="${1:?usage: tag.sh <version> <out dir>}"
out="${2:?usage: tag.sh <version> <out dir>}"
tag="v$version"
tarball="taji-$version.tar.gz"
dmg="Taji-macos-arm64.dmg"
exe="Taji-windows-x64-setup.exe"
refuse() { echo "tag.sh: $*" >&2; exit 1; }

cd "$(git rev-parse --show-toplevel)"
mkdir -p "$out"
[ -z "$(ls -A "$out")" ] || refuse "$out is not empty"
out="$(cd "$out" && pwd)"

# ssh-keygen never expands a `~/` key path, and a refusal after the tag exists leaves a half-cut release.
key="$(git config --type=path user.signingkey || true)"
{ [ -f "$key" ] && [ -r "$key" ]; } || refuse "user.signingkey '$(git config user.signingkey || true)' is not a readable key file"
allowed="$PWD/.github/allowed_signers"

[ -z "$(git status --porcelain)" ] || refuse "the working tree is not clean"
git fetch -q origin main
[ "$(git rev-parse HEAD)" = "$(git rev-parse origin/main)" ] || refuse "HEAD is not origin/main"

git rev-parse -q --verify "refs/tags/$tag" >/dev/null && refuse "tag $tag exists"
heading="$(grep -m1 '^## ' CHANGELOG.md || true)"
date="${heading#"## [$version] - "}"
iso_date() {
  case "$1" in [0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]) ;; *) return 1 ;; esac
  [ "$(date -j -f %Y-%m-%d "$1" +%Y-%m-%d 2>/dev/null || date -d "$1" +%Y-%m-%d 2>/dev/null)" = "$1" ]
}
iso_date "$date" || refuse "CHANGELOG.md's first section is not '## [$version] - <YYYY-MM-DD>' with a real date"
cargo_version="$(sed -n 's/^version = "\(.*\)"$/\1/p' Cargo.toml | head -1)"
[ "$cargo_version" = "$version" ] || refuse "Cargo.toml's [workspace.package] is version $cargo_version"
package_version="$(sed -n 's/^  "version": "\(.*\)",$/\1/p' package.json | head -1)"
[ "$package_version" = "$version" ] || refuse "package.json is version $package_version"

awk -v h="$heading" '$0 == h { on = 1; next } on && /^## / { exit } on' CHANGELOG.md > "$out/notes.md"
grep -q '[^[:space:]]' "$out/notes.md" || refuse "CHANGELOG.md's $version section is empty"

git -c user.signingkey="$key" tag -s "$tag" -m "Taji $version"
git -c gpg.minTrustLevel=fully -c gpg.ssh.allowedSignersFile="$allowed" tag -v "$tag" >/dev/null 2>&1 \
  || { git tag -d "$tag" >/dev/null; refuse "tag $tag does not verify against .github/allowed_signers"; }

git archive --format=tar.gz --prefix="taji-$version/" -o "$out/$tarball" "$tag"
ssh-keygen -q -Y sign -f "$key" -n file "$out/$tarball"
ssh-keygen -q -Y verify -f "$allowed" -I taji-release -n file -s "$out/$tarball.sig" < "$out/$tarball" >/dev/null \
  || refuse "$tarball.sig does not verify against .github/allowed_signers"

cat >> "$out/notes.md" <<EOF

---

\`$tarball\` sha256 \`$(shasum -a 256 "$out/$tarball" | cut -d' ' -f1)\`, tag $tag at commit \`$(git rev-parse "$tag^{commit}")\`.

Check the tag in a clone of github.com/TajiAI/Taji: \`git -c gpg.minTrustLevel=fully -c gpg.ssh.allowedSignersFile=.github/allowed_signers tag -v $tag\`
Check the tarball: \`ssh-keygen -Y verify -f .github/allowed_signers -I taji-release -n file -s $tarball.sig < $tarball\`

Taji is published only at github.com/TajiAI/Taji.
EOF

cat <<EOF
Cut $tag in $out. The maintainer's steps, for $(git rev-parse --short "$tag^{commit}"):
  gh api repos/TajiAI/Taji/immutable-releases --jq .enabled   # true, else stop: only an immutable release passes verify-asset
  git push origin $tag
  gh api repos/TajiAI/Taji/git/tags/$(git rev-parse "$tag") --jq .verification   # "verified": true, else stop
  gh run watch \$(gh run list -w release.yml -b $tag -L 1 --json databaseId --jq '.[0].databaseId') --exit-status   # CI drafts the release with the .dmg and .exe
  gh release download $tag -D $out -p $dmg -p $exe
  for f in $out/$dmg $out/$exe; do gh attestation verify "\$f" -R TajiAI/Taji --signer-workflow TajiAI/Taji/.github/workflows/release.yml --source-ref refs/tags/$tag; done
  (cd $out && shasum -a 256 $tarball $tarball.sig $dmg $exe > SHA256SUMS && ssh-keygen -Y sign -f $key -n file SHA256SUMS && ssh-keygen -Y verify -f $allowed -I taji-release -n file -s SHA256SUMS.sig < SHA256SUMS)
  gh release upload $tag $out/$tarball $out/$tarball.sig $out/SHA256SUMS $out/SHA256SUMS.sig
  gh release edit $tag --notes-file $out/notes.md
  [ "\$(gh release view $tag --json assets --jq '[.assets[].name]|sort|join(" ")')" = "SHA256SUMS SHA256SUMS.sig $dmg $exe $tarball $tarball.sig" ]   # six assets, else fix the draft: publishing makes it immutable
  gh release edit $tag --draft=false
  gh release verify $tag && for f in $out/$tarball $out/$dmg $out/$exe $out/SHA256SUMS; do gh release verify-asset $tag "\$f"; done
  Discord #releases, after the publish (a draft's URL 404s): post "Taji $version: <one line>. https://github.com/TajiAI/Taji/releases/tag/$tag", mentioning @Release pings (then Publish if the channel is an Announcement channel)
EOF
