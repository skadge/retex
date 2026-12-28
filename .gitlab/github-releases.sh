#!/bin/sh
# Copies to GitHub (GH_REPO) the releases of the GitLab project
# (CI_API_V4_URL, CI_PROJECT_ID, CI_PROJECT_URL) that it does not have,
# the oldest first: their notes and their files. The job "github-release"
# of .gitlab-ci.yml runs it; it needs curl, jq and gh, and GH_TOKEN.
# With --dry-run, it only names them.
set -eu

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
api="$CI_API_V4_URL/projects/$CI_PROJECT_ID/releases"

page=1
: > "$work/releases"
while :; do
  curl -fsS --retry 3 "$api?per_page=100&page=$page" > "$work/page"
  [ "$(jq length "$work/page")" -gt 0 ] || break
  jq -c '.[]' "$work/page" >> "$work/releases"
  page=$((page + 1))
done
gh release list --repo "$GH_REPO" --limit 1000 --json tagName,isDraft \
  --jq '.[] | select(.isDraft | not) | .tagName' > "$work/there"

# GitHub's "latest" release: the highest version that is no pre-release
# (not the last one published, which may be of an older series).
latest=$(jq -r .tag_name "$work/releases" | grep -E '^v?[0-9]+\.[0-9]+\.[0-9]+$' |
  sed 's/^v//' | sort -t. -k1,1n -k2,2n -k3,3n | tail -n 1)

jq -sr 'sort_by(.released_at)[].tag_name' "$work/releases" > "$work/tags"
while read -r tag; do
  ! grep -qxF "$tag" "$work/there" || continue
  echo "== $tag"
  [ "${1:-}" != --dry-run ] || continue
  jq -c --arg t "$tag" 'select(.tag_name == $t)' "$work/releases" > "$work/release"
  mkdir "$work/files"
  jq -r '.assets.links[].url' "$work/release" > "$work/urls"
  while read -r url; do
    curl -fsSL --retry 3 -o "$work/files/$(basename "$url")" "$url"
  done < "$work/urls"
  {
    jq -r '.description // ""' "$work/release"
    printf '\nBuilt and published on GitLab: %s/-/releases/%s\n' "$CI_PROJECT_URL" "$tag"
  } > "$work/notes.md"
  set -- --latest=false
  [ "${tag#v}" != "$latest" ] || set -- --latest
  case $tag in *-*) set -- "$@" --prerelease ;; esac
  for f in "$work"/files/*; do
    [ ! -e "$f" ] || set -- "$@" "$f"
  done
  gh release create "$tag" --repo "$GH_REPO" --verify-tag \
    --title "$(jq -r '.name // .tag_name' "$work/release")" \
    --notes-file "$work/notes.md" "$@" < /dev/null
  rm -r "$work/files"
  set --
done < "$work/tags"
