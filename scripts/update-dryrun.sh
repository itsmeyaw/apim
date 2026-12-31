#!/bin/bash
# TEMPORARY (#28): installs version 0.1.0 signed with a throwaway key, lets it update itself to
# 0.1.1 from a local feed, then offers a 0.1.2 that does not start and checks that 0.1.1 comes back.
set -euo pipefail
cd "$(dirname "$0")/.."
work=target/dry
rm -rf "$work" "$HOME/dryrun.log"
mkdir -p "$work/feed"
log=$HOME/dryrun.log
py=$(command -v python3)
[[ $RUNNER_OS == Windows ]] && py=$(command -v python)
[[ $RUNNER_OS == macOS ]] && export PATH="$(brew --prefix openssl@3)/bin:$PATH"

rune-update-sign keygen --out "$work/key" >"$work/pub"
MOCKAW_UPDATE_PUBLIC_KEY=$(sed -n 's/^public_key_hex: //p' "$work/pub" | tr -d '\r')
export MOCKAW_UPDATE_PUBLIC_KEY MOCKAW_UPDATE_FEED=http://127.0.0.1:8765/latest.json
echo placeholder >THIRD_PARTY_LICENSES.txt
"$py" scripts/dryrun-patch.py

build() { # version
    sed -i.bak "s/^version = \".*\"/version = \"$1\"/" Cargo.toml
    cargo update -q -w
    scripts/package.sh
    mv dist "$work/$1"
}
build 0.1.0
build 0.1.1
MOCKAW_BROKEN=1 build 0.1.2

feed() { # version
    rm -f "$work"/feed/*
    for name in macos-arm64.tar.zst windows-x64.tar.zst linux-x86_64.AppImage; do
        if [[ -f $work/$1/Mockaw-$1-$name ]]; then
            cp "$work/$1/Mockaw-$1-$name" "$work/feed/"
        else
            echo other-system >"$work/feed/Mockaw-$1-$name"
        fi
    done
    echo "Dry run $1" >"$work/notes"
    MOCKAW_UPDATE_SIGNING_KEY=$(tr -d '\r\n' <"$work/key") \
        scripts/update-feed.sh "$work/feed" http://127.0.0.1:8765 "$1" "$work/notes"
}

waits() { # pattern
    for _ in $(seq 180); do
        grep -qE "$1" "$log" 2>/dev/null && return 0
        sleep 1
    done
    echo "dry run failed: nothing like '$1' in the log" >&2
    exit 1
}

processes() {
    if [[ $RUNNER_OS == Windows ]]; then
        tasklist | grep -i mockaw || true
    else
        ps -axo pid,etime,command | grep -i '[m]ockaw' | grep -v update-dryrun || true
    fi
}

stop() {
    if [[ $RUNNER_OS == Windows ]]; then
        taskkill //F //IM mockaw-desktop.exe || true
    else
        pkill -x mockaw-desktop || true
    fi
    sleep 5
}

runs() { # version
    sleep 30
    processes
    if [[ $RUNNER_OS == Windows ]]; then
        tasklist | grep -qi mockaw-desktop || { echo "dry run failed: the app is not running" >&2; exit 1; }
    else
        pgrep -x mockaw-desktop >/dev/null || { echo "dry run failed: the app is not running" >&2; exit 1; }
    fi
    installed=$("$program" --version | tr -d '\r')
    echo "installed: $installed"
    [[ $installed == "mockaw $1 (stable)" ]] || { echo "dry run failed: expected $1" >&2; exit 1; }
}

trap 'status=$?; echo "--- log"; cat "$log" || true; processes; exit $status' EXIT
"$py" -m http.server 8765 --bind 127.0.0.1 --directory "$work/feed" &
feed 0.1.1

case $RUNNER_OS in
Linux)
    sudo apt-get install -y -qq "./$work/0.1.0/mockaw-desktop_0.1.0_amd64.deb" xvfb >/dev/null
    Xvfb :99 -screen 0 1280x800x24 >/dev/null 2>&1 &
    export DISPLAY=:99
    mkdir -p "$HOME/apps"
    program=$HOME/apps/Mockaw.AppImage
    cp "$work/0.1.0/Mockaw-0.1.0-linux-x86_64.AppImage" "$program"
    chmod +x "$program"
    start() { "$program" & }
    start
    ;;
macOS)
    hdiutil attach -quiet -nobrowse -mountpoint "$work/dmg" "$work/0.1.0/Mockaw-0.1.0-macos-arm64.dmg"
    mkdir -p "$HOME/Applications"
    cp -R "$work/dmg/Mockaw.app" "$HOME/Applications/"
    hdiutil detach -quiet "$work/dmg"
    program=$HOME/Applications/Mockaw.app/Contents/MacOS/mockaw-desktop
    start() { open -n "$HOME/Applications/Mockaw.app"; }
    start
    ;;
Windows)
    program=$(cygpath "$LOCALAPPDATA")/Programs/Mockaw/mockaw-desktop.exe
    start() { "$program" & }
    # The setup file installs and starts the app.
    "$work/0.1.0/Mockaw-0.1.0-windows-x64-setup.exe" --quiet
    ;;
esac

echo "=== 0.1.0 updates to 0.1.1"
waits '^0\.1\.1 [0-9]+ Launched'
runs 0.1.1
if grep -q 'Restored(Some' "$log"; then
    echo "dry run failed: 0.1.1 was put back" >&2
    exit 1
fi
stop

echo "=== 0.1.2 does not start, 0.1.1 comes back"
feed 0.1.2
start
waits '^0\.1\.2 [0-9]+ broken version started'
waits '^0\.1\.1 [0-9]+ Restored\(Some'
runs 0.1.1
waits '^0\.1\.1 [0-9]+ Checked .*found: Ok\(Current\)'
stop
echo "dry run passed"
