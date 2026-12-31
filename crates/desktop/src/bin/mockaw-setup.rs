//! What a Windows setup file runs: the installer and nothing else. `rune bundle` would put the
//! whole app in front of the packed app, and so ship it twice.

#![cfg_attr(windows, windows_subsystem = "windows")]

fn main() {
    #[cfg(windows)]
    {
        mockaw_desktop::install::run_if_asked();
        // Reached only without the packed app, which `scripts/package.sh` adds.
        std::process::exit(1);
    }
}
