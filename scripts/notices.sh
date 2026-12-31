#!/bin/sh
# Writes THIRD_PARTY_LICENSES.txt, which every package and the image hold. Needs cargo-about.
set -e
cd "$(dirname "$0")/.."
cargo about generate --locked --workspace --fail -c packaging/about.toml packaging/licenses.hbs \
    -o THIRD_PARTY_LICENSES.txt
# The fonts Rune carries are under their own licence. Stop if it is ever missed.
for owner in 'The Inter Project Authors' 'IBM Corp'; do
    grep -q "Copyright.*$owner" THIRD_PARTY_LICENSES.txt ||
        { echo "no font licence of $owner" >&2; exit 1; }
done
