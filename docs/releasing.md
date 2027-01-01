# Making a release

1. On GitHub, **Actions > Cut release > Run workflow**, on `main`. Or: `gh workflow run cut-release.yml`.
   CI has to have passed for the newest commit.
2. Wait for the **Release** run that it starts. It builds, installs and tests every package.
3. Look at the packages and at `notes.md` in the artifact `release`, then **Review deployments >
   Approve**. This publishes everything: the container image, the release page and the update that
   installed apps are offered.

Homebrew and Scoop take over a published release within a day. To do it at once:
`gh workflow run update.yml -R itsmeyaw/homebrew-tap` and the same for `itsmeyaw/scoop-bucket`. GitHub
switches the daily run off after 60 days without a commit there; `gh workflow enable update.yml` with
the same `-R` switches it on again.

## The version

The commits since the last release decide: a `feat` gives a new minor version, a `fix` or `perf` a new
patch, and a breaking change (`feat!`) a new major version, or a minor one before 1.0.0. Any other
commits alone give no release.

To choose it yourself: `gh workflow run cut-release.yml -f version=1.0.0`. The first release takes the
version in `Cargo.toml`. Versions only go up, as `MAJOR.MINOR.PATCH` with minor and patch up to 999.

## The changelog

`CHANGELOG.md` gets a section made from the `feat`, `fix`, `perf` and breaking commits (`cliff.toml`). To
write it yourself, put the text under a heading `## Unreleased` before you start; it is then used as it
is, **instead of** the list of commits. The same text goes on the release page and into the app's
update window, which shows it as plain text, cut at 4000 characters.

## When something goes wrong

- **Before the approval**, nothing is public. Fix it on `main` and cut the next version. An unused tag
  may stay.
- **A job failed by chance**: run the failed jobs again.
- **A bad release is out**: publish a higher version with the fix. Installed apps never go back.

A tag `v1.2.3-rc.1`, made and pushed by hand, gives a prerelease: `Cargo.toml` must have the same version,
`CHANGELOG.md` needs text under `## Unreleased`, and no app is offered it.
