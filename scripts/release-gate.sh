#!/bin/sh
# Stops a release unless the `release` environment of $GITHUB_REPOSITORY asks someone to approve it.
# GitHub creates a missing environment without any rule, so the job alone would publish at once.
# Only reads. Needs `gh` (with GH_TOKEN) and `jq`. Test: scripts/release-gate-test.sh.
set -u

stop() {
    echo "::error::$1 Nothing was published. In Settings > Environments > release, add required reviewers, then run the failed jobs again."
    exit 1
}

answer=$(gh api "repos/$GITHUB_REPOSITORY/environments/release") ||
    stop "Cannot read the release environment; it may not exist."
reviewers=$(printf '%s' "$answer" |
    jq '[.protection_rules[]? | select(.type == "required_reviewers") | .reviewers[]?] | length') ||
    stop "Cannot understand what GitHub says about the release environment."
[ "${reviewers:-0}" -gt 0 ] || stop "The release environment has no required reviewers."
echo "The release environment asks for an approval."
