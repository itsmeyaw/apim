//! Gives the Windows executables their icon, version and manifest.

use std::path::Path;

use rune_update::win_install::resources::{Resources, embed};

fn main() -> Result<(), String> {
    println!("cargo:rerun-if-changed=build.rs");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return Ok(());
    }
    let icon = Path::new("../../packaging/icons/mockaw.ico");
    let manifest = Path::new("../../packaging/windows.manifest");
    let version = env!("CARGO_PKG_VERSION");
    embed(
        &Resources::new(icon, manifest, "mockaw-desktop.exe", version)
            .names("Mockaw", "Mockaw", "itsmeyaw"),
    )
}
