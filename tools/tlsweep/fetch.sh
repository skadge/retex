#!/bin/sh
# fetch.sh FILE: downloads FILE from tlnet's archive and unpacks it under src/PKG.
f=$1; pkg=${f%%.*}
[ -e "src/.done/$f" ] && exit 0
mkdir -p src/.done "src/$pkg"
curl -sfL --retry 3 -o "dl/$f" "https://mirror.ctan.org/systems/texlive/tlnet/archive/$f" || { echo "FAIL $f"; exit 0; }
tar -xJf "dl/$f" -C "src/$pkg" --exclude='tlpkg' 2>/dev/null
rm -f "dl/$f"; touch "src/.done/$f"
