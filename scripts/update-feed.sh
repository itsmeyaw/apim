#!/bin/sh
# Writes DIR/latest.json, the signed feed of the in-app updates, for the release files in DIR.
#
#     scripts/update-feed.sh DIR BASE_URL VERSION NOTES_FILE
#
# Needs `rune-update-sign`, `openssl`, `xxd`, MOCKAW_UPDATE_SIGNING_KEY (the secret, as
# `rune-update-sign keygen` writes it) and MOCKAW_UPDATE_PUBLIC_KEY (the key the apps were built
# with, 64 hexadecimal digits). See docs/update-key.md.
set -eu
dir=$1 url=$2 version=$3 notes=$4

# Apps refuse a feed with a lower number than one they have seen, or with the same number for
# other files. The number below holds that only for plain versions with minor and patch under 1000,
# and a prerelease would take the number of its final version.
part='(0|[1-9][0-9]{0,2})'
case $version in
*[!0-9.]*) plain=false ;;
*) printf '%s\n' "$version" | grep -qxE "(0|[1-9][0-9]*)\.$part\.$part" && plain=true || plain=false ;;
esac
if ! "$plain"; then
    echo "$version: a feed is only written for MAJOR.MINOR.PATCH with minor and patch up to 999" >&2
    exit 1
fi

# A secret that does not match would give a release that every installed app refuses. The fixed
# bytes are the header of an Ed25519 private key in DER.
public=$({
    printf 302e020100300506032b657004220420 | xxd -r -p
    printf '%s' "$MOCKAW_UPDATE_SIGNING_KEY" | base64 -d
} | openssl pkey -inform DER -pubout -outform DER | tail -c 32 | xxd -p -c 32)
if [ "$public" != "$(printf '%s' "$MOCKAW_UPDATE_PUBLIC_KEY" | tr 'A-F' 'a-f')" ]; then
    echo "MOCKAW_UPDATE_SIGNING_KEY does not belong to MOCKAW_UPDATE_PUBLIC_KEY" >&2
    exit 1
fi

IFS=. read -r major minor patch <<VERSION
$version
VERSION
sequence=$((major * 1000000 + minor * 1000 + patch))

target() {
    [ -f "$dir/$2" ] || { echo "$dir/$2 is missing" >&2 && exit 1; }
    echo "$1=$dir/$2@$url/$2"
}
mac=$(target darwin-aarch64 "Mockaw-$version-macos-arm64.tar.zst")
windows=$(target windows-x64-zst "Mockaw-$version-windows-x64.tar.zst")
linux=$(target linux-x64-appimage "Mockaw-$version-linux-x86_64.AppImage")

rune-update-sign manifest --app mockaw --artifact desktop --channel stable \
    --version "$version" --sequence "$sequence" --key-env MOCKAW_UPDATE_SIGNING_KEY \
    --notes-file "$notes" --target "$mac" --target "$windows" --target "$linux" \
    -o "$dir/latest.json"
