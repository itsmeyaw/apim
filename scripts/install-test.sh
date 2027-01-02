#!/bin/sh
# Runs scripts/install.sh against made-up releases, in a folder of its own, with stand-ins for the
# tools of macOS and Linux, which changes nothing outside that folder. With --release it then installs
# the latest release on this machine and starts the app: for CI and throwaway machines only. Windows
# has scripts/install-test.ps1.
# shellcheck disable=SC2016 # The stand-ins expand their variables when they run.
set -u
cd "$(dirname "$0")/.." || exit 1
tmp=$(mktemp -d)
trap 'chmod -R u+w "$tmp"; rm -rf "$tmp"' EXIT
failed=0
shell=$(command -v dash || command -v sh)
sha256() { if command -v sha256sum >/dev/null; then sha256sum "$@"; else shasum -a 256 "$@"; fi; }

# Stand-ins for the tools that tell what machine this is, and for those of macOS.
mkdir "$tmp/stubs"
stub() {
    printf '#!/bin/sh\n%s\n' "$2" >"$tmp/stubs/$1"
    chmod +x "$tmp/stubs/$1"
}
stub uname 'case $1 in -s) echo "$FAKE_OS" ;; -m) echo "$FAKE_ARCH" ;; esac'
stub sysctl '[ "$FAKE_ARCH" = arm64 ] && echo 1'
stub id 'echo "${FAKE_UID:-501}"'
stub sw_vers 'echo "${FAKE_MACOS:-15.1}"'
stub ditto '[ -z "${DITTO_FAILS:-}" ] || { mkdir -p "$2/half"; exit 1; }; cp -R "$1" "$2"'
# A made-up disk image is an archive.
stub hdiutil 'echo "$1" >>"$LOGS/hdiutil"
if [ "$1" = attach ]; then
    while [ $# -gt 1 ]; do
        [ "$1" != -mountpoint ] || folder=$2
        shift
    done
    mkdir -p "$folder" && tar -xzf "$1" -C "$folder"
fi'
stub sudo 'echo "$*" >>"$LOGS/sudo"
[ -z "${SUDO_FAILS:-}" ] || exit 1
chmod -R u+w "$LOGS/machine/usr" && "$@"'

# release VERSION: the files of a made-up release, in $tmp/release.
release() {
    rm -rf "$tmp/release" "$tmp/build"
    mkdir -p "$tmp/release" "$tmp/build"
    # The AppImage only needs to hand out its icon.
    cat >"$tmp/release/Mockaw-$1-linux-x86_64.AppImage" <<APPIMAGE
#!/bin/sh
# Mockaw app $1
[ "\$1" = --appimage-extract ] || exit 1
icons=squashfs-root/usr/share/icons/hicolor/256x256/apps
mkdir -p "\$icons" && echo icon $1 >"\$icons/id.itsmeyaw.mockaw.png"
APPIMAGE
    for system in linux-x64 linux-arm64 macos-arm64; do
        folder=mockaw-cli-$1-$system
        mkdir "$tmp/build/$folder"
        printf '#!/bin/sh\necho "mockaw %s %s"\n' "$1" "$system" >"$tmp/build/$folder/mockaw"
        chmod +x "$tmp/build/$folder/mockaw"
        tar -czf "$tmp/release/$folder.tar.gz" -C "$tmp/build" "$folder"
    done
    # The disk image only needs an app with the command in it.
    mkdir -p "$tmp/build/dmg/Mockaw.app/Contents/Helpers"
    printf '#!/bin/sh\necho "mockaw %s in the app"\n' "$1" >"$tmp/build/dmg/Mockaw.app/Contents/Helpers/mockaw"
    chmod +x "$tmp/build/dmg/Mockaw.app/Contents/Helpers/mockaw"
    tar -czf "$tmp/release/Mockaw-$1-macos-arm64.dmg" -C "$tmp/build/dmg" Mockaw.app
    (cd "$tmp/release" && sha256 -- * >"$tmp/SHA256SUMS" && mv "$tmp/SHA256SUMS" .)
}

# machine OS ARCH: a machine with nothing installed.
machine() {
    os=$1 arch=$2
    chmod -R u+w "$tmp/machine" 2>/dev/null
    rm -rf "$tmp/machine" "$tmp/hdiutil" "$tmp/sudo"
    mkdir -p "$tmp/machine/home" "$tmp/machine/Applications" "$tmp/machine/usr/local"
    home=$tmp/machine/home
    apps=$tmp/machine/Applications
    bin=$tmp/machine/usr/local/bin
}

# install [VARIABLE=value ...]: runs the script on that machine. Sets $status and $output.
install() {
    output=$(env -i HOME="$home" PATH="$tmp/stubs:/usr/bin:/bin:/usr/sbin:/sbin" LOGS="$tmp" \
        FAKE_OS="$os" FAKE_ARCH="$arch" MOCKAW_DOWNLOAD_URL="file://$tmp/release" "$@" \
        "$shell" <"$tmp/install.sh" 2>&1)
    status=$?
}

fail() {
    echo "install, $case: $1" >&2
    printf '%s\n' "$output" | sed 's/^/    /' >&2
    failed=1
}
succeeds() { [ "$status" -eq 0 ] || fail "exit $status"; }
refuses() { [ "$status" -ne 0 ] || fail "should have failed"; }
says() { printf '%s' "$output" | grep -qF -- "$1" || fail "did not say: $1"; }
same() { [ "$1" = "$2" ] || fail "got '$1', expected '$2'"; }
absent() { for path; do if [ -e "$path" ] || [ -L "$path" ]; then fail "$path is there"; fi; done; }
nothing_installed() { same "$(find "$tmp/machine" ! -type d)" ""; }

# The script with the folders of macOS moved into the machine of the test. No test may reach the
# real ones, so nothing else of the script may name them.
sed -e "s|^mac_apps=/Applications\$|mac_apps=$tmp/machine/Applications|" \
    -e "s|^mac_bin=/usr/local/bin\$|mac_bin=$tmp/machine/usr/local/bin|" \
    -e "s|^homebrew='/opt/homebrew /usr/local'\$|homebrew='$tmp/machine/opt/homebrew $tmp/machine/usr/local'|" \
    scripts/install.sh >"$tmp/install.sh"
if [ "$(grep -c "$tmp/machine" "$tmp/install.sh")" -ne 3 ] ||
    grep -v '^ *#' "$tmp/install.sh" | grep -E "(^|[ =\"'])/(Applications|usr/local|opt/homebrew)"; then
    echo "install: cannot keep the script away from the real folders" >&2
    exit 1
fi

case="Linux x64"
release 9.9.9
machine Linux x86_64
install
succeeds
app=$home/Applications/Mockaw.AppImage
[ -x "$app" ] || fail "no AppImage that can run"
same "$("$home/.local/bin/mockaw" --version)" "mockaw 9.9.9 linux-x64"
entry=$home/.local/share/applications/id.itsmeyaw.mockaw.desktop
for line in 'Type=Application' 'Name=Mockaw' "Exec=\"$app\" %F" 'Icon=id.itsmeyaw.mockaw' 'Terminal=false' \
    'StartupWMClass=id.itsmeyaw.mockaw' 'Categories=Development;'; do
    grep -qxF "$line" "$entry" || fail "no line '$line' in the menu entry"
done
same "$(cat "$home/.local/share/icons/hicolor/256x256/apps/id.itsmeyaw.mockaw.png")" "icon 9.9.9"
# shellcheck disable=SC2016 # The line is printed with $HOME in it.
says 'export PATH="$HOME/.local/bin:$PATH"'

case="run again"
release 9.9.10
install PATH="$tmp/stubs:$home/.local/bin:/usr/bin:/bin"
succeeds
same "$("$home/.local/bin/mockaw" --version)" "mockaw 9.9.10 linux-x64"
grep -q 'Mockaw app 9.9.10' "$app" || fail "the app was not updated"
! printf '%s' "$output" | grep -qF 'export PATH=' || fail "told to add a folder that is on PATH"

case="wrong checksum"
for tampered in linux-x86_64.AppImage linux-x64.tar.gz; do
    release 9.9.9
    echo tampered >>"$(ls "$tmp/release/"*"$tampered")"
    machine Linux x86_64
    install
    refuses
    says 'does not match its checksum'
    nothing_installed
done

case="a file is missing from the release"
release 9.9.9
rm "$tmp/release/"*.AppImage
machine Linux x86_64
install
refuses
nothing_installed

case="only the command"
release 9.9.9
machine Linux x86_64
install MOCKAW_CLI_ONLY=1
succeeds
same "$("$home/.local/bin/mockaw" --version)" "mockaw 9.9.9 linux-x64"
absent "$home/Applications" "$home/.local/share/applications"

case="Linux arm64"
release 9.9.9
machine Linux aarch64
install
succeeds
says 'no desktop app'
same "$("$home/.local/bin/mockaw" --version)" "mockaw 9.9.9 linux-arm64"
absent "$home/Applications" "$home/.local/share/applications"

# A file, a link to another program, and a link that leads nowhere.
for foreign in file link dangling; do
    case="a $foreign that is not Mockaw's"
    release 9.9.9
    machine Linux x86_64
    mkdir -p "$home/.local/bin"
    echo 'someone else' >"$home/other"
    case $foreign in
    file) cp "$home/other" "$home/.local/bin/mockaw" ;;
    link) ln -s "$home/other" "$home/.local/bin/mockaw" ;;
    dangling) ln -s "$home/gone" "$home/.local/bin/mockaw" ;;
    esac
    before=$(ls -l "$home/.local/bin/mockaw")
    install MOCKAW_CLI_ONLY=1
    refuses
    says "is not Mockaw's"
    same "$(ls -l "$home/.local/bin/mockaw")" "$before"
    absent "$home/.local/share"
    # With the app, that is still installed.
    install
    succeeds
    says "is not Mockaw's"
    same "$(ls -l "$home/.local/bin/mockaw")" "$before"
    same "$(cat "$home/other")" 'someone else'
    [ -x "$home/Applications/Mockaw.AppImage" ] || fail "no app"
