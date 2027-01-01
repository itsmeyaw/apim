#!/bin/sh
# Runs scripts/cut-release.sh in a small throwaway repository. Needs `git-cliff` and `cargo`.
# Publishes and changes nothing.
set -eu
cd "$(dirname "$0")/.."
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
mkdir -p "$tmp/scripts" "$tmp/app/src"
cp scripts/cut-release.sh scripts/changes.sh "$tmp/scripts/"
cp cliff.toml "$tmp/"
cd "$tmp"
printf '[workspace]\nmembers = ["app"]\nresolver = "3"\n\n[workspace.package]\nversion = "0.1.0"\n' >Cargo.toml
printf '[package]\nname = "app"\nversion.workspace = true\nedition = "2024"\n' >app/Cargo.toml
: >app/src/lib.rs
printf '# Changelog\n\nAbout.\n\n## Unreleased\n\nBy hand.\n' >CHANGELOG.md
cargo generate-lockfile --quiet --offline
git init -q
git config user.name test
git config user.email test@example.com
git config commit.gpgsign false
git config tag.gpgsign false

fail() {
    echo "cut release: $1" >&2
    cat CHANGELOG.md log >&2
    exit 1
}
commit() {
    git add -A
    git commit -q --allow-empty -m "$1"
}
# cuts VERSION [WANTED]: releases it, as the workflow does.
cuts() {
    got=$(scripts/cut-release.sh "${2:-}" 2>log) || fail "stopped instead of $1"
    [ "$got" = "$1" ] || fail "gave $got instead of $1"
    grep -qx "version = \"$1\"" Cargo.toml || fail "$1 is not in Cargo.toml"
    cargo metadata --locked --offline --no-deps --format-version 1 >/dev/null || fail "$1 is not in Cargo.lock"
    grep -qx "version = \"$1\"" Cargo.lock || fail "$1 is not in Cargo.lock"
    commit "chore(release): $1"
    git tag -a "v$1" -m "$1"
}
# refuses NAME [WANTED]: stops and leaves every file alone.
refuses() {
    if scripts/cut-release.sh "${2:-}" >log 2>&1; then fail "$1 was not refused"; fi
    grep -q '^::error::' log || fail "$1 gives no reason"
    [ -z "$(git status --porcelain --untracked-files=no)" ] || fail "$1 changed files"
}
changes() {
    [ "$(scripts/changes.sh "$1")" = "$2" ] || fail "wrong changes of $1"
}

printf 'log\n' >.gitignore
commit 'feat: not listed, as the first text is by hand'
cuts 0.1.0
changes 0.1.0 'By hand.'
changes Unreleased ''
refuses 'no change'

commit 'docs: not for users'
commit 'feat(ci): not for users'
refuses 'no change for users'
refuses 'no change for users, with a version' 0.1.1

commit 'fix(cli): stop on Ctrl+C'
cuts 0.1.1
changes 0.1.1 '### Fixed

- cli: stop on Ctrl+C'

commit 'perf: start faster'
commit 'feat(desktop): add tabs'
commit 'refactor!: rename the command'
for version in 0.1.1 0.1.0 0.0.9 1.0 v1.0.0 1.0.0-rc.1 1.0.1000 01.0.0; do refuses "$version" "$version"; done
cuts 0.2.0
changes 0.2.0 '### Breaking changes

- rename the command

### New

- desktop: add tabs

### Faster

- start faster'

git tag v0.3.0-rc.1
commit 'fix: one more'
cuts 1.0.0 1.0.0
changes 1.0.0 '### Fixed

- one more'
changes 0.1.0 'By hand.'

commit 'feat!: drop old files'
cuts 2.0.0
[ "$(grep '^## ' CHANGELOG.md | cut -d' ' -f2 | tr '\n' ' ')" = '2.0.0 1.0.0 0.2.0 0.1.1 0.1.0 ' ] || fail 'wrong order'
[ "$(cat -s CHANGELOG.md)" = "$(cat CHANGELOG.md)" ] || fail 'double blank lines'
echo "cut release: all cases passed"
