## Development

- Use `caveman` skill, including for subagents.
- Use `caveman-commit` skill for commit message.
- Use `code-review`, `rust-best-practices`, and `rust-perf` skills for review.
- Use `rust-*` skills for implementation and test.
- Run `scripts/quality.sh` before you finish Rust work. OpenCode also runs it after each turn that edits Rust and sends failures back.
- Fix the code when the gate fails. Do not loosen `Cargo.toml` lints, `clippy.toml` or the script. For a wrong finding, use `#[expect(lint, reason = "...")]` on the smallest item.
- Commit in small functional changes.
- Always add one-line comment citation to the standard for a logic. For example: `RFC 1034 §4.3.2: xxxxx`.
- Use `implement` skills for implementation.
- Use `caveman-commit` skill for a PR title and `pr` skill for writing the PR body.

## Agent skills

### Issue tracker

GitHub Issues via `gh`; PRs are not a triage surface. See `docs/agents/issue-tracker.md`.

### Triage labels

Use the five canonical labels (`needs-triage`, `needs-info`, `ready-for-agent`, `ready-for-human`, `wontfix`). See `docs/agents/triage-labels.md`.

### Domain docs

Use the single-context layout (`GLOSSARY.md` + `docs/adr/`). See `docs/agents/domain.md`.
