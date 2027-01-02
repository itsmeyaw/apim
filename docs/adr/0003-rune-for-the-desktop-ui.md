# Rune for the desktop UI, pinned to one revision

The desktop app uses Rune, a native Rust UI framework, instead of a web view, to reduce memory use and download size. Rune is pre-release and has no stable version, so every Rune dependency is pinned to the same `dev` git revision and upgraded on purpose. Only the `desktop` crate may depend on Rune, which keeps the CLI small and limits the work if we ever replace it.
