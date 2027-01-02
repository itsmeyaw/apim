//! Finding the files an `$ref` names.

use std::fs;
use std::io::{Error, ErrorKind, Result};
use std::path::{Path, PathBuf};

/// The file that `reference` leads to, with links followed, as written in the document at `from` or
/// else in the specification. Read it with [`crate::read_real_file`].
///
/// `folder` is the one of the specification, and `from` was given by this function: the links of
/// both were followed. Only files under that folder are given, so that a specification from someone
/// else cannot copy other files into the Environment.
pub fn referenced_file(folder: &Path, from: Option<&Path>, reference: &str) -> Result<PathBuf> {
    let denied = |reason| Error::new(ErrorKind::PermissionDenied, reason);
    if reference.contains("://") {
        return Err(denied("URLs are not supported yet"));
    }
    let beside = from.and_then(Path::parent).unwrap_or(folder);
    let path = fs::canonicalize(beside.join(reference))?;
    if !path.starts_with(folder) {
        return Err(denied("it is outside the folder of the specification"));
    }
    // Opening some devices does something.
    if !path.is_file() {
        return Err(denied("it is not a file"));
    }
    Ok(path)
}
