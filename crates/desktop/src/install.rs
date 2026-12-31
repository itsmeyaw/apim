//! Installing and uninstalling on Windows, with Rune's per-user installer.

use mockaw_core::APP_ID;
use rune::dirs::AppDirs;
use rune_update::win_install::cli::run_if_asked_with_product;

/// Installs or uninstalls and ends the process, if it was started for that. Otherwise returns.
pub fn run_if_asked() {
    run_if_asked_with_product(
        || Some(crate::product::product()),
        || AppDirs::new(APP_ID).map(|dirs| dirs.data().to_path_buf()),
    );
}
