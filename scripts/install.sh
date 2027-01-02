#!/bin/sh
# Installs or updates Mockaw from its latest release: the desktop app and the `mockaw` command.
# Every download is checked against the release's SHA256SUMS before anything is installed.
#   curl -fsSL https://mockaw.itsmeyaw.id/install.sh | sh
#   curl -fsSL https://mockaw.itsmeyaw.id/install.sh | MOCKAW_CLI_ONLY=1 sh    # only the command
# Everything is in functions and the last line starts them, so a download cut short runs nothing.
set -eu

# Where macOS keeps the app and its command, and where Homebrew may be.
mac_apps=/Applications
mac_bin=/usr/local/bin
homebrew='/opt/homebrew /usr/local'

say() { printf '%s\n' "$*"; }
warn() { printf 'mockaw install: %s\n' "$*" >&2; }
die() {
    warn "$*"
    exit 1
}

# fetch FILE: downloads a file of the latest release into $tmp.
fetch() {
    base=${MOCKAW_DOWNLOAD_URL:-https://github.com/itsmeyaw/mockaw/releases/latest/download}
    curl -fsSL --retry 3 -o "$tmp/$1" "$base/$1" || die "cannot download $base/$1"
}

sha256() {
    if command -v sha256sum >/dev/null; then sha256sum "$1"; else shasum -a 256 "$1"; fi | cut -d ' ' -f 1
}

# download PATTERN: downloads the release's file of that name and checks it. Sets $file.
download() {
    name=$(sed -n "s/^[0-9a-f]\{64\}  \($1\)\$/\1/p" "$tmp/SHA256SUMS" | head -n 1)
    [ -n "$name" ] || die "the latest release has no file for this system"
    say "Downloading $name"
    fetch "$name"
    wanted=$(awk -v name="$name" '$2 == name { print $1 }' "$tmp/SHA256SUMS")
    [ "$(sha256 "$tmp/$name")" = "$wanted" ] ||
        die "$name does not match its checksum in SHA256SUMS, so nothing was installed"
    file=$tmp/$name
}

# download_cli SYSTEM: the command of a system, unpacked. Sets $cli.
download_cli() {
    download "mockaw-cli-[0-9.]*-$1\.tar\.gz"
    mkdir "$tmp/cli"
    tar -xzf "$file" -C "$tmp/cli" --strip-components 1
    cli=$tmp/cli/mockaw
}

# put FILE TO: a program, replaced in one step, also while it runs.
put() {
    mkdir -p "$(dirname "$2")"
    # `cp` writes through a link that is left at that place.
    rm -f "$2.new"
    cp "$1" "$2.new"
    chmod 755 "$2.new"
    mv -f "$2.new" "$2"
}

# ours PATH: whether a `mockaw` may be put there. Nothing is there, or a link that Mockaw made.
ours() {
    if [ -L "$1" ]; then
        case $(readlink "$1") in
        */Mockaw.app/Contents/Helpers/mockaw | */mockaw-install/mockaw) return 0 ;;
        esac
        return 1
    fi
    [ ! -e "$1" ]
}

# shadowed PATH: says so if a terminal finds another `mockaw` than the one at PATH.
shadowed() {
    found=$(command -v mockaw || true)
    # shellcheck disable=SC3013 # dash, bash and BusyBox have -ef.
    if [ -n "$found" ] && ! [ "$found" -ef "$1" ]; then
        warn "$found comes first on your PATH, so it runs instead of the mockaw at $1"
    fi
}

# The menu entry of the .deb, for the AppImage at $1.
menu_entry() {
    data=${XDG_DATA_HOME:-$HOME/.local/share}
    icon=usr/share/icons/hicolor/256x256/apps/id.itsmeyaw.mockaw.png
    # Taking a file out of an AppImage needs no FUSE. The menu entry works without the icon.
    if (cd "$tmp" && "$1" --appimage-extract "$icon" >/dev/null) && [ -f "$tmp/squashfs-root/$icon" ]; then
        mkdir -p "$data/icons/hicolor/256x256/apps"
        cp "$tmp/squashfs-root/$icon" "$data/icons/hicolor/256x256/apps/"
    else
        warn "the menu entry has no icon"
    fi
    mkdir -p "$data/applications"
    cat >"$data/applications/id.itsmeyaw.mockaw.desktop" <<ENTRY
[Desktop Entry]
Type=Application
Name=Mockaw
Comment=Mock HTTP APIs on your own computer
Exec="$1" %F
Icon=id.itsmeyaw.mockaw
Terminal=false
StartupWMClass=id.itsmeyaw.mockaw
Categories=Development;
ENTRY
}

