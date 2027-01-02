//! Reading and writing Environment Files. One task writes, so that no two writes of a file ever
//! run at once. Everything here blocks.

use std::collections::{HashMap, HashSet};
use std::hash::{DefaultHasher, Hasher as _};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::{fs, io};

use mockaw_core::openapi::is_specification;
use mockaw_core::{Environment, Opened, replace_file_if};

use crate::state::{EnvironmentId, MISSING, OnDisk, Problem, Stamp};

#[derive(Default)]
struct Seen {
    /// What a file held when it was last read or written, to notice that another program changed
    /// it.
    stamps: HashMap<PathBuf, Stamp>,
    /// Whose writes are not wanted any more. Ids are never used again.
    abandoned: HashSet<EnvironmentId>,
}

/// What the tasks share about the files.
#[derive(Clone, Default)]
pub(crate) struct Files(Arc<Mutex<Seen>>);

fn fingerprint(content: &[u8]) -> Stamp {
    let mut hasher = DefaultHasher::new();
    hasher.write(content);
    (content.len(), hasher.finish())
}

impl Files {
    fn seen(&self) -> MutexGuard<'_, Seen> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn known(&self, path: &Path) -> Option<Stamp> {
        self.seen().stamps.get(path).copied()
    }

    pub(crate) fn expect(&self, path: &Path, stamp: Stamp) {
        self.seen().stamps.insert(path.to_owned(), stamp);
    }

    pub(crate) fn forget(&self, path: &Path) {
        self.seen().stamps.remove(path);
    }

    pub(crate) fn abandon(&self, id: EnvironmentId) {
        self.seen().abandoned.insert(id);
    }

    pub(crate) fn abandoned(&self, id: EnvironmentId) -> bool {
        self.seen().abandoned.contains(&id)
    }

    fn remember(&self, path: &Path, content: &[u8]) {
        self.expect(path, fingerprint(content));
    }

    /// Compares a file with what was last read or written, without taking the new content as
    /// seen. `None` if the file cannot be read now: a later change or the next save tells more.
    pub(crate) fn check(&self, path: &Path) -> Option<OnDisk> {
        let content = match fs::read(path) {
            Ok(content) => content,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Some(OnDisk::Gone),
            Err(_) => return None,
        };
        let stamp = fingerprint(&content);
        if self.known(path) == Some(stamp) {
            return Some(OnDisk::Same);
        }
        let read = match str::from_utf8(&content) {
            Ok(text) => Environment::parse(text).map_err(|error| error.to_string()),
            Err(error) => Err(format!("cannot read the file: {error}")),
        };
        Some(OnDisk::Changed(stamp, read.map(Box::new)))
    }

    /// `None` for an `OpenAPI` specification, which its content tells.
    pub(crate) fn load(&self, path: &Path) -> Result<Option<Opened>, String> {
        let content = fs::read(path).map_err(|e| format!("cannot read the file: {e}"))?;
        let neither = "it is neither an Environment File nor an OpenAPI specification";
        let Ok(text) = str::from_utf8(&content) else {
            return Err(neither.to_owned());
        };
        self.remember(path, &content);
        match Environment::parse(text) {
            Ok(opened) => Ok(Some(opened)),
            Err(_) if is_specification(text) => Ok(None),
            // It may be a damaged Environment File, whose error says enough.
            Err(error) if text.trim_start().starts_with('{') => Err(error.to_string()),
            Err(error) => Err(format!("{neither}. Details: {error}")),
        }
    }

    /// Writes an Environment File. Without `force`, only over what was last read or written.
    pub(crate) fn save(
        &self,
        id: EnvironmentId,
        path: &Path,
        environment: &Environment,
        force: bool,
    ) -> Result<(), Problem> {
        let failed = |error: &dyn std::fmt::Display| Problem::Failed(error.to_string());
        let expected = self.known(path).filter(|_| !force);
        let unchanged = || {
            if self.abandoned(id) {
                return Ok(false);
            }
            let Some(expected) = expected else {
                return Ok(true);
            };
            match fs::read(path) {
                Ok(content) => Ok(fingerprint(&content) == expected),
                Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(expected == MISSING),
                Err(error) => Err(error),
            }
        };
        if !unchanged().map_err(|error| failed(&error))? {
            return Err(Problem::Changed);
        }
        let text = environment.to_json().map_err(|error| failed(&error))?;
        // Asked again, as writing the new content takes a while.
        // shortcut: a write by another program between this look and the rename is still lost; file
        // systems have no "replace only if unchanged".
        if !replace_file_if(path, text.as_bytes(), unchanged).map_err(|error| failed(&error))? {
            return Err(Problem::Changed);
        }
        self.remember(path, text.as_bytes());
        Ok(())
    }
}
