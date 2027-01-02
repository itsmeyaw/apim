#!/bin/sh
# Runs scripts/release-gate.sh against recorded answers of the GitHub API, with a stand-in for `gh`.
# Publishes and changes nothing.
set -u
cd "$(dirname "$0")/.." || exit 1
stub=$(mktemp -d)
trap 'rm -rf "$stub"' EXIT
cat >"$stub/gh" <<'GH'
#!/bin/sh
[ "$*" = "api repos/o/r/environments/release" ] || exit 9
printf '%s' "$ANSWER"
exit "$STATUS"
GH
chmod +x "$stub/gh"
failed=0

# check EXPECTED_EXIT NAME GH_EXIT ANSWER
check() {
    output=$(PATH="$stub:$PATH" GITHUB_REPOSITORY=o/r STATUS=$3 ANSWER=$4 sh scripts/release-gate.sh 2>&1)
    status=$?
    if [ "$status" -ne "$1" ] || { [ "$1" -ne 0 ] && ! printf '%s' "$output" | grep -q '^::error::'; }; then
        echo "release gate, $2: exit $status, expected $1: $output" >&2
        failed=1
    fi
}

# Recorded from repos/itsmeyaw/mockaw, which had no environment.
check 1 'no environment' 1 '{"message":"Not Found","documentation_url":"https://docs.github.com/rest/deployments/environments#get-an-environment","status":"404"}'
# Recorded from repos/astral-sh/uv, shortened.
check 1 'no reviewer rule' 0 '{"name":"release","can_admins_bypass":false,"protection_rules":[{"id":51747325,"type":"branch_policy"}]}'
# Recorded from repos/pypa/pip, shortened.
check 0 'required reviewers' 0 '{"name":"PyPI","protection_rules":[{"id":27703706,"type":"branch_policy"},{"id":27703711,"type":"required_reviewers","prevent_self_review":false,"reviewers":[{"type":"Team","reviewer":{"slug":"pip-committers"}}]}]}'
check 1 'a rule naming nobody' 0 '{"name":"release","protection_rules":[{"type":"required_reviewers","reviewers":[]}]}'
check 1 'API error' 1 '{"message":"Resource not accessible by integration","status":"403"}'
check 1 'failed call with a good answer' 1 '{"protection_rules":[{"type":"required_reviewers","reviewers":[{"type":"User"}]}]}'
check 1 'empty answer' 0 ''
check 1 'not JSON' 0 '<html>'

[ "$failed" -eq 0 ] && echo "release gate: all cases passed"
exit "$failed"
