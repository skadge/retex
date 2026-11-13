#!/bin/sh
# Makes ../retex_VERSION.orig.tar.xz from the tag VERSION, with the crates
# of Cargo.lock vendored in vendor/, for an offline Debian source build
# (debian/README.source).
set -eu
VERSION=${1:?usage: tools/debian-orig.sh VERSION}
TOP=$(git rev-parse --show-toplevel)
WORK=$(mktemp -d)
trap 'rm -rf "$WORK"' EXIT
git -C "$TOP" archive --prefix="retex-$VERSION/" "$VERSION" | tar -x -C "$WORK"
(cd "$WORK/retex-$VERSION" && cargo vendor --locked --versioned-dirs vendor >/dev/null)
# The upstream tarball has no debian/ directory.
rm -rf "$WORK/retex-$VERSION/debian"
tar -C "$WORK" -cJf "$TOP/../retex_$VERSION.orig.tar.xz" "retex-$VERSION"
echo "$TOP/../retex_$VERSION.orig.tar.xz"
