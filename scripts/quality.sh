#!/bin/sh
# The Rust quality gate. OpenCode (.opencode/plugins/rust-quality), CI and people all run this file.
# Every check runs even after a failure, so one run shows everything there is to fix.
cd "$(dirname "$0")/.." || exit 1
status=0
cargo fmt --all --check || status=1
# -F also covers a crate that forgets to inherit the workspace lints.
CARGO_BUILD_WARNINGS=deny cargo clippy --quiet --locked --workspace --all-targets --all-features --keep-going -- -F unsafe_code || status=1
# Separate test files may repeat their setup. Inline test modules are still checked for copies.
npx --yes jscpd@5.5.0 . --format rust --ignore '**/tests/**,**/tests.rs,**/benches/**' --mode weak --min-tokens 75 --reporters ai --exit-code 1 || status=1
exit $status
