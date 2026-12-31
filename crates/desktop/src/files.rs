//! Reading and writing Environment Files. One task writes, so that no two writes of a file ever
//! run at once. Everything here blocks.

use std::collections::HashMap;
use std::hash::{DefaultHasher, Hasher as _};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::{fs, io};

use mockaw_core::{Environment, Opened, replace_file};

use crate::state::Problem;

/// What a file held when it was last read or written, to notice that another program changed it.
#[derive(Clone, Default)]
pub(crate) struct Files(Arc<Mutex<HashMap<PathBuf, (usize, u64)>>>);

fn fingerprint(content: &[u8]) -> (usize, u64) {
    let mut hasher = DefaultHasher::new();
    hasher.write(content);
    (content.len(), hasher.finish())
}

impl Files {
    fn known(&self, path: &Path) -> Option<(usize, u64)> {
        let files = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        files.get(path).copied()
    }

    fn remember(&self, path: &Path, content: &[u8]) {
        let mut files = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        files.insert(path.to_owned(), fingerprint(content));
    }

    pub(crate) fn load(&self, path: &Path) -> Result<Opened, String> {
        let text = fs::read_to_string(path).map_err(|e| format!("cannot read the file: {e}"))?;
        self.remember(path, text.as_bytes());
        Environment::parse(&text).map_err(|error| error.to_string())
    }

    /// Writes an Environment File. Without `force`, only over what was last read or written.
    pub(crate) fn save(
        &self,
        path: &Path,
        environment: &Environment,
        force: bool,
    ) -> Result<(), Problem> {
        let failed = |error: &dyn std::fmt::Display| Problem::Failed(error.to_string());
        if !force && let Some(known) = self.known(path) {
            match fs::read(path) {
                Ok(content) if fingerprint(&content) == known => {}
                Ok(_) => return Err(Problem::Changed),
                Err(error) if error.kind() == io::ErrorKind::NotFound => {
                    return Err(Problem::Changed);
                }
                Err(error) => return Err(failed(&error)),
            }
        }
        let text = environment.to_json().map_err(|error| failed(&error))?;
        replace_file(path, text.as_bytes()).map_err(|error| failed(&error))?;
        self.remember(path, text.as_bytes());
        Ok(())
    }
}
