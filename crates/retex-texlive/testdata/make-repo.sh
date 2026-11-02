#!/bin/sh
# Makes the test repository `repo/` (TeX Live's layout: tlpkg/ and
# archive/) with a tiny package database signed by the test key
# `test-key.sec.asc` (made with `gpg --quick-gen-key`, RSA 2048, no
# passphrase; for these tests only). Needs gpg, xz, tar, sha512sum.
# Run from this directory: sh make-repo.sh
set -eu
G=$(mktemp -d)
trap 'rm -rf "$G"' EXIT
gpg --homedir "$G" --batch --import test-key.sec.asc 2>/dev/null
rm -rf repo
mkdir -p repo/tlpkg repo/archive
W=$(mktemp -d)
# As in TeX Live's archives of relocatable packages: paths relative to
# texmf-dist, and the package's tlpobj.
mkdir -p "$W/tex/latex/demo" "$W/doc/latex/demo" "$W/tlpkg/tlpobj"
printf '\\ProvidesPackage{demo}[2025/01/01]\n\\def\\demo{Demo}\n' > "$W/tex/latex/demo/demo.sty"
printf 'demo.cfg\n' > "$W/tex/latex/demo/demo.cfg"
printf 'documentation\n' > "$W/doc/latex/demo/README"
printf 'name demo\n' > "$W/tlpkg/tlpobj/demo.tlpobj"
(cd "$W" && tar --owner=0 --group=0 --mtime=2025-01-01 -cf - tex doc tlpkg | xz -9 > archive.tar.xz)
cp "$W/archive.tar.xz" repo/archive/demo.tar.xz
cp "$W/archive.tar.xz" repo/archive/broken.tar.xz
rm -rf "$W"
size=$(wc -c < repo/archive/demo.tar.xz | tr -d ' ')
sum=$(sha512sum repo/archive/demo.tar.xz | cut -d' ' -f1)
cat > "$G/texlive.tlpdb" <<TLPDB
name 00texlive.config
category TLCore
depend release/2025

name collection-latexextra
category Collection
depend demo
depend broken

name demo
category Package
revision 42
containersize $size
containerchecksum $sum
runfiles size=2
 RELOC/tex/latex/demo/demo.sty
 RELOC/tex/latex/demo/demo.cfg

name broken
category Package
revision 7
containersize $size
containerchecksum 00$sum
runfiles size=1
 RELOC/tex/latex/broken/broken.sty
TLPDB
xz -9 -c "$G/texlive.tlpdb" > repo/tlpkg/texlive.tlpdb.xz
(cd "$G" && sha512sum texlive.tlpdb) > repo/tlpkg/texlive.tlpdb.sha512
gpg --homedir "$G" --batch --yes --textmode --digest-algo SHA512 --armor \
  --detach-sign -o repo/tlpkg/texlive.tlpdb.sha512.asc repo/tlpkg/texlive.tlpdb.sha512
