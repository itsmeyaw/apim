#!/bin/sh
# Prints what CHANGELOG.md says about a version, or about "Unreleased", without the heading.
#
#     scripts/changes.sh VERSION
set -eu
awk -v version="$1" '
    /^## / { on = ($2 == version); next }
    on && (NF || started) { started = 1; lines = lines $0 "\n"; if (NF) text = lines }
    END { printf "%s", text }
' "$(dirname "$0")/../CHANGELOG.md"
