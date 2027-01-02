# Unsigned releases, with updates verified by our own key

We have no Apple Developer ID or Windows certificate, so releases are unsigned, apart from the free ad-hoc signature that Apple Silicon needs. Users must approve the app the first time they open it. The official Homebrew cask rejects such apps, so we publish our own Homebrew tap and Scoop bucket next to direct downloads.

In-app updates are verified with our own Ed25519 key through `rune-update`, and are installed only after the user agrees.

## Consequences

- The public key is built into every release. If the private key is lost, installed apps cannot accept further updates and users must reinstall. If it leaks, someone else can sign an update.
- Installs from Homebrew, Scoop, `.deb` or the portable `.zip` only show that there is a new version and how to get it, because another tool or the user owns those files.
- The install scripts check a download against `SHA256SUMS` only, which does not prove who built it. An app they install updates itself, with our key.
- MSIX packages and the official Homebrew cask stay unavailable until we have certificates.
