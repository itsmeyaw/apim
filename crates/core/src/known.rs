//! What Environment Files held when they were last read or written, so that a file found changed by
//! another program since is not written over. A change in the instant between the last look and the
//! replacing is not found, and lost.

use std::collections::HashMap;
use std::fs::{self, File};
use std::hash::{DefaultHasher, Hasher as _};
use std::io::{self, Read as _};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};

use crate::save::replace_file_if;

/// Tells one content of a file from another: its length and a hash.
pub type Stamp = (usize, u64);

/// What is expected where no file is, so that one found there is not written over.
pub const MISSING: Stamp = (usize::MAX, 0);

pub fn fingerprint(content: &[u8]) -> Stamp {
    let mut hasher = DefaultHasher::new();
    hasher.write(content);
    (content.len(), hasher.finish())
}

/// The file at `path` and its length. `None` if nothing is there.
fn open(path: &Path) -> io::Result<Option<(File, u64)>> {
    match fs::metadata(path) {
        // Asked before opening it, as that could block for a pipe.
        Ok(found) if !found.is_file() => return Err(io::Error::other("it is not a file")),
        Ok(_) => {}
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    }
    let file = File::open(path)?;
    let length = file.metadata()?.len();
    Ok(Some((file, length)))
}

/// The fingerprint of a file of this length. If it grows meanwhile, no more is read than tells so.
fn read(file: File, length: u64) -> io::Result<Stamp> {
    let mut content = Vec::new();
    file.take(length.saturating_add(1))
        .read_to_end(&mut content)?;
    Ok(fingerprint(&content))
}

/// Whether what is at `path` is as long as `expected`, without reading it.
fn is_as_long(path: &Path, expected: Stamp) -> io::Result<bool> {
    let found = open(path)?;
    Ok(found.map_or(expected == MISSING, |(_, length)| {
        length == expected.0 as u64
    }))
}

/// Whether `path` holds what is `expected`. Only a file of that length is read.
fn holds(path: &Path, expected: Stamp) -> io::Result<bool> {
    let Some((file, length)) = open(path)? else {
        return Ok(expected == MISSING);
    };
    Ok(length == expected.0 as u64 && read(file, length)? == expected)
}

/// What each file held when it was last read or written. Paths are told apart as they are given: a
/// link and the file it leads to are two, each with what its own reader knows.
#[derive(Debug, Default)]
pub struct KnownFiles(Mutex<HashMap<PathBuf, Stamp>>);

impl KnownFiles {
    fn stamps(&self) -> MutexGuard<'_, HashMap<PathBuf, Stamp>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn get(&self, path: &Path) -> Option<Stamp> {
        self.stamps().get(path).copied()
    }

    /// From now on `path` is expected to hold what `stamp` tells of.
    pub fn expect(&self, path: &Path, stamp: Stamp) {
        self.stamps().insert(path.to_owned(), stamp);
    }

    /// `content` was read from `path`, or written to it.
    pub fn remember(&self, path: &Path, content: &[u8]) {
        self.expect(path, fingerprint(content));
    }

    /// Takes what is at `path` now as known, so that it may be replaced.
    pub fn accept(&self, path: &Path) -> io::Result<()> {
        let stamp = match open(path)? {
            Some((file, length)) => read(file, length)?,
            None => MISSING,
        };
        self.expect(path, stamp);
        Ok(())
    }

    pub fn forget(&self, path: &Path) {
        self.stamps().remove(path);
    }

    /// Replaces what `path` holds with `content` and remembers that. `false`, with nothing written,
    /// if it is found to hold something else than what is known of it, or if `wanted` says no. A
    /// file of which nothing is known is written only where none is found.
    pub fn save(
        &self,
        path: &Path,
        content: &[u8],
        wanted: impl Fn() -> io::Result<bool>,
    ) -> io::Result<bool> {
        let expected = self.get(path).unwrap_or(MISSING);
        // Before anything is written, as writing fails where the folder is gone or the file has
        // become read-only, and the change is what the user has to hear of then.
        if !(wanted()? && is_as_long(path, expected)?) {
            return Ok(false);
        }
        // Read when only the rename is left, as writing the new content takes a while.
        // shortcut: a write by another program between this look and the rename is still lost; file
        // systems have no "replace only if unchanged".
        let unchanged = || Ok(wanted()? && holds(path, expected)?);
        let saved = replace_file_if(path, content, unchanged)?;
        if saved {
            self.remember(path, content);
        }
        Ok(saved)
    }
}
