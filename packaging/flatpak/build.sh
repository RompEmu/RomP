#!/usr/bin/env bash
# Build the x86_64 Flatpak bundle into dist/.
# Needs flatpak-builder, flatpak, appstreamcli, git, and the Freedesktop SDK 26.08 with the Rust extension.
set -euo pipefail

ROOT=$(cd "$(dirname "$0")/../.." && pwd)
cd "$ROOT"

VERSION=${1:-$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -n 1)}
RELEASE=${VERSION#v}
DIST="$ROOT/dist"
# Fixed paths, all outside the staged source: flatpak-builder keys module caches by manifest
# path when --state-dir is given, and dir sources hash file metadata rather than content.
STATE="$DIST/flatpak-state"
STAGE="$STATE/src"
BUILD="$STATE/build"
REPO="$STATE/repo"
BUNDLE="RomP-${RELEASE}-x86_64.flatpak"
MANIFEST="$STAGE/packaging/flatpak/io.github.rompemu.romp.yaml"

# The manifest's source is ../../: stage only git-visible files so host target/, dist/, and
# .git/ aren't copied into the sandbox, then commit them with fixed metadata so unchanged
# sources hash to the same commit and hit flatpak-builder's module cache.
rm -rf "$STAGE"
mkdir -p "$STAGE" "$STATE"
(
  cd "$ROOT"
  git ls-files -z --cached --others --exclude-standard |
    tar --null --no-recursion --files-from=- -cf - |
    tar -xf - -C "$STAGE"
)
git -C "$STAGE" init -q
git -C "$STAGE" add -A
export GIT_AUTHOR_DATE="@0 +0000" GIT_COMMITTER_DATE="@0 +0000"
git -C "$STAGE" -c user.name=romp-flatpak -c user.email=romp-flatpak@localhost \
  -c commit.gpgsign=false commit -q --no-verify -m staged
unset GIT_AUTHOR_DATE GIT_COMMITTER_DATE

# Point only the staged copy's dir source at that local git repo.
sed -i "s#^      - type: dir\$#      - type: git#; s#^        path: ../../\$#        url: file://$STAGE#" "$MANIFEST"

# Run from $STATE so flatpak-builder's default state dir also stays out of the project tree.
(cd "$STATE" && flatpak-builder --disable-rofiles-fuse --user --force-clean \
  --state-dir="$STATE/builder-state" --repo="$REPO" --arch=x86_64 \
  "$BUILD" "$MANIFEST")
flatpak build-bundle --runtime-repo=https://flathub.org/repo/flathub.flatpakrepo \
  --arch=x86_64 "$REPO" "$DIST/$BUNDLE" io.github.rompemu.romp
(cd "$DIST" && sha512sum "$BUNDLE" > "$BUNDLE.sha512")
echo "Built $DIST/$BUNDLE"