linux() {
    app=
    case $(uname -m) in
    x86_64)
        system=linux-x64
        [ "${MOCKAW_CLI_ONLY:-}" = 1 ] || app=$HOME/Applications/Mockaw.AppImage
        ;;
    aarch64 | arm64)
        system=linux-arm64
        [ "${MOCKAW_CLI_ONLY:-}" = 1 ] || say "There is no desktop app for Linux on arm64: installing the command."
        ;;
    *) die "there is no Mockaw for Linux on $(uname -m)" ;;
    esac
    link=$HOME/.local/bin/mockaw
    [ -n "$app" ] || ours "$link" || die "$link is not Mockaw's. It was left as it is, and nothing was installed."

    fetch SHA256SUMS
    download_cli "$system"
    if [ -n "$app" ]; then
        download 'Mockaw-[0-9.]*-linux-x86_64\.AppImage'
        put "$file" "$app"
        menu_entry "$app"
        say "Installed the desktop app: $app"
    fi

    if ours "$link"; then
        store=${XDG_DATA_HOME:-$HOME/.local/share}/mockaw-install/mockaw
        put "$cli" "$store"
        mkdir -p "$HOME/.local/bin"
        ln -sfn "$store" "$link"
        say "Installed the command: $link"
        case :$PATH: in
        *:"$HOME/.local/bin":*) ;;
        *) say "If a new terminal does not find mockaw, add this line to your shell's startup file:" \
            "
    export PATH=\"\$HOME/.local/bin:\$PATH\"" ;;
        esac
        shadowed "$link"
    else
        warn "$link is not Mockaw's. It was left as it is, and the command was not installed."
    fi
}

# mac_link TARGET: /usr/local/bin/mockaw as a link to it, as the administrator only where that
# folder needs it.
mac_link() {
    if [ "$(readlink "$link" 2>/dev/null)" != "$1" ] &&
        ! { mkdir -p "$mac_bin" && ln -sfn "$1" "$link"; } 2>/dev/null; then
        say "Linking $link needs an administrator."
        # shellcheck disable=SC2016 # The paths are arguments of the script, not parts of it.
        if ! sudo sh -c 'mkdir -p "$(dirname "$2")" && ln -sfn "$1" "$2"' sh "$1" "$link"; then
            warn "the command was not linked. To do it: sudo mkdir -p $mac_bin && sudo ln -sfn \"$1\" $link"
            return 1
        fi
    fi
    say "Installed the command: $link"
    shadowed "$link"
}

# Copies the app out of the disk image at $1 into $apps. An app that is there stays until the new one
# is complete.
mac_app() {
    mkdir -p "$apps"
    hdiutil attach -quiet -nobrowse -readonly -mountpoint "$tmp/dmg" "$1" </dev/null
    mounted=$tmp/dmg
    new=$apps/.Mockaw.app.new
    old=$apps/.Mockaw.app.old
    # A run that was killed may have left the app only under the old name.
    [ -e "$apps/Mockaw.app" ] || [ ! -e "$old" ] || mv "$old" "$apps/Mockaw.app"
    rm -rf "$new" "$old"
    ditto "$mounted/Mockaw.app" "$new" || die "cannot copy the app to $apps; what was there is unchanged"
    [ ! -e "$apps/Mockaw.app" ] || mv "$apps/Mockaw.app" "$old"
    mv "$new" "$apps/Mockaw.app"
    rm -rf "$old" || warn "remove what is left of the old app: $old"
    say "Installed the desktop app: $apps/Mockaw.app"
}

macos() {
    # Also right in a shell that Rosetta runs, where uname says x86_64.
    [ "$(sysctl -n hw.optional.arm64 2>/dev/null)" = 1 ] || die "Mockaw needs a Mac with Apple Silicon."
    version=$(sw_vers -productVersion)
    [ "${version%%.*}" -ge 13 ] || die "Mockaw needs macOS 13 or later, and this is $version."
    link=$mac_bin/mockaw
    store=$HOME/.local/share/mockaw-install/mockaw

    if [ "${MOCKAW_CLI_ONLY:-}" = 1 ]; then
        ours "$link" || die "$link is not Mockaw's. It was left as it is, and nothing was installed."
        fetch SHA256SUMS
        download_cli macos-arm64
        put "$cli" "$store"
        mac_link "$store"
        return
    fi

    for prefix in $homebrew; do
        [ ! -d "$prefix/Caskroom/mockaw" ] ||
            die "Homebrew installed Mockaw. Update it with: brew upgrade --cask mockaw"
    done
    apps=$mac_apps
    if [ ! -w "$apps" ] || { [ ! -e "$apps/Mockaw.app" ] && [ -e "$HOME/Applications/Mockaw.app" ]; }; then
        apps=$HOME/Applications
    fi
    fetch SHA256SUMS
    download 'Mockaw-[0-9.]*-macos-arm64\.dmg'
    mac_app "$file"
    if ! ours "$link"; then
        warn "$link is not Mockaw's. It was left as it is, and the command was not installed."
    elif mac_link "$apps/Mockaw.app/Contents/Helpers/mockaw"; then
        rm -rf "${store%/*}"
    fi
}

cleanup() {
    if [ -n "$mounted" ]; then
        hdiutil detach -quiet "$mounted" || hdiutil detach -quiet -force "$mounted" || true
    fi
    # Stopped between the two renames: the old app goes back.
    if [ -n "$old" ] && [ -e "$old" ] && [ ! -e "$apps/Mockaw.app" ]; then
        mv "$old" "$apps/Mockaw.app"
    fi
    [ -z "$new" ] || rm -rf "$new"
    rm -rf "$tmp"
}

main() {
    [ "$(id -u)" != 0 ] || [ -z "${SUDO_USER:-}" ] ||
        die "run this without sudo: it asks for an administrator where it needs one."
    mounted='' new='' old=''
    tmp=$(mktemp -d)
    trap cleanup EXIT
    trap 'exit 1' HUP INT TERM
    case $(uname -s) in
    Darwin) macos ;;
    Linux) linux ;;
    *) die "this script is for macOS and Linux. On Windows, run: irm https://mockaw.itsmeyaw.id/install.ps1 | iex" ;;
    esac
}

main
