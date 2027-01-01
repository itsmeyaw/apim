#!/bin/sh
# Writes the next version into Cargo.toml, Cargo.lock and CHANGELOG.md, and prints it. Commits,
# tags and pushes nothing: .github/workflows/cut-release.yml does (docs/releasing.md).
#
#     scripts/cut-release.sh [VERSION]
#
# Without VERSION, the commits since the last tag decide. Needs `git-cliff`, `cargo` and all tags.
set -eu
cd "$(dirname "$0")/.."

stop() {
    echo "::error::$1" >&2
    exit 1
}

last=$(git tag --list 'v*' --sort=-v:refname | grep -xE 'v[0-9]+\.[0-9]+\.[0-9]+' | head -n 1) || true
version=${1:-}
if [ -z "$version" ] && [ -z "$last" ]; then
    version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -n 1)
elif [ -z "$version" ]; then
    version=$(git-cliff --bumped-version)
    version=${version#v}
fi
# As scripts/update-feed.sh needs it.
part='(0|[1-9][0-9]{0,2})'
printf '%s\n' "$version" | grep -qxE "(0|[1-9][0-9]*)\.$part\.$part" ||
    stop "'$version' is not MAJOR.MINOR.PATCH with minor and patch up to 999."
[ "v$version" != "$last" ] || stop "$version is released already, and no commit since asks for a new version."
# Installed apps never go back to a lower version.
[ "$(printf '%s\n' "${last#v}" "$version" | sort -V | tail -n 1)" = "$version" ] ||
    stop "$version is lower than $last."

# What someone wrote under "Unreleased" is used as it is, instead of the list of commits.
changes=$(scripts/changes.sh Unreleased)
[ -n "$changes" ] || changes=$(git-cliff --unreleased --strip all | sed '/./,$!d')
[ -n "$changes" ] || stop "No change a user would notice since $last. To release anyway, describe it under '## Unreleased' in CHANGELOG.md."
{
    sed '/^## /,$d' CHANGELOG.md
    printf '## %s - %s\n\n%s\n' "$version" "$(date -u +%F)" "$changes"
    awk '/^## / { on = ($2 != "Unreleased"); if (on) print "" } on' CHANGELOG.md
} | cat -s >CHANGELOG.md.new
mv CHANGELOG.md.new CHANGELOG.md

sed "s/^version = \".*\"/version = \"$version\"/" Cargo.toml >Cargo.toml.new
mv Cargo.toml.new Cargo.toml
cargo update --quiet --workspace

echo "$version"
