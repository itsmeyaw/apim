# The update key

The desktop app installs only updates that are signed with our own Ed25519 key
([ADR 0005](adr/0005-unsigned-releases-with-our-own-update-key.md)). This page is for the person who
keeps that key. Releases built before the steps below are done cannot update themselves, and their
users have to install the next version by hand.

**If the private key is lost, installed apps accept no more updates. If it leaks, someone else can
sign one.** Keep it off shared machines, out of chats and out of the repository.

## Create it, once

On your own computer, not in CI. This repository is public, so the key is made in a folder outside
it that no cloud service syncs. Use OpenSSL 3 or later; the `openssl` of macOS is LibreSSL, so run
`brew install openssl` and call `$(brew --prefix openssl)/bin/openssl`. Run these in one terminal:

```sh
keys=~/mockaw-update-key
mkdir -m 700 "$keys"
(umask 077; openssl genpkey -algorithm ed25519 -outform DER | tail -c 32 | base64 >"$keys/mockaw-update.key")
```

`mockaw-update.key` is the private key: one line of base64, readable only by you. Do not print it:
it would stay on the screen and in the terminal's scrollback. This prints the public key, which is
not a secret, as 64 hexadecimal digits. Note it down:

```sh
{ printf 302e020100300506032b657004220420 | xxd -r -p; base64 -d <"$keys/mockaw-update.key"; } |
    openssl pkey -inform DER -pubout -outform DER | tail -c 32 | xxd -p -c 32
```

## Back it up, and test the backup

1. Attach the file to an item in your password manager, and keep a second copy offline, such as the
   file on an encrypted USB drive in another place.

   If your password manager takes only text, `pbcopy < "$keys/mockaw-update.key"` copies the line.
   It then stays on the clipboard, and clipboard histories and a shared clipboard between your
   devices may keep it: switch those off first, and run `pbcopy </dev/null` after you have pasted.
2. Restore the key from a backup to `$keys/restored.key`. Copy the file from the backup, or, for a
   line of text, run this, paste the line and press Enter. It does not show what you paste, and
   keeps it out of your shell history:

   ```sh
   (umask 077; read -rs line; printf '%s\n' "$line" >"$keys/restored.key")
   ```

   Then clear the clipboard again.
3. Check that the restored key gives the same public key:

   ```sh
   { printf 302e020100300506032b657004220420 | xxd -r -p; base64 -d <"$keys/restored.key"; } |
       openssl pkey -inform DER -pubout -outform DER | tail -c 32 | xxd -p -c 32
   ```

   It must print the public key from above.

## Give it to the release workflow

1. On GitHub, **Settings > Environments**: create `release`, require your approval and limit it to
   tags `v*`. The workflow stops a release if the environment asks for no approval.
2. Store the two values. `gh` reads the key from the file, so it is neither copied nor typed:

   ```sh
   gh variable set MOCKAW_UPDATE_PUBLIC_KEY --body PUBLIC_KEY_HEX
   gh secret set MOCKAW_UPDATE_SIGNING_KEY --env release <"$keys/mockaw-update.key"
   ```

   The environment secret reaches only the job that signs.
3. Once both backups are tested, delete the folder: `rm -r "$keys"`.

## Releasing

- Write what is new in an annotated tag: `git tag -a v1.2.0`. The app shows that text before it
  updates.
- The feed goes to the draft release as `latest.json`. Apps see it once you publish the draft as the
  latest release.
- Homebrew and Scoop take over a published release within a day. To do it at once:
  `gh workflow run update.yml -R itsmeyaw/homebrew-tap` and the same for `itsmeyaw/scoop-bucket`.
  GitHub switches the daily run off after 60 days without a commit there; `gh workflow enable
  update.yml` with the same `-R` switches it on again.
- A feed is written only for versions `MAJOR.MINOR.PATCH` with minor and patch up to 999. A
  prerelease gets none, so it reaches nobody.
- Versions only go up. To take a bad release back, publish a higher version with the fix.

## Changing the key

An app trusts the one key it was built with. To change it, publish a version, signed with the old key,
that is built with the new public key; sign the versions after it with the new key. Users who skip
that version must install by hand.

## What is signed

Only the bytes to install, with their size, version, system and the feed's sequence number. **The
release notes and the download address in `latest.json` are not signed.** Whoever can replace that
file can change both without the key, but cannot make the app install other bytes. So the app takes
downloads only from this repository's `releases/download/` over HTTPS, and shows the notes as plain
text, cut at 4000 characters. Do not rely on the notes for anything.

## What the app does

- It asks `releases/latest/download/latest.json` at the start and at most once a day. The request has
  no version, identifier or anything about the user or their work, but GitHub sees the address it
  comes from. **Settings > Check for updates automatically** turns it off; **Check for Updates…**
  still asks by hand.
- A new version shows as a button beside the version, at the bottom right. No dialog opens by
  itself.
- Nothing is downloaded or restarted before the user agrees.
- The macOS app, the Windows setup install and the AppImage replace themselves. Homebrew, Scoop,
  `.deb` and the portable `.zip` only say how to update.
- If a new version does not draw its first window in time, the old one is put back and the new one
  is not offered again by itself. A crash after the first window is not undone.
