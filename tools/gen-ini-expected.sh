#!/bin/sh
# Regenerates expected logs for the engine's ini-mode regression tests by
# running the reference luatex on each crates/retex-engine/tests/ini/*.tex.
# Output: <name>.log.expected (the log without its first banner line) and
# <name>.term.expected (terminal output without the banner).
set -e
dir=$(cd "$(dirname "$0")/../crates/retex-engine/tests/ini" && pwd)
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
for f in "$dir"/*.tex; do
  name=$(basename "$f" .tex)
  cp "$f" "$tmp/"
  (cd "$tmp" && SOURCE_DATE_EPOCH=0 FORCE_SOURCE_DATE=1 MKTEXFMT=0 \
     luatex -ini -interaction=nonstopmode "$name.tex" </dev/null >"$name.term" 2>&1 || true)
  tail -n +2 "$tmp/$name.log" > "$dir/$name.log.expected"
  tail -n +2 "$tmp/$name.term" > "$dir/$name.term.expected"
done
