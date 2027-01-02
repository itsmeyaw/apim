//! Reading the files an `$ref` names.

use std::fs::{self, File};
use std::io::{Error, ErrorKind, Read as _};
use std::path::{Path, PathBuf};

use super::deref::Document;

/// Loads the files that a specification at `specification` refers to, for [`super::import`].
///
/// Only files under the folder of the specification are read, so that a specification from someone
/// else cannot copy other files into the Environment. None of more than `largest` bytes is read.
/// URLs are refused.
pub fn file_loader(
    specification: &Path,
    largest: usize,
) -> impl FnMut(Option<&str>, &str) -> Result<Document, String> + Send + use<> {
    let specification = specification.to_owned();
    move |from, reference| {
        if reference.contains("://") || from.is_some_and(|from| from.contains("://")) {
            return Err("URLs are not supported yet".to_owned());
        }
        let path = locate(&specification, from.map(Path::new), reference);
        let document = path.and_then(|path| read(&path, largest));
        document.map_err(|error| error.to_string())
    }
}

fn folder(file: &Path) -> std::io::Result<PathBuf> {
    let folder = file.parent().filter(|p| !p.as_os_str().is_empty());
    fs::canonicalize(folder.unwrap_or(Path::new(".")))
}

fn denied(reason: impl Into<String>) -> Error {
    Error::new(ErrorKind::PermissionDenied, reason.into())
}

/// The file that `reference` leads to, if it may be read.
fn locate(specification: &Path, from: Option<&Path>, reference: &str) -> std::io::Result<PathBuf> {
    let beside = from.unwrap_or(specification);
    let path = fs::canonicalize(folder(beside)?.join(reference))?;
    if !path.starts_with(folder(specification)?) {
        return Err(denied("it is outside the folder of the specification"));
    }
    // A pipe or a device could block or never end.
    if !path.is_file() {
        return Err(denied("it is not a file"));
    }
    Ok(path)
}

fn read(path: &Path, largest: usize) -> std::io::Result<Document> {
    let mut content = Vec::new();
    // One byte more tells that there is more.
    let most = (largest as u64).saturating_add(1);
    File::open(path)?.take(most).read_to_end(&mut content)?;
    if content.len() > largest {
        return Err(denied(format!("it is larger than {} MiB", largest >> 20)));
    }
    let content = String::from_utf8(content);
    Ok(Document {
        content: content.map_err(|error| Error::new(ErrorKind::InvalidData, error))?,
        location: path.to_string_lossy().into_owned(),
    })
}
