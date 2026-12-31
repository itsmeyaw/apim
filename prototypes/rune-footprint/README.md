# Prototype: Rune footprint

Throwaway code for issue #2. It answers one question: does a Rune app with our main layout and one running HTTP server stay under a 30 MB download and 100 MB of idle memory?

Run it with `cargo run --release` in this folder. The `Footprint` workflow packages and measures it on macOS, Windows and Linux. CI machines have no real GPU, so confirm the memory result on a real computer.
