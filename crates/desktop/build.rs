//! Gives the Windows executables their icon, version and manifest, and checks the update key.

use std::path::Path;

use rune_update::win_install::resources::{Resources, embed};

/// A mistyped key would give an app that never updates.
fn check_update_key() -> Result<(), String> {
    println!("cargo:rerun-if-env-changed=MOCKAW_UPDATE_PUBLIC_KEY");
    let key = std::env::var_os("MOCKAW_UPDATE_PUBLIC_KEY").unwrap_or_default();
    let key = key.to_string_lossy();
    let key = key.trim();
    let good = key.len() == 64 && key.bytes().all(|b| b.is_ascii_hexdigit());
    if key.is_empty() || good {
        return Ok(());
    }
    Err("MOCKAW_UPDATE_PUBLIC_KEY must be 64 hexadecimal digits".to_owned())
}

fn main() -> Result<(), String> {
    println!("cargo:rerun-if-changed=build.rs");
    check_update_key()?;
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
