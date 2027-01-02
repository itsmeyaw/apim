<h1 align="center">
  <img src="packaging/brand/banner.svg" alt="Mockaw" width="100%">
</h1>

<div align="center">

**Mock HTTP APIs on your own computer.**<br>
A desktop app and a `mockaw` command, written in Rust.<br>
Both read and write [Mockoon](https://mockoon.com) environment files.

[**Download**](https://github.com/itsmeyaw/mockaw/releases) &nbsp;·&nbsp; [Features](#features) &nbsp;·&nbsp; [Install](#install) &nbsp;·&nbsp; [Command line](#command-line) &nbsp;·&nbsp; [Coding agents](#use-with-a-coding-agent) &nbsp;·&nbsp; [Report an issue](https://github.com/itsmeyaw/mockaw/issues/new)

</div>

The API you need is not ready, costs money, or never fails when you want it to. Describe it in a
file, press **Start**, and your code gets its answers from your own computer: the good ones, the slow
ones and the broken ones. There is no account and no cloud, and the file is plain JSON that you can
commit.

## Features

<table>
  <tr>
    <td width="50%" valign="top">
      <img src="docs/screens/rules.webp" alt="The Route POST /orders with four Responses, and the two Rules that select Out of stock." width="100%"><br>
      <b>Many answers for one Route</b><br>
      Rules on the body, query, headers, cookies or path select the Response that fits, and the list says in words when each one is sent. Responses can also take turns or come at random.
    </td>
    <td width="50%" valign="top">
      <img src="docs/screens/templates.webp" alt="The body of the Response Order placed, with Templates for the id, the customer and each item." width="100%"><br>
      <b>Answers made from the request</b><br>
      Templates fill in values from the request, fake data, dates and your own stored data. Afterwards, a Callback can tell another service what happened.
    </td>
  </tr>
  <tr>
    <td width="50%" valign="top">
      <img src="docs/screens/crud.webp" alt="The CRUD Route /authors with its Data Bucket and the nine operations it offers." width="100%"><br>
      <b>A REST API from a list</b><br>
      Point a CRUD Route at a Data Bucket, and it lists, adds, changes and deletes the items. Changes stay in memory until the Mock Server stops.
    </td>
    <td width="50%" valign="top">
      <img src="docs/screens/streaming.webp" alt="The WebSocket Route /orders/live, which sends two messages in turn to all clients every 2000 ms." width="100%"><br>
      <b>WebSockets and streams</b><br>
      A WebSocket Route answers messages, or sends its own to one client or to all of them at an interval. An HTTP Route can stream too, such as server-sent events.
    </td>
  </tr>
  <tr>
    <td width="50%" valign="top">
      <img src="docs/screens/logs.webp" alt="The Logs of a Mock Server, with the body that was sent for POST /orders." width="100%"><br>
      <b>Every request in sight</b><br>
      Logs show what was asked, what was answered and by which Response. Copy a request as cURL, export it as HAR, or turn it into a Route. In Proxy Mode, what no Route matches goes on to the real API.
    </td>
    <td width="50%" valign="top">
      <img src="docs/screens/openapi.webp" alt="The dialog Reimport OpenAPI, which lists three new Routes and one new Response." width="100%"><br>
      <b>Start from OpenAPI</b><br>
      Import a specification from a file or URL. When it changes, import it again: Mockaw lists what is new and leaves what you have as it is.
    </td>
  </tr>
</table>

| | |
|---|---|
| **Opens** | Mockoon environment files, also of older versions, and Swagger 2 and OpenAPI 3 in JSON or YAML |
| **Exports** | OpenAPI 3, HAR, and a Dockerfile for your mock |
| **Serves** | HTTP, HTTPS, WebSockets and server-sent events, with CORS, latency and a proxy |
| **Runs on** | macOS, Windows and Linux, in a terminal, and as a container |

## Install

Download Mockaw from the [releases page](https://github.com/itsmeyaw/mockaw/releases):

| System | Desktop app | `mockaw` command |
|---|---|---|
| macOS 13 or later, Apple Silicon | `.dmg` | `.tar.gz` |
| Windows 10 or later, x64 | Setup, or portable `.zip` | `.zip` |
| Linux, x64 | `.deb` or AppImage | `.tar.gz` |
| Linux, arm64 | None | `.tar.gz` |

Or use [Homebrew](https://github.com/itsmeyaw/homebrew-tap) on macOS and Linux:

```sh
brew install --cask itsmeyaw/tap/mockaw         # the desktop app, macOS only
brew install itsmeyaw/tap/mockaw-cli            # the command
```

Or [Scoop](https://github.com/itsmeyaw/scoop-bucket) on Windows:

```powershell
scoop bucket add itsmeyaw https://github.com/itsmeyaw/scoop-bucket
scoop install itsmeyaw/mockaw                   # the desktop app
scoop install itsmeyaw/mockaw-cli               # the command
```

> [!IMPORTANT]
> The packages are not signed, so macOS and Windows warn at the first start of a download. The release
> notes say what to do. Installing with Homebrew or Scoop skips that check.

The desktop app looks for a new version at the start and once a day, which **Settings** can switch
off, and installs it only after you agree ([how](docs/update-key.md#what-the-app-does)).

## First use

1. In the app, open an environment file (`.json`), or make a new one or the example.
2. Press **Start**. The header shows the address.
3. Call it from your code, and watch the requests arrive in **Logs**.

If you have Mockoon, the app offers to copy its environments. Your Mockoon files are not changed.

## Command line

Make a small working mock, check it and serve it:

```sh
mockaw init mock.json
mockaw validate --data mock.json
mockaw start --data mock.json                   # Ctrl+C stops it
```

Then, in another terminal:

```sh
curl http://127.0.0.1:3000/users
```

There is more:

```sh
mockaw start --data mock.json --watch           # load the file again when it changes
mockaw import --input openapi.yaml --output from-openapi.json
mockaw export --input mock.json --output openapi.json
mockaw dockerize --data mock.json --port 3000 --output ./build/Dockerfile
mockaw --help                                   # everything else
```

> [!WARNING]
> `import` and `export` overwrite the output file.

## Use with a coding agent

`mockaw mcp` is a [Model Context Protocol](https://modelcontextprotocol.io) server. With it, an agent
can make a mock, start it, change its Responses and read the requests it received. Most clients take
this configuration:

```json
{
  "mcpServers": {
    "mockaw": {
      "command": "mockaw",
      "args": ["mcp"]
    }
  }
}
```

It reads and writes only the app's data folder. Add `"--data-dir"` and a folder to `args` to allow
another one.

Without MCP, `mockaw skill` prints a guide to making and testing a mock. To install it as an
[Agent Skill](https://agentskills.io), with `mockaw` on your `PATH` (Claude Code reads
`~/.claude/skills/` instead):

```sh
mkdir -p .agents/skills/mockaw && mockaw skill > .agents/skills/mockaw/SKILL.md
```

## Docker

```sh
docker run -p 3000:3000 -v "$PWD/mock.json:/data/mock.json:ro" \
  ghcr.io/itsmeyaw/mockaw --data /data/mock.json --hostname 0.0.0.0
```

`--hostname 0.0.0.0` makes the mock reachable from outside the container, whatever its file says.

## Mockaw and Mockoon

Mockaw is **not affiliated with Mockoon**. The environment files are the same, so you can try Mockaw on
what you have and go back. Most of Mockoon works the same way; what does not is listed in
[docs/known-differences.md](docs/known-differences.md). Parts are derived from Mockoon and other
projects: see [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).

## Build from source

Rust comes from `rust-toolchain.toml`. On Linux the desktop app also needs `libxkbcommon-dev` and
`libwayland-dev`.

```sh
cargo run --release -p mockaw-cli -- start --data ./mock.json
cargo run --release -p mockaw-desktop
```

```text
crates/
  core/       environment files, migrations and OpenAPI
  server/     the mock server
  cli/        the mockaw command
  desktop/    the desktop app, built with Rune
skills/       the guide that `mockaw skill` prints
docs/         decisions, differences from Mockoon and how to release
```

`scripts/quality.sh` is the check every change passes. `scripts/package.sh` builds the release
packages of the system it runs on; [docs/dmg-window.md](docs/dmg-window.md) is about the window of the
Mac disk image, and [docs/releasing.md](docs/releasing.md) about making a release.
