//! Where `OpenAPI` specifications are read from: paths and URLs, and what their `$ref`s name.

use std::collections::HashMap;
use std::path::Path;
use std::time::{Duration, Instant};
use std::{fs, io};

use http_body_util::LengthLimitError;
pub use mockaw_core::openapi::is_url;
use mockaw_core::openapi::{Document, referenced_file};
use tokio::runtime::Handle;

use crate::client::{FetchError, fetch_within, resolve_url};

/// What one import may load. The specification takes its part of it, but is not refused for its own
/// size, as it is in memory already. Large published specifications are some tens of MiB, and split
/// ones have some hundreds of files.
pub(crate) const MAX_BYTES: usize = 100 * 1024 * 1024;
const MAX_DOCUMENTS: usize = 1000;
const MAX_TIME: Duration = Duration::from_secs(120);

fn too_large() -> String {
    format!(
        "the import is over the limit of {} MiB",
        MAX_BYTES / 1024 / 1024
    )
}

fn too_many() -> String {
    format!("the import is over the limit of {MAX_DOCUMENTS} documents")
}

fn too_late() -> String {
    format!(
        "the import took longer than {} s to load",
        MAX_TIME.as_secs()
    )
}

/// Loads what the `$ref`s of `specification` name: over HTTP for URLs and for anything referred
/// to from a URL, otherwise from the specification's folder.
///
/// `specification` is a URL, or a path in a folder whose links and `..` were followed. That is not
/// done again, as the folder may lead elsewhere since it was checked.
///
/// `text` is what the specification holds and `started` when reading it began: both count against
/// the limits of the whole import. No document of more than `largest` bytes is loaded, and none
/// twice, the specification included.
///
/// `read_file` reads a file of at most so many bytes: [`mockaw_core::read_real_file`], or
/// [`mockaw_core::read_real_file_anyway`] where nobody set the folders that may be read.
///
/// Call it on a tokio runtime, and use what it returns on a thread that may wait for that runtime.
pub fn reference_loader(
    specification: &str,
    text: String,
    started: Instant,
    largest: usize,
    read_file: fn(&Path, usize) -> io::Result<Option<Vec<u8>>>,
) -> impl FnMut(Option<&str>, &str) -> Result<Document, String> + Send + use<> {
    let specification = specification.to_owned();
    let runtime = Handle::current();
    let mut bytes_left = MAX_BYTES.saturating_sub(text.len());
    let folder = Path::new(&specification).parent().map(Path::to_owned);
    let folder = folder.unwrap_or_default();
    // As what it refers to is written.
    let itself = if is_url(&specification) {
        resolve_url(&specification, &specification)
    } else {
        let real = fs::canonicalize(&specification).ok();
        real.map(|real| real.to_string_lossy().into_owned())
    };
    // By location, with links and `..` followed.
    let mut loaded = HashMap::from([(itself.unwrap_or_else(|| specification.clone()), text)]);
    move |from, reference| {
        let time_left = MAX_TIME.saturating_sub(started.elapsed());
        if time_left.is_zero() {
            return Err(too_late());
        }
        let base = from.unwrap_or(&specification);
        let url = if is_url(base) {
            Some(resolve_url(base, reference).ok_or_else(|| "not a URL".to_owned())?)
        } else {
            is_url(reference).then(|| reference.to_owned())
        };
        let (location, file) = if let Some(url) = url {
            (url, None)
        } else {
            let file = referenced_file(&folder, from.map(Path::new), reference);
            let file = file.map_err(|error| error.to_string())?;
            (file.to_string_lossy().into_owned(), Some(file))
        };
        if let Some(content) = loaded.get(&location) {
            let content = content.clone();
            return Ok(Document { location, content });
        }
        if loaded.len() >= MAX_DOCUMENTS {
            return Err(too_many());
        }
        let most = bytes_left.min(largest);
        let over = || {
            if largest <= bytes_left {
                format!("it is larger than {} MiB", largest >> 20)
            } else {
                too_large()
            }
        };
        let content = if let Some(file) = file {
            let content = read_file(&file, most).map_err(|error| error.to_string())?;
            String::from_utf8(content.ok_or_else(over)?).map_err(|error| error.to_string())?
        } else {
            let fetched = fetch_within(&location, None, most, time_left);
            runtime.block_on(fetched).map_err(|error| match error {
                FetchError::Failed(cause) if cause.is::<LengthLimitError>() => over(),
                _ if started.elapsed() >= MAX_TIME => too_late(),
                error => error.to_string(),
            })?
        };
        bytes_left = bytes_left.saturating_sub(content.len());
        loaded.insert(location.clone(), content.clone());
        Ok(Document { location, content })
    }
}
