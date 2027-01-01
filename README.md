<h1>
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="packaging/brand/logo-dark.svg">
    <img src="packaging/brand/logo-light.svg" alt="Mockaw" width="320">
  </picture>
</h1>

Mock HTTP APIs on your own computer: a desktop app and a `mockaw` command that read and write
[Mockoon](https://mockoon.com) environment files. Written in Rust.

Mockaw is **not affiliated with Mockoon**.

## Install

**The first release is pending**, so there is nothing to download yet. Until then, build from source
(below). The release will have:

- a desktop app for macOS (Apple Silicon), Windows (x64) and Linux (x64, `.deb` and AppImage),
- the `mockaw` command for macOS, Windows and Linux (x64 and arm64),
- a container image, `ghcr.io/itsmeyaw/mockaw`,
- both with [Homebrew](https://github.com/itsmeyaw/homebrew-tap) on macOS and
  [Scoop](https://github.com/itsmeyaw/scoop-bucket) on Windows, and the command with Homebrew on
  Linux.

The packages are not signed, so macOS and Windows warn at the first start; the release notes say what
to do.

The desktop app looks for a new version at the start and once a day, which **Settings** can switch
off, and installs it only after you agree ([how](docs/update-key.md#what-the-app-does)).

## First use

In the app, open an environment file (`.json`), or make a new one or the example, and press
**Start**. The header shows the address. If you have Mockoon, the app offers to copy its
environments; your Mockoon files are not changed.

## Command line

```sh
mockaw start --data ./environment.json          # serve it; Ctrl+C stops
mockaw validate --data ./environment.json       # check the file
mockaw import --input openapi.yaml --output environment.json
mockaw dockerize --data ./environment.json --port 3000 --output ./build/Dockerfile
mockaw --help                                   # everything, including `export` and `mcp`
```

## Use with a coding agent

`mockaw skill` prints a guide to making and testing a mock. To install it as an
[Agent Skill](https://agentskills.io), with `mockaw` on your `PATH` (Claude Code reads
`~/.claude/skills/` instead):

```sh
mkdir -p .agents/skills/mockaw && mockaw skill > .agents/skills/mockaw/SKILL.md
```

## Docker

```sh
docker run -p 3000:3000 -v "$PWD/environment.json:/data/environment.json:ro" \
  ghcr.io/itsmeyaw/mockaw --data /data/environment.json
```

Before the first release, build the image here: `docker build -t mockaw .`, and use `mockaw` as the
image name.

## Differences from Mockoon

Most of Mockoon works the same way. What does not is listed in
[docs/known-differences.md](docs/known-differences.md).

## Build from source

Rust comes from `rust-toolchain.toml`. On Linux the desktop app also needs `libxkbcommon-dev` and
`libwayland-dev`.

```sh
cargo run --release -p mockaw-cli -- start --data ./environment.json
cargo run --release -p mockaw-desktop
```

`scripts/quality.sh` is the check every change passes. `scripts/package.sh` builds the release
packages of the system it runs on; [docs/dmg-window.md](docs/dmg-window.md) is about the window of the
Mac disk image.

## Licence

[Apache 2.0](LICENSE). Parts are derived from Mockoon and other projects under their own licences:
see [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).
