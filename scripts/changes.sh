#!/bin/sh
# Prints what CHANGELOG.md says about a version, without the heading. Fails if that is nothing.
#
#     scripts/changes.sh VERSION
set -eu
awk -v heading="## [$1]" '
    /^## / { on = (index($0, heading) == 1); next }
    on && (NF || started) { started = 1; lines = lines $0 "\n"; if (NF) text = lines }
    END {
        printf "%s", text
        if (text == "") { print "::error::CHANGELOG.md says nothing about this version" >"/dev/stderr"; exit 1 }
    }
' "$(dirname "$0")/../CHANGELOG.md"
