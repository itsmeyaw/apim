//! The app's own folder, and the check that a file lies inside folders the user allowed.

use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};

/// Names the app's folder for its own files.
pub const APP_ID: &str = "id.itsmeyaw.mockaw";

/// Where the desktop app keeps its own files: the data folder of Rune's `AppDirs`, which only the
/// desktop may depend on. `None` without a home folder.
pub fn app_data_folder() -> Option<PathBuf> {
    let set = |name| std::env::var_os(name).filter(|value: &OsString| !value.is_empty());
    let home = || {
        let name = if cfg!(windows) { "USERPROFILE" } else { "HOME" };
        set(name).map(PathBuf::from)
    };
    let base = if cfg!(target_os = "macos") {
        home()?.join("Library").join("Application Support")
    } else if cfg!(windows) {
        match set("APPDATA") {
            Some(folder) => PathBuf::from(folder),
            None => home()?.join("AppData").join("Roaming"),
        }
    } else {
        // The XDG specification says to ignore a relative path.
        match set("XDG_DATA_HOME").map(PathBuf::from) {
            Some(folder) if folder.is_absolute() => folder,
            _ => home()?.join(".local").join("share"),
        }
    };
    Some(base.join(APP_ID))
}

/// The file `path` leads to, if that is a regular file inside one of `folders`. Links and `..` are
/// followed first, and a link may lead to a folder or file only if that is inside too.
///
/// A file that is not there gives `None` as well, so an answer does not tell what exists elsewhere.
pub fn file_within(folders: &[PathBuf], path: &Path) -> Option<PathBuf> {
    let file = fs::canonicalize(path).ok()?;
    let inside = folders
        .iter()
        .filter_map(|folder| fs::canonicalize(folder).ok())
        .any(|folder| file.starts_with(folder));
    // Asked only now: opening a pipe or a device could block or never end.
    (inside && file.is_file()).then_some(file)
}
