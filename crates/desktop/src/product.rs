//! What Windows knows the app as. The setup file installs by it and the installed app uninstalls by
//! it, so both include this file.

use mockaw_core::APP_ID;
use rune_update::win_install::product::{ProductSpec, WinFileAssoc};

pub fn product() -> ProductSpec {
    let version = env!("CARGO_PKG_VERSION");
    // Uninstall removes only what is named here.
    let json = WinFileAssoc::new("json", format!("{APP_ID}.json"));
    // The empty scheme stops Rune from registering `mockaw://`.
    ProductSpec::new("Mockaw", APP_ID, "mockaw-desktop.exe", version)
        .with_scheme("")
        .with_file_types(vec![json])
}
