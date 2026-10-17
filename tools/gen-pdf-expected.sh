#!/bin/sh
# Regenerates the expected outputs of the CLI's interactive-PDF tests by
# running the reference luatex on each crates/retex-cli/tests/data/interactive/*.tex
# (ini mode, uncompressed PDF): <name>.pdf.expected (the PDF file) and
# <name>.log.expected (the log without its banner line). TZ=UTC and
# SOURCE_DATE_EPOCH=0 fix the dates.
set -e
dir=$(cd "$(dirname "$0")/../crates/retex-cli/tests/data/interactive" && pwd)
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
cp "$dir"/*.tex "$dir"/*.txt "$tmp/"
for f in "$dir"/*.tex; do
  name=$(basename "$f" .tex)
  (cd "$tmp" && TZ=UTC SOURCE_DATE_EPOCH=0 FORCE_SOURCE_DATE=1 MKTEXFMT=0 \
     luatex -ini -interaction=nonstopmode "$name.tex" </dev/null >/dev/null 2>&1 || true)
  cp "$tmp/$name.pdf" "$dir/$name.pdf.expected"
  tail -n +2 "$tmp/$name.log" > "$dir/$name.log.expected"
done
