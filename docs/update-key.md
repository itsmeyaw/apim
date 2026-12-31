# The update key

The desktop app installs only updates that are signed with our own Ed25519 key
([ADR 0005](adr/0005-unsigned-releases-with-our-own-update-key.md)). This page is for the person who
keeps that key. Releases built before the steps below are done cannot update themselves, and their
users have to install the next version by hand.

**If the private key is lost, installed apps accept no more updates. If it leaks, someone else can
sign one.** Keep it off shared machines, out of chats and out of the repository.

## Create it, once

On your own computer, not in CI. Disconnect from the network if you can once the tool is installed.

```sh
rev=$(sed -n 's/^rune-update = .*rev = "\([0-9a-f]*\)".*/\1/p' Cargo.toml)
cargo install --locked --git https://github.com/anomalyco/rune --rev "$rev" rune-update \
    --features manifest-sign --bin rune-update-sign
rune-update-sign keygen --out mockaw-update.key
```

`mockaw-update.key` is the private key: one line of base64, readable only by you. The command prints
`public_key_hex`, which is not a secret.

## Back it up, and test the backup

1. Put the line in your password manager, and keep a second copy offline, such as on paper or on an
   encrypted USB drive in another place.
2. Restore it from a backup into a new file and check that it gives the same public key:

   ```sh
   { printf 302e020100300506032b657004220420 | xxd -r -p; base64 -d < restored.key; } |
       openssl pkey -inform DER -pubout -outform DER | tail -c 32 | xxd -p -c 32
   ```

   It must print the `public_key_hex` from above. Use OpenSSL 3; the `openssl` of macOS is LibreSSL,
   so run `brew install openssl` and call `$(brew --prefix openssl)/bin/openssl`.

## Give it to the release workflow

In the repository on GitHub:

1. **Settings > Secrets and variables > Actions > Variables:** add `MOCKAW_UPDATE_PUBLIC_KEY` with
   the value of `public_key_hex`.
2. **Settings > Environments > `release`:** require your approval, limit it to tags `v*`, and add the
   environment secret `MOCKAW_UPDATE_SIGNING_KEY` with the line of `mockaw-update.key`. An
   environment secret reaches only the job that signs, and the workflow stops a release before it if
   the environment asks for no approval.
3. Delete `mockaw-update.key` and `restored.key`.

## Releasing

- Write what is new in an annotated tag: `git tag -a v1.2.0`. The app shows that text before it
  updates.
- The feed goes to the draft release as `latest.json`. Apps see it once you publish the draft as the
  latest release. A prerelease reaches nobody.
- Versions only go up. To take a bad release back, publish a higher version with the fix.

## Changing the key

An app trusts the one key it was built with. To change it, publish a version, signed with the old key,
that is built with the new public key; sign the versions after it with the new key. Users who skip
that version must install by hand.

## What the app does

- It asks `releases/latest/download/latest.json` at the start and at most once a day. The request has
  no version, identifier or anything about the user or their work, but GitHub sees the address it
  comes from. **Settings > Check for updates automatically** turns it off; **Check for Updates…**
  still asks by hand.
- Nothing is downloaded or restarted before the user agrees.
- The macOS app, the Windows setup install and the AppImage replace themselves. Homebrew, Scoop,
  `.deb` and the portable `.zip` only get a notice.
- If a new version does not draw its first window in time, the old one is put back and the new one
  is not offered again by itself. A crash after the first window is not undone.
