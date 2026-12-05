#!/bin/sh
# Makes the test repository `repo/` (TeX Live's layout: tlpkg/ and
# archive/) with a tiny package database signed by the test key
# `test-key.sec.asc` (made with `gpg --quick-gen-key`, RSA 2048, no
# passphrase; for these tests only). Needs gpg, xz, tar, sha512sum.
# Run from this directory: sh make-repo.sh
#
# Packages: `demo` (demo.sty, demo.cfg, a font map), `broken` (its
# checksum does not match), `demo-bib` (a BibTeX style), and for retex's own tree `kpathsea` (a
# small texmf.cnf with TeX Live's layout), `hyphen-base` (the static
# starts of the language files) and `hyphen-demo` (an AddHyphen line).
set -eu
G=$(mktemp -d)
trap 'rm -rf "$G"' EXIT
gpg --homedir "$G" --batch --import test-key.sec.asc 2>/dev/null
rm -rf repo
mkdir -p repo/tlpkg repo/archive

# pack NAME DIR...: the archive of the files in $W, as TeX Live's
# archives of relocatable packages are (paths relative to texmf-dist,
# and the package's tlpobj).
pack() {
  name=$1; shift
  (cd "$W" && tar --owner=0 --group=0 --mtime=2025-01-01 --sort=name -cf - "$@" | xz -9 > "$G/$name.tar.xz")
  cp "$G/$name.tar.xz" "repo/archive/$name.tar.xz"
  rm -rf "$W"
}

W=$(mktemp -d)
mkdir -p "$W/tex/latex/demo" "$W/doc/latex/demo" "$W/tlpkg/tlpobj" "$W/fonts/map/dvips/demo"
printf '\\ProvidesPackage{demo}[2025/01/01]\n\\def\\demo{Demo}\n' > "$W/tex/latex/demo/demo.sty"
printf 'demo.cfg\n' > "$W/tex/latex/demo/demo.cfg"
printf 'demo10 Demo-Regular <demo10.pfb\n' > "$W/fonts/map/dvips/demo/demo.map"
printf 'documentation\n' > "$W/doc/latex/demo/README"
printf 'name demo\n' > "$W/tlpkg/tlpobj/demo.tlpobj"
pack demo tex fonts doc tlpkg
cp repo/archive/demo.tar.xz repo/archive/broken.tar.xz

W=$(mktemp -d)
mkdir -p "$W/bibtex/bst/demo-bib" "$W/tlpkg/tlpobj"
cat > "$W/bibtex/bst/demo-bib/demobib.bst" <<'BST'
ENTRY { title } {} {}
FUNCTION {begin.bib} { "\begin{thebibliography}{9}" write$ newline$ }
FUNCTION {book} { "\bibitem{" cite$ * "} " * title * write$ newline$ }
FUNCTION {end.bib} { "\end{thebibliography}" write$ newline$ }
READ
EXECUTE {begin.bib}
ITERATE {call.type$}
EXECUTE {end.bib}
BST
printf 'name demo-bib\n' > "$W/tlpkg/tlpobj/demo-bib.tlpobj"
pack demo-bib bibtex tlpkg

W=$(mktemp -d)
mkdir -p "$W/texmf-dist/web2c"
cat > "$W/texmf-dist/web2c/texmf.cnf" <<'CNF'
% A texmf.cnf with TeX Live's layout, for retex's tests.
TEXMFROOT = $SELFAUTOPARENT
TEXMFDIST = $TEXMFROOT/texmf-dist
TEXMFSYSVAR = $TEXMFROOT/texmf-var
TEXMF = {!!$TEXMFSYSVAR,!!$TEXMFDIST}
TEXMFDBS = {!!$TEXMFSYSVAR,!!$TEXMFDIST}
TEXINPUTS = .;$TEXMF/tex/{latex,generic,}//
TEXFONTMAPS = .;$TEXMF/fonts/map/{pdftex,dvips,}//
TEXFORMATS = .
CNF
pack kpathsea texmf-dist

W=$(mktemp -d)
C="$W/texmf-dist/tex/generic/config"
mkdir -p "$C" "$W/texmf-dist/tex/generic/hyphen"
printf '%% language.us\nenglish hyphen.tex\n=usenglish\n' > "$C/language.us"
printf '%%%% e-TeX V2.0;2\n\\addlanguage {USenglish}{hyphen}{}{2}{3}\n' > "$C/language.us.def"
printf -- '-- language.us.lua\nreturn {\n' > "$C/language.us.lua"
printf '%% hyphen.tex\n' > "$W/texmf-dist/tex/generic/hyphen/hyphen.tex"
pack hyphen-base texmf-dist

entry() {
  f="repo/archive/$1.tar.xz"
  printf 'revision %s\ncontainersize %s\ncontainerchecksum %s\n' "$2" \
    "$(wc -c < "$f" | tr -d ' ')" "$(sha512sum "$f" | cut -d' ' -f1)"
}
cat > "$G/texlive.tlpdb" <<TLPDB
name 00texlive.config
category TLCore
depend release/2025

name collection-latexextra
category Collection
depend demo
depend demo-bib
depend broken

name demo
category Package
$(entry demo 42)
execute addMap demo.map
runfiles size=3
 RELOC/tex/latex/demo/demo.sty
 RELOC/tex/latex/demo/demo.cfg
 RELOC/fonts/map/dvips/demo/demo.map

name demo-bib
category Package
$(entry demo-bib 5)
runfiles size=1
 RELOC/bibtex/bst/demo-bib/demobib.bst

name broken
category Package
revision 7
containersize $(wc -c < repo/archive/broken.tar.xz | tr -d ' ')
containerchecksum 00$(sha512sum repo/archive/broken.tar.xz | cut -d' ' -f1)
runfiles size=1
 RELOC/tex/latex/broken/broken.sty

name hyphen-base
category TLCore
$(entry hyphen-base 78076)
runfiles size=4
 texmf-dist/tex/generic/config/language.us
 texmf-dist/tex/generic/config/language.us.def
 texmf-dist/tex/generic/config/language.us.lua
 texmf-dist/tex/generic/hyphen/hyphen.tex

name hyphen-demo
category TLCore
revision 3
execute AddHyphen name=demoish synonyms=demo-x lefthyphenmin=2 righthyphenmin=3 file=loadhyph-demo.tex file_patterns=hyph-demo.pat.txt file_exceptions=
runfiles size=1
 RELOC/tex/generic/hyph-demo/loadhyph-demo.tex

name kpathsea
category TLCore
$(entry kpathsea 77000)
runfiles size=1
 texmf-dist/web2c/texmf.cnf
TLPDB
xz -9 -c "$G/texlive.tlpdb" > repo/tlpkg/texlive.tlpdb.xz
(cd "$G" && sha512sum texlive.tlpdb) > repo/tlpkg/texlive.tlpdb.sha512
gpg --homedir "$G" --batch --yes --textmode --digest-algo SHA512 --armor \
  --detach-sign -o repo/tlpkg/texlive.tlpdb.sha512.asc repo/tlpkg/texlive.tlpdb.sha512
