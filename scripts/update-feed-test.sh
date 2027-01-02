#!/bin/sh
# Runs scripts/update-feed.sh with a throwaway key and a stand-in for `rune-update-sign`, which
# shows what would be signed. Needs OpenSSL 3 and `xxd`. Publishes and changes nothing.
set -u
cd "$(dirname "$0")/.." || exit 1
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
printf '#!/bin/sh\necho "$*" >"%s"\n' "$tmp/signed" >"$tmp/rune-update-sign"
chmod +x "$tmp/rune-update-sign"
openssl genpkey -algorithm ed25519 -outform DER -out "$tmp/key.der" || exit 1
secret=$(tail -c 32 "$tmp/key.der" | base64)
public=$(openssl pkey -inform DER -in "$tmp/key.der" -pubout -outform DER | tail -c 32 | xxd -p -c 32)
failed=0

# feed VERSION: writes the feed for empty files of that version.
feed() {
    rm -f "$tmp/signed"
    for name in macos-arm64.tar.zst windows-x64.tar.zst linux-x86_64.AppImage; do
        : >"$tmp/Mockaw-$1-$name"
    done
    PATH="$tmp:$PATH" MOCKAW_UPDATE_SIGNING_KEY=$secret MOCKAW_UPDATE_PUBLIC_KEY=$public \
        sh scripts/update-feed.sh "$tmp" https://example.com "$1" notes >/dev/null 2>&1
}

# signs VERSION SEQUENCE
signs() {
    if ! feed "$1" || ! grep -q -- "--sequence $2 " "$tmp/signed"; then
        echo "update feed, $1: not signed with sequence $2" >&2
        failed=1
    fi
}

signs 0.1.0 1000
signs 1.2.3 1002003
signs 12.999.999 12999999
for version in 1.0.1000 1.1000.0 1.2 1.2.3.4 1.02.3 1.2.3-rc.1 1.2.3+build v1.2.3 ''; do
    if feed "$version" || [ -e "$tmp/signed" ]; then
        echo "update feed, '$version': should be refused before signing" >&2
        failed=1
    fi
done

[ "$failed" -eq 0 ] && echo "update feed: all cases passed"
exit "$failed"