done

case="a link left where a program is copied to"
release 9.9.9
machine Linux x86_64
mkdir -p "$home/Applications" "$home/.local/share/mockaw-install"
echo mine >"$home/mine"
ln -s "$home/mine" "$home/Applications/Mockaw.AppImage.new"
ln -s "$home/mine" "$home/.local/share/mockaw-install/mockaw.new"
install
succeeds
same "$(cat "$home/mine")" mine
same "$("$home/.local/bin/mockaw" --version)" "mockaw 9.9.9 linux-x64"

case="another mockaw first on PATH"
release 9.9.9
machine Linux x86_64
mkdir "$tmp/machine/brew"
cp "$tmp/stubs/uname" "$tmp/machine/brew/mockaw"
install PATH="$tmp/stubs:$tmp/machine/brew:$home/.local/bin:/usr/bin:/bin"
succeeds
says "$tmp/machine/brew/mockaw comes first on your PATH"

detached() { same "$(cat "$tmp/hdiutil")" "attach
detach"; }

case="macOS"
release 9.9.9
machine Darwin arm64
install
succeeds
app=$apps/Mockaw.app
[ -x "$app/Contents/Helpers/mockaw" ] || fail "no app"
same "$(readlink "$bin/mockaw")" "$app/Contents/Helpers/mockaw"
same "$("$bin/mockaw" --version)" "mockaw 9.9.9 in the app"
detached
absent "$tmp/sudo" "$home/Applications"
same "$(ls -A "$apps")" Mockaw.app

case="macOS, run again where the link's folder is now the administrator's"
release 9.9.10
chmod u-w "$bin"
install
succeeds
same "$("$bin/mockaw" --version)" "mockaw 9.9.10 in the app"
same "$(ls -A "$apps")" Mockaw.app
absent "$tmp/sudo"

case="macOS, the link needs the administrator"
release 9.9.9
machine Darwin arm64
mkdir "$bin"
chmod u-w "$bin"
install
succeeds
same "$(readlink "$bin/mockaw")" "$apps/Mockaw.app/Contents/Helpers/mockaw"
[ -s "$tmp/sudo" ] || fail "did not ask for the administrator"

case="macOS, no administrator"
release 9.9.9
machine Darwin arm64
chmod u-w "$tmp/machine/usr/local"
install SUDO_FAILS=1
succeeds
[ -d "$apps/Mockaw.app" ] || fail "the app was not kept"
says "sudo mkdir -p $bin && sudo ln -sfn \"$apps/Mockaw.app/Contents/Helpers/mockaw\" $bin/mockaw"
absent "$bin"

case="macOS, the printed command for a folder with an apostrophe"
release 9.9.9
machine Darwin arm64
home="$tmp/machine/O'Brien"
mkdir "$home"
chmod u-w "$apps" "$tmp/machine/usr/local"
install SUDO_FAILS=1
succeeds
LOGS="$tmp" PATH="$tmp/stubs:$PATH" sh -c "${output##*To do it: }" || fail "the printed command does not run"
same "$(readlink "$bin/mockaw")" "$home/Applications/Mockaw.app/Contents/Helpers/mockaw"

case="macOS, Applications is not writable"
release 9.9.9
machine Darwin arm64
chmod u-w "$apps"
install
succeeds
[ -d "$home/Applications/Mockaw.app" ] || fail "no app in the user's Applications"
same "$(readlink "$bin/mockaw")" "$home/Applications/Mockaw.app/Contents/Helpers/mockaw"

case="macOS, wrong checksum"
release 9.9.9
echo tampered >>"$tmp/release/Mockaw-9.9.9-macos-arm64.dmg"
machine Darwin arm64
install
refuses
says 'does not match its checksum'
nothing_installed

case="macOS, the copy fails"
release 9.9.9
machine Darwin arm64
install
release 9.9.10
rm "$tmp/hdiutil"
install DITTO_FAILS=1
refuses
detached
same "$("$bin/mockaw" --version)" "mockaw 9.9.9 in the app"
same "$(ls -A "$apps")" Mockaw.app

case="macOS, the copy fails after a killed run left only the old app"
release 9.9.9
machine Darwin arm64
install
mv "$apps/Mockaw.app" "$apps/.Mockaw.app.old"
install DITTO_FAILS=1
refuses
same "$("$bin/mockaw" --version)" "mockaw 9.9.9 in the app"
same "$(ls -A "$apps")" Mockaw.app

for prefix in opt/homebrew usr/local; do
    case="macOS, installed by Homebrew in $prefix"
    release 9.9.9
    machine Darwin arm64
    mkdir -p "$tmp/machine/$prefix/Caskroom/mockaw"
    install
    refuses
    says 'brew upgrade --cask mockaw'
    nothing_installed
done

case="macOS, a mockaw that is not Mockaw's"
release 9.9.9
machine Darwin arm64
mkdir "$bin"
ln -s /somewhere/else/mockaw "$bin/mockaw"
install
succeeds
says "is not Mockaw's"
same "$(readlink "$bin/mockaw")" /somewhere/else/mockaw
install MOCKAW_CLI_ONLY=1
refuses
same "$(readlink "$bin/mockaw")" /somewhere/else/mockaw

case="macOS, the link of an app elsewhere"
release 9.9.9
machine Darwin arm64
mkdir "$bin"
ln -s /Volumes/old/Mockaw.app/Contents/Helpers/mockaw "$bin/mockaw"
install
succeeds
same "$("$bin/mockaw" --version)" "mockaw 9.9.9 in the app"

case="macOS, only the command, then the app"
release 9.9.9
machine Darwin arm64
install MOCKAW_CLI_ONLY=1
succeeds
same "$("$bin/mockaw" --version)" "mockaw 9.9.9 macos-arm64"
absent "$apps/Mockaw.app" "$home/Applications" "$tmp/hdiutil"
install
succeeds
same "$("$bin/mockaw" --version)" "mockaw 9.9.9 in the app"
absent "$home/.local/share/mockaw-install"

case="macOS on Intel"
release 9.9.9
machine Darwin x86_64
install
refuses
says 'Apple Silicon'
nothing_installed

case="macOS 12"
machine Darwin arm64
install FAKE_MACOS=12.7.6
refuses
says 'macOS 13'
nothing_installed

case="with sudo"
machine Linux x86_64
install FAKE_UID=0 SUDO_USER=someone
refuses
says 'without sudo'
nothing_installed

# A download cut anywhere short of the whole script runs nothing of it.
case="cut short"
release 9.9.9
machine Linux x86_64
whole=$(wc -c <"$tmp/install.sh")
length=1
while [ "$length" -lt "$((whole - 1))" ]; do
    head -c "$length" "$tmp/install.sh" >"$tmp/cut.sh"
    output=$(HOME="$home" PATH="$tmp/stubs:/usr/bin:/bin" FAKE_OS=Linux FAKE_ARCH=x86_64 \
        MOCKAW_DOWNLOAD_URL="file://$tmp/release" "$shell" "$tmp/cut.sh" 2>&1)
    case $output in
    *Download* | *Install*) fail "the first $length of $whole bytes did something" && break ;;
    esac
    length=$((length + 1))
