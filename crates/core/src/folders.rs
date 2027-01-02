//! The app's own folder, and the check that a file lies inside folders the user allowed.

use std::ffi::OsString;
use std::fs::{self, File, Metadata, OpenOptions};
use std::io::{self, Read as _};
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

/// How often a file is opened anew if another took its place meanwhile, as when it is saved.
const TRIES: usize = 3;

/// What `file` holds, a path whose links were followed, as [`file_within`] gives it. `None` if that
/// is more than `largest` bytes.
///
/// The path may lead elsewhere since it was checked, so the file that was opened is the one that is
/// looked at, and only that one is read.
pub fn read_real_file(file: &Path, largest: usize) -> io::Result<Option<Vec<u8>>> {
    for _ in 0..TRIES {
        let opened = open_at_once(file)?;
        if !opened.metadata()?.is_file() {
            return Err(io::Error::other("it is not a file"));
        }
        if !is_at(&opened, file)? {
            continue;
        }
        let mut content = Vec::new();
        // One byte more tells that there is more.
        let most = (largest as u64).saturating_add(1);
        opened.take(most).read_to_end(&mut content)?;
        return Ok((content.len() <= largest).then_some(content));
    }
    Err(io::Error::other("another file took its place"))
}

/// Opens a file to read it, without waiting for the other end of a pipe or for a device.
fn open_at_once(file: &Path) -> io::Result<File> {
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        let flags = libc::O_NONBLOCK | libc::O_NOCTTY;
        // No part of the path may be a link, which leaves `is_at` nothing to find.
        #[cfg(target_os = "macos")]
        let flags = flags | libc::O_NOFOLLOW_ANY;
        options.custom_flags(flags);
    }
    options.open(file)
}

/// Whether `opened` is what is at `path` now, with no link on the way.
fn is_at(opened: &File, path: &Path) -> io::Result<bool> {
    // The system knows where an open file is. One look, so that nothing can change in between.
    #[cfg(target_os = "linux")]
    {
        use std::os::fd::AsRawFd as _;
        if let Ok(place) = fs::read_link(format!("/proc/self/fd/{}", opened.as_raw_fd())) {
            return Ok(place == path);
        }
    }
    // shortcut: a program that swaps a folder for a link between these looks, and back, is not
    // noticed. Use `std::fs::Dir` once it is stable.
    let same = is_same(&opened.metadata()?, &fs::symlink_metadata(path)?);
    Ok(same && fs::canonicalize(path)? == path)
}

#[cfg(unix)]
fn is_same(one: &Metadata, other: &Metadata) -> bool {
    use std::os::unix::fs::MetadataExt as _;
    (one.dev(), one.ino()) == (other.dev(), other.ino())
}

/// The number of a file is not in stable Rust for Windows, so this goes by what else tells files
/// apart.
#[cfg(windows)]
fn is_same(one: &Metadata, other: &Metadata) -> bool {
    use std::os::windows::fs::MetadataExt as _;
    let marks = |of: &Metadata| (of.creation_time(), of.last_write_time(), of.file_size());
    marks(one) == marks(other)
}
