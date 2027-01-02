//! The app's own folder, and the check that a file lies inside folders the user allowed.

use std::ffi::OsString;
use std::fs::{self, File, Metadata, OpenOptions};
use std::io::{self, ErrorKind, Read as _};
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
/// looked at, and only that one is read. Linux tells where that is in `/proc`, without which nothing
/// is read.
pub fn read_real_file(file: &Path, largest: usize) -> io::Result<Option<Vec<u8>>> {
    read_opened(file, largest, open_real)
}

/// [`read_real_file`] for where nobody set the folders that may be read: without `/proc` it checks
/// the file less strictly.
pub fn read_real_file_anyway(file: &Path, largest: usize) -> io::Result<Option<Vec<u8>>> {
    match read_real_file(file, largest) {
        Err(error) if error.kind() == ErrorKind::Unsupported => {
            read_opened(file, largest, open_and_compare)
        }
        read => read,
    }
}

/// `open` gives `None` if another file is at the path by now.
fn read_opened(
    file: &Path,
    largest: usize,
    open: fn(&Path) -> io::Result<Option<File>>,
) -> io::Result<Option<Vec<u8>>> {
    for _ in 0..TRIES {
        let Some(opened) = open(file)? else {
            continue;
        };
        let mut content = Vec::new();
        // One byte more tells that there is more.
        let most = (largest as u64).saturating_add(1);
        opened.take(most).read_to_end(&mut content)?;
        return Ok((content.len() <= largest).then_some(content));
    }
    Err(io::Error::other("another file took its place"))
}

fn must_be_file(opened: &File) -> io::Result<()> {
    if opened.metadata()?.is_file() {
        Ok(())
    } else {
        Err(io::Error::other("it is not a file"))
    }
}

#[cfg(not(target_os = "linux"))]
use open_and_compare as open_real;

#[cfg(target_os = "linux")]
fn open_real(path: &Path) -> io::Result<Option<File>> {
    open_by_handle(path, Path::new("/proc/self/fd"))
}

/// Takes hold of what is at `path`, which opens no device and waits for nothing, and opens that for
/// reading only once it is known to be the file meant. `handles` has a link for each open file.
#[cfg(target_os = "linux")]
fn open_by_handle(path: &Path, handles: &Path) -> io::Result<Option<File>> {
    use std::os::fd::AsRawFd as _;
    use std::os::unix::fs::OpenOptionsExt as _;

    let held = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_PATH)
        .open(path)?;
    must_be_file(&held)?;
    let handle = handles.join(held.as_raw_fd().to_string());
    // One look, so that nothing can change in between.
    let place = fs::read_link(&handle).map_err(|error| {
        let reason = format!("cannot tell which file was opened, as /proc cannot be read: {error}");
        io::Error::new(ErrorKind::Unsupported, reason)
    })?;
    // Leads to what is held, whatever is at the path now.
    is_spelling(&place, path)
        .then(|| File::open(handle))
        .transpose()
}

/// Whether both are the same but for upper and lower case, and lead through the same files where
/// they differ, as on a file system that ignores case.
///
/// A program that may only write in an allowed folder cannot change what is at or above it, so a
/// twin of that, such as `Mocks` beside `mocks`, is told apart. Below it, the place is inside.
#[cfg(target_os = "linux")]
fn is_spelling(place: &Path, path: &Path) -> bool {
    let lower = |path: &Path| path.to_str().map(str::to_lowercase);
    let same = |(one, other): (&Path, &Path)| {
        let look = fs::symlink_metadata;
        one == other
            || matches!((look(one), look(other)), (Ok(one), Ok(other)) if is_same(&one, &other))
    };
    place == path
        || lower(place).is_some_and(|place| Some(place) == lower(path))
            && place.ancestors().zip(path.ancestors()).all(same)
}

/// What the file at `path` holds, also if that is a link. What is no file, such as a pipe, is an
/// error and is not waited for.
pub fn read_file(path: &Path) -> io::Result<Vec<u8>> {
    let mut content = Vec::new();
    open_at_once(path, true)?.read_to_end(&mut content)?;
    Ok(content)
}

/// Opens a file to read it, without waiting for the other end of a pipe or for a device, which are
/// refused. With `follow_links`, the path may be one or lead through them.
pub(crate) fn open_at_once(file: &Path, follow_links: bool) -> io::Result<File> {
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        let flags = libc::O_NONBLOCK | libc::O_NOCTTY;
        // No part of the path may be a link, which leaves `open_and_compare` nothing to find.
        #[cfg(target_os = "macos")]
        let flags = if follow_links {
            flags
        } else {
            flags | libc::O_NOFOLLOW_ANY
        };
        options.custom_flags(flags);
    }
    #[cfg(not(target_os = "macos"))]
    let _ = follow_links;
    let opened = options.open(file)?;
    // Asked of what was opened, as something else may take its place at any time.
    must_be_file(&opened)?;
    Ok(opened)
}

/// Opens the file at `path` and then looks whether it is the one there.
fn open_and_compare(path: &Path) -> io::Result<Option<File>> {
    let opened = open_at_once(path, false)?;
    // shortcut: a program that swaps a folder for a link between these looks, and back, is not
    // noticed. Use `std::fs::Dir` once it is stable.
    let same = is_same(&opened.metadata()?, &fs::symlink_metadata(path)?);
    Ok((same && fs::canonicalize(path)? == path).then_some(opened))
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

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use std::fs;
    use std::io::ErrorKind;
    use std::os::unix::fs::symlink;
    use std::path::Path;

    use super::{is_spelling, open_and_compare, open_by_handle, read_opened};

    #[test]
    fn without_proc_a_file_is_only_read_where_no_folders_are_set() {
        let file = std::env::current_exe().and_then(fs::canonicalize);
        let file = file.expect("a file");

        let refused = open_by_handle(&file, Path::new("/missing")).expect_err("refused");

        assert_eq!(refused.kind(), ErrorKind::Unsupported);
        assert!(refused.to_string().contains("/proc cannot be read"));
        let read = read_opened(&file, usize::MAX, open_and_compare).expect("reads");
        assert!(read.is_some_and(|content| !content.is_empty()));
    }

    #[test]
    fn a_place_in_another_case_has_to_be_the_same_file() {
        let folder = std::env::temp_dir().join(format!("mockaw-case-{}", std::process::id()));
        fs::create_dir_all(&folder).expect("creates");
        let folder = fs::canonicalize(folder).expect("is there");
        let at = |name: &str| folder.join(name);
        fs::write(at("a.json"), "").expect("writes");
        if at("A.json").exists() {
            return; // Case is ignored here, so these would all be one file.
        }
        // A second name of a file stands in for a file system that ignores case.
        for (name, other) in [("Ä.json", "ä.JSON"), ("İ", "i\u{307}")] {
            fs::write(at(name), "").expect("writes");
            fs::hard_link(at(name), at(other)).expect("links");
            assert!(is_spelling(&at(name), &at(other)), "{name}");
        }
        fs::write(at("A.json"), "").expect("writes");
        symlink("a.json", at("a.JSON")).expect("links");

        // Another file, a link to it, none, another name, and another number of parts.
        for other in ["A.json", "a.JSON", "A.JSON", "Ä.json", "a.json/b"] {
            assert!(!is_spelling(&at("a.json"), &at(other)), "{other}");
        }
        assert!(!is_spelling(&at("a.json (deleted)"), &at("a.json")));
        fs::remove_dir_all(folder).expect("removes");
    }
}
