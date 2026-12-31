//! Installing and uninstalling on Windows, with Rune's per-user installer.

use mockaw_core::APP_ID;
use rune::dirs::AppDirs;
use rune_update::win_install::cli::run_if_asked_with_product;
use rune_update::win_install::product::ProductSpec;

/// Installs or uninstalls and ends the process, if it was started for that. Otherwise returns.
pub fn run_if_asked() {
    run_if_asked_with_product(
        || {
            let version = env!("CARGO_PKG_VERSION");
            Some(ProductSpec::new(
                "Mockaw",
                APP_ID,
                "mockaw-desktop.exe",
                version,
            ))
        },
        || AppDirs::new(APP_ID).map(|dirs| dirs.data().to_path_buf()),
    );
}
