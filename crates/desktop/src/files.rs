//! Reading and writing Environment Files. One task writes, so that no two writes of a file ever
//! run at once. Everything here blocks.

use std::collections::HashSet;
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::{fs, io};

use mockaw_core::{Environment, KnownFiles, Opened, Stamp, fingerprint, read_file};
use mockaw_server::recognize;

use crate::state::{EnvironmentId, OnDisk, Problem};

#[derive(Default)]
struct Shared {
    known: KnownFiles,
    /// Whose writes are not wanted any more. Ids are never used again.
    abandoned: Mutex<HashSet<EnvironmentId>>,
}

/// What the tasks share about the files.
#[derive(Clone, Default)]
pub(crate) struct Files(Arc<Shared>);

impl Files {
    fn abandoned_ids(&self) -> MutexGuard<'_, HashSet<EnvironmentId>> {
        let abandoned = self.0.abandoned.lock();
        abandoned.unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn expect(&self, path: &Path, stamp: Stamp) {
        self.0.known.expect(path, stamp);
    }

    pub(crate) fn forget(&self, path: &Path) {
        self.0.known.forget(path);
    }

    pub(crate) fn abandon(&self, id: EnvironmentId) {
        self.abandoned_ids().insert(id);
    }

    pub(crate) fn abandoned(&self, id: EnvironmentId) -> bool {
        self.abandoned_ids().contains(&id)
    }

    /// Compares a file with what was last read or written, without taking the new content as
    /// seen. `None` if the file cannot be read now: a later change or the next save tells more.
    pub(crate) fn check(&self, path: &Path) -> Option<OnDisk> {
        let content = match read_file(path) {
            Ok(content) => content,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Some(OnDisk::Gone),
            Err(_) => return None,
        };
        let stamp = fingerprint(&content);
        if self.0.known.get(path) == Some(stamp) {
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
        self.0.known.remember(path, &content);
        recognize(text).map_err(|error| {
            // It may be a damaged Environment File, whose error says enough.
            if text.trim_start().starts_with('{') {
                error.to_string()
            } else {
                format!("{neither}. Details: {error}")
            }
        })
    }

    /// Writes an Environment File, unless it is found to hold something else than what was last read
    /// or written. With `replace`, over what is there now: if the write fails, the next one is over
    /// nothing else.
    pub(crate) fn save(
        &self,
        id: EnvironmentId,
        path: &Path,
        environment: &Environment,
        replace: bool,
    ) -> Result<(), Problem> {
        let text = environment.to_json();
        let text = text.map_err(|error| Problem::Failed(error.to_string()))?;
        let known = &self.0.known;
        let accepted = if replace { known.accept(path) } else { Ok(()) };
        let saved =
            accepted.and_then(|()| known.save(path, text.as_bytes(), || Ok(!self.abandoned(id))));
        match saved {
            Ok(true) => Ok(()),
            Ok(false) => Err(Problem::Changed),
            Err(error) => Err(Problem::Failed(error.to_string())),
        }
    }
}