done
output=
nothing_installed

[ "$failed" -eq 0 ] && echo "install: all cases passed"
[ "$failed" -eq 0 ] || exit 1
[ "${1:-}" = --release ] || exit 0

case="the latest release on this machine"
die() {
    echo "install, $case: $1" >&2
    exit 1
}
os=$(uname -s)
arch=$(uname -m)
if [ "$os" = Linux ] && [ "$arch" = x86_64 ]; then
    # A display without a screen, and the libraries of the app that a desktop has.
    sudo apt-get update -qq
    sudo apt-get install -y -qq --no-install-recommends xvfb xauth fuse3 libxkbcommon0 libxkbcommon-x11-0 \
        libwayland-client0 libx11-6 libxcb1 libfontconfig1 fonts-dejavu-core >/dev/null || die "no packages"
fi
# Twice: the second run is the update.
"$shell" <scripts/install.sh || die "the script failed"
"$shell" <scripts/install.sh || die "the script failed when run again"

# What a new terminal finds. A login starts with the PATH of /etc/environment, where there is one,
# and the shell's startup files add to it.
login=/bin/bash
[ "$os" != Darwin ] || login=/bin/zsh
start=/usr/bin:/bin
[ ! -r /etc/environment ] || start=$(sed -n 's/^PATH=//p' /etc/environment | tr -d '"')
env -i HOME="$HOME" PATH="$start" "$login" -lc 'mockaw --version' ||
    die "a new terminal does not find mockaw, starting from PATH=$start"

cp packaging/smoke.json "$tmp/environment.json"
case $os-$arch in
Darwin-*)
    app=/Applications/Mockaw.app
    [ -d "$app" ] || app=$HOME/Applications/Mockaw.app
    codesign --verify --deep --strict "$app" || die "the app's signature is broken"
    open -n "$app" --args "$tmp/environment.json" --start || die "cannot open the app"
    ;;
Linux-x86_64)
    xvfb-run -a "$HOME/Applications/Mockaw.AppImage" "$tmp/environment.json" --start &
    ;;
*) exit 0 ;;
esac
answer=
for _ in $(seq 60); do
    answer=$(curl -s http://127.0.0.1:3917/hello)
    [ "$answer" != "hello from the package" ] || break
    sleep 1
done
pkill -f "$tmp/environment.json"
[ "$answer" = "hello from the package" ] || die "the installed app did not start a Mock Server"
echo "install: the latest release installs and starts"
