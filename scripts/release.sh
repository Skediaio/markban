#!/bin/sh
# Prepare release vX.Y.Z: set the workspace version, date the changelog, commit and tag. Never pushes.
# Usage: scripts/release.sh X.Y.Z   (see docs/releasing.md)
set -eu

version=${1:-}
if ! printf '%s' "$version" | grep -Eq '^[0-9]+\.[0-9]+\.[0-9]+$'; then
  echo "usage: scripts/release.sh X.Y.Z (numbers only, got '$version')" >&2; exit 2
fi

cd "$(dirname "$0")/.."
tag="v$version"

[ "$(git branch --show-current)" = main ] || { echo "release from main only" >&2; exit 1; }
[ -z "$(git status --porcelain)" ] || { echo "working tree is not clean; commit or stash first" >&2; exit 1; }
! git rev-parse -q --verify "refs/tags/$tag" >/dev/null || { echo "tag $tag already exists" >&2; exit 1; }
grep -q '^## Unreleased$' CHANGELOG.md || { echo "CHANGELOG.md has no '## Unreleased' section" >&2; exit 1; }

old=$(sed -n 's/^version = "\(.*\)"$/\1/p' Cargo.toml | head -n 1)
[ -n "$old" ] || { echo "no workspace version in Cargo.toml" >&2; exit 1; }
[ "$old" != "$version" ] || { echo "Cargo.toml is already at $version" >&2; exit 1; }

# Workspace version, then the workspace crates' entries in Cargo.lock (name line followed by version line).
sed -i.bak "0,/^version = \"$old\"$/s//version = \"$version\"/" Cargo.toml
awk -v old="$old" -v new="$version" '
  /^name = "(markban|markban-[a-z]+|xtask)"$/ { ours = 1; print; next }
  ours && $0 == "version = \"" old "\"" { print "version = \"" new "\""; ours = 0; next }
  { ours = 0; print }
' Cargo.lock > Cargo.lock.new
mv Cargo.lock.new Cargo.lock

# Date the Unreleased section, open a fresh one and add the compare link.
today=$(date +%Y-%m-%d)
prev=$(git describe --tags --abbrev=0 --match 'v[0-9]*' 2>/dev/null || true)
awk -v v="$version" -v d="$today" '
  $0 == "## Unreleased" { print; print ""; print "## [" v "] - " d; next }
  { print }
' CHANGELOG.md > CHANGELOG.md.new
if [ -n "$prev" ]; then
  awk -v v="$version" -v p="$prev" -v t="$tag" '
    !done && /^\[[0-9]+\.[0-9]+\.[0-9]+\]: / {
      print "[" v "]: https://github.com/Skediaio/markban/compare/" p "..." t; done = 1
    }
    { print }
  ' CHANGELOG.md.new > CHANGELOG.md
  rm CHANGELOG.md.new
else
  mv CHANGELOG.md.new CHANGELOG.md
fi
rm -f Cargo.toml.bak

git diff --stat
git add Cargo.toml Cargo.lock CHANGELOG.md
git commit -q -m "chore(release): $tag"
git tag -a "$tag" -m "markban $tag"
echo "Tagged $tag. Push with: git push origin main && git push origin $tag"
