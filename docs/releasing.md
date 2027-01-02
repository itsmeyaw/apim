# Making a release

[release-plz](https://release-plz.dev) keeps a pull request open with the next version and its changelog.

1. Read `CHANGELOG.md` in that pull request, and edit it there if you like. Then merge it. This makes
   the tag and starts the **Release** run.
2. Wait for that run. It runs every check of CI, and builds, installs and tests every package.
3. Look at the packages and at `notes.md` in the artifact `release`, then **Review deployments >
   Approve**. This publishes everything: the container image, the release page and the update that
   installed apps are offered.

The install scripts ask for the latest release, so they take a published one at once. They find its
files by the names in `SHA256SUMS`, so a renamed file needs a change in them too.
`https://mockaw.itsmeyaw.id/install.sh` and `/install.ps1` must serve `scripts/install.sh` and
`scripts/install.ps1` from `main`: a change to a script is live once it is merged. The owner of the
domain sets up this hosting.

Homebrew and Scoop take over a published release within a day. To do it at once:
`gh workflow run update.yml -R itsmeyaw/homebrew-tap` and the same for `itsmeyaw/scoop-bucket`. GitHub
switches the daily run off after 60 days without a commit there; `gh workflow enable update.yml` with
the same `-R` switches it on again.

## Once, before the first release

- **Settings > Actions > General**: switch on **Allow GitHub Actions to create and approve pull
  requests**.
- The first version has no pull request, as its text is already in `CHANGELOG.md`. Tag it on `main` by
  hand: `git tag -a v0.1.0 -m "Mockaw 0.1.0" && git push origin v0.1.0`.
- After it is published, check that `docker pull ghcr.io/itsmeyaw/mockaw` works without signing in. If
  not, make the package public in its settings on GitHub.

## The version and the changelog

The commits in `crates/` since the last release decide (`release-plz.toml`): a `feat` gives a new minor
version, a `fix` or `perf` a new patch, and a breaking change (`feat!`) a new major version, or a minor one
before 1.0.0. Other commits open no pull request and are not listed.

- **Another version**: on the branch of the pull request, run `release-plz set-version 1.0.0` and push.
  Versions only go up, as `MAJOR.MINOR.PATCH` with minor and patch up to 999.
- **Edit last**: when `main` moves on, release-plz closes an edited pull request and opens a new one.
- The text goes on the release page and into the app's update window, which shows it as plain text, cut
  at 4000 characters.
- GitHub starts no checks for this pull request by itself, and `main` asks for them. As an administrator,
  merge it without waiting for them: the Release run does them before you approve.

## When something goes wrong

- **Before the approval**, nothing is public. Fix it on `main` and merge the next release pull request. An
  unused tag may stay.
- **A job failed by chance**, also halfway through publishing: run the failed jobs again.
- **A bad release is out**: publish a higher version with the fix. Installed apps never go back.
