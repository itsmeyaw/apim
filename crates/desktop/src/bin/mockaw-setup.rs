//! What a Windows setup file runs: Rune's installer and nothing else. `rune bundle` would put the
//! whole app in front of the packed app, and so ship it twice.
//!
//! It uses nothing of `mockaw_desktop`: going through the library links the whole app again.

#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(windows)]
#[path = "../product.rs"]
mod product;

fn main() {
    #[cfg(windows)]
    {
        // What to install is in the data `scripts/package.sh` adds behind this program.
        rune_update::win_install::cli::run_if_asked_with_product(
            || Some(product::product()),
            || None,
        );
        // Reached only without that data.
        std::process::exit(1);
    }
}
