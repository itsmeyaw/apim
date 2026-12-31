//! Reading the files an `$ref` names.

use std::fs;
use std::path::{Path, PathBuf};

use super::deref::Document;

/// Loads the files that a specification at `specification` refers to, for [`super::import`].
///
/// Only files under the folder of the specification are read, so that a specification from someone
/// else cannot copy other files into the Environment. URLs are refused.
pub fn file_loader(
    specification: &Path,
) -> impl FnMut(Option<&str>, &str) -> Result<Document, String> + Send + use<> {
    let specification = specification.to_owned();
    move |from, reference| {
        if reference.contains("://") || from.is_some_and(|from| from.contains("://")) {
            return Err("URLs are not supported yet".to_owned());
        }
        read(&specification, from.map(Path::new), reference).map_err(|error| error.to_string())
    }
}

fn folder(file: &Path) -> std::io::Result<PathBuf> {
    let folder = file.parent().filter(|p| !p.as_os_str().is_empty());
    fs::canonicalize(folder.unwrap_or(Path::new(".")))
}

fn read(specification: &Path, from: Option<&Path>, reference: &str) -> std::io::Result<Document> {
    let denied = |reason| std::io::Error::new(std::io::ErrorKind::PermissionDenied, reason);
    let beside = from.unwrap_or(specification);
    let path = fs::canonicalize(folder(beside)?.join(reference))?;
    if !path.starts_with(folder(specification)?) {
        return Err(denied("it is outside the folder of the specification"));
    }
    // A pipe or a device could block or never end.
    if !path.is_file() {
        return Err(denied("it is not a file"));
    }
    Ok(Document {
        content: fs::read_to_string(&path)?,
        location: path.to_string_lossy().into_owned(),
    })
}
