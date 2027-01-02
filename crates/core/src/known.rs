//! What Environment Files held when they were last read or written, so that a file which another
//! program changed since is not written over.

use std::collections::HashMap;
use std::hash::{DefaultHasher, Hasher as _};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::{fs, io};

use crate::save::replace_file_if;

/// Tells one content of a file from another: its length and a hash.
pub type Stamp = (usize, u64);

/// What is expected where no file is, so that one made in the meantime is not written over.
pub const MISSING: Stamp = (usize::MAX, 0);

pub fn fingerprint(content: &[u8]) -> Stamp {
    let mut hasher = DefaultHasher::new();
    hasher.write(content);
    (content.len(), hasher.finish())
}

/// What is at `path` now.
fn look(path: &Path) -> io::Result<Stamp> {
    match fs::read(path) {
        Ok(content) => Ok(fingerprint(&content)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(MISSING),
        Err(error) => Err(error),
    }
}

/// What each file held when it was last read or written. Paths are told apart as they are given: a
/// link and the file it leads to are two, each with what its own reader knows.
#[derive(Debug, Default)]
pub struct KnownFiles(Mutex<HashMap<PathBuf, Stamp>>);

impl KnownFiles {
    fn list(&self) -> MutexGuard<'_, HashMap<PathBuf, Stamp>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn get(&self, path: &Path) -> Option<Stamp> {
        self.list().get(path).copied()
    }

    /// From now on `path` is expected to hold what `stamp` tells of.
    pub fn expect(&self, path: &Path, stamp: Stamp) {
        self.list().insert(path.to_owned(), stamp);
    }

    /// `content` was read from `path`, or written to it.
    pub fn remember(&self, path: &Path, content: &[u8]) {
        self.expect(path, fingerprint(content));
    }

    /// Takes what is at `path` now as known, so that it may be replaced.
    pub fn accept(&self, path: &Path) -> io::Result<()> {
        self.expect(path, look(path)?);
        Ok(())
    }

    pub fn forget(&self, path: &Path) {
        self.list().remove(path);
    }

    /// Replaces what `path` holds with `content` and remembers that. `false`, with nothing written,
    /// if it does not hold what is known of it, or if `wanted` says no. A file of which nothing is
    /// known is written only where none is.
    pub fn save(
        &self,
        path: &Path,
        content: &[u8],
        wanted: impl Fn() -> io::Result<bool>,
    ) -> io::Result<bool> {
        let expected = self.get(path).unwrap_or(MISSING);
        let unchanged = || Ok(wanted()? && look(path)? == expected);
        // Asked again when only the rename is left, as writing the new content takes a while.
        // shortcut: a write by another program between this look and the rename is still lost; file
        // systems have no "replace only if unchanged".
        let saved = unchanged()? && replace_file_if(path, content, unchanged)?;
        if saved {
            self.remember(path, content);
        }
        Ok(saved)
    }
}
